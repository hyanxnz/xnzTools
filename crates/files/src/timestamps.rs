//! Copies a file with other modification and creation dates.

use crate::fsx;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use std::path::Path;
use std::time::SystemTime;
use xnz_core::kind::ext_of;
use xnz_core::{Category, Cost, Ctx, Error, ErrorCode, FileKind, Outcome, Param, Params, Produces, Registry, Result, ToolSpec};

pub fn register(r: &mut Registry) {
    let spec =
        ToolSpec::each("files.timestamps", Category::Files, &[FileKind::Any], Produces::Same).suffix("-redated").cost(Cost::Io);
    r.each(spec.params(vec![Param::text("modified", ""), Param::text("created", "")]), run);
}

fn run(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let read = |key: &str| p.opt_str(key).map(|s| parse(s).map_err(|why| Error::param(key, why))).transpose();
    let (modified, created) = (read("modified")?, read("created")?);
    if modified.is_none() && created.is_none() {
        return Err(Error::new(ErrorCode::NothingToDo, "no date given"));
    }
    let ext = ext_of(input);
    let out = if ext.is_empty() { ctx.output_named(ctx.name()) } else { ctx.output(&ext) };
    // The system's own copy also carries over attributes and the "downloaded from the internet" mark.
    std::fs::copy(fsx::exact(input), &out).map_err(|e| fsx::at(input, e))?;
    ctx.check()?;
    let old = fsx::Entry::read(input)?;
    fsx::set_times(&out, modified.or(old.modified), created.or(old.created))?;
    Ok(Outcome::file(out))
}

/// `2024-03-31 18:30`, in local time. Seconds are optional, and so is the whole time (midnight).
fn parse(s: &str) -> Result<SystemTime, String> {
    let bad = || format!("`{s}` is not a date like 2024-03-31 18:30");
    let s2 = s.trim().replace('T', " ");
    let (date, time) = s2.split_once(' ').unwrap_or((&s2, "00:00"));
    let nums =
        |t: &str, sep: char| t.trim().split(sep).map(|n| n.parse::<i16>().ok().filter(|n| *n >= 0)).collect::<Option<Vec<_>>>();
    let (Some(d), Some(t)) = (nums(date, '-'), nums(time, ':')) else { return Err(bad()) };
    let (&[y, m, d], &[h, min, ref sec @ ..]) = (&d[..], &t[..]) else { return Err(bad()) };
    let sec = match sec {
        [] => 0,
        [s] => *s,
        _ => return Err(bad()),
    };
    // NTFS starts counting in 1601 and Explorer stops making sense long before the end of its range.
    if !(1601..=2999).contains(&y) {
        return Err(format!("the year {y} cannot be stored"));
    }
    let small = |n: i16| i8::try_from(n).map_err(|_| bad());
    let dt = DateTime::new(y, small(m)?, small(d)?, small(h)?, small(min)?, small(sec)?, 0).map_err(|_| bad())?;
    let zoned = dt.to_zoned_datetime(TimeZone::system()).map_err(|_| bad())?;
    SystemTime::try_from(zoned).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let show = |s: &str| fsx::local(parse(s).unwrap()).unwrap().strftime("%Y-%m-%d %H:%M:%S").to_string();
        assert_eq!(show("2024-03-31 18:30"), "2024-03-31 18:30:00");
        assert_eq!(show("2024-3-1T08:05:09"), "2024-03-01 08:05:09");
        assert_eq!(show("1995-12-25"), "1995-12-25 00:00:00");
        for bad in [
            "2024-02-30 10:00",
            "31/03/2024",
            "2024-13-01",
            "2024-01-01 25:00",
            "abc",
            "0001-01-01",
            "2024-01-01 1:2:3:4",
            "-1-1-1",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
