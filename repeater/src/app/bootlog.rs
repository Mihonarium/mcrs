//! A small journal of checkpoints, not a write on every boot or radio event.
use super::AppContext;
use crate::platform::{Platform, Storage, storage::Error};
use alloc::{format, string::String};
use core::cell::Cell;

const KEY: &str = "bootlog.v1";
const HISTORY: usize = 3;
const MAX_LINE: usize = 160;
const FIRST_MS: u64 = 5 * 60_000;
const INTERVAL_MS: u64 = 6 * 60 * 60_000;

pub(super) struct BootLog {
    // Frozen at startup. Repeated checkpoints replace this boot's record.
    previous: String,
    reset: Option<u32>,
    next_ms: Cell<u64>,
    pub last_rx: Cell<Option<u32>>,
    pub last_tx: Cell<Option<u32>>,
    pub saves: Cell<u32>,
    min_mv: Cell<Option<u16>>,
}

impl BootLog {
    pub fn load(storage: &mut impl Storage, reset: Option<u32>) -> Self {
        let mut buf = [0; HISTORY * (MAX_LINE + 1)];
        let previous = match storage.read(KEY, &mut buf) {
            Ok(n) => buf
                .get(..n)
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
                .filter(|s| {
                    s.lines().count() <= HISTORY
                        && s.lines().all(|line| {
                            line.starts_with("fw=")
                                && line.len() <= MAX_LINE
                                && line.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                        })
                })
                .unwrap_or_default()
                .into(),
            Err(Error::NotFound) => String::new(),
            Err(_) => {
                defmt::warn!("Boot log read failed");
                String::new()
            }
        };
        Self {
            previous,
            reset,
            next_ms: Cell::new(FIRST_MS),
            last_rx: Cell::new(None),
            last_tx: Cell::new(None),
            saves: Cell::new(0),
            min_mv: Cell::new(None),
        }
    }

    fn due(&self, uptime_ms: u64, mv: Option<u16>, warning_mv: u16) -> bool {
        if let Some(mv) = mv {
            self.min_mv
                .set(Some(mv.min(self.min_mv.get().unwrap_or(mv))));
        }
        if uptime_ms < self.next_ms.get() || mv.is_some_and(|mv| mv <= warning_mv) {
            return false;
        }
        // Advance even after a failed write, to bound flash traffic.
        self.next_ms.set(uptime_ms.saturating_add(INTERVAL_MS));
        true
    }

    fn line(&self, uptime: u64, errors: u32) -> String {
        fn value(n: Option<u32>) -> String {
            n.map_or_else(|| String::from("-"), |n| format!("{n}"))
        }
        format!(
            "fw={:.24} reset={} up={} minmv={} rx={} tx={} err={} saves={}",
            crate::VERSION,
            value(self.reset),
            uptime,
            value(self.min_mv.get().map(u32::from)),
            value(self.last_rx.get()),
            value(self.last_tx.get()),
            errors,
            self.saves.get()
        )
    }

    fn save(&self, storage: &mut impl Storage, mut line: String) -> Result<(), Error> {
        for old in self.previous.lines().take(HISTORY - 1) {
            line.push('\n');
            line.push_str(old);
        }
        storage.write_atomic(KEY, line.as_bytes())
    }
}

impl<P: Platform, S: Storage> AppContext<P, S> {
    fn live_checkpoint(&self) -> String {
        let status = self.status();
        self.bootlog
            .line(status.uptime_seconds, status.packet_errors)
    }

    pub(super) fn bootlog_text(&self, command: &str) -> String {
        if command == "bootlog" {
            return self.live_checkpoint();
        }
        let Some(index) = command
            .strip_prefix("bootlog ")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| (1..=HISTORY).contains(n))
        else {
            return "Error: expected bootlog [1-3]".into();
        };
        self.bootlog
            .previous
            .lines()
            .nth(index - 1)
            .unwrap_or("No checkpoint")
            .into()
    }

    pub(super) async fn checkpoint(&self, mv: Option<u16>, warning_mv: u16) {
        let uptime_ms = self
            .platform
            .now_millis()
            .saturating_sub(self.started_at_ms);
        if self.bootlog.due(uptime_ms, mv, warning_mv) {
            let mut storage = self.storage.lock().await;
            if self
                .bootlog
                .save(&mut *storage, self.live_checkpoint())
                .is_err()
            {
                defmt::warn!("Boot log write failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Flash(String);

    impl Storage for Flash {
        fn read(&mut self, key: &str, buffer: &mut [u8]) -> Result<usize, Error> {
            assert_eq!(key, KEY);
            if self.0.is_empty() {
                return Err(Error::NotFound);
            }
            buffer[..self.0.len()].copy_from_slice(self.0.as_bytes());
            Ok(self.0.len())
        }
        fn write_atomic(&mut self, key: &str, data: &[u8]) -> Result<(), Error> {
            assert_eq!(key, KEY);
            self.0 = core::str::from_utf8(data).unwrap().into();
            Ok(())
        }
    }

    #[test]
    fn checkpoints_replace_then_rotate_across_boots() {
        let mut flash = Flash::default();
        for reset in 1..=5 {
            let log = BootLog::load(&mut flash, Some(reset));
            log.save(&mut flash, log.line(300, 0)).unwrap();
            log.save(&mut flash, log.line(21900, 2)).unwrap();
        }
        let log = BootLog::load(&mut flash, None);
        assert_eq!(log.previous.lines().count(), HISTORY);
        for (line, reset) in log.previous.lines().zip([5, 4, 3]) {
            assert!(line.contains(&format!("reset={reset} up=21900")));
        }
    }

    #[test]
    fn bounds_writes_and_tracks_lowest_known_voltage() {
        let log = BootLog::load(&mut Flash::default(), None);
        assert!(!log.due(FIRST_MS - 1, Some(3650), 0));
        assert!(log.due(FIRST_MS, None, 0));
        assert!(!log.due(FIRST_MS + INTERVAL_MS - 1, Some(3800), 0));
        assert!(log.due(FIRST_MS + INTERVAL_MS, None, 0));
        assert!(log.line(99, 0).contains("minmv=3650 rx=- tx=-"));
        assert!(log.due(9 * INTERVAL_MS, Some(3500), 0));
        assert!(!log.due(9 * INTERVAL_MS, None, 0));
        assert!(!log.due(10 * INTERVAL_MS, Some(2920), 3000));
        assert_eq!(log.min_mv.get(), Some(2920));
        assert!(log.due(10 * INTERVAL_MS, Some(3500), 3000));
    }

    #[test]
    fn malformed_history_is_ignored() {
        let mut flash = Flash("fw=1\x1b[2J".into());
        assert!(BootLog::load(&mut flash, None).previous.is_empty());
    }
}
