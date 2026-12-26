use crate::error::{Error, Result};
use crate::spec::{Param, ParamKind};
use serde_json::{Map, Value};

/// Parameter values already checked against a tool's declaration: every declared key is present,
/// has the declared type and is within range, so tools can read them without re-validating.
#[derive(Debug, Clone, Default)]
pub struct Params(Map<String, Value>);

impl Params {
    /// Validates `given`, filling in defaults. Unknown keys are rejected so typos in the CLI or in
    /// a hand-written workflow surface instead of being silently ignored.
    pub fn resolve(specs: &[Param], given: &Map<String, Value>) -> Result<Self> {
        if let Some(k) = given.keys().find(|k| !specs.iter().any(|p| p.key == k.as_str())) {
            let known: Vec<_> = specs.iter().map(|p| p.key).collect();
            return Err(Error::param(k, format!("unknown parameter; expected one of: {}", known.join(", "))));
        }
        let mut out = Map::new();
        for p in specs {
            let v = match given.get(p.key) {
                None | Some(Value::Null) => p.default.clone(),
                Some(v) => coerce(p, v)?,
            };
            out.insert(p.key.into(), v);
        }
        let resolved = Self(out);
        for p in specs.iter().filter(|p| p.required && resolved.visible(p)) {
            if resolved.str(p.key).trim().is_empty() {
                return Err(Error::param(p.key, "required"));
            }
        }
        Ok(resolved)
    }

    /// Whether the parameter's `when` conditions hold for these values.
    pub fn visible(&self, p: &Param) -> bool {
        p.when.iter().all(|(k, any)| self.0.get(*k).is_some_and(|v| any.contains(v)))
    }

    fn get(&self, key: &str) -> &Value {
        self.0.get(key).unwrap_or_else(|| panic!("parameter `{key}` is read but not declared"))
    }
    pub fn str(&self, key: &str) -> &str {
        self.get(key).as_str().unwrap_or_default()
    }
    /// `None` when blank.
    pub fn opt_str(&self, key: &str) -> Option<&str> {
        Some(self.str(key).trim()).filter(|s| !s.is_empty())
    }
    pub fn bool(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or_default()
    }
    pub fn int(&self, key: &str) -> i64 {
        self.get(key).as_i64().unwrap_or_default()
    }
    pub fn u32(&self, key: &str) -> u32 {
        self.int(key).clamp(0, i64::from(u32::MAX)) as u32
    }
    pub fn u64(&self, key: &str) -> u64 {
        self.int(key).max(0) as u64
    }
    pub fn f64(&self, key: &str) -> f64 {
        self.get(key).as_f64().unwrap_or_default()
    }
    pub fn f32(&self, key: &str) -> f32 {
        self.f64(key) as f32
    }
    /// RGBA from a color parameter.
    pub fn rgba(&self, key: &str) -> [u8; 4] {
        parse_hex(self.str(key)).unwrap_or([0, 0, 0, 255])
    }
    /// Seconds from a time parameter; `None` when blank.
    pub fn seconds(&self, key: &str) -> Option<f64> {
        self.opt_str(key).and_then(parse_time)
    }
    /// Zero-based page indexes, in the order written. Blank selects every page.
    pub fn pages(&self, key: &str, total: usize) -> Result<Vec<usize>> {
        parse_pages(self.str(key), total).map_err(|d| Error::param(key, d))
    }
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.0
    }
}

/// Accepts strings for every type so the CLI and the UI share one validator.
fn coerce(p: &Param, v: &Value) -> Result<Value> {
    let bad = |why: String| Error::param(p.key, why);
    let text = || match v {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) => Ok(n.to_string()),
        _ => Err(bad(format!("expected text, got {v}"))),
    };
    let number = || match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| bad("not a number".into())),
        Value::String(s) => s.trim().replace(',', ".").parse::<f64>().map_err(|_| bad(format!("`{s}` is not a number"))),
        _ => Err(bad(format!("expected a number, got {v}"))),
    };
    let ranged = |n: f64, min: f64, max: f64| {
        if n.is_finite() && n >= min && n <= max { Ok(n) } else { Err(bad(format!("{n} is outside {min}..{max}"))) }
    };
    Ok(match &p.kind {
        ParamKind::Bool => match v {
            Value::Bool(b) => Value::Bool(*b),
            Value::String(s) if matches!(s.as_str(), "true" | "yes" | "on" | "1") => Value::Bool(true),
            Value::String(s) if matches!(s.as_str(), "false" | "no" | "off" | "0") => Value::Bool(false),
            _ => return Err(bad(format!("expected true or false, got {v}"))),
        },
        ParamKind::Int { min, max, .. } => {
            let n = ranged(number()?, *min as f64, *max as f64)?;
            if n.fract() != 0.0 {
                return Err(bad(format!("{n} is not a whole number")));
            }
            Value::from(n as i64)
        }
        ParamKind::Float { min, max, .. } => Value::from(ranged(number()?, *min, *max)?),
        ParamKind::Size => match v {
            Value::String(s) => Value::from(parse_size(s).ok_or_else(|| bad(format!("`{s}` is not a size")))?),
            _ => Value::from(ranged(number()?, 0.0, 1e15)? as u64),
        },
        ParamKind::Select { options } => {
            let s = text()?;
            if !options.contains(&s.as_str()) {
                return Err(bad(format!("`{s}` is not one of: {}", options.join(", "))));
            }
            Value::String(s)
        }
        ParamKind::Color => {
            let s = text()?;
            parse_hex(&s).ok_or_else(|| bad(format!("`{s}` is not a #rrggbb color")))?;
            Value::String(s)
        }
        ParamKind::Time => {
            let s = text()?;
            if !s.trim().is_empty() && parse_time(&s).is_none() {
                return Err(bad(format!("`{s}` is not a time like 1:30")));
            }
            Value::String(s)
        }
        ParamKind::Text { .. } | ParamKind::File { .. } | ParamKind::Pages | ParamKind::Password => Value::String(text()?),
    })
}

pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    if !h.is_ascii() {
        return None;
    }
    let full: String = match h.len() {
        3 | 4 => h.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => h.into(),
        _ => return None,
    };
    let byte = |i: usize| u8::from_str_radix(&full[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?, if full.len() == 8 { byte(6)? } else { 255 }])
}

/// `90`, `1:30`, `01:02:03.5`.
pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if s.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let v: f64 = part.parse().ok()?;
        // Only the leading field may exceed 59, and only the last may have decimals.
        if !v.is_finite() || v < 0.0 || (i > 0 && v >= 60.0) || (i + 1 < parts.len() && v.fract() != 0.0) {
            return None;
        }
        total = total * 60.0 + v;
    }
    Some(total)
}

/// `500000`, `500 KB`, `1.5MB`, `2GiB`. KB/MB/GB are decimal, as upload limits usually are.
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_lowercase().replace(',', ".");
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let n: f64 = s[..split].trim().parse().ok()?;
    let mult = match s[split..].trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "kib" => 1024.0,
        "mib" => 1024.0 * 1024.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some((n * mult) as u64)
}

/// Parses `1-3, 7, 10-, -2` into zero-based indexes. Reversed ranges (`5-1`) are honored.
pub fn parse_pages(s: &str, total: usize) -> Result<Vec<usize>, String> {
    if s.trim().is_empty() {
        return Ok((0..total).collect());
    }
    let num = |t: &str| -> Result<usize, String> {
        let n: usize = t.trim().parse().map_err(|_| format!("`{}` is not a page number", t.trim()))?;
        if n == 0 || n > total { Err(format!("page {n} does not exist (1-{total})")) } else { Ok(n) }
    };
    let mut out = vec![];
    for part in s.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            None => out.push(num(part)? - 1),
            Some((a, b)) => {
                let a = if a.trim().is_empty() { 1 } else { num(a)? };
                let b = if b.trim().is_empty() { total } else { num(b)? };
                if a <= b { out.extend(a - 1..b) } else { out.extend((b - 1..a).rev()) }
            }
        }
    }
    if out.is_empty() { Err("no pages selected".into()) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn specs() -> Vec<Param> {
        vec![
            Param::int("quality", 1, 100, 80),
            Param::select("format", &["jpg", "png"], "jpg"),
            Param::size("max", 0),
            Param::text("label", "").required().when("format", &["png"]),
        ]
    }
    fn resolve(v: Value) -> Result<Params> {
        Params::resolve(&specs(), v.as_object().unwrap())
    }

    #[test]
    fn fills_defaults_and_coerces_strings() {
        let p = resolve(json!({"quality": "55", "max": "1.5 MB"})).unwrap();
        assert_eq!((p.int("quality"), p.str("format"), p.u64("max")), (55, "jpg", 1_500_000));
    }

    #[test]
    fn rejects_bad_values_naming_the_parameter() {
        for (v, key) in [
            (json!({"quality": 0}), "quality"),
            (json!({"quality": 1.5}), "quality"),
            (json!({"format": "exe"}), "format"),
            (json!({"qualty": 5}), "qualty"),
            (json!({"max": "big"}), "max"),
            (json!({"format": "png"}), "label"),
        ] {
            assert_eq!(resolve(v).unwrap_err().param.as_deref(), Some(key));
        }
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("1:30"), Some(90.0));
        assert_eq!(parse_time("01:00:00.5"), Some(3600.5));
        assert_eq!(parse_time("90"), Some(90.0));
        assert_eq!(parse_time("1:75"), None);
        assert_eq!(parse_time("-3"), None);
        assert_eq!(parse_time("NaN"), None);
    }

    #[test]
    fn pages() {
        assert_eq!(parse_pages("1-3, 5", 6).unwrap(), [0, 1, 2, 4]);
        assert_eq!(parse_pages("4-", 6).unwrap(), [3, 4, 5]);
        assert_eq!(parse_pages("3-1", 6).unwrap(), [2, 1, 0]);
        assert_eq!(parse_pages("", 2).unwrap(), [0, 1]);
        assert!(parse_pages("7", 6).is_err());
        assert!(parse_pages("0", 6).is_err());
        assert!(parse_pages("a", 6).is_err());
    }

    #[test]
    fn hex_colors() {
        assert_eq!(parse_hex("#f60"), Some([255, 102, 0, 255]));
        assert_eq!(parse_hex("ff660080"), Some([255, 102, 0, 128]));
        assert_eq!(parse_hex("#ggg"), None);
        assert_eq!(parse_hex("é1"), None);
    }
}
