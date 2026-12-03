#![allow(dead_code)]
use studio_clean::{Cleanup, Role, Settings};

pub const RATE: f32 = 48000.0;

/// Run a mono signal through a fresh chain; returns the output and the reported latency.
pub fn run(settings: Settings, role: Role, x: &[f32]) -> (Vec<f32>, usize) {
    let mut c = Cleanup::new(RATE, 1, role, settings);
    let lat = c.latency_samples() as usize;
    let mut y = x.to_vec();
    c.process(&mut y);
    (y, lat)
}

/// Remove the reported latency so output lines up with input.
pub fn align(y: &[f32], lat: usize) -> Vec<f32> {
    y[lat.min(y.len())..].to_vec()
}
