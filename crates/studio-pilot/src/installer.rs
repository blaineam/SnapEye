//! First-use download of the speech engine: the Vosk library (Apache-2.0) and a small English model,
//! from their official release URLs, each checked against a SHA-256 pinned here before anything is
//! unpacked. Nothing is bundled with SnapEye; the files go in the app's own data folder.
//!
//! The download itself is done by the system's `curl` (present on Windows 10 and later, macOS and
//! nearly every Linux): HTTPS only, certificates checked by the OS, no new network stack linked in.
//! Tests point the installer at a local server and set `allow_http`.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug)]
pub struct Artifact {
    /// What the operator sees ("Speech engine", "English speech model").
    pub label: String,
    pub url: String,
    /// Lower-case hex SHA-256 of the downloaded archive.
    pub sha256: String,
    /// Size in bytes (for the progress bar).
    pub size: u64,
    /// Folder under the install dir the archive is unpacked into.
    pub dest: String,
    /// Drop the archive's top folder and keep files flat (the library), or keep the layout (the model).
    pub flatten: bool,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub artifacts: Vec<Artifact>,
    /// File name of the library inside `vosk/` and folder name of the model inside `model/`.
    pub lib_file: String,
    pub model_dir: String,
    /// Plain `http://` allowed (tests against a local server only).
    pub allow_http: bool,
}

const MODEL: (&str, &str, u64) = (
    "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip",
    "30f26242c4eb449f948e42cb302dd7a686cb29a3423a8367f99ff41780942498",
    41_205_931,
);

/// The official release for this platform, or `None` where no library is published for it here.
pub fn official_plan() -> Option<Plan> {
    let (url, sha, size, lib) = if cfg!(all(windows, target_arch = "x86_64")) {
        (
            "https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-win64-0.3.45.zip",
            "f1dcc9cca460630f81ea8f71794f69c80bed6556d2a4e6237b5785e1d2dff34b",
            14_882_445,
            "libvosk.dll",
        )
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        (
            "https://github.com/alphacep/vosk-api/releases/download/v0.3.45/vosk-linux-x86_64-0.3.45.zip",
            "bbdc8ed85c43979f6443142889770ea95cbfbc56cffb5c5dcd73afa875c5fbb2",
            7_185_065,
            "libvosk.so",
        )
    } else {
        return None;
    };
    Some(Plan {
        artifacts: vec![
            Artifact {
                label: "Speech engine (Vosk)".into(),
                url: url.into(),
                sha256: sha.into(),
                size,
                dest: "vosk".into(),
                flatten: true,
            },
            Artifact {
                label: "English speech model (small)".into(),
                url: MODEL.0.into(),
                sha256: MODEL.1.into(),
                size: MODEL.2,
                dest: "model".into(),
                flatten: false,
            },
        ],
        lib_file: lib.into(),
        model_dir: "vosk-model-small-en-us-0.15".into(),
        allow_http: false,
    })
}

/// What an installed engine looks like on disk, if it is all there.
pub fn installed(dir: &Path, plan: &Plan) -> Option<(PathBuf, PathBuf)> {
    let lib = dir.join("vosk").join(&plan.lib_file);
    let model = dir.join("model").join(&plan.model_dir);
    (dir.join("vosk/.ok").exists()
        && dir.join("model/.ok").exists()
        && lib.is_file()
        && model.is_dir())
    .then_some((lib, model))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Downloading,
    Verifying,
    Unpacking,
    Ready,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct InstallStatus {
    pub phase: Phase,
    /// Which artifact is being worked on.
    pub item: String,
    pub done: u64,
    pub total: u64,
    pub error: String,
}

impl Default for InstallStatus {
    fn default() -> Self {
        InstallStatus {
            phase: Phase::Idle,
            item: String::new(),
            done: 0,
            total: 0,
            error: String::new(),
        }
    }
}

#[derive(Clone, Default)]
pub struct Installer {
    status: Arc<Mutex<InstallStatus>>,
}

impl Installer {
    pub fn status(&self) -> InstallStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn busy(&self) -> bool {
        matches!(
            self.status().phase,
            Phase::Downloading | Phase::Verifying | Phase::Unpacking
        )
    }

    /// Download, verify and unpack everything in the background. A second call while one runs does nothing.
    pub fn start(&self, plan: Plan, dir: PathBuf) {
        if self.busy() {
            return;
        }
        let st = self.status.clone();
        if let Ok(mut s) = st.lock() {
            *s = InstallStatus::default();
        }
        std::thread::Builder::new()
            .name("speech-install".into())
            .spawn(move || {
                let res = run(&plan, &dir, &st);
                if let Ok(mut s) = st.lock() {
                    match res {
                        Ok(()) => {
                            s.phase = Phase::Ready;
                            s.error.clear();
                        }
                        Err(e) => {
                            s.phase = Phase::Failed;
                            s.error = e;
                        }
                    }
                }
            })
            .ok();
    }

    /// Mark ready without downloading (already installed on disk).
    pub fn mark_ready(&self) {
        if let Ok(mut s) = self.status.lock() {
            s.phase = Phase::Ready;
        }
    }
}

fn set(st: &Arc<Mutex<InstallStatus>>, f: impl FnOnce(&mut InstallStatus)) {
    if let Ok(mut s) = st.lock() {
        f(&mut s);
    }
}

fn run(plan: &Plan, dir: &Path, st: &Arc<Mutex<InstallStatus>>) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Cannot use {}: {e}", dir.display()))?;
    for a in &plan.artifacts {
        if dir.join(&a.dest).join(".ok").exists() {
            continue;
        }
        if !(a.url.starts_with("https://") || plan.allow_http && a.url.starts_with("http://")) {
            return Err(format!("{}: only https downloads are allowed", a.label));
        }
        set(st, |s| {
            s.phase = Phase::Downloading;
            s.item = a.label.clone();
            s.done = 0;
            s.total = a.size;
        });
        let part = dir.join(format!("{}.part", a.dest));
        let _ = fs::remove_file(&part);
        download(a, &part, plan.allow_http, st)?;
        set(st, |s| s.phase = Phase::Verifying);
        let got = sha256_file(&part)?;
        if got != a.sha256 {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "{}: the download does not match its published checksum, so nothing was installed",
                a.label
            ));
        }
        set(st, |s| s.phase = Phase::Unpacking);
        let tmp = dir.join(format!("{}.tmp", a.dest));
        let _ = fs::remove_dir_all(&tmp);
        unpack(&part, &tmp, a.flatten)?;
        fs::write(tmp.join(".ok"), &a.sha256).map_err(|e| e.to_string())?;
        let fin = dir.join(&a.dest);
        let _ = fs::remove_dir_all(&fin);
        fs::rename(&tmp, &fin).map_err(|e| format!("{}: {e}", a.label))?;
        let _ = fs::remove_file(&part);
    }
    if installed(dir, plan).is_none() {
        return Err("The speech engine did not unpack as expected".into());
    }
    Ok(())
}

fn download(
    a: &Artifact,
    part: &Path,
    allow_http: bool,
    st: &Arc<Mutex<InstallStatus>>,
) -> Result<(), String> {
    let mut cmd = Command::new(std::env::var("SNAPEYE_CURL").unwrap_or_else(|_| "curl".into()));
    cmd.args(["--fail", "--silent", "--show-error", "--location"]);
    if allow_http {
        cmd.args(["--proto", "=http,https"]);
    } else {
        cmd.args(["--proto", "=https", "--proto-redir", "=https", "--tlsv1.2"]);
    }
    cmd.args(["--max-time", "3600", "-o"])
        .arg(part)
        .arg(&a.url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start curl to download {}: {e}", a.label))?;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                if status.success() {
                    let size = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
                    set(st, |s| s.done = size);
                    return Ok(());
                }
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = e.read_to_string(&mut err);
                }
                let _ = fs::remove_file(part);
                return Err(format!("Downloading {} failed: {}", a.label, err.trim()));
            }
            None => {
                let size = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
                set(st, |s| s.done = size);
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn sha256_file(p: &Path) -> Result<String, String> {
    let mut f = fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Unpack a zip, refusing anything that would land outside `out`.
fn unpack(zip_path: &Path, out: &Path, flatten: bool) -> Result<(), String> {
    let f = fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("Not a valid archive: {e}"))?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let raw = PathBuf::from(e.name().map_err(|e| e.to_string())?.replace('\\', "/"));
        let mut rel = PathBuf::new();
        for c in raw.components() {
            match c {
                Component::Normal(p) => rel.push(p),
                _ => return Err("The archive has an unsafe path in it".into()),
            }
        }
        let target = if flatten {
            out.join(
                rel.file_name()
                    .ok_or("The archive has an empty name in it")?,
            )
        } else {
            out.join(&rel)
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut w = fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
    }
    Ok(())
}
