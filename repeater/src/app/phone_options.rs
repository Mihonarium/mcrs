//! MeshCore companion settings and packet formats. Scopes affect routing only.
use super::*;
use mcrs_protocol::{TransportCodes, derive_transport_code};
#[derive(Default)]
pub(super) struct Options {
    pub scope: [u8; 16],
    pub label: String,
    pub temporary: Option<[u8; 16]>,
    pub live: bool,
    pub journal: bool,
    pub monitor: Option<Vec<u8>>,
    pub gps: bool,
    pub interval: u32,
    pub rx: u32,
    pub factor: u32,
}
impl Companion {
    #[cfg(feature = "phone-admin")]
    pub(super) fn telemetry_reply<P: Platform, S: Storage>(
        &self,
        ctx: &AppContext<P, S>,
        c: &Contact,
        body: &[u8],
        flood: bool,
        path: &Path,
    ) -> Option<Vec<u8>> {
        use crate::platform::sensors::{CHANNEL_SELF, SensorValue};
        if body.get(4) != Some(&3) {
            return None;
        }
        let modes = self.info[46];
        let allowed = |i: u8| {
            let mode = (modes >> (2 * i)) & 3;
            body[5] & (1 << i) == 0 && (mode == 2 || (mode == 1 && c.record[34] & (2 << i) != 0))
        };
        if !allowed(0) {
            return None;
        }
        let mut reply = body[..4].to_vec();
        if let Some(mv) = ctx.status().battery_millivolts {
            SensorValue::Voltage(mv.saturating_add(5) / 10).encode_lpp(CHANNEL_SELF, &mut reply);
        }
        if allowed(1) {
            let lat = stamp(&self.info[36..40]) as i32;
            let lon = stamp(&self.info[40..44]) as i32;
            if lat != 0 || lon != 0 {
                SensorValue::Gps([lat / 100, lon / 100, 0]).encode_lpp(CHANNEL_SELF, &mut reply)
            }
        }
        if allowed(2) {
            for sample in ctx.sensor_readings.borrow().iter() {
                if !matches!(sample.value, SensorValue::Gps(_)) && reply.len() < 120 {
                    sample.value.encode_lpp(sample.channel, &mut reply);
                }
            }
        }
        if reply.len() == 4 {
            return None;
        }
        if flood {
            let packet = crypto::encode_path_response_packet(
                &c.secret,
                c.key(),
                self.id.public_key(),
                &reply,
                path.clone(),
            )?;
            self.scoped(packet.encode().ok()?).ok()
        } else {
            crypto::encode_response_plaintext(
                &c.secret,
                c.key(),
                self.id.public_key(),
                &reply,
                super::super::remote::ReplyRoute::Direct(c.path().unwrap_or_else(Path::empty)),
            )
        }
    }

    pub fn disconnect(&mut self) {
        self.options.live = false;
        self.options.monitor = None;
        self.options.temporary = None;
        self.pushes
            .retain(|p| !matches!(p.first(), Some(0x84 | 0x8e)));
        self.reconnect()
    }
    pub fn journal_enabled(&mut self) {
        self.options.journal = true
    }
    pub(super) fn scoped(&self, bytes: Vec<u8>) -> Result<Vec<u8>, u8> {
        let key = self.options.temporary.unwrap_or(self.options.scope);
        if key == [0; 16] || bytes.first().is_none_or(|b| b & 3 != 1) {
            return Ok(bytes);
        }
        let mut p = Packet::decode(&bytes).map_err(|_| INVALID)?;
        let code = derive_transport_code(
            &key,
            p.payload.kind(),
            &p.payload.encode().map_err(|_| INVALID)?,
        );
        p.route_type = RouteType::TransportFlood;
        p.transport_codes = Some(TransportCodes::new(code));
        p.encode().map_err(|_| INVALID)
    }
    pub(super) fn accepts_scope(&self, p: &Packet) -> bool {
        let Some(c) = p.transport_codes else {
            return false;
        };
        let Ok(bytes) = p.payload.encode() else {
            return false;
        };
        let key = self.options.temporary.unwrap_or(self.options.scope);
        key != [0; 16] && derive_transport_code(&key, p.payload.kind(), &bytes) == c.primary
    }
    pub(super) fn location(&self) -> Option<(i32, i32)> {
        (self.info[45] == 1).then(|| {
            (
                stamp(&self.info[36..40]) as i32,
                stamp(&self.info[40..44]) as i32,
            )
        })
    }
    pub(super) fn coordinates(&mut self, lat: i32, lon: i32) -> Reply {
        if lat.unsigned_abs() > 90000000 || lon.unsigned_abs() > 180000000 {
            return Err(INVALID);
        }
        self.info[36..40].copy_from_slice(&lat.to_le_bytes());
        self.info[40..44].copy_from_slice(&lon.to_le_bytes());
        Ok(vec![0])
    }
    pub(super) fn settings(&mut self, cmd: &[u8]) -> Reply {
        match cmd {
            [14, rest @ ..] if rest.len() == 8 || rest.len() == 12 => {
                return self.coordinates(stamp(&rest[..4]) as i32, stamp(&rest[4..8]) as i32);
            }
            [21, data @ ..] if data.len() == 8 => {
                let rx = stamp(&data[..4]);
                let factor = stamp(&data[4..]);
                if rx > 20000 || factor > 9000 {
                    return Err(INVALID);
                }
                self.options.rx = rx;
                self.options.factor = factor;
            }
            [43] => {
                let mut v = vec![23];
                v.extend(self.options.rx.to_le_bytes());
                v.extend(self.options.factor.to_le_bytes());
                return Ok(v);
            }
            [54, 0] => self.options.temporary = None,
            [54, 1] => self.options.temporary = Some([0; 16]),
            [54, 0, data @ ..] if data.len() == 16 => {
                let key = data.try_into().unwrap();
                self.options.temporary = (key != [0; 16]).then_some(key)
            }
            [63] => {
                self.options.label.clear();
                self.options.scope = [0; 16]
            }
            [63, data @ ..] if data.len() == 47 => {
                let label = field(&data[..31])
                    .filter(|s| !s.is_empty() && s.len() < 31)
                    .ok_or(INVALID)?;
                if data[31..] == [0; 16] {
                    return Err(INVALID);
                }
                self.options.label = label.into();
                self.options.scope.copy_from_slice(&data[31..])
            }
            [64] => {
                let mut reply = vec![28];
                if !self.options.label.is_empty() {
                    reply.extend(self.options.label.as_bytes());
                    reply.resize(32, 0);
                    reply.extend(self.options.scope)
                }
                return Ok(reply);
            }
            // Repeater operation remains independent of companion repeat.
            [60] => return Ok(vec![26]),
            _ => return Err(INVALID),
        }
        Ok(vec![0])
    }
    pub(crate) fn monitor(&mut self, raw: &[u8], p: &Packet, snr: i16, rssi: i16) {
        if !self.options.live {
            return;
        }
        let signal = [snr.clamp(-128, 127) as u8, rssi.clamp(-128, 127) as u8];
        if raw.len() + 3 <= 244 {
            let mut frame = vec![0x88];
            frame.extend(signal);
            frame.extend(raw);
            self.options.monitor = Some(frame);
        }
        if p.route_type != RouteType::Direct
            || p.normal_path().is_none_or(|path| path.hop_count() != 0)
        {
            return;
        }
        let (op, path) = match p.payload {
            Payload::RawCustom(_) => (0x84, 255),
            Payload::Control(_) => (0x8e, raw.get(1).copied().unwrap_or(0)),
            _ => return,
        };
        if let Ok(body) = p.payload.encode()
            && self.pushes.len() < 8
        {
            let mut frame = vec![op];
            frame.extend(signal);
            frame.push(path);
            frame.extend(body);
            self.push(frame)
        }
    }
    pub(super) fn evictable(&self) -> Option<usize> {
        self.contacts
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.record[34] & 1 == 0
                    && !self
                        .inbox
                        .iter()
                        .any(|m| m[0] == 16 && m[4..10] == c.key()[..6])
                    && !self.pending.iter().any(|r| r.peer == *c.key())
                    && !self.sessions.iter().any(|s| s.peer == *c.key())
                    && !self.expected.iter().any(|s| s.peer == *c.key())
            })
            .min_by_key(|(_, c)| stamp(&c.record[144..]))
            .map(|(i, _)| i)
    }
}

// Fractional exponent by repeated square roots. No libm on this target.
pub(super) fn rx_hold(base: u32, score: f32, air: u32) -> u32 {
    if base == 0 {
        return 0;
    }
    let mut power = 0.85 - score;
    let mut x = base as f32 / 1000.0;
    if power < 0.0 {
        x = 1.0 / x;
        power = -power
    }
    if x <= 1.0 {
        return 0;
    }
    let mut scale = 1.0;
    for _ in 0..16 {
        let mut root = f32::from_bits((x.to_bits() >> 1) + 0x1fc00000);
        for _ in 0..3 {
            root = 0.5 * (root + x / root)
        }
        x = root;
        power *= 2.0;
        if power >= 1.0 {
            scale *= x;
            power -= 1.0
        }
    }
    ((scale - 1.0) * air as f32) as u32
}
#[test]
fn hold_matches_reference() {
    for base in [1, 500, 1000, 2000, 10000, 20000] {
        for s in 0..=100 {
            let score = s as f32 * 0.01;
            let reference = (((base as f32 / 1000.0).powf(0.85 - score) - 1.0) * 1000.0) as u32;
            assert!(rx_hold(base, score, 1000).abs_diff(reference) <= 2)
        }
    }
}
