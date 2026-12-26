use crate::random::{pick, secure};
use rand::RngExt;
use uuid::Uuid;
use xnz_core::{Category, Param, Params, Registry, Result, TextOut, ToolSpec};

const NANOID: &[u8; 64] = b"useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict";

pub fn register(r: &mut Registry) {
    r.text(
        ToolSpec::text("dev.uuid", Category::Dev).no_input().params(vec![
            Param::select("kind", &["v4", "v7", "ulid", "nanoid"], "v4"),
            Param::int("count", 1, 10_000, 1),
            Param::bool("uppercase", false).when("kind", &["v4", "v7"]),
            Param::bool("hyphens", true).when("kind", &["v4", "v7"]),
            Param::int("length", 4, 128, 21).when("kind", &["nanoid"]),
        ]),
        run,
    );
}

fn run(_: &str, p: &Params) -> Result<TextOut> {
    let mut rng = secure();
    let count = p.u32("count") as usize;
    let uuid = |u: Uuid| {
        let s = if p.bool("hyphens") { u.hyphenated().to_string() } else { u.simple().to_string() };
        if p.bool("uppercase") { s.to_uppercase() } else { s }
    };
    let ids: Vec<String> = match p.str("kind") {
        "v7" => (0..count).map(|_| uuid(Uuid::now_v7())).collect(),
        "ulid" => ulids(count, rng.random::<u128>()),
        "nanoid" => {
            let len = p.u32("length");
            (0..count).map(|_| (0..len).map(|_| char::from(*pick(&mut rng, NANOID))).collect()).collect()
        }
        _ => (0..count).map(|_| uuid(uuid::Builder::from_random_bytes(rng.random()).into_uuid())).collect(),
    };
    Ok(TextOut::new(ids.join("\n")))
}

/// Same millisecond, increasing random part: the list sorts in the order it was made.
fn ulids(count: usize, random: u128) -> Vec<String> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    // The top bit is cleared so that counting up cannot overflow into the time.
    let start = random & ((1 << (ulid::Ulid::RAND_BITS - 1)) - 1);
    (0..count).map(|i| ulid::Ulid::from_parts(now, start + i as u128).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use crate::testing::run;
    use serde_json::{Value, json};
    use std::collections::HashSet;

    fn ids(params: Value) -> Vec<String> {
        run("dev.uuid", "", params).text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn uuids_have_their_version_and_never_repeat() {
        for (kind, version) in [("v4", 4), ("v7", 7)] {
            let all = ids(json!({"kind": kind, "count": 10000}));
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), 10_000);
            for id in all.iter().take(50) {
                let u = uuid::Uuid::parse_str(id).unwrap();
                assert_eq!((u.get_version_num(), u.get_variant()), (version, uuid::Variant::RFC4122));
            }
        }
        let sorted = ids(json!({"kind": "v7", "count": 500}));
        assert!(sorted.is_sorted());
    }

    #[test]
    fn shapes() {
        let id = &ids(json!({"uppercase": true, "hyphens": false}))[0];
        assert!(id.len() == 32 && id.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()));
        let ulids = ids(json!({"kind": "ulid", "count": 100}));
        assert!(ulids.is_sorted() && ulids.iter().all(|u| u.len() == 26 && ulid::Ulid::from_string(u).is_ok()));
        assert!(ids(json!({"kind": "nanoid", "length": 12})).iter().all(|n| n.len() == 12));
    }
}
