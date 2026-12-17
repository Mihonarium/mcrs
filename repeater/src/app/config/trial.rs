//! A trial rides in a comment on the existing atomic configuration file.
//! All normal readers (including pre-boot and older firmware) see the fallback.
use super::{
    APP_CONFIG_KEY, APP_CONFIG_MAX_LEN, AppConfig, RadioConfig, StoredAppConfig, encode_config_text,
};
use crate::{
    app::{AppContext, cli::parse_radio_config},
    platform::{Platform, Storage},
};
use alloc::{format, string::String};
use embedded_hal_async::delay::DelayNs;

pub(super) const MARKER: &str = "# radio-try-v1 ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RadioTrial {
    Idle,
    Staged,
    Active(u32),
}

pub(super) fn parse(input: &str, current: RadioConfig) -> Option<(u32, RadioConfig)> {
    if input.contains(['\r', '\n']) {
        return None;
    }
    let (seconds, params) = input.split_once(' ')?;
    let seconds = seconds
        .parse::<u32>()
        .ok()
        .filter(|s| (60..=3600).contains(s))?;
    let candidate = parse_radio_config(params.trim(), current)?;
    candidate.validate().ok()?;
    Some((seconds, candidate))
}

impl RadioTrial {
    fn remaining(self, elapsed_ms: u64) -> Option<u64> {
        match self {
            Self::Active(seconds) => Some((u64::from(seconds) * 1000).saturating_sub(elapsed_ms)),
            _ => None,
        }
    }
}

impl AppConfig {
    fn trial_command(
        &mut self,
        command: &str,
        boot_radio: RadioConfig,
        elapsed_ms: u64,
        storage: &mut impl Storage,
    ) -> String {
        if command == "radio trial" {
            return match self.trial {
                RadioTrial::Idle => String::from("No radio trial"),
                RadioTrial::Staged => String::from("Staged - reboot to try or radio cancel"),
                RadioTrial::Active(_) => format!(
                    "Trial: {}s remaining",
                    self.trial.remaining(elapsed_ms).unwrap_or(0).div_ceil(1000)
                ),
            };
        }
        if command == "radio confirm" || command == "radio cancel" {
            let confirming = command == "radio confirm";
            if confirming && !matches!(self.trial.remaining(elapsed_ms), Some(ms) if ms > 0) {
                return String::from("Error - no active trial to confirm");
            }
            if !confirming && self.trial != RadioTrial::Staged {
                return String::from("Error - no staged trial; reboot to end an active trial");
            }
            return match self.save(storage) {
                Ok(()) => {
                    self.trial = RadioTrial::Idle;
                    String::from(if confirming {
                        "OK - confirmed"
                    } else {
                        "OK - cancelled"
                    })
                }
                Err(e) => format!("Error - save failed: {e:?}"),
            };
        }
        if self.trial != RadioTrial::Idle {
            return String::from("Error - radio trial in progress");
        }
        if self.radio() != boot_radio {
            return String::from("Error - reboot to apply saved radio first");
        }
        let Some(input) = command
            .strip_prefix("radio try ")
            .filter(|s| parse(s, boot_radio).is_some())
        else {
            return String::from("Error - use radio try <60..3600 seconds> <MHz,kHz,SF,CR>");
        };
        let mut data = format!("{MARKER}{input}\n").into_bytes();
        data.extend_from_slice(&encode_config_text(&StoredAppConfig::from_app_config(self)));
        if data.len() > APP_CONFIG_MAX_LEN {
            return String::from("Error - config too large for trial");
        }
        match storage.write_atomic(APP_CONFIG_KEY, &data) {
            Ok(()) => {
                self.trial = RadioTrial::Staged;
                String::from("OK - reboot to try, then radio confirm")
            }
            Err(e) => format!("Error - staging failed: {e:?}"),
        }
    }
}

impl<P: Platform, S: Storage> AppContext<P, S> {
    fn elapsed_ms(&self) -> u64 {
        self.platform
            .now_millis()
            .saturating_sub(self.started_at_ms)
    }

    pub(crate) async fn radio_trial_command(&self, command: &str) -> String {
        let mut config = self.config.lock().await;
        let mut storage = self.storage.lock().await;
        config.trial_command(command, self.boot_radio, self.elapsed_ms(), &mut *storage)
    }

    // Separate from the radio task so failed initialization also times out.
    pub(crate) async fn watch_radio_trial(&self) {
        loop {
            let remaining = self
                .with_config(|config| config.trial.remaining(self.elapsed_ms()))
                .await;
            match remaining {
                None => return,
                Some(0) => self.platform.reboot(),
                Some(ms) => self.platform.delay().delay_ms(ms as u32).await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::storage::Error;
    use alloc::vec::Vec;

    const TRY: &str = "radio try 300 869.525,62.5,8,6";

    #[derive(Default)]
    struct Flash {
        data: Vec<u8>,
        fail: bool,
    }

    impl Storage for Flash {
        fn read(&mut self, key: &str, buffer: &mut [u8]) -> Result<usize, Error> {
            assert_eq!(key, APP_CONFIG_KEY);
            if self.data.is_empty() {
                return Err(Error::NotFound);
            }
            buffer[..self.data.len()].copy_from_slice(&self.data);
            Ok(self.data.len())
        }

        fn write_atomic(&mut self, key: &str, data: &[u8]) -> Result<(), Error> {
            assert_eq!(key, APP_CONFIG_KEY);
            if self.fail {
                return Err(Error::Io);
            }
            self.data = data.to_vec();
            Ok(())
        }
    }

    fn boot(flash: &mut Flash) -> AppConfig {
        AppConfig::load_or_create(flash, AppConfig::generated_defaults([7; 32]))
    }

    fn stage(flash: &mut Flash) -> RadioConfig {
        let mut config = boot(flash);
        let original = config.radio();
        assert!(
            config
                .trial_command(TRY, original, 0, flash)
                .starts_with("OK")
        );
        assert_eq!(config.trial, RadioTrial::Staged);
        assert_eq!(config.radio(), original);
        assert!(
            config
                .trial_command("radio confirm", original, 1, flash)
                .starts_with("Error")
        );
        original
    }

    #[test]
    fn reset_before_confirmation_restores_original_even_if_radio_never_started() {
        let mut flash = Flash::default();
        let original = stage(&mut flash);
        let config = boot(&mut flash);
        assert_eq!(config.radio().receive_frequency_hz, 869_525_000);
        assert_eq!(config.trial.remaining(299_999), Some(1));
        assert_eq!(config.trial.remaining(300_000), Some(0));
        let restored = boot(&mut flash);
        assert_eq!(restored.radio(), original);
        assert_eq!(restored.trial, RadioTrial::Idle);
    }

    #[test]
    fn only_timely_confirmation_commits_candidate() {
        for elapsed in [299_999, 300_000, 300_001] {
            let mut flash = Flash::default();
            let original = stage(&mut flash);
            let mut config = boot(&mut flash);
            let candidate = config.radio();
            let result = config.trial_command("radio confirm", candidate, elapsed, &mut flash);
            let timely = elapsed < 300_000;
            assert_eq!(result.starts_with("OK"), timely);
            assert_eq!(
                boot(&mut flash).radio(),
                if timely { candidate } else { original }
            );
        }
    }

    #[test]
    fn write_failures_never_promote_the_candidate() {
        let mut flash = Flash::default();
        let original = stage(&mut flash);
        flash.fail = true;
        let mut config = boot(&mut flash);
        assert_eq!(config.radio(), original);
        assert_eq!(config.trial, RadioTrial::Staged);
        flash.fail = false;
        assert!(
            config
                .trial_command("radio cancel", original, 0, &mut flash)
                .starts_with("OK")
        );
        assert_eq!(boot(&mut flash).radio(), original);

        stage(&mut flash);
        let mut config = boot(&mut flash);
        flash.fail = true;
        assert!(
            config
                .trial_command("radio confirm", config.radio(), 20, &mut flash)
                .starts_with("Error")
        );
        assert_eq!(config.trial, RadioTrial::Active(300));
        assert_eq!(boot(&mut flash).radio(), original);
    }

    #[test]
    fn invalid_or_unsaved_settings_cannot_replace_fallback() {
        let mut flash = Flash::default();
        let mut config = boot(&mut flash);
        let original = config.radio();
        let before = flash.data.clone();
        for command in [
            "radio try 59 869.525,62.5,8,6",
            "radio try 3601 869.525,62.5,8,6",
            "radio try 300 1,62.5,8,6",
            "radio try 60 869.525,62.5,8,6\n",
        ] {
            assert!(
                config
                    .trial_command(command, original, 0, &mut flash)
                    .starts_with("Error")
            );
        }
        config
            .set_radio(RadioConfig {
                receive_frequency_hz: original.receive_frequency_hz + 1,
                ..original
            })
            .unwrap();
        assert!(
            config
                .trial_command(TRY, original, 0, &mut flash)
                .starts_with("Error")
        );
        assert_eq!(flash.data, before);
    }
}
