//! Images that meet the documented requirements of a website or app.

use crate::anim::is_animated;
use crate::convert::best_quality;
use crate::decode::{Picture, Source, decode_source, reserve};
use crate::encode::{HIGH_QUALITY, Ready, prepare};
use crate::format::Format;
use crate::resize::{self, POSITIONS, algorithm, anchor};
use image::DynamicImage;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use xnz_core::*;

#[derive(Debug, Clone, Serialize)]
pub struct Platform {
    pub id: &'static str,
    pub width: u32,
    pub height: u32,
    /// The longer side gets the full length and the shorter follows the picture, instead of a fixed frame.
    pub flexible: bool,
    /// In order of preference.
    #[serde(serialize_with = "labels")]
    pub formats: &'static [Format],
    pub max_bytes: Option<u64>,
    pub source: &'static str,
    pub verified: &'static str,
}

fn labels<S: serde::Serializer>(f: &&'static [Format], s: S) -> std::result::Result<S::Ok, S::Error> {
    s.collect_seq(f.iter().map(|f| f.label()))
}

const fn spec(
    id: &'static str,
    (width, height): (u32, u32),
    formats: &'static [Format],
    max: u64,
    source: &'static str,
) -> Platform {
    let max_bytes = if max == 0 { None } else { Some(max) };
    Platform { id, width, height, flexible: false, formats, max_bytes, source, verified: "2026-12-26" }
}

const JPG: &[Format] = &[Format::Jpeg];
const PNG: &[Format] = &[Format::Png];
const INSTAGRAM: &str = "https://help.instagram.com/1631821640426723";
const TELEGRAM: &str = "https://core.telegram.org/stickers";

pub const PLATFORMS: &[Platform] = &[
    spec("instagram_square", (1080, 1080), JPG, 0, INSTAGRAM),
    spec("instagram_portrait", (1080, 1350), JPG, 0, INSTAGRAM),
    spec("instagram_landscape", (1080, 566), JPG, 0, INSTAGRAM),
    spec("youtube_thumbnail", (1280, 720), JPG, 2_000_000, "https://support.google.com/youtube/answer/72431"),
    // "Under 1 MB".
    spec(
        "github_social",
        (1280, 640),
        &[Format::Png, Format::Jpeg],
        999_999,
        "https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/customizing-your-repositorys-social-media-preview",
    ),
    spec(
        "discord_emoji",
        (128, 128),
        PNG,
        256 * 1024,
        "https://github.com/discord/discord-api-docs/blob/main/developers/resources/emoji.mdx",
    ),
    spec(
        "discord_sticker",
        (320, 320),
        PNG,
        512 * 1024,
        "https://github.com/discord/discord-api-docs/blob/main/developers/resources/sticker.mdx",
    ),
    spec(
        "whatsapp_sticker",
        (512, 512),
        &[Format::WebP],
        100_000,
        "https://github.com/WhatsApp/stickers/blob/main/Android/README.md",
    ),
    Platform { flexible: true, ..spec("telegram_sticker", (512, 512), PNG, 0, TELEGRAM) },
    spec("telegram_emoji", (100, 100), PNG, 0, TELEGRAM),
];

pub fn register(r: &mut Registry) {
    let ids: Vec<&'static str> = PLATFORMS.iter().map(|p| p.id).collect();
    r.each(
        ToolSpec::each("image.platform", Category::Image, &[FileKind::Image], Produces::Kind(FileKind::Image))
            .live_preview()
            .params(vec![
                Param::select("platform", &ids, "instagram_square"),
                Param::select("fit", &["cover", "contain"], "cover"),
                Param::select("position", POSITIONS, "center").when("fit", &["cover"]).advanced(),
                Param::color("background", "#ffffff").advanced(),
            ]),
        run,
    );
    r.call("image.platforms", |_, _| list());
}

fn list() -> Result<Value> {
    serde_json::to_value(PLATFORMS).map_err(Error::internal)
}

fn run(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let id = p.str("platform");
    let to = PLATFORMS.iter().find(|x| x.id == id).ok_or_else(|| Error::param("platform", "unknown platform"))?;
    let src = Source::read(input)?;
    let _mem = reserve(ctx, &src);
    ctx.check()?;
    let first_frame = is_animated(&src);
    let img = decode_source(&src)?.into_srgb();
    ctx.step(1, 4)?;
    let enlarged = img.width() < to.width && img.height() < to.height;
    let background = p.rgba("background");
    let fitted: DynamicImage = if to.flexible {
        let (w, h) = resize::fit_dims(img.width(), img.height(), to.width, to.height);
        resize::exact(&img, w, h)?
    } else if p.str("fit") == "contain" {
        let clear = to.formats.iter().all(|f| f.supports_alpha());
        resize::contain(&img, to.width, to.height, if clear { [0; 4] } else { background })?.into()
    } else {
        resize::cover(&img, to.width, to.height, anchor(p.str("position")), algorithm("lanczos"))?
    };
    drop(img);
    // Eight bits per channel is what every one of these services works with.
    let fitted: DynamicImage = if fitted.color().has_alpha() { fitted.into_rgba8().into() } else { fitted.into_rgb8().into() };
    let (format, bytes) = within_limit(ctx, fitted, to, background)?;
    let out = ctx.output_named(&format!("{}-{}.{}", ctx.name(), id.replace('_', "-"), format.ext()));
    std::fs::write(&out, bytes)?;
    let out = Outcome::file(out);
    Ok(match () {
        () if first_frame => out.with_note(Note::new("first_frame_only")),
        () if enlarged => out.with_note(Note::new("enlarged")),
        () => out,
    })
}

/// Best-looking file the platform accepts.
fn within_limit(ctx: &Ctx, img: DynamicImage, to: &Platform, background: [u8; 4]) -> Result<(Format, Vec<u8>)> {
    let max = to.max_bytes.unwrap_or(u64::MAX);
    let fits = |b: &[u8]| b.len() as u64 <= max;
    let mut smallest = usize::MAX;
    for format in to.formats {
        ctx.check()?;
        let ready: Ready = prepare(Picture::new(img.clone()), *format, background, false)?;
        if *format == Format::Png {
            let bytes = ready.encode(100, true)?;
            if fits(&bytes) {
                return Ok((*format, bytes));
            }
            smallest = smallest.min(bytes.len());
            continue;
        }
        let bytes = ready.encode(HIGH_QUALITY, false)?;
        if fits(&bytes) {
            return Ok((*format, bytes));
        }
        match best_quality(ctx, &ready, max, 1, HIGH_QUALITY - 1)? {
            Ok(bytes) => return Ok((*format, bytes)),
            Err(n) => smallest = smallest.min(n),
        }
    }
    Err(Error::new(ErrorCode::Unreachable, format!("the smallest result has {smallest} bytes; the limit is {max}")))
}
