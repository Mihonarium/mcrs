//! Read-only NMEA input. Only accept an active fix and a matching checksum.
use super::*;

fn coordinate(raw: &str, dir: &str, latitude: bool) -> Option<i32> {
    let (whole, frac) = raw.split_once('.')?;
    let d = if latitude { 2 } else { 3 };
    if whole.len() != d + 2
        || frac.is_empty()
        || frac.len() > 9
        || !raw.is_ascii()
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let degrees = whole[..d].parse::<i64>().ok()?;
    let minutes = whole[d..].parse::<i64>().ok()?;
    if minutes >= 60 {
        return None;
    }
    let scale = 10i64.pow(frac.len() as u32);
    let micro = degrees * 1000000
        + ((minutes * scale + frac.parse::<i64>().ok()?) * 1000000 + 30 * scale) / (60 * scale);
    if micro > if latitude { 90000000 } else { 180000000 } {
        return None;
    }
    match (latitude, dir) {
        (true, "N") | (false, "E") => Some(micro as i32),
        (true, "S") | (false, "W") => Some(-(micro as i32)),
        _ => None,
    }
}
fn fix(line: &[u8]) -> Option<(i32, i32)> {
    let s = core::str::from_utf8(line)
        .ok()?
        .trim_end()
        .strip_prefix('$')?;
    let (body, x) = s.split_once('*')?;
    if x.len() != 2 || body.bytes().fold(0u8, |a, b| a ^ b) != u8::from_str_radix(x, 16).ok()? {
        return None;
    }
    let mut fields = body.split(',');
    let kind = fields.next()?;
    fields.next()?;
    match kind {
        "GPRMC" | "GNRMC" => {
            if fields.next()? != "A" {
                return None;
            }
        }
        "GPGGA" | "GNGGA" => {}
        _ => return None,
    }
    let lat = coordinate(fields.next()?, fields.next()?, true)?;
    let lon = coordinate(fields.next()?, fields.next()?, false)?;
    if kind.ends_with("GGA") && !matches!(fields.next()?, "1" | "2" | "4" | "5") {
        return None;
    }
    Some((lat, lon))
}
impl Companion {
    pub fn gps_config(&self) -> (bool, u32) {
        (self.options.gps, self.options.interval)
    }
    pub fn gps_sentence(&mut self, line: &[u8]) -> bool {
        if !self.options.gps {
            return false;
        }
        let Some((lat, lon)) = fix(line) else {
            return false;
        };
        self.coordinates(lat, lon).is_ok()
    }
    pub(super) fn gps_setting(&mut self, cmd: &[u8]) -> Reply {
        if cmd == [40] {
            let mut out = vec![21];
            out.extend(
                alloc::format!(
                    "gps:{},gps_interval:{}",
                    u8::from(self.options.gps),
                    self.options.interval
                )
                .as_bytes(),
            );
            return Ok(out);
        }
        match core::str::from_utf8(&cmd[1..])
            .map_err(|_| INVALID)?
            .split_once(':')
        {
            Some(("gps", "0")) => self.options.gps = false,
            Some(("gps", "1")) => self.options.gps = true,
            Some(("gps_interval", s)) => {
                self.options.interval = s
                    .parse::<u32>()
                    .ok()
                    .filter(|t| *t <= 86400)
                    .ok_or(INVALID)?
            }
            _ => return Err(INVALID),
        }
        Ok(vec![0])
    }
}
#[cfg(test)]
#[test]
fn nmea_checked() {
    let s = b"$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47";
    assert_eq!(fix(s), Some((48117300, 11516667)));
    let mut bad = *s;
    bad[9] ^= 1;
    assert_eq!(fix(&bad), None);
    assert_eq!(coordinate("12230.000", "W", false), Some(-122500000));
    assert_eq!(coordinate("9060.000", "N", true), None);
}
