//! Stock companion requests to known contacts, including room catch-up.
use super::*;

pub(super) struct Request {
    pub peer: Key,
    kind: u8,
    tag: u32,
    expires: u64,
}
pub(super) struct Session {
    pub peer: Key,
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
        let packet = wire(payload, path, self.path_mode).ok_or(INVALID)?;
        let ms = 12000u32.max(self.radio.packet_airtime_ms(packet.len()) * 16);
        ctx.enqueue_outbound(packet).map_err(|_| FULL)?;
        let mut result = vec![6, flood as u8];
        match kind {
            26 => result.extend(&key[..4]),
            2 => result.extend([0; 4]),
            _ => result.extend(tag.to_le_bytes()),
        }
        result.extend(ms.to_le_bytes());
        if kind != 2 {
            self.request = Some(Request {
                kind,
                peer: *c.key(),
                tag,
                expires: now + 120000,
            });
        }
        Ok(result)
    }
    pub(super) fn response(
        &mut self,
        peer: Key,
        data: &[u8],
        path: Option<(&Path, &Path)>,
        now: u64,
    ) -> bool {
        let Some(req) = self.request.as_ref() else {
            return false;
        };
        if data.len() < 5
            || req.peer != peer
            || req.expires < now
            || (req.kind != 26 && stamp(&data[..4]) != req.tag)
        {
            return false;
        }
        let mut frame = vec![0, 0];
        frame.extend(&peer[..6]);
        match req.kind {
            26 => {
                if data.get(4..6) == Some(b"OK") {
                    frame[0] = 0x85
                } else if data[4] == 0 && data.len() >= 13 {
                    frame[0] = 0x85;
                    frame[1] = data[6];
                    frame.extend(&data[..4]);
                    frame.extend([data[7], data[12]]);
                    let period = u64::from(data[5]) * 16000;
                    if period > 0 {
                        self.session = Some(Session {
                            peer,
                            period,
                            next: now + period,
                            expires: now + 3 * period,
                            ack: None,
                        });
                    }
                } else {
                    frame[0] = 0x86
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
        self.request = None;
        true
    }
    pub(super) fn connected(&self, key: &[u8], now: u64) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.peer == key && s.expires > now)
    }
    pub(super) fn keepalive_ack(&mut self, tag: &[u8], now: u64) {
        if let Some(s) = &mut self.session
            && s.expires > now
            && s.ack.is_some_and(|a| tag.get(..4) == Some(&a[..]))
        {
            s.ack = None;
            s.expires = now + 3 * s.period;
        }
    }
    pub fn maintain<P: Platform, S: Storage>(&mut self, ctx: &AppContext<P, S>) {
        let now = ctx.platform.now_millis();
        let Some(s) = self.session.as_ref() else {
            return;
        };
        if now >= s.expires {
            self.session = None;
            return;
        }
        if now < s.next {
            return;
        }
        let Some(i) = self.contact(&s.peer) else {
            self.session = None;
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
        if let Some(s) = &mut self.session {
            s.next = now + s.period;
            if ctx.enqueue_outbound(data).is_ok() {
                s.ack = Some(digest(&[&body, self.id.public_key()]))
            }
        }
    }
}
