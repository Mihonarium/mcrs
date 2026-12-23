//! Stock companion requests to known contacts, including room catch-up.
use super::*;

use mcrs_protocol::{TracePath, TracePayload};
const MAX_PENDING: usize = 8;
pub(super) struct Trace {
    payload: TracePayload,
    expires: u64,
}
pub(super) struct Request {
    pub peer: Key,
    pub(super) kind: u8,
    tag: u32,
    pub(super) expires: u64,
}
pub(super) struct Session {
    pub peer: Key,
    pub(super) telemetry: Option<([u8; 4], u64)>,
    period: u64,
    next: u64,
    expires: u64,
    ack: Option<[u8; 4]>,
}

impl Companion {
    fn unique<P: Platform>(&mut self, platform: &P) -> u32 {
        self.serial = platform.now_seconds().max(self.serial.saturating_add(1));
        self.serial
    }
    pub(super) fn request<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        kind: u8,
        key: &[u8],
        extra: &[u8],
    ) -> Reply {
        let now = ctx.platform.now_millis();
        let idx = self.contact(key).ok_or(UNKNOWN)?;
        self.pending.retain(|r| r.expires > now);
        self.sessions.retain(|s| s.expires > now);
        // A login reply has a server clock rather than an echoed request tag.
        // Serialize per peer so that it cannot replace a pending status reply.
        if self.pending.len() >= MAX_PENDING || self.pending.iter().any(|r| r.peer == key) {
            return Err(4);
        }
        if kind == 26
            && !self.sessions.iter().any(|s| s.peer == key)
            && self.sessions.len() + self.pending.iter().filter(|r| r.kind == 26).count()
                >= MAX_PENDING
        {
            return Err(FULL);
        }
        let remember = matches!(kind, 26 | 57 | 2) && !self.managed.iter().any(|k| k == key);
        if remember && self.managed.len() >= CONTACTS.min(40) {
            return Err(FULL);
        }
        let tag = self.unique(&ctx.platform);
        let c = &self.contacts[idx];
        let mut body = tag.to_le_bytes().to_vec();
        let payload = match kind {
            26 | 57 => {
                if kind == 26 {
                    if extra.len() > 15 || extra.contains(&0) {
                        return Err(INVALID);
                    }
                    if c.record[33] == 3 {
                        body.extend(c.since.to_le_bytes())
                    }
                }
                body.extend(extra);
                if body.len() > 144 {
                    return Err(INVALID);
                }
                let (mac, ciphertext) = crypto::encrypt_payload(&c.secret, &body).ok_or(INVALID)?;
                Payload::AnonymousRequest(mcrs_protocol::AnonymousRequestPayload {
                    destination_hash: key[0],
                    sender_pubkey: *self.id.public_key(),
                    mac,
                    ciphertext,
                })
            }
            2 => {
                if extra.len() < 14
                    || extra.len() > 173
                    || extra[13..].contains(&0)
                    || core::str::from_utf8(&extra[13..]).is_err()
                {
                    return Err(INVALID);
                }
                body.push((extra[1] << 2) | (extra[2] & 3));
                body.extend(&extra[13..]);
                Payload::TextMessage(encrypted(c, self.id.public_key()[0], &body).ok_or(INVALID)?)
            }
            _ => {
                if kind == 50 {
                    if extra.len() > 168 {
                        return Err(INVALID);
                    }
                    body.extend(extra)
                } else {
                    body.extend([
                        if kind == 27 { 1 } else { 3 },
                        if kind == 52 { 254 } else { 0 },
                        0,
                        0,
                        0,
                    ]);
                    body.extend(ctx.platform.random_u32().to_le_bytes())
                }
                Payload::Request(encrypted(c, self.id.public_key()[0], &body).ok_or(INVALID)?)
            }
        };
        let path = if kind == 52 { None } else { c.path() };
        let flood = path.is_none();
        let packet = self.scoped(wire(payload, path, self.path_mode).ok_or(INVALID)?)?;
        let ms = 12000u32.max(self.radio.packet_airtime_ms(packet.len()) * 16);
        ctx.enqueue_outbound(packet).map_err(|_| FULL)?;
        if kind == 50
            && let Some(s) = self.sessions.iter_mut().find(|s| s.peer == key)
        {
            match extra {
                [8, a, b, c, d, e, f, ..] => {
                    s.telemetry = Some((
                        [*a, *b, *c, *d],
                        now + 1000 * u64::from(u16::from_le_bytes([*e, *f]).min(3600)),
                    ))
                }
                [9, ..] => s.telemetry = None,
                _ => {}
            }
        }
        if remember {
            self.managed.push(*c.key())
        }
        let mut result = vec![6, flood as u8];
        match kind {
            26 => result.extend(&key[..4]),
            2 => result.extend([0; 4]),
            _ => result.extend(tag.to_le_bytes()),
        }
        result.extend(ms.to_le_bytes());
        self.pending.push(Request {
            kind,
            peer: *c.key(),
            tag,
            expires: now + u64::from(ms).clamp(12000, 120000),
        });
        Ok(result)
    }
    pub(super) fn response(
        &mut self,
        peer: Key,
        data: &[u8],
        path: Option<(&Path, &Path)>,
        now: u64,
    ) -> bool {
        if data.len() >= 8
            && self.sessions.iter().any(|s| {
                s.peer == peer
                    && s.expires > now
                    && s.telemetry
                        .is_some_and(|(tag, end)| end > now && tag == data[..4])
            })
            && !self
                .pending
                .iter()
                .any(|q| q.peer == peer && q.tag == stamp(&data[..4]))
        {
            let mut frame = vec![0x8c, 0];
            frame.extend(data);
            self.push(frame);
            return true;
        }
        let Some(index) = self.pending.iter().position(|r| r.peer == peer) else {
            return false;
        };
        let req = &self.pending[index];
        if req.kind == 2
            || data.len() < 5
            || req.peer != peer
            || req.expires <= now
            || (req.kind != 26 && stamp(&data[..4]) != req.tag)
        {
            return false;
        }
        let mut frame = vec![0, 0];
        frame.extend(&peer[..6]);
        match req.kind {
            26 => {
                self.sessions.retain(|s| s.peer != peer);
                let mut period = 0;
                if data.get(4..6) == Some(b"OK") {
                    frame[0] = 0x85
                } else if data[4] == 0 && data.len() >= 13 {
                    frame[0] = 0x85;
                    frame[1] = data[6];
                    frame.extend(&data[..4]);
                    frame.extend([data[7], data[12]]);
                    period = u64::from(data[5]) * 16000;
                } else {
                    frame[0] = 0x86
                }
                if frame[0] == 0x85 {
                    self.sessions.push(Session {
                        peer,
                        telemetry: None,
                        period,
                        next: now + period,
                        expires: now + if period == 0 { 1800000 } else { 3 * period },
                        ack: None,
                    });
                }
            }
            52 => {
                let Some((out, back)) = path else {
                    return false;
                };
                frame[0] = 0x8d;
                if out.encode_wire(&mut frame).is_err() || back.encode_wire(&mut frame).is_err() {
                    return false;
                }
            }
            27 | 39 => {
                frame[0] = if req.kind == 27 { 0x87 } else { 0x8b };
                frame.extend(&data[4..])
            }
            _ => {
                frame.truncate(2);
                frame[0] = 0x8c;
                frame.extend(data)
            }
        }
        self.push(frame);
        self.pending.swap_remove(index);
        true
    }
    pub(super) fn connected(&self, key: &[u8], now: u64) -> bool {
        self.sessions
            .iter()
            .any(|s| s.peer == key && s.expires > now)
    }
    pub(super) fn logout(&mut self, key: &[u8]) {
        self.sessions.retain(|s| s.peer != key);
        self.pending.retain(|r| r.peer != key);
    }
    pub(super) fn keepalive_ack(&mut self, tag: &[u8], now: u64) -> bool {
        let Some(s) = self
            .sessions
            .iter_mut()
            .find(|s| s.expires > now && s.ack.is_some_and(|a| tag.get(..4) == Some(&a[..])))
        else {
            return false;
        };
        s.ack = None;
        s.expires = now + 3 * s.period;
        true
    }
    pub fn maintain<P: Platform, S: Storage>(&mut self, ctx: &AppContext<P, S>) {
        #[cfg(feature = "phone-room")]
        self.room_tick(ctx);
        let now = ctx.platform.now_millis();
        self.sessions.retain(|s| s.expires > now);
        self.pending.retain(|r| r.expires > now);
        self.traces.retain(|r| r.expires > now);
        // Service at most one peer on each tick to avoid synchronized bursts.
        let Some(s) = self
            .sessions
            .iter_mut()
            .filter(|s| s.period != 0 && s.next <= now)
            .min_by_key(|s| s.next)
        else {
            return;
        };
        let peer = s.peer;
        s.next = now + s.period;
        let Some(i) = self.contact(&peer) else {
            self.logout(&peer);
            return;
        };
        let mut body = self.unique(&ctx.platform).to_le_bytes().to_vec();
        let c = &self.contacts[i];
        let Some(path) = c.path() else { return };
        body.push(2);
        body.extend(c.since.to_le_bytes());
        let Some(enc) = encrypted(c, self.id.public_key()[0], &body) else {
            return;
        };
        let Some(data) = wire(Payload::Request(enc), Some(path), self.path_mode) else {
            return;
        };
        if ctx.enqueue_outbound(data).is_ok()
            && let Some(s) = self.sessions.iter_mut().find(|s| s.peer == peer)
        {
            s.ack = Some(digest(&[&body, self.id.public_key()]))
        }
    }
    pub(super) fn trace<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        data: &[u8],
        limit: usize,
    ) -> Reply {
        let payload = TracePayload::decode(data).map_err(|_| INVALID)?;
        let n = payload.path_hashes.len() / payload.hash_size.size();
        if !(1..=63).contains(&n) || 13 + n + payload.path_hashes.len() > limit {
            return Err(INVALID);
        }
        let now = ctx.platform.now_millis();
        self.traces.retain(|r| r.expires > now);
        if self.traces.len() >= MAX_PENDING
            || self.traces.iter().any(|r| r.payload.tag == payload.tag)
        {
            return Err(4);
        }
        let packet = Packet {
            route_type: RouteType::Direct,
            transport_codes: None,
            path: RoutePath::Trace(TracePath::new(vec![]).map_err(|_| INVALID)?),
            payload: Payload::Trace(payload.clone()),
        };
        let bytes = packet.encode().map_err(|_| INVALID)?;
        let mut full = packet;
        for _ in 0..n {
            full.append_trace_snr(0).map_err(|_| INVALID)?;
        }
        let size = full.encode().map_err(|_| INVALID)?.len();
        let timeout = (self.radio.packet_airtime_ms(size) * 3 + 500)
            .saturating_mul(n as u32 + 1)
            .saturating_add(2000);
        ctx.enqueue_outbound(bytes).map_err(|_| FULL)?;
        let mut result = vec![6, 0];
        result.extend(payload.tag.to_le_bytes());
        result.extend(timeout.to_le_bytes());
        self.traces.push(Trace {
            payload,
            expires: now + u64::from(timeout),
        });
        Ok(result)
    }
    pub(super) fn trace_result(
        &mut self,
        payload: &TracePayload,
        path: &TracePath,
        snr: i16,
        now: u64,
    ) -> bool {
        if path.snr_samples.len() * payload.hash_size.size() != payload.path_hashes.len() {
            return false;
        }
        let Some(i) = self
            .traces
            .iter()
            .position(|r| r.expires > now && &r.payload == payload)
        else {
            return false;
        };
        self.traces.swap_remove(i);
        let mut frame = vec![
            0x89,
            0,
            payload.path_hashes.len() as u8,
            payload.hash_size.bits(),
        ];
        frame.extend(payload.tag.to_le_bytes());
        frame.extend(payload.auth_code.to_le_bytes());
        frame.extend(&payload.path_hashes);
        frame.extend(path.snr_samples.iter().map(|x| *x as u8));
        frame.push(snr.clamp(-128, 127) as u8);
        self.push(frame);
        true
    }
}
