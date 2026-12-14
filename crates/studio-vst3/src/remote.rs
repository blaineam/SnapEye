//! Plugins in their own process.
//!
//! Each plugin runs in a `studio-vst3-worker` child. Audio goes through a shared-memory file the
//! two processes map; a one-byte-tag message over the child's pipes rings the doorbell. A plugin
//! that crashes (the child dies), hangs (no answer within the deadline) or errors is reported as a
//! [`PluginError`], which `studio_audio::plugin::Chain` turns into "bypassed and reported". The
//! stream itself is never in the plugin's address space.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use memmap2::MmapMut;
use studio_audio::plugin::{
    ParamInfo, PluginError, PluginFormat, PluginHost, PluginInfo, PluginInstance,
};

use crate::proto::*;
use crate::scan::{binary_in_bundle, default_folders, find_plugins};

/// The audio block size the worker is set up for; longer blocks are sent in pieces.
pub const MAX_BLOCK: usize = 2048;

static NEXT: AtomicU64 = AtomicU64::new(0);

pub struct RemotePlugin {
    name: String,
    child: Child,
    stdin: ChildStdin,
    replies: Receiver<(u8, Vec<u8>)>,
    map: MmapMut,
    shm_path: PathBuf,
    latency: u32,
    process_deadline: Duration,
    dead: Option<String>,
}

impl RemotePlugin {
    /// Start a worker for the plugin class `class_id` in `binary`. `worker` is the path of the
    /// `studio-vst3-worker` executable.
    pub fn spawn(
        worker: &Path,
        binary: &Path,
        class_id: &str,
        sample_rate: u32,
        load_deadline: Duration,
    ) -> Result<RemotePlugin, PluginError> {
        let name = class_id.to_string();
        let fail = |m: String| PluginError::LoadFailed(name.clone(), m);
        let shm_path = std::env::temp_dir().join(format!(
            "studio-vst3-{}-{}.shm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&shm_path)
            .map_err(|e| fail(e.to_string()))?;
        file.set_len(shm_len(MAX_BLOCK) as u64)
            .map_err(|e| fail(e.to_string()))?;
        let map = unsafe { MmapMut::map_mut(&file) }.map_err(|e| fail(e.to_string()))?;
        drop(file);
        let mut child = Command::new(worker)
            .arg("run")
            .arg(binary)
            .arg(class_id)
            .arg(sample_rate.to_string())
            .arg(MAX_BLOCK.to_string())
            .arg(&shm_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                let _ = std::fs::remove_file(&shm_path);
                fail(format!("could not start the plugin worker: {e}"))
            })?;
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (tx, replies) = channel();
        std::thread::spawn(move || {
            while let Ok(m) = recv(&mut stdout) {
                if tx.send(m).is_err() {
                    break;
                }
            }
            // dropping `tx` tells the engine the worker is gone
        });
        let mut p = RemotePlugin {
            name: name.clone(),
            child,
            stdin,
            replies,
            map,
            shm_path,
            latency: 0,
            process_deadline: Duration::from_millis(500),
            dead: None,
        };
        match p.replies.recv_timeout(load_deadline) {
            Ok((READY, l)) => {
                p.latency = u32::from_le_bytes(l[..4].try_into().unwrap_or([0; 4]));
                Ok(p)
            }
            Ok((_, msg)) => Err(fail(String::from_utf8_lossy(&msg).into_owned())),
            Err(RecvTimeoutError::Timeout) => Err(fail("the plugin took too long to load".into())),
            Err(RecvTimeoutError::Disconnected) => {
                Err(fail("the plugin crashed while loading".into()))
            }
        }
    }

    /// How long a block may take before the plugin is declared hung. Default 500 ms.
    pub fn set_deadline(&mut self, d: Duration) {
        self.process_deadline = d;
    }

    /// `Some(why)` once the plugin has crashed, hung or failed for good.
    pub fn failure(&self) -> Option<&str> {
        self.dead.as_deref()
    }

    fn die(&mut self, why: &str) -> PluginError {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.dead = Some(why.to_string());
        PluginError::Failed(format!("{}: {why}", self.name))
    }

    fn ask(
        &mut self,
        tag: u8,
        payload: &[u8],
        deadline: Duration,
    ) -> Result<(u8, Vec<u8>), PluginError> {
        if let Some(why) = &self.dead {
            return Err(PluginError::Failed(format!("{}: {why}", self.name)));
        }
        if send(&mut self.stdin, tag, payload).is_err() {
            return Err(self.die("the plugin crashed"));
        }
        // Wait in short slices. A worker that has exited is a crash at once (its pipe can take a
        // while to report it, on Windows while the crash is being reported to the system), and the
        // time limit counts only time this thread ran on schedule: when the machine stalls, the
        // plugin is not blamed for it.
        let mut silence = Silence::new(deadline);
        loop {
            let slice = silence.left().min(SLICE);
            let began = Instant::now();
            match self.replies.recv_timeout(slice) {
                Ok(r) => return Ok(r),
                Err(RecvTimeoutError::Disconnected) => return Err(self.die("the plugin crashed")),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return Err(self.die("the plugin crashed"));
            }
            silence.add(slice, began.elapsed());
            if silence.expired() {
                // One last look: a worker that died while this thread was waiting is a crash, not a hang.
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return Err(self.die("the plugin crashed"));
                }
                return Err(self.die("the plugin stopped responding"));
            }
        }
    }
}

/// How long to wait before looking at the worker again.
const SLICE: Duration = Duration::from_millis(10);

/// How long a plugin has been silent, counting only time this thread demonstrably ran on time.
/// A wait of `asked` that took much longer than that means the machine stalled (a loaded runner, a
/// laptop waking, swapping): the worker was starved as much as we were, so the overshoot is not
/// held against it. A plugin that is hung stays silent through every slice and runs out its limit.
#[derive(Debug)]
pub(crate) struct Silence {
    limit: Duration,
    silent: Duration,
}

impl Silence {
    /// How late a wake-up may be before it counts as a stall.
    const SLACK: Duration = Duration::from_millis(5);

    pub(crate) fn new(limit: Duration) -> Self {
        Silence {
            limit,
            silent: Duration::ZERO,
        }
    }

    pub(crate) fn add(&mut self, asked: Duration, took: Duration) {
        self.silent += took.min(asked + Self::SLACK);
    }

    pub(crate) fn expired(&self) -> bool {
        self.silent >= self.limit
    }

    pub(crate) fn left(&self) -> Duration {
        self.limit.saturating_sub(self.silent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_runs_out_on_time_when_the_machine_keeps_up() {
        let mut s = Silence::new(Duration::from_millis(500));
        let mut slices = 0;
        while !s.expired() {
            s.add(SLICE, SLICE);
            slices += 1;
        }
        assert_eq!(slices, 50);
    }

    #[test]
    fn a_stall_is_not_held_against_the_plugin() {
        let mut s = Silence::new(Duration::from_millis(500));
        // the machine froze for two seconds in the middle of one 10 ms wait
        s.add(SLICE, Duration::from_secs(2));
        assert!(!s.expired(), "{s:?}");
        assert!(s.left() > Duration::from_millis(480), "{s:?}");
        // but silence that goes on after the stall still counts
        for _ in 0..60 {
            s.add(SLICE, SLICE);
        }
        assert!(s.expired());
    }

    #[test]
    fn small_lateness_still_counts_so_a_hang_is_found_in_bounded_time() {
        let mut s = Silence::new(Duration::from_millis(500));
        for _ in 0..200 {
            if s.expired() {
                break;
            }
            s.add(SLICE, SLICE + Duration::from_millis(4));
        }
        assert!(s.expired());
    }
}

/// What a worker's own editor window looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub visible: bool,
    pub width: u32,
    pub height: u32,
    pub child_width: u32,
    pub child_height: u32,
    pub painted: bool,
}

impl RemotePlugin {
    /// Ask the worker about its own editor window (macOS), for tests and diagnostics.
    pub fn editor_window_info(&mut self) -> Option<WindowInfo> {
        match self.ask(WINDOW_INFO, &[], Duration::from_secs(5)).ok()? {
            (DATA, b) if b.len() >= 18 => {
                let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
                Some(WindowInfo {
                    visible: b[0] != 0,
                    width: u(1),
                    height: u(5),
                    child_width: u(9),
                    child_height: u(13),
                    painted: b[17] != 0,
                })
            }
            _ => None,
        }
    }
}

impl PluginInstance for RemotePlugin {
    fn latency_samples(&self) -> u32 {
        if self.dead.is_some() {
            0
        } else {
            self.latency
        }
    }

    fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError> {
        for piece in block.chunks_mut(MAX_BLOCK) {
            let n = piece.len();
            for (i, s) in piece.iter().enumerate() {
                self.map[i * 4..i * 4 + 4].copy_from_slice(&s.to_le_bytes());
            }
            let deadline = self.process_deadline;
            match self.ask(PROCESS, &(n as u32).to_le_bytes(), deadline)? {
                (OK, l) => self.latency = u32::from_le_bytes(l[..4].try_into().unwrap_or([0; 4])),
                (_, msg) => {
                    let why = String::from_utf8_lossy(&msg).into_owned();
                    return Err(self.die(&why));
                }
            }
            let base = MAX_BLOCK * 4;
            for (i, s) in piece.iter_mut().enumerate() {
                *s = f32::from_le_bytes(
                    self.map[base + i * 4..base + i * 4 + 4].try_into().unwrap(),
                );
            }
        }
        Ok(())
    }

    fn parameters(&mut self) -> Vec<ParamInfo> {
        match self.ask(LIST_PARAMS, &[], Duration::from_secs(5)) {
            Ok((DATA, b)) => decode_params(&b)
                .into_iter()
                .map(|(id, default, steps, name)| ParamInfo {
                    id,
                    name,
                    default,
                    steps,
                })
                .collect(),
            _ => vec![],
        }
    }

    fn param(&mut self, id: u32) -> Option<f64> {
        match self.ask(GET_PARAM, &id.to_le_bytes(), Duration::from_secs(5)) {
            Ok((DATA, b)) if b.len() >= 8 => Some(f64::from_le_bytes(b[..8].try_into().unwrap())),
            _ => None,
        }
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<(), PluginError> {
        let mut m = id.to_le_bytes().to_vec();
        m.extend(value.to_le_bytes());
        match self.ask(SET_PARAM, &m, Duration::from_millis(500))? {
            (OK, _) => Ok(()),
            (_, msg) => Err(PluginError::Failed(
                String::from_utf8_lossy(&msg).into_owned(),
            )),
        }
    }

    fn open_editor(&mut self, parent: u64) -> Result<(u32, u32), PluginError> {
        match self.ask(OPEN_EDITOR, &parent.to_le_bytes(), Duration::from_secs(10))? {
            (DATA, b) if b.len() >= 8 => Ok((
                u32::from_le_bytes(b[0..4].try_into().unwrap()),
                u32::from_le_bytes(b[4..8].try_into().unwrap()),
            )),
            (_, msg) => Err(PluginError::Failed(
                String::from_utf8_lossy(&msg).into_owned(),
            )),
        }
    }

    fn editor_resize_request(&mut self) -> Option<(u32, u32)> {
        match self.ask(POLL_RESIZE, &[], Duration::from_secs(5)) {
            Ok((DATA, b)) if b.len() >= 8 => Some((
                u32::from_le_bytes(b[0..4].try_into().unwrap()),
                u32::from_le_bytes(b[4..8].try_into().unwrap()),
            )),
            _ => None,
        }
    }

    fn editor_resized(&mut self, width: u32, height: u32) {
        let mut m = width.to_le_bytes().to_vec();
        m.extend(height.to_le_bytes());
        let _ = self.ask(EDITOR_SIZE, &m, Duration::from_secs(5));
    }

    fn set_editor_window(&mut self, visible: bool, x: i32, y: i32) {
        let mut m = vec![visible as u8];
        m.extend(x.to_le_bytes());
        m.extend(y.to_le_bytes());
        let _ = self.ask(SET_WINDOW, &m, Duration::from_secs(5));
    }

    fn close_editor(&mut self) {
        let _ = self.ask(CLOSE_EDITOR, &[], Duration::from_secs(5));
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        match self.ask(GET_STATE, &[], Duration::from_secs(5)) {
            Ok((DATA, s)) => Some(s),
            _ => None,
        }
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), PluginError> {
        match self.ask(SET_STATE, state, Duration::from_secs(5))? {
            (OK, l) => {
                self.latency = u32::from_le_bytes(l[..4].try_into().unwrap_or([0; 4]));
                Ok(())
            }
            (_, msg) => Err(PluginError::Failed(
                String::from_utf8_lossy(&msg).into_owned(),
            )),
        }
    }
}

impl Drop for RemotePlugin {
    fn drop(&mut self) {
        let _ = send(&mut self.stdin, QUIT, &[]);
        let _ = self.stdin.flush();
        // Give it a moment to leave on its own, then make sure.
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.shm_path);
    }
}

/// Finds plugins and runs each one in its own worker. Implements the engine's [`PluginHost`].
pub struct RemoteHost {
    worker: PathBuf,
    folders: Vec<PathBuf>,
    index: BTreeMap<String, PathBuf>,
}

impl RemoteHost {
    pub fn new(worker: PathBuf) -> Self {
        RemoteHost {
            worker,
            folders: default_folders(),
            index: BTreeMap::new(),
        }
    }

    pub fn with_folders(mut self, folders: Vec<PathBuf>) -> Self {
        self.folders = folders;
        self
    }

    /// Ask a worker what is in one plugin file. A plugin that crashes or hangs while being
    /// scanned is simply skipped.
    pub fn scan_file(&self, binary: &Path) -> Vec<PluginInfo> {
        let Ok(mut child) = Command::new(&self.worker)
            .arg("scan")
            .arg(binary)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return vec![];
        };
        let mut stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
            let _ = tx.send(s);
        });
        let text = match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(t) => t,
            Err(_) => {
                let _ = child.kill();
                String::new()
            }
        };
        let _ = child.wait();
        text.lines()
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some(PluginInfo {
                    id: p.next()?.to_string(),
                    name: p.next()?.to_string(),
                    vendor: p.next().unwrap_or("").to_string(),
                    format: PluginFormat::Vst3,
                })
            })
            .collect()
    }
}

impl PluginHost for RemoteHost {
    fn scan(&mut self) -> Vec<PluginInfo> {
        let mut out = vec![];
        let files: Vec<PathBuf> = self.folders.iter().flat_map(|f| find_plugins(f)).collect();
        for f in files {
            let Some(bin) = binary_in_bundle(&f) else {
                continue;
            };
            for info in self.scan_file(&bin) {
                self.index.insert(info.id.clone(), bin.clone());
                out.push(info);
            }
        }
        out
    }

    fn load(
        &mut self,
        plugin: &str,
        sample_rate: u32,
    ) -> Result<Box<dyn PluginInstance>, PluginError> {
        let Some(bin) = self.index.get(plugin) else {
            return Err(PluginError::Missing(plugin.into()));
        };
        Ok(Box::new(RemotePlugin::spawn(
            &self.worker,
            bin,
            plugin,
            sample_rate,
            Duration::from_secs(20),
        )?))
    }

    fn sandboxed(&self) -> bool {
        true
    }
}

impl RemoteHost {
    /// Tell the host where a plugin lives without scanning (a project file remembers paths).
    pub fn register(&mut self, class_id: &str, binary: PathBuf) {
        self.index.insert(class_id.into(), binary);
    }
}
