//! A lock-free single-producer single-consumer ring of `f32`, for audio that crosses from a
//! device's input callback to its output callback. No locks and no allocation after creation: the
//! producer never waits (when the ring is full the newest samples are dropped and counted), and
//! the consumer never waits (when it is empty the caller gets fewer samples than it asked for).

use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

struct Shared {
    buf: Box<[AtomicU32]>,
    mask: usize,
    /// Total samples ever written / read (wrapping arithmetic on the difference is exact).
    head: AtomicUsize,
    tail: AtomicUsize,
    dropped: AtomicU64,
}

pub struct Producer(Arc<Shared>);
pub struct Consumer(Arc<Shared>);

/// A ring holding at least `capacity` samples.
pub fn ring(capacity: usize) -> (Producer, Consumer) {
    let cap = capacity.max(2).next_power_of_two();
    let s = Arc::new(Shared {
        buf: (0..cap).map(|_| AtomicU32::new(0)).collect(),
        mask: cap - 1,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        dropped: AtomicU64::new(0),
    });
    (Producer(s.clone()), Consumer(s))
}

impl Producer {
    /// Write as many samples as fit; returns how many were written. The rest are dropped and
    /// counted.
    pub fn push(&self, x: &[f32]) -> usize {
        let s = &*self.0;
        let head = s.head.load(Ordering::Relaxed);
        let tail = s.tail.load(Ordering::Acquire);
        let free = s.buf.len() - head.wrapping_sub(tail);
        let n = x.len().min(free);
        for (i, v) in x[..n].iter().enumerate() {
            s.buf[head.wrapping_add(i) & s.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        s.head.store(head.wrapping_add(n), Ordering::Release);
        if n < x.len() {
            s.dropped.fetch_add((x.len() - n) as u64, Ordering::Relaxed);
        }
        n
    }

    pub fn dropped(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }
}

impl Consumer {
    pub fn len(&self) -> usize {
        let s = &*self.0;
        s.head
            .load(Ordering::Acquire)
            .wrapping_sub(s.tail.load(Ordering::Relaxed))
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Read up to `out.len()` samples; returns how many.
    pub fn pop(&self, out: &mut [f32]) -> usize {
        let s = &*self.0;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        let n = out.len().min(head.wrapping_sub(tail));
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(s.buf[tail.wrapping_add(i) & s.mask].load(Ordering::Relaxed));
        }
        s.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }

    /// Throw away the oldest `n` samples (to catch up when the producer has run ahead).
    pub fn skip(&self, n: usize) {
        let s = &*self.0;
        let tail = s.tail.load(Ordering::Relaxed);
        let head = s.head.load(Ordering::Acquire);
        let n = n.min(head.wrapping_sub(tail));
        s.tail.store(tail.wrapping_add(n), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_in_comes_out_in_order_and_full_rings_drop_the_newest() {
        let (p, c) = ring(8);
        assert_eq!(p.push(&[1.0, 2.0, 3.0]), 3);
        let mut o = [0.0; 5];
        assert_eq!(c.pop(&mut o), 3);
        assert_eq!(&o[..3], &[1.0, 2.0, 3.0]);
        assert_eq!(p.push(&[0.0; 10]), 8);
        assert_eq!(p.dropped(), 2);
        c.skip(100);
        assert!(c.is_empty());
    }

    #[test]
    fn two_threads_move_a_million_samples_without_loss_or_reordering() {
        let (p, c) = ring(1024);
        let n = 1_000_000usize;
        let t = std::thread::spawn(move || {
            let mut sent = 0usize;
            while sent < n {
                let chunk: Vec<f32> = (sent..(sent + 100).min(n)).map(|i| i as f32).collect();
                let w = p.push(&chunk);
                sent += w;
                if w == 0 {
                    std::thread::yield_now();
                }
            }
        });
        let (mut got, mut buf) = (0usize, [0.0f32; 256]);
        while got < n {
            let k = c.pop(&mut buf);
            for (i, v) in buf[..k].iter().enumerate() {
                assert_eq!(*v, (got + i) as f32);
            }
            got += k;
            if k == 0 {
                std::thread::yield_now();
            }
        }
        t.join().unwrap();
    }
}
