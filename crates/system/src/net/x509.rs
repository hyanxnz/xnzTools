//! Reads the few certificate fields worth showing. Trust is decided by the operating system's
//! verifier, never here; anything unexpected simply yields `None`.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    /// Unix seconds.
    pub not_before: i64,
    pub not_after: i64,
}

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const OID: u8 = 0x06;

/// One DER element: tag, content and whatever follows it.
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        (rest[..n].iter().fold(0usize, |v, b| v << 8 | usize::from(*b)), &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

fn expect(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    element(input).filter(|e| e.0 == tag).map(|(_, content, rest)| (content, rest))
}

pub fn parse(der: &[u8]) -> Option<CertInfo> {
    let (cert, _) = expect(der, SEQUENCE)?;
    let (tbs, _) = expect(cert, SEQUENCE)?;
    let (tag, _, after_first) = element(tbs)?;
    // The version is an optional [0]; the serial number follows it.
    let after_serial = if tag == 0xa0 { element(after_first)?.2 } else { after_first };
    let (_, rest) = expect(after_serial, SEQUENCE)?; // signature algorithm
    let (issuer, rest) = expect(rest, SEQUENCE)?;
    let (validity, rest) = expect(rest, SEQUENCE)?;
    let (subject, _) = expect(rest, SEQUENCE)?;
    let (t1, from, rest) = element(validity)?;
    let (t2, to, _) = element(rest)?;
    Some(CertInfo { subject: name(subject), issuer: name(issuer), not_before: time(t1, from)?, not_after: time(t2, to)? })
}

/// `CN`, plus the organization when there is one: `R11 (Let's Encrypt)`.
fn name(mut rdns: &[u8]) -> String {
    let (mut cn, mut org) = (String::new(), String::new());
    while let Some((set, rest)) = expect(rdns, SET) {
        rdns = rest;
        let Some((pair, _)) = expect(set, SEQUENCE) else { continue };
        let Some((oid, value)) = expect(pair, OID) else { continue };
        let Some((tag, bytes, _)) = element(value) else { continue };
        let text = match tag {
            // BMPString
            0x1e => {
                String::from_utf16_lossy(&bytes.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect::<Vec<_>>())
            }
            _ => String::from_utf8_lossy(bytes).into_owned(),
        };
        let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
        match oid {
            [0x55, 4, 3] => cn = text,
            [0x55, 4, 10] => org = text,
            _ => {}
        }
    }
    match (cn.is_empty(), org.is_empty()) {
        (false, false) if cn != org => format!("{cn} ({org})"),
        (true, _) => org,
        _ => cn,
    }
}

/// UTCTime `YYMMDDHHMMSSZ` or GeneralizedTime `YYYYMMDDHHMMSSZ`.
fn time(tag: u8, bytes: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(bytes).ok()?.strip_suffix('Z')?;
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (year, rest) = match (tag, s.len()) {
        (0x17, 12) => {
            let yy: i64 = s[..2].parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &s[2..])
        }
        (0x18, 14) => (s[..4].parse().ok()?, &s[4..]),
        _ => return None,
    };
    let n = |i: usize| rest[i..i + 2].parse::<i64>().ok();
    unix_time(year, n(0)?, n(2)?, n(4)?, n(6)?, n(8)?)
}

/// Seconds since 1970 for a UTC date in the Gregorian calendar.
pub fn unix_time(year: i64, month: i64, day: i64, hour: i64, min: i64, sec: i64) -> Option<i64> {
    let fields_ok = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && min < 60 && sec <= 60;
    if !fields_ok || !(0..=9999).contains(&year) {
        return None;
    }
    // Days from civil, with March as the first month so leap days fall at the end of the year.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// `Sun, 06 Nov 1994 08:49:37 GMT`, the only format servers may send in `Date`.
pub fn parse_http_date(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = s.trim().split_once(", ")?.1.split(' ');
    let day = parts.next()?.parse().ok()?;
    let month = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == month)? as i64 + 1;
    let year = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':').map(|v| v.parse::<u8>().ok().map(i64::from));
    let (h, m, s) = (clock.next()??, clock.next()??, clock.next()??);
    (parts.next() == Some("GMT")).then(|| unix_time(year, month, day, h, m, s)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"), Some(784_111_777));
        assert_eq!(parse_http_date("Thu, 29 Feb 2024 00:00:00 GMT"), Some(1_709_164_800));
        assert_eq!(unix_time(1970, 1, 1, 0, 0, 0), Some(0));
        assert_eq!(time(0x17, b"491231235959Z"), Some(2_524_607_999));
        assert_eq!(time(0x18, b"20500101000000Z"), Some(2_524_608_000));
        for bad in ["", "yesterday", "Sun, 06 Nov 1994", "Sun, 99 Nov 1994 08:49:37 GMT", "Sun, 06 Nov 1994 08:49:37 PST"] {
            assert_eq!(parse_http_date(bad), None, "{bad}");
        }
        assert_eq!(time(0x17, b"4912312359\xc3\xa9Z"), None);
    }

    #[test]
    fn hostile_der_is_rejected_quietly() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]), None);
        assert_eq!(parse(&[0x30, 0x80, 0x00, 0x00]), None);
        let key = rcgen::KeyPair::generate().unwrap();
        let der = rcgen::CertificateParams::new(vec!["example.test".into()]).unwrap().self_signed(&key).unwrap().der().to_vec();
        assert!(parse(&der).is_some());
        for cut in 0..der.len() {
            let _ = parse(&der[..cut]);
        }
        for i in 0..der.len() {
            let mut broken = der.clone();
            broken[i] ^= 0xff;
            let _ = parse(&broken);
        }
    }
}
