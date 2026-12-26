//! Tools that change how a file sounds and write it back in the same format.

use super::format::{AudioFormat, carry_over};
use super::{apply, for_all, tool, unchanged};
use crate::ffmpeg::{Cmd, Ff, written};
use crate::probe::{MediaInfo, Stream, StreamKind};
use crate::reencode::secs;
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use xnz_core::{Ctx, Error, ErrorCode, FileKind, Note, Outcome, Param, Params, Produces, Registry, Result};

const SOUND: &[FileKind] = &[FileKind::Audio, FileKind::Video];

pub fn register(r: &mut Registry) {
    r.each(
        tool("audio.normalize", SOUND, Produces::Same).suffix("-normalized").params(vec![Param::select(
            "target",
            &["streaming", "podcast", "broadcast"],
            "streaming",
        )]),
        normalize,
    );
    r.each(
        tool("audio.volume", SOUND, Produces::Same)
            .suffix("-volume")
            .params(vec![Param::float("gain", -30.0, 30.0, 0.5, 6.0).unit("dB"), Param::bool("limiter", true).advanced()]),
        volume,
    );
    r.each(
        tool("audio.denoise", SOUND, Produces::Same).suffix("-clean").params(vec![Param::select(
            "strength",
            &["low", "medium", "high"],
            "medium",
        )]),
        denoise,
    );
    r.each(
        tool("audio.speed", &[FileKind::Audio], Produces::Same)
            .suffix("-speed")
            .params(vec![Param::int("tempo", 25, 400, 125).unit("%"), Param::float("pitch", -12.0, 12.0, 0.5, 0.0).unit("st")]),
        speed,
    );
    r.each(tool("audio.reverse", &[FileKind::Audio], Produces::Same).suffix("-reversed"), reverse);
    r.each(
        tool("audio.silence", &[FileKind::Audio], Produces::Same).suffix("-tight").params(vec![
            Param::select("where", &["everywhere", "edges"], "everywhere"),
            Param::float("min_duration", 0.1, 30.0, 0.1, 0.7).unit("s"),
            Param::float("keep", 0.0, 5.0, 0.05, 0.2).unit("s"),
            Param::int("threshold", -80, -15, -45).unit("dB"),
        ]),
        silence,
    );
}

fn open<'a>(ctx: &'a Ctx, input: &Path) -> Result<(Ff<'a>, MediaInfo)> {
    let ff = Ff::new(ctx)?;
    let info = ff.probe(input)?;
    info.need_audio()?;
    Ok((ff, info))
}

// ---- loudness ----

/// Peaks may not exceed this after conversion, which leaves room for what lossy codecs add.
const TRUE_PEAK: f64 = -1.5;

struct Loudness {
    integrated: f64,
    peak: f64,
    range: f64,
    threshold: f64,
    offset: f64,
}

fn normalize(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let target = match p.str("target") {
        "podcast" => -16.0,
        "broadcast" => -23.0,
        _ => -14.0,
    };
    let (ff, info) = open(ctx, input)?;
    let tracks: Vec<&Stream> = info.of(StreamKind::Audio).collect();
    let mut chains = vec![];
    let mut first = None;
    let mut all_there = true;
    for (i, track) in tracks.iter().enumerate() {
        let share = |n: usize| n as f32 / tracks.len() as f32 * 0.5;
        let Some(m) = measure(&ff, input, &info, track, target, (share(i), share(i + 1)))? else {
            chains.push(String::from("anull"));
            continue;
        };
        first.get_or_insert(m.integrated);
        all_there &= (m.integrated - target).abs() < 0.3 && m.peak <= TRUE_PEAK + 0.5;
        // The second pass applies one constant gain when peaks allow it; `linear` with the measured
        // range as target keeps quiet and loud passages exactly as far apart as they were.
        chains.push(format!(
            "loudnorm=I={target}:TP={TRUE_PEAK}:LRA={lra:.2}:measured_I={:.2}:measured_TP={:.2}:measured_LRA={:.2}:\
             measured_thresh={:.2}:offset={:.2}:linear=true,aresample={}",
            m.integrated,
            m.peak,
            m.range,
            m.threshold,
            m.offset,
            track.sample_rate.max(8000),
            lra = m.range.clamp(11.0, 50.0),
        ));
    }
    let Some(from) = first else {
        return Err(Error::new(ErrorCode::NothingToDo, "the audio is silent"));
    };
    if all_there {
        return Ok(unchanged(ctx, input)?.with_note(Note::new("already_normalized").arg("to", target)));
    }
    let note = Note::new("loudness").arg("from", format!("{from:.1}")).arg("to", target);
    Ok(apply(ctx, &ff, input, &info, chains, None)?.with_note(note))
}

/// `None` for silence, which has no loudness.
fn measure(ff: &Ff, input: &Path, info: &MediaInfo, s: &Stream, target: f64, span: (f32, f32)) -> Result<Option<Loudness>> {
    let filter = format!("loudnorm=I={target}:TP={TRUE_PEAK}:LRA=11:print_format=json");
    let cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", s.index), "-af", &filter, "-f", "null", "-"]);
    let log = ff.run(cmd.with_log().duration(info.duration).span(span.0, span.1))?.log;
    Ok(parse_loudness(&log)?.filter(|m| m.integrated > -70.0))
}

fn parse_loudness(log: &str) -> Result<Option<Loudness>> {
    let json = log.rfind('{').and_then(|a| Some(&log[a..=a + log[a..].find('}')?]));
    let v: Value =
        json.and_then(|j| serde_json::from_str(j).ok()).ok_or_else(|| Error::internal("ffmpeg did not report the loudness"))?;
    let get = |k: &str| v[k].as_str().and_then(|s| s.trim().parse::<f64>().ok()).filter(|n| n.is_finite());
    Ok((|| {
        Some(Loudness {
            integrated: get("input_i")?,
            peak: get("input_tp")?,
            range: get("input_lra")?,
            threshold: get("input_thresh")?,
            offset: get("target_offset")?,
        })
    })())
}

// ---- simple filters ----

fn volume(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let gain = p.f64("gain");
    if gain == 0.0 {
        return Err(Error::new(ErrorCode::NothingToDo, "choose how much to raise or lower the volume"));
    }
    let (ff, info) = open(ctx, input)?;
    let mut chain = format!("volume={gain}dB:precision=double");
    if gain > 0.0 && p.bool("limiter") {
        // `level` would raise everything back to full scale, undoing the chosen gain.
        chain += ",alimiter=limit=0.95:attack=5:release=50:level=false";
    }
    apply(ctx, &ff, input, &info, for_all(&info, &chain), None)
}

/// The noise level is measured first: FFmpeg can estimate it while running (`tn`), but in our tests
/// that removed almost nothing.
fn denoise(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let reduction = match p.str("strength") {
        "low" => 6,
        "high" => 20,
        _ => 12,
    };
    let (ff, info) = open(ctx, input)?;
    let tracks: Vec<&Stream> = info.of(StreamKind::Audio).collect();
    let mut chains = vec![];
    for (i, track) in tracks.iter().enumerate() {
        let measure = format!("{RUMBLE},astats=measure_perchannel=none:measure_overall=Noise_floor");
        let cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", track.index), "-af", &measure, "-f", "null", "-"]);
        let share = |n: usize| n as f32 / tracks.len() as f32 * 0.4;
        let log = ff.run(cmd.with_log().duration(info.duration).span(share(i), share(i + 1)))?.log;
        chains.push(format!("{RUMBLE},afftdn=nr={reduction}:nf={:.1}", noise_floor(&log)));
    }
    apply(ctx, &ff, input, &info, chains, None)
}

/// Below this there is noise in practically any recording, and next to nothing worth keeping.
const RUMBLE: &str = "highpass=f=60";

/// Setting for `afftdn` from the log of `astats`. The upper limit protects music without pauses,
/// whose quietest moment is still music. Pauses of digital silence say nothing about the noise.
fn noise_floor(log: &str) -> f64 {
    let floor = log.lines().rev().find_map(|l| l.split_once("Noise floor dB:")?.1.trim().parse::<f64>().ok());
    floor.filter(|f| f.is_finite()).map_or(-45.0, |f| (f + 3.0).clamp(-80.0, -32.0))
}

/// Tempo change without pitch change. Each `atempo` stays within 0.5-2, beyond which it skips samples.
pub fn tempo_chain(factor: f64) -> String {
    let mut left = factor.clamp(0.05, 20.0);
    let mut steps = vec![];
    while !(0.5..=2.0).contains(&left) {
        let step = if left > 2.0 { 2.0 } else { 0.5 };
        steps.push(format!("atempo={step}"));
        left /= step;
    }
    steps.push(format!("atempo={left:.6}"));
    steps.join(",")
}

fn speed_chain(tempo: f64, pitch: f64, rate: u32, rubberband: bool) -> String {
    if rubberband {
        return format!("rubberband=tempo={tempo:.6}:pitch={pitch:.6}:pitchq=quality");
    }
    if pitch == 1.0 {
        return tempo_chain(tempo);
    }
    // Playing faster raises both; `atempo` then takes the speed back.
    format!("asetrate={:.0},aresample={rate},{}", f64::from(rate) * pitch, tempo_chain(tempo / pitch))
}

fn speed(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (percent, semitones) = (p.int("tempo"), p.f64("pitch"));
    if percent == 100 && semitones == 0.0 {
        return Err(Error::new(ErrorCode::NothingToDo, "choose a new speed or pitch"));
    }
    let (ff, info) = open(ctx, input)?;
    let tempo = percent as f64 / 100.0;
    let rate = info.need_audio()?.sample_rate.max(8000);
    let chain = speed_chain(tempo, 2f64.powf(semitones / 12.0), rate, ff.caps.has_filter("rubberband"));
    apply(ctx, &ff, input, &info, vec![chain], info.duration.map(|d| d / tempo))
}

/// `areverse` holds its whole input in memory, so long files are reversed in slices.
const SLICE_SECS: f64 = 300.0;

fn reverse(ctx: &Ctx, input: &Path, _: &Params) -> Result<Outcome> {
    let (ff, info) = open(ctx, input)?;
    let length = ff.length(input, &info)?;
    if length <= SLICE_SECS {
        return apply(ctx, &ff, input, &info, vec!["areverse".into()], None);
    }
    let audio = info.need_audio()?;
    let temp = ctx.temp()?;
    let whole = temp.path().join("whole.flac");
    let cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", audio.index), "-map_metadata", "-1"]);
    ff.run(cmd.args(["-c:a", "flac", "-sample_fmt", "s32"]).output(&whole).duration(Some(length)).span(0.0, 0.3))?;
    // The decoded length is exact, unlike the one an MP3 header claims.
    let length = ff.probe(&whole)?.duration.unwrap_or(length);
    let slices = (length / SLICE_SECS).ceil().max(1.0) as usize;
    let mut list = String::new();
    for i in (0..slices).rev() {
        // PCM, because joined FLAC pieces would all be decoded with the first one's header.
        let name = format!("{i:04}.mka");
        let done = |n: usize| 0.3 + 0.4 * (slices - n) as f32 / slices as f32;
        let cmd = Cmd::new().args(["-ss", &secs(i as f64 * SLICE_SECS), "-t", &secs(SLICE_SECS)]).input(&whole);
        let cmd = cmd.args(["-af", "areverse", "-c:a", "pcm_s24le"]).output(&temp.path().join(&name));
        ff.run(cmd.span(done(i + 1), done(i)))?;
        list += &format!("file '{name}'\n");
    }
    let list_path = temp.path().join("list.txt");
    std::fs::write(&list_path, list)?;
    let format = AudioFormat::like(input, audio);
    let out = ctx.output(format.ext);
    let cmd = Cmd::new().list_input(&list_path).input(input).args(["-map", "0:a", "-map_metadata", "1"]);
    let mut kept = carry_over(&info, audio, format);
    for a in &mut kept {
        // The original, with the tags and the cover, is the second input here.
        if let Some(rest) = a.strip_prefix("0:") {
            *a = format!("1:{rest}");
        }
    }
    let cmd = cmd.args(format.encode_args(audio, None)).args(kept);
    ff.run(cmd.output(&out).duration(Some(length)).span(0.7, 1.0))?;
    Ok(Outcome::file(written(out)?))
}

// ---- silence ----

fn silence(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let (threshold, min, keep) = (p.int("threshold"), p.f64("min_duration"), p.f64("keep"));
    let keep = keep.min(min);
    let (ff, info) = open(ctx, input)?;
    let length = ff.length(input, &info)?;
    let index = info.need_audio()?.index;
    let detect = format!("silencedetect=n={threshold}dB:d={min}");
    let cmd = Cmd::new().input(input).args(["-map", &format!("0:{index}"), "-af", &detect, "-f", "null", "-"]);
    let log = ff.run(cmd.with_log().duration(Some(length)).span(0.0, 0.5))?.log;
    let found = parse_silences(&log, length);
    if found.iter().any(|(a, b)| *a <= 0.01 && *b >= length - 0.05) {
        return Err(Error::new(ErrorCode::NothingToDo, "everything here is below the threshold"));
    }

    let edges_only = p.str("where") == "edges";
    let begins = found.first().filter(|(a, _)| *a <= 0.01).map(|(_, b)| (b - keep).max(0.0));
    let ends = found.last().filter(|(_, b)| *b >= length - 0.05).map(|(a, _)| a + keep);
    if found.is_empty() || (edges_only && begins.is_none() && ends.is_none()) {
        return Ok(unchanged(ctx, input)?.with_note(Note::new("no_silence")));
    }
    let kept =
        if edges_only { vec![(begins.unwrap_or(0.0), ends.unwrap_or(length))] } else { sounding_parts(&found, length, keep) };
    let done = match kept.as_slice() {
        [(a, b)] => {
            let chain = format!("atrim={a:.6}:{b:.6},asetpts=PTS-STARTPTS");
            apply(ctx, &ff, input, &info, vec![chain], Some(b - a))?
        }
        _ => cut_out(ctx, &ff, input, &info, &kept)?,
    };
    let new_length: f64 = kept.iter().map(|(a, b)| b - a).sum();
    Ok(done.with_note(Note::new("silence_removed").arg("seconds", format!("{:.1}", (length - new_length).max(0.0)))))
}

/// Keeps only `parts`, exact to the sample. FFmpeg's `silenceremove` cannot shorten a gap to less
/// than the length that makes it count as one, and there may be thousands of parts, too many for a
/// filter graph. So the decoded samples are cut here.
fn cut_out(ctx: &Ctx, ff: &Ff, input: &Path, info: &MediaInfo, parts: &[(f64, f64)]) -> Result<Outcome> {
    let audio = info.need_audio()?;
    let (rate, channels) = (audio.sample_rate.max(1), audio.channels.max(1));
    let (raw, bytes) = if audio.bit_depth > 16 { ("s32le", 4) } else { ("s16le", 2) };
    let layout = ["-f", raw, "-ar", &rate.to_string(), "-ac", &channels.to_string()].map(String::from);
    let temp = ctx.temp()?;
    let samples = temp.path().join("samples.raw");
    let cmd = Cmd::new().input(input).args(["-map", &format!("0:{}", audio.index)]).args(layout.clone()).output(&samples);
    ff.run(cmd.duration(info.duration).span(0.5, 0.7))?;

    let frame = u64::from(channels) * bytes;
    let at = |t: f64| (t * f64::from(rate)).round() as u64 * frame;
    // Parts only move towards the beginning, so the file can be compacted in place.
    let mut file = std::fs::OpenOptions::new().read(true).write(true).open(&samples)?;
    let total = file.metadata()?.len();
    let mut end = 0;
    let mut buf = vec![0; 1 << 20];
    for (a, b) in parts {
        let (mut from, to) = (at(*a).min(total), at(*b).min(total));
        while from < to {
            ctx.check()?;
            let n = (to - from).min(buf.len() as u64) as usize;
            file.seek(SeekFrom::Start(from))?;
            file.read_exact(&mut buf[..n])?;
            file.seek(SeekFrom::Start(end))?;
            file.write_all(&buf[..n])?;
            from += n as u64;
            end += n as u64;
        }
    }
    file.set_len(end)?;
    drop(file);

    let format = AudioFormat::like(input, audio);
    let out = ctx.output(format.ext);
    // The original comes first because `carry_over` names its tags and cover as input 0.
    let cmd = Cmd::new().input(input).args(layout).arg("-i").arg(&samples).args(["-map", "1:a", "-map_chapters", "-1"]);
    let cmd = cmd.args(format.encode_args(audio, None)).args(carry_over(info, audio, format));
    let length = end as f64 / frame as f64 / f64::from(rate);
    ff.run(cmd.output(&out).duration(Some(length)).span(0.7, 1.0))?;
    Ok(Outcome::file(written(out)?))
}

/// Silent stretches in order. The last one has no end in the log when the file finishes inside it.
fn parse_silences(log: &str, length: f64) -> Vec<(f64, f64)> {
    let value = |line: &str, key: &str| {
        let rest = line.split_once(key)?.1.trim_start();
        rest.split(|c: char| c.is_whitespace() || c == '|').next()?.parse::<f64>().ok()
    };
    let mut out: Vec<(f64, f64)> = vec![];
    let mut open = None;
    for line in log.lines().filter(|l| l.contains("silencedetect")) {
        if let Some(start) = value(line, "silence_start:") {
            open = Some(start.max(0.0));
        } else if let (Some(end), Some(start)) = (value(line, "silence_end:"), open) {
            out.push((start, end));
            open = None;
        }
    }
    out.extend(open.map(|start| (start, length)));
    out
}

/// What is left after cutting each silence down to `keep` seconds.
fn sounding_parts(silences: &[(f64, f64)], length: f64, keep: f64) -> Vec<(f64, f64)> {
    let mut parts = vec![];
    let mut from = 0.0;
    for (a, b) in silences {
        if *a > 0.01 {
            parts.push((from, (a + keep).min(length)));
            from = *b;
        } else {
            from = (b - keep).max(0.0);
        }
    }
    if from < length - 0.05 {
        parts.push((from, length));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_steps_stay_in_the_clean_range() {
        assert_eq!(tempo_chain(1.5), "atempo=1.500000");
        assert_eq!(tempo_chain(4.0), "atempo=2,atempo=2.000000");
        assert_eq!(tempo_chain(0.25), "atempo=0.5,atempo=0.500000");
    }

    #[test]
    fn pitch_without_rubberband() {
        assert_eq!(speed_chain(1.0, 2.0, 44100, false), "asetrate=88200,aresample=44100,atempo=0.500000");
        assert_eq!(speed_chain(1.5, 1.0, 44100, false), "atempo=1.500000");
    }

    #[test]
    fn reads_silences() {
        let log = "[silencedetect @ 0x1] silence_start: 0\n[silencedetect @ 0x1] silence_end: 1.5 | silence_duration: 1.5\n\
                   [silencedetect @ 0x1] silence_start: 4.25";
        assert_eq!(parse_silences(log, 6.0), [(0.0, 1.5), (4.25, 6.0)]);
        assert_eq!(sounding_parts(&[(0.0, 1.5), (3.0, 4.0), (5.0, 6.0)], 6.0, 0.5), [(1.0, 3.5), (4.0, 5.5)]);
    }

    #[test]
    fn noise_floor_is_bounded() {
        assert_eq!(noise_floor("x\n[astats] Noise floor dB: -60.5\n"), -57.5);
        assert_eq!(noise_floor("[astats] Noise floor dB: -12.0"), -32.0);
        assert_eq!(noise_floor("[astats] Noise floor dB: -inf"), -45.0);
        assert_eq!(noise_floor(""), -45.0);
    }

    #[test]
    fn silent_audio_has_no_loudness() {
        let json = |i: &str| {
            format!(
                "x {{\"input_i\" : \"{i}\", \"input_tp\" : \"-3\", \"input_lra\" : \"1\", \"input_thresh\" : \"-30\", \"target_offset\" : \"0.1\"}}"
            )
        };
        assert_eq!(parse_loudness(&json("-20.5")).unwrap().unwrap().integrated, -20.5);
        assert!(parse_loudness(&json("-inf")).unwrap().is_none());
        assert!(parse_loudness("nothing").is_err());
    }
}
