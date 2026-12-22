//! In-memory peripherals. Each boot owns its context so dropping it reclaims all queues.
use super::*;
use crate::{
    app::config::RadioConfig,
    memory::MemoryProfile,
    platform::{
        Battery, ChannelStatus, OtaStatus, Platform, Radio, ReceivedPacket, Storage,
        sensors::{SensorReadings, Sensors},
        storage::Error,
    },
    watchdog::Health,
};
use embassy_futures::join::join5;
use embedded_hal_async::delay::DelayNs;
use std::collections::BTreeMap;

#[derive(Default, Clone)]
pub(super) struct Flash(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);
impl Storage for Flash {
    fn read(&mut self, key: &str, out: &mut [u8]) -> Result<usize, Error> {
        let files = self.0.borrow();
        let data = files.get(key).ok_or(Error::NotFound)?;
        out.get_mut(..data.len())
            .ok_or(Error::BufferTooSmall)?
            .copy_from_slice(data);
        Ok(data.len())
    }
    fn write_atomic(&mut self, key: &str, data: &[u8]) -> Result<(), Error> {
        self.0.borrow_mut().insert(key.into(), data.into());
        Ok(())
    }
}

pub(super) struct Port {
    pub mode: Option<crate::app::congestion::Mode>,
    pub suppressed: Cell<u64>,
    pub reserved: Cell<u64>,
    pub defer: bool,
    pub relay: bool,
    pub now: Rc<Cell<u64>>,
    pub due: Cell<u64>,
    pub first_probe: RefCell<Option<Vec<u8>>>,
    pub rx: RefCell<VecDeque<(Vec<u8>, i16, i16)>>,
    pub noise: Cell<i16>,
    pub outbound: RefCell<VecDeque<Vec<u8>>>,
    pub tx: RefCell<Vec<Frame>>,
    pub listening: Cell<bool>,
    pub busy: Cell<bool>,
    pub active_rx: Cell<Option<u64>>,
    pub rx_guard: bool,
    pub scan_ms: u64,
    pub drops: Cell<u64>,
    pub errors: Cell<u32>,
    pub duplicates: Cell<u32>,
    pub queued: Cell<u16>,
    pub voltage: Cell<u16>,
    pub started: Cell<u64>,
    rng: Cell<u64>,
    offset: Cell<u32>,
    ppm: i64,
    id: usize,
}

impl Port {
    pub fn new(now: Rc<Cell<u64>>, id: usize, seed: u64, ppm: i64) -> Self {
        Self {
            now,
            first_probe: RefCell::default(),
            due: Cell::new(0),
            rx: RefCell::default(),
            noise: Cell::new(-115),
            outbound: RefCell::default(),
            tx: RefCell::default(),
            listening: Cell::default(),
            busy: Cell::default(),
            active_rx: Cell::default(),
            rx_guard: false,
            scan_ms: 0,
            drops: Cell::default(),
            errors: Cell::default(),
            duplicates: Cell::default(),
            queued: Cell::default(),
            voltage: Cell::new(4100),
            started: Cell::default(),
            mode: None,
            suppressed: Cell::default(),
            reserved: Cell::default(),
            defer: false,
            relay: true,
            rng: Cell::new(seed),
            offset: Cell::new(1_700_000_000),
            ppm,
            id,
        }
    }
    fn rate(&self) -> u64 {
        (1_000_000 + self.ppm) as u64
    }
    async fn until(&self, end: u64) {
        poll_fn(|_| {
            if self.now.get() >= end {
                Poll::Ready(())
            } else {
                self.due.set(self.due.get().min(end));
                Poll::Pending
            }
        })
        .await
    }
}

struct Board(Rc<Port>);
struct Delay(Rc<Port>);
impl DelayNs for Delay {
    async fn delay_ns(&mut self, ns: u32) {
        self.delay_ms(ns.div_ceil(1_000_000)).await
    }
    async fn delay_ms(&mut self, ms: u32) {
        let p = &self.0;
        let duration = (u64::from(ms) * 1_000_000).div_ceil(p.rate());
        p.until(p.now.get() + duration).await;
    }
}
impl Platform for Board {
    type Delay = Delay;
    fn model(&self) -> &'static str {
        "virtual"
    }
    fn memory_profile(&self) -> MemoryProfile {
        if std::env::var("MCRS_AUDIENCE").as_deref() == Ok("1") {
            MemoryProfile::new(72 * 1024, 8, 24, 64, 256)
        } else {
            MemoryProfile::new(64 * 1024, 8, 16, 64, 256)
        }
    }
    fn identity_seed(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        Sha256::digest(format!("simulation only {}", self.0.id)).into()
    }
    fn delay(&self) -> Delay {
        Delay(self.0.clone())
    }
    fn now_millis(&self) -> u64 {
        (self.0.now.get() - self.0.started.get()) * self.0.rate() / 1_000_000
    }
    fn now_seconds(&self) -> u32 {
        self.0
            .offset
            .get()
            .wrapping_add((self.now_millis() / 1000) as u32)
    }
    fn set_wall_clock(&self, s: u32) {
        self.0
            .offset
            .set(s.wrapping_sub((self.now_millis() / 1000) as u32))
    }
    fn set_wall_clock_if_forward(&self, s: u32) -> bool {
        if s <= self.now_seconds() {
            return false;
        }
        self.set_wall_clock(s);
        true
    }
    fn random_u32(&self) -> u32 {
        let mut seed = self.0.rng.get();
        let x = random(&mut seed);
        self.0.rng.set(seed);
        x
    }
    fn reboot(&self) -> ! {
        panic!("unexpected firmware reset")
    }
    fn start_ota(&self) {}
    fn stop_ota(&self) {}
    fn ota_status(&self) -> OtaStatus {
        OtaStatus::Stopped
    }
}
impl Sensors for Board {
    async fn sample(&mut self, _: &mut SensorReadings) {}
}
impl Battery for Board {
    async fn millivolts(&mut self) -> Option<u16> {
        Some(self.0.voltage.get())
    }
}

struct Modem(Rc<Port>, RadioConfig);
impl Radio for Modem {
    async fn start(&mut self, c: RadioConfig) -> Result<(), ()> {
        self.1 = c;
        Ok(())
    }
    async fn start_receive(&mut self) -> Result<(), ()> {
        self.0.listening.set(true);
        Ok(())
    }
    async fn wait_for_irq(&mut self) -> Result<(), ()> {
        poll_fn(|_| {
            if self.0.rx.borrow().is_empty() {
                Poll::Pending
            } else {
                Poll::Ready(Ok(()))
            }
        })
        .await
    }
    async fn read_received(
        &mut self,
        buf: &mut [u8],
        _: u64,
    ) -> Result<Option<ReceivedPacket>, ()> {
        let Some((data, rssi, snr_quarters)) = self.0.rx.borrow_mut().pop_front() else {
            return Ok(None);
        };
        let len = data.len();
        if self.0.first_probe.borrow().is_none() && probe_id(&data).is_some() {
            self.0.first_probe.replace(Some(data.clone()));
        }
        buf.get_mut(..len).ok_or(())?.copy_from_slice(&data);
        Ok(Some(ReceivedPacket {
            len,
            rssi,
            snr_quarters,
        }))
    }
    async fn channel_status(&mut self, now_ms: u64) -> Result<ChannelStatus, ()> {
        let p = &self.0;
        if p.rx_guard {
            if !p.rx.borrow().is_empty() {
                return Ok(ChannelStatus::Receiving { until_ms: now_ms });
            }
            if let Some(end) = p.active_rx.get() {
                // Wake on RX done or at the modeled frame end after a decode failure.
                let remaining = end.saturating_sub(p.now.get());
                let wait = remaining.saturating_mul(p.rate()).div_ceil(1_000_000);
                if wait > 0 {
                    return Ok(ChannelStatus::Receiving {
                        until_ms: now_ms.saturating_add(wait),
                    });
                }
            }
        }
        let initial = p.busy.get();
        if p.scan_ms > 0 {
            p.listening.set(false);
            p.until(p.now.get() + p.scan_ms).await;
            p.listening.set(true);
        }
        Ok(if initial || p.busy.get() {
            ChannelStatus::Busy
        } else {
            ChannelStatus::Clear
        })
    }
    async fn sample_noise_floor(&mut self) -> Option<i16> {
        (!self.0.busy.get()).then_some(self.0.noise.get())
    }
    async fn transmit(&mut self, payload: &[u8]) -> Result<(), ()> {
        let p = &self.0;
        let end = p.now.get() + u64::from(self.1.packet_airtime_ms(payload.len())).max(1);
        p.listening.set(false);
        p.tx.borrow_mut().push(Frame {
            from: p.id,
            end,
            data: payload.into(),
        });
        p.until(end).await;
        Ok(())
    }
    async fn shutdown(&mut self) -> Result<(), ()> {
        Ok(())
    }
}

pub(super) async fn run(port: Rc<Port>, mut flash: Flash) {
    use crate::app::{self, AppContext, config::AppConfig};
    let board = Board(port.clone());
    let defaults = AppConfig::generated_defaults(board.identity_seed());
    let mut config = AppConfig::load_or_create(&mut flash, defaults);
    config.set_radio(super::test_radio(config.radio())).unwrap();
    if let Some(mode) = port.mode {
        config.set_congestion(mode)
    }
    if let Ok(value) = std::env::var("MCRS_SIM_HOPS") {
        config
            .set_flood_max_unscoped_hops(value.parse().unwrap())
            .unwrap();
    }
    config.set_flood_defer(port.defer);
    config.set_repeat_enabled(port.relay);
    let mut radio = Modem(port.clone(), config.radio());
    let ctx = AppContext::new(board, config, flash);
    if let Ok(spec) = std::env::var("MCRS_STANDBY") {
        let mut fields = spec.split_whitespace();
        let channel = fields.next().unwrap().parse::<u8>().unwrap();
        if port.relay && fields.any(|v| v.parse::<usize>().unwrap() == port.id) {
            ctx.control.roof.sim_standby(channel);
        }
    }
    if port.relay && std::env::var("MCRS_ECHO_GUARD").is_ok() {
        ctx.control.roof.guard(true);
    }
    if port.relay
        && let Ok(phase) = std::env::var("MCRS_ACCESS_PHASE")
        && (std::env::var("MCRS_HALF_ACCESS").is_err() || port.id.is_multiple_of(2))
    {
        // Idealized periodic refresh, retaining the node's oscillator error.
        ctx.control
            .roof
            .access
            .set(app::roof::Window::new(0, phase.parse().unwrap(), u64::MAX));
    }
    let health = Health::default();
    let mut sensors = Board(port.clone());
    let mut battery = Board(port.clone());
    // The executor polls this board task whenever a new probe arrives.
    let previous = (port.suppressed.get(), port.reserved.get());
    let observe = poll_fn(|_| {
        let (suppressed, reserved) = ctx.congestion_counts();
        port.suppressed.set(previous.0 + u64::from(suppressed));
        port.reserved.set(previous.1 + u64::from(reserved));
        while let Some(bytes) = port.outbound.borrow_mut().pop_front() {
            if ctx.enqueue_outbound(bytes).is_err() {
                port.drops.set(port.drops.get() + 1);
            }
        }
        let status = ctx.status();
        port.errors.set(status.packet_errors);
        port.duplicates.set(status.duplicates_flood);
        port.queued.set(status.outbound_queue_len);
        Poll::<()>::Pending
    });
    join5(
        super::super::radio_task(&mut radio, &ctx, &health),
        app::handler_loop(&ctx, &health),
        app::periodic::run(&ctx, &mut sensors),
        app::battery::run(&mut battery, &ctx, false),
        observe,
    )
    .await;
}
impl Flash {
    pub(super) fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        self.0.borrow().clone()
    }
}

#[test]
fn congestion_cli_persists_and_recovers() {
    use crate::app::{
        AppContext, cli::handle_privileged_tcp_command, config::AppConfig, congestion::Mode,
    };
    use embassy_futures::block_on;
    let mut flash = Flash::default();
    let board = Board(Rc::new(Port::new(Rc::new(Cell::new(0)), 0, 7, 0)));
    let defaults = || AppConfig::generated_defaults([7; 32]);
    let ctx = AppContext::new(board, defaults(), flash.clone());
    let command = |line: &str| {
        block_on(handle_privileged_tcp_command(line, &ctx))
            .unwrap()
            .text
    };
    for mode in [
        Mode::Guard,
        Mode::Stock,
        Mode::Wide,
        Mode::Surge,
        Mode::Learn,
        Mode::Adaptive,
        Mode::Redundant,
        Mode::Backup,
        Mode::Off,
    ] {
        assert_eq!(command(&format!("set congestion {}", mode.name())), "OK");
        assert_eq!(command("get congestion"), format!("> {}", mode.name()));
        assert_eq!(
            AppConfig::load_or_create(&mut flash, defaults()).congestion(),
            mode
        );
    }
    assert!(command("set congestion bogus").contains("Error"));
    assert_eq!(command("get congestion"), "> off");
    assert!(command("get congestion.stats").contains("suppressed=0"));
    command("set congestion adaptive");
    command("unset congestion");
    assert_eq!(
        command("get congestion"),
        format!("> {}", defaults().congestion().name())
    );
}

#[test]
fn active_rx_distinguishes_pending_data_and_carrier_busy() {
    use embassy_futures::block_on;
    let mut p = Port::new(Rc::new(Cell::new(100)), 0, 3, 0);
    p.rx_guard = true;
    let p = Rc::new(p);
    let mut radio = Modem(
        p.clone(),
        crate::app::config::AppConfig::generated_defaults([9; 32]).radio(),
    );
    p.busy.set(true);
    assert!(matches!(
        block_on(radio.channel_status(30)),
        Ok(ChannelStatus::Busy)
    ));
    p.active_rx.set(Some(150));
    assert!(matches!(
        block_on(radio.channel_status(30)),
        Ok(ChannelStatus::Receiving { until_ms: 80 })
    ));
    p.rx.borrow_mut().push_back((vec![1], -92, 12));
    assert!(matches!(
        block_on(radio.channel_status(30)),
        Ok(ChannelStatus::Receiving { until_ms: 30 })
    ));
}

#[test]
fn rooftop_console_is_local_and_uses_normal_queue() {
    use crate::app::{
        AppContext,
        cli::{Cli, handle_privileged_tcp_command},
        config::AppConfig,
    };
    use embassy_futures::block_on;
    let board = Board(Rc::new(Port::new(Rc::new(Cell::new(0)), 0, 7, 0)));
    let ctx = AppContext::new(
        board,
        AppConfig::generated_defaults([7; 32]),
        Flash::default(),
    );
    let local = |line: &str| {
        let mut cli = Cli::new();
        for byte in line.bytes() {
            assert!(block_on(cli.accept_byte(byte, &ctx)).is_none());
        }
        block_on(cli.accept_byte(b'\r', &ctx)).unwrap().text
    };
    let frame =
        "roof send 1500be3621840546ae5d478cc7190a5b3709105e4088e9beee0b55bae2bc1a20d320917b05";
    let _ = block_on(handle_privileged_tcp_command("roof open be", &ctx));
    assert_eq!(local(frame), "ROOF invalid");
    assert_eq!(local("roof standby"), "ROOF invalid");
    assert_eq!(local("roof open be"), "ROOF ok");
    assert_eq!(local("roof standby"), "ROOF ok");
    assert_eq!(local("roof active"), "ROOF ok");
    assert_eq!(local("roof tune 12 14"), "ROOF invalid");
    assert_eq!(local("roof tune 7 23"), "ROOF invalid");
    let before = local("roof profile");
    assert!(before.starts_with("ROOF profile "));
    let change = if before.split_whitespace().nth(6) == Some("7") {
        "roof tune 8 14"
    } else {
        "roof tune 7 14"
    };
    assert_eq!(local(change), "ROOF staged");
    assert_ne!(before, local("roof profile"));
    assert_eq!(local(change), "ROOF invalid");
    let _ = block_on(handle_privileged_tcp_command(frame, &ctx));
    assert_eq!(ctx.status().outbound_queue_len, 0);
    assert_eq!(local("roof access 5000"), "ROOF invalid");
    assert_eq!(local("roof access 700"), "ROOF ok");
    assert_eq!(local(frame), "ROOF queued");
    assert_eq!(ctx.status().outbound_queue_len, 1);
    // Same full-length zero-hop vector as stock-frame.sh.
    let timing = "roof send 1a0037871894399d788073dc5d7c649727f22b41791e9c4935e2515bf1041c64949e9df36279a7d7a54dc0ce6405915bfd21e8d87beac7662afdee2168957bab2755d27995";
    let _ = block_on(handle_privileged_tcp_command("roof coord 37", &ctx));
    assert_eq!(local(timing), "ROOF invalid");
    assert_eq!(local("roof coord 37"), "ROOF ok");
    assert_eq!(local("roof local"), "ROOF empty");
    assert_eq!(local("roof direct"), "ROOF empty");
    assert_eq!(local("roof sample"), "ROOF empty");
    assert!(local("roof meter").starts_with("ROOF meter 0 na "));
    assert_eq!(local("roof access 700 1250"), "ROOF ok");
    assert_eq!(local(timing), "ROOF queued");
    assert!(local("roof load").starts_with("ROOF load "));
    assert_eq!(ctx.status().outbound_queue_len, 2);
    assert_eq!(local("roof off"), "ROOF ok");
    assert!(ctx.control.roof.access.get().is_none());
    assert_eq!(local(frame), "ROOF invalid");
}

/// Local stdin harness for the Python USB integration tests.
#[test]
#[ignore]
fn serial_bridge() {
    use crate::app::{AppContext, cli::Cli, config::AppConfig};
    use embassy_futures::block_on;
    use std::io::Write;
    let id = std::env::var("MCRS_BRIDGE_ID")
        .unwrap()
        .parse::<u8>()
        .unwrap();
    let board = Board(Rc::new(Port::new(Rc::new(Cell::new(0)), 0, 7, 0)));
    let mut cfg = AppConfig::generated_defaults([id; 32]);
    let mut radio = cfg.radio();
    radio.receive_frequency_hz = 910525000 + u32::from(id) * 250000;
    radio.transmit_power_dbm = 22;
    radio.spreading_factor = crate::app::config::SpreadingFactor::Sf7;
    cfg.set_radio(radio).unwrap();
    cfg.set_repeat_enabled(true);
    let ctx = AppContext::new(board, cfg, Flash::default());
    let mut cli = Cli::new();
    for line in std::io::stdin().lines() {
        for byte in line.unwrap().bytes().chain([b'\r']) {
            if let Some(reply) = block_on(cli.accept_byte(byte, &ctx)) {
                std::println!("{}", reply.text);
                std::io::stdout().flush().unwrap();
            }
        }
    }
}
