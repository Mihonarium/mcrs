//! MeshCore messaging companion. Identity export requires unlocked bench service.
#[cfg(feature = "phone-gps")]
#[path = "phone_gps.rs"]
mod gps;
#[path = "phone_options.rs"]
mod options;
#[path = "phone_requests.rs"]
mod requests;
#[cfg(feature = "phone-room")]
#[path = "phone_room.rs"]
mod room;
#[cfg(feature = "phone-service")]
#[path = "phone_service.rs"]
mod service;
#[path = "phone_store.rs"]
pub mod store;
use super::{AppContext, Platform, Storage, crypto};
use alloc::{string::String, vec, vec::Vec};
use sha2::{Digest, Sha256};

// Standard MeshCore Public channel. Zero extension to 32 bytes does not
// change the HMAC key block. AES uses the first 16 bytes.
const PUBLIC: [u8; 32] = [
    0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
fn hash(key: &[u8; 32]) -> u8 {
    Sha256::digest(&key[..16])[0]
}

fn outgoing(key: &[u8; 32], name: &str, stamp: &[u8], text: &[u8]) -> Option<Vec<u8>> {
    if stamp.len() != 4
        || name.contains([':', '\0'])
        || name.trim().is_empty()
        || text.contains(&0)
        || core::str::from_utf8(text).ok()?.trim().is_empty()
        || name.len() + text.len() > 158
    {
        return None;
    }
    let mut body = stamp.to_vec();
    body.push(0);
    body.extend(name.as_bytes());
    body.extend(b": ");
    body.extend(text);
    let (mac, ct) = crypto::encrypt_payload(key, &body)?;
    let mut packet = vec![0x15, 0, hash(key)];
    packet.extend(mac);
    packet.extend(ct);
    Some(packet)
}

fn incoming(
    key: &[u8; 32],
    idx: u8,
    data: &[u8],
    snr: i16,
    path_byte: u8,
    v3: bool,
) -> Option<Vec<u8>> {
    let ct = data.get(3..)?;
    if data[0] != hash(key)
        || ct.is_empty()
        || !ct.len().is_multiple_of(16)
        || crypto::mac_for_ciphertext(key, ct)? != data[1..3]
    {
        return None;
    }
    let body = crypto::decrypt_payload(key, ct)?;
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
    msg.extend([idx, path_byte, 0]);
    msg.extend(&body[..4]);
    msg.extend(text);
    Some(msg)
}

use super::identity::Identity;
use alloc::collections::VecDeque;
use mcrs_protocol::{
    AckPayload, AdvertAppData, AdvertNodeType, AdvertPayload, DirectEncryptedPayload, HashSize,
    Packet, Path, PathPlaintext, Payload, PayloadKind, RoutePath, RouteType, SeenPacketCache,
};

const CHANNELS: usize = 40;
const CONTACTS: usize = if cfg!(feature = "phone-large") {
    350
} else if cfg!(feature = "phone-room") {
    64
} else {
    80
};
const INBOX: usize = if cfg!(feature = "phone-large") {
    256
} else if cfg!(feature = "phone-room") {
    64
} else {
    80
};
type Key = [u8; 32];
type Reply = Result<Vec<u8>, u8>;
const UNKNOWN: u8 = 2;
const FULL: u8 = 3;
const INVALID: u8 = 6;
fn field(bytes: &[u8]) -> Option<&str> {
    core::str::from_utf8(bytes.split(|v| *v == 0).next()?).ok()
}
fn cli_reply(m: &[u8]) -> bool {
    m.first() == Some(&16) && m.get(11) == Some(&1)
}
fn stamp(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().unwrap())
}
fn digest<const N: usize>(parts: &[&[u8]]) -> [u8; N] {
    let mut d = Sha256::new();
    for p in parts {
        d.update(p)
    }
    d.finalize()[..N].try_into().unwrap()
}

#[derive(Default, Clone)]
struct Channel {
    name: String,
    key: Key,
}
struct Contact {
    last_path: Option<Vec<u8>>,
    since: u32,
    record: [u8; 148],
    secret: Key,
    advert: Option<Vec<u8>>,
}
impl Contact {
    fn key(&self) -> &Key {
        self.record[1..33].try_into().unwrap()
    }
    fn path(&self) -> Option<Path> {
        Path::decode_wire(self.record[35], &self.record[36..100])
            .ok()
            .map(|v| v.0)
    }
    fn set_path(&mut self, path: Option<&Path>, now: u32) {
        self.record[35] = 0xff;
        self.record[36..100].fill(0);
        if let Some(p) = path {
            self.record[35] = p.encoded_length_byte().unwrap();
            self.record[36..36 + p.bytes().len()].copy_from_slice(p.bytes())
        }
        self.record[144..].copy_from_slice(&now.to_le_bytes());
    }
}
struct Expected {
    tag: [u8; 4],
    peer: Key,
    start: u64,
}

pub struct Companion {
    #[cfg(feature = "phone-room")]
    room: Option<room::Room>,
    #[cfg(feature = "phone-service")]
    signing: Option<Vec<u8>>,
    #[cfg(feature = "phone-service")]
    boot_name: String,
    #[cfg(feature = "phone-service")]
    boot_mode: u8,
    #[cfg(feature = "phone-service")]
    boot_id: Identity,
    #[cfg(feature = "phone-radio")]
    pub(super) retune: Option<super::config::RadioConfig>,
    #[cfg(feature = "phone-radio")]
    tuning: bool,
    #[cfg(feature = "phone-radio")]
    result: Option<bool>,
    radio: super::config::RadioConfig,
    auto: [u8; 2],
    last_advert: Option<u64>,
    managed: Vec<Key>,
    pending: Vec<requests::Request>,
    traces: Vec<requests::Trace>,
    sessions: Vec<requests::Session>,
    serial: u32,
    id: Identity,
    name: String,
    path_mode: u8,
    info: Vec<u8>,
    v3: bool,
    channels: Vec<Channel>,
    options: options::Options,
    contacts: Vec<Contact>,
    inbox: VecDeque<Vec<u8>>,
    pushes: VecDeque<Vec<u8>>,
    expected: VecDeque<Expected>,
    seen: SeenPacketCache,
    sync: Option<(usize, u32, u32)>,
    last_ack: VecDeque<([u8; 8], u64)>,
}
fn wire(payload: Payload, path: Option<Path>, mode: u8) -> Option<Vec<u8>> {
    let (route_type, path) = match path {
        Some(p) => (RouteType::Direct, p),
        None => (
            RouteType::Flood,
            Path::new(HashSize::from_code(mode).ok()?, vec![]).ok()?,
        ),
    };
    Packet {
        route_type,
        transport_codes: None,
        path: RoutePath::Normal(path),
        payload,
    }
    .encode()
    .ok()
}
fn encrypted(c: &Contact, me: u8, body: &[u8]) -> Option<DirectEncryptedPayload> {
    let (mac, ciphertext) = crypto::encrypt_payload(&c.secret, body)?;
    Some(DirectEncryptedPayload {
        destination_hash: c.key()[0],
        source_hash: me,
        mac,
        ciphertext,
    })
}
impl Companion {
    pub async fn new<P: Platform, S: Storage>(ctx: &AppContext<P, S>) -> Self {
        let (name, path_mode, id) = ctx
            .with_config(|c| {
                (
                    String::from(c.node_name()),
                    c.path_hash_mode(),
                    *c.identity(),
                )
            })
            .await;
        let r = ctx.boot_radio;
        let mut info = vec![5, 1, r.transmit_power_dbm as u8, 22];
        info.extend(id.public_key());
        info.resize(48, 0);
        info[47] = 1;
        info.extend((r.receive_frequency_hz / 1000).to_le_bytes());
        info.extend(r.bandwidth.hz().to_le_bytes());
        info.extend([r.spreading_factor.factor(), r.coding_rate.denominator()]);
        info.extend(name.as_bytes());
        let mut channels: Vec<Channel> = (0..CHANNELS).map(|_| Channel::default()).collect();
        channels[0] = Channel {
            name: "Public".into(),
            key: PUBLIC,
        };
        Self {
            #[cfg(feature = "phone-radio")]
            retune: None,
            #[cfg(feature = "phone-service")]
            signing: None,
            #[cfg(feature = "phone-service")]
            boot_name: name.clone(),
            #[cfg(feature = "phone-service")]
            boot_mode: path_mode,
            #[cfg(feature = "phone-service")]
            boot_id: id,
            #[cfg(feature = "phone-radio")]
            tuning: false,
            #[cfg(feature = "phone-radio")]
            result: None,
            radio: r,
            auto: [0, 0],
            last_advert: None,
            managed: Vec::new(),
            pending: Vec::new(),
            traces: Vec::new(),
            sessions: Vec::new(),
            serial: 0,
            id,
            name,
            path_mode,
            info,
            v3: false,
            channels,
            #[cfg(feature = "phone-room")]
            room: None,
            options: options::Options {
                factor: 1000,
                ..Default::default()
            },
            contacts: Vec::with_capacity(CONTACTS),
            inbox: VecDeque::with_capacity(INBOX),
            pushes: VecDeque::new(),
            expected: VecDeque::new(),
            seen: SeenPacketCache::new_with_capacity(600000, 96),
            sync: None,
            last_ack: VecDeque::new(),
        }
    }
    #[cfg(feature = "phone-radio")]
    fn change<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
    ) -> Result<(), u8> {
        use super::config::{Bandwidth, CodingRate, SpreadingFactor};
        if self.tuning || ctx.status().outbound_queue_len != 0 {
            return Err(4);
        }
        let mut next = self.radio;
        match cmd {
            [11, ..] if cmd.len() == 11 || (cmd.len() == 12 && cmd[11] == 0) => {
                next.receive_frequency_hz = stamp(&cmd[1..5]).checked_mul(1000).ok_or(INVALID)?;
                next.bandwidth = Bandwidth::from_hz(stamp(&cmd[5..9])).ok_or(INVALID)?;
                next.spreading_factor = SpreadingFactor::from_factor(cmd[9]).ok_or(INVALID)?;
                next.coding_rate = CodingRate::from_denominator(cmd[10]).ok_or(INVALID)?;
            }
            [12, power] | [12, power, 0, 0, 0] => next.transmit_power_dbm = *power as i8 as i32,
            _ => return Err(INVALID),
        }
        let guard = next.bandwidth.hz() / 2;
        if !(902000000..=928000000).contains(&ctx.boot_radio.receive_frequency_hz)
            || !(902000000 + guard..=928000000 - guard).contains(&next.receive_frequency_hz)
            || next.transmit_power_dbm > ctx.boot_radio.transmit_power_dbm
            || next.validate().is_err()
        {
            return Err(INVALID);
        }
        self.retune = Some(next);
        self.tuning = true;
        ctx.outbound.changed.signal(());
        Ok(())
    }
    #[cfg(feature = "phone-radio")]
    pub(super) fn retuned(&mut self, next: super::config::RadioConfig, ok: bool) {
        self.tuning = false;
        self.result = Some(ok);
        self.radio = next;
        self.info[2] = next.transmit_power_dbm as u8;
        self.info[48..52].copy_from_slice(&(next.receive_frequency_hz / 1000).to_le_bytes());
        self.info[52..56].copy_from_slice(&next.bandwidth.hz().to_le_bytes());
        self.info[56] = next.spreading_factor.factor();
        self.info[57] = next.coding_rate.denominator()
    }
    #[cfg(feature = "phone-admin")]
    pub fn path_mode(&self) -> u8 {
        self.path_mode
    }
    // The operator's duty-cycle ceiling always wins. Round down to whole percent.
    pub(super) fn duty_limit(&self, configured: u8) -> u8 {
        configured.min((100000 / (1000 + self.options.factor)) as u8)
    }
    // Delay only flood forwarding, so local inbox and admin traffic stay responsive.
    pub(super) fn flood_hold(&self, snr: i16, len: usize) -> u32 {
        let sf = self.radio.spreading_factor.factor();
        let score = if sf < 7 {
            0.0
        } else {
            ((snr as f32 * 0.25 + 2.5 * (sf - 4) as f32) * 0.1 * (1.0 - len as f32 / 256.0))
                .clamp(0.0, 1.0)
        };
        let delay = options::rx_hold(self.options.rx, score, self.radio.packet_airtime_ms(len));
        if delay < 50 { 0 } else { delay.min(32000) }
    }
    pub fn clear_privileged_replies(&mut self) {
        #[cfg(feature = "phone-service")]
        {
            self.signing = None;
        }
        for session in &mut self.sessions {
            session.telemetry = None
        }
        self.pending.retain(|p| !matches!(p.kind, 2 | 26 | 50 | 57));
        self.pushes
            .retain(|msg| !matches!(msg.first(), Some(0x85 | 0x86 | 0x8c)));
        self.inbox.retain(|m| !cli_reply(m));
    }
    pub fn reconnect(&mut self) {
        self.clear_privileged_replies();
        #[cfg(feature = "phone-radio")]
        {
            self.result = None;
        }
        self.v3 = false;
        self.sync = None
    }
    pub fn waiting(&self) -> bool {
        !self.inbox.is_empty()
    }
    fn push(&mut self, data: Vec<u8>) {
        if self.pushes.len() >= 12 {
            self.pushes.pop_front();
        }
        self.pushes.push_back(data)
    }
    fn contact(&self, key: &[u8]) -> Option<usize> {
        self.contacts.iter().position(|c| c.key() == key)
    }
    fn put(&mut self, raw: &[u8], now: u32, advert: Option<Vec<u8>>) -> Reply {
        if !matches!(raw.len(), 136 | 144 | 148) {
            return Err(INVALID);
        }
        let mut record = [0; 148];
        record[..raw.len()].copy_from_slice(raw);
        record[0] = 3;
        let key: Key = record[1..33].try_into().unwrap();
        if key == *self.id.public_key()
            || field(&record[100..132]).is_none()
            || (record[35] != 255 && Path::decode_wire(record[35], &record[36..100]).is_err())
        {
            return Err(INVALID);
        }
        let idx = self.contact(&key);

        if self
            .contacts
            .iter()
            .any(|c| c.key()[..6] == key[..6] && *c.key() != key)
        {
            return Err(INVALID);
        }
        let secret = self
            .id
            .shared_secret_with_ed25519_public(&key)
            .ok_or(INVALID)?;
        if idx.is_none() && self.contacts.len() == CONTACTS {
            let Some(i) = self
                .evictable()
                .filter(|_| advert.is_some() && self.auto[0] & 1 != 0 && self.sync.is_none())
            else {
                self.push(vec![0x90]);
                return Err(FULL);
            };
            let old = self.contacts.remove(i);
            let mut deleted = vec![0x8f];
            deleted.extend(old.key());
            self.push(deleted)
        }
        if cfg!(feature = "phone-large")
            && advert.is_some()
            && self.contacts.iter().filter(|c| c.advert.is_some()).count() >= 8
        {
            if let Some(old) = self
                .contacts
                .iter_mut()
                .filter(|c| c.advert.is_some())
                .min_by_key(|c| stamp(&c.record[144..]))
            {
                old.advert = None;
                old.last_path = None;
            }
        }
        record[144..].copy_from_slice(&now.to_le_bytes());
        let mut c = Contact {
            record,
            secret,
            advert,
            last_path: None,
            since: idx.map_or(0, |i| self.contacts[i].since),
        };
        if let Some(i) = idx {
            if c.advert.is_none() {
                c.advert = self.contacts[i].advert.take()
            }
            self.contacts[i] = c
        } else {
            self.contacts.push(c)
        }
        Ok(vec![0])
    }
    fn import(&mut self, p: &Packet, now: u32) -> Reply {
        let Payload::Advert(a) = &p.payload else {
            return Err(INVALID);
        };
        let app = a.app_data.as_ref().ok_or(INVALID)?;
        if !a.verify_signature() || a.public_key == *self.id.public_key() {
            return Err(INVALID);
        }
        let mut record = [0; 148];
        record[1..33].copy_from_slice(&a.public_key);
        record[33] = app.node_type.to_nibble();
        record[35] = 255;
        if let Some(i) = self.contact(&a.public_key) {
            let old = &self.contacts[i].record;
            if stamp(&old[132..136]) >= a.timestamp {
                return Err(4);
            }
            record[34..100].copy_from_slice(&old[34..100]);
        }
        if let Some(name) = &app.name {
            record[100..100 + name.len()].copy_from_slice(name.as_bytes())
        }
        record[132..136].copy_from_slice(&a.timestamp.to_le_bytes());
        if let Some((lat, lon)) = app.location {
            record[136..140].copy_from_slice(&lat.to_le_bytes());
            record[140..144].copy_from_slice(&lon.to_le_bytes())
        }
        self.put(
            &record,
            now,
            wire(Payload::Advert(a.clone()), None, self.path_mode),
        )
    }
    fn advert(&self, now: u32, flood: bool) -> Option<Vec<u8>> {
        let app = AdvertAppData {
            node_type: AdvertNodeType::Chat,
            name: Some(self.name.clone()),
            location: self.location(),
            feature1: None,
            feature2: None,
        };
        let public_key = *self.id.public_key();
        let mut data = public_key.to_vec();
        data.extend(now.to_le_bytes());
        data.extend(app.encode().ok()?);
        let payload = Payload::Advert(AdvertPayload {
            public_key,
            timestamp: now,
            signature: self.id.sign(&data),
            app_data: Some(app),
        });
        wire(payload, (!flood).then(Path::empty), self.path_mode)
    }
    fn send_dm<P: Platform, S: Storage>(&mut self, ctx: &AppContext<P, S>, cmd: &[u8]) -> Reply {
        let c = self
            .contacts
            .iter()
            .find(|c| c.key()[..6] == cmd[7..13])
            .ok_or(UNKNOWN)?;
        let text = &cmd[13..];
        if text.len() > 160
            || (cmd[2] > 3 && text.len() > 158)
            || text.contains(&0)
            || core::str::from_utf8(text).is_err()
        {
            return Err(INVALID);
        }
        let mut body = cmd[3..7].to_vec();
        body.push(cmd[2] & 3);
        body.extend(text);
        let tag = digest::<4>(&[&body, self.id.public_key()]);
        if cmd[2] > 3 {
            body.extend([0, cmd[2]])
        }
        let payload =
            Payload::TextMessage(encrypted(c, self.id.public_key()[0], &body).ok_or(INVALID)?);
        let path = c.path();
        let flood = path.is_none();
        let hops = path.as_ref().map_or(0, Path::hop_count) as u32;
        let packet = self.scoped(wire(payload, path, self.path_mode).ok_or(INVALID)?)?;
        let now = ctx.platform.now_millis();
        self.expected
            .retain(|e| now.saturating_sub(e.start) < 120000);
        // Stock ACKs do not include the destination. Do not attribute one to
        // the wrong recipient when sending identical texts in the same second.
        if self
            .expected
            .iter()
            .any(|e| e.tag == tag && e.peer != *c.key())
        {
            return Err(4);
        }
        if self.expected.len() >= 16 {
            return Err(FULL);
        }
        let air = self.radio.packet_airtime_ms(packet.len());
        ctx.enqueue_outbound(packet).map_err(|_| FULL)?;
        self.expected.retain(|e| e.tag != tag);
        self.expected.push_back(Expected {
            tag,
            peer: *c.key(),
            start: now,
        });
        let mut d = vec![6, flood as u8];
        d.extend(tag);
        let timeout = if flood {
            12000u32.max(500 + 16 * air)
        } else {
            4000 + 2000 * hops + 2 * air
        };
        d.extend(timeout.to_le_bytes());
        Ok(d)
    }
    fn confirm(&mut self, ack: &[u8], peer: Option<Key>, now: u64) -> bool {
        let Some(i) = self.expected.iter().position(|e| {
            ack.get(..4) == Some(&e.tag[..])
                && peer.is_none_or(|k| k == e.peer)
                && now.saturating_sub(e.start) < 120000
        }) else {
            return false;
        };
        let e = self.expected.remove(i).unwrap();
        let mut frame = vec![0x82];
        frame.extend(e.tag);
        frame.extend((now.saturating_sub(e.start) as u32).to_le_bytes());
        self.push(frame);
        true
    }
    // Called by the radio task even when there is no phone connection.
    pub(super) fn receive<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        p: &Packet,
        snr: i16,
    ) -> bool {
        #[cfg(feature = "phone-room")]
        if self.room_rx(ctx, p) {
            return true;
        }
        let mut consumed = false;
        self.handle_packet(ctx, p, snr, &mut consumed);
        consumed
    }
    fn handle_packet<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        p: &Packet,
        snr: i16,
        consumed: &mut bool,
    ) {
        if let (RouteType::Direct, RoutePath::Trace(path), Payload::Trace(payload)) =
            (p.route_type, &p.path, &p.payload)
        {
            *consumed = self.trace_result(payload, path, snr, ctx.platform.now_millis());
            return;
        }
        let Some(path) = p.normal_path() else { return };
        let flood = p.route_type == RouteType::Flood
            || (p.route_type == RouteType::TransportFlood && self.accepts_scope(p));
        if !flood && (p.route_type != RouteType::Direct || path.hop_count() != 0) {
            return;
        }
        let path_byte = if flood {
            path.encoded_length_byte().unwrap_or(0xff)
        } else {
            255
        };
        let now = ctx.platform.now_millis();
        let d = match &p.payload {
            Payload::GroupText(g) | Payload::GroupData(g) => {
                if self.inbox.len() >= INBOX - 4 {
                    return;
                }
                let mut data = vec![g.channel_hash];
                data.extend(g.mac);
                data.extend(&g.ciphertext);
                let sig = digest::<8>(&[&data]);
                if self.seen.contains(sig, now) {
                    return;
                }
                for (idx, ch) in self.channels.iter().enumerate() {
                    if ch.name.is_empty() || hash(&ch.key) != g.channel_hash {
                        continue;
                    }
                    let msg = if matches!(p.payload, Payload::GroupData(_)) {
                        if g.ciphertext.is_empty()
                            || !g.ciphertext.len().is_multiple_of(16)
                            || crypto::mac_for_ciphertext(&ch.key, &g.ciphertext) != Some(g.mac)
                        {
                            continue;
                        }
                        let Some(body) = crypto::decrypt_payload(&ch.key, &g.ciphertext) else {
                            continue;
                        };
                        let Some(payload) = body.get(..3 + usize::from(body[2])) else {
                            continue;
                        };
                        if payload[..2] == [0, 0] || payload[2] > 165 {
                            continue;
                        }
                        let mut m =
                            vec![27, snr.clamp(-128, 127) as u8, 0, 0, idx as u8, path_byte];
                        m.extend(payload);
                        Some(m)
                    } else {
                        incoming(&ch.key, idx as u8, &data, snr, path_byte, true)
                    };
                    if let Some(msg) = msg {
                        self.inbox.push_back(msg.into_boxed_slice().into_vec());
                        self.seen.touch(sig, now);
                        break;
                    }
                }
                return;
            }
            Payload::Advert(a) => {
                // Manual by default. Optional eviction happens after verification.
                let existing = self.contact(&a.public_key);
                if a.public_key == *self.id.public_key() {
                    return;
                }
                if let Some(i) = existing {
                    if a.timestamp <= stamp(&self.contacts[i].record[132..136]) {
                        return;
                    }
                } else {
                    let Some(t) = a.app_data.as_ref().map(|app| app.node_type.to_nibble()) else {
                        return;
                    };
                    if self.info[47] != 0
                        || !(1..=4).contains(&t)
                        || self.auto[0] & (1 << t) == 0
                        || (self.auto[1] != 0 && path.hop_count() > self.auto[1] as usize)
                    {
                        return;
                    }
                }
                if self
                    .last_advert
                    .is_some_and(|t| now.saturating_sub(t) < 500)
                {
                    return;
                }
                self.last_advert = Some(now);
                let time = ctx.platform.now_seconds();
                if self.import(p, time).is_ok()
                    && let Some(i) = self.contact(&a.public_key)
                {
                    let mut frame = vec![22];
                    frame.extend(time.to_le_bytes());
                    if path.encode_wire(&mut frame).is_ok() {
                        self.contacts[i].last_path = Some(frame)
                    }
                    if existing.is_some() {
                        let mut n = vec![0x80];
                        n.extend(a.public_key);
                        self.push(n)
                    } else {
                        let mut n = self.contacts[i].record.to_vec();
                        n[0] = 0x8a;
                        self.push(n)
                    }
                }
                return;
            }
            Payload::Ack(a) => {
                *consumed =
                    self.keepalive_ack(&a.ack_hash, now) || self.confirm(&a.ack_hash, None, now);
                return;
            }
            #[cfg(feature = "phone-admin")]
            Payload::Request(d) if self.info[46] & 3 != 0 => d,
            Payload::TextMessage(d) | Payload::Path(d) | Payload::Response(d) => d,
            _ => return,
        };
        if d.destination_hash != self.id.public_key()[0] || !d.has_complete_ciphertext_blocks() {
            return;
        }
        let mut matches = self.contacts.iter().enumerate().filter(|(_, c)| {
            c.key()[0] == d.source_hash
                && crypto::mac_for_ciphertext(&c.secret, &d.ciphertext) == Some(d.mac)
        });
        let Some((i, c)) = matches.next() else { return };
        if matches.next().is_some() {
            return;
        }
        let peer = *c.key();
        let Some(body) = crypto::decrypt_payload(&c.secret, &d.ciphertext) else {
            return;
        };
        #[cfg(feature = "phone-admin")]
        if matches!(p.payload, Payload::Request(_)) {
            let sig = digest::<8>(&[b"telemetry", &peer, &body]);
            if !self.seen.contains(sig, now)
                && let Some(bytes) = self.telemetry_reply(ctx, c, &body, flood, path)
                && ctx.enqueue_outbound_after(bytes, 200).is_ok()
            {
                self.seen.touch(sig, now);
                *consumed = true
            }
            return;
        }
        if matches!(p.payload, Payload::Response(_)) {
            *consumed = self.response(peer, &body, None, now);
            return;
        }
        if matches!(p.payload, Payload::Path(_)) {
            if let Ok(r) = PathPlaintext::decode(&body)
                && match r.extra_type {
                    Some(PayloadKind::Ack) => self.confirm(&r.extra_payload, Some(peer), now),
                    Some(PayloadKind::Response) => {
                        self.response(peer, &r.extra_payload, Some((&r.path, path)), now)
                    }
                    _ => false,
                }
            {
                *consumed = true;
                self.contacts[i].set_path(Some(&r.path), ctx.platform.now_seconds());
                let mut n = vec![0x81];
                n.extend(peer);
                self.push(n);
            }
            return;
        }
        let kind = body[4] >> 2;
        if kind > 2 {
            return;
        }
        // Type 1 is also used for commands sent TO the local repeater.
        // Only accept a reply while a command to this peer is outstanding.
        if kind == 1 {
            let Some(index) = self
                .pending
                .iter()
                .position(|r| r.kind == 2 && r.peer == peer && r.expires > now)
            else {
                return;
            };
            self.pending.swap_remove(index);
        }
        let offset = if kind == 2 { 9 } else { 5 };
        let Some(text) = field(&body[offset..]) else {
            return;
        };
        if text.is_empty() || text.len() > 160 {
            return;
        }
        let end = offset + text.len();
        if kind == 2 && c.record[33] != 3 {
            return;
        }
        *consumed = true;
        // A room may retry after a checkpoint and reset lost the RAM dedup cache.
        let already_saved = kind == 2 && c.since != 0 && stamp(&body[..4]) <= c.since;
        let sig = digest::<8>(&[&peer, &body[..4], &[kind], &body[5..end]]);
        if !already_saved && !self.seen.contains(sig, now) {
            if self.inbox.len() >= INBOX {
                return;
            } // Never ACK a message we couldn't retain.
            let mut frame = vec![16, snr.clamp(-128, 127) as u8, 0, 0];
            frame.extend(&peer[..6]);
            frame.extend([path_byte, kind]);
            frame.extend(&body[..4]);
            frame.extend(&body[5..end]);
            self.inbox.push_back(frame.into_boxed_slice().into_vec());
            self.seen.touch(sig, now)
        }
        if kind == 1 {
            return;
        }
        // A fresh retry deserves another ACK, an immediate duplicate flood does not.
        let repeat = digest::<8>(&[&peer, &d.ciphertext]);
        if self
            .last_ack
            .iter()
            .any(|(k, t)| *k == repeat && now.saturating_sub(*t) < 4000)
        {
            return;
        }
        let mut ack = digest::<4>(&[
            &body[..end],
            if kind == 2 {
                self.id.public_key()
            } else {
                &peer
            },
        ])
        .to_vec();
        if kind == 0 {
            ack.extend([
                body.get(end + 1).copied().unwrap_or(0),
                ctx.platform.random_u32() as u8,
            ]);
        }
        let packet = if flood {
            let Ok(inner) = (PathPlaintext {
                path: path.clone(),
                extra_type: Some(PayloadKind::Ack),
                extra_payload: ack,
            })
            .encode() else {
                return;
            };
            let Some(enc) = encrypted(c, self.id.public_key()[0], &inner) else {
                return;
            };
            wire(Payload::Path(enc), None, self.path_mode)
        } else {
            wire(
                Payload::Ack(AckPayload { ack_hash: ack }),
                c.path(),
                self.path_mode,
            )
        };
        if kind == 2 {
            self.contacts[i].since = self.contacts[i].since.max(stamp(&body[..4]));
        }
        if let Some(packet) = packet.and_then(|b| self.scoped(b).ok())
            && ctx.enqueue_outbound_after(packet.clone(), 200).is_ok()
        {
            if self.info[44] > 0
                && !flood
                && let Ok(mut extra) = Packet::decode(&packet)
                && let Payload::Ack(a) = extra.payload
            {
                extra.payload = Payload::Multipart(mcrs_protocol::MultipartPayload {
                    remaining: 1,
                    sub_type: PayloadKind::Ack,
                    sub_payload: a.ack_hash,
                });
                if let Ok(bytes) = extra.encode() {
                    let _ = ctx.enqueue_outbound_after(bytes, 500);
                }
            }
            if self.last_ack.len() >= 16 {
                self.last_ack.pop_front();
            }
            self.last_ack.push_back((repeat, now))
        }
    }
    fn stats(&self, s: super::Status, kind: u8) -> Reply {
        let mut out = vec![24, kind];
        match kind {
            0 => {
                out.extend(s.battery_millivolts.unwrap_or(0).to_le_bytes());
                out.extend((s.uptime_seconds as u32).to_le_bytes());
                out.extend([0, 0, s.outbound_queue_len.min(255) as u8])
            }
            1 => {
                out.extend(s.noise_floor_dbm.unwrap_or(0).to_le_bytes());
                out.extend([
                    s.last_rssi.clamp(-128, 127) as u8,
                    s.last_snr_quarters.clamp(-128, 127) as u8,
                ]);
                out.extend((s.tx_airtime_ms / 1000).to_le_bytes());
                out.extend((s.rx_airtime_ms / 1000).to_le_bytes())
            }
            2 => {
                for v in [
                    s.packets_received,
                    s.packets_sent,
                    s.sent_flood,
                    s.sent_direct,
                    s.received_flood,
                    s.received_direct,
                    s.packet_errors,
                ] {
                    out.extend(v.to_le_bytes())
                }
            }
            _ => return Err(INVALID),
        }
        Ok(out)
    }
    // One frame at a time, so a contact dump never exhausts the BLE TX queue.
    pub fn pump(&mut self, limit: usize, mut notify: impl FnMut(&[u8]) -> bool) -> bool {
        #[cfg(feature = "phone-radio")]
        {
            if self.tuning {
                return true;
            }
            if let Some(ok) = self.result {
                if notify(if ok { &[0] } else { &[1, 4] }) {
                    self.result = None
                }
                return true;
            }
        }
        if let Some((mut i, since, mut latest)) = self.sync {
            while let Some(c) = self.contacts.get(i) {
                let t = stamp(&c.record[144..]);
                latest = latest.max(t);
                if since == 0 || t > since {
                    if notify(&c.record) {
                        self.sync = Some((i + 1, since, latest))
                    }
                    return true;
                }
                i += 1;
            }
            let mut end = vec![4];
            end.extend(latest.to_le_bytes());
            if notify(&end) {
                self.sync = None
            }
            return true;
        }
        if let Some(next) = self.pushes.front() {
            // Unsolicited hints are best effort. Never wedge command processing on a small MTU.
            if next.len() > limit || notify(next) {
                self.pushes.pop_front();
            }
            return true;
        }
        false
    }
    pub fn log_frame(&mut self) -> Option<Vec<u8>> {
        self.options.monitor.take()
    }
    fn dispatch<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
    ) -> Reply {
        let now = ctx.platform.now_seconds();
        let reply = match cmd {
            #[cfg(feature = "phone-service")]
            [23 | 24 | 25 | 33 | 34 | 35 | 51 | 55 | 65, ..] => {
                return self.service(ctx, cmd, limit);
            }
            [22, version, ..] => {
                self.v3 = *version >= 3;
                let mut d = vec![13, 8, (CONTACTS / 2) as u8, CHANNELS as u8];
                d.resize(20, 0);
                d.extend(b"MCRS Solar P1");
                d.resize(60, 0);
                d.extend(b"0.3.2-ble-test");
                d.resize(80, 0);
                d
            }
            [1, ..] if cmd.len() >= 8 => {
                self.sync = None;
                self.options.live = true;
                self.info.clone()
            }
            [2, 0, ..] if cmd.len() >= 14 => return self.send_dm(ctx, cmd),
            [2, 1 | 3, ..] if cmd.len() >= 14 => {
                let key = *self
                    .contacts
                    .iter()
                    .find(|c| c.key()[..6] == cmd[7..13])
                    .ok_or(UNKNOWN)?
                    .key();
                return self.request(ctx, 2, &key, cmd);
            }
            [36, data @ ..] => return self.trace(ctx, data, limit),
            [26, ..] if cmd.len() >= 33 => return self.request(ctx, 26, &cmd[1..33], &cmd[33..]),
            [50 | 57, ..] if cmd.len() >= 34 => {
                return self.request(ctx, cmd[0], &cmd[1..33], &cmd[33..]);
            }
            [27, key @ ..] if key.len() == 32 => return self.request(ctx, 27, key, &[]),
            [39, _, _, _, key @ ..] if key.len() == 32 => return self.request(ctx, 39, key, &[]),
            [52, 0, key @ ..] if key.len() == 32 => return self.request(ctx, 52, key, &[]),
            [28, key @ ..] if key.len() == 32 => {
                if !self.connected(key, ctx.platform.now_millis()) {
                    return Err(UNKNOWN);
                }
                vec![0]
            }
            [29, key @ ..] if key.len() == 32 => {
                self.logout(key);
                vec![0]
            }
            [3, 0, index, rest @ ..] if rest.len() > 4 => {
                let ch = self
                    .channels
                    .get(*index as usize)
                    .filter(|ch| !ch.name.is_empty())
                    .ok_or(UNKNOWN)?;
                let mut p = outgoing(&ch.key, &self.name, &rest[..4], &rest[4..]).ok_or(INVALID)?;
                p[1] = self.path_mode << 6;
                let sig = digest::<8>(&[&p[2..]]);
                ctx.enqueue_outbound(self.scoped(p)?).map_err(|_| FULL)?;
                self.seen.touch(sig, ctx.platform.now_millis());
                vec![0]
            }
            [4] | [4, _, _, _, _] => {
                if self.sync.is_some() || (!self.contacts.is_empty() && limit < 148) {
                    return Err(4);
                }
                self.sync = Some((0, if cmd.len() == 5 { stamp(&cmd[1..]) } else { 0 }, 0));
                vec![2, self.contacts.len() as u8, 0, 0, 0]
            }
            [5] => {
                let mut d = vec![9];
                d.extend(now.to_le_bytes());
                d
            }
            [6, _, _, _, _] => {
                ctx.platform.set_wall_clock_if_forward(stamp(&cmd[1..]));
                vec![0]
            }
            [7] | [7, 0 | 1] => {
                let adv = self.advert(now, cmd.get(1) == Some(&1)).ok_or(INVALID)?;
                ctx.enqueue_outbound(self.scoped(adv)?).map_err(|_| FULL)?;
                vec![0]
            }
            [8, bytes @ ..] if (1..=31).contains(&bytes.len()) => {
                let name = field(bytes)
                    .filter(|n| !n.trim().is_empty() && !n.contains(':'))
                    .ok_or(INVALID)?;
                self.name = name.into();
                self.info.truncate(58);
                self.info.extend(name.as_bytes());
                vec![0]
            }
            [9, ..] => return self.put(cmd, now, None),
            [10] => {
                let Some(msg) = self.inbox.front() else {
                    return Ok(vec![10]);
                };
                let mut d = msg.clone();
                if !self.v3 && d[0] != 27 {
                    let kind = if d[0] == 16 { 7 } else { 8 };
                    d.drain(..3);
                    d[0] = kind
                }
                d
            }
            [13 | 15 | 30, key @ ..] if key.len() == 32 => {
                let i = self.contact(key).ok_or(UNKNOWN)?;
                match cmd[0] {
                    30 => self.contacts[i].record.to_vec(),
                    13 => {
                        self.contacts[i].set_path(None, now);
                        vec![0]
                    }
                    _ => {
                        self.contacts.remove(i);
                        self.logout(key);
                        self.pushes.clear();
                        self.expected.retain(|e| e.peer != key);
                        self.inbox.retain(|m| m[0] != 16 || m[4..10] != key[..6]);
                        self.sync = None;
                        vec![0]
                    }
                }
            }
            [16, key @ ..] if key.len() == 32 => {
                let adv = self
                    .contact(key)
                    .and_then(|i| self.contacts[i].advert.as_ref())
                    .ok_or(UNKNOWN)?;
                let p = Packet::decode(adv).map_err(|_| INVALID)?;
                let data = wire(p.payload, Some(Path::empty()), 0).ok_or(INVALID)?;
                ctx.enqueue_outbound(data).map_err(|_| FULL)?;
                vec![0]
            }
            [17, key @ ..] if key.is_empty() || key.len() == 32 => {
                let adv = if key.is_empty() || key == self.id.public_key() {
                    self.advert(now, true)
                } else {
                    self.contact(key)
                        .and_then(|i| self.contacts[i].advert.clone())
                }
                .ok_or(UNKNOWN)?;
                let mut d = vec![11];
                d.extend(adv);
                d
            }
            [18, data @ ..] => {
                return self.import(&Packet::decode(data).map_err(|_| INVALID)?, now);
            }
            [20] => {
                let mut d = vec![12];
                d.extend(ctx.status().battery_millivolts.unwrap_or(0).to_le_bytes());
                let used = if self.options.journal {
                    self.stored_bytes().div_ceil(1024) as u32
                } else {
                    0
                };
                d.extend(used.to_le_bytes());
                d.extend(if self.options.journal { 32u32 } else { 0 }.to_le_bytes());
                d
            }
            [31, i] => {
                let c = self.channels.get(*i as usize).ok_or(UNKNOWN)?;
                let mut d = vec![18, *i];
                d.extend(c.name.as_bytes());
                d.resize(34, 0);
                d.extend(&c.key[..16]);
                d
            }
            [32, i, bytes @ ..] if bytes.len() == 48 => {
                let ch = self.channels.get_mut(*i as usize).ok_or(UNKNOWN)?;
                let name = field(&bytes[..32]).ok_or(INVALID)?;
                if name.len() > 31 || (!name.is_empty() && bytes[32..] == [0; 16]) {
                    return Err(INVALID);
                }
                let mut key = [0; 32];
                if !name.is_empty() {
                    key[..16].copy_from_slice(&bytes[32..])
                }
                if key != ch.key {
                    self.inbox
                        .retain(|m| !matches!(m[0], 17 | 27) || m[4] != *i)
                }
                *ch = Channel {
                    name: name.into(),
                    key,
                };
                vec![0]
            }
            [62, i, len, rest @ ..] => {
                let ch = self
                    .channels
                    .get(*i as usize)
                    .filter(|c| !c.name.is_empty())
                    .ok_or(UNKNOWN)?;
                let (path, used) = if *len == 255 {
                    (None, 0)
                } else {
                    let (p, n) = Path::decode_wire(*len, rest).map_err(|_| INVALID)?;
                    (Some(p), n)
                };
                let data = &rest[used..];
                if !(2..=167).contains(&data.len()) || data[..2] == [0, 0] {
                    return Err(INVALID);
                }
                let mut body = vec![data[0], data[1], (data.len() - 2) as u8];
                body.extend(&data[2..]);
                let (mac, ciphertext) = crypto::encrypt_payload(&ch.key, &body).ok_or(INVALID)?;
                let channel_hash = hash(&ch.key);
                let sig = digest::<8>(&[&[channel_hash], &mac, &ciphertext]);
                let packet = wire(
                    Payload::GroupData(mcrs_protocol::GroupEncryptedPayload {
                        channel_hash,
                        mac,
                        ciphertext,
                    }),
                    path,
                    self.path_mode,
                )
                .ok_or(INVALID)?;
                ctx.enqueue_outbound(self.scoped(packet)?)
                    .map_err(|_| FULL)?;
                self.seen.touch(sig, ctx.platform.now_millis());
                vec![0]
            }
            #[cfg(feature = "phone-gps")]
            [40] | [41, ..] => return self.gps_setting(cmd),
            #[cfg(not(feature = "phone-gps"))]
            [40] => vec![21],
            [56, t] => return self.stats(ctx.status(), *t),
            [42, _, key @ ..] if key.len() == 32 => self
                .contact(key)
                .and_then(|i| self.contacts[i].last_path.clone())
                .ok_or(UNKNOWN)?,
            [38, manual, tail @ ..]
                if *manual <= 1
                    && tail.len() <= 3
                    && tail.first().is_none_or(|v| {
                        *v == 0
                            || (cfg!(feature = "phone-admin")
                                && *v < 64
                                && (0..3).all(|i| (*v >> (2 * i)) & 3 != 3))
                    })
                    && tail.iter().skip(1).all(|v| *v <= 1) =>
            {
                self.info[47] = *manual;
                for (i, value) in tail.iter().enumerate() {
                    self.info[46 - i] = *value;
                }
                vec![0]
            }
            [58, mask, rest @ ..] if mask & !31 == 0 && rest.len() <= 1 => {
                self.auto = [*mask, rest.first().copied().unwrap_or(self.auto[1]).min(64)];
                vec![0]
            }
            [59] => vec![25, self.auto[0], self.auto[1]],
            [14 | 21 | 43 | 54 | 60 | 63 | 64, ..] => return self.settings(cmd),
            [61, 0, mode] if *mode <= 2 => {
                self.path_mode = *mode;
                vec![0]
            }
            _ => return Err(1),
        };
        Ok(reply)
    }
    pub fn command<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
        notify: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        self.checked_command(ctx, cmd, limit, false, notify)
    }
    #[cfg(feature = "phone-admin")]
    pub fn admin_command<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
        admin: &super::phone_admin::Admin,
        notify: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        self.checked_command(
            ctx,
            cmd,
            limit,
            admin.allowed(ctx.platform.now_millis()),
            notify,
        )
    }
    fn checked_command<P: Platform, S: Storage>(
        &mut self,
        ctx: &AppContext<P, S>,
        cmd: &[u8],
        limit: usize,
        unlocked: bool,
        mut notify: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        if !unlocked && cmd == [10] {
            self.inbox.retain(|m| !cli_reply(m));
        }
        // Stock repeaters may treat ordinary text as legacy command input.
        // Remember login destinations for the entire boot, even after logout.
        let restricted = match cmd {
            [38, _, mode, ..] if *mode != 0 => true,
            [
                11 | 12 | 19 | 21 | 23 | 24 | 25 | 26 | 33 | 34 | 35 | 37 | 41 | 50 | 51 | 55 | 57
                | 65 | 66,
                ..,
            ]
            | [2, 1 | 3, ..] => true,
            [2, 0, ..] if cmd.len() >= 13 => {
                self.managed.iter().any(|k| k[..6] == cmd[7..13])
                    || self
                        .contacts
                        .iter()
                        .any(|c| c.key()[..6] == cmd[7..13] && c.record[33] == 2)
            }
            _ => false,
        };
        if restricted && !unlocked {
            return notify(&[1, 4]);
        }
        #[cfg(feature = "phone-radio")]
        if matches!(cmd.first(), Some(11 | 12)) {
            return match self.change(ctx, cmd) {
                Ok(()) => true,
                Err(e) => notify(&[1, e]),
            };
        }
        let reply = self
            .dispatch(ctx, cmd, limit)
            .unwrap_or_else(|code| vec![1, code]);
        if reply.len() > limit {
            return notify(&[1, 4]);
        }
        let ok = notify(&reply);
        if ok && cmd == [10] && matches!(reply[0], 7 | 8 | 16 | 17 | 27) {
            self.inbox.pop_front();
        }
        if ok && cmd.first() == Some(&4) && self.contacts.is_empty() && self.sync.is_some() {
            self.pump(limit, notify);
        }
        ok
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
        assert_eq!(
            outgoing(&PUBLIC, "P1", &[1, 2, 3, 4], b"test").unwrap(),
            SAMPLE
        );
        assert_eq!(
            incoming(&PUBLIC, 0, &SAMPLE[2..], -8, 2, true).unwrap(),
            b"\x11\xf8\0\0\0\x02\0\x01\x02\x03\x04P1: test"
        );
        for end in 2..SAMPLE.len() {
            assert!(incoming(&PUBLIC, 0, &SAMPLE[2..end], 0, 0, true).is_none())
        }
        let mut bad = SAMPLE;
        bad[3] ^= 1;
        assert!(incoming(&PUBLIC, 0, &bad[2..], 0, 0, true).is_none());
    }
    #[test]
    fn text_limits() {
        for bad in [&b"a\0b"[..], b" ", b"\xff", &[65; 157]] {
            assert!(outgoing(&PUBLIC, "P1", &[0; 4], bad).is_none())
        }
        assert_eq!(
            outgoing(&PUBLIC, "P1", &[0; 4], &[65; 156]).unwrap().len(),
            181
        );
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
            if cmd != 7 {
                let _ = ask(&mut app, &[cmd]);
            }
        }
        assert_eq!(ctx.status().outbound_queue_len, 0);
        assert_eq!(ask(&mut app, &[3, 0, 1, 1, 2, 3, 4, 65]), [vec![1, 2]]);
        assert_eq!(ask(&mut app, b"\x03\0\0\x01\x02\x03\x04other"), [vec![0]]);
        assert_eq!(ctx.status().outbound_queue_len, 1);
        app.receive(&ctx, &mcrs_protocol::Packet::decode(&SAMPLE).unwrap(), 12);
        assert!(app.waiting());
        assert!(app.command(&ctx, &[10], 12, |v| v == [1, 4]));
        assert!(!app.command(&ctx, &[10], 244, |_| false));
        assert!(app.waiting());
        assert_eq!(&ask(&mut app, &[10])[0][11..], b"P1: test");
        assert_eq!(ask(&mut app, &[10]), [vec![10]]);
        let mut two_byte = SAMPLE;
        two_byte[1] = 0x40;
        app.seen = SeenPacketCache::new(100);
        app.receive(&ctx, &mcrs_protocol::Packet::decode(&two_byte).unwrap(), 12);
        assert_eq!(ask(&mut app, &[10])[0][5], 0x40);
        ask(&mut app, &[22, 2]);
        app.seen = SeenPacketCache::new(100);
        app.receive(&ctx, &mcrs_protocol::Packet::decode(&SAMPLE).unwrap(), 12);
        assert_eq!(
            &ask(&mut app, &[10])[0],
            b"\x08\0\0\0\x01\x02\x03\x04P1: test"
        );
    }
    use super::super::{
        config::AppConfig,
        crypto::tests::{TestPlatform, ready},
    };
    type Ctx = AppContext<TestPlatform, crate::platform::NoStorage>;
    fn pair(seed: u8) -> (Ctx, Companion) {
        let mut cfg = AppConfig::generated_defaults([seed; 32]);
        cfg.set_path_hash_mode(1).unwrap();
        let ctx = AppContext::new(TestPlatform, cfg, crate::platform::NoStorage);
        let mut app = ready(Companion::new(&ctx));
        app.v3 = true;
        (ctx, app)
    }
    #[test]
    fn roof_receives_39_complete_texts_before_phone_reconnects() {
        let (ctx, mut app) = pair(1);
        for i in 1..=39u8 {
            let bytes = outgoing(&PUBLIC, "H01", &[i, 0, 0, 1], &[b'x'; 114]).unwrap();
            let packet = Packet::decode(&bytes).unwrap();
            app.receive(&ctx, &packet, 8);
            app.receive(&ctx, &packet, 8);
        }
        assert_eq!(app.inbox.len(), 39);
        for i in 1..=39u8 {
            assert!(app.command(&ctx, &[10], 244, |v| {
                assert_eq!(v[7], i);
                assert_eq!(&v[11..16], b"H01: ");
                assert_eq!(&v[16..], &[b'x'; 114]);
                true
            }));
        }
        assert!(!app.waiting());
    }
    #[test]
    fn save_priority_and_recovery() {
        let (_, mut a) = pair(1);
        let (_, b) = pair(2);
        let empty = a.important(&[]);
        add(&mut a, &b);
        let saved = a.important(&[]);
        assert_ne!(empty, saved);
        let first = a.snapshot(1, &[]).unwrap();
        a.contacts[0].record[132..148].fill(8);
        a.contacts[0].set_path(Some(&Path::empty()), 100);
        a.contacts[0].since = 102;
        a.inbox.push_back(vec![17; 12]);
        assert_eq!(saved, a.important(&[]));
        assert_ne!(saved, a.important(&[1; 27]));
        a.channels[0].key[0] ^= 1;
        assert_ne!(saved, a.important(&[]));
        a.channels[0].key[0] ^= 1;
        a.contacts[0].record[34] ^= 1;
        assert_ne!(saved, a.important(&[]));
        let second = a.snapshot(2, &[]).unwrap();
        for n in (0..store::SIZE)
            .step_by(256)
            .chain([4, 8, store::SIZE - 4, store::SIZE - 1])
        {
            let mut cut = vec![255; store::SIZE];
            cut[..n].copy_from_slice(&second[..n]);
            let mut banks = store::Banks::default();
            banks.inspect(0, &cut);
            assert_eq!(banks.blocked, n == 4);
            assert_eq!(banks.newest, None);
            banks.inspect(1, &first);
            assert_eq!(banks.newest, Some((1, 1)));
        }
        let mut banks = store::Banks::default();
        banks.inspect(0, &second);
        banks.inspect(1, &first);
        assert_eq!(banks.newest, Some((2, 0)));
        banks.inspect(1, &vec![1; store::SIZE]);
        assert!(banks.blocked);
    }
    #[cfg(feature = "phone-room")]
    #[test]
    fn room_members_catch_up_after_server_restart() {
        let (rs, mut srv) = pair(1);
        let (ca, mut a) = pair(2);
        let (cb, mut b) = pair(3);
        assert!(srv.enable_room([9; 32], digest(&[b"test"])));
        assert_eq!(srv.room_command(&rs, "room advert"), "OK");
        let adv = take(&rs);
        a.import(&adv, 100).unwrap();
        b.import(&adv, 100).unwrap();
        let key = *srv.room.as_ref().unwrap().id.public_key();
        let mut login = vec![26];
        login.extend(key);
        login.extend(b"test");
        a.dispatch(&ca, &login, 244).unwrap();
        assert!(srv.receive(&rs, &take(&ca), 12));
        a.receive(&ca, &take(&rs), 12);
        let mut dm = vec![2, 0, 0, 101, 0, 0, 0];
        dm.extend(&key[..6]);
        dm.extend(b"hello");
        a.dispatch(&ca, &dm, 244).unwrap();
        assert!(srv.receive(&rs, &take(&ca), 12));
        let _ack = take(&rs);
        let image = srv.snapshot(1, &[]).unwrap();
        let (rs, mut server) = pair(1);
        assert!(server.enable_room([9; 32], digest(&[b"test"])));
        server.restore(&image).unwrap();
        b.dispatch(&cb, &login, 244).unwrap();
        assert!(server.receive(&rs, &take(&cb), 12));
        b.receive(&cb, &take(&rs), 12);
        for now in [8000, 16000] {
            let packet = server.room.as_mut().unwrap().next_push(now).unwrap();
            assert!(b.receive(&cb, &Packet::decode(&packet).unwrap(), 12));
            assert_eq!(b.inbox.len(), 1);
            assert!(b.inbox[0].ends_with(b"hello"));
            let ack = take(&cb);
            if now == 16000 {
                assert!(server.receive(&rs, &ack, 12))
            }
        }
        assert!(server.room.as_mut().unwrap().next_push(30000).is_none());
    }
    #[test]
    fn capacity_and_permissions() {
        let (ctx, mut a) = pair(1);
        let caps = a.dispatch(&ctx, &[22, 3], 244).unwrap();
        assert_eq!(&caps[2..4], &[(CONTACTS / 2) as u8, 40]);
        assert!(a.command(&ctx, &[23], 244, |r| r == [1, 4]));
        let (_, b) = pair(2);
        add(&mut a, &b);
        let mut rec = a.contacts[0].record;
        for i in 1..CONTACTS {
            let mut seed = [0xaa; 32];
            seed[..4].copy_from_slice(&(i as u32).to_le_bytes());
            let id = Identity::from_private_key(super::super::identity::PrivateKey::Seed(seed));
            rec[1..33].copy_from_slice(id.public_key());
            a.put(&rec, 123, None).unwrap();
        }
        let mut m = vec![1; 180];
        m[0] = 16;
        m[11] = 0;
        m[4..10].copy_from_slice(&rec[1..7]);
        a.inbox.resize(INBOX, m);
        #[cfg(not(feature = "phone-large"))]
        {
            #[cfg(feature = "phone-room")]
            {
                assert!(a.enable_room([9; 32], digest(&[b"test"])));
                for i in 1..=32 {
                    a.room
                        .as_mut()
                        .unwrap()
                        .posts
                        .add([1; 32], &"X".repeat(151), i, 0);
                }
            }
            let snap = a.snapshot(1, &[42; 27]).unwrap();
            let (_, mut blank) = pair(1);
            #[cfg(feature = "phone-room")]
            assert!(blank.enable_room([9; 32], digest(&[b"test"])));
            blank.restore(&snap).unwrap();
            assert_eq!(blank.inbox, a.inbox);
            assert_eq!(blank.contacts.len(), CONTACTS);
        }
        #[cfg(feature = "phone-large")]
        assert!(a.snapshot(1, &[]).is_none());
    }
    #[cfg(feature = "phone-admin")]
    #[test]
    fn telemetry_opt_in_and_discovery_mask() {
        let (ca, mut a) = pair(1);
        let (cb, mut b) = pair(2);
        add(&mut a, &b);
        add(&mut b, &a);
        cb.set_battery_millivolts(Some(4050));
        let mut req = vec![52, 0];
        req.extend(b.id.public_key());
        a.dispatch(&ca, &req, 244).unwrap();
        let query = take(&ca);
        assert!(!b.receive(&cb, &query, 1));
        assert!(b.command(&cb, &[38, 1, 10], 244, |r| r == [1, 4]));
        b.coordinates(45000000, 23000000).unwrap();
        b.dispatch(&cb, &[38, 1, 5], 244).unwrap();
        assert!(!b.receive(&cb, &query, 1));
        b.contacts[0].record[34] = 6;
        assert!(b.receive(&cb, &query, 1));
        assert!(!b.receive(&cb, &query, 1));
        let response = take(&cb);
        assert!(a.receive(&ca, &response, 1));
        assert!(a.pushes.iter().any(|p| p.first() == Some(&0x8d)));
        assert!(a.contacts[0].path().is_some());
    }
    #[test]
    fn scoped_flood_and_timing_settings() {
        let (ctx, mut a) = pair(1);
        let mut set = vec![63];
        set.extend(b"rescue");
        set.resize(32, 0);
        set.extend([77; 16]);
        a.dispatch(&ctx, &set, 244).unwrap();
        let wire = a.advert(111, true).unwrap();
        let flooded = Packet::decode(&a.scoped(wire.clone()).unwrap()).unwrap();
        assert!(a.accepts_scope(&flooded));
        a.dispatch(&ctx, &[54, 1], 244).unwrap();
        assert!(!a.accepts_scope(&flooded));
        assert_eq!(a.scoped(wire.clone()).unwrap(), wire);
        a.disconnect();
        assert!(a.accepts_scope(&flooded));
        let mut timing = vec![21];
        timing.extend(10000u32.to_le_bytes());
        timing.extend(3000u32.to_le_bytes());
        assert!(a.command(&ctx, &timing, 244, |r| r == [1, 4]));
        a.dispatch(&ctx, &timing, 244).unwrap();
        assert_eq!(a.duty_limit(100), 25);
        assert_eq!(a.duty_limit(10), 10);
        assert!(a.flood_hold(-100, 100) > a.flood_hold(40, 100));
        let image = a.snapshot(1, &[]).unwrap();
        let (_, mut restored) = pair(1);
        restored.restore(&image).unwrap();
        assert!(restored.accepts_scope(&flooded));
        assert_eq!(restored.duty_limit(100), 25);
    }
    #[cfg(all(feature = "phone-service", not(feature = "phone-journal")))]
    #[test]
    fn bench_sign_reset_and_import() {
        let (ctx, mut a) = pair(1);
        let (_, b) = pair(2);
        let mut import = vec![24];
        import.extend(b.id.service_key());
        assert!(a.command(&ctx, &import, 244, |r| r == [1, 4]));
        let boot = *a.id.public_key();
        a.dispatch(&ctx, &import, 244).unwrap();
        assert_eq!(a.id.public_key(), b.id.public_key());
        a.dispatch(&ctx, &[33], 244).unwrap();
        a.dispatch(&ctx, &[34, 5, 6], 244).unwrap();
        assert_eq!(
            &a.dispatch(&ctx, &[35], 244).unwrap()[1..],
            &b.id.sign(&[5, 6])
        );
        a.dispatch(&ctx, &[33], 244).unwrap();
        a.clear_privileged_replies();
        assert!(a.dispatch(&ctx, &[35], 244).is_err());
        a.dispatch(&ctx, b"\x33reset", 244).unwrap();
        assert_eq!(*a.id.public_key(), boot);
        a.journal_enabled();
        assert!(a.dispatch(&ctx, &import, 244).is_err());
    }
    #[test]
    fn oversized_hint_does_not_block_commands() {
        let (_, mut a) = pair(1);
        a.push(vec![0x8a; 148]);
        assert!(a.pump(100, |_| panic!()));
        assert!(!a.pump(100, |_| false));
    }
    #[cfg(feature = "phone-radio")]
    #[test]
    fn retune_is_bounded_and_waits_for_driver() {
        let mut cfg = AppConfig::generated_defaults([12; 32]);
        let mut r = cfg.radio();
        r.receive_frequency_hz = 910525000;
        cfg.set_radio(r).unwrap();
        let ctx = AppContext::new(TestPlatform, cfg, crate::platform::NoStorage);
        let mut a = ready(Companion::new(&ctx));
        assert!(a.change(&ctx, &[12, 127]).is_err());
        let mut cmd = vec![11];
        cmd.extend(902000u32.to_le_bytes());
        cmd.extend(125000u32.to_le_bytes());
        cmd.extend([8, 5]);
        assert!(a.change(&ctx, &cmd).is_err());
        cmd[1..5].copy_from_slice(&915000u32.to_le_bytes());
        assert!(a.command(&ctx, &cmd, 244, |r| {
            assert_eq!(r, [1, 4]);
            true
        }));
        assert!(a.checked_command(&ctx, &cmd, 244, true, |_| panic!()));
        assert!(a.pump(244, |_| panic!()));
        assert!(a.change(&ctx, &cmd).is_err());
        let requested = a.retune.take().unwrap();
        assert_eq!(requested.receive_frequency_hz, 915000000);
        a.retuned(r, false);
        assert!(a.pump(244, |f| {
            assert_eq!(f, &[1, 4]);
            true
        }));
        assert_eq!(a.radio.receive_frequency_hz, 910525000);
    }
    fn take(ctx: &Ctx) -> Packet {
        let q = ctx.outbound.take_first().unwrap();
        ctx.outbound.complete_current();
        Packet::decode(&q.packet).unwrap()
    }
    fn add(a: &mut Companion, b: &Companion) {
        let p = Packet::decode(&b.advert(123, true).unwrap()).unwrap();
        a.import(&p, 123).unwrap();
    }
    // Exercise Terp's room ordering and retry convention with the stock
    // signed-plain format. The first ACK never reaches the room.
    #[test]
    fn room_retry_after_restart_confirms_without_redelivery() {
        let (_, mut room) = pair(11);
        let (ctx, mut client) = pair(12);
        add(&mut client, &room);
        add(&mut room, &client);
        client.contacts[0].record[33] = 3;
        let send = |attempt: u8| {
            let mut body = 700u32.to_le_bytes().to_vec();
            body.push(2 << 2 | attempt);
            body.extend([11, 22, 33, 44]);
            body.extend(b"Everyone safe");
            let encrypted = encrypted(&room.contacts[0], room.id.public_key()[0], &body).unwrap();
            let bytes = wire(Payload::TextMessage(encrypted), Some(Path::empty()), 0).unwrap();
            (Packet::decode(&bytes).unwrap(), body)
        };
        // A full mailbox must neither claim receipt nor advance the cursor.
        client.inbox.resize(INBOX, vec![]);
        assert!(client.receive(&ctx, &send(1).0, 0));
        assert_eq!(client.contacts[0].since, 0);
        assert_eq!(ctx.status().outbound_queue_len, 0);
        client.inbox.clear();
        assert!(client.receive(&ctx, &send(1).0, 0));
        assert_eq!(client.contacts[0].since, 700);
        assert_eq!(client.inbox.len(), 1);
        let _lost = take(&ctx);
        let image = client.snapshot(1, &[]).unwrap();
        let (fresh, mut restored) = pair(12);
        restored.restore(&image).unwrap();
        assert_eq!(restored.contacts[0].since, 700);
        let (retry, body) = send(2);
        assert!(restored.receive(&fresh, &retry, 0));
        assert_eq!(restored.inbox.len(), 1);
        let Payload::Ack(ack) = take(&fresh).payload else {
            panic!()
        };
        assert_eq!(
            ack.ack_hash,
            digest::<4>(&[&body, restored.id.public_key()])
        );
        assert_eq!(
            store::fingerprint(&image),
            store::fingerprint(&restored.snapshot(2, &[]).unwrap())
        );
    }

    #[test]
    fn disconnected_dm_retry_and_return_path() {
        let (ca, mut a) = pair(1);
        let (cb, mut b) = pair(2);
        add(&mut a, &b);
        add(&mut b, &a);
        let mut cmd = vec![2, 0, 0, 10, 0, 0, 0];
        cmd.extend(&b.id.public_key()[..6]);
        cmd.extend("hello 🦋".as_bytes());
        let sent = a.dispatch(&ca, &cmd, 244).unwrap();
        assert_eq!(sent[0..2], [6, 1]);
        let mut packet = take(&ca);
        packet.append_flood_hop(&[21, 22]).unwrap();
        let mut corrupt = packet.clone();
        if let Payload::TextMessage(d) = &mut corrupt.payload {
            d.mac[1] ^= 1
        }
        assert!(!b.receive(&cb, &corrupt, 8));
        assert!(!b.waiting());
        assert_eq!(cb.status().outbound_queue_len, 0);
        assert!(b.receive(&cb, &packet, 8));
        assert!(b.receive(&cb, &packet, 8));
        assert_eq!(b.inbox.len(), 1);
        let lost = take(&cb);
        assert!(matches!(lost.payload, Payload::Path(_)));
        cmd[2] = 1;
        let next = a.dispatch(&ca, &cmd, 244).unwrap();
        let mut retry = take(&ca);
        retry.append_flood_hop(&[21, 22]).unwrap();
        b.receive(&cb, &retry, 8);
        assert_eq!(b.inbox.len(), 1);
        a.receive(&ca, &take(&cb), 8);
        let ack = a.pushes.pop_front().unwrap();
        assert_eq!(ack[0], 0x82);
        assert_eq!(ack[1..5], next[2..6]);
        assert_eq!(a.contacts[0].path().unwrap().bytes(), &[21, 22]);
        b.reconnect();
        b.v3 = true;
        assert!(b.command(&cb, &[10], 244, |msg| msg[0] == 16
            && &msg[16..] == "hello 🦋".as_bytes()));
        assert!(!b.waiting());
        cmd[3] += 1;
        assert_eq!(a.dispatch(&ca, &cmd, 244).unwrap()[1], 0);
        let mut via = take(&ca);
        assert_eq!(via.route_type, RouteType::Direct);
        b.receive(&cb, &via, 8);
        assert!(!b.waiting());
        via.consume_direct_hop(&[21, 22]).unwrap();
        b.receive(&cb, &via, 8);
        assert!(b.waiting());
        a.receive(&ca, &take(&cb), 8);
        assert!(a.pushes.iter().any(|n| n[0] == 0x82));
    }
    #[test]
    fn private_text_and_binary() {
        let (ca, mut a) = pair(1);
        let (cb, mut b) = pair(2);
        let mut set = vec![32, 2];
        set.extend(b"Friends");
        set.resize(34, 0);
        set.extend([44; 16]);
        a.dispatch(&ca, &set, 244).unwrap();
        set[1] = 3;
        a.dispatch(&ca, b"\x03\0\x02\x01\0\0\0hello", 244).unwrap();
        let msg = take(&ca);
        b.receive(&cb, &msg, 0);
        assert!(!b.waiting());
        b.dispatch(&cb, &set, 244).unwrap();
        b.receive(&cb, &msg, 0);
        b.receive(&cb, &msg, 0);
        assert_eq!(b.inbox.len(), 1);
        assert_eq!(b.inbox[0][4], 3);
        a.dispatch(&ca, &[62, 2, 255, 3, 0, 45, 0, 1], 244).unwrap();
        b.receive(&cb, &take(&ca), 8);
        assert_eq!(b.inbox[1], [27, 8, 0, 0, 3, 64, 3, 0, 3, 45, 0, 1]);
        set[34] += 1;
        b.dispatch(&cb, &set, 244).unwrap();
        assert!(!b.waiting());
    }
    #[test]
    fn autoadd_requires_permission_signature_and_matching_type() {
        let (ca, mut a) = pair(1);
        let (_, b) = pair(2);
        let ad = Packet::decode(&b.advert(10, true).unwrap()).unwrap();
        a.receive(&ca, &ad, 0);
        assert!(a.contacts.is_empty());
        a.dispatch(&ca, &[38, 0], 244).unwrap();
        a.dispatch(&ca, &[58, 2, 1], 244).unwrap();
        let mut bad = ad.clone();
        if let Payload::Advert(x) = &mut bad.payload {
            x.signature[2] ^= 1
        }
        a.receive(&ca, &bad, 0);
        assert!(a.contacts.is_empty());
        a.last_advert = None;
        a.receive(&ca, &ad, 0);
        assert_eq!(a.contacts.len(), 1);
        assert_eq!(a.pushes[0][0], 0x8a);
    }
    #[test]
    fn locked_companion_refuses_management_including_legacy_text() {
        let (ctx, mut app) = pair(1);
        let (_, peer) = pair(2);
        add(&mut app, &peer);
        let mut login = vec![26];
        login.extend(peer.id.public_key());
        for c in [
            &login[..],
            &[11, 1],
            &[12, 0],
            &[2, 1],
            &[2, 3],
            &[50],
            &[57],
            b"\x42status",
        ] {
            assert!(app.command(&ctx, c, 244, |r| {
                assert_eq!(r, [1, 4]);
                true
            }));
        }
        assert_eq!(ctx.status().outbound_queue_len, 0);
        assert!(app.checked_command(&ctx, &login, 244, true, |r| r[0] == 6));
        take(&ctx);
        app.logout(peer.id.public_key());
        app.reconnect();
        let mut text = vec![2, 0, 0, 0, 0, 0, 0];
        text.extend(&peer.id.public_key()[..6]);
        text.extend(b"test");
        assert!(app.command(&ctx, &text, 244, |r| {
            assert_eq!(r, [1, 4]);
            true
        }));
        assert_eq!(ctx.status().outbound_queue_len, 0);
    }

    #[test]
    fn command_replies_are_transient_and_unsolicited_commands_stay_out_of_chat() {
        let (ctx, mut app) = pair(1);
        let (_, mut peer) = pair(2);
        add(&mut app, &peer);
        add(&mut peer, &app);
        let body = b"\x01\x00\x00\x00\x04get name";
        let payload = encrypted(&peer.contacts[0], peer.id.public_key()[0], body).unwrap();
        let pkt = Packet::decode(&wire(Payload::TextMessage(payload), None, 0).unwrap()).unwrap();
        assert!(!app.receive(&ctx, &pkt, 1));
        assert!(!app.waiting());
        let mut cmd = vec![2, 1, 0, 0, 0, 0, 0];
        cmd.extend(&peer.id.public_key()[..6]);
        cmd.extend(b"test");
        app.dispatch(&ctx, &cmd, 244).unwrap();
        assert!(app.receive(&ctx, &pkt, 1));
        assert!(app.waiting());
        let image = app.snapshot(1, &[]).unwrap();
        let (_, mut fresh) = pair(1);
        fresh.restore(&image).unwrap();
        assert!(!fresh.waiting());
        app.reconnect();
        assert!(!app.waiting());
    }
    #[test]
    fn trace_reports_only_matching_completed_route() {
        let (ctx, mut app) = pair(1);
        let command = [36, 1, 2, 3, 4, 5, 6, 7, 8, 1, 42, 43, 44, 45];
        assert!(app.dispatch(&ctx, &command[..13], 244).is_err());
        assert!(app.dispatch(&ctx, &command, 18).is_err());
        assert_eq!(
            &app.dispatch(&ctx, &command, 244).unwrap()[..6],
            &[6, 0, 1, 2, 3, 4]
        );
        assert!(app.dispatch(&ctx, &command, 244).is_err());
        let mut pkt = take(&ctx);
        assert!(pkt.trace_next_hop_matches(&[42, 43]).unwrap());
        pkt.append_trace_snr(-4).unwrap();
        assert!(!app.receive(&ctx, &pkt, 8));
        pkt.append_trace_snr(12).unwrap();
        let mut other = pkt.clone();
        if let Payload::Trace(x) = &mut other.payload {
            x.auth_code += 1
        }
        assert!(!app.receive(&ctx, &other, 8));
        assert!(app.receive(&ctx, &pkt, 8));
        assert_eq!(
            app.pushes.pop_front().unwrap(),
            [
                0x89, 0, 4, 1, 1, 2, 3, 4, 5, 6, 7, 8, 42, 43, 44, 45, 252, 12, 8
            ]
        );
        assert!(!app.receive(&ctx, &pkt, 8));
    }

    fn answer(ctx: &Ctx, p: &Packet) -> Packet {
        Packet::decode(&ready(super::super::cli::handle_remote_packet(p, ctx)).unwrap()).unwrap()
    }
    #[test]
    fn concurrent_repeater_sessions_and_telemetry() {
        let (ctx, mut phone) = pair(1);
        let (ca, a) = pair(2);
        let (cb, b) = pair(3);
        let cmd = |op: u8, peer: &Companion| {
            let mut c = if op == 39 {
                vec![39, 0, 0, 0]
            } else {
                vec![op]
            };
            c.extend(peer.id.public_key());
            c
        };
        let mut transmitted = Vec::new();
        for peer in [&a, &b] {
            add(&mut phone, peer);
            phone.dispatch(&ctx, &cmd(26, peer), 244).unwrap();
            transmitted.push(take(&ctx));
            assert_eq!(phone.dispatch(&ctx, &cmd(26, peer), 244), Err(4));
        }
        let first = answer(&ca, &transmitted[0]);
        let second = answer(&cb, &transmitted[1]);
        assert!(phone.receive(&ctx, &second, 4));
        assert!(phone.receive(&ctx, &first, 4));
        assert_eq!(phone.sessions.len(), 2);
        for peer in [&a, &b] {
            assert_eq!(phone.dispatch(&ctx, &cmd(28, peer), 244).unwrap(), [0]);
        }
        phone.pushes.clear();
        phone.dispatch(&ctx, &cmd(27, &a), 244).unwrap();
        let first = answer(&ca, &take(&ctx));
        phone.dispatch(&ctx, &cmd(39, &b), 244).unwrap();
        let second = answer(&cb, &take(&ctx));
        assert!(phone.receive(&ctx, &second, 4));
        assert!(phone.receive(&ctx, &first, 4));
        for (op, peer) in [(0x8b, &b), (0x87, &a)] {
            let msg = phone.pushes.pop_front().unwrap();
            assert_eq!(msg[0], op);
            assert_eq!(&msg[2..8], &peer.id.public_key()[..6]);
        }
        phone.dispatch(&ctx, &cmd(29, &a), 244).unwrap();
        assert!(phone.dispatch(&ctx, &cmd(28, &a), 244).is_err());
        assert!(phone.dispatch(&ctx, &cmd(28, &b), 244).is_ok());
    }
    #[test]
    fn remote_cli_guest_and_admin_both_command_types() {
        for (admin, kind) in [(false, 1), (true, 1), (false, 3), (true, 3)] {
            let (ctx, mut phone) = pair(1);
            let mut cfg = AppConfig::generated_defaults([2; 32]);
            cfg.set_remote_cli_password("fixture");
            let peer_ctx = AppContext::new(TestPlatform, cfg, crate::platform::NoStorage);
            let peer = ready(Companion::new(&peer_ctx));
            add(&mut phone, &peer);
            let mut login = vec![26];
            login.extend(peer.id.public_key());
            if admin {
                login.extend(b"fixture")
            }
            phone.dispatch(&ctx, &login, 244).unwrap();
            assert!(phone.receive(&ctx, &answer(&peer_ctx, &take(&ctx)), 4));
            let mut cmd = vec![2, kind, 0, 0, 0, 0, 0];
            cmd.extend(&peer.id.public_key()[..6]);
            cmd.extend(b"aa|board");
            phone.dispatch(&ctx, &cmd, 244).unwrap();
            let packet = take(&ctx);
            let reply = answer(&peer_ctx, &packet);
            assert!(ready(super::super::cli::handle_remote_packet(&packet, &peer_ctx)).is_none());
            assert!(phone.receive(&ctx, &reply, 4));
            let text = &phone.inbox.front().unwrap()[16..];
            if admin {
                assert_eq!(text, b"aa|test")
            } else {
                assert!(text.starts_with(b"aa|CLI: denied"))
            }
        }
    }

    #[test]
    fn login_then_status_against_real_repeater_handler() {
        let (ca, mut a) = pair(1);
        let (cb, b) = pair(2);
        add(&mut a, &b);
        let mut login = vec![26];
        login.extend(b.id.public_key());
        login.extend(b"login");
        a.dispatch(&ca, &login, 244).unwrap();
        let pkt = take(&ca);
        let response = ready(super::super::cli::handle_remote_packet(&pkt, &cb)).unwrap();
        a.receive(&ca, &Packet::decode(&response).unwrap(), 0);
        assert_eq!(a.pushes[0][0], 0x85);
        assert!(a.contacts[0].path().is_some());
        let mut status = vec![27];
        status.extend(b.id.public_key());
        a.dispatch(&ca, &status, 244).unwrap();
        let req = take(&ca);
        assert!(req.route_type.is_direct());
        let response = ready(super::super::cli::handle_remote_packet(&req, &cb)).unwrap();
        a.receive(&ca, &Packet::decode(&response).unwrap(), 0);
        assert!(a.pushes.iter().any(|d| d[0] == 0x87));
    }
    #[test]
    fn contact_sync_resumes_after_backpressure() {
        let (ca, mut a) = pair(1);
        let (_, b) = pair(2);
        add(&mut a, &b);
        assert_eq!(a.dispatch(&ca, &[4], 120), Err(4));
        assert_eq!(a.dispatch(&ca, &[4], 244).unwrap(), [2, 1, 0, 0, 0]);
        assert!(a.pump(244, |_| false));
        assert!(a.pump(244, |m| m[0] == 3 && m.len() == 148));
        assert!(a.pump(244, |m| m[0] == 4));
        assert!(!a.pump(244, |_| true));
        let mut bad = a.contacts[0].record;
        bad[0] = 9;
        bad[35] = 0xfe;
        assert_eq!(a.dispatch(&ca, &bad, 244), Err(INVALID));
    }
}

#[cfg(test)]
mod recovery {
    use super::super::{
        config::AppConfig,
        crypto::tests::{TestPlatform, ready},
    };
    use super::*;
    #[test]
    fn snapshot_recovery() {
        let ctx = AppContext::new(
            TestPlatform,
            AppConfig::generated_defaults([8; 32]),
            crate::platform::NoStorage,
        );
        let mut a = ready(Companion::new(&ctx));
        let mut set = vec![32, 3];
        set.extend(b"test");
        set.resize(34, 0);
        set.extend([3; 16]);
        a.dispatch(&ctx, &set, 244).unwrap();
        let frame = outgoing(&a.channels[3].key, "house", &[1, 2, 3, 4], b"hello").unwrap();
        a.receive(&ctx, &Packet::decode(&frame).unwrap(), 0);
        let old = a.snapshot(1, &[]).unwrap();
        let mut new = a.snapshot(2, b"bond").unwrap();
        for n in [0, 4, 48, 200, 8192, store::SIZE - 1] {
            let mut cut = vec![255; store::SIZE];
            cut[..n].copy_from_slice(&new[..n]);
            assert!(store::valid(&cut).is_none());
        }
        let mut b = ready(Companion::new(&ctx));
        assert_eq!(b.restore(&new).unwrap(), b"bond");
        assert_eq!(b.channels[3].key, a.channels[3].key);
        assert_eq!(b.inbox, a.inbox);
        new[88] ^= 1;
        assert!(store::valid(&new).is_none());
        assert_eq!(store::valid(&old).unwrap().0, 1);
        let other = AppContext::new(
            TestPlatform,
            AppConfig::generated_defaults([9; 32]),
            crate::platform::NoStorage,
        );
        assert!(ready(Companion::new(&other)).restore(&old).is_none());
    }
}
