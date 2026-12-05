//! The replay buffer on Windows: the screen is captured and encoded all the time into short
//! pieces of H.264 kept in memory (each in its own tiny MP4, starting on a key frame), and the
//! sound is kept as raw PCM. Saving joins the newest pieces into one MP4 without re-encoding the
//! picture, and encodes the sound once, so the join has no seam.
//!
//! The logic of what to keep and how to cut it lives in `snapeye_core::replay` (and is unit
//! tested there). This file is the part that talks to Media Foundation.

use super::{
    audio,
    record::{
        add_audio_streams, be, choose_encoder, create_protected_device, create_writer,
        effective_fps, open_audio, plan_tracks, recorded_size, resolve, run_paced,
        with_media_foundation, write_frame, AudioSetup, CaptureRig, Pace, PriorityGuard, Setup,
        Shared, Target, Writer, WriterSpec,
    },
};
use snapeye_core::{
    recording::{auto_bitrate_kbps, RecordOptions},
    replay::{self, mix_pcm16, PcmTrack, ReplayBuffer, ReplaySummary, Segment, SegmentRing},
    CaptureTarget, Error, HdrHandling, Result,
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Media::MediaFoundation::{
            IMFSample, IMFSinkWriter, IMFSourceReader, MFCreateAttributes,
            MFCreateMFByteStreamOnStream, MFCreateMemoryBuffer, MFCreateSample,
            MFCreateSinkWriterFromURL, MFCreateSourceReaderFromByteStream,
            MFSampleExtension_DecodeTimestamp, MF_SINK_WRITER_DISABLE_THROTTLING,
            MF_SOURCE_READERF_ENDOFSTREAM,
        },
        System::Com::{CoInitializeEx, COINIT_MULTITHREADED},
        UI::Shell::SHCreateMemStream,
    },
};

/// `MF_SOURCE_READER_ALL_STREAMS`
const ALL_STREAMS: u32 = 0xFFFF_FFFE;

/// A request to cut the buffer now and hand back what it holds.
struct Flush {
    seconds: u32,
    reply: mpsc::Sender<std::result::Result<Snapshot, String>>,
    /// Give up waiting for the sound to catch up with the picture at this time.
    deadline: Instant,
}

/// Everything needed to write a file, copied out of the buffer.
struct Snapshot {
    pieces: Vec<Piece>,
    /// Length of the picture, in 100 ns ticks.
    duration: i64,
    /// Sound for each track, covering exactly `duration`.
    pcm: Vec<Vec<u8>>,
    track_names: Vec<String>,
    width: u32,
    height: u32,
    fps: u32,
    notes: Vec<String>,
}

struct Piece {
    /// Where the piece starts within the saved file, in 100 ns ticks.
    offset: i64,
    duration: i64,
    data: Arc<Vec<u8>>,
}

/// What the recording thread and the saving caller share.
struct State {
    ring: Mutex<SegmentRing<Arc<Vec<u8>>>>,
    pcm: Mutex<Vec<PcmTrack>>,
    track_names: Mutex<Vec<String>>,
    /// Pieces being finished on other threads.
    finalizing: AtomicUsize,
    /// Things that went wrong or were worked around, for the save's summary.
    notes: Mutex<Vec<String>>,
    size: Mutex<(u32, u32, u32)>,
}

impl State {
    fn note(&self, text: String) {
        if let Ok(mut n) = self.notes.lock() {
            n.push(text);
        }
    }
}

pub struct WinReplay {
    stop: Arc<AtomicBool>,
    requests: mpsc::Sender<Flush>,
    state: Arc<State>,
    seconds: u32,
    thread: Option<JoinHandle<Result<()>>>,
    _priority: Option<PriorityGuard>,
}

impl Drop for WinReplay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl ReplayBuffer for WinReplay {
    fn save(&self, path: &Path, seconds: Option<u32>) -> Result<ReplaySummary> {
        let seconds = replay::clamp_seconds(seconds.unwrap_or(self.seconds)).min(self.seconds);
        let (tx, rx) = mpsc::channel();
        self.requests
            .send(Flush {
                seconds,
                reply: tx,
                deadline: Instant::now() + Duration::from_secs(3),
            })
            .map_err(|_| Error::Backend("the replay buffer has stopped".into()))?;
        let snap = rx
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| Error::Backend("the replay buffer did not answer in time".into()))?
            .map_err(Error::Backend)?;
        with_media_foundation(|| write_file(&snap, path))
    }

    fn buffered(&self) -> Duration {
        self.state
            .ring
            .lock()
            .map_or(Duration::ZERO, |r| r.buffered())
    }

    fn stop(self: Box<Self>) {}
}

pub fn start(
    target: &CaptureTarget,
    options: &RecordOptions,
    seconds: u32,
    hdr: HdrHandling,
) -> Result<Box<dyn ReplayBuffer>> {
    options.validate()?;
    let seconds = replay::clamp_seconds(seconds);
    let setup = resolve(target)?;
    let (w, h) = recorded_size(&setup)?;
    let priority = options.game_mode.then(PriorityGuard::below_normal);
    let state = Arc::new(State {
        ring: Mutex::new(SegmentRing::new(seconds, replay::MAX_BUFFER_BYTES)),
        pcm: Mutex::new(Vec::new()),
        track_names: Mutex::new(Vec::new()),
        finalizing: AtomicUsize::new(0),
        notes: Mutex::new(Vec::new()),
        size: Mutex::new((w, h, options.fps)),
    });
    let stop = Arc::new(AtomicBool::new(false));
    let (req_tx, req_rx) = mpsc::channel::<Flush>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    let (state2, stop2, options) = (state.clone(), stop.clone(), options.clone());
    let setup = Shared(setup);
    let _ = hdr;

    let thread = std::thread::spawn(move || {
        let setup = setup;
        let res = with_media_foundation(|| {
            capture(
                setup.0,
                &options,
                (w, h),
                &state2,
                &req_rx,
                &stop2,
                &ready_tx,
            )
        });
        if let Err(e) = &res {
            let _ = ready_tx.send(Err(Error::Backend(e.to_string())));
        }
        res
    });

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Box::new(WinReplay {
            stop,
            requests: req_tx,
            state,
            seconds,
            thread: Some(thread),
            _priority: priority,
        })),
        Ok(Err(e)) => {
            let _ = thread.join();
            Err(e)
        }
        Err(_) => Err(Error::Backend(
            "the replay buffer stopped unexpectedly".into(),
        )),
    }
}

/// The piece being written now.
struct Current {
    writer: Shared<Writer>,
    /// The tick this piece starts at.
    origin_n: u64,
    frames: u64,
}

/// Build the next piece's writer on another thread, so starting an encoder never stalls the
/// frames being recorded.
fn spawn_writer(
    device: Shared<windows::Win32::Graphics::Direct3D11::ID3D11Device>,
    spec: WriterSpec,
) -> mpsc::Receiver<Result<Shared<Writer>>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let device = device;
        // SAFETY: COM for this thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let _ = tx.send(create_writer(&device.0, Target::Memory, &spec).map(Shared));
    });
    rx
}

/// Finish a piece on its own thread and add it to the ring.
fn finish_piece(state: &Arc<State>, old: Current, tick_100ns: i64, boundary_n: u64) {
    if old.frames == 0 {
        return;
    }
    let origin = old.origin_n as i64 * tick_100ns;
    let duration = (boundary_n - old.origin_n) as i64 * tick_100ns;
    state.finalizing.fetch_add(1, Ordering::SeqCst);
    let st = state.clone();
    let writer = old.writer;
    std::thread::spawn(move || {
        let writer = writer;
        match writer.0.finish() {
            Ok(bytes) => {
                let size = bytes.len();
                if let Ok(mut ring) = st.ring.lock() {
                    ring.push(Segment {
                        origin,
                        duration,
                        bytes: size,
                        data: Arc::new(bytes),
                    });
                    // Sound older than the oldest piece kept can never be saved.
                    if let (Some(oldest), Ok(mut pcm)) = (ring.oldest_origin(), st.pcm.lock()) {
                        for t in pcm.iter_mut() {
                            t.drop_before(oldest);
                        }
                    }
                }
            }
            Err(e) => st.note(format!("a piece of the replay buffer was lost: {e}")),
        }
        st.finalizing.fetch_sub(1, Ordering::SeqCst);
    });
}

fn snapshot(state: &State, seconds: u32) -> std::result::Result<Snapshot, String> {
    let ring = state
        .ring
        .lock()
        .map_err(|_| "the buffer is locked".to_owned())?;
    let picked = ring.select(seconds);
    let (Some(first), Some(last)) = (picked.first(), picked.last()) else {
        return Err("nothing has been recorded into the replay buffer yet".into());
    };
    let (t0, t1) = (first.origin, last.end());
    let pieces = picked
        .iter()
        .map(|s| Piece {
            offset: s.origin - t0,
            duration: s.duration,
            data: s.data.clone(),
        })
        .collect();
    let pcm = state
        .pcm
        .lock()
        .map_err(|_| "the sound is locked".to_owned())?
        .iter()
        .map(|t| t.slice(t0, t1))
        .collect();
    let (width, height, fps) = state.size.lock().map(|s| *s).unwrap_or((0, 0, 0));
    Ok(Snapshot {
        pieces,
        duration: t1 - t0,
        pcm,
        track_names: state
            .track_names
            .lock()
            .map(|n| n.clone())
            .unwrap_or_default(),
        width,
        height,
        fps,
        notes: state.notes.lock().map(|n| n.clone()).unwrap_or_default(),
    })
}

fn capture(
    setup: Setup,
    options: &RecordOptions,
    (w, h): (u32, u32),
    state: &Arc<State>,
    requests: &mpsc::Receiver<Flush>,
    stop: &AtomicBool,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<()> {
    let (device, context) = create_protected_device()?;
    let kbps = options
        .bitrate_kbps
        .unwrap_or_else(|| auto_bitrate_kbps(w, h, options.fps));
    let AudioSetup {
        sources,
        kinds,
        warnings,
    } = open_audio(options)?;
    for w in warnings {
        state.note(w);
    }
    let tracks = if kinds.len() == 2 && options.separate_tracks {
        2
    } else {
        usize::from(!kinds.is_empty())
    };
    let (track_plan, track_names) = plan_tracks(&kinds, tracks);
    if let Ok(mut p) = state.pcm.lock() {
        *p = (0..track_plan.len()).map(|_| PcmTrack::default()).collect();
    }
    if let Ok(mut n) = state.track_names.lock() {
        *n = track_names;
    }

    // The pieces carry picture only: the sound is kept apart and encoded once when saving.
    let mut spec = WriterSpec {
        w,
        h,
        fps: options.fps,
        kbps,
        hardware: options.hardware_encode,
        audio_tracks: 0,
        light: false,
    };
    let chosen = choose_encoder(&device, &spec, options.hardware_encode)?;
    if let Some(note) = chosen.warning {
        state.note(note);
    }
    spec.hardware = chosen.hardware;
    let fps = effective_fps(options, chosen.hardware);
    if fps != options.fps {
        state.note(format!(
            "game mode: no GPU encoder is available, so keeping {fps} fps to spare the processor"
        ));
        spec.fps = fps;
        spec.kbps = options
            .bitrate_kbps
            .unwrap_or_else(|| auto_bitrate_kbps(w, h, fps));
        if let Ok(mut sz) = state.size.lock() {
            sz.2 = fps;
        }
    }
    let make = || create_writer(&device, Target::Memory, &spec);

    let rig = CaptureRig::start(&device, &context, &setup, options, (w, h))?;
    let mut cur = Current {
        writer: Shared(make()?),
        origin_n: 0,
        frames: 0,
    };
    let _ = ready.send(Ok(()));

    let pace = Pace::new(fps, !options.game_mode);
    let start_100ns = audio::now_100ns();
    let mut engine = None;
    if !sources.is_empty() {
        for s in &sources {
            s.start()?;
        }
        let st = state.clone();
        let offset = i64::from(options.audio_offset_ms) * 10_000;
        let tap = options.audio_tap.clone();
        engine = Some(audio::Engine::start(
            sources,
            track_plan,
            start_100ns,
            move |track, pts, _dur, pcm| {
                if let Some(t) = &tap {
                    (t.0)(track, pts, pcm);
                }
                if let Ok(mut g) = st.pcm.lock() {
                    if let Some(t) = g.get_mut(track) {
                        t.push((pts + offset).max(0), pcm);
                    }
                }
                Ok(())
            },
        ));
    }

    let seg_ticks = replay::segment_ticks(fps);
    let dev = Shared(device.clone());
    let mut next: Option<mpsc::Receiver<Result<Shared<Writer>>>> = None;
    let mut pending: Vec<Flush> = Vec::new();
    // The piece has already been cut for the saves waiting (cut once, not on every frame).
    let mut cut_for_saves = false;
    let (n, _dropped, error) = run_paced(&rig, None, &pace, stop, |n, target| {
        while let Ok(f) = requests.try_recv() {
            pending.push(f);
        }
        // Start building the next piece's encoder a little before it is needed.
        if next.is_none() && n + u64::from(fps) / 2 >= cur.origin_n + seg_ticks {
            next = Some(spawn_writer(Shared(dev.0.clone()), spec));
        }
        let due = n >= cur.origin_n + seg_ticks;
        if cur.frames == 0 {
            // Nothing written yet (the very start, or after a stall): just move the start.
            cur.origin_n = n;
        } else if due || (!pending.is_empty() && !cut_for_saves) {
            cut_for_saves = !pending.is_empty();
            let fresh = match next.take() {
                Some(rx) => rx
                    .recv_timeout(Duration::from_millis(500))
                    .ok()
                    .and_then(Result::ok),
                None => None,
            };
            let writer = match fresh {
                Some(w) => w,
                None => Shared(make()?),
            };
            let old = std::mem::replace(
                &mut cur,
                Current {
                    writer,
                    origin_n: n,
                    frames: 0,
                },
            );
            finish_piece(state, old, pace.tick_100ns, n);
        }
        write_frame(
            &cur.writer.0,
            target,
            (n - cur.origin_n) as i64 * pace.tick_100ns,
            pace.tick_100ns,
        )
        .map_err(be)?;
        cur.frames += 1;

        // Answer a save once its last piece is in the ring and the sound has caught up.
        if !pending.is_empty() && state.finalizing.load(Ordering::SeqCst) == 0 {
            let horizon = cur.origin_n as i64 * pace.tick_100ns;
            let caught_up = state
                .pcm
                .lock()
                .map(|p| p.iter().all(|t| t.end_ticks() >= horizon))
                .unwrap_or(true);
            let now = Instant::now();
            pending.retain(|f| {
                if caught_up || now >= f.deadline {
                    let _ = f.reply.send(snapshot(state, f.seconds));
                    false
                } else {
                    true
                }
            });
            cut_for_saves &= !pending.is_empty();
        }
        Ok(())
    });
    let _ = n;

    if let Some(e) = engine {
        e.finish();
    }
    rig.stop();
    // Anyone still waiting for a save is told the buffer has gone.
    for f in pending.drain(..) {
        let _ = f.reply.send(Err("the replay buffer stopped".into()));
    }
    drop(cur);
    let waited = Instant::now();
    while state.finalizing.load(Ordering::SeqCst) > 0 && waited.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- saving

fn open_reader(bytes: &[u8]) -> Result<IMFSourceReader> {
    // SAFETY: the memory stream copies `bytes`; the byte stream keeps it alive for the reader.
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))
            .ok_or_else(|| Error::Backend("no memory to read the replay buffer".into()))?;
        let bytes = MFCreateMFByteStreamOnStream(&stream).map_err(be)?;
        MFCreateSourceReaderFromByteStream(&bytes, None).map_err(be)
    }
}

fn pcm_sample(pcm: &[u8], time: i64, duration: i64) -> windows::core::Result<IMFSample> {
    // SAFETY: builds a sample around a copy of the PCM block.
    unsafe {
        let sample = MFCreateSample()?;
        let buffer = MFCreateMemoryBuffer(pcm.len() as u32)?;
        let mut ptr = std::ptr::null_mut();
        buffer.Lock(&mut ptr, None, None)?;
        std::ptr::copy_nonoverlapping(pcm.as_ptr(), ptr, pcm.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(pcm.len() as u32)?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        Ok(sample)
    }
}

/// A writer for the saved file: the picture passes straight through in the type the pieces were
/// encoded as, the sound is encoded to AAC.
fn build_output(
    path: &Path,
    video_type: &windows::Win32::Media::MediaFoundation::IMFMediaType,
    tracks: usize,
) -> Result<(IMFSinkWriter, u32, Vec<u32>)> {
    // SAFETY: Media Foundation setup with objects we own; every out-parameter is valid.
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1).map_err(be)?;
        let attrs = attrs.ok_or_else(|| Error::Backend("no attributes".into()))?;
        attrs
            .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
            .map_err(be)?;
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let writer = MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs)
            .map_err(|e| Error::Backend(format!("could not create {}: {e}", path.display())))?;
        let stream = writer.AddStream(video_type).map_err(be)?;
        writer
            .SetInputMediaType(stream, video_type, None)
            .map_err(be)?;
        let mut audio = add_audio_streams(&writer, tracks)?;
        writer.BeginWriting().map_err(be)?;
        audio.reverse(); // see create_writer: the MP4 writer lists audio tracks backwards
        Ok((writer, stream, audio))
    }
}

fn write_file(snap: &Snapshot, path: &Path) -> Result<ReplaySummary> {
    let Some(first) = snap.pieces.first() else {
        return Err(Error::Backend("the replay buffer is empty".into()));
    };
    let warnings = snap.notes.clone();
    let reader = open_reader(&first.data)?;
    // SAFETY: reads the type the pieces were written with.
    let video_type = unsafe { reader.GetNativeMediaType(0, 0) }.map_err(be)?;

    let mut pcm = snap.pcm.clone();
    let mut names = snap.track_names.clone();
    let (writer, vstream, audio_streams) = match build_output(path, &video_type, pcm.len()) {
        Ok(w) => w,
        // Some MP4 writers take only one audio stream: share one track.
        Err(_) if pcm.len() == 2 => {
            let mixed = mix_pcm16(&pcm[0], &pcm[1]);
            pcm = vec![mixed];
            names = vec![names.join(" + ")];
            build_output(path, &video_type, 1)?
        }
        Err(e) => return Err(e),
    };

    let rate = i64::from(snapeye_core::audio::RATE);
    let mut written = vec![0usize; pcm.len()]; // bytes of each track already given to the writer
    const CHUNK: usize = 4800 * 4; // 100 ms
    let mut write_sound_until = |until: i64| -> Result<()> {
        for (k, track) in pcm.iter().enumerate() {
            let want = ((until * rate / 10_000_000) as usize * 4).min(track.len());
            while written[k] < want {
                let end = (written[k] + CHUNK).min(want);
                let (frames_before, frames) =
                    ((written[k] / 4) as i64, ((end - written[k]) / 4) as i64);
                let sample = pcm_sample(
                    &track[written[k]..end],
                    frames_before * 10_000_000 / rate,
                    frames * 10_000_000 / rate,
                )
                .map_err(be)?;
                // SAFETY: the stream index came from the writer that was just built.
                unsafe { writer.WriteSample(audio_streams[k], &sample) }.map_err(be)?;
                written[k] = end;
            }
        }
        Ok(())
    };

    for piece in &snap.pieces {
        let r = open_reader(&piece.data)?;
        // SAFETY: plain reads of compressed samples, written on unchanged.
        unsafe {
            r.SetStreamSelection(ALL_STREAMS, false).map_err(be)?;
            r.SetStreamSelection(0, true).map_err(be)?;
            loop {
                let (mut flags, mut ts) = (0u32, 0i64);
                let mut sample = None;
                r.ReadSample(
                    0,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut ts),
                    Some(&mut sample),
                )
                .map_err(be)?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
                let Some(sample) = sample else { continue };
                sample.SetSampleTime(ts + piece.offset).map_err(be)?;
                if let Ok(dts) = sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) {
                    let _ = sample.SetUINT64(
                        &MFSampleExtension_DecodeTimestamp,
                        (dts as i64 + piece.offset).max(0) as u64,
                    );
                }
                writer.WriteSample(vstream, &sample).map_err(be)?;
            }
        }
        write_sound_until(piece.offset + piece.duration)?;
    }
    write_sound_until(snap.duration)?;
    // SAFETY: finishes the MP4 (writes the index) and releases the file.
    unsafe { writer.Finalize() }
        .map_err(|e| Error::Backend(format!("could not finish the replay file: {e}")))?;
    Ok(ReplaySummary {
        path: path.to_path_buf(),
        duration: Duration::from_nanos(snap.duration.max(0) as u64 * 100),
        width: snap.width,
        height: snap.height,
        fps: snap.fps,
        segments: snap.pieces.len(),
        audio_tracks: names,
        warnings,
    })
}
