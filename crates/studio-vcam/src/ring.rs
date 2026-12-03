//! A single-producer, multi-consumer frame ring in shared memory (a heap block in tests, a memory-
//! mapped file or a named mapping across processes).
//!
//! Protocol (a seqlock per slot): the producer marks a slot's `seq` odd, writes, then publishes
//! `seq = 2 * (frame_no + 1)`, then bumps the header's `write_count`. A reader takes the newest
//! frame, copies it, and re-checks the slot's `seq`; if it changed (the producer lapped it during
//! the copy) the copy is discarded as torn and retried. Readers never block the producer, and a slow
//! reader just skips frames (counted as overruns). A format change bumps `generation` so readers
//! can tell the picture size changed.

use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use memmap2::{Mmap, MmapMut};

use crate::config::VcamFormat;

const MAGIC: u64 = 0x5345_5643_414d_0001; // "SEVCAM" v1
const HEADER_BYTES: usize = 128;
const SLOT_HEADER_BYTES: usize = 32;
pub const DEFAULT_SLOTS: usize = 3;

// Header field offsets (all naturally aligned).
const H_MAGIC: usize = 0; // u64
const H_SLOTS: usize = 8; // u32
const H_CAPACITY: usize = 12; // u32 bytes per slot payload
const H_WIDTH: usize = 16; // u32
const H_HEIGHT: usize = 20; // u32
const H_FPS: usize = 24; // u32
const H_GENERATION: usize = 28; // u32
const H_WRITE_COUNT: usize = 32; // u64
const H_HEARTBEAT: usize = 40; // u64 microseconds, producer clock
const H_READERS: usize = 48; // u32
const H_STOPPED: usize = 52; // u32 1 = producer closed cleanly

// Slot header offsets.
const S_SEQ: usize = 0; // u64
const S_PTS: usize = 8; // u64
const S_LEN: usize = 16; // u32
const S_GEN: usize = 20; // u32

#[derive(Debug, thiserror::Error)]
pub enum RingError {
    #[error("frame of {0} bytes does not fit a slot of {1} bytes")]
    TooBig(usize, usize),
    #[error("format needs {0} bytes per frame but the ring was made for {1}")]
    FormatTooBig(usize, usize),
    #[error("not a SnapEye camera ring (bad magic or size)")]
    BadRing,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

enum Backing {
    Heap(Box<[AtomicU64]>),
    Map(MmapMut),
    /// A read-only view for a camera source running as a service that may not write the file.
    MapRo(Mmap),
}

/// The shared block. Cheap to share with `Arc`; use [`Producer`] and [`Consumer`] to touch it.
pub struct Ring {
    backing: Backing,
    slots: usize,
    capacity: usize,
}

// SAFETY: all shared access goes through atomics or the seqlock protocol described above.
unsafe impl Send for Ring {}
unsafe impl Sync for Ring {}

fn total_bytes(slots: usize, capacity: usize) -> usize {
    HEADER_BYTES + slots * (SLOT_HEADER_BYTES + capacity)
}

impl Ring {
    fn base(&self) -> *mut u8 {
        match &self.backing {
            Backing::Heap(b) => b.as_ptr() as *mut u8, // atomics: interior mutability is allowed
            Backing::Map(m) => m.as_ptr() as *mut u8,
            Backing::MapRo(m) => m.as_ptr() as *mut u8,
        }
    }

    fn init(backing: Backing, slots: usize, capacity: usize, fmt: VcamFormat) -> Ring {
        let r = Ring {
            backing,
            slots,
            capacity,
        };
        r.h32(H_SLOTS).store(slots as u32, Ordering::Relaxed);
        r.h32(H_CAPACITY).store(capacity as u32, Ordering::Relaxed);
        r.set_format_fields(fmt);
        r.h32(H_GENERATION).store(1, Ordering::Relaxed);
        r.h64(H_MAGIC).store(MAGIC, Ordering::Release);
        r
    }

    /// A ring in process memory. `max` sizes each slot (use [`VcamFormat::MAX`] for the full range).
    pub fn in_memory(slots: usize, max: VcamFormat, fmt: VcamFormat) -> Arc<Ring> {
        let slots = slots.max(2);
        let capacity = max.frame_bytes().next_multiple_of(8);
        let words = total_bytes(slots, capacity).div_ceil(8);
        let b: Box<[AtomicU64]> = (0..words).map(|_| AtomicU64::new(0)).collect();
        Arc::new(Ring::init(Backing::Heap(b), slots, capacity, fmt))
    }

    /// Create (or truncate) a memory-mapped file as the ring: the cross-process form.
    pub fn create_file(
        path: &std::path::Path,
        slots: usize,
        max: VcamFormat,
        fmt: VcamFormat,
    ) -> Result<Arc<Ring>, RingError> {
        let slots = slots.max(2);
        let capacity = max.frame_bytes().next_multiple_of(8);
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        f.set_len(total_bytes(slots, capacity) as u64)?;
        // SAFETY: the file is private to SnapEye and the camera source; concurrent access is the
        // seqlock protocol's job.
        let m = unsafe { MmapMut::map_mut(&f)? };
        Ok(Arc::new(Ring::init(Backing::Map(m), slots, capacity, fmt)))
    }

    /// Open a ring another process created, for reading and writing.
    pub fn open_file(path: &std::path::Path) -> Result<Arc<Ring>, RingError> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        // SAFETY: as in `create_file`.
        let m = unsafe { MmapMut::map_mut(&f)? };
        Self::adopt(Backing::Map(m))
    }

    /// Open a ring read-only (what a camera source running as a system service uses). Readers are
    /// not counted on such a ring because counting needs to write.
    pub fn open_file_readonly(path: &std::path::Path) -> Result<Arc<Ring>, RingError> {
        let f = std::fs::File::open(path)?;
        // SAFETY: as in `create_file`; the mapping is never written through.
        let m = unsafe { Mmap::map(&f)? };
        Self::adopt(Backing::MapRo(m))
    }

    fn adopt(backing: Backing) -> Result<Arc<Ring>, RingError> {
        let len = match &backing {
            Backing::Map(m) => m.len(),
            Backing::MapRo(m) => m.len(),
            Backing::Heap(_) => 0,
        };
        if len < HEADER_BYTES {
            return Err(RingError::BadRing);
        }
        let r = Ring {
            backing,
            slots: 0,
            capacity: 0,
        };
        if r.h64(H_MAGIC).load(Ordering::Acquire) != MAGIC {
            return Err(RingError::BadRing);
        }
        let slots = r.h32(H_SLOTS).load(Ordering::Relaxed) as usize;
        let capacity = r.h32(H_CAPACITY).load(Ordering::Relaxed) as usize;
        if slots < 2 || !capacity.is_multiple_of(8) || len < total_bytes(slots, capacity) {
            return Err(RingError::BadRing);
        }
        Ok(Arc::new(Ring {
            backing: r.backing,
            slots,
            capacity,
        }))
    }

    fn read_only(&self) -> bool {
        matches!(self.backing, Backing::MapRo(_))
    }

    fn h32(&self, off: usize) -> &AtomicU32 {
        // SAFETY: offsets are in-bounds and 4-aligned; the block outlives `self`.
        unsafe { AtomicU32::from_ptr(self.base().add(off).cast()) }
    }
    fn h64(&self, off: usize) -> &AtomicU64 {
        // SAFETY: as above, 8-aligned.
        unsafe { AtomicU64::from_ptr(self.base().add(off).cast()) }
    }
    fn slot_off(&self, i: usize) -> usize {
        HEADER_BYTES + i * (SLOT_HEADER_BYTES + self.capacity)
    }
    fn s64(&self, i: usize, off: usize) -> &AtomicU64 {
        // SAFETY: slot headers are 8-aligned (HEADER_BYTES, SLOT_HEADER_BYTES and capacity*slot
        // stride keep alignment because capacity is a multiple of 4 and slot stride rounds below).
        unsafe { AtomicU64::from_ptr(self.base().add(self.slot_off(i) + off).cast()) }
    }
    fn s32(&self, i: usize, off: usize) -> &AtomicU32 {
        // SAFETY: as above.
        unsafe { AtomicU32::from_ptr(self.base().add(self.slot_off(i) + off).cast()) }
    }
    fn data_ptr(&self, i: usize) -> *mut u8 {
        // SAFETY: in bounds by construction.
        unsafe { self.base().add(self.slot_off(i) + SLOT_HEADER_BYTES) }
    }

    fn set_format_fields(&self, f: VcamFormat) {
        self.h32(H_WIDTH).store(f.width, Ordering::Relaxed);
        self.h32(H_HEIGHT).store(f.height, Ordering::Relaxed);
        self.h32(H_FPS).store(f.fps, Ordering::Relaxed);
    }

    pub fn format(&self) -> VcamFormat {
        VcamFormat {
            width: self.h32(H_WIDTH).load(Ordering::Relaxed),
            height: self.h32(H_HEIGHT).load(Ordering::Relaxed),
            fps: self.h32(H_FPS).load(Ordering::Relaxed),
        }
    }
    pub fn generation(&self) -> u32 {
        self.h32(H_GENERATION).load(Ordering::Acquire)
    }
    pub fn write_count(&self) -> u64 {
        self.h64(H_WRITE_COUNT).load(Ordering::Acquire)
    }
    pub fn slots(&self) -> usize {
        self.slots
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    /// Readers currently attached (advisory, for the "in use" indicator).
    pub fn readers(&self) -> u32 {
        self.h32(H_READERS).load(Ordering::Relaxed)
    }
    /// Last producer heartbeat in microseconds on the producer's clock.
    pub fn heartbeat_us(&self) -> u64 {
        self.h64(H_HEARTBEAT).load(Ordering::Relaxed)
    }
    /// True once the producer closed the ring cleanly.
    pub fn stopped(&self) -> bool {
        self.h32(H_STOPPED).load(Ordering::Acquire) == 1
    }
}

pub struct Producer {
    ring: Arc<Ring>,
}

impl Producer {
    pub fn new(ring: Arc<Ring>) -> Self {
        ring.h32(H_STOPPED).store(0, Ordering::Release);
        Producer { ring }
    }

    pub fn ring(&self) -> &Arc<Ring> {
        &self.ring
    }

    /// Change the picture size/rate. Readers see the generation change and re-read the format.
    pub fn set_format(&self, f: VcamFormat) -> Result<(), RingError> {
        if f.frame_bytes() > self.ring.capacity {
            return Err(RingError::FormatTooBig(f.frame_bytes(), self.ring.capacity));
        }
        self.ring.set_format_fields(f);
        self.ring.h32(H_GENERATION).fetch_add(1, Ordering::Release);
        Ok(())
    }

    /// Publish one BGRA frame (must be exactly the current format's size).
    pub fn push(&self, bgra: &[u8], pts_us: u64, now_us: u64) -> Result<u64, RingError> {
        let r = &*self.ring;
        if bgra.len() > r.capacity {
            return Err(RingError::TooBig(bgra.len(), r.capacity));
        }
        let n = r.write_count();
        let i = (n % r.slots as u64) as usize;
        let seq = r.s64(i, S_SEQ);
        seq.store(2 * n + 1, Ordering::Relaxed); // odd: being written
        fence(Ordering::Release);
        // SAFETY: slot payload is `capacity` bytes and `bgra.len() <= capacity`.
        unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), r.data_ptr(i), bgra.len()) };
        r.s64(i, S_PTS).store(pts_us, Ordering::Relaxed);
        r.s32(i, S_LEN).store(bgra.len() as u32, Ordering::Relaxed);
        r.s32(i, S_GEN).store(r.generation(), Ordering::Relaxed);
        seq.store(2 * (n + 1), Ordering::Release); // even: frame n complete
        r.h64(H_HEARTBEAT).store(now_us, Ordering::Relaxed);
        r.h64(H_WRITE_COUNT).store(n + 1, Ordering::Release);
        Ok(n)
    }

    /// Heartbeat without a frame (keeps readers from showing the no-signal card while paused).
    pub fn beat(&self, now_us: u64) {
        self.ring.h64(H_HEARTBEAT).store(now_us, Ordering::Relaxed);
    }

    /// Clean close: readers should show the no-signal card.
    pub fn close(&self) {
        self.ring.h32(H_STOPPED).store(1, Ordering::Release);
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        self.close();
    }
}

/// What a read produced.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    /// Nothing new since the last read (underrun: repeat the last picture).
    NoNew,
    /// A frame was copied. `skipped` frames were overrun (published but never seen) before it.
    Frame {
        frame_no: u64,
        pts_us: u64,
        generation: u32,
        format: VcamFormat,
        skipped: u64,
    },
    /// Every attempt raced the producer; try again next tick.
    Torn,
}

pub struct Consumer {
    ring: Arc<Ring>,
    next: u64,
    pub torn_retries: u64,
}

impl Consumer {
    pub fn new(ring: Arc<Ring>) -> Self {
        if !ring.read_only() {
            ring.h32(H_READERS).fetch_add(1, Ordering::Relaxed);
        }
        let next = ring.write_count();
        Consumer {
            ring,
            next,
            torn_retries: 0,
        }
    }

    /// Copy the newest frame into `out` (resized to the frame length) if there is one newer than the last read.
    pub fn read_latest(&mut self, out: &mut Vec<u8>) -> ReadOutcome {
        let r = &*self.ring;
        for _ in 0..8 {
            let wc = r.write_count();
            if wc == 0 || wc <= self.next {
                return ReadOutcome::NoNew;
            }
            let n = wc - 1;
            let i = (n % r.slots as u64) as usize;
            let seq = r.s64(i, S_SEQ);
            let want = 2 * (n + 1);
            if seq.load(Ordering::Acquire) != want {
                self.torn_retries += 1;
                continue;
            }
            let len = (r.s32(i, S_LEN).load(Ordering::Relaxed) as usize).min(r.capacity);
            let pts = r.s64(i, S_PTS).load(Ordering::Relaxed);
            let generation = r.s32(i, S_GEN).load(Ordering::Relaxed);
            out.resize(len, 0);
            // SAFETY: `len <= capacity`; a concurrent overwrite is detected by the seq re-check
            // below and the copy is then discarded.
            unsafe { std::ptr::copy_nonoverlapping(r.data_ptr(i), out.as_mut_ptr(), len) };
            fence(Ordering::Acquire);
            if seq.load(Ordering::Relaxed) != want {
                self.torn_retries += 1;
                continue;
            }
            let skipped = n - self.next;
            self.next = n + 1;
            return ReadOutcome::Frame {
                frame_no: n,
                pts_us: pts,
                generation,
                format: r.format(),
                skipped,
            };
        }
        ReadOutcome::Torn
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        if !self.ring.read_only() {
            self.ring.h32(H_READERS).fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn small() -> VcamFormat {
        VcamFormat {
            width: 160,
            height: 90,
            fps: 30,
        }
    }
    fn ring() -> Arc<Ring> {
        Ring::in_memory(3, small(), small())
    }

    #[test]
    fn underrun_reports_no_new() {
        let r = ring();
        let mut c = Consumer::new(r.clone());
        let mut buf = Vec::new();
        assert_eq!(c.read_latest(&mut buf), ReadOutcome::NoNew);
        let p = Producer::new(r);
        p.push(&vec![7; small().frame_bytes()], 100, 100).unwrap();
        assert!(matches!(
            c.read_latest(&mut buf),
            ReadOutcome::Frame {
                frame_no: 0,
                skipped: 0,
                ..
            }
        ));
        assert_eq!(buf[0], 7);
        assert_eq!(c.read_latest(&mut buf), ReadOutcome::NoNew);
    }

    #[test]
    fn overrun_skips_to_newest_and_counts() {
        let r = ring();
        let p = Producer::new(r.clone());
        let mut c = Consumer::new(r);
        for k in 0..10u8 {
            p.push(&vec![k; small().frame_bytes()], u64::from(k), 0)
                .unwrap();
        }
        let mut buf = Vec::new();
        match c.read_latest(&mut buf) {
            ReadOutcome::Frame {
                frame_no,
                skipped,
                pts_us,
                ..
            } => {
                assert_eq!(frame_no, 9);
                assert_eq!(skipped, 9);
                assert_eq!(pts_us, 9);
            }
            o => panic!("{o:?}"),
        }
        assert!(buf.iter().all(|&b| b == 9));
    }

    #[test]
    fn format_change_bumps_generation_and_rejects_oversize() {
        let r = ring();
        let p = Producer::new(r.clone());
        let g0 = r.generation();
        p.set_format(VcamFormat {
            width: 80,
            height: 48,
            fps: 15,
        })
        .unwrap();
        assert_eq!(r.generation(), g0 + 1);
        assert_eq!(r.format().width, 80);
        p.push(&vec![1; 80 * 48 * 4], 0, 0).unwrap();
        let mut c = Consumer::new(r);
        let mut buf = Vec::new();
        // consumer created after the push starts at the write count: nothing new
        assert_eq!(c.read_latest(&mut buf), ReadOutcome::NoNew);
        p.push(&vec![2; 80 * 48 * 4], 1, 1).unwrap();
        match c.read_latest(&mut buf) {
            ReadOutcome::Frame {
                generation, format, ..
            } => {
                assert_eq!(generation, g0 + 1);
                assert_eq!(format.width, 80);
                assert_eq!(buf.len(), 80 * 48 * 4);
            }
            o => panic!("{o:?}"),
        }
        assert!(p
            .set_format(VcamFormat {
                width: 1920,
                height: 1080,
                fps: 30
            })
            .is_err());
        assert!(p.push(&vec![0; small().frame_bytes() + 4], 0, 0).is_err());
    }

    #[test]
    fn readers_counted_and_close_flag() {
        let r = ring();
        let p = Producer::new(r.clone());
        assert_eq!(r.readers(), 0);
        let c = Consumer::new(r.clone());
        assert_eq!(r.readers(), 1);
        drop(c);
        assert_eq!(r.readers(), 0);
        assert!(!r.stopped());
        drop(p);
        assert!(r.stopped());
    }

    /// Every frame is filled with one byte value; a torn copy would mix values.
    #[test]
    fn stress_no_torn_frames() {
        let fmt = VcamFormat {
            width: 320,
            height: 180,
            fps: 60,
        };
        let r = Ring::in_memory(3, fmt, fmt);
        let stop = Arc::new(AtomicBool::new(false));
        let readers: Vec<_> = (0..3)
            .map(|_| {
                let mut c = Consumer::new(r.clone());
                let stop = stop.clone();
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let (mut seen, mut last) = (0u64, None);
                    while !stop.load(Ordering::Relaxed) {
                        if let ReadOutcome::Frame { frame_no, .. } = c.read_latest(&mut buf) {
                            let v = buf[0];
                            assert!(buf.iter().all(|&b| b == v), "torn frame {frame_no}");
                            assert_eq!(v, (frame_no % 251) as u8);
                            if let Some(l) = last {
                                assert!(frame_no > l, "went backwards");
                            }
                            last = Some(frame_no);
                            seen += 1;
                        }
                    }
                    seen
                })
            })
            .collect();
        let p = Producer::new(r);
        let mut frame = vec![0u8; fmt.frame_bytes()];
        for n in 0..4000u64 {
            frame.fill((n % 251) as u8);
            p.push(&frame, n, n).unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        for t in readers {
            t.join().unwrap();
        }
    }

    #[test]
    fn file_ring_round_trips_between_two_mappings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ring.bin");
        let a = Ring::create_file(&path, 3, small(), small()).unwrap();
        let b = Ring::open_file(&path).unwrap();
        assert_eq!(b.slots(), 3);
        let mut c = Consumer::new(b);
        let p = Producer::new(a);
        p.push(&vec![9; small().frame_bytes()], 5, 5).unwrap();
        let mut buf = Vec::new();
        assert!(matches!(
            c.read_latest(&mut buf),
            ReadOutcome::Frame { pts_us: 5, .. }
        ));
        assert_eq!(buf[10], 9);
        std::fs::write(dir.path().join("junk"), vec![0u8; 4096]).unwrap();
        assert!(Ring::open_file(&dir.path().join("junk")).is_err());
        let ro = Ring::open_file_readonly(&path).unwrap();
        let mut c2 = Consumer::new(ro.clone());
        p.push(&vec![4; small().frame_bytes()], 6, 6).unwrap();
        assert!(matches!(
            c2.read_latest(&mut buf),
            ReadOutcome::Frame { pts_us: 6, .. }
        ));
        assert_eq!(buf[3], 4);
        assert_eq!(
            ro.readers(),
            1,
            "a read-only reader is not counted; only the read-write one is"
        );
    }
}
