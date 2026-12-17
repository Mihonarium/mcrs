//! Local console only. No channel keys or time synchronization from the air.
use super::{AppContext, Packet, Platform, Storage};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::{
    cell::{Cell, RefCell},
    fmt::Write,
};
use mcrs_protocol::{Payload, RouteType};

#[derive(Default)]
pub(crate) struct Roof {
    channel: Cell<Option<u8>>,
    inbox: RefCell<VecDeque<Vec<u8>>>,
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
}
impl Window {
    pub(crate) fn new(start: u64, phase: u64, lifetime: u64) -> Option<Self> {
        (phase < 5000).then_some(Self {
            start,
            phase,
            lifetime,
        })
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
        if phase < 1000 {
            (1000 - phase) as u32
        } else if air <= 3750 && phase + air > 5000 {
            (6000 - phase) as u32
        } else {
            0
        }
    }
}
impl Roof {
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
    pub(super) fn receive(&self, p: &Packet) {
        let Some(channel) = self.channel.get() else {
            return;
        };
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
        if q.contains(&data) {
            return;
        }
        if q.len() >= 8 {
            q.pop_front();
            self.dropped.set(self.dropped.get().saturating_add(1));
        }
        q.push_back(data);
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
        && data.len() <= 69
        && (data.len() - 5).is_multiple_of(16)
        && data[..2] == [0x15, 0]
        && Some(data[2]) == channel
        && Packet::decode(data).is_ok()
}
pub(super) fn command<P: Platform, S: Storage>(ctx: &AppContext<P, S>, arg: &str) -> String {
    let r = &ctx.control.roof;
    let now = ctx.platform.now_millis();
    if arg == "off" {
        r.guard(false);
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
    } else if arg == "poll" {
        let Some(frame) = r.inbox.borrow_mut().pop_front() else {
            return "ROOF empty".into();
        };
        let mut line = String::from("ROOF rx ");
        for byte in frame {
            let _ = write!(line, "{byte:02x}");
        }
        return line;
    } else if let Some(value) = arg.strip_prefix("open ")
        && value.len() == 2
        && let Ok(hash) = u8::from_str_radix(value, 16)
    {
        if r.channel.replace(Some(hash)) != Some(hash) {
            r.inbox.borrow_mut().clear();
        }
    } else if arg == "access off" {
        r.access.set(None)
    } else if let Some(value) = arg.strip_prefix("access ")
        && let Ok(phase) = value.parse()
        && let Some(w) = Window::new(now, phase, 90000)
    {
        r.access.set(Some(w));
    } else if let Some(data) = arg.strip_prefix("send ").and_then(decode)
        && valid(&data, r.channel.get())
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
        r.receive(&Packet::decode(&d).unwrap());
        assert!(r.inbox.borrow().is_empty());
        r.channel.set(Some(42));
        for i in 0..9 {
            d[5] = i;
            let p = Packet::decode(&d).unwrap();
            r.receive(&p);
            r.receive(&p);
        }
        assert_eq!(r.inbox.borrow().len(), 8);
        assert_eq!(r.dropped.get(), 1);
        d[0] = 0x16;
        assert!(!valid(&d, Some(42)));
    }
}
