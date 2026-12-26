use crate::util::diagnostic;
use jiff::civil::{Date, DateTime};
use jiff::tz::{Offset, TimeZone};
use jiff::{Timestamp, ZonedDateTime};
use xnz_core::{Category, Error, Param, Params, Registry, Result, TextOut, ToolSpec};

const MAX_LINES: usize = 10_000;

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.timestamp", Category::Dev).params(vec![
            Param::text("time_zone", ""),
            Param::select("unit", &["auto", "s", "ms", "us", "ns"], "auto").advanced(),
        ]),
        |input, p| convert(input, p, Timestamp::now()),
    );
}

/// An IANA name, `UTC`, or an offset such as `-03:00`. Blank means this computer's zone.
pub fn time_zone(p: &Params, key: &str) -> Result<TimeZone> {
    let Some(name) = p.opt_str(key) else { return Ok(TimeZone::system()) };
    if let Some(o) = offset(name.trim_start_matches("UTC").trim_start_matches("GMT")) {
        return Ok(o.to_time_zone());
    }
    TimeZone::get(name).map_err(|_| Error::param(key, format!("`{name}` is not a time zone such as America/Sao_Paulo or -03:00")))
}

fn offset(s: &str) -> Option<Offset> {
    let sign = match s.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let body = &s[1..];
    let (h, m) = match body.split_once(':') {
        Some(hm) => hm,
        None if body.len() == 4 && body.is_ascii() => body.split_at(2),
        None => (body, "0"),
    };
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    if !(0..=25).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Offset::from_seconds(sign * (h * 3600 + m * 60)).ok()
}

pub fn show(z: &ZonedDateTime) -> String {
    let millis = if z.millisecond() == 0 { "" } else { "%.3f" };
    z.strftime(&format!("%Y-%m-%d %H:%M:%S{millis} %:z")).to_string()
}

fn convert(input: &str, p: &Params, now: Timestamp) -> Result<TextOut> {
    let zone = time_zone(p, "time_zone")?;
    let mut out = TextOut::default();
    let mut lines = vec![];
    let mut first = None;
    let mut at = 0;
    for line in input.split('\n').take(MAX_LINES) {
        let start = at + line.len() - line.trim_start().len();
        at += line.len() + 1;
        let text = line.trim();
        if text.is_empty() {
            lines.push(String::new());
            continue;
        }
        match parse(text, p.str("unit"), &zone, now) {
            Ok((t, was_number)) => {
                first = first.or(Some(t));
                // People paste the form they cannot read, or the one the program needs.
                lines.push(if was_number { show(&t.to_zoned_datetime(zone.clone())) } else { t.as_second().to_string() });
            }
            Err(message) => {
                lines.push(String::new());
                out.diagnostics.push(diagnostic(input, start, message));
            }
        }
    }
    let Some(t) = first else { return Ok(out) };
    out.text = lines.join("\n").trim_end().to_owned();
    let local = t.to_zoned_datetime(TimeZone::system());
    out = out.fact("unix_s", t.as_second()).fact("unix_ms", t.as_millisecond()).fact("utc", t).fact("local", show(&local));
    let z = t.to_zoned_datetime(zone.clone());
    if p.opt_str("time_zone").is_some() {
        out = out.fact("in_zone", show(&z));
    }
    let week = z.iso_week_date();
    let rfc = jiff::fmt::rfc2822::to_string(&z).unwrap_or_default();
    Ok(out
        .fact("rfc2822", rfc)
        .fact("iso_week", format!("{}-W{:02}-{}", week.year(), week.week(), week.weekday().to_monday_one_offset()))
        .fact("day_of_year", z.day_of_year())
        .fact("relative", relative(t.as_second() - now.as_second())))
}

/// Compact and language-neutral: `-3d 04:05:06`.
pub fn relative(seconds: i64) -> String {
    let s = seconds.unsigned_abs();
    let sign = if seconds < 0 { "-" } else { "+" };
    let (days, h, m, s) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    if days > 0 { format!("{sign}{days}d {h:02}:{m:02}:{s:02}") } else { format!("{sign}{h:02}:{m:02}:{s:02}") }
}

type Read = std::result::Result<(Timestamp, bool), String>;

fn parse(s: &str, unit: &str, zone: &TimeZone, now: Timestamp) -> Read {
    if ["now", "agora"].iter().any(|n| s.eq_ignore_ascii_case(n)) {
        return Ok((now, false));
    }
    let digits = s.strip_prefix('-').unwrap_or(s);
    let numeric = digits.contains(|c: char| c.is_ascii_digit())
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && digits.matches('.').count() <= 1;
    if numeric {
        return number(s, unit).map(|t| (t, true)).ok_or_else(|| "This number is outside of the supported years".into());
    }
    let civil = |d: DateTime| d.to_zoned_datetime(zone.clone()).map(|z| z.timestamp()).ok();
    let found = s
        .parse::<Timestamp>()
        .ok()
        .or_else(|| s.parse::<ZonedDateTime>().ok().map(|z| z.timestamp()))
        .or_else(|| jiff::fmt::rfc2822::parse(s).ok().map(|z| z.timestamp()))
        .or_else(|| s.parse::<DateTime>().ok().and_then(civil))
        .or_else(|| s.parse::<Date>().ok().and_then(|d| civil(d.to_datetime(jiff::civil::Time::midnight()))))
        .or_else(|| slashed(s).and_then(civil));
    match found {
        Some(t) => Ok((t, false)),
        None if s.contains('/') => Err("Write the date as 2024-12-31; day and month cannot be told apart here".into()),
        None => Err("Not a timestamp or date such as 2024-12-31T23:59:00-03:00".into()),
    }
}

/// `31/12/2024 23:59`, when only one reading is possible.
fn slashed(s: &str) -> Option<DateTime> {
    let (date, time) = s.split_once([' ', 'T']).unwrap_or((s, "00:00"));
    let mut n = date.split('/').map(|x| x.parse::<i16>().ok());
    let (a, b, year) = (n.next()??, n.next()??, n.next()??);
    if n.next().is_some() || year < 1000 {
        return None;
    }
    let (day, month) = match (a, b) {
        (13.., 1..=12) => (a, b),
        (1..=12, 13..) => (b, a),
        (a, b) if a == b => (a, b),
        _ => return None,
    };
    format!("{year:04}-{month:02}-{day:02}T{}", time.trim()).parse().ok()
}

fn number(s: &str, unit: &str) -> Option<Timestamp> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let magnitude = whole.trim_start_matches(['-', '0']).len();
    let scale: u32 = match unit {
        "s" => 9,
        "ms" => 6,
        "us" => 3,
        "ns" => 0,
        _ if magnitude <= 11 => 9,
        _ if magnitude <= 14 => 6,
        _ if magnitude <= 17 => 3,
        _ => 0,
    };
    let frac: String = frac.chars().chain(std::iter::repeat('0')).take(scale as usize).collect();
    let nanos: i128 = format!("{whole}{frac}").parse().ok()?;
    Timestamp::from_nanosecond(nanos).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fact, run, try_run};
    use serde_json::json;

    fn unix(s: &str) -> i64 {
        let out = run("dev.timestamp", s, json!({"time_zone": "UTC"}));
        assert!(out.diagnostics.is_empty(), "{s}: {:?}", out.diagnostics);
        fact(&out, "unix_s").parse().unwrap()
    }

    #[test]
    fn reads_every_spelling() {
        for s in [
            "1704164645",
            "1704164645000",
            "1704164645000000",
            "1704164645000000000",
            "1704164645.0",
            "2024-01-02T03:04:05Z",
            "2024-01-02T00:04:05-03:00",
            "2024-01-02 03:04:05",
            "2024-01-02T00:04:05-03:00[America/Sao_Paulo]",
            "Tue, 02 Jan 2024 03:04:05 +0000",
        ] {
            assert_eq!(unix(s), 1_704_164_645, "{s}");
        }
        assert_eq!(unix("2024-01-02"), 1_704_153_600);
        assert_eq!(unix("31/12/2024 23:59"), 1_735_689_540);
        assert_eq!(unix("-1"), -1);
        assert!((unix("now") - Timestamp::now().as_second()).abs() < 5);
    }

    #[test]
    fn facts_in_the_chosen_zone() {
        let out = run("dev.timestamp", "1704164645123", json!({"time_zone": "America/Sao_Paulo"}));
        assert_eq!(out.text, "2024-01-02 00:04:05.123 -03:00");
        for (k, v) in [
            ("utc", "2024-01-02T03:04:05.123Z"),
            ("unix_ms", "1704164645123"),
            ("iso_week", "2024-W01-2"),
            ("rfc2822", "Tue, 2 Jan 2024 00:04:05 -0300"),
            ("day_of_year", "2"),
        ] {
            assert_eq!(fact(&out, k), v);
        }
        for zone in ["-03:00", "UTC-3", "-0300"] {
            assert_eq!(fact(&run("dev.timestamp", "0", json!({"time_zone": zone})), "in_zone"), "1969-12-31 21:00:00 -03:00");
        }
    }

    #[test]
    fn many_lines_and_mistakes() {
        let out = run("dev.timestamp", "0\n\nsoon\n2024-01-01T00:00:00Z\n", json!({"time_zone": "UTC"}));
        assert_eq!(out.text, "1970-01-01 00:00:00 +00:00\n\n\n1704067200");
        assert_eq!((out.diagnostics.len(), out.diagnostics[0].line), (1, 3));
        for s in ["01/02/2024", "99999999999999999999999", "2024-13-01", "é", "-", "."] {
            assert_eq!(run("dev.timestamp", s, json!({})).diagnostics.len(), 1, "{s}");
        }
        assert_eq!(
            try_run("dev.timestamp", "0", json!({"time_zone": "Mars/Base"})).unwrap_err().param.as_deref(),
            Some("time_zone")
        );
    }

    #[test]
    fn relative_is_compact() {
        assert_eq!([relative(-90), relative(273_906), relative(0)], ["-00:01:30", "+3d 04:05:06", "+00:00:00"]);
    }
}
