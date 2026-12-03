//! Going live: one program feed to a stream endpoint, with a local backup recording that is
//! written whatever the network does.
//!
//! - The backup is written first, on the caller's thread, so a dropped connection never costs
//!   a frame of it, and its timeline is the same as the stream's.
//! - The network side runs on its own thread behind a bounded queue, so a slow or dead server
//!   cannot stall the show. When the queue is full it drops video that is not a keyframe, and
//!   counts it.
//! - A dropped connection is retried with exponential backoff. After reconnecting, the stream is
//!   re-announced (metadata and codec configuration) and video resumes at the next keyframe, as
//!   players need.
//! - A refusal (wrong key, stream not enabled) is not retried: it says so, plainly.

use crate::rtmp::{RtmpError, RtmpPublisher, StreamInfo};
use std::io;
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// One encoded packet of the program. Timestamps are milliseconds since the show started and
/// keep counting across reconnects.
#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    VideoConfig {
        sps: Vec<u8>,
        pps: Vec<u8>,
    },
    Video {
        pts_ms: u32,
        key: bool,
        avcc: Vec<u8>,
    },
    AudioConfig {
        asc: Vec<u8>,
    },
    Audio {
        pts_ms: u32,
        aac: Vec<u8>,
    },
}

/// Where the backup goes.
pub trait Recorder: Send {
    fn write(&mut self, p: &Packet) -> io::Result<()>;
}

impl<W: io::Write + Send> Recorder for crate::flv::FlvWriter<W> {
    fn write(&mut self, p: &Packet) -> io::Result<()> {
        self.write_packet(p)
    }
}

/// Makes a fresh connection to the endpoint. Called again after every drop.
pub trait Connect: Send {
    fn connect(&mut self) -> Result<Box<dyn Publisher>, RtmpError>;
}

impl<F, P> Connect for F
where
    F: FnMut() -> Result<P, RtmpError> + Send,
    P: Publisher + 'static,
{
    fn connect(&mut self) -> Result<Box<dyn Publisher>, RtmpError> {
        Ok(Box::new(self()?))
    }
}

/// One live connection to a destination (RTMP, SRT, ...).
pub trait Publisher: Send {
    /// Describe the stream to the destination, before the first packet.
    fn announce(&mut self, info: &StreamInfo) -> Result<(), RtmpError>;
    fn send(&mut self, p: &Packet) -> Result<(), RtmpError>;
    /// Payload bytes sent so far.
    fn bytes_sent(&self) -> u64;
    /// End politely.
    fn finish(self: Box<Self>);
}

impl Publisher for RtmpPublisher {
    fn announce(&mut self, info: &StreamInfo) -> Result<(), RtmpError> {
        self.send_metadata(info)
    }
    fn send(&mut self, p: &Packet) -> Result<(), RtmpError> {
        match p {
            Packet::VideoConfig { sps, pps } => self.send_video_config(sps, pps),
            Packet::Video { pts_ms, key, avcc } => self.send_video(*pts_ms, *key, avcc, 0),
            Packet::AudioConfig { asc } => self.send_audio_config(asc),
            Packet::Audio { pts_ms, aac } => self.send_audio(*pts_ms, aac),
        }
    }
    fn bytes_sent(&self) -> u64 {
        RtmpPublisher::bytes_sent(self)
    }
    fn finish(self: Box<Self>) {
        RtmpPublisher::finish(*self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    pub base: Duration,
    pub max: Duration,
}

impl Backoff {
    /// The wait before attempt number `attempt` (1 is the first retry): base, 2x, 4x ... capped.
    pub fn delay(&self, attempt: u32) -> Duration {
        let shift = attempt.saturating_sub(1).min(16);
        self.base.saturating_mul(1u32 << shift).min(self.max)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(1),
            max: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamState {
    Connecting,
    Live,
    /// The connection dropped; trying again (attempt number, seconds until the next try).
    Reconnecting {
        attempt: u32,
        retry_in: Duration,
    },
    /// Stopped for a reason that retrying will not fix. The text is fit to show.
    Failed(String),
    Stopped,
}

#[derive(Debug, Clone)]
pub struct StreamStatus {
    pub state: StreamState,
    pub connections: u32,
    pub reconnects: u32,
    pub video_sent: u64,
    pub video_dropped: u64,
    pub audio_sent: u64,
    pub bytes_sent: u64,
}

/// Caption encoder shared between the thread that feeds the streamer and its network thread.
pub type SharedCaptions = Arc<crate::caption::CaptionFeed>;

pub struct Streamer {
    captions: Option<SharedCaptions>,
    tx: Option<SyncSender<Packet>>,
    recorder: Box<dyn Recorder>,
    status: Arc<Mutex<StreamStatus>>,
    worker: Option<JoinHandle<()>>,
    recorder_error: Option<String>,
}

impl Streamer {
    /// `queue` bounds how many packets may wait for the network (a second or two of video).
    pub fn start(
        connector: Box<dyn Connect>,
        info: StreamInfo,
        backoff: Backoff,
        recorder: Box<dyn Recorder>,
        queue: usize,
    ) -> Self {
        Self::start_with_captions(connector, info, backoff, recorder, queue, None)
    }

    /// As [`Self::start`], also embedding closed captions (CEA-608 in SEI) in every video frame
    /// from `captions`. They are added before the backup is written, so the backup carries them
    /// too. After a reconnect, the first keyframe is followed by a full re-send of the caption
    /// that should be on screen, so a viewer who joined mid-outage sees the right text.
    pub fn start_with_captions(
        mut connector: Box<dyn Connect>,
        info: StreamInfo,
        backoff: Backoff,
        recorder: Box<dyn Recorder>,
        queue: usize,
        captions: Option<SharedCaptions>,
    ) -> Self {
        let worker_captions = captions.clone();
        let status = Arc::new(Mutex::new(StreamStatus {
            state: StreamState::Connecting,
            connections: 0,
            reconnects: 0,
            video_sent: 0,
            video_dropped: 0,
            audio_sent: 0,
            bytes_sent: 0,
        }));
        let (tx, rx) = sync_channel::<Packet>(queue.max(8));
        let st = status.clone();
        let worker = std::thread::spawn(move || {
            let mut conn: Option<Box<dyn Publisher>> = None;
            let mut vconf: Option<Packet> = None;
            let mut aconf: Option<Packet> = None;
            let mut need_key = true;
            let mut resync_pending = false;
            let mut attempt: u32 = 0;
            let mut next_try = Instant::now();
            let set = |f: &dyn Fn(&mut StreamStatus)| f(&mut st.lock().unwrap());
            loop {
                let pkt = match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(p) => Some(p),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                match &pkt {
                    Some(p @ Packet::VideoConfig { .. }) => vconf = Some(p.clone()),
                    Some(p @ Packet::AudioConfig { .. }) => aconf = Some(p.clone()),
                    _ => {}
                }
                if conn.is_none() && Instant::now() >= next_try {
                    match connector.connect() {
                        Ok(mut c) => {
                            let announced = c.announce(&info).is_ok()
                                && vconf.as_ref().is_none_or(|p| c.send(p).is_ok())
                                && aconf.as_ref().is_none_or(|p| c.send(p).is_ok());
                            if announced {
                                let was = attempt > 0;
                                resync_pending = was;
                                attempt = 0;
                                need_key = true;
                                conn = Some(c);
                                set(&|s| {
                                    s.state = StreamState::Live;
                                    s.connections += 1;
                                    if was {
                                        s.reconnects += 1;
                                    }
                                });
                            } else {
                                attempt += 1;
                                next_try = Instant::now() + backoff.delay(attempt);
                                set(&|s| {
                                    s.state = StreamState::Reconnecting {
                                        attempt,
                                        retry_in: backoff.delay(attempt),
                                    }
                                });
                            }
                        }
                        Err(RtmpError::Refused(why)) => {
                            let msg = refusal_message(&why);
                            set(&|s| s.state = StreamState::Failed(msg.clone()));
                            // Keep draining so the caller never blocks; the backup carries on.
                            while rx.recv().is_ok() {}
                            return;
                        }
                        Err(_) => {
                            attempt += 1;
                            next_try = Instant::now() + backoff.delay(attempt);
                            set(&|s| {
                                s.state = StreamState::Reconnecting {
                                    attempt,
                                    retry_in: backoff.delay(attempt),
                                }
                            });
                        }
                    }
                }
                let Some(p) = pkt else { continue };
                if matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }) {
                    // Remembered for the next connect; if already live, announce it now.
                    if let Some(c) = conn.as_mut() {
                        if c.send(&p).is_err() {
                            conn = None;
                            attempt = 1;
                            next_try = Instant::now() + backoff.delay(1);
                        }
                    }
                    continue;
                }
                let Some(c) = conn.as_mut() else {
                    if matches!(p, Packet::Video { .. }) {
                        set(&|s| s.video_dropped += 1);
                    }
                    continue;
                };
                if let Packet::Video { key: false, .. } = p {
                    if need_key {
                        set(&|s| s.video_dropped += 1);
                        continue;
                    }
                }
                if let Packet::Video {
                    key: true, pts_ms, ..
                } = &p
                {
                    if need_key && resync_pending {
                        if let Some(c) = &worker_captions {
                            c.stream.lock().unwrap().resync(u64::from(*pts_ms) * 1000);
                        }
                    }
                    if need_key {
                        resync_pending = false;
                    }
                    need_key = false;
                }
                match c.send(&p) {
                    Ok(()) => {
                        let bytes = c.bytes_sent();
                        set(&|s| {
                            s.bytes_sent = s.bytes_sent.max(bytes);
                            match p {
                                Packet::Video { .. } => s.video_sent += 1,
                                _ => s.audio_sent += 1,
                            }
                        });
                    }
                    Err(_) => {
                        conn = None;
                        attempt = 1;
                        next_try = Instant::now() + backoff.delay(1);
                        set(&|s| {
                            s.state = StreamState::Reconnecting {
                                attempt: 1,
                                retry_in: backoff.delay(1),
                            };
                            if matches!(p, Packet::Video { .. }) {
                                s.video_dropped += 1;
                            }
                        });
                    }
                }
            }
            if let Some(c) = conn {
                c.finish();
            }
            set(&|s| s.state = StreamState::Stopped);
        });
        Self {
            captions,
            tx: Some(tx),
            recorder,
            status,
            worker: Some(worker),
            recorder_error: None,
        }
    }

    /// Feed one packet: backup first, then the stream. Never blocks on the network.
    pub fn push(&mut self, p: Packet) {
        let (p, for_backup) = match (p, &self.captions) {
            (Packet::Video { pts_ms, key, avcc }, Some(c)) => {
                let us = u64::from(pts_ms) * 1000;
                let with = |pair: Option<[u8; 2]>| match pair {
                    Some(pair) => crate::caption::insert_sei(&avcc, &[pair]),
                    None => avcc.clone(),
                };
                let backup = with(c.backup.lock().unwrap().on_frame(us));
                let stream = with(c.stream.lock().unwrap().on_frame(us));
                (
                    Packet::Video {
                        pts_ms,
                        key,
                        avcc: stream,
                    },
                    Some(Packet::Video {
                        pts_ms,
                        key,
                        avcc: backup,
                    }),
                )
            }
            (p, _) => (p, None),
        };
        if let Err(e) = self.recorder.write(for_backup.as_ref().unwrap_or(&p)) {
            self.recorder_error.get_or_insert_with(|| e.to_string());
        }
        if let Some(tx) = &self.tx {
            match tx.try_send(p) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                Err(TrySendError::Full(p)) => {
                    // The network cannot keep up. Config packets are tiny and must not be lost;
                    // everything else is live and goes stale.
                    if let Packet::Video { .. } = p {
                        self.status.lock().unwrap().video_dropped += 1;
                    } else if matches!(p, Packet::VideoConfig { .. } | Packet::AudioConfig { .. }) {
                        let _ = tx.send(p);
                    }
                }
            }
        }
    }

    pub fn status(&self) -> StreamStatus {
        self.status.lock().unwrap().clone()
    }

    /// If the backup could not be written, why (shown to the user: that matters more than a drop).
    pub fn recorder_error(&self) -> Option<&str> {
        self.recorder_error.as_deref()
    }

    /// Finish: flush the queue, end the stream politely, stop the thread.
    pub fn stop(mut self) -> StreamStatus {
        self.tx = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.status()
    }
}

/// Turn a server's status code into words a person can act on.
pub fn refusal_message(code: &str) -> String {
    if code.contains("BadName") || code.contains("Unauthorized") || code.contains("Rejected") {
        "The streaming service did not accept the stream key. Check the key and that streaming is switched on for your channel.".into()
    } else {
        format!("The streaming service refused the stream ({code}).")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_then_caps() {
        let b = Backoff {
            base: Duration::from_secs(1),
            max: Duration::from_secs(10),
        };
        let secs: Vec<u64> = (1..=6).map(|n| b.delay(n).as_secs()).collect();
        assert_eq!(secs, [1, 2, 4, 8, 10, 10]);
        assert_eq!(b.delay(0).as_secs(), 1);
        assert_eq!(b.delay(u32::MAX).as_secs(), 10);
    }

    #[test]
    fn refusals_are_phrased_for_people() {
        assert!(refusal_message("NetStream.Publish.BadName").contains("stream key"));
        assert!(refusal_message("Weird.Thing").contains("Weird.Thing"));
    }
}
