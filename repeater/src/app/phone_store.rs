//! Two alternating 16 KiB snapshots. A four-byte commit word comes last.
//! Settings, contact records and unread messages are one identity-bound unit.
//! The checksum detects torn writes, not malicious modifications.
use super::*;

pub const SIZE: usize = 16384;
const MAGIC: &[u8] = b"MCRSBLE1";
const END: &[u8] = b"DONE";
const HEADER: usize = 48;

fn read<'a>(s: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, tail) = s.split_at_checked(n)?;
    *s = tail;
    Some(head)
}
fn blob<'a>(s: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = read(s, 1)?[0] as usize;
    read(s, n)
}
fn append(out: &mut Vec<u8>, v: &[u8]) {
    out.push(v.len() as u8);
    out.extend(v)
}

/// Compare payloads independently of their sequence and commit metadata.
pub fn fingerprint(image: &[u8]) -> [u8; 32] {
    digest(&[&image[HEADER..]])
}

pub fn valid(data: &[u8]) -> Option<(u32, &[u8])> {
    if data.len() != SIZE || &data[..8] != MAGIC || &data[SIZE - 4..] != END {
        return None;
    }
    let n = stamp(&data[12..16]) as usize;
    let payload = data[HEADER..SIZE - 4].get(..n)?;
    if digest::<32>(&[&data[..16], payload]) != data[16..HEADER] {
        return None;
    }
    Some((stamp(&data[8..12]), payload))
}

impl Companion {
    pub fn snapshot(&self, seq: u32, bond: &[u8]) -> Option<Vec<u8>> {
        if bond.len() > 64 {
            return None;
        }
        let mut out = Vec::with_capacity(SIZE);
        out.resize(HEADER, 0);
        out.extend(self.id.public_key());
        append(&mut out, bond);
        append(&mut out, self.name.as_bytes());
        out.extend([self.path_mode, self.info[47], self.auto[0], self.auto[1]]);
        for ch in &self.channels {
            append(&mut out, ch.name.as_bytes());
            out.extend(&ch.key[..16])
        }
        out.push(self.contacts.len() as u8);
        for c in &self.contacts {
            out.extend(c.record);
            out.extend(c.since.to_le_bytes())
        }
        let stored = self.inbox.iter().filter(|m| !cli_reply(m));
        out.push(stored.clone().count() as u8);
        for msg in stored {
            append(&mut out, msg)
        }
        let n = out.len() - HEADER;
        if out.len() > SIZE - 4 {
            return None;
        }
        out[..8].copy_from_slice(MAGIC);
        out[8..12].copy_from_slice(&seq.to_le_bytes());
        out[12..16].copy_from_slice(&(n as u32).to_le_bytes());
        let check = digest::<32>(&[&out[..16], &out[HEADER..]]);
        out[16..HEADER].copy_from_slice(&check);
        out.resize(SIZE - 4, 0xff);
        out.extend(END);
        Some(out)
    }
    // Called on a fresh, unpublished Companion. Discard the object on error.
    pub fn restore(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let (_, mut s) = valid(data)?;
        if read(&mut s, 32)? != self.id.public_key() {
            return None;
        }
        let bond = blob(&mut s)?.to_vec();
        let name = core::str::from_utf8(blob(&mut s)?).ok()?;
        if name.is_empty() || name.len() > 31 {
            return None;
        }
        self.name = name.into();
        self.info.truncate(58);
        self.info.extend(name.as_bytes());
        self.path_mode = read(&mut s, 1)?[0];
        if self.path_mode > 2 {
            return None;
        }
        self.info[47] = read(&mut s, 1)?[0];
        self.auto.copy_from_slice(read(&mut s, 2)?);
        for ch in &mut self.channels {
            let name = core::str::from_utf8(blob(&mut s)?).ok()?;
            if name.len() > 31 {
                return None;
            }
            ch.name = name.into();
            ch.key[..16].copy_from_slice(read(&mut s, 16)?);
        }
        let count = read(&mut s, 1)?[0] as usize;
        if count > CONTACTS {
            return None;
        }
        for _ in 0..count {
            let r = read(&mut s, 148)?;
            self.put(r, stamp(&r[144..]), None).ok()?;
            self.contacts.last_mut()?.since = stamp(read(&mut s, 4)?);
        }
        if self.contacts.len() != count {
            return None;
        }
        let count = read(&mut s, 1)?[0] as usize;
        if count > INBOX {
            return None;
        }
        for _ in 0..count {
            let m = blob(&mut s)?;
            match m.first()? {
                16 if m.len() >= 16 && self.contacts.iter().any(|c| c.key()[..6] == m[4..10]) => {}
                17 if m.len() >= 11 && usize::from(m[4]) < CHANNELS => {}
                27 if m.len() >= 9
                    && usize::from(m[4]) < CHANNELS
                    && m.len() == 9 + usize::from(m[8]) => {}
                _ => return None,
            }
            if !cli_reply(m) {
                self.inbox.push_back(m.to_vec())
            }
        }
        s.is_empty().then_some(bond)
    }
}
