//! Local scheduling policy only. No congestion flags are trusted from the air.
use super::{Cell, Packet, PayloadKind};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Off,
    Guard,
    Stock,
    Adaptive,
    Redundant,
}
impl Mode {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "stock" => Some(Self::Stock),
            "guard" => Some(Self::Guard),
            "adaptive" => Some(Self::Adaptive),
            "redundant" => Some(Self::Redundant),
            _ => None,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Stock => "stock",
            Self::Guard => "guard",
            Self::Adaptive => "adaptive",
            Self::Redundant => "redundant",
        }
    }
}

#[derive(Default)]
pub(super) struct Control {
    pub mode: Cell<Mode>,
    pub retry_at: Cell<u64>,
    // Leaky bucket in milliseconds of recent activity, not a duty-cycle budget.
    pressure: Cell<u32>,
    last: Cell<u64>,
    pub suppressed: Cell<u32>,
    pub reserved: Cell<u32>,
    pub limited: Cell<u32>,
    discovery: Cell<[u64; 4]>,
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
        if mode == Mode::Off || !packet.route_type.is_flood() {
            return Self::Normal;
        }
        if !matches!(
            packet.payload.kind(),
            PayloadKind::GroupText | PayloadKind::GroupData | PayloadKind::Advert
        ) {
            return Self::Normal;
        }
        if mode == Mode::Stock {
            return Self::Stock(
                packet
                    .normal_path()
                    .map_or(1, |p| p.hop_count().max(1) as u8),
            );
        }
        if mode == Mode::Redundant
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
