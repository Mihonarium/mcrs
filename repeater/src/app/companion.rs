//! Restricted MeshCore companion interface. No admin, CLI or private keys.
use super::{AppContext, Platform, Storage, crypto};
use alloc::{string::String, vec, vec::Vec};
use sha2::{Digest, Sha256};

// Standard MeshCore Public channel. Zero extension to 32 bytes does not
// change the HMAC key block. AES uses the first 16 bytes.
const PUBLIC: [u8; 32] = [
    0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
fn hash() -> u8 {
    Sha256::digest(&PUBLIC[..16])[0]
}

fn outgoing(name: &str, stamp: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    if stamp.len() != 4
        || name.contains([':', '\0'])
        || name.trim().is_empty()
        || text.contains(&0)
        || core::str::from_utf8(text).ok()?.trim().is_empty()
        || name.len() + text.len() > 121
    {
        return None;
    }
    let mut body = stamp.to_vec();
    body.push(0);
    body.extend(name.as_bytes());
    body.extend(b": ");
    body.extend(text);
    let (mac, ct) = crypto::encrypt_payload(&PUBLIC, &body)?;
    let mut packet = vec![0x15, 0, hash()];
    packet.extend(mac);
    packet.extend(ct);
    Some(packet)
}

fn incoming(data: &[u8], snr: i16, path_byte: u8, v3: bool) -> Option<Vec<u8>> {
    let ct = data.get(3..)?;
    if data[0] != hash()
        || ct.is_empty()
        || !ct.len().is_multiple_of(16)
        || crypto::mac_for_ciphertext(&PUBLIC, ct)? != data[1..3]
    {
        return None;
    }
    let body = crypto::decrypt_payload(&PUBLIC, ct)?;
    if body[4] != 0 {
        return None;
    }
    let text = body[5..].split(|v| *v == 0).next()?;
    if core::str::from_utf8(text).ok()?.is_empty() {
        return None;
    }
    let mut msg = if v3 {
        vec![17, snr.clamp(-128, 127) as u8, 0, 0]
    } else {
        vec![8]
    };
    msg.extend([0, path_byte, 0]);
    msg.extend(&body[..4]);
    msg.extend(text);
    Some(msg)
}

pub struct Companion {
    name: String,
    path_mode: u8,
    info: Vec<u8>,
    pending: Option<Vec<u8>>,
    v3: bool,
}
impl Companion {
    pub async fn new<P: Platform, S: Storage>(ctx: &AppContext<P, S>) -> Self {
        let (name, path_mode) = ctx
            .with_config(|c| (String::from(c.node_name()), c.path_hash_mode()))
            .await;
        let r = ctx.boot_radio;
        let mut info = vec![5, 1, r.transmit_power_dbm as u8, 22];
        info.extend(ctx.public_key().await);
        info.resize(48, 0);
        info.extend((r.receive_frequency_hz / 1000).to_le_bytes());
        info.extend(r.bandwidth.hz().to_le_bytes());
        info.extend([r.spreading_factor.factor(), r.coding_rate.denominator()]);
        info.extend(name.as_bytes());
        ctx.control.roof.subscribe_public(hash());
        Self {
            name,
            path_mode,
            info,
            pending: None,
            v3: false,
        }
    }
    pub fn waiting<P: Platform, S: Storage>(&mut self, ctx: &AppContext<P, S>) -> bool {
        while self.pending.is_none() {
            let Some((data, snr, path_byte)) = ctx.control.roof.pop_public() else {
                break;
            };
            self.pending = incoming(&data, snr, path_byte, true);
        }
        self.pending.is_some()
    }
    pub fn command<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
        mut notify: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        let reply = match cmd {
            [22, version, ..] => {
                self.v3 = *version >= 3;
                let mut d = vec![13, 3, 0, 1];
                d.resize(20, 0);
                d.extend(b"MCRS Solar P1");
                d.resize(60, 0);
                d.extend(b"0.3.2-ble-test");
                d.resize(80, 0);
                d
            }
            [1, ..] if cmd.len() >= 8 => self.info.clone(),
            [4] | [4, _, _, _, _] => return notify(&[2, 0, 0, 0, 0]) && notify(&[4, 0, 0, 0, 0]),
            [5] => {
                let mut d = vec![9];
                d.extend(ctx.platform.now_seconds().to_le_bytes());
                d
            }
            [6, a, b, c, d] => {
                ctx.platform
                    .set_wall_clock_if_forward(u32::from_le_bytes([*a, *b, *c, *d]));
                vec![0]
            }
            [20] => {
                let mut d = vec![12];
                d.extend(ctx.status().battery_millivolts.unwrap_or(0).to_le_bytes());
                d
            }
            [31, 0] => {
                let mut d = vec![18, 0];
                d.extend(b"Public");
                d.resize(34, 0);
                d.extend(&PUBLIC[..16]);
                d
            }
            [31, _] => vec![1, 2],
            [3, 0, 0, rest @ ..] if rest.len() > 4 => {
                match outgoing(&self.name, &rest[..4], &rest[4..]) {
                    None => vec![1, 6],
                    Some(mut p) => {
                        p[1] = self.path_mode << 6;
                        if ctx.enqueue_outbound(p).is_ok() {
                            vec![0]
                        } else {
                            vec![1, 3]
                        }
                    }
                }
            }
            [10] if self.waiting(ctx) => {
                let mut d = self.pending.as_ref().unwrap().clone();
                if !self.v3 {
                    d.drain(..3);
                    d[0] = 8
                }
                // Preserve the complete message for a later connection. A peer with
                // a smaller MTU must not get a silent truncation.
                if d.len() > limit {
                    return notify(&[1, 4]);
                }
                let sent = notify(&d);
                if sent {
                    self.pending = None
                }
                return sent;
            }
            [10] => vec![10],
            _ => vec![1, 1],
        };
        if reply.len() > limit {
            notify(&[1, 4])
        } else {
            notify(&reply)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Independently encoded with tools/coverage/roof.py's wire format.
    const SAMPLE: [u8; 21] = [
        21, 0, 17, 245, 224, 46, 145, 99, 127, 234, 81, 209, 240, 226, 251, 33, 45, 36, 129, 132,
        192,
    ];

    #[test]
    fn public_wire() {
        assert_eq!(outgoing("P1", &[1, 2, 3, 4], b"test").unwrap(), SAMPLE);
        assert_eq!(
            incoming(&SAMPLE[2..], -8, 2, true).unwrap(),
            b"\x11\xf8\0\0\0\x02\0\x01\x02\x03\x04P1: test"
        );
        for end in 2..SAMPLE.len() {
            assert!(incoming(&SAMPLE[2..end], 0, 0, true).is_none())
        }
        let mut bad = SAMPLE;
        bad[3] ^= 1;
        assert!(incoming(&bad[2..], 0, 0, true).is_none());
    }
    #[test]
    fn text_limits() {
        for bad in [&b"a\0b"[..], b" ", b"\xff", &[65; 120]] {
            assert!(outgoing("P1", &[0; 4], bad).is_none())
        }
        assert_eq!(outgoing("P1", &[0; 4], &[65; 119]).unwrap().len(), 133);
    }
    #[test]
    fn phone_session() {
        use super::super::{
            config::AppConfig,
            crypto::tests::{TestPlatform, ready},
        };
        let mut config = AppConfig::generated_defaults([1; 32]);
        config.set_node_name("P1").unwrap();
        let ctx = AppContext::new(TestPlatform, config, crate::platform::NoStorage);
        let mut app = ready(Companion::new(&ctx));
        let ask = |app: &mut Companion, data: &[u8]| {
            let mut result = vec![];
            assert!(app.command(&ctx, data, 244, |v| {
                result.push(v.to_vec());
                true
            }));
            result
        };
        assert_eq!(ask(&mut app, &[22, 3])[0].len(), 80);
        assert_eq!(&ask(&mut app, &[1, 0, 0, 0, 0, 0, 0, 0])[0][58..], b"P1");
        assert_eq!(
            ask(&mut app, &[4]),
            [vec![2, 0, 0, 0, 0], vec![4, 0, 0, 0, 0]]
        );
        assert_eq!(&ask(&mut app, &[31, 0])[0][34..], &PUBLIC[..16]);
        for cmd in 0..=255 {
            let _ = ask(&mut app, &[cmd]);
        }
        assert_eq!(ctx.status().outbound_queue_len, 0);
        assert_eq!(ask(&mut app, &[3, 0, 1, 1, 2, 3, 4, 65]), [vec![1, 1]]);
        assert_eq!(ask(&mut app, b"\x03\0\0\x01\x02\x03\x04test"), [vec![0]]);
        assert_eq!(ctx.status().outbound_queue_len, 1);
        ctx.control
            .roof
            .receive(&mcrs_protocol::Packet::decode(&SAMPLE).unwrap(), -80, 12);
        assert!(app.waiting(&ctx));
        assert!(app.command(&ctx, &[10], 12, |v| v == [1, 4]));
        assert!(!app.command(&ctx, &[10], 244, |_| false));
        assert!(app.waiting(&ctx));
        assert_eq!(&ask(&mut app, &[10])[0][11..], b"P1: test");
        assert_eq!(ask(&mut app, &[10]), [vec![10]]);
        let mut two_byte = SAMPLE;
        two_byte[1] = 0x40;
        ctx.control
            .roof
            .receive(&mcrs_protocol::Packet::decode(&two_byte).unwrap(), -80, 12);
        assert_eq!(ask(&mut app, &[10])[0][5], 0x40);
        ask(&mut app, &[22, 2]);
        ctx.control
            .roof
            .receive(&mcrs_protocol::Packet::decode(&SAMPLE).unwrap(), -80, 12);
        assert_eq!(
            &ask(&mut app, &[10])[0],
            b"\x08\0\0\0\x01\x02\x03\x04P1: test"
        );
    }
}
