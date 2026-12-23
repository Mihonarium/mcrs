//! Local scheduling policy only. No congestion flags are trusted from the air.
use super::{Cell, Packet, PayloadKind};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Off,
    Guard,
    Patient,
    Neighbor,
    Stock,
    Wide,
    Surge,
    Learn,
    Adaptive,
    Redundant,
    Backup,
}
impl Mode {
    pub(super) fn stock_timing(self) -> bool {
        matches!(self, Self::Stock | Self::Wide | Self::Surge | Self::Learn)
    }
    fn enhanced(self) -> bool {
        matches!(self, Self::Wide | Self::Surge | Self::Learn)
    }
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "patient" => Some(Self::Patient),
            "neighbor" => Some(Self::Neighbor),
            "off" => Some(Self::Off),
            "wide" => Some(Self::Wide),
            "surge" => Some(Self::Surge),
            "learn" => Some(Self::Learn),
            "stock" => Some(Self::Stock),
            "guard" => Some(Self::Guard),
            "adaptive" => Some(Self::Adaptive),
            "backup" => Some(Self::Backup),
            "redundant" => Some(Self::Redundant),
            _ => None,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Patient => "patient",
            Self::Neighbor => "neighbor",
            Self::Off => "off",
            Self::Wide => "wide",
            Self::Surge => "surge",
            Self::Learn => "learn",
            Self::Stock => "stock",
            Self::Guard => "guard",
            Self::Adaptive => "adaptive",
            Self::Backup => "backup",
            Self::Redundant => "redundant",
        }
    }
}

#[derive(Default)]
pub(crate) struct Control {
    pub(super) demand: core::cell::RefCell<Demand>,
    pub roof: super::roof::Roof,
    pub mode: Cell<Mode>,
    pub widened: Cell<u32>,
    pub avoided: Cell<u32>,
    pub postponed: Cell<u32>,
    history: core::cell::RefCell<History>,
    pub retry_at: Cell<u64>,
    // Leaky bucket in milliseconds of recent activity, not a duty-cycle budget.
    pressure: Cell<u32>,
    last: Cell<u64>,
    pub suppressed: Cell<u32>,
    pub reserved: Cell<u32>,
    pub limited: Cell<u32>,
    discovery: Cell<[u64; 4]>,
}

// Learn from one-hop-longer copies, never use a path hint to drop a packet.
// Limit the influence of any observation to one packet time. All entries expire.
#[derive(Clone, Copy, Default)]
struct Sample {
    signature: [u8; 8],
    start: u64,
    hops: u8,
    width: u8,
    measured: bool,
}
#[derive(Clone, Copy, Default)]
struct Peer {
    id: u32,
    last: u64,
    gap: u32,
    count: u8,
}
#[derive(Default)]
struct History {
    recent: [Sample; 8],
    peers: [Peer; 8],
    next: usize,
}
impl History {
    fn record(&mut self, sig: [u8; 8], now: u64, hops: u8, width: u8, via: u32) {
        if let Some(sample) = self
            .recent
            .iter_mut()
            .find(|s| s.width != 0 && s.signature == sig && now.saturating_sub(s.start) <= 15000)
        {
            let gap = now.saturating_sub(sample.start);
            if sample.measured
                || via == 0
                || gap == 0
                || gap > 5000
                || sample.width != width
                || hops != sample.hops + 1
            {
                return;
            }
            sample.measured = true;
            let i = self
                .peers
                .iter()
                .position(|p| p.id == via)
                .unwrap_or_else(|| {
                    self.peers
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, p)| p.last)
                        .unwrap()
                        .0
                });
            let p = &mut self.peers[i];
            if p.id != via || now.saturating_sub(p.last) > 300000 {
                *p = Peer {
                    id: via,
                    last: now,
                    gap: gap as u32,
                    count: 1,
                };
            } else {
                p.gap = (3 * p.gap + gap as u32) / 4;
                p.count = p.count.saturating_add(1);
                p.last = now;
            }
        } else {
            self.recent[self.next] = Sample {
                signature: sig,
                start: now,
                hops,
                width,
                measured: false,
            };
            self.next = (self.next + 1) % self.recent.len();
        }
    }
    fn conflict(&self, now: u64, delay: u32, air: u32) -> bool {
        self.peers.iter().any(|p| {
            p.count >= 3
                && now.saturating_sub(p.last) <= 300000
                && delay < p.gap
                && delay.saturating_add(air) > p.gap.saturating_sub(air)
        })
    }
}
impl Control {
    pub(super) fn learn(&self, packet: &Packet, sig: [u8; 8], now: u64) {
        if !matches!(self.mode.get(), Mode::Learn | Mode::Backup | Mode::Neighbor) {
            return;
        }
        let Some(path) = packet.normal_path() else {
            return;
        };
        // The local hash has already been appended.
        let hops = path.hop_count() as u8;
        let via = if hops < 2 {
            0
        } else {
            path.hashes().nth(usize::from(hops) - 2).map_or(0, |hash| {
                hash.iter().fold(1u32, |v, b| (v << 8) | u32::from(*b))
            })
        };
        self.history
            .borrow_mut()
            .record(sig, now, hops, path.hash_size().size() as u8, via)
    }
    // Only designated backup sites may suppress after a survey. Require
    // recent, repeated evidence plus two live witnesses on this packet.
    pub(super) fn covered(&self, now: u64) -> bool {
        self.history
            .borrow()
            .peers
            .iter()
            .filter(|p| p.count >= 3 && now.saturating_sub(p.last) < 60000)
            .take(2)
            .count()
            == 2
    }
    pub(super) fn group_delay(&self, now: u64, air: u32, random: u32) -> u32 {
        let mode = self.mode.get();
        let wide = mode == Mode::Wide
            || (matches!(mode, Mode::Surge | Mode::Learn)
                && self.observe(now, 0) > air.saturating_add(100));
        if wide {
            self.widened.set(self.widened.get().saturating_add(1));
        }
        let delay = stock_delay(if wide { air.saturating_mul(2) } else { air }, true, random);
        if mode == Mode::Learn && self.history.borrow().conflict(now, delay, air) {
            self.avoided.set(self.avoided.get().saturating_add(1));
            delay.saturating_add(air.min(2500))
        } else {
            delay
        }
    }
    pub(super) fn advert_delay(&self, now: u64, queued: usize, random: u32) -> u32 {
        let mut delay = random % 15001;
        if self.mode.get().enhanced() && (queued > 0 || self.observe(now, 0) >= 500) {
            delay += 15000;
            self.postponed.set(self.postponed.get().saturating_add(1));
        }
        delay
    }
}
impl Control {
    pub fn enabled(&self) -> bool {
        self.mode.get() != Mode::Off
    }
    // At most four admissions in a rolling two-minute window. Monotonic
    // time keeps clock corrections from unblocking a burst.
    pub fn admit_discovery(&self, now: u64) -> bool {
        let mut expiry = self.discovery.get();
        if expiry[0] > now {
            self.limited.set(self.limited.get().saturating_add(1));
            return false;
        }
        expiry.rotate_left(1);
        expiry[3] = now.saturating_add(120_000);
        self.discovery.set(expiry);
        true
    }
    pub fn observe(&self, now: u64, cost: u32) -> u32 {
        if !self.enabled() {
            return 0;
        }
        let elapsed = now.saturating_sub(self.last.get());
        let leak = (elapsed / 4).min(u32::MAX as u64) as u32;
        let load = self
            .pressure
            .get()
            .saturating_sub(leak)
            .saturating_add(cost)
            .min(2000);
        self.last.set(now);
        self.pressure.set(load);
        load
    }
    pub fn delay(
        &self,
        now: u64,
        airtime: u32,
        tier: u8,
        random: u32,
        queued: usize,
        legacy: u32,
    ) -> u32 {
        // Keep a wide window for isolated hidden relays. Narrow it as the queue
        // fills to avoid dragging old floods into the next burst.
        let pressure = self
            .observe(now, 0)
            .saturating_add((queued as u32).saturating_mul(300))
            .min(2000);
        let tier_scale = 20 - u64::from(tier.min(10));
        let window = (u64::from(airtime) * tier_scale / 8).clamp(120, 5000);
        let wide = (u64::from(random) * (window + 1)) >> 32;
        // Secondary relays listen longer so they can hear other paths.
        if self.mode.get() == Mode::Redundant {
            return (wide + u64::from(airtime).min(2500)) as u32;
        }
        let mix = u64::from(pressure.saturating_sub(300).min(1200));
        ((wide * (1200 - mix) + u64::from(legacy) * mix) / 1200) as u32
    }
}

// The received path already has our own hash appended. Count only copies one
// step farther out, with distinct previous-hop hashes of matching width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Class {
    #[default]
    Normal,
    Flood,
    Stock(u8),
    Secondary {
        hops: u8,
        width: u8,
        witness: u32,
    },
}
impl Class {
    pub fn for_packet(packet: &Packet, mode: Mode) -> Self {
        if matches!(mode, Mode::Off | Mode::Patient) || !packet.route_type.is_flood() {
            return Self::Normal;
        }
        if !matches!(
            packet.payload.kind(),
            PayloadKind::GroupText | PayloadKind::GroupData | PayloadKind::Advert
        ) {
            return Self::Normal;
        }
        if mode.stock_timing() {
            return Self::Stock(
                packet
                    .normal_path()
                    .map_or(1, |p| p.hop_count().max(1) as u8),
            );
        }
        if (mode == Mode::Neighbor
            && packet.payload.kind() == PayloadKind::GroupText
            && packet.normal_path().is_some_and(|p| p.hop_count() > 1)
            || mode == Mode::Redundant
            || (mode == Mode::Backup && packet.payload.kind() != PayloadKind::Advert))
            && let Some(path) = packet.normal_path()
        {
            return Self::Secondary {
                hops: path.hop_count() as u8,
                width: path.hash_size().size() as u8,
                witness: 0,
            };
        }
        Self::Flood
    }
    pub fn redundant(&mut self, packet: &Packet) -> bool {
        let Self::Secondary {
            hops,
            width,
            witness,
        } = self
        else {
            return false;
        };
        let Some(path) = packet.normal_path() else {
            return false;
        };
        if *hops == 0
            || path.hash_size().size() != usize::from(*width)
            || path.hop_count() != usize::from(*hops) + 1
        {
            return false;
        }
        let Some(hash) = path.hashes().nth(usize::from(*hops) - 1) else {
            return false;
        };
        let id = hash.iter().fold(1u32, |v, b| (v << 8) | u32::from(*b));
        if *witness == 0 {
            *witness = id
        }
        *witness != id
    }
}

// MeshCore repeater-v1.19.0 MyMesh.cpp truncates the factor before drawing
// an inclusive delay. Retain its floating-point rounding for direct packets.
pub(super) fn stock_delay(airtime: u32, flood: bool, random: u32) -> u32 {
    let factor = if flood { 0.5_f32 } else { 0.3_f32 };
    let base = (airtime as f32 * factor) as u32;
    random % base.saturating_mul(5).saturating_add(1)
}
pub(super) fn stock_retry(random: u32) -> u32 {
    (1 + random % 3) * 120
}

#[test]
fn stock_windows() {
    assert_eq!(stock_delay(201, true, 500), 500);
    assert_eq!(stock_delay(201, true, 501), 0);
    assert_eq!(stock_delay(201, false, 301), 0);
    assert_eq!(stock_delay(0, true, 9), 0);
    assert_eq!([0, 1, 2, 3].map(stock_retry), [120, 240, 360, 120]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_uses_a_rolling_window() {
        let control = Control::default();
        for t in [1, 20, 30, 40] {
            assert!(control.admit_discovery(t))
        }
        assert!(!control.admit_discovery(120000));
        assert!(control.admit_discovery(120001));
        assert!(!control.admit_discovery(120019));
        assert!(control.admit_discovery(120020));
        assert_eq!(control.limited.get(), 2);
    }
    #[test]
    fn pressure_decays_and_queue_load_restores_original_delay() {
        let c = Control::default();
        c.mode.set(Mode::Adaptive);
        let delay = |t, q| c.delay(t, 400, 0, u32::MAX, q, 240);
        assert_eq!(delay(0, 0), 1000);
        assert_eq!(delay(0, 6), 240);
        c.observe(100, 1700);
        assert_eq!(delay(100, 0), 240);
        assert_eq!(delay(8100, 0), 1000);
        assert_eq!(c.delay(8100, u32::MAX, 0, u32::MAX, 0, 20), 5000);
    }
}

#[test]
fn burst_detection_and_advert_decay() {
    let c = Control::default();
    c.mode.set(Mode::Surge);
    assert_eq!(c.group_delay(0, 200, 600), 99);
    c.observe(1, 600);
    assert_eq!(c.group_delay(1, 200, 600), 600);
    assert_eq!(c.advert_delay(1, 0, 1), 15001);
    assert_eq!(c.advert_delay(5000, 0, 1), 1);
    assert_eq!(c.group_delay(5000, 200, 600), 99);
    assert_eq!(c.widened.get(), 1);
}
#[test]
fn learn_only_from_distinct_floods_and_expire() {
    let c = Control::default();
    c.mode.set(Mode::Learn);
    for i in 0..3 {
        let mut h = c.history.borrow_mut();
        let t = u64::from(i) * 1000;
        h.record([i; 8], t, 1, 1, 0);
        h.record([i; 8], t + 50, 2, 2, 11);
        h.record([i; 8], t + 400, 2, 1, 11);
        h.record([i; 8], t + 401, 2, 1, 11);
        assert_eq!(h.peers[0].count, i + 1);
    }
    assert_eq!(c.group_delay(3000, 200, 250), 450);
    assert_eq!(c.group_delay(303000, 200, 250), 250);
    assert_eq!(c.avoided.get(), 1);
}

#[test]
fn backup_needs_two_recent_peers() {
    let c = Control::default();
    for i in 0..6u8 {
        let t = u64::from(i) * 1000;
        let mut h = c.history.borrow_mut();
        h.record([i; 8], t, 1, 1, 0);
        h.record([i; 8], t + 50, 2, 1, 1 + u32::from(i / 3));
        drop(h);
        assert_eq!(c.covered(t + 60), i == 5);
    }
    assert!(!c.covered(62050));
}

/// Six 10-second bins. Include cancellations so shedding does not immediately
/// turn off the congestion signal. Uses the local monotonic clock.
#[derive(Default)]
pub(super) struct Demand {
    epoch: u64,
    bucket: [u32; 6],
    busy: bool,
}
impl Demand {
    pub(super) fn sample(&mut self, now: u64, ms: u32) -> bool {
        let epoch = now / 10000;
        for age in 0..epoch.saturating_sub(self.epoch).min(6) {
            self.bucket[((epoch - age) % 6) as usize] = 0;
        }
        self.epoch = epoch;
        let b = &mut self.bucket[(epoch % 6) as usize];
        *b = b.saturating_add(ms).min(60000);
        let sum = self.bucket.iter().sum::<u32>();
        self.busy = sum >= if self.busy { 3000 } else { 4800 };
        self.busy
    }
}
impl Control {
    pub(super) fn patient(&self) -> bool {
        matches!(self.mode.get(), Mode::Patient | Mode::Neighbor)
    }
    pub(super) fn shed(&self, now: u64) -> bool {
        self.mode.get() == Mode::Neighbor
            && self.demand.borrow_mut().sample(now, 0)
            && self.covered(now)
    }
}
#[test]
fn learned_standby_expires_and_requires_recent_demand() {
    let c = Control::default();
    c.mode.set(Mode::Neighbor);
    c.demand.borrow_mut().sample(0, 4800);
    assert!(!c.shed(1));
    for j in 1..=6u8 {
        let mut h = c.history.borrow_mut();
        h.record([j; 8], 500 * j as u64, 2, 1, 0);
        h.record([j; 8], 500 * j as u64 + 100, 3, 1, 1 + (j % 2) as u32);
    }
    assert!(c.shed(5000));
    assert!(c.demand.borrow_mut().sample(11000, 3200));
    assert!(c.shed(60000));
    assert!(!c.shed(70000));
    c.demand.borrow_mut().sample(70000, 6000);
    assert!(!c.shed(70000));
}
