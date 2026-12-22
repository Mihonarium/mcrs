//! Host-only event simulation. No transport, sockets, hardware or production keys.
extern crate std;
mod air;
mod board;
mod scenarios;
use self::std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    future::{Future, poll_fn},
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use board::{Flash, Port};
use mcrs_protocol::{AckPayload, Packet, Path, Payload, RoutePath, RouteType};

fn random(seed: &mut u64) -> u32 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 32) as u32
}

#[derive(Default)]
struct Ready(AtomicBool);
impl Wake for Ready {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed)
    }
}
struct Node {
    port: Rc<Port>,
    flash: Flash,
    task: Option<Pin<Box<dyn Future<Output = ()>>>>,
    peers: Vec<usize>,
    ready: Arc<Ready>,
    charge: u64,
    spent: u64,
    down_ms: u64,
    tx_ms: u64,
}
impl Node {
    fn restart(&mut self) {
        let p = &self.port;
        p.started.set(p.now.get());
        p.due.set(p.now.get());
        p.listening.set(false);
        p.rx.borrow_mut().clear();
        p.outbound.borrow_mut().clear();
        p.errors.set(0);
        p.duplicates.set(0);
        self.task = Some(Box::pin(board::run(p.clone(), self.flash.clone())));
    }
    fn poll(&mut self) -> Vec<Frame> {
        let Some(task) = self.task.as_mut() else {
            return Vec::new();
        };
        let w = Waker::from(self.ready.clone());
        let mut cx = Context::from_waker(&w);
        for _ in 0..1024 {
            self.ready.0.store(false, Ordering::Relaxed);
            self.port.due.set(u64::MAX);
            assert!(task.as_mut().poll(&mut cx).is_pending());
            if !self.ready.0.load(Ordering::Relaxed) {
                return self.port.tx.take();
            }
        }
        panic!("board failed to quiesce");
    }
}

struct Frame {
    from: usize,
    end: u64,
    data: Vec<u8>,
}
struct Flight {
    frame: Frame,
    targets: Vec<usize>,
}
#[derive(Default)]
struct EchoEvidence {
    first: Option<Vec<u8>>,
    distinct: bool,
}
impl EchoEvidence {
    fn observe(&mut self, hash: &[u8]) {
        match &self.first {
            // Compare equal hash widths only. Collision is conservative.
            Some(first) if first.len() == hash.len() && first != hash => self.distinct = true,
            None => self.first = Some(hash.to_vec()),
            _ => {}
        }
    }
    fn merge(&mut self, evidence: &Self) {
        if let Some(first) = &evidence.first {
            self.observe(first);
        }
        self.distinct |= evidence.distinct;
    }
}
struct Probe {
    source: usize,
    echoed: bool,
    first_echo: Option<usize>,
    path_evidence: EchoEvidence,
    target: usize,
    start: u64,
    arrived: Option<u64>,
}
#[derive(Default, Debug, PartialEq, Eq)]
struct Stats {
    rf: air::Counts,
    sent: u64,
    delivered: u64,
    tx: u64,
    collisions: u64,
    lost: u64,
    duplicates: u64,
    errors: u64,
    broken: u64,
    copies: u64,
    source_drops: u64,
    resets: u64,
    power_cuts: u64,
    peak_queue: u16,
    latencies: Vec<u64>,
}

struct Mesh {
    interactive: bool,
    time: Rc<Cell<u64>>,
    nodes: Vec<Node>,
    flights: Vec<Flight>,
    probes: BTreeMap<u32, Probe>,
    text_bytes: usize,
    solar_mw: u64,
    seed: u64,
    fault_seed: u64,
    damage: u32,
    duplicate: u32,
    loss_per_mille: u32,
    cut: Option<usize>,
    air: Option<air::Air>,
    trace: bool,
    audience: bool,
    stats: Stats,
}
const HOUR: u64 = 3_600_000;
// mW times milliseconds = microjoules. Illustrative board assumptions, not measurements.
const CAPACITY: u64 = 48_000 * HOUR;
const IDLE_MW: u64 = 50;
const TX_EXTRA_MW: u64 = 350;

fn probe(seq: u32) -> Vec<u8> {
    Packet {
        route_type: RouteType::Flood,
        transport_codes: None,
        path: RoutePath::Normal(Path::empty()),
        payload: Payload::Ack(AckPayload {
            ack_hash: seq.to_le_bytes().into(),
        }),
    }
    .encode()
    .unwrap()
}
fn probe_id(data: &[u8]) -> Option<u32> {
    match Packet::decode(data).ok()?.payload {
        Payload::Ack(ack) => Some(u32::from_le_bytes(ack.ack_hash.try_into().ok()?)),
        Payload::GroupText(group) => Some(u32::from_le_bytes(
            group.ciphertext.get(..4)?.try_into().ok()?,
        )),
        _ => None,
    }
}

impl Mesh {
    fn new(count: usize, width: usize, seed: u64, drift: i64) -> Self {
        Self::with_roles(count, width, seed, drift, &[], None)
    }
    fn with_roles(
        count: usize,
        width: usize,
        seed: u64,
        drift: i64,
        deferred: &[usize],
        relays: Option<&[usize]>,
    ) -> Self {
        Self::configured(count, width, seed, drift, deferred, relays, |_| None)
    }
    fn configured(
        count: usize,
        width: usize,
        mut seed: u64,
        drift: i64,
        deferred: &[usize],
        relays: Option<&[usize]>,
        mode: impl Fn(usize) -> Option<crate::app::congestion::Mode>,
    ) -> Self {
        let time = Rc::new(Cell::new(0));
        let mut nodes = Vec::new();
        for id in 0..count {
            let ppm = i64::from(random(&mut seed)) % (2 * drift + 1) - drift;
            // Avoid giving adjacent radios shifted copies of the same RNG stream.
            let radio_seed =
                seed ^ seed.rotate_left(29) ^ (id as u64).wrapping_mul(0x9e3779b97f4a7c15);
            let mut port = Port::new(time.clone(), id, radio_seed, ppm);
            port.defer = deferred.contains(&id);
            port.rx_guard = std::env::var("MCRS_RX_GUARD").as_deref() == Ok("1");
            port.scan_ms = std::env::var("MCRS_SCAN")
                .ok()
                .map(|s| s.parse().unwrap())
                .unwrap_or(0);
            port.mode = mode(id);
            port.relay = relays.is_none_or(|ids| ids.contains(&id));
            if port.relay {
                if let Ok(ms) = std::env::var("WHY_SCAN") {
                    port.scan_ms = ms.parse().unwrap();
                }
            }
            let port = Rc::new(port);
            let mut n = Node {
                port,
                flash: Flash::default(),
                ready: Arc::default(),
                peers: Vec::new(),
                task: None,
                charge: CAPACITY,
                spent: 0,
                down_ms: 0,
                tx_ms: 0,
            };
            n.restart();
            nodes.push(n);
        }
        let mut mesh = Self {
            interactive: false,
            time,
            nodes,
            flights: Vec::new(),
            probes: BTreeMap::new(),
            text_bytes: 0,
            solar_mw: 500,
            seed,
            fault_seed: seed ^ 0xb00c,
            damage: 0,
            duplicate: 0,
            loss_per_mille: 0,
            cut: None,
            air: None,
            trace: false,
            audience: false,
            stats: Stats::default(),
        };
        for i in 0..count {
            if i % width > 0 {
                mesh.link(i - 1, i)
            }
            if i >= width {
                mesh.link(i - width, i)
            }
        }
        mesh.advance(0);
        mesh
    }
    fn link(&mut self, a: usize, b: usize) {
        self.nodes[a].peers.push(b);
        self.nodes[b].peers.push(a);
    }
    fn connected(&self, a: usize, b: usize) -> bool {
        self.cut.is_none_or(|k| (a < k) == (b < k))
    }
    fn partition(&mut self, cut: Option<usize>) {
        self.cut = cut;
        if let Some(k) = cut {
            if let Some(rf) = &mut self.air {
                rf.split(k)
            }
            for f in &mut self.flights {
                f.targets.retain(|&b| (f.frame.from < k) == (b < k));
            }
        }
    }
    fn send(&mut self, src: usize, target: usize, seq: u32) {
        assert_ne!(src, target);
        assert!(
            self.probes
                .insert(
                    seq,
                    Probe {
                        source: src,
                        echoed: false,
                        first_echo: None,
                        path_evidence: EchoEvidence::default(),
                        target,
                        start: self.time.get(),
                        arrived: None
                    }
                )
                .is_none()
        );
        if self.audience {
            std::println!("origin {} {} {}", seq, src, self.time.get());
        }
        self.stats.sent += 1;
        let n = &self.nodes[src];
        if n.task.is_some() {
            let bytes = if self.text_bytes == 0 {
                probe(seq)
            } else {
                // Simulate forwarding cost only. No application secret or decryptable message.
                let mut ciphertext = vec![0; self.text_bytes];
                ciphertext[..4].copy_from_slice(&seq.to_le_bytes());
                Packet {
                    route_type: RouteType::Flood,
                    transport_codes: None,
                    path: RoutePath::Normal(Path::empty()),
                    payload: Payload::GroupText(mcrs_protocol::GroupEncryptedPayload {
                        channel_hash: 0,
                        mac: [0; 2],
                        ciphertext,
                    }),
                }
                .encode()
                .unwrap()
            };
            n.port.outbound.borrow_mut().push_back(bytes);
            n.port.due.set(self.time.get());
        }
    }
    fn reset(&mut self, id: usize, off: bool) {
        if let Some(rf) = &mut self.air {
            rf.reset(id)
        }
        self.flights.retain(|f| f.frame.from != id);
        for f in &mut self.flights {
            f.targets.retain(|&i| i != id)
        }
        let n = &mut self.nodes[id];
        if n.task.is_some() {
            self.stats.errors += u64::from(n.port.errors.get());
            self.stats.duplicates += u64::from(n.port.duplicates.get());
        }
        if off {
            self.stats.power_cuts += 1;
            n.port.errors.set(0);
            n.port.duplicates.set(0);
            n.task = None;
            n.port.due.set(u64::MAX);
            n.port.listening.set(false);
        } else {
            self.stats.resets += 1;
            n.restart()
        }
    }

    fn finish(&mut self, now: u64) {
        let mut pending = Vec::new();
        for f in self.flights.drain(..) {
            if f.frame.end > now {
                pending.push(f);
                continue;
            }
            let decoded = match &mut self.air {
                Some(rf) => rf.finish(f.frame.from, &mut self.stats, self.trace, now),
                None => f.targets.into_iter().map(|i| (i, -92, 24)).collect(),
            };
            for (i, rssi, snr) in decoded {
                if random(&mut self.seed) % 1000 < self.loss_per_mille {
                    self.stats.lost += 1;
                    continue;
                }
                if self.interactive {
                    let data = &f.frame.data;
                    let start = 2 + usize::from(data[1] & 63) * (1 + usize::from(data[1] >> 6));
                    if std::env::var_os("MCRS_PATH_LOG").is_some() && start > 2 {
                        let path = data[2..start].iter().map(|b| format!("{b:02x}")).collect::<String>();
                        std::println!("PATH {} {path}", 1 + (data[1] >> 6));
                    }
                    let body = data[start..]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>();
                    std::println!(
                        "RX {now} {i} {rssi} {snr} {} {:02x}00{body}",
                        f.frame.from,
                        data[0]
                    );
                }
                let p = &self.nodes[i].port;
                p.due.set(now);
                // Local driver faults occur after RF loss. Never send broken
                // test inputs into the C++ compatibility check.
                if self.damage > 0 && random(&mut self.fault_seed) % 1000 < self.damage {
                    p.rx.borrow_mut()
                        .push_back((f.frame.data[..1].into(), rssi, snr));
                    self.stats.broken += 1;
                    continue;
                }
                p.rx.borrow_mut()
                    .push_back((f.frame.data.clone(), rssi, snr));
                if self.duplicate > 0 && random(&mut self.fault_seed) % 1000 < self.duplicate {
                    p.rx.borrow_mut()
                        .push_back((f.frame.data.clone(), rssi, snr));
                    self.stats.copies += 1;
                }
                if self.audience
                    && let Some(id) = probe_id(&f.frame.data)
                {
                    std::println!("arrival {} {} {}", id, i, now);
                }
                if let Some(id) = probe_id(&f.frame.data)
                    && let Some(item) = self.probes.get_mut(&id)
                {
                    if item.source == i {
                        if std::env::var_os("WHY_TWO").is_none()
                            || item.first_echo.is_some_and(|id| id != f.frame.from)
                        {
                            item.echoed = true;
                        }
                        item.first_echo = Some(f.frame.from);
                        if let Ok(packet) = Packet::decode(&f.frame.data)
                            && let RoutePath::Normal(path) = packet.path
                        {
                            for hash in path.hashes() {
                                item.path_evidence.observe(hash);
                            }
                        }
                    }
                    if item.target != i || item.arrived.is_some() {
                        continue;
                    }
                    item.arrived = Some(now);
                    self.stats.delivered += 1;
                    self.stats.latencies.push(now - item.start);
                }
            }
        }
        self.flights = pending;
    }
    // Resolve equal-time starts as a single batch. Even an already collided frame
    // occupies the channel until it ends. Half-duplex transmitters cannot hear.
    fn launch(&mut self, frames: Vec<Frame>) {
        let mut active = vec![0usize; self.nodes.len()];
        if self.air.is_none() {
            for from in self
                .flights
                .iter()
                .map(|f| f.frame.from)
                .chain(frames.iter().map(|f| f.from))
            {
                for &i in &self.nodes[from].peers {
                    if self.connected(from, i) {
                        active[i] += 1
                    }
                }
            }
            for f in &mut self.flights {
                f.targets.retain(|&i| {
                    let ok = active[i] == 1 && self.nodes[i].port.listening.get();
                    self.stats.collisions += u64::from(!ok);
                    ok
                });
            }
        }
        for frame in frames {
            self.stats.tx += 1;
            if self.interactive {
                std::println!(
                    "TX {} {} {} {}",
                    self.time.get(),
                    frame.from,
                    frame.end - self.time.get(),
                    self.air.as_ref().unwrap().power_delta[frame.from]
                );
            }
            if self.trace
                && let Some(id) = probe_id(&frame.data)
            {
                std::println!(
                    "MCRS_TX {} {} {} {}",
                    id,
                    frame.from,
                    self.time.get(),
                    frame.end
                );
            }
            let mut targets = Vec::new();
            for &i in &self.nodes[frame.from].peers {
                if !self.connected(frame.from, i) || self.nodes[i].task.is_none() {
                    continue;
                }
                if self.air.is_none() && (active[i] != 1 || !self.nodes[i].port.listening.get()) {
                    self.stats.collisions += 1;
                } else {
                    targets.push(i)
                }
            }
            if let Some(rf) = &mut self.air {
                rf.begin(frame.from, &targets, self.time.get());
                targets.clear();
            }
            self.flights.push(Flight { frame, targets });
        }
    }
    fn tick(&mut self, now: u64) {
        self.time.set(now);
        self.finish(now);
        let mut starts = Vec::new();
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if node.port.due.get() > now {
                continue;
            }
            let busy = self.air.as_ref().map_or_else(
                || {
                    self.flights.iter().any(|f| {
                        node.peers.contains(&f.frame.from)
                            && self.cut.is_none_or(|k| (i < k) == (f.frame.from < k))
                    })
                },
                |rf| rf.busy(i, now),
            );
            node.port.busy.set(busy);
            if node.port.rx_guard {
                let end = self
                    .air
                    .as_ref()
                    .and_then(|rf| rf.locked_sender(i))
                    .and_then(|from| self.flights.iter().find(|f| f.frame.from == from))
                    .map(|f| f.frame.end);
                node.port.active_rx.set(end);
            }
            starts.extend(node.poll());
            self.stats.peak_queue = self.stats.peak_queue.max(node.port.queued.get());
        }
        if !starts.is_empty() {
            self.launch(starts)
        }
    }
    fn into_stats(mut self) -> Stats {
        self.stats.duplicates += self
            .nodes
            .iter()
            .map(|n| u64::from(n.port.duplicates.replace(0)))
            .sum::<u64>();
        self.stats.errors += self
            .nodes
            .iter()
            .map(|n| u64::from(n.port.errors.replace(0)))
            .sum::<u64>();
        self.stats.source_drops = self.nodes.iter().map(|n| n.port.drops.get()).sum();
        self.stats
    }
    fn advance(&mut self, end: u64) {
        assert!(end >= self.time.get());
        loop {
            let t = self.time.get();
            let mut next = self
                .nodes
                .iter()
                .map(|n| n.port.due.get())
                .chain(self.flights.iter().map(|f| f.frame.end))
                .min()
                .unwrap()
                .min(end);
            // Piecewise constant solar input, 10:00-14:00 in virtual local time.
            let solar = if (10..14).contains(&((t / HOUR) % 24)) {
                self.solar_mw
            } else {
                0
            };
            next = next.min((t / HOUR + 1) * HOUR);
            for (i, n) in self.nodes.iter().enumerate() {
                let rate = if n.task.is_some() {
                    IDLE_MW
                        + TX_EXTRA_MW * u64::from(self.flights.iter().any(|f| f.frame.from == i))
                } else {
                    0
                };
                if rate > solar {
                    next = next.min(t + n.charge.div_ceil(rate - solar));
                } else if n.task.is_none() && solar > 0 {
                    next = next.min(t + (CAPACITY / 10 - n.charge).div_ceil(solar));
                }
            }
            if let Some(rf) = &mut self.air {
                next = next.min(rf.boundary(t));
                rf.step(&self.nodes, t, next)
            }
            let dt = next - t;
            let mut changes = Vec::new();
            for (i, n) in self.nodes.iter_mut().enumerate() {
                if n.task.is_none() {
                    n.down_ms += dt;
                    n.charge += solar * dt;
                    if n.charge >= CAPACITY / 10 {
                        changes.push((i, false))
                    }
                    continue;
                }
                let tx = self.flights.iter().any(|f| f.frame.from == i);
                let cost = dt * (IDLE_MW + u64::from(tx) * TX_EXTRA_MW);
                n.spent += cost;
                n.tx_ms += dt * u64::from(tx);
                n.charge = (n.charge + solar * dt).saturating_sub(cost).min(CAPACITY);
                n.port
                    .voltage
                    .set(3000 + (1200 * n.charge / CAPACITY) as u16);
                if n.charge == 0 {
                    changes.push((i, true))
                }
            }
            self.time.set(next);
            for (id, off) in changes {
                self.reset(id, off);
            }
            self.tick(next);
            if next == end {
                return;
            }
            assert!(
                self.nodes.iter().all(|n| n.port.due.get() > next),
                "non-advancing clock"
            );
        }
    }
}

fn test_radio(mut cfg: crate::app::config::RadioConfig) -> crate::app::config::RadioConfig {
    if let Ok(sf) = std::env::var("MCRS_TEST_SF") {
        cfg.spreading_factor =
            crate::app::config::SpreadingFactor::from_factor(sf.parse().unwrap()).unwrap();
    }
    cfg
}

#[test]
fn echo_evidence_uses_only_distinct_wire_hashes() {
    let mut a = EchoEvidence::default();
    a.observe(&[4]);
    a.observe(&[4]);
    a.observe(&[5, 0]);
    assert!(!a.distinct);
    let mut b = EchoEvidence::default();
    b.observe(&[5]);
    a.merge(&b);
    assert!(a.distinct);
}
