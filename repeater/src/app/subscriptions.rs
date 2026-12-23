//! Optional bounded change notifications for authenticated administrators.
use super::{AppContext, Platform, Storage, crypto, remote::RemotePrivilege};
use crate::platform::sensors::{CHANNEL_SELF, SensorValue};
use alloc::{string::String, vec::Vec};
use mcrs_protocol::{Packet, RequestPlaintext};
#[derive(Clone)]
pub(super) struct Subscription {
    key: [u8; 32],
    tag: [u8; 4],
    expiry: u64,
    scope: String,
    deltas: Vec<Delta>,
}
#[derive(Clone)]
struct Delta {
    channel: u8,
    kind: u8,
    threshold: u32,
    last: Option<i64>,
}
fn number(t: u8, data: &[u8]) -> Option<(usize, i64)> {
    let len = match t {
        0 | 1 | 102 | 104 | 120 | 142 => 1,
        2 | 3 | 101 | 103 | 115..=117 | 121 | 125 | 128 | 132 => 2,
        100 | 118 | 130 | 131 | 133 => 4,
        _ => return None,
    };
    let slice = data.get(..len)?;
    let signed = matches!(t, 2 | 3 | 103 | 121);
    let init = if signed && slice[0] & 128 != 0 {
        -1i64
    } else {
        0
    };
    Some((
        len,
        slice.iter().fold(init, |a, b| (a << 8) | i64::from(*b)),
    ))
}
fn parse(mut data: &[u8]) -> Option<Vec<Delta>> {
    let mut out = Vec::new();
    if !(3..=32).contains(&data.len()) {
        return None;
    }
    while !data.is_empty() {
        let (&channel, rest) = data.split_first()?;
        let (&kind, body) = rest.split_first()?;
        let (n, value) = number(kind, body)?;
        out.push(Delta {
            channel,
            kind,
            threshold: value.try_into().ok()?,
            last: None,
        });
        data = &body[n..]
    }
    Some(out)
}
pub(super) async fn handle<P: Platform, S: Storage>(
    ctx: &AppContext<P, S>,
    p: &Packet,
    q: &RequestPlaintext,
    key: [u8; 32],
) -> Option<Vec<u8>> {
    let now = ctx.platform.now_millis();
    let mut out = q.timestamp.to_le_bytes().to_vec();
    let data = &q.request_data;
    if data.first() == Some(&9) {
        ctx.subscriptions.borrow_mut().retain(|s| s.key != key);
        out.resize(12, 0);
        out.extend((ctx.platform.random_u32() as u16).to_le_bytes());
        return Some(out);
    }
    let tag = data.get(1..5)?.try_into().ok()?;
    let ttl = u16::from_le_bytes(data.get(5..7)?.try_into().ok()?).min(3600);
    let n = usize::from(*data.get(8)?);
    let region = ctx
        .with_config(|c| {
            let r = c.regions();
            if p.route_type.has_transport_codes() {
                r.match_reply_region(p)
            } else {
                r.default_region()
            }
        })
        .await;
    out.resize(8, 0);
    if let Some(region) = region.filter(|r| !r.is_wildcard() && r.allows_flood())
        && ttl > 0
        && data[7] == 0
        && let Some(deltas) = data.get(9..9 + n).and_then(parse)
    {
        let mut subs = ctx.subscriptions.borrow_mut();
        subs.retain(|s| s.key != key && s.expiry > now);
        if subs.len() >= 4 {
            return Some(out);
        }
        let scope = region.display_name();
        out[4..6].copy_from_slice(&ttl.to_le_bytes());
        out.extend(scope.as_bytes());
        subs.push(Subscription {
            key,
            tag,
            scope: scope.into(),
            expiry: now + 1000 * u64::from(ttl),
            deltas,
        });
    }
    Some(out)
}
pub(super) async fn tick<P: Platform, S: Storage>(ctx: &AppContext<P, S>) {
    let now = ctx.platform.now_millis();
    ctx.subscriptions.borrow_mut().retain(|s| s.expiry > now);
    if ctx.subscriptions.borrow().is_empty() {
        return;
    }
    let mut samples = Vec::new();
    if let Some(mv) = ctx.status().battery_millivolts {
        SensorValue::Voltage(mv.saturating_add(5) / 10).encode_lpp(CHANNEL_SELF, &mut samples)
    }
    let mut values = Vec::new();
    if let Some((_, value)) = number(116, samples.get(2..).unwrap_or_default()) {
        values.push((CHANNEL_SELF, 116, value))
    }
    for r in ctx.sensor_readings.borrow().iter() {
        let start = samples.len();
        r.value.encode_lpp(r.channel, &mut samples);
        let t = r.value.lpp_type();
        if let Some((_, v)) = number(t, &samples[start + 2..]) {
            values.push((r.channel, t, v))
        }
    }
    let subscriptions = ctx.subscriptions.borrow().clone();
    for mut s in subscriptions {
        let mut changed = false;
        for d in &mut s.deltas {
            if let Some((_, _, value)) = values
                .iter()
                .find(|(c, t, _)| *c == d.channel && *t == d.kind)
            {
                changed |= d
                    .last
                    .is_none_or(|last| last.abs_diff(*value) >= u64::from(d.threshold));
                d.last = Some(*value)
            }
        }
        if !changed {
            continue;
        }
        let Some(session) = ctx
            .remote_sessions_matching_source_hash(s.key[0], now)
            .await
            .into_iter()
            .flatten()
            .find(|a| a.public_key == s.key && a.privilege == RemotePrivilege::Admin)
        else {
            continue;
        };
        let mut data = s.tag.to_vec();
        data.extend(ctx.platform.now_seconds().to_le_bytes());
        data.extend(&samples);
        let Some(bytes) = crypto::encode_response_plaintext(
            &session.shared_secret,
            &s.key,
            &ctx.public_key().await,
            &data,
            session.reply_route,
        ) else {
            continue;
        };
        let Ok(mut packet) = Packet::decode(&bytes) else {
            continue;
        };
        let allowed = ctx
            .with_config(|c| {
                let r = c.regions();
                r.find_by_name_prefix(&s.scope).is_some_and(|entry| {
                    entry.display_name() == s.scope
                        && entry.allows_flood()
                        && (!packet.route_type.is_flood()
                            || r.apply_scope(&mut packet, &entry).is_ok())
                })
            })
            .await;
        if !allowed {
            continue;
        }
        if let Some(current) = ctx
            .subscriptions
            .borrow_mut()
            .iter_mut()
            .find(|v| v.key == s.key && v.tag == s.tag && v.expiry == s.expiry)
            && let Ok(raw) = packet.encode()
            && ctx.enqueue_outbound(raw).is_ok()
        {
            current.deltas = s.deltas
        }
    }
}
#[cfg(test)]
#[test]
fn scalar_thresholds() {
    assert_eq!(number(103, &[255, 251]), Some((2, -5)));
    assert_eq!(parse(&[0, 116, 0, 10, 1, 103, 0, 5]).unwrap().len(), 2);
    for invalid in [&[0, 116, 1][..], &[0, 103, 255, 255], &[0, 136, 1, 2, 3]] {
        assert!(parse(invalid).is_none())
    }
}
