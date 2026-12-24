//! MP4 files on macOS and Linux (and anywhere GStreamer is installed): the ISO and program
//! recordings and the re-render's inputs, using the platform's own encoder (VideoToolbox on a
//! Mac, VA-API / NVENC / V4L2 where there is hardware, x264 or OpenH264 otherwise).
//!
//! GStreamer runs as a separate `gst-launch-1.0` process fed through a pipe, so SnapEye (AGPL)
//! links none of it, the same arm's-length route the screen recorder takes. Pictures go in as raw
//! BGRA on stdin; the file is on a constant frame grid, so a picture that arrives late is
//! preceded by copies of the one before it, and one that arrives early is dropped.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use studio_core::time::{Fps, Micros};

use studio_core::audio_track::AudioBlock;

use crate::frame::Frame;
use crate::record::{FrameSink, RecordError, SinkFactory};
use crate::rerender::IsoReader;
use crate::sources::SourceError;

/// An H.264 encoder element and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoder {
    pub element: &'static str,
    pub label: &'static str,
    pub hardware: bool,
}

/// Encoders to try, best first, from what is installed. `mac` puts VideoToolbox first. Pure, so
/// every combination is tested on every OS; `GstSinks` probes each in turn on a real machine
/// (an installed plugin does not mean its device works).
pub fn encoder_candidates(has: &dyn Fn(&str) -> bool, hardware: bool, mac: bool) -> Vec<Encoder> {
    let mut list = Vec::new();
    let mut add = |element: &'static str, label: &'static str, hw: bool| {
        if has(element) {
            list.push(Encoder {
                element,
                label,
                hardware: hw,
            });
        }
    };
    if hardware {
        if mac {
            add("vtenc_h264_hw", "H.264 (VideoToolbox hardware)", true);
        }
        add("vah264enc", "H.264 (VA-API)", true);
        add("nvh264enc", "H.264 (NVENC)", true);
    }
    if mac {
        add("vtenc_h264", "H.264 (VideoToolbox)", false);
    }
    add("x264enc", "H.264 (software, x264)", false);
    add("openh264enc", "H.264 (software, OpenH264)", false);
    // No H.264 encoder at all (a minimal Linux install, a Flatpak without its codec extension):
    // VP9 in WebM, which GStreamer's base and good plugins can write.
    if has("webmmux") {
        add("vp9enc", "VP9 (WebM)", false);
    }
    list
}

impl Encoder {
    /// Files made with this encoder are WebM (VP9, with Opus sound), not MP4.
    pub fn is_webm(&self) -> bool {
        self.element == "vp9enc"
    }
}

/// The encoder element with settings for `kbps`: no B-frames, so times only go forward.
pub fn encoder_fragment(e: &Encoder, kbps: u32, fps: u32) -> String {
    match e.element {
        "vp9enc" => format!(
            "vp9enc target-bitrate={} deadline=1 cpu-used=5 end-usage=cbr lag-in-frames=0 keyframe-max-dist={} threads=4",
            kbps * 1000,
            fps * 2
        ),
        "x264enc" => format!(
            "x264enc bitrate={kbps} speed-preset=veryfast tune=zerolatency key-int-max={} bframes=0 ! video/x-h264,profile=main",
            fps * 2
        ),
        "openh264enc" => format!("openh264enc bitrate={}", kbps * 1000),
        "vtenc_h264" | "vtenc_h264_hw" => format!(
            "{} bitrate={kbps} allow-frame-reordering=false realtime=false",
            e.element
        ),
        other => format!("{other} bitrate={kbps}"),
    }
}

/// Bits per second worth spending on a picture of this size and rate (in kbit/s).
pub fn auto_kbps(w: u32, h: u32, fps: u32) -> u32 {
    ((w as u64 * h as u64 * fps as u64) / 10_000).clamp(1_000, 60_000) as u32
}

/// The `gst-launch-1.0` arguments that write BGRA from stdin to an MP4 file.
pub fn write_pipeline(path: &Path, w: u32, h: u32, fps: u32, enc: &Encoder) -> Vec<String> {
    let tail = if enc.is_webm() {
        "webmmux"
    } else {
        "h264parse ! mp4mux"
    };
    let head = format!(
        "fdsrc fd=0 ! rawvideoparse format=bgra width={w} height={h} framerate={fps}/1 ! videoconvert ! {} ! {tail} ! filesink",
        encoder_fragment(enc, auto_kbps(w, h, fps), fps)
    );
    let mut args: Vec<String> = vec!["-e".into(), "-q".into()];
    args.extend(head.split_whitespace().map(String::from));
    // The path is one argument whatever it holds; GStreamer's parser takes the quotes off.
    args.push(format!("location=\"{}\"", path.display()));
    args
}

/// The arguments that decode an MP4 to raw RGBA on stdout.
pub fn read_pipeline(path: &Path) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-q".into(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    // Our own MP4s are H.264: read them with the decoder that never holds pictures back.
    let tail = if path.extension().is_some_and(|e| e == "mp4") && h264_decoder() != "decodebin" {
        format!(
            "! qtdemux name=d d.video_0 ! queue ! h264parse ! {} ! videoconvert ! video/x-raw,format=RGBA ! fdsink fd=1 sync=false",
            h264_decoder()
        )
    } else {
        "! decodebin ! videoconvert ! video/x-raw,format=RGBA ! fdsink fd=1 sync=false".to_string()
    };
    args.extend(tail.split_whitespace().map(String::from));
    args
}

/// The arguments that decode a video, alpha and all, to numbered PNG files in `dir`.
pub fn png_pipeline(path: &Path, dir: &Path) -> Vec<String> {
    let mut args = vec![
        "-q".to_string(),
        "filesrc".into(),
        format!("location=\"{}\"", path.display()),
    ];
    args.extend(
        "! decodebin ! videoconvert ! video/x-raw,format=RGBA ! pngenc ! multifilesink"
            .split_whitespace()
            .map(String::from),
    );
    args.push(format!("location=\"{}\"", dir.join("f%05d.png").display()));
    args
}

/// The longest a one-shot GStreamer process (a decode, a mux) may run before it is killed. Every
/// legitimate one here takes seconds; a hang must become an error, not a stuck run.
const RUN_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

/// Decode a video with alpha to `dir/f00000.png`, `f00001.png`, ...
pub fn decode_to_pngs(path: &Path, dir: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} does not exist", path.display()));
    }
    let out = crate::gst_guard::run_bounded(
        Command::new("gst-launch-1.0").args(png_pipeline(path, dir)),
        RUN_LIMIT,
    )
    .map_err(|e| format!("could not run GStreamer: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "GStreamer could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Decode a file's audio track to interleaved 32-bit float at `rate` and `channels`; `None` when
/// the file has no audio track.
pub fn decode_audio(path: &Path, rate: u32, channels: u8) -> Option<Vec<f32>> {
    let mut args = vec!["-q".to_string(), "filesrc".into()];
    args.push(format!("location=\"{}\"", path.display()));
    let demux = if path.extension().is_some_and(|e| e == "webm") {
        "matroskademux"
    } else {
        "qtdemux"
    };
    args.extend(
        format!(
            "! {demux} name=d d.audio_0 ! decodebin ! audioconvert ! audioresample ! audio/x-raw,format=F32LE,layout=interleaved,rate={rate},channels={channels} ! fdsink fd=1 sync=false"
        )
        .split_whitespace()
        .map(String::from),
    );
    let out =
        crate::gst_guard::run_bounded(Command::new("gst-launch-1.0").args(args), RUN_LIMIT).ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    Some(
        out.stdout
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
    )
}

/// The decoder part of a pipeline that reads H.264 we wrote ourselves. Where libav is installed
/// it is `avdec_h264` on one thread: with its default frame threads (or VideoToolbox) the decoder
/// sits on the last pictures at the end of the stream and, on a busy machine, now and then
/// does not give them up before the pipeline ends. One thread has nothing to flush, so every
/// picture arrives, every time. Without libav it is `decodebin`.
pub fn h264_decoder() -> &'static str {
    static D: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        if has_element("avdec_h264") {
            "avdec_h264 max-threads=1"
        } else {
            "decodebin"
        }
    })
}

/// How many pictures an MP4 or WebM file written by us holds, from its sample table (`stsz`), or
/// `None` when it cannot be read that way (a WebM, an unusual file).
pub fn mp4_sample_count(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // The movie box is written at the end of the file.
    let tail = len.min(8 << 20);
    f.seek(SeekFrom::Start(len - tail)).ok()?;
    let mut buf = Vec::with_capacity(tail as usize);
    f.take(tail).read_to_end(&mut buf).ok()?;
    // The video track's table comes first in files we write (the sound is muxed in as a second
    // track); `stsz`: type, version and flags, sample size, sample count.
    let at = buf.windows(4).position(|w| w == b"stsz")?;
    let count = buf.get(at + 12..at + 16)?;
    Some(u64::from(u32::from_be_bytes(count.try_into().ok()?)))
}

/// Is a GStreamer element installed?
pub fn has_element(name: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().expect("element cache").get(name) {
        return *v;
    }
    // Asking GStreamer takes a few tens of milliseconds a time; the answer does not change while
    // the program runs.
    let found = Command::new("gst-inspect-1.0")
        .args(["--exists", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    cache
        .lock()
        .expect("element cache")
        .insert(name.into(), found);
    found
}

/// True when `gst-launch-1.0` can be run at all.
pub fn available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        Command::new("gst-launch-1.0")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

fn encoder_works(e: &Encoder) -> bool {
    let frag = encoder_fragment(e, 1000, 25);
    let line = format!(
        "videotestsrc num-buffers=5 ! video/x-raw,width=128,height=96,framerate=25/1 ! videoconvert ! {frag} ! fakesink"
    );
    Command::new("gst-launch-1.0")
        .args(["-q"])
        .args(line.split_whitespace())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The first encoder that really runs here. Each candidate is tried at the same time (a try is a
/// quarter second of starting a pipeline), the best working one wins, and the answer is kept for
/// the rest of the run.
pub fn pick_encoder(hardware: bool) -> Option<Encoder> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<[Option<Option<Encoder>>; 2]>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let slot = usize::from(hardware);
    if let Some(found) = &cache.lock().expect("encoder cache")[slot] {
        return found.clone();
    }
    let candidates = encoder_candidates(&has_element, hardware, cfg!(target_os = "macos"));
    let tries: Vec<_> = candidates
        .iter()
        .cloned()
        .map(|e| std::thread::spawn(move || encoder_works(&e)))
        .collect();
    let works: Vec<bool> = tries
        .into_iter()
        .map(|t| t.join().unwrap_or(false))
        .collect();
    let found = candidates
        .into_iter()
        .zip(works)
        .find_map(|(e, ok)| ok.then_some(e));
    cache.lock().expect("encoder cache")[slot] = Some(found.clone());
    found
}

/// Do the slow looking-around now, on a thread, so a later Record press does not: which encoders
/// work here and whether AAC is available. Call when Studio opens, or when Record is armed.
pub fn prewarm() -> std::thread::JoinHandle<()> {
    std::thread::spawn(|| {
        if available() {
            let _ = pick_encoder(true);
            let _ = pick_encoder(false);
            let _ = pick_aac(&has_element);
        }
    })
}

/// MP4 files through the platform's encoder.
pub struct GstSinks {
    encoder: Encoder,
    /// The AAC encoder element, when one is installed (without it files are video only).
    aac: Option<&'static str>,
}

/// AAC encoders to try, best first.
pub const AAC_ENCODERS: [&str; 4] = ["avenc_aac", "fdkaacenc", "faac", "voaacenc"];

/// The first installed AAC encoder among `candidates`.
pub fn pick_aac(has: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    AAC_ENCODERS.into_iter().find(|e| has(e))
}

/// The arguments that mux a finished video-only WebM and raw float PCM into one WebM with Opus,
/// copying the video as it is. (Opus carries its own start offset in the file, so unlike AAC no
/// sound is trimmed before encoding.)
pub fn mux_webm_pipeline(
    video: &Path,
    pcm: &Path,
    rate: u32,
    channels: u8,
    out: &Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec!["-e".into(), "-q".into()];
    a.extend(["webmmux", "name=mux", "!", "filesink"].map(String::from));
    a.push(format!("location=\"{}\"", out.display()));
    a.extend(["filesrc"].map(String::from));
    a.push(format!("location=\"{}\"", video.display()));
    a.extend(
        "! matroskademux name=d d.video_0 ! queue ! mux."
            .split_whitespace()
            .map(String::from),
    );
    a.push("filesrc".into());
    a.push(format!("location=\"{}\"", pcm.display()));
    a.extend(
        format!(
            "! rawaudioparse format=pcm pcm-format=f32le sample-rate={rate} num-channels={channels} ! audioconvert ! audioresample ! opusenc bitrate=128000 ! queue ! mux."
        )
        .split_whitespace()
        .map(String::from),
    );
    a
}

/// The arguments that mux a finished video-only MP4 and raw float PCM into one MP4 with AAC,
/// copying the video as it is.
pub fn mux_pipeline(
    video: &Path,
    pcm: &Path,
    rate: u32,
    channels: u8,
    aac: &str,
    out: &Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec!["-e".into(), "-q".into()];
    a.extend(["mp4mux", "name=mux", "!", "filesink"].map(String::from));
    a.push(format!("location=\"{}\"", out.display()));
    a.extend(["filesrc"].map(String::from));
    a.push(format!("location=\"{}\"", video.display()));
    a.extend(
        "! qtdemux name=d d.video_0 ! h264parse ! queue ! mux."
            .split_whitespace()
            .map(String::from),
    );
    a.push("filesrc".into());
    a.push(format!("location=\"{}\"", pcm.display()));
    a.extend(
        format!(
            "! rawaudioparse format=pcm pcm-format=f32le sample-rate={rate} num-channels={channels} ! audioconvert ! audioresample ! {aac} bitrate=128000 ! aacparse ! queue ! mux."
        )
        .split_whitespace()
        .map(String::from),
    );
    a
}

impl GstSinks {
    /// `None` when GStreamer or an H.264 encoder is not installed.
    pub fn new(hardware: bool) -> Option<Self> {
        if !available() {
            return None;
        }
        let encoder = pick_encoder(hardware)?;
        // WebM files carry Opus; an MP4 carries AAC when an encoder for it is installed.
        let aac = if encoder.is_webm() {
            has_element("opusenc").then_some("opusenc")
        } else {
            pick_aac(&has_element)
        };
        Some(GstSinks { encoder, aac })
    }

    pub fn encoder(&self) -> &Encoder {
        &self.encoder
    }

    /// Force the WebM writer (VP9 and Opus), as on a machine with no H.264 encoder. `None` when
    /// GStreamer cannot write it.
    pub fn webm() -> Option<Self> {
        if !available() || !has_element("webmmux") || !has_element("vp9enc") {
            return None;
        }
        let encoder = Encoder {
            element: "vp9enc",
            label: "VP9 (WebM)",
            hardware: false,
        };
        encoder_works(&encoder).then(|| GstSinks {
            encoder,
            aac: has_element("opusenc").then_some("opusenc"),
        })
    }
}

impl SinkFactory for GstSinks {
    fn extension(&self) -> &'static str {
        if self.encoder.is_webm() {
            "webm"
        } else {
            "mp4"
        }
    }

    fn note(&self) -> Option<String> {
        self.encoder.is_webm().then(|| {
            "Saved as WebM (VP9) because no H.264 encoder is installed. Install x264 or OpenH264 for MP4 files"
                .to_string()
        })
    }

    fn create(
        &mut self,
        path: &Path,
        width: u32,
        height: u32,
        fps: Fps,
    ) -> Result<Box<dyn FrameSink>, RecordError> {
        let (ew, eh) = (width & !1, height & !1);
        let args = write_pipeline(path, ew, eh, fps.nominal(), &self.encoder);
        let mut child = Command::new("gst-launch-1.0")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| RecordError::Sink(format!("could not start GStreamer: {e}")))?;
        let mut stdin = child.stdin.take().expect("piped");
        // A thread owns the pipe, so the engine's tick never waits for GStreamer to start up (a
        // new pipeline takes a quarter of a second before it reads its first picture) or for an
        // encoder that is briefly behind. The queue is bounded: a long way behind makes the
        // engine wait rather than fill memory with pictures.
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(24);
        // Test hook: pretend the pipeline takes this long to start reading.
        let startup = std::env::var("STUDIO_TEST_GST_START_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        let writer = std::thread::spawn(move || -> Result<(), String> {
            if let Some(ms) = startup {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            for b in rx {
                stdin.write_all(&b).map_err(|e| e.to_string())?;
            }
            Ok(())
        });
        Ok(Box::new(GstSink {
            child,
            tx: Some(tx),
            writer: Some(writer),
            width,
            ew: ew as usize,
            eh: eh as usize,
            fps,
            next: 0,
            last: None,
            path: path.to_path_buf(),
            aac: self.aac,
            webm: self.encoder.is_webm(),
            spares: if loses_tail_at_eos(&self.encoder) {
                EOS_SPARES
            } else {
                0
            },
            audio: None,
            audio_skip: 0,
            audio_hold: Vec::new(),
            audio_written: 0,
        }))
    }
}

struct GstSink {
    child: Child,
    tx: Option<std::sync::mpsc::SyncSender<Vec<u8>>>,
    writer: Option<std::thread::JoinHandle<Result<(), String>>>,
    /// The width pictures arrive with (the file is that rounded down to even).
    width: u32,
    ew: usize,
    eh: usize,
    fps: Fps,
    /// The next grid slot to fill.
    next: u64,
    last: Option<Vec<u8>>,
    path: PathBuf,
    aac: Option<&'static str>,
    /// A WebM file (VP9 and Opus): no AAC delay to trim.
    webm: bool,
    /// Copies of the last picture sent behind it, so the encoder's end-of-stream loss falls on
    /// them (see `EOS_SPARES`); the file is cut back to the real length afterwards.
    spares: usize,
    /// The raw PCM written so far: (file, writer, rate, channels).
    audio: Option<(PathBuf, std::io::BufWriter<std::fs::File>, u32, u8)>,
    /// Bytes of the sound's start still to throw away (the encoder's delay, see `AAC_DELAY`).
    audio_skip: usize,
    /// The last stretch of sound, held back so the file can end 1024 frames early.
    audio_hold: Vec<u8>,
    /// Bytes of sound written to the file.
    audio_written: u64,
}

/// VideoToolbox's encoder element (GStreamer's `vtenc`) can lose the pictures still in its output
/// queue when the stream ends: its drain pauses the output thread before that thread has taken
/// the last picture off the queue, and a machine under load makes that happen (seen on GStreamer
/// 1.28.9 as one picture in a few hundred files). Nothing in the pipeline can stop it, so the
/// pictures lost are made to be extra ones: this many copies of the last picture follow it, the
/// loss falls on them, and the file is cut back to the pictures that were really recorded.
pub const EOS_SPARES: usize = 6;

/// Does this encoder lose the end of the stream (see `EOS_SPARES`)?
pub fn loses_tail_at_eos(e: &Encoder) -> bool {
    e.element.starts_with("vtenc")
}

/// The arguments that copy the first `count` pictures of an MP4 into a new one, without
/// re-encoding.
pub fn trim_pipeline(from: &Path, to: &Path, count: u64) -> Vec<String> {
    let mut a: Vec<String> = vec!["-e".into(), "-q".into(), "filesrc".into()];
    a.push(format!("location=\"{}\"", from.display()));
    a.extend(
        // `identity` ends the stream in place of the picture it is counting to, so it counts one
        // past the last picture to keep.
        format!(
            "! qtdemux ! h264parse ! identity eos-after={} ! mp4mux ! filesink",
            count + 1
        )
            .split_whitespace()
            .map(String::from),
    );
    a.push(format!("location=\"{}\"", to.display()));
    a
}

/// Cut an MP4 back to its first `count` pictures when it holds more (the spare pictures that
/// outlived the encoder's loss at the end of the stream). A file with fewer is left alone: the
/// caller reports it.
fn trim_to(path: &Path, count: u64) -> Result<(), RecordError> {
    let Some(held) = mp4_sample_count(path) else {
        return Ok(());
    };
    if held <= count {
        return Ok(());
    }
    let cut = path.with_extension("trim.mp4");
    let out = crate::gst_guard::run_bounded(
        Command::new("gst-launch-1.0").args(trim_pipeline(path, &cut, count)),
        RUN_LIMIT,
    )
    .map_err(|e| RecordError::Sink(format!("could not run GStreamer: {e}")))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&cut);
        return Err(RecordError::Sink(format!(
            "the spare pictures could not be cut from {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    std::fs::rename(&cut, path)
        .map_err(|e| RecordError::Io(path.display().to_string(), e.to_string()))?;
    Ok(())
}

/// An AAC encoder delays the sound by one 1024-frame block and pads the end by about as much, so a
/// file's audio would start about 21 ms late and run about 43 ms long. The writer drops the first
/// 1024 frames before encoding (the delay then puts the rest back where it belongs) and keeps the
/// last 1024 frames out (the padding then brings the length back to within a packet of the true
/// one; the recorder tops the sound up to the exact length first, so nothing real is lost).
pub const AAC_DELAY: usize = 1024;

impl GstSink {
    fn put(&mut self, bgra: &[u8]) -> Result<(), RecordError> {
        let Some(tx) = self.tx.as_ref() else {
            return Err(RecordError::Sink("the file is already finished".into()));
        };
        // A full queue means the encoder is behind: wait, but not for ever (an encoder that has
        // stopped reading is killed after a minute without a picture taken).
        let mut item = bgra.to_vec();
        let waited = std::time::Instant::now();
        loop {
            match tx.try_send(item) {
                Ok(()) => break,
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                    return Err(RecordError::Sink(format!(
                        "GStreamer stopped taking pictures for {}",
                        self.path.display()
                    )));
                }
                Err(std::sync::mpsc::TrySendError::Full(back)) => {
                    item = back;
                    if waited.elapsed() > std::time::Duration::from_secs(60) {
                        crate::gst_guard::kill(self.child.id());
                        return Err(RecordError::Sink(format!(
                            "GStreamer stopped taking pictures for {} (no picture taken for 60 s)",
                            self.path.display()
                        )));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        }
        self.next += 1;
        Ok(())
    }
}

impl FrameSink for GstSink {
    fn write(&mut self, f: &Frame) -> Result<(), RecordError> {
        let w = f.width as usize;
        if w < self.ew || (f.height as usize) < self.eh || f.width != self.width {
            return Err(RecordError::Sink("picture is smaller than the file".into()));
        }
        let mut out = Vec::with_capacity(self.ew * self.eh * 4);
        for y in 0..self.eh {
            let row = &f.rgba[y * w * 4..y * w * 4 + self.ew * 4];
            for p in row.as_chunks::<4>().0 {
                out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
        let slot = self.fps.frame_at(f.pts);
        if slot < self.next {
            return Ok(()); // another picture already holds this slot
        }
        // Fill any gap with the picture before (or this one, at the very start).
        let filler = self.last.take().unwrap_or_else(|| out.clone());
        while self.next < slot {
            self.put(&filler)?;
        }
        self.put(&out)?;
        self.last = Some(out);
        Ok(())
    }

    fn write_audio(&mut self, b: &AudioBlock) -> Result<(), RecordError> {
        if self.aac.is_none() {
            return Ok(());
        }
        if self.audio.is_none() {
            let p = self.path.with_extension("audio.raw");
            let f = std::fs::File::create(&p)
                .map_err(|e| RecordError::Io(p.display().to_string(), e.to_string()))?;
            self.audio = Some((p, std::io::BufWriter::new(f), b.rate, b.channels));
            self.audio_skip = if self.webm {
                0
            } else {
                AAC_DELAY * usize::from(b.channels) * 4
            };
        }
        let (p, w, rate, ch) = self.audio.as_mut().expect("just made");
        if (*rate, *ch) != (b.rate, b.channels) {
            return Err(RecordError::Sink(
                "the audio format changed mid-file".into(),
            ));
        }
        let hold = if self.webm {
            0
        } else {
            AAC_DELAY * usize::from(*ch) * 4
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(b.samples.len() * 4);
        for s in &b.samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let cut = self.audio_skip.min(bytes.len());
        self.audio_skip -= cut;
        self.audio_hold.extend_from_slice(&bytes[cut..]);
        if self.audio_hold.len() > hold {
            let out = self.audio_hold.len() - hold;
            w.write_all(&self.audio_hold[..out])
                .map_err(|e| RecordError::Io(p.display().to_string(), e.to_string()))?;
            self.audio_written += out as u64;
            self.audio_hold.drain(..out);
        }
        Ok(())
    }

    fn carries_audio(&self) -> bool {
        self.aac.is_some()
    }

    fn finish(mut self: Box<Self>) -> Result<u64, RecordError> {
        if self.spares > 0 {
            if let (Some(tx), Some(last)) = (self.tx.as_ref(), self.last.as_ref()) {
                for _ in 0..self.spares {
                    // The writer thread drains the queue; a closed one is reported by the join.
                    if tx.send(last.clone()).is_err() {
                        break;
                    }
                }
            }
        }
        drop(self.tx.take()); // end of input: the writer thread drains, then GStreamer ends the file
                              // A pipeline that never ends the file is killed rather than waited for for ever.
        let _dog = crate::gst_guard::Watchdog::arm(self.child.id(), RUN_LIMIT);
        let wrote = self
            .writer
            .take()
            .map(|w| {
                w.join()
                    .unwrap_or_else(|_| Err("the writer thread stopped".into()))
            })
            .unwrap_or(Ok(()));
        let mut err = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let status = self
            .child
            .wait()
            .map_err(|e| RecordError::Sink(format!("GStreamer did not finish: {e}")))?;
        let spared = self.spares > 0 && self.last.is_some();
        if !status.success() {
            return Err(RecordError::Sink(format!(
                "GStreamer failed on {} ({status}): {}",
                self.path.display(),
                err.trim()
            )));
        }
        if let Err(e) = wrote {
            return Err(RecordError::Sink(format!(
                "GStreamer stopped taking pictures for {}: {e}",
                self.path.display()
            )));
        }
        if spared && !self.webm {
            trim_to(&self.path, self.next)?;
        }
        if let (Some((raw, mut w, rate, ch)), Some(aac)) = (self.audio.take(), self.aac) {
            w.flush()
                .map_err(|e| RecordError::Io(raw.display().to_string(), e.to_string()))?;
            drop(w);
            if self.audio_written == 0 {
                // Less sound than the encoder's own delay: there is nothing worth muxing.
                let _ = std::fs::remove_file(&raw);
                return Ok(self.next);
            }
            let video =
                self.path
                    .with_extension(if self.webm { "video.webm" } else { "video.mp4" });
            std::fs::rename(&self.path, &video)
                .map_err(|e| RecordError::Io(self.path.display().to_string(), e.to_string()))?;
            let args = if self.webm {
                mux_webm_pipeline(&video, &raw, rate, ch, &self.path)
            } else {
                mux_pipeline(&video, &raw, rate, ch, aac, &self.path)
            };
            let out =
                crate::gst_guard::run_bounded(Command::new("gst-launch-1.0").args(args), RUN_LIMIT)
                    .map_err(|e| RecordError::Sink(format!("could not run GStreamer: {e}")))?;
            let _ = std::fs::remove_file(&raw);
            if !out.status.success() {
                // Keep the picture-only file rather than lose the take.
                let _ = std::fs::rename(&video, &self.path);
                return Err(RecordError::Sink(format!(
                    "the audio could not be added to {}: {}",
                    self.path.display(),
                    String::from_utf8_lossy(&out.stderr).trim()
                )));
            }
            let _ = std::fs::remove_file(&video);
        }
        // GStreamer very occasionally loses the last picture or two at the end of a file when the
        // machine is starved. Say so rather than hand back a file that is shorter than reported.
        if !self.webm {
            if let Some(held) = mp4_sample_count(&self.path) {
                if held < self.next {
                    return Err(RecordError::Sink(format!(
                        "the encoder lost the last {} of {} pictures at the end of {}",
                        self.next - held,
                        self.next,
                        self.path.display()
                    )));
                }
            }
        }
        Ok(self.next)
    }
}

/// An MP4 written by `GstSinks` as a re-render input: decodes in order, rewinds by starting over.
pub struct GstIso {
    path: PathBuf,
    width: u32,
    height: u32,
    fps: Fps,
    child: Option<Child>,
    next: u64,
    current: Option<Frame>,
    ahead: Option<Frame>,
    done: bool,
}

impl GstIso {
    /// `width` and `height` are those the file was recorded with (they are rounded down to even,
    /// as the writer does); `fps` is the recording's.
    pub fn open(path: &Path, width: u32, height: u32, fps: Fps) -> Result<Self, SourceError> {
        if !path.exists() {
            return Err(SourceError::Open(format!(
                "{} does not exist",
                path.display()
            )));
        }
        let mut s = GstIso {
            path: path.to_path_buf(),
            width: width & !1,
            height: height & !1,
            fps,
            child: None,
            next: 0,
            current: None,
            ahead: None,
            done: false,
        };
        s.start()?;
        Ok(s)
    }

    fn start(&mut self) -> Result<(), SourceError> {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            crate::gst_guard::untrack(c.id());
        }
        let mut cmd = Command::new("gst-launch-1.0");
        cmd.args(read_pipeline(&self.path))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        crate::gst_guard::prepare(&mut cmd);
        let child = cmd
            .spawn()
            .map_err(|e| SourceError::Open(format!("could not start GStreamer: {e}")))?;
        crate::gst_guard::track(child.id());
        self.child = Some(child);
        self.next = 0;
        Ok(())
    }

    fn pull(&mut self) -> Option<Frame> {
        let child = self.child.as_mut()?;
        let out = child.stdout.as_mut()?;
        let mut buf = vec![0u8; self.width as usize * self.height as usize * 4];
        out.read_exact(&mut buf).ok()?;
        let pts = self.fps.time_of(self.next);
        self.next += 1;
        Some(Frame::new(self.width, self.height, buf, pts))
    }
}

impl Drop for GstIso {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            crate::gst_guard::untrack(c.id());
        }
    }
}

impl IsoReader for GstIso {
    fn frame_at(&mut self, t: Micros) -> Option<Frame> {
        if self.current.as_ref().is_some_and(|c| c.pts > t) {
            self.start().ok()?;
            self.current = None;
            self.ahead = None;
            self.done = false;
        }
        loop {
            if self.ahead.is_none() && !self.done {
                self.ahead = self.pull();
                self.done = self.ahead.is_none();
            }
            match self.ahead.take() {
                Some(f) if f.pts <= t => self.current = Some(f),
                Some(f) => {
                    self.ahead = Some(f);
                    break;
                }
                None => break,
            }
        }
        if self.current.is_none() {
            self.current = self.ahead.clone();
        }
        self.current.clone()
    }
}

// ---- the delay buffer's H.264 segments --------------------------------------------------------

use crate::delay::{DelayError, SegmentCodec};

/// Compresses a run of program pictures as one H.264 stream (hardware where there is a device,
/// software otherwise) and decodes it back. A header holds the size and each picture's stamp;
/// the stream itself is Annex-B. Lossy, opaque pictures only (the program has no alpha).
pub struct H264SegmentCodec {
    encoder: Encoder,
    fps: u32,
}

impl H264SegmentCodec {
    pub fn new(encoder: Encoder, fps: u32) -> Self {
        H264SegmentCodec { encoder, fps }
    }
}

fn run_filter(args: &[String], input: Vec<u8>) -> Result<Vec<u8>, DelayError> {
    let mut child = Command::new("gst-launch-1.0")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| DelayError::Codec(format!("could not start GStreamer: {e}")))?;
    let _dog = crate::gst_guard::Watchdog::arm(child.id(), RUN_LIMIT);
    let mut stdin = child.stdin.take().expect("piped");
    // Feed on another thread so a full output pipe cannot stall the input.
    let feeder = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let mut out = Vec::new();
    let mut err = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_end(&mut out);
    }
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    let _ = feeder.join();
    let status = child
        .wait()
        .map_err(|e| DelayError::Codec(format!("GStreamer did not finish: {e}")))?;
    if status.success() {
        Ok(out)
    } else {
        Err(DelayError::Codec(format!(
            "GStreamer failed ({status}): {}",
            err.trim()
        )))
    }
}

impl SegmentCodec for H264SegmentCodec {
    fn name(&self) -> &str {
        self.encoder.label
    }

    fn encode(&mut self, frames: &[Frame]) -> Result<Vec<u8>, DelayError> {
        let first = frames
            .first()
            .ok_or_else(|| DelayError::Codec("an empty segment".into()))?;
        let (w, h) = (first.width & !1, first.height & !1);
        let mut raw = Vec::with_capacity(frames.len() * w as usize * h as usize * 4);
        for f in frames {
            if f.width < w || f.height < h {
                return Err(DelayError::Codec(
                    "pictures change size inside a segment".into(),
                ));
            }
            for y in 0..h as usize {
                let row =
                    &f.rgba[y * f.width as usize * 4..y * f.width as usize * 4 + w as usize * 4];
                for p in row.as_chunks::<4>().0 {
                    raw.extend_from_slice(&[p[2], p[1], p[0], 255]);
                }
            }
        }
        // Two spare copies of the last picture go in after the real ones: when the pipeline loses
        // pictures at the end of the stream (it now and then does on a starved machine) it is
        // these that go, and the segment still decodes to all its real pictures.
        let size = w as usize * h as usize * 4;
        if raw.len() >= size {
            let last = raw[raw.len() - size..].to_vec();
            raw.extend_from_slice(&last);
            raw.extend_from_slice(&last);
        }
        let line = format!(
            "fdsrc fd=0 ! rawvideoparse format=bgra width={w} height={h} framerate={}/1 ! videoconvert ! {} ! h264parse ! video/x-h264,stream-format=byte-stream ! fdsink fd=1 sync=false",
            self.fps,
            encoder_fragment(&self.encoder, auto_kbps(w, h, self.fps), self.fps)
        );
        let mut args = vec!["-q".to_string()];
        args.extend(line.split_whitespace().map(String::from));
        let stream = run_filter(&args, raw)?;
        let mut v = Vec::with_capacity(stream.len() + 16 + frames.len() * 8);
        v.extend_from_slice(&w.to_le_bytes());
        v.extend_from_slice(&h.to_le_bytes());
        v.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        for f in frames {
            v.extend_from_slice(&f.pts.to_le_bytes());
        }
        v.extend_from_slice(&stream);
        Ok(v)
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<Frame>, DelayError> {
        let bad = || DelayError::Codec("a damaged segment".into());
        let u32_at = |at: usize| -> Result<u32, DelayError> {
            Ok(u32::from_le_bytes(
                data.get(at..at + 4)
                    .ok_or_else(bad)?
                    .try_into()
                    .map_err(|_| bad())?,
            ))
        };
        let (w, h, n) = (u32_at(0)?, u32_at(4)?, u32_at(8)? as usize);
        let mut at = 12;
        let mut pts = Vec::with_capacity(n);
        for _ in 0..n {
            let b = data.get(at..at + 8).ok_or_else(bad)?;
            pts.push(u64::from_le_bytes(b.try_into().map_err(|_| bad())?));
            at += 8;
        }
        let args: Vec<String> = format!(
            "-q fdsrc fd=0 ! h264parse ! {} ! videoconvert ! video/x-raw,format=RGBA ! fdsink fd=1 sync=false",
            h264_decoder()
        )
        .split_whitespace()
        .map(String::from)
        .collect();
        let size = w as usize * h as usize * 4;
        // The decoder now and then drops the very last picture at end of stream: decode again,
        // and if it still comes up one short, hold the last picture for the missing time.
        let mut raw = run_filter(&args, data[at..].to_vec())?;
        if raw.len() < size * n {
            raw = run_filter(&args, data[at..].to_vec())?;
        }
        // (The stream carries spare copies of the last picture; only the real ones are kept.)
        if raw.len() > size * n {
            raw.truncate(size * n);
        }
        if raw.len() + size == size * n && raw.len() >= size {
            let last = raw[raw.len() - size..].to_vec();
            raw.extend_from_slice(&last);
        }
        if raw.len() != size * n {
            return Err(DelayError::Codec(format!(
                "decoded {} pictures, expected {n}",
                raw.len() / size.max(1)
            )));
        }
        Ok(raw
            .chunks_exact(size)
            .zip(pts)
            .map(|(px, t)| {
                let mut rgba = px.to_vec();
                for p in rgba.as_chunks_mut::<4>().0 {
                    p[3] = 255;
                }
                Frame::new(w, h, rgba, t)
            })
            .collect())
    }
}

/// What the machine can do for the delay buffer's segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DelayCodecChoice {
    /// A hardware H.264 encoder: the program held for 30 s costs a few megabytes.
    HardwareH264(Encoder),
    /// A software H.264 encoder: smaller than the lossless codec, at a CPU cost.
    SoftwareH264(Encoder),
    /// The lossless delta + run-length codec: no dependencies, large (a 1080p frame is kept near
    /// raw size when the picture moves), so the budget shortens the delay sooner.
    DeltaRle,
}

/// Pick the codec from the encoders that really work here (`working`, best first). Software
/// H.264 is used only when allowed (`allow_software`, because it takes CPU from the encode of
/// the stream) and the pictures are small enough for it to keep up (`pixels_per_second`).
pub fn choose_delay_codec(
    working: &[Encoder],
    allow_software: bool,
    pixels_per_second: u64,
) -> DelayCodecChoice {
    if let Some(e) = working.iter().find(|e| e.hardware) {
        return DelayCodecChoice::HardwareH264(e.clone());
    }
    // Software x264 at veryfast keeps up with about 1080p30 on one modern core.
    if allow_software && pixels_per_second <= 1920 * 1080 * 30 {
        if let Some(e) = working.iter().find(|e| !e.hardware) {
            return DelayCodecChoice::SoftwareH264(e.clone());
        }
    }
    DelayCodecChoice::DeltaRle
}

/// The codec to use now, probing this machine.
pub fn delay_codec(
    allow_software: bool,
    width: u32,
    height: u32,
    fps: u32,
) -> (DelayCodecChoice, Box<dyn SegmentCodec>) {
    let working: Vec<Encoder> = if available() {
        encoder_candidates(&has_element, true, cfg!(target_os = "macos"))
            .into_iter()
            .filter(encoder_works)
            .collect()
    } else {
        Vec::new()
    };
    let choice = choose_delay_codec(
        &working,
        allow_software,
        u64::from(width) * u64::from(height) * u64::from(fps),
    );
    let codec: Box<dyn SegmentCodec> = match &choice {
        DelayCodecChoice::HardwareH264(e) | DelayCodecChoice::SoftwareH264(e) => {
            Box::new(H264SegmentCodec::new(e.clone(), fps))
        }
        DelayCodecChoice::DeltaRle => Box::new(crate::delay::DeltaRleCodec),
    };
    (choice, codec)
}
