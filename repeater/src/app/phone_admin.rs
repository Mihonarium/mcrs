//! Local command 66. This is deliberately a much smaller authority than serial.
//! No flash writes, reboot, credentials, arbitrary commands or identity access.
use super::{AppContext, LoopDetection, Platform, Storage, cli, config, congestion, periodic};
use alloc::{string::String, vec, vec::Vec};
use sha2::{Digest, Sha256};

pub const fn verifier(hex: &str) -> [u8; 32] {
    let s = hex.as_bytes();
    assert!(
        s.len() == 64,
        "admin verifier must be 64 lowercase hex digits"
    );
    let mut out = [0; 32];
    let mut i = 0;
    while i < 64 {
        let v = match s[i] {
            b'0'..=b'9' => s[i] - b'0',
            b'a'..=b'f' => s[i] - b'a' + 10,
            _ => panic!("bad admin verifier"),
        };
        out[i / 2] = out[i / 2] * 16 + v;
        i += 1;
    }
    out
}

#[derive(Default)]
pub struct Admin {
    until: u64,
    blocked_until: u64,
    failures: u8,
    remaining: String,
}
impl Admin {
    pub fn lock(&mut self) {
        self.until = 0;
        self.remaining.clear();
    }
    pub fn allowed(&self, now: u64) -> bool {
        now < self.until
    }
    fn unlock(&mut self, now: u64, token: &str, expected: &[u8; 32]) -> bool {
        self.lock();
        if now < self.blocked_until {
            return false;
        }
        if token.len() == 64
            && token.bytes().all(|b| b.is_ascii_hexdigit())
            && Sha256::digest(token.as_bytes())[..] == expected[..]
        {
            self.failures = 0;
            self.until = now.saturating_add(120000);
            return true;
        }
        self.failures = self.failures.saturating_add(1);
        self.blocked_until = now.saturating_add(1000u64 << self.failures.min(6));
        false
    }
    pub async fn execute<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        raw: &[u8],
        limit: usize,
        expected: &[u8; 32],
    ) -> Vec<u8> {
        if limit < 20
            || raw.len() > 243
            || raw.is_empty()
            || raw.iter().any(|b| b.is_ascii_control())
        {
            return vec![1, 6];
        }
        let Ok(cmd) = core::str::from_utf8(raw) else {
            return vec![1, 6];
        };
        let now = ctx.platform.now_millis();
        if cmd == "lock" {
            self.lock();
            return reply("Locked");
        }
        if let Some(token) = cmd.strip_prefix("unlock ") {
            return if self.unlock(now, token, expected) {
                reply("OK 120s")
            } else {
                reply("Locked")
            };
        }
        if !self.allowed(now) {
            self.lock();
            return reply("Locked");
        }
        if cmd != "more" {
            self.remaining = run(ctx, cmd).await;
        }
        let n = self.remaining.floor_char_boundary(limit - 1);
        if n == self.remaining.len() {
            let out = reply(&self.remaining);
            self.remaining.clear();
            return out;
        }
        let n = self.remaining.floor_char_boundary(limit - 8);
        let mut page = reply(&self.remaining[..n]);
        page.extend(b"\n[more]");
        self.remaining.drain(..n);
        page
    }
}
fn reply(text: &str) -> Vec<u8> {
    let mut v = vec![29];
    v.extend(text.as_bytes());
    v
}

async fn run<P: Platform, S: Storage>(ctx: &AppContext<P, S>, cmd: &str) -> String {
    #[cfg(feature = "phone-room")]
    if matches!(cmd, "room status" | "room advert") {
        return ctx
            .phone
            .borrow()
            .as_ref()
            .map(|a| a.room_command(ctx, cmd))
            .unwrap_or_default();
    }
    if let Some(setting) = cmd.strip_prefix("set ") {
        let mut cfg = ctx.config.lock().await;
        let prior = periodic::intervals(&cfg);
        if apply(&mut cfg, setting).is_none() {
            return "Denied or invalid".into();
        }
        ctx.control.mode.set(cfg.congestion());
        if periodic::intervals(&cfg) != prior {
            ctx.periodic_changed.signal(())
        }
        return "OK (until reboot)".into();
    }
    // Pass only exact read commands to the existing formatter. Never delegate
    // broad prefixes such as "get", nor reinterpret an arbitrary user string.
    if !matches!(
        cmd,
        "board"
            | "ver"
            | "version"
            | "status"
            | "neighbors"
            | "neighbours"
            | "radio"
            | "clock"
            | "identity"
            | "id"
            | "lowvoltage"
            | "get public.key"
            | "get status"
            | "get radio"
            | "get name"
            | "get tx"
            | "get dutycycle"
            | "get freq"
            | "get radio.rxgain"
            | "get flood.max.unscoped"
            | "get flood.max.advert"
            | "get repeat"
            | "get advert.interval"
            | "get flood.advert.interval"
            | "get lowvoltage.enabled"
            | "get lowvoltage.sleep"
            | "get lowvoltage.wake"
            | "get lowvoltage.interval"
            | "get sensor.interval"
            | "get path.hash.mode"
            | "get tier"
            | "get multi.acks"
            | "get congestion"
            | "get congestion.stats"
            | "get congestion.timing"
            | "get flood.defer"
            | "get loop.detect"
    ) {
        return "Denied".into();
    }
    cli::handle_privileged_tcp_command(cmd, ctx)
        .await
        .map(|r| r.text)
        .unwrap_or_default()
}
fn apply(cfg: &mut config::AppConfig, setting: &str) -> Option<()> {
    let (key, value) = setting.split_once(' ')?;
    match key {
        "name" => cfg.set_node_name(value).ok()?,
        "repeat" => cfg.set_repeat_enabled(config::parse_repeat(value)?),
        "multi.acks" => cfg.set_multi_acks(config::parse_repeat(value)?),
        "flood.defer" => cfg.set_flood_defer(config::parse_repeat(value)?),
        "loop.detect" => cfg.set_loop_detection(LoopDetection::parse(value)?),
        "congestion" => cfg.set_congestion(congestion::Mode::parse(value)?),
        "flood.max.unscoped" => cfg
            .set_flood_max_unscoped_hops(config::parse_flood_max_hops(value)?)
            .ok()?,
        "flood.max.advert" => cfg
            .set_flood_max_advert_hops(config::parse_flood_max_hops(value)?)
            .ok()?,
        "path.hash.mode" => cfg
            .set_path_hash_mode(config::parse_path_hash_mode(value)?)
            .ok()?,
        "tier" => cfg.set_tier(value.parse().ok()?).ok()?,
        "advert.interval" => cfg.set_advert_interval_minutes(value.parse::<u16>().ok()?.into()),
        "flood.advert.interval" => {
            cfg.set_flood_advert_interval_hours(value.parse::<u16>().ok()?.into())
        }
        "sensor.interval" => cfg.set_sensor_interval_minutes(value.parse::<u16>().ok()?.into()),
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::crypto::tests::{TestPlatform, ready};
    #[test]
    fn admin_is_scoped_timed_and_never_a_serial_shell() {
        let ctx = AppContext::new(
            TestPlatform,
            config::AppConfig::generated_defaults([1; 32]),
            crate::platform::NoStorage,
        );
        let mut admin = Admin::default();
        let token = "a".repeat(64);
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let call = |a: &mut Admin, s: &str| ready(a.execute(&ctx, s.as_bytes(), 244, &hash));
        assert_eq!(call(&mut admin, "set repeat off"), reply("Locked"));
        assert!(!admin.unlock(0, &"b".repeat(64), &hash));
        admin.lock();
        assert!(!admin.unlock(100, &token, &hash));
        assert!(admin.unlock(2000, &token, &hash));
        assert!(!admin.allowed(122000));
        admin.lock();
        let mut admin = Admin::default();
        assert_eq!(
            call(&mut admin, &alloc::format!("unlock {token}")),
            reply("OK 120s")
        );
        assert_eq!(
            call(&mut admin, "set congestion guard"),
            reply("OK (until reboot)")
        );
        assert_eq!(call(&mut admin, "get congestion"), reply("> guard"));
        assert_eq!(
            call(&mut admin, "set repeat off"),
            reply("OK (until reboot)")
        );
        assert!(!ready(ctx.with_config(|c| c.repeat_enabled())));
        assert_eq!(
            call(&mut admin, "set repeat nope"),
            reply("Denied or invalid")
        );
        assert_eq!(call(&mut admin, "get name\nreboot"), [1, 6]);
        for cmd in [
            "get password",
            "get prv.key",
            "export config all",
            "reboot",
            "ota start",
            "erase config",
            "get wifi.pass",
            "set password x",
            "set tx 22",
            "set acl x admin",
        ] {
            assert!(call(&mut admin, cmd)[1..].starts_with(b"Denied"));
        }
        let short = ready(admin.execute(&ctx, b"status", 20, &hash));
        assert!(short.len() <= 20 && short.ends_with(b"[more]"));
        assert!(call(&mut admin, "more").len() > 1);
        admin.lock();
        assert_eq!(call(&mut admin, "status"), reply("Locked"));
        assert_eq!(ctx.status().outbound_queue_len, 0);
    }
}
