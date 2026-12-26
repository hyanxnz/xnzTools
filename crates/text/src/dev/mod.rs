pub mod cron;
pub mod encode;
pub mod escape;
pub mod fake;
pub mod hash;
pub mod ids;
pub mod jwt;
pub mod markdown;
pub mod number_base;
pub mod regex;
pub mod sql;
pub mod timestamp;
pub mod unicode;
pub mod url;

use xnz_core::Registry;

pub fn register(r: &mut Registry) {
    encode::register(r);
    url::register(r);
    escape::register(r);
    hash::register(r);
    ids::register(r);
    jwt::register(r);
    regex::register(r);
    sql::register(r);
    number_base::register(r);
    timestamp::register(r);
    cron::register(r);
    markdown::register(r);
    unicode::register(r);
    fake::register(r);
}
