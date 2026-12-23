//! Bench-only companion operations. The platform checks the admin grant.
//! Keep the repeater identity and its filesystem immutable.
use super::*;
use mcrs_protocol::ControlPayload;
const MAX_SIGN: usize = 8192;

impl Companion {
    fn clear_chat(&mut self) {
        self.contacts.clear();
        self.inbox.clear();
        self.pushes.clear();
        self.expected.clear();
        self.sessions.clear();
        self.traces.clear();
        self.pending.clear();
        self.last_ack.clear();
        self.sync = None;
        self.signing = None;
        self.auto = [0; 2];
        self.info[36..48].fill(0);
        self.info[47] = 1;
        self.seen = SeenPacketCache::new_with_capacity(600000, 96);
        for c in &mut self.channels {
            *c = Channel::default()
        }
        self.channels[0] = Channel {
            name: "Public".into(),
            key: PUBLIC,
        };
        self.options = options::Options {
            factor: 1000,
            live: self.options.live,
            journal: self.options.journal,
            ..Default::default()
        };
    }
    pub(super) fn service<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
    ) -> Reply {
        match cmd {
            [23] if limit >= 65 => {
                let mut v = vec![14];
                v.extend(self.id.service_key());
                return Ok(v);
            }
            [24, key @ ..]
                if key.len() == 64 && !cfg!(feature = "phone-journal") && !self.options.journal =>
            {
                let bytes: [u8; 64] = key.try_into().unwrap();
                if bytes[0] & 7 != 0 || bytes[31] & 0xc0 != 0x40 || bytes[32..] == [0; 32] {
                    return Err(INVALID);
                }
                let id =
                    Identity::from_private_key(super::super::identity::PrivateKey::Expanded(bytes));
                if ctx.status().outbound_queue_len != 0 {
                    return Err(4);
                }
                self.clear_chat();
                self.id = id;
                self.info[4..36].copy_from_slice(self.id.public_key());
            }
            [33] => {
                self.signing = Some(Vec::with_capacity(MAX_SIGN));
                let mut out = vec![19, 0];
                out.extend((MAX_SIGN as u32).to_le_bytes());
                return Ok(out);
            }
            [34, part @ ..] if !part.is_empty() => {
                let s = self.signing.as_mut().ok_or(4u8)?;
                if s.len() + part.len() > MAX_SIGN {
                    self.signing = None;
                    return Err(FULL);
                }
                s.extend(part)
            }
            [35] if limit >= 65 => {
                let s = self.signing.take().ok_or(4u8)?;
                let mut v = vec![20];
                v.extend(self.id.sign(&s));
                return Ok(v);
            }
            [25, n, rest @ ..] => {
                let (path, used) = Path::decode_wire(*n, rest).map_err(|_| INVALID)?;
                let body = rest.get(used..).filter(|b| b.len() >= 4).ok_or(INVALID)?;
                let data = wire(Payload::RawCustom(body.to_vec()), Some(path), 0).ok_or(INVALID)?;
                ctx.enqueue_outbound(data).map_err(|_| FULL)?
            }
            [55, body @ ..] if body.first().is_some_and(|b| b & 128 != 0) => {
                let data = wire(
                    Payload::Control(ControlPayload::decode(body).map_err(|_| INVALID)?),
                    Some(Path::empty()),
                    0,
                )
                .ok_or(INVALID)?;
                ctx.enqueue_outbound(data).map_err(|_| FULL)?
            }
            [65, _, data @ ..] => {
                // Preserve the local airtime budget and scheduling policy.
                let packet = Packet::decode(data).map_err(|_| INVALID)?;
                if packet.encode().ok().as_deref() != Some(data) {
                    return Err(INVALID);
                }
                ctx.enqueue_outbound(data.to_vec()).map_err(|_| FULL)?
            }
            [51, b'r', b'e', b's', b'e', b't'] => {
                if ctx.status().outbound_queue_len != 0 {
                    return Err(4);
                }
                self.clear_chat();
                self.name = self.boot_name.clone();
                self.path_mode = self.boot_mode;
                self.id = self.boot_id;
                self.info[4..36].copy_from_slice(self.id.public_key());
                self.info.truncate(58);
                self.info.extend(self.name.as_bytes())
            }
            _ => return Err(INVALID),
        }
        Ok(vec![0])
    }
}
