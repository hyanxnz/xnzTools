//! Tools that live entirely in the interface, and those that combine more than one domain crate.

use xnz_core::{Category, Registry, ToolSpec};

pub fn register(r: &mut Registry) {
    use Category::{Design, Dev, General};
    for (id, category) in [
        ("dev.format", Dev),
        ("design.color", Design),
        ("design.palette", Design),
        ("design.gradient", Design),
        ("design.contrast", Design),
        ("design.ratio", Design),
        ("design.shadow", Design),
        ("general.units", General),
        ("general.calculator", General),
        ("general.percent", General),
        ("general.dates", General),
        ("general.timezones", General),
        ("general.timer", General),
    ] {
        r.ui(ToolSpec::custom(id, category));
    }
}
