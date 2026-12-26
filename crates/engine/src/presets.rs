//! Ready-made option sets and workflow templates. Platform limits live in the `*.platform` tools,
//! next to their source; what is here are common goals.

use crate::store::Preset;
use serde_json::{Value, json};
use xnz_core::{OutputOptions, Step, Workflow};

fn map(v: Value) -> serde_json::Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

pub fn builtin() -> Vec<Preset> {
    [
        ("image.compress", "email", json!({"mode": "max_size", "max_size": 1_000_000})),
        ("image.compress", "web", json!({"mode": "quality", "quality": 70, "format": "webp"})),
        ("image.compress", "tiny", json!({"mode": "max_size", "max_size": 200_000, "format": "webp"})),
        ("image.resize", "full_hd", json!({"mode": "fit", "width": 1920, "height": 1080})),
        ("image.resize", "half", json!({"mode": "percent", "percent": 50.0})),
        ("image.resize", "square_512", json!({"mode": "cover", "width": 512, "height": 512})),
        ("pdf.from_images", "a4_margin", json!({"page_size": "a4", "margin": 10})),
        ("pdf.to_images", "print", json!({"dpi": 300})),
    ]
    .into_iter()
    .map(|(tool, name, params)| Preset {
        id: format!("{tool}:{name}"),
        tool: tool.into(),
        name: format!("preset.{tool}.{name}"),
        params: map(params),
        builtin: true,
        source: None,
        verified: None,
    })
    .collect()
}

pub fn templates() -> Vec<Workflow> {
    let flow = |id: &str, steps: Vec<(&str, Value)>| Workflow {
        id: id.into(),
        name: format!("template.{id}"),
        steps: steps.into_iter().map(|(tool, p)| Step { tool: tool.into(), params: map(p), enabled: true }).collect(),
        output: OutputOptions::default(),
    };
    vec![
        flow(
            "web_images",
            vec![
                ("image.resize", json!({"mode": "fit", "width": 1920})),
                ("image.strip", json!({})),
                ("image.convert", json!({"format": "webp", "quality": 85})),
                ("image.compress", json!({"mode": "max_size", "max_size": 1_000_000})),
            ],
        ),
        flow(
            "photos_to_pdf",
            vec![
                ("image.resize", json!({"mode": "fit", "width": 2000, "height": 2000})),
                ("pdf.from_images", json!({"page_size": "a4", "margin": 10})),
                ("pdf.compress", json!({"level": "balanced"})),
            ],
        ),
        flow(
            "report_pdf",
            vec![("pdf.merge", json!({})), ("pdf.page_numbers", json!({"skip_first": true})), ("pdf.compress", json!({}))],
        ),
        flow(
            "feed_photos",
            vec![
                ("image.canvas", json!({"mode": "ratio", "ratio": "4:5", "fill": "blur"})),
                ("image.resize", json!({"mode": "fit", "width": 1080})),
                ("image.convert", json!({"format": "jpg", "quality": 90})),
            ],
        ),
        flow("private_photos", vec![("image.strip", json!({})), ("files.archive", json!({}))]),
        flow(
            "podcast",
            vec![("video.audio", json!({"format": "mp3"})), ("audio.silence", json!({})), ("audio.normalize", json!({}))],
        ),
    ]
}
