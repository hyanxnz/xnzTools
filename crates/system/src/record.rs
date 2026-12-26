//! `record.*`: microphone (or computer audio) to WAV. One recording at a time, owned by a thread
//! that keeps writing no matter what the UI does. The file is a valid WAV after every second.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use hound::{SampleFormat as WavFormat, WavSpec, WavWriter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use xnz_core::names::next_free;
use xnz_core::{CallCtx, Error, ErrorCode, Registry, Result};

/// WAV sizes are 32-bit; stopping a little earlier keeps the header truthful.
const MAX_BYTES: u64 = u32::MAX as u64 - 1024 * 1024;

pub fn register(r: &mut Registry) {
    r.call("record.devices", devices);
    r.call("record.start", start);
    r.call("record.level", level);
    r.call("record.pause", |_, _| set_paused(true));
    r.call("record.resume", |_, _| set_paused(false));
    r.call("record.stop", stop);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Microphone,
    /// Whatever is playing on an output device.
    Computer,
}

#[derive(Serialize)]
struct DeviceInfo {
    id: String,
    name: String,
    source: Source,
    default: bool,
    channels: u16,
    sample_rate: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartArgs {
    #[serde(default)]
    device: Option<String>,
    path: PathBuf,
}

/// Why a recording ended before anyone asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    DeviceLost,
    /// 4 GB, the limit of the format: about six hours in stereo.
    SizeLimit,
    WriteFailed,
}

#[derive(Default)]
struct Meter {
    frames: u64,
    /// Since the last time somebody asked.
    peak: f32,
    square_sum: f64,
    samples: u64,
    ended: Option<Ended>,
    detail: Option<String>,
}

#[derive(Default)]
struct Shared {
    paused: AtomicBool,
    stop: AtomicBool,
    meter: Mutex<Meter>,
}

impl Shared {
    fn meter(&self) -> MutexGuard<'_, Meter> {
        self.meter.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum Msg {
    Samples(Vec<f32>),
    Lost(String),
}

struct Session {
    path: PathBuf,
    sample_rate: u32,
    shared: Arc<Shared>,
    thread: JoinHandle<Result<()>>,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session() -> MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

fn nothing_recording() -> Error {
    Error::new(ErrorCode::NothingToDo, "nothing is being recorded")
}

fn audio(e: cpal::Error) -> Error {
    let code = match e.kind() {
        ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => ErrorCode::NotFound,
        ErrorKind::UnsupportedConfig | ErrorKind::UnsupportedOperation => ErrorCode::Unsupported,
        _ => ErrorCode::Internal,
    };
    Error::new(code, e.to_string())
}

fn wav(e: hound::Error) -> Error {
    match e {
        hound::Error::IoError(e) => e.into(),
        other => Error::internal(other),
    }
}

fn devices(_: &CallCtx, _: Value) -> Result<Value> {
    let host = cpal::default_host();
    let default = |d: Option<cpal::Device>| d.and_then(|d| d.id().ok()).map(|id| id.to_string());
    let (mic, out) = (default(host.default_input_device()), default(host.default_output_device()));
    let mut list = vec![];
    for d in host.input_devices().map_err(audio)? {
        list.extend(describe(&d, Source::Microphone, d.default_input_config(), &mic));
    }
    // Only Windows records what an output device plays by opening it as an input.
    if cfg!(windows) {
        for d in host.output_devices().map_err(audio)? {
            list.extend(describe(&d, Source::Computer, d.default_output_config(), &out));
        }
    }
    list.sort_by_key(|d| (d.source == Source::Computer, !d.default, d.name.to_lowercase()));
    Ok(json!({ "devices": list }))
}

fn describe(
    d: &cpal::Device,
    source: Source,
    config: Result<cpal::SupportedStreamConfig, cpal::Error>,
    default: &Option<String>,
) -> Option<DeviceInfo> {
    let id = d.id().ok()?.to_string();
    let config = config.ok()?;
    Some(DeviceInfo {
        name: d.description().ok()?.name().to_string(),
        source,
        default: default.as_ref() == Some(&id),
        channels: config.channels(),
        sample_rate: config.sample_rate(),
        id,
    })
}

fn start(_: &CallCtx, args: Value) -> Result<Value> {
    let a: StartArgs = serde_json::from_value(args)?;
    let mut current = session();
    if current.as_ref().is_some_and(|s| s.shared.meter().ended.is_none() && !s.thread.is_finished()) {
        return Err(Error::input("a recording is already in progress"));
    }
    let host = cpal::default_host();
    let device = match &a.device {
        None => host.default_input_device().ok_or_else(|| Error::new(ErrorCode::NotFound, "no microphone found"))?,
        Some(id) => {
            let id = id.parse().map_err(|_| Error::param("device", "unknown device"))?;
            host.device_by_id(&id).ok_or_else(|| Error::new(ErrorCode::NotFound, "that device is not connected anymore"))?
        }
    };
    let source = if device.supports_input() { Source::Microphone } else { Source::Computer };
    let config = match source {
        Source::Microphone => device.default_input_config(),
        Source::Computer => device.default_output_config(),
    };
    let config = config.map_err(audio)?;
    let (tx, rx) = sync_channel(256);
    let streams = open(&device, source, config.sample_format(), config.config(), tx)?;
    let (path, writer) = create(&a.path, config.channels(), config.sample_rate())?;
    let shared = Arc::new(Shared::default());
    let thread = {
        let shared = shared.clone();
        std::thread::Builder::new().name("xnz-record".into()).spawn(move || {
            let result = drive(&rx, &shared, writer);
            drop(streams);
            result
        })?
    };
    let reply = json!({ "path": path, "source": source, "channels": config.channels(), "sample_rate": config.sample_rate() });
    *current = Some(Session { path, sample_rate: config.sample_rate(), shared, thread });
    Ok(reply)
}

fn level(_: &CallCtx, _: Value) -> Result<Value> {
    let current = session();
    let s = current.as_ref().ok_or_else(nothing_recording)?;
    let mut m = s.shared.meter();
    let rms = if m.samples == 0 { 0.0 } else { (m.square_sum / m.samples as f64).sqrt() };
    let state = match m.ended {
        Some(_) => "ended",
        None if s.shared.paused.load(Ordering::Relaxed) => "paused",
        None => "recording",
    };
    let reply = json!({
        "state": state,
        "seconds": m.frames as f64 / f64::from(s.sample_rate.max(1)),
        "peak": m.peak,
        "rms": rms,
        "ended": m.ended,
    });
    (m.peak, m.square_sum, m.samples) = (0.0, 0.0, 0);
    Ok(reply)
}

fn set_paused(paused: bool) -> Result<Value> {
    let current = session();
    let s = current.as_ref().ok_or_else(nothing_recording)?;
    s.shared.paused.store(paused, Ordering::Relaxed);
    Ok(json!({ "paused": paused }))
}

fn stop(_: &CallCtx, _: Value) -> Result<Value> {
    let s = session().take().ok_or_else(nothing_recording)?;
    s.shared.stop.store(true, Ordering::Relaxed);
    let result = s.thread.join().unwrap_or_else(|_| Err(Error::internal("the recorder stopped unexpectedly")));
    let m = s.shared.meter();
    if m.frames == 0 {
        // An empty file would only confuse; this path was created by `start`.
        let _ = std::fs::remove_file(&s.path);
        result?;
        return Err(Error::new(ErrorCode::NothingToDo, m.detail.clone().unwrap_or_else(|| "no sound was captured".into())));
    }
    Ok(json!({
        "path": s.path,
        "seconds": m.frames as f64 / f64::from(s.sample_rate.max(1)),
        "ended": m.ended,
        "detail": m.detail,
    }))
}

/// Never overwrites: picks `name (2).wav` when the name is taken.
fn create(wanted: &Path, channels: u16, sample_rate: u32) -> Result<(PathBuf, WavWriter<BufWriter<File>>)> {
    if !wanted.is_absolute() || wanted.file_name().is_none() {
        return Err(Error::param("path", "expected a full path"));
    }
    let is_wav = wanted.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let wanted = if is_wav { wanted.to_path_buf() } else { PathBuf::from(format!("{}.wav", wanted.display())) };
    let path = next_free(&wanted, |p| p.exists());
    let file = File::create_new(&path)?;
    let spec = WavSpec { channels, sample_rate, bits_per_sample: 16, sample_format: WavFormat::Int };
    Ok((path, WavWriter::new(BufWriter::new(file), spec).map_err(wav)?))
}

/// Starts capturing. Returns the streams that must stay alive meanwhile.
fn open(
    device: &cpal::Device,
    source: Source,
    format: SampleFormat,
    config: StreamConfig,
    tx: SyncSender<Msg>,
) -> Result<Vec<cpal::Stream>> {
    let mut streams = vec![];
    if source == Source::Computer {
        // Windows delivers nothing while nothing plays, which would cut silences out of the
        // recording. Playing silence keeps the clock running; output buffers arrive already silent.
        if let Ok(s) = device.build_output_stream_raw(config, format, |_, _| {}, |_| {}, None) {
            let _ = s.play();
            streams.push(s);
        }
    }
    let stream = match format {
        SampleFormat::F32 => capture::<f32>(device, config, tx),
        SampleFormat::F64 => capture::<f64>(device, config, tx),
        SampleFormat::I8 => capture::<i8>(device, config, tx),
        SampleFormat::I16 => capture::<i16>(device, config, tx),
        SampleFormat::I24 => capture::<cpal::I24>(device, config, tx),
        SampleFormat::I32 => capture::<i32>(device, config, tx),
        SampleFormat::U8 => capture::<u8>(device, config, tx),
        SampleFormat::U16 => capture::<u16>(device, config, tx),
        other => return Err(Error::unsupported(format!("the device delivers {other}, which is not supported"))),
    }?;
    stream.play().map_err(audio)?;
    streams.push(stream);
    Ok(streams)
}

fn capture<T>(device: &cpal::Device, config: StreamConfig, tx: SyncSender<Msg>) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let errors = tx.clone();
    device
        .build_input_stream(
            config,
            // `try_send`: the audio thread must never wait for the disk. The queue holds seconds of sound.
            move |data: &[T], _: &_| {
                let _ = tx.try_send(Msg::Samples(data.iter().map(|s| f32::from_sample_(*s)).collect()));
            },
            move |e| {
                // These are notices; the stream goes on.
                if !matches!(e.kind(), ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
                    let _ = errors.try_send(Msg::Lost(e.to_string()));
                }
            },
            Some(Duration::from_secs(5)),
        )
        .map_err(audio)
}

/// Moves samples from the audio callback to the file until told to stop, then closes the file properly.
fn drive(rx: &Receiver<Msg>, shared: &Shared, mut writer: WavWriter<BufWriter<File>>) -> Result<()> {
    let spec = writer.spec();
    let mut unsaved = 0u32;
    let end = |why, detail: String| {
        let mut m = shared.meter();
        m.ended = Some(why);
        m.detail = Some(detail);
    };
    loop {
        let stopping = shared.stop.load(Ordering::Relaxed);
        match rx.recv_timeout(if stopping { Duration::ZERO } else { Duration::from_millis(50) }) {
            Ok(Msg::Samples(_)) if shared.paused.load(Ordering::Relaxed) => {}
            Ok(Msg::Samples(data)) => {
                let written = write(&mut writer, &data, shared).and_then(|()| {
                    unsaved += data.len() as u32 / u32::from(spec.channels.max(1));
                    if unsaved >= spec.sample_rate {
                        unsaved = 0;
                        writer.flush()?;
                    }
                    Ok(())
                });
                if let Err(e) = written {
                    let e = wav(e);
                    end(Ended::WriteFailed, e.detail.clone());
                    return Err(e);
                }
                if u64::from(writer.len()) * 2 >= MAX_BYTES {
                    end(Ended::SizeLimit, "the file reached 4 GB".into());
                    break;
                }
            }
            Ok(Msg::Lost(why)) => {
                end(Ended::DeviceLost, why);
                break;
            }
            Err(RecvTimeoutError::Timeout) if !stopping => {}
            Err(RecvTimeoutError::Disconnected) if !stopping => {
                end(Ended::DeviceLost, "the device closed the connection".into());
                break;
            }
            Err(_) => break,
        }
    }
    writer.finalize().map_err(wav)
}

fn write(writer: &mut WavWriter<BufWriter<File>>, data: &[f32], shared: &Shared) -> hound::Result<()> {
    let channels = usize::from(writer.spec().channels.max(1));
    let whole = data.len() - data.len() % channels;
    let (mut peak, mut squares) = (0f32, 0f64);
    for &s in &data[..whole] {
        // A faulty driver can deliver NaN, which would stick in the meter.
        let s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        peak = peak.max(s.abs());
        squares += f64::from(s) * f64::from(s);
        writer.write_sample((s * 32767.0).round() as i16)?;
    }
    let mut m = shared.meter();
    m.frames += (whole / channels) as u64;
    m.peak = m.peak.max(peak);
    m.square_sum += squares;
    m.samples += whole as u64;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use xnz_core::Env;

    /// A recorder fed by the test instead of a device.
    struct Rig {
        tx: Option<SyncSender<Msg>>,
        shared: Arc<Shared>,
        path: PathBuf,
        thread: JoinHandle<Result<()>>,
        _dir: tempfile::TempDir,
    }

    fn rig(channels: u16) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let (path, writer) = create(&dir.path().join("gravação 🎙.wav"), channels, 8000).unwrap();
        let (tx, rx) = sync_channel(64);
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let thread = std::thread::spawn(move || drive(&rx, &s, writer));
        Rig { tx: Some(tx), shared, path, thread, _dir: dir }
    }

    impl Rig {
        fn send(&self, data: &[f32]) {
            self.tx.as_ref().unwrap().send(Msg::Samples(data.to_vec())).unwrap();
        }
        fn wait(&self, done: impl Fn(&Meter) -> bool) {
            for _ in 0..200 {
                if done(&self.shared.meter()) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out");
        }
        fn finish(self) -> Vec<i16> {
            self.shared.stop.store(true, Ordering::Relaxed);
            self.thread.join().unwrap().unwrap();
            hound::WavReader::open(&self.path).unwrap().samples::<i16>().map(Result::unwrap).collect()
        }
    }

    #[test]
    fn writes_what_it_hears() {
        let r = rig(2);
        r.send(&[0.0, 1.0, -1.0, 0.5, f32::NAN, 7.0]);
        r.wait(|m| m.frames == 3);
        assert_eq!(r.shared.meter().peak, 1.0);
        assert_eq!(r.finish(), [0, 32767, -32767, 16384, 0, 32767]);
    }

    #[test]
    fn pausing_leaves_a_gap_out() {
        let r = rig(1);
        r.send(&[0.1; 100]);
        r.wait(|m| m.frames == 100);
        r.shared.paused.store(true, Ordering::Relaxed);
        r.send(&[0.9; 100]);
        std::thread::sleep(Duration::from_millis(120));
        r.shared.paused.store(false, Ordering::Relaxed);
        r.send(&[0.2; 50]);
        r.wait(|m| m.frames == 150);
        let got = r.finish();
        assert_eq!((got.len(), got.iter().filter(|s| **s > 20000).count()), (150, 0));
    }

    #[test]
    fn the_file_is_playable_while_still_recording() {
        let r = rig(1);
        r.send(&[0.25; 8000]);
        r.wait(|m| m.frames == 8000);
        std::thread::sleep(Duration::from_millis(100));
        // As if the power had gone out now.
        assert_eq!(hound::WavReader::open(&r.path).unwrap().duration(), 8000);
        assert_eq!(r.finish().len(), 8000);
    }

    #[test]
    fn losing_the_device_keeps_the_recording() {
        let r = rig(1);
        r.send(&[0.5; 300]);
        r.tx.as_ref().unwrap().send(Msg::Lost("unplugged".into())).unwrap();
        r.wait(|m| m.ended == Some(Ended::DeviceLost));
        assert_eq!(r.finish().len(), 300);

        let mut r = rig(1);
        r.send(&[0.5; 10]);
        r.tx = None;
        r.wait(|m| m.ended == Some(Ended::DeviceLost));
        assert_eq!(r.finish().len(), 10);
    }

    #[test]
    fn every_sample_format_maps_to_the_same_scale() {
        fn f<T: cpal::Sample>(s: T) -> f32
        where
            f32: FromSample<T>,
        {
            f32::from_sample_(s)
        }
        assert_eq!((f(i16::MIN), f(0i16), f(128u8), f(32768u16), f(i32::MIN)), (-1.0, 0.0, 0.0, 0.0, -1.0));
        assert!((f(i16::MAX) - 1.0).abs() < 1e-4 && (f(cpal::I24::new(4_194_304).unwrap()) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn never_overwrites_and_checks_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let first = create(&dir.path().join("a"), 1, 8000).unwrap().0;
        let second = create(&dir.path().join("a.wav"), 1, 8000).unwrap().0;
        assert_eq!((first.file_name().unwrap(), second.file_name().unwrap()), ("a.wav".as_ref(), "a (2).wav".as_ref()));
        assert_eq!(create(Path::new("a.wav"), 1, 8000).err().unwrap().param.as_deref(), Some("path"));
        assert_eq!(create(&dir.path().join("missing/a.wav"), 1, 8000).err().unwrap().code, ErrorCode::NotFound);
    }

    #[test]
    fn controls_without_a_recording_say_so() {
        let env = Env::at("unused");
        let ctx = CallCtx::standalone(&env);
        for f in [level as xnz_core::CallFn, stop] {
            assert_eq!(f(&ctx, Value::Null).unwrap_err().code, ErrorCode::NothingToDo);
        }
        assert_eq!(set_paused(true).unwrap_err().code, ErrorCode::NothingToDo);
    }
}
