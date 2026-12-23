// Adapted from borrowcheckmate/terp daa2c9798b40d15b7070fd9fc4b18215e570c077. See phone_room/LICENSE.
//! Optional room service with an independent identity, bounded history and
//! per-member delivery cursors. No use of the repeater admin password.
use super::super::remote::ReplyRoute;
use super::*;
use core::cell::Cell;
use mcrs_protocol::{PERM_ACL_READ_WRITE, RepeaterLoginResponsePlaintext, TextType};
#[path = "phone_room/members.rs"]
mod members;
#[path = "phone_room/posts.rs"]
mod posts;
use members::{Member, Members, Pending};
use posts::Posts;
const FLOOD_TIMEOUT_MS: u64 = 12000;
const DIRECT_TIMEOUT_MS: u64 = 4000;
const HOP_TIMEOUT_MS: u64 = 2000;
struct RateLimiter {
    maximum: u32,
    window_ms: u64,
    window: Cell<(u64, u32)>, // start time, events allowed
}

impl RateLimiter {
    const fn new(maximum: u32, window_ms: u64) -> Self {
        Self {
            maximum,
            window_ms,
            window: Cell::new((0, 0)),
        }
    }

    fn allow(&self, now_ms: u64) -> bool {
        let (start_ms, count) = self.window.get();
        if count == 0 || now_ms.saturating_sub(start_ms) >= self.window_ms {
            self.window.set((now_ms, 1));
            return true;
        }
        if count >= self.maximum {
            return false;
        }
        self.window.set((start_ms, count + 1));
        true
    }
}

pub(super) struct Room {
    pub id: Identity,
    password: [u8; 32],
    members: Members,
    pub posts: Posts,
    next: usize,
    hold_until_ms: u64,
    pushed: u16,
}
impl Room {
    pub(super) fn new(id: Identity, password: [u8; 32]) -> Self {
        Self {
            id,
            password,
            members: Members::default(),
            posts: Posts::default(),
            next: 0,
            hold_until_ms: 0,
            pushed: 0,
        }
    }
    /// The next post for the next member in turn, ready to send.
    pub(super) fn next_push(&mut self, now_ms: u64) -> Option<Vec<u8>> {
        if now_ms < self.hold_until_ms {
            return None;
        }
        let count = self.members.0.len();
        for step in 0..count {
            let index = (self.next + step) % count;
            let member = &mut self.members.0[index];
            if !member.is_ready(now_ms) {
                continue;
            }
            let Some(post) = self.posts.next_for(member, now_ms) else {
                continue;
            };
            self.next = index + 1;
            member.attempt = member.attempt.wrapping_add(1);
            let mut text = post.timestamp.to_le_bytes().to_vec();
            text.push(TextType::SignedPlain.to_bits() << 2 | member.attempt & 3);
            text.extend_from_slice(&post.author[..4]);
            text.extend_from_slice(post.text.as_bytes());
            let timeout_ms = match &member.route {
                ReplyRoute::Flood(_) => FLOOD_TIMEOUT_MS,
                ReplyRoute::Direct(path) => {
                    DIRECT_TIMEOUT_MS + HOP_TIMEOUT_MS * (path.hop_count() as u64 + 1)
                }
            };
            member.pending = Some(Pending {
                ack: ack_hash(&text, &member.key),
                timestamp: post.timestamp,
                until_ms: now_ms + timeout_ms,
            });
            self.pushed = self.pushed.wrapping_add(1);
            return crypto::encode_direct_payload(
                crypto::PayloadKindForEncoding::TextMessage,
                &member.secret,
                &member.key,
                self.id.public_key(),
                &text,
                member.route.clone(),
            );
        }
        None
    }

    /// Takes a member's confirmation of a post. False if it is another's.
    fn confirm(&mut self, ack: &[u8]) -> bool {
        for member in &mut self.members.0 {
            if let Some(pending) = member
                .pending
                .take_if(|pending| ack.get(..4) == Some(&pending.ack[..]))
            {
                member.since = pending.timestamp;
                member.confirmed();
                return true;
            }
        }
        false
    }
}

/// What the receiver of a message sends back to confirm it.
fn ack_hash(message: &[u8], receiver: &[u8; 32]) -> [u8; 4] {
    let digest = Sha256::new()
        .chain_update(message)
        .chain_update(receiver)
        .finalize();
    [digest[0], digest[1], digest[2], digest[3]]
}

impl Room {
    pub(super) fn restore(&mut self, records: &[Vec<u8>]) -> Option<()> {
        if records.len() > posts::MAX_POSTS
            || records.iter().any(|r| !(37..=187).contains(&r.len()))
        {
            return None;
        }
        self.posts = Posts::load(records);
        (self.posts.len() == records.len()).then_some(())
    }
    fn handle<P: Platform>(&mut self, p: &Packet, clock: &P) -> Option<Option<Vec<u8>>> {
        let path = p.normal_path()?;
        if !p.route_type.is_flood() && path.hop_count() != 0 {
            return None;
        }
        let now = clock.now_millis();
        match &p.payload {
            Payload::Ack(a) => return self.confirm(&a.ack_hash).then_some(None),
            Payload::Multipart(m) if m.sub_type == PayloadKind::Ack => {
                return self.confirm(&m.sub_payload).then_some(None);
            }
            Payload::AnonymousRequest(a) => {
                let open = crypto::decrypt_anonymous_request(a, &self.id)?;
                let data = &open.plaintext;
                if data.len() < 9 || digest::<32>(&[field(&data[8..])?.as_bytes()]) != self.password
                {
                    return Some(None);
                }
                let time = stamp(&data[..4]);
                if time == 0 {
                    return Some(None);
                }
                let route = ReplyRoute::Direct(path.reversed());
                let m =
                    self.members
                        .admit(&open.sender_pubkey, &open.shared_secret, route.clone())?;
                if time <= m.last_timestamp {
                    return Some(None);
                }
                m.last_timestamp = time;
                m.last_post = None;
                m.role = PERM_ACL_READ_WRITE;
                m.since = stamp(&data[4..8]);
                m.pending = None;
                if p.route_type.is_flood() {
                    m.route = route
                }
                m.seen(now);
                let response = RepeaterLoginResponsePlaintext {
                    server_timestamp: clock.now_seconds(),
                    keep_alive_interval: 10,
                    legacy_permissions: 0,
                    acl_permissions: PERM_ACL_READ_WRITE,
                    nonce: clock.random_u32().to_le_bytes(),
                    firmware_version_level: 1,
                }
                .encode();
                self.hold_until_ms = now + 2000;
                return Some(if p.route_type.is_flood() {
                    crypto::encode_path_response_packet(
                        &m.secret,
                        &m.key,
                        self.id.public_key(),
                        &response,
                        path.clone(),
                    )?
                    .encode()
                    .ok()
                } else {
                    crypto::encode_response_plaintext(
                        &m.secret,
                        &m.key,
                        self.id.public_key(),
                        &response,
                        m.route.clone(),
                    )
                });
            }
            _ => {}
        }
        let d = match &p.payload {
            Payload::TextMessage(d) | Payload::Request(d) | Payload::Path(d) => d,
            _ => return None,
        };
        if d.destination_hash != self.id.public_key()[0] || !d.has_complete_ciphertext_blocks() {
            return None;
        }
        let mut matches = self.members.0.iter_mut().filter(|m| {
            m.key[0] == d.source_hash
                && crypto::mac_for_ciphertext(&m.secret, &d.ciphertext) == Some(d.mac)
        });
        let m = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let data = crypto::decrypt_payload(&m.secret, &d.ciphertext)?;
        if matches!(p.payload, Payload::Path(_)) {
            let r = PathPlaintext::decode(&data).ok()?;
            m.route = ReplyRoute::Direct(r.path);
            m.seen(now);
            if r.extra_type == Some(PayloadKind::Ack)
                && m.pending
                    .as_ref()
                    .is_some_and(|a| r.extra_payload.get(..4) == Some(a.ack.as_slice()))
            {
                m.since = m.pending.take()?.timestamp;
                m.confirmed()
            }
            return Some(None);
        }
        let ts = stamp(&data[..4]);
        let ack = if matches!(p.payload, Payload::Request(_)) {
            if ts <= m.last_request || data[4] != 2 {
                return Some(None);
            }
            m.last_request = ts;
            let since = stamp(&data[5..9]);
            if since > 0 {
                m.since = since
            }
            m.pending = None;
            let mut a = ack_hash(&data[..9], &m.key).to_vec();
            a.push(self.posts.waiting_for(m) as u8);
            a
        } else {
            if ts < m.last_timestamp || data[4] >> 2 != 0 {
                return Some(None);
            }
            let text = field(&data[5..])?;
            if text.is_empty() || text.len() > posts::MAX_POST_LEN {
                return Some(None);
            }
            if ts == m.last_timestamp {
                if m.last_post != Some(digest(&[&data[..4], text.as_bytes()])) {
                    return Some(None);
                }
            } else {
                if !m.limit.allow(now) {
                    return Some(None);
                }
                m.last_timestamp = ts;
                m.last_post = Some(digest(&[&data[..4], text.as_bytes()]));
                self.posts.add(m.key, text, clock.now_seconds(), now);
            }
            ack_hash(&data[..5 + text.len()], &m.key).to_vec()
        };
        m.seen(now);
        let route = if p.route_type.is_flood() {
            path.reversed()
        } else {
            match &m.route {
                ReplyRoute::Direct(p) => p.clone(),
                _ => Path::empty(),
            }
        };
        Some(wire(
            Payload::Ack(AckPayload { ack_hash: ack }),
            Some(route),
            0,
        ))
    }
}
impl Companion {
    pub fn enable_room(&mut self, seed: Key, password_hash: Key) -> bool {
        let id = Identity::from_private_key(super::super::identity::PrivateKey::Seed(seed));
        if id.public_key() == self.id.public_key()
            || seed == [0; 32]
            || password_hash == [0; 32]
            || password_hash == digest(&[b""])
        {
            return false;
        }
        self.room = Some(Room::new(id, password_hash));
        true
    }
    pub(super) fn room_rx<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        packet: &Packet,
    ) -> bool {
        if packet.route_type.has_transport_codes() && !self.accepts_scope(packet) {
            return false;
        }
        let Some(reply) = self
            .room
            .as_mut()
            .and_then(|r| r.handle(packet, &ctx.platform))
        else {
            return false;
        };
        if let Some(data) = reply
            && let Ok(bytes) = self.scoped(data)
        {
            let _ = ctx.enqueue_outbound_after(bytes, 200);
        }
        true
    }
    pub(super) fn room_tick<P: Platform, S: Storage>(&mut self, ctx: &AppContext<P, S>) {
        if ctx.status().outbound_queue_len != 0 {
            return;
        }
        let now = ctx.platform.now_millis();
        let Some(room) = self.room.as_mut() else {
            return;
        };
        let Some(bytes) = room.next_push(now) else {
            return;
        };
        room.hold_until_ms =
            now + 1200u64.max(u64::from(self.radio.packet_airtime_ms(bytes.len() + 4)) * 10);
        if let Ok(data) = self.scoped(bytes) {
            let _ = ctx.enqueue_outbound(data);
        }
    }
    pub(crate) fn room_command<P: Platform, S: Storage>(
        &self,
        ctx: &AppContext<P, S>,
        cmd: &str,
    ) -> String {
        let Some(room) = self.room.as_ref() else {
            return "Room disabled".into();
        };
        if cmd == "room status" {
            return alloc::format!(
                "Members {} posts {} pushes {}",
                room.members.0.len(),
                room.posts.len(),
                room.pushed
            );
        }
        let app = AdvertAppData {
            node_type: AdvertNodeType::Room,
            name: Some("MCRS Room".into()),
            location: None,
            feature1: None,
            feature2: None,
        };
        let public_key = *room.id.public_key();
        let timestamp = ctx.platform.now_seconds();
        let mut data = public_key.to_vec();
        data.extend(timestamp.to_le_bytes());
        data.extend(app.encode().unwrap());
        let adv = AdvertPayload {
            public_key,
            timestamp,
            signature: room.id.sign(&data),
            app_data: Some(app),
        };
        if let Some(b) = wire(Payload::Advert(adv), None, self.path_mode)
            && let Ok(bytes) = self.scoped(b)
            && ctx.enqueue_outbound(bytes).is_ok()
        {
            "OK".into()
        } else {
            "Busy".into()
        }
    }
}
