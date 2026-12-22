//! Single-channel, single-demodulator sensitivity model. Assumptions in SIMULATION.md.
use super::*;
use crate::app::config::RadioConfig;

pub(super) struct Air {
    pub power_delta: Vec<i16>,
    pub means: BTreeMap<(usize, usize), f64>,
    pub noise: i16,
    pub acquire: f64,
    pub hold: f64,
    pub fade: f64,
    pub shadow: f64,
    pub fec: u64,
    pub ppm: f64,
    pub sense_symbols: u64,
    pub slow_db: f64,
    pub background: u64,
    // Optional receiver-specific total external power (mW) and CAD flag.
    local: Vec<Vec<(u64, f64, bool)>>,
    changes: Vec<u64>,
    dwell: u64,
    pub late_lock: bool,
    seed: u64,
    counters: Vec<u64>,
    signals: Vec<Signal>,
    symbol: u64,
    preamble: u64,
    block: u64,
    min_snr: f64,
    max_ppm: f64,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    pub weak: u64,
    pub offset: u64,
    pub preamble: u64,
    pub payload: u64,
    pub half: u64,
    pub captured: u64,
    pub corrected: u64,
}

struct Signal {
    from: usize,
    to: usize,
    start: u64,
    dbm: f64,
    power: f64,
    clean: u64,
    locked: bool,
    overlap: bool,
    failure: Option<Failure>,
    last_bad: Option<u64>,
    damaged: u64,
}
#[derive(Debug, Clone, Copy)]
enum Failure {
    Weak,
    Offset,
    Half,
    Sync,
    Data,
}

// Independent substreams for path, per-transmission and oscillator variation.
// Shared reciprocal shadowing, directional packet fading. No dependence on event ticks.
fn uniform(mut x: u64) -> f64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    (((x ^ (x >> 31)) >> 11) as f64 + 0.5) / 9007199254740992.0
}
fn normal(x: u64) -> f64 {
    (-2.0 * uniform(x).ln()).sqrt()
        * (std::f64::consts::TAU * uniform(x ^ 0xc842b57c9e3779b9)).cos()
}

impl Air {
    pub fn new(seed: u64, n: usize, cfg: RadioConfig) -> Self {
        let sf = cfg.spreading_factor.factor();
        let bw = u64::from(cfg.bandwidth.hz());
        let symbol = ((1_u64 << sf) * 1_000_000).div_ceil(bw);
        let preamble = symbol * (4 * u64::from(RadioConfig::PREAMBLE_LENGTH) + 17) / 4;
        Self {
            power_delta: vec![0; n],
            means: BTreeMap::new(),
            noise: -115,
            acquire: 6.,
            hold: 1.,
            fade: 2.,
            shadow: 4.,
            fec: 0,
            ppm: 0.,
            sense_symbols: 0,
            slow_db: 0.,
            background: 0,
            local: vec![Vec::new(); n],
            changes: Vec::new(),
            dwell: std::env::var("MCRS_DWELL").map_or(0, |x| x.parse().unwrap()),
            late_lock: false,
            seed: seed ^ 0x8f21657aab203a54,
            counters: vec![0; n],
            signals: Vec::new(),
            symbol,
            preamble,
            block: u64::from(cfg.coding_rate.denominator()),
            min_snr: -10. - (f64::from(sf) - 8.) * 2.5,
            max_ppm: bw as f64 * 250_000. / f64::from(cfg.receive_frequency_hz),
        }
    }
    // Independent, fixed-grid bursts of external co-channel energy. Split at
    // boundaries so the outcome doesn't depend on executor polling frequency.
    const SLOT: u64 = 250;
    pub fn load_external(&mut self, text: &str) {
        assert_eq!(self.background, 0);
        for line in text.lines() {
            let mut cols = line.split_whitespace();
            let t = cols.next().unwrap().parse::<u64>().unwrap();
            let i = cols.next().unwrap().parse::<usize>().unwrap();
            let power = cols.next().unwrap().parse::<f64>().unwrap();
            let cad = cols.next().unwrap().parse::<u8>().unwrap();
            assert!(cols.next().is_none() && cad <= 1 && (0.0..=1.0).contains(&power));
            assert!(self.local[i].last().is_none_or(|r| r.0 < t));
            self.local[i].push((t, power, cad != 0));
            self.changes.push(t);
        }
        self.changes.sort_unstable();
        self.changes.dedup();
    }
    fn external(&self, i: usize, t: u64) -> (f64, bool) {
        let v = &self.local[i];
        let k = v.partition_point(|x| x.0 <= t);
        if k == 0 {
            (0., false)
        } else {
            (v[k - 1].1, v[k - 1].2)
        }
    }
    fn switching(&self, t: u64) -> bool {
        self.dwell > 0 && t >= self.dwell && t % self.dwell < 50
    }
    pub fn boundary(&self, t: u64) -> u64 {
        let next = self.energy_boundary(t);
        if self.dwell == 0 {
            return next;
        }
        let start = t - t % self.dwell;
        next.min(start + if self.switching(t) { 50 } else { self.dwell })
    }
    fn energy_boundary(&self, t: u64) -> u64 {
        if !self.changes.is_empty() {
            return self
                .changes
                .get(self.changes.partition_point(|x| *x <= t))
                .copied()
                .unwrap_or(u64::MAX);
        }
        if self.background == 0 {
            u64::MAX
        } else {
            (t / Self::SLOT + 1) * Self::SLOT
        }
    }
    fn interference(&self, t: u64) -> bool {
        self.background > 0
            && uniform(self.seed ^ 0xda0d8d98 ^ (t / Self::SLOT)) < self.background as f64 / 1000.
    }
    pub fn busy(&self, i: usize, now: u64) -> bool {
        if self.switching(now) || self.interference(now) || (!self.changes.is_empty() && self.external(i, now).1) {
            return true;
        }
        self.signals.iter().any(|s| {
            s.to == i
                && s.dbm >= f64::from(self.noise) + self.min_snr
                && now * 1000 >= s.start + self.sense_symbols * self.symbol
                && (self.sense_symbols == 0 || !matches!(s.failure, Some(Failure::Offset)))
        })
    }
    pub fn locked_sender(&self, i: usize) -> Option<usize> {
        self.signals
            .iter()
            .find(|s| s.to == i && s.locked)
            .map(|s| s.from)
    }
    pub fn reset(&mut self, id: usize) {
        self.signals.retain(|s| s.from != id && s.to != id);
    }
    pub fn split(&mut self, k: usize) {
        self.signals.retain(|s| (s.from < k) == (s.to < k));
    }
    fn oscillator(&self, id: usize) -> f64 {
        (2. * uniform(self.seed ^ 0x32c31a58 ^ id as u64) - 1.) * self.ppm
    }
    pub fn begin(&mut self, from: usize, targets: &[usize], now: u64) {
        self.counters[from] += 1;
        for &to in targets {
            let link = ((from.min(to) as u64) << 32) | from.max(to) as u64;
            let key = self.seed
                ^ link
                ^ (u64::from(from < to) << 63)
                ^ self.counters[from].wrapping_mul(0x9e3779b97f4a7c15);
            let mean = self
                .means
                .get(&(from, to))
                .copied()
                .unwrap_or_else(|| -92. + self.shadow * normal(self.seed ^ link));
            // Slow reciprocal fading is shared across packets within a 30 s epoch.
            let slow = if self.slow_db == 0. {
                0.
            } else {
                self.slow_db
                    * normal(
                        self.seed
                            ^ link
                            ^ 0xe9217a0a
                            ^ (now / 30000).wrapping_mul(0xd1342543de82ef95),
                    )
            };
            let dbm = mean + f64::from(self.power_delta[from]) + slow + self.fade * normal(key);
            let failure = if dbm < f64::from(self.noise) + self.min_snr {
                Some(Failure::Weak)
            } else if (self.oscillator(from) - self.oscillator(to)).abs() > self.max_ppm {
                Some(Failure::Offset)
            } else {
                None
            };
            self.signals.push(Signal {
                from,
                to,
                start: now * 1000,
                dbm,
                power: 10_f64.powf(dbm / 10.),
                clean: 0,
                locked: false,
                overlap: false,
                failure,
                last_bad: None,
                damaged: 0,
            });
        }
    }
    // Integrate only intervals of constant interference. All times below are microseconds.
    pub fn step(&mut self, nodes: &[Node], t: u64, end: u64) {
        if end <= t || self.signals.is_empty() {
            return;
        }
        let background = if self.interference(t) {
            (10_f64.powf(-9.5), 1, None)
        } else {
            (0., 0, None)
        };
        // A retune invalidates the entire in-flight packet including its old preamble.
        if self.switching(t) {
            self.signals.clear();
        }
        let mut total = vec![background; nodes.len()];
        if !self.changes.is_empty() {
            for (i, entry) in total.iter_mut().enumerate() {
                let (power, _) = self.external(i, t);
                if power > 0. {
                    *entry = (power, 1, None);
                }
            }
        }
        for s in &self.signals {
            let (power, n, _) = &mut total[s.to];
            *power += s.power;
            *n += 1;
        }
        // Drop a lost sync before evaluating new candidates in this same interval.
        // Otherwise subdividing the clock tick could change which receiver locks.
        for s in &mut self.signals {
            if !s.locked {
                continue;
            }
            let (sum, _, owner) = &mut total[s.to];
            if !nodes[s.to].port.listening.get() {
                s.locked = false;
                s.failure.get_or_insert(Failure::Half);
            } else if t * 1000 - s.start < self.preamble
                && s.power < (*sum - s.power) * 10_f64.powf(self.acquire / 10.) * (1. - 1e-10)
            {
                s.locked = false;
                s.failure = Some(Failure::Sync);
            } else {
                *owner = Some(s.from);
            }
        }
        for s in &mut self.signals {
            if s.failure.is_some() {
                continue;
            }
            if !nodes[s.to].port.listening.get() {
                // A receiver returning to RX can still acquire six clean symbols.
                if self.late_lock
                    && !s.locked
                    && end * 1000 - s.start + 6 * self.symbol
                        <= self.preamble - self.symbol * 17 / 4
                {
                    s.clean = 0;
                    continue;
                }
                s.failure = Some(Failure::Half);
                s.locked = false;
                continue;
            }
            let (sum, n, owner) = total[s.to];
            s.overlap |= n > 1;
            let sir = if sum > s.power {
                10. * (s.power / (sum - s.power)).log10()
            } else {
                f64::INFINITY
            };
            let a = t * 1000 - s.start;
            let b = end * 1000 - s.start;
            if !s.locked {
                // Six consecutive usable symbols before the sync word.
                let limit = self.preamble - self.symbol * 17 / 4;
                if owner.is_none() && sir + 1e-9 >= self.acquire {
                    s.clean += b.min(limit).saturating_sub(a);
                } else {
                    s.clean = 0
                }
                if s.clean >= 6 * self.symbol {
                    s.locked = true
                } else if b >= limit {
                    s.failure = Some(Failure::Sync);
                    continue;
                } else {
                    continue;
                }
            }
            if a < self.preamble && sir + 1e-9 < self.acquire {
                s.failure = Some(Failure::Sync);
                s.locked = false;
                continue;
            }
            if sir + 1e-9 >= self.hold {
                continue;
            }
            // Explicit header gets no erasure allowance. A bad payload still ties
            // up the demodulator until this frame ends.
            let body = self.preamble + 8 * self.symbol;
            if a < body {
                s.failure = Some(Failure::Data);
                continue;
            }
            let first = (a - body) / self.symbol;
            let last = (b - 1 - body) / self.symbol;
            for sym in first..=last {
                if s.last_bad == Some(sym) {
                    continue;
                }
                if s.last_bad
                    .is_none_or(|prev| prev / self.block != sym / self.block)
                {
                    s.damaged = 0
                }
                s.last_bad = Some(sym);
                s.damaged += 1;
                if s.damaged > self.fec {
                    s.failure = Some(Failure::Data);
                    break;
                }
            }
        }
    }
    pub fn finish(
        &mut self,
        from: usize,
        stats: &mut Stats,
        trace: bool,
        now: u64,
    ) -> Vec<(usize, i16, i16)> {
        let mut ok = Vec::new();
        self.signals.retain(|s| {
            if s.from != from {
                return true;
            }
            let failure = s.failure.or_else(|| (!s.locked).then_some(Failure::Sync));
            let c = &mut stats.rf;
            match failure {
                Some(Failure::Weak) => c.weak += 1,
                Some(Failure::Offset) => c.offset += 1,
                Some(Failure::Half) => c.half += 1,
                Some(Failure::Sync) => c.preamble += 1,
                Some(Failure::Data) => c.payload += 1,
                None => {
                    c.captured += u64::from(s.overlap);
                    c.corrected += u64::from(s.last_bad.is_some());
                    ok.push((
                        s.to,
                        s.dbm.round() as i16,
                        ((s.dbm - f64::from(self.noise)) * 4.).round() as i16,
                    ));
                }
            }
            if trace {
                std::println!(
                    "MCRS_RX {} {} {} {:.1} {}",
                    from,
                    s.to,
                    now,
                    s.dbm,
                    match failure {
                        Some(Failure::Weak) => "weak",
                        Some(Failure::Offset) => "offset",
                        Some(Failure::Half) => "half_duplex",
                        Some(Failure::Sync) => "sync",
                        Some(Failure::Data) => "data",
                        None if s.overlap => "captured",
                        None => "clean",
                    }
                );
            }
            false
        });
        stats.collisions = stats.rf.half + stats.rf.preamble + stats.rf.payload;
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model() -> Air {
        let mut air = Air::new(
            42,
            4,
            crate::app::config::AppConfig::generated_defaults([7; 32]).radio(),
        );
        air.shadow = 0.;
        air.fade = 0.;
        air
    }
    #[test]
    fn switch_cuts_reception() {
        let mesh = Mesh::new(3, 3, 42, 0);
        let mut air = model();
        air.dwell = 10000;
        assert_eq!(air.boundary(9999), 10000);
        assert!(air.busy(1, 10001));
        assert_eq!(air.boundary(10001), 10050);
        air.begin(0, &[1], 9950);
        air.step(&mesh.nodes, 9950, 10000);
        air.step(&mesh.nodes, 10000, 10050);
        assert!(air.signals.is_empty());
        assert!(!air.busy(1, 10050));
    }
    fn pair(first: f64, second: f64, delay: u64, fec: u64, step: u64) -> (Vec<usize>, Counts) {
        let mesh = Mesh::new(3, 3, 42, 0);
        let mut air = model();
        air.fec = fec;
        air.means.insert((0, 1), first);
        air.means.insert((2, 1), second);
        let mut stats = Stats::default();
        let mut winners = vec![];
        let mut t = 0;
        air.begin(0, &[1], 0);
        for (phase, end) in [delay, 200, 200 + delay].into_iter().enumerate() {
            while t < end {
                let next = (t + step).min(end);
                air.step(&mesh.nodes, t, next);
                t = next;
            }
            if phase == 0 {
                air.begin(2, &[1], delay)
            } else {
                let id = if phase == 1 { 0 } else { 2 };
                if !air.finish(id, &mut stats, false, end).is_empty() {
                    winners.push(id)
                }
            }
        }
        (winners, stats.rf)
    }
    #[test]
    fn simultaneous_power_and_timing() {
        assert!(pair(-90., -90., 0, 0, 500).0.is_empty());
        assert_eq!(pair(-78., -90., 0, 0, 500).0, [0]);
        assert_eq!(pair(-90., -78., 0, 0, 500).0, [2]);
        assert_eq!(pair(-90., -78., 10, 0, 500).0, [2]);
        assert!(pair(-90., -78., 80, 0, 500).0.is_empty());
        assert_eq!(pair(-90., -92., 80, 0, 500).0, [0]);
        assert_eq!(pair(-90., -92., 80, 0, 500).1.captured, 1);
    }
    #[test]
    fn decoding_is_independent_of_tick_subdivision() {
        for delay in [0, 5, 20, 26, 32, 49, 50, 51, 100, 199] {
            for power in [-100., -92., -90., -80.] {
                assert_eq!(
                    pair(-90., power, delay, 0, 1),
                    pair(-90., power, delay, 0, 500)
                );
            }
        }
    }
    #[test]
    fn one_erasure_budget_does_not_repair_long_overlaps() {
        // The second frame still has enough clean preamble to acquire.
        assert_eq!(pair(-90., -90., 199, 0, 1).0, [2]);
        assert_eq!(pair(-90., -90., 199, 1, 1).0, [0, 2]);
        assert_eq!(pair(-90., -90., 199, 1, 1).1.corrected, 1);
        assert!(pair(-90., -90., 160, 1, 1).0.is_empty());
    }
    #[test]
    fn aggregate_interference_exceeds_either_alone() {
        let mesh = Mesh::new(4, 4, 1, 0);
        let mut air = model();
        air.means.insert((0, 1), -85.);
        for src in [0, 2, 3] {
            air.begin(src, &[1], 0)
        }
        air.step(&mesh.nodes, 0, 150);
        assert!(air.finish(0, &mut Stats::default(), false, 150).is_empty());
    }
    #[test]
    fn floor_offset_and_half_duplex() {
        let mesh = Mesh::new(4, 4, 1, 0);
        let mut air = model();
        air.means.insert((0, 1), -140.);
        air.begin(0, &[1, 2], 0);
        assert!(!air.busy(1, 0));
        assert!(air.busy(2, 0));
        mesh.nodes[2].port.listening.set(false);
        air.step(&mesh.nodes, 0, 150);
        let mut stats = Stats::default();
        assert!(air.finish(0, &mut stats, false, 150).is_empty());
        assert_eq!((stats.rf.weak, stats.rf.half), (1, 1));
        air.ppm = 100.;
        air.max_ppm = 0.;
        air.begin(3, &[1], 150);
        air.step(&mesh.nodes, 150, 300);
        assert!(air.finish(3, &mut stats, false, 300).is_empty());
        assert_eq!(stats.rf.offset, 1);
    }

    #[test]
    fn delayed_sensing_and_late_preamble() {
        let mut air = model();
        air.sense_symbols = 2;
        air.late_lock = true;
        let mesh = Mesh::new(3, 3, 42, 0);
        air.begin(0, &[1], 0);
        assert!(!air.busy(1, 0));
        let ready = (2 * air.symbol).div_ceil(1000);
        assert!(air.busy(1, ready));
        mesh.nodes[1].port.listening.set(false);
        let late = 2 * air.symbol / 1000;
        air.step(&mesh.nodes, 0, late);
        mesh.nodes[1].port.listening.set(true);
        air.step(&mesh.nodes, late, 300);
        assert_eq!(air.finish(0, &mut Stats::default(), false, 300).len(), 1);
    }
    #[test]
    fn external_burst_blocks_equal_power_and_splits_clock() {
        let mut air = model();
        assert_eq!(air.boundary(1), u64::MAX);
        air.background = 1000;
        assert_eq!(air.boundary(250), 500);
        assert!(air.busy(1, 0));
        let mesh = Mesh::new(3, 3, 42, 0);
        air.begin(0, &[1], 0);
        air.step(&mesh.nodes, 0, 200);
        assert!(air.finish(0, &mut Stats::default(), false, 200).is_empty());
    }
}

#[test]
fn local_interference_changes_only_the_intended_receiver() {
    let mut a = Air::new(
        9,
        2,
        crate::app::config::AppConfig::generated_defaults([1; 32]).radio(),
    );
    a.load_external("10 0 1e-9 1\n15 1 1e-10 0\n20 0 0 0\n");
    assert_eq!(a.boundary(9), 10);
    assert_eq!(a.boundary(10), 15);
    assert!(a.busy(0, 10));
    assert!(!a.busy(1, 15));
    assert!(!a.busy(0, 20));
    assert_eq!(a.external(1, 15).0, 1e-10);
    assert_eq!(a.external(0, 9).0, 0.);
    assert_eq!(a.boundary(20), u64::MAX);
}
