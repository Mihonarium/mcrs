//! Local console only. No channel keys or time synchronization from the air.
use super::{AppContext, Packet, Platform, Storage};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    fmt::Write,
};
use mcrs_protocol::{Payload, RouteType};

struct Sample {
    data: Vec<u8>,
    rssi: i16,
    snr: i16,
    hops: usize,
    #[cfg(feature = "companion")]
    path_byte: u8,
}
#[derive(Default)]
pub(crate) struct Roof {
    channel: Cell<Option<u8>>,
    inbox: RefCell<VecDeque<Sample>>,
    coordination: Cell<Option<u8>>,
    local: RefCell<VecDeque<Sample>>,
    standby_until: Cell<u64>,
    dropped: Cell<u32>,
    pub access: Cell<Option<Window>>,
    postponed: Cell<u32>,
    recent: RefCell<Option<mcrs_protocol::SeenPacketCache>>,
    echoes: Cell<u32>,
}

#[derive(Clone, Copy)]
pub(crate) struct Window {
    start: u64,
    phase: u64,
    lifetime: u64,
    width: u64,
}
impl Window {
    pub(crate) fn new(start: u64, phase: u64, lifetime: u64) -> Option<Self> {
        (phase < 5000).then_some(Self {
            start,
            phase,
            lifetime,
            width: 1000,
        })
    }
    fn timed(start: u64, input: &str) -> Option<Self> {
        let mut parts = input.split_whitespace();
        let mut w = Self::new(start, parts.next()?.parse().ok()?, 90000)?;
        if let Some(ms) = parts.next() {
            w.width = ms.parse().ok()?;
        }
        (parts.next().is_none() && matches!(w.width, 750 | 1000 | 1250)).then_some(w)
    }
    // Hold forwards that would straddle the boundary. Never permanently
    // strand a packet that cannot fit in the 4 s forwarding interval.
    fn wait(self, now: u64, air: u32) -> u32 {
        let Some(elapsed) = now.checked_sub(self.start) else {
            return 0;
        };
        if elapsed >= self.lifetime {
            return 0;
        }
        let phase = (self.phase + elapsed % 5000) % 5000;
        let air = u64::from(air) + 30;
        if phase < self.width {
            (self.width - phase) as u32
        } else if air <= 4750 - self.width && phase + air > 5000 {
            (5000 + self.width - phase) as u32
        } else {
            0
        }
    }
}
impl Roof {
    #[cfg(feature = "companion")]
    pub(super) fn subscribe_public(&self, hash: u8) {
        self.channel.set(Some(hash));
    }
    #[cfg(feature = "companion")]
    pub(super) fn pop_public(&self) -> Option<(Vec<u8>, i16, u8)> {
        self.inbox
            .borrow_mut()
            .pop_front()
            .map(|s| (s.data, s.snr, s.path_byte))
    }
    #[cfg(test)]
    pub(crate) fn sim_standby(&self, channel: u8) {
        self.channel.set(Some(channel));
        self.standby_until.set(u64::MAX);
    }
    // Only redundant multi-hop group floods. Keep first-hop access for local clients.
    pub(super) fn standby(&self, p: &Packet, now: u64) -> bool {
        now < self.standby_until.get()
            && p.route_type == RouteType::Flood
            && matches!(&p.payload, Payload::GroupText(g) if Some(g.channel_hash)==self.channel.get())
            && p.normal_path().is_some_and(|path| path.hop_count() > 0)
    }

    pub(crate) fn guard(&self, on: bool) {
        let mut state = self.recent.borrow_mut();
        if !on {
            *state = None;
        } else if state.is_none() {
            *state = Some(mcrs_protocol::SeenPacketCache::new_with_capacity(
                600_000, 96,
            ));
        }
    }
    pub(super) fn remember(&self, p: &Packet, now: u64) {
        if p.route_type.is_flood()
            && matches!(p.payload, Payload::GroupText(_))
            && let Some(cache) = self.recent.borrow_mut().as_mut()
            && let Ok(sig) = p.dedup_signature()
        {
            cache.touch(sig, now);
        }
    }
    pub(super) fn echoed(&self, p: &Packet, sig: [u8; 8], now: u64) -> bool {
        let seen = matches!(p.payload, Payload::GroupText(_))
            && p.route_type.is_flood()
            && self
                .recent
                .borrow_mut()
                .as_mut()
                .is_some_and(|c| c.contains(sig, now));
        if seen {
            self.echoes.set(self.echoes.get().saturating_add(1));
        }
        seen
    }
    pub(super) fn enabled(&self) -> bool {
        self.channel.get().is_some()
    }
    pub(super) fn hold(&self, now: u64, air: u32) -> u32 {
        let ms = self.access.get().map_or(0, |w| w.wait(now, air));
        if ms > 0 {
            self.postponed.set(self.postponed.get().saturating_add(1))
        }
        ms
    }
    pub(super) fn receive(&self, p: &Packet, rssi: i16, snr: i16) {
        let Some(channel) = self.channel.get() else {
            return;
        };
        if p.route_type == RouteType::Direct
            && let Some(control) = self.coordination.get()
        {
            // Only zero-hop group packets are exposed. Keep the ordinary inbox independent.
            if p.normal_path().is_none_or(|path| path.hop_count() != 0) {
                return;
            }
            match &p.payload {
                Payload::GroupData(g) if g.channel_hash == control && g.ciphertext.len() == 64 => {}
                Payload::GroupText(g)
                    if g.channel_hash == channel
                        && !g.ciphertext.is_empty()
                        && g.ciphertext.len() <= 64
                        && g.ciphertext.len().is_multiple_of(16) => {}
                _ => return,
            }
            if let Ok(data) = p.encode() {
                let mut q = self.local.borrow_mut();
                if q.iter().any(|sample| sample.data == data) {
                    return;
                }
                if q.len() >= 8 {
                    q.pop_front();
                    self.dropped.set(self.dropped.get().saturating_add(1));
                }
                q.push_back(Sample {
                    data,
                    rssi,
                    snr,
                    #[cfg(feature = "companion")]
                    path_byte: p
                        .normal_path()
                        .and_then(|p| p.encoded_length_byte().ok())
                        .unwrap_or(0xff),
                    hops: p.normal_path().map_or(usize::MAX, |path| path.hop_count()),
                });
            }
            return;
        }
        let Payload::GroupText(g) = &p.payload else {
            return;
        };
        if p.route_type != RouteType::Flood
            || channel != g.channel_hash
            || g.ciphertext.is_empty()
            || !g.ciphertext.len().is_multiple_of(16)
        {
            return;
        }
        let mut data = alloc::vec![channel];
        data.extend_from_slice(&g.mac);
        data.extend_from_slice(&g.ciphertext);
        let mut q = self.inbox.borrow_mut();
        if q.iter().any(|sample| sample.data == data) {
            return;
        }
        if q.len() >= 8 {
            q.pop_front();
            self.dropped.set(self.dropped.get().saturating_add(1));
        }
        q.push_back(Sample {
            data,
            rssi,
            snr,
            #[cfg(feature = "companion")]
            path_byte: p
                .normal_path()
                .and_then(|p| p.encoded_length_byte().ok())
                .unwrap_or(0xff),
            hops: p.normal_path().map_or(usize::MAX, |path| path.hop_count()),
        });
    }
}
fn decode(s: &str) -> Option<Vec<u8>> {
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
fn valid(data: &[u8], channel: Option<u8>) -> bool {
    data.len() >= 21
        && data.len() <= 133
        && (data.len() - 5).is_multiple_of(16)
        && data[..2] == [0x15, 0]
        && Some(data[2]) == channel
        && Packet::decode(data).is_ok()
}
fn valid_local(data: &[u8], r: &Roof) -> bool {
    let (Some(channel), Some(control)) = (r.channel.get(), r.coordination.get()) else {
        return false;
    };
    if data.len() < 21 || data.len() > 69 || !(data.len() - 5).is_multiple_of(16) || data[1] != 0 {
        return false;
    }
    ((data[0] == 0x1a && data[2] == control && data.len() == 69)
        || (data[0] == 0x16 && data[2] == channel))
        && Packet::decode(data).is_ok()
}
pub(super) async fn command<P: Platform, S: Storage>(ctx: &AppContext<P, S>, arg: &str) -> String {
    let r = &ctx.control.roof;
    let now = ctx.platform.now_millis();
    if arg == "profile" {
        let boot = ctx.boot_radio;
        let (saved, repeat) = ctx.with_config(|c| (c.radio(), c.repeat_enabled())).await;
        let mut out = String::from("ROOF profile ");
        for b in ctx.public_key().await {
            let _ = write!(out, "{b:02x}");
        }
        let _ = write!(
            out,
            " {} {} {} {} {} {} {} {} {}",
            boot.receive_frequency_hz,
            boot.bandwidth.hz(),
            boot.coding_rate.denominator(),
            boot.spreading_factor.factor(),
            boot.transmit_power_dbm,
            saved.spreading_factor.factor(),
            saved.transmit_power_dbm,
            u8::from(saved != boot),
            u8::from(repeat)
        );
        return out;
    }
    if let Some(args) = arg.strip_prefix("tune ") {
        let mut args = args.split_ascii_whitespace();
        let (Some(sf @ (7 | 8)), Some(tx @ (14 | 18 | 22)), None) = (
            args.next().and_then(|s| s.parse::<u8>().ok()),
            args.next().and_then(|s| s.parse::<i32>().ok()),
            args.next(),
        ) else {
            return String::from("ROOF invalid");
        };
        let boot = ctx.boot_radio;
        let mut radio = boot;
        radio.spreading_factor = if sf == 7 {
            super::config::SpreadingFactor::Sf7
        } else {
            super::config::SpreadingFactor::Sf8
        };
        radio.transmit_power_dbm = tx;
        if radio == boot {
            return String::from("ROOF invalid");
        }
        return match ctx
            .update_config(|c| {
                if c.radio() != boot {
                    return Err(super::config::ConfigError::CannotReapplyProfile);
                }
                c.set_radio(radio)
            })
            .await
        {
            Ok(()) => String::from("ROOF staged"),
            Err(_) => String::from("ROOF invalid"),
        };
    }
    if arg == "standby" && r.channel.get().is_some() {
        r.standby_until.set(now.saturating_add(30000));
    } else if arg == "active" {
        r.standby_until.set(0);
    } else if arg == "off" {
        r.standby_until.set(0);
        r.guard(false);
        r.coordination.set(None);
        r.local.borrow_mut().clear();
        r.channel.set(None);
        r.inbox.borrow_mut().clear();
        r.access.set(None);
    } else if arg == "guard on" || arg == "guard off" {
        r.guard(arg == "guard on");
    } else if arg == "status" {
        return format!(
            "ROOF guard={} echoes={} channel={:?} dropped={} holds={} active={}",
            r.recent.borrow().is_some(),
            r.echoes.get(),
            r.channel.get(),
            r.dropped.get(),
            r.postponed.get(),
            r.access
                .get()
                .is_some_and(|w| now.saturating_sub(w.start) < w.lifetime)
        );
    } else if arg == "meter" {
        let s = ctx.status();
        let noise = s
            .noise_floor_dbm
            .map_or_else(|| String::from("na"), |v| format!("{v}"));
        return format!(
            "ROOF meter {} {} {} {} {}",
            s.uptime_millis,
            noise,
            s.tx_airtime_ms,
            s.rx_airtime_ms,
            r.dropped.get()
        );
    } else if arg == "load" {
        let s = ctx.status();
        return format!(
            "ROOF load {} {} {} {}",
            s.uptime_millis, s.tx_airtime_ms, s.rx_airtime_ms, s.outbound_queue_len
        );
    } else if matches!(arg, "poll" | "local" | "sample" | "direct") {
        let q = if matches!(arg, "local" | "direct") {
            &r.local
        } else {
            &r.inbox
        };
        let Some(frame) = q.borrow_mut().pop_front() else {
            return "ROOF empty".into();
        };
        let mut line = if matches!(arg, "sample" | "direct") {
            format!("ROOF sample {} {} {} ", frame.rssi, frame.snr, frame.hops)
        } else {
            String::from("ROOF rx ")
        };
        for byte in frame.data {
            let _ = write!(line, "{byte:02x}");
        }
        return line;
    } else if let Some(value) = arg.strip_prefix("open ")
        && value.len() == 2
        && let Ok(hash) = u8::from_str_radix(value, 16)
    {
        if r.channel.replace(Some(hash)) != Some(hash) {
            r.standby_until.set(0);
            r.inbox.borrow_mut().clear();
            r.coordination.set(None);
            r.local.borrow_mut().clear();
        }
    } else if let Some(value) = arg.strip_prefix("coord ")
        && value.len() == 2
        && r.channel.get().is_some()
        && let Ok(hash) = u8::from_str_radix(value, 16)
    {
        if r.coordination.replace(Some(hash)) != Some(hash) {
            r.local.borrow_mut().clear();
        }
    } else if arg == "access off" {
        r.access.set(None)
    } else if let Some(value) = arg.strip_prefix("access ")
        && let Some(w) = Window::timed(now, value)
    {
        r.access.set(Some(w));
    } else if let Some(data) = arg.strip_prefix("send ").and_then(decode)
        && (valid(&data, r.channel.get()) || valid_local(&data, r))
    {
        return if ctx.enqueue_outbound(data).is_ok() {
            "ROOF queued"
        } else {
            "ROOF full"
        }
        .into();
    } else {
        return "ROOF invalid".into();
    }
    "ROOF ok".into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only_when_enabled() {
        let r = Roof::default();
        r.channel.set(Some(7));
        let mut d = alloc::vec![0x1a, 0, 8, 0, 0];
        d.resize(69, 1);
        assert!(!valid_local(&d, &r));
        r.coordination.set(Some(8));
        assert!(valid_local(&d, &r));
        r.receive(&Packet::decode(&d).unwrap(), -92, 23);
        assert_eq!(r.local.borrow().len(), 1);
        let q = r.local.borrow();
        assert_eq!((q[0].rssi, q[0].snr, q[0].hops), (-92, 23, 0));
        drop(q);
        d[0] = 0x19;
        assert!(!valid_local(&d, &r));
        d[0] = 0x16;
        assert!(!valid_local(&d, &r));
        d[2] = 7;
        assert!(valid_local(&d, &r));
        d[1] = 1;
        assert!(!valid_local(&d, &r));
        assert_eq!(Window::timed(0, "0 750").unwrap().wait(800, 100), 0);
        assert_eq!(Window::timed(0, "0 1250").unwrap().wait(800, 100), 450);
        assert!(Window::timed(0, "0 4999").is_none());
    }
    #[test]
    fn boundaries() {
        let w = Window::new(3000, 4900, 90000).unwrap();
        assert_eq!(w.wait(3000, 100), 1100);
        assert_eq!(w.wait(3100, 250), 1000);
        assert_eq!(w.wait(4100, 250), 0);
        assert_eq!(w.wait(93000, 250), 0);
        assert_eq!(w.wait(7900, 5000), 0);
        assert!(Window::new(0, 5000, 1).is_none());
    }
    #[test]
    fn exact_frame_and_inbox() {
        let r = Roof::default();
        let mut d = alloc::vec![0x15, 0, 42, 0, 0];
        d.resize(21, 1);
        let p = Packet::decode(&d).unwrap();
        let sig = p.dedup_signature().unwrap();
        r.remember(&p, 0);
        assert!(!r.echoed(&p, sig, 19000));
        r.guard(true);
        r.remember(&p, 0);
        assert!(r.echoed(&p, sig, 19000));
        assert!(!r.echoed(&p, sig, 600001));
        r.guard(false);
        assert!(!valid(&d, None));
        assert!(valid(&d, Some(42)));
        assert!(!valid(&d[..20], Some(42)));
        r.receive(&Packet::decode(&d).unwrap(), -92, 23);
        assert!(r.inbox.borrow().is_empty());
        r.channel.set(Some(42));
        r.standby_until.set(30000);
        assert!(!r.standby(&p, 1));
        let mut relayed = d.clone();
        relayed[1] = 1;
        relayed.insert(2, 9);
        let relayed = Packet::decode(&relayed).unwrap();
        assert!(r.standby(&relayed, 29999));
        assert!(!r.standby(&relayed, 30000));
        r.channel.set(Some(41));
        assert!(!r.standby(&relayed, 1));
        r.channel.set(Some(42));
        for i in 0..9 {
            d[5] = i;
            let p = Packet::decode(&d).unwrap();
            r.receive(&p, -91, -7);
            r.receive(&p, -91, -7);
        }
        assert_eq!(r.inbox.borrow().len(), 8);
        assert_eq!(r.dropped.get(), 1);
        d[0] = 0x16;
        assert!(!valid(&d, Some(42)));
    }
}
