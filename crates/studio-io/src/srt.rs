//! SRT output: the program as an MPEG transport stream over an SRT connection (caller mode), the
//! way OBS, vMix and most hardware decoders take a contribution feed. Uses `srt-tokio`
//! (pure Rust, Apache-2.0) on a private runtime so the rest of Studio stays synchronous.
//!
//! The same [`Streamer`](crate::stream::Streamer) supervisor drives it: backup first, reconnect
//! with backoff, resume on a keyframe.

use crate::rtmp::RtmpError;
use crate::stream::{Packet, Publisher};
use crate::ts::TsMuxer;
use bytes::Bytes;
use futures::{FutureExt, SinkExt, StreamExt};
use srt_tokio::SrtSocket;
use std::time::{Duration, Instant};

/// Seven transport packets: the payload size SRT live mode is built around.
const CHUNK: usize = 7 * 188;

pub struct SrtPublisher {
    rt: tokio::runtime::Runtime,
    sock: SrtSocket,
    mux: Option<TsMuxer>,
    sps: Option<(Vec<u8>, Vec<u8>)>,
    asc: Option<Vec<u8>>,
    bytes: u64,
    latency: Duration,
}

fn io(e: impl std::fmt::Display) -> RtmpError {
    RtmpError::Io(std::io::Error::other(e.to_string()))
}

impl SrtPublisher {
    /// Call `host:port`. `stream_id` is passed to the receiver (many services use it as the key,
    /// so it is never logged here). `latency` is the receiver buffer: raise it on poor networks.
    pub fn connect(
        addr: &str,
        stream_id: Option<&str>,
        latency: Duration,
        timeout: Duration,
    ) -> Result<Self, RtmpError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(io)?;
        let addr = addr.to_owned();
        let sid = stream_id.map(str::to_owned);
        let sock = rt
            .block_on(async move {
                let b = SrtSocket::builder().latency(latency);
                tokio::time::timeout(timeout, b.call(addr.as_str(), sid.as_deref())).await
            })
            .map_err(|_| io("the SRT receiver did not answer in time"))?
            .map_err(|e| {
                io(format!(
                    "the SRT receiver refused or could not be reached ({e})"
                ))
            })?;
        Ok(Self {
            rt,
            sock,
            mux: None,
            sps: None,
            asc: None,
            bytes: 0,
            latency,
        })
    }

    /// A receiver that hung up ends the stream of incoming packets (SRT sends nothing to us in
    /// caller mode except control traffic, which the library handles).
    fn peer_gone(&mut self) -> bool {
        let sock = &mut self.sock;
        matches!(
            self.rt.block_on(async { sock.next().now_or_never() }),
            Some(None) | Some(Some(Err(_)))
        )
    }

    fn transmit(&mut self, ts: Vec<u8>) -> Result<(), RtmpError> {
        if self.peer_gone() {
            return Err(io("the SRT receiver closed the connection"));
        }
        for chunk in ts.chunks(CHUNK) {
            let data = Bytes::copy_from_slice(chunk);
            self.bytes += data.len() as u64;
            let sock = &mut self.sock;
            self.rt
                .block_on(sock.send((Instant::now(), data)))
                .map_err(io)?;
        }
        Ok(())
    }

    fn mux(&mut self) -> Option<&mut TsMuxer> {
        if self.mux.is_none() {
            let (s, p) = self.sps.as_ref()?;
            self.mux = TsMuxer::new(s, p, self.asc.as_ref()?);
        }
        self.mux.as_mut()
    }
}

impl Publisher for SrtPublisher {
    fn announce(&mut self, _info: &crate::rtmp::StreamInfo) -> Result<(), RtmpError> {
        Ok(()) // a transport stream describes itself
    }

    fn send(&mut self, p: &Packet) -> Result<(), RtmpError> {
        match p {
            Packet::VideoConfig { sps, pps } => {
                self.sps = Some((sps.clone(), pps.clone()));
                Ok(())
            }
            Packet::AudioConfig { asc } => {
                self.asc = Some(asc.clone());
                Ok(())
            }
            Packet::Video { pts_ms, key, avcc } => {
                let ts = match self.mux() {
                    Some(m) => m.write_video(*pts_ms, *key, avcc),
                    None => return Ok(()), // not configured yet
                };
                self.transmit(ts)
            }
            Packet::Audio { pts_ms, aac } => {
                let ts = match self.mux() {
                    Some(m) => m.write_audio(*pts_ms, aac),
                    None => return Ok(()),
                };
                self.transmit(ts)
            }
        }
    }

    fn bytes_sent(&self) -> u64 {
        self.bytes
    }

    fn finish(mut self: Box<Self>) {
        // Wait until the receiver has acknowledged everything, then one latency for it to play
        // the last packets out, so closing does not cut the end of the program off.
        let wait = self.latency;
        let sock = &mut self.sock;
        let _ = self.rt.block_on(async {
            let _ = tokio::time::timeout(Duration::from_secs(3), sock.flush()).await;
            tokio::time::sleep(wait).await;
            tokio::time::timeout(Duration::from_secs(2), sock.close()).await
        });
    }
}
