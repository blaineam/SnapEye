//! Hosting the clean-up in a Studio audio chain next to VST3 plug-ins.
//!
//! `CleanPlugin` is a [`PluginInstance`] (mono blocks, reported latency, saved settings) and
//! hands out a [`Control`] that the control surface keeps: it changes settings, starts Learn,
//! freezes, and reads the status for the "working" meters, all without a lock the audio thread
//! can wait on (the audio thread only ever `try_lock`s).
//!
//! Register one factory per channel so each channel's `Control` can be found:
//!
//! ```ignore
//! let (plugin, control) = CleanPlugin::new(rate, Role::Feed, Settings::preset(Preset::Microphone));
//! controls.insert(channel_id, control);
//! ```

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use studio_audio::plugin::{PluginError, PluginInstance, StereoPluginInstance};

use crate::{Cleanup, LearnState, Role, Settings, Status};

/// Plug-in id of a built-in clean-up slot (a host may append `:<channel>` to keep them apart).
pub const PLUGIN_ID: &str = "builtin:clean";

struct Shared {
    pending: Mutex<Option<Settings>>,
    status: Mutex<Option<Status>>,
    learn: AtomicBool,
    freeze: Mutex<Option<bool>>,
    current: Mutex<Settings>,
}

/// The handle the control surface keeps for one clean-up instance.
#[derive(Clone)]
pub struct Control {
    shared: Arc<Shared>,
}

impl Control {
    /// Replace the settings (applied at the next control step of the audio thread).
    pub fn set_settings(&self, s: Settings) {
        let s = s.sanitized();
        *self.shared.current.lock().unwrap() = s.clone();
        *self.shared.pending.lock().unwrap() = Some(s);
    }

    pub fn settings(&self) -> Settings {
        self.shared.current.lock().unwrap().clone()
    }

    /// Start a Learn pass.
    pub fn learn(&self) {
        self.shared.learn.store(true, Ordering::Release);
    }

    pub fn set_frozen(&self, on: bool) {
        *self.shared.freeze.lock().unwrap() = Some(on);
    }

    /// The latest status (None until a block has been processed).
    pub fn status(&self) -> Option<Status> {
        *self.shared.status.lock().unwrap()
    }

    pub fn learn_state(&self) -> LearnState {
        self.status().map_or(LearnState::Idle, |s| s.learn)
    }
}

fn shared_new(settings: &Settings) -> Arc<Shared> {
    Arc::new(Shared {
        pending: Mutex::new(None),
        status: Mutex::new(None),
        learn: AtomicBool::new(false),
        freeze: Mutex::new(None),
        current: Mutex::new(settings.clone()),
    })
}

/// Take what the control thread asked for; never waits on it (a held lock is tried again next block).
fn sync_in(inner: &mut Cleanup, shared: &Shared) {
    if let Ok(mut p) = shared.pending.try_lock() {
        if let Some(s) = p.take() {
            inner.set_settings(s);
        }
    }
    if shared.learn.swap(false, Ordering::AcqRel) {
        inner.learn();
    }
    if let Ok(mut f) = shared.freeze.try_lock() {
        if let Some(on) = f.take() {
            inner.set_frozen(on);
        }
    }
}

fn sync_out(inner: &Cleanup, shared: &Shared) {
    if let Ok(mut st) = shared.status.try_lock() {
        *st = Some(inner.status());
    }
}

fn load(inner: &mut Cleanup, shared: &Shared, state: &[u8]) -> Result<(), PluginError> {
    let s: Settings = serde_json::from_slice(state)
        .map_err(|e| PluginError::Failed(format!("clean-up settings: {e}")))?;
    let s = s.sanitized();
    *shared.current.lock().unwrap() = s.clone();
    inner.set_settings(s);
    Ok(())
}

pub struct CleanPlugin {
    inner: Cleanup,
    shared: Arc<Shared>,
}

impl CleanPlugin {
    pub fn new(rate: u32, role: Role, settings: Settings) -> (CleanPlugin, Control) {
        let settings = settings.sanitized();
        let shared = shared_new(&settings);
        (
            CleanPlugin {
                inner: Cleanup::new(rate as f32, 1, role, settings),
                shared: shared.clone(),
            },
            Control { shared },
        )
    }
}

impl PluginInstance for CleanPlugin {
    fn latency_samples(&self) -> u32 {
        self.inner.latency_samples()
    }

    fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError> {
        sync_in(&mut self.inner, &self.shared);
        self.inner.process(block);
        sync_out(&self.inner, &self.shared);
        Ok(())
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        serde_json::to_vec(self.inner.settings()).ok()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), PluginError> {
        load(&mut self.inner, &self.shared, state)
    }
}

/// The clean-up on both sides of a bus together: dynamics, loudness and the true-peak limiter are
/// linked, so the stereo image holds. Register with `BuiltinHost::register_stereo`.
pub struct StereoCleanPlugin {
    inner: Cleanup,
    shared: Arc<Shared>,
}

impl StereoCleanPlugin {
    pub fn new(rate: u32, role: Role, settings: Settings) -> (StereoCleanPlugin, Control) {
        let settings = settings.sanitized();
        let shared = shared_new(&settings);
        (
            StereoCleanPlugin {
                inner: Cleanup::new(rate as f32, 2, role, settings),
                shared: shared.clone(),
            },
            Control { shared },
        )
    }
}

impl StereoPluginInstance for StereoCleanPlugin {
    fn latency_samples(&self) -> u32 {
        self.inner.latency_samples()
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32]) -> Result<(), PluginError> {
        sync_in(&mut self.inner, &self.shared);
        self.inner.process_stereo(l, r);
        sync_out(&self.inner, &self.shared);
        Ok(())
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        serde_json::to_vec(self.inner.settings()).ok()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), PluginError> {
        load(&mut self.inner, &self.shared, state)
    }
}
