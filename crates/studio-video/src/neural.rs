//! Layer 2 of the chroma/background pipeline: neural matting. A neural matter is a [`Keyer`]
//! (picture in, foreground and alpha out), so it plugs in wherever the external keyer does
//! (`KeyedSource`). The real implementation, ONNX Runtime running a permissively licensed model
//! the user downloads, is not built yet; what is here is the contract and a deterministic fake
//! so the rest of the pipeline is tested in CI without a model.
//!
//! Model candidates and what is known (check the LICENSE file of the pinned commit, and the
//! weights' own terms, before choosing; never bundle weights):
//! - MODNet (ZHKKKe): the current README says code, models and demos are Apache-2.0; older
//!   snapshots said CC BY-NC-SA, so a pinned recent commit must be checked. Portrait matting.
//! - BackgroundMattingV2 (PeterL1n): MIT for the repository; no separate statement for the
//!   weights was found. Needs a clean background plate.
//! - Robust Video Matting: believed GPL-3.0 (compatible with AGPL), not verified here.
//! - CorridorKey (Corridor Digital): CC BY-NC-SA 4.0 and their own terms, non-commercial. It
//!   must never be bundled or linked; a user who installs it themselves can use it through the
//!   external-keyer hook (`crate::keyer`).

use crate::frame::Frame;
use crate::keyer::{Keyer, KeyerError};

/// Where a user-installed model lives and what it is called, for the settings screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub name: String,
    pub licence: String,
    pub weights_path: std::path::PathBuf,
}

/// A deterministic stand-in for a neural matter: an ellipse in the middle of the picture is the
/// subject (alpha 1) with a soft edge, everything else is background (alpha 0). The foreground
/// colour is the input colour.
pub struct FakeNeuralKeyer {
    /// Softness of the edge, as a fraction of the ellipse radius.
    pub edge: f32,
    pub calls: u32,
}

impl Default for FakeNeuralKeyer {
    fn default() -> Self {
        FakeNeuralKeyer {
            edge: 0.15,
            calls: 0,
        }
    }
}

impl Keyer for FakeNeuralKeyer {
    fn key(&mut self, f: &Frame) -> Result<Frame, KeyerError> {
        self.calls += 1;
        let mut out = f.clone();
        let (cx, cy) = (f.width as f32 / 2.0, f.height as f32 / 2.0);
        for y in 0..f.height {
            for x in 0..f.width {
                let (dx, dy) = (
                    (x as f32 + 0.5 - cx) / (cx * 0.6),
                    (y as f32 + 0.5 - cy) / (cy * 0.8),
                );
                let r = (dx * dx + dy * dy).sqrt();
                let a = ((1.0 - r) / self.edge.max(0.001)).clamp(0.0, 1.0);
                let i = (y as usize * f.width as usize + x as usize) * 4 + 3;
                out.rgba[i] = (f32::from(out.rgba[i]) * a).round() as u8;
            }
        }
        Ok(out)
    }
}

// ---- the real matter: pre- and post-processing (pure, tested everywhere) -----------------------

/// The input size a matting network is run at for a frame: the shorter side `short` (512 for
/// MODNet's reference size), the longer side in proportion, both rounded up to a multiple of 32,
/// which the network needs.
pub fn model_input_size(w: u32, h: u32, short: u32) -> (u32, u32) {
    let up32 = |n: f32| ((n / 32.0).ceil().max(1.0) as u32) * 32;
    if w >= h {
        (
            up32(short as f32 * w as f32 / h.max(1) as f32),
            up32(short as f32),
        )
    } else {
        (
            up32(short as f32),
            up32(short as f32 * h as f32 / w.max(1) as f32),
        )
    }
}

/// Bilinear resize of a single-channel f32 plane.
pub fn resize_plane(src: &[f32], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<f32> {
    let mut out = Vec::with_capacity(dw as usize * dh as usize);
    let (sx, sy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    for y in 0..dh {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, sh as f32 - 1.0);
        let (y0, ty) = (fy.floor() as usize, fy.fract());
        let y1 = (y0 + 1).min(sh as usize - 1);
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, sw as f32 - 1.0);
            let (x0, tx) = (fx.floor() as usize, fx.fract());
            let x1 = (x0 + 1).min(sw as usize - 1);
            let at = |xx: usize, yy: usize| src[yy * sw as usize + xx];
            let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
            let bot = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
            out.push(top * (1.0 - ty) + bot * ty);
        }
    }
    out
}

/// The network input: NCHW floats, the picture resized to `(dw, dh)` and normalised to -1..1
/// (`(v / 255 - 0.5) / 0.5`, MODNet's convention).
pub fn prepare_input(f: &Frame, dw: u32, dh: u32) -> Vec<f32> {
    let n = f.width as usize * f.height as usize;
    let mut planes: Vec<Vec<f32>> = (0..3).map(|_| Vec::with_capacity(n)).collect();
    for p in f.rgba.as_chunks::<4>().0 {
        for (c, plane) in planes.iter_mut().enumerate() {
            plane.push(f32::from(p[c]) / 255.0);
        }
    }
    let mut out = Vec::with_capacity(3 * dw as usize * dh as usize);
    for plane in &planes {
        out.extend(
            resize_plane(plane, f.width, f.height, dw, dh)
                .into_iter()
                .map(|v| (v - 0.5) / 0.5),
        );
    }
    out
}

/// Turn the network's matte (`mw` x `mh`, 0..1) into the keyed picture: the input colours with
/// the matte (resized to the picture) as alpha, multiplied into any alpha already there.
pub fn apply_matte(f: &Frame, matte: &[f32], mw: u32, mh: u32) -> Frame {
    let plane = resize_plane(matte, mw, mh, f.width, f.height);
    let mut out = f.clone();
    for (p, m) in out.rgba.as_chunks_mut::<4>().0.iter_mut().zip(plane) {
        p[3] = (f32::from(p[3]) * m.clamp(0.0, 1.0)).round() as u8;
    }
    out
}

/// Where to get a model and what its terms are, shown to the user before they download it. The
/// app never bundles weights; with the user's say-so it downloads the pinned file below, checks
/// its size and SHA-256, and only then keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSpec {
    pub name: &'static str,
    pub licence: &'static str,
    pub source: &'static str,
    /// What to check before use: the licence of the pinned commit and of the weights.
    pub note: &'static str,
    /// The exact file (pinned to a commit, never a moving branch).
    pub url: Option<&'static str>,
    pub size_bytes: u64,
    pub expected_sha256: Option<&'static str>,
    /// The file name it is kept under in the model folder.
    pub file_name: &'static str,
}

/// The candidates, none bundled. See the notes at the top of this file.
///
/// MODNet's licence was checked on 2026-12-03: the upstream repository's LICENSE is the Apache
/// License 2.0 and its README says "The code, models, and demos in this repository ... are
/// released under the Apache License 2.0". The ONNX export below is the Hugging Face repository
/// `Xenova/modnet`, tagged apache-2.0, pinned to commit fa2fa546; the same file (same SHA-256)
/// is published by `onnx-community/modnet-webnn` and `webnn/modnet`. The ONNX file is a
/// third-party conversion of the official weights, so the conversion's own tag is the one
/// recorded here, and the pinned hash is what makes it reproducible.
pub const MODELS: &[ModelSpec] = &[ModelSpec {
    name: "MODNet (portrait matting, ONNX)",
    licence: "Apache-2.0 (upstream LICENSE and README; the ONNX conversion is tagged apache-2.0)",
    source: "https://github.com/ZHKKKe/MODNet",
    note: "Trimap-free portrait matting, 512 px class input. Older MODNet snapshots said CC BY-NC-SA 4.0; this entry is pinned to the current Apache-2.0 terms.",
    url: Some("https://huggingface.co/Xenova/modnet/resolve/fa2fa546052fba4c08921230a26cc69a333fca12/onnx/model.onnx"),
    size_bytes: 25_888_640,
    expected_sha256: Some("07c308cf0fc7e6e8b2065a12ed7fc07e1de8febb7dc7839d7b7f15dd66584df9"),
    file_name: "modnet-photographic-portrait-matting.onnx",
}];

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("{0} has no pinned download (url and SHA-256), so it will not be fetched")]
    Unpinned(String),
    #[error("could not download the model: {0}")]
    Download(String),
    #[error("the downloaded file is not the pinned one (size {size} bytes, SHA-256 {sha}); it was deleted")]
    Mismatch { size: u64, sha: String },
    #[error("could not write the model folder: {0}")]
    Io(String),
}

/// Fetches a URL to a file. `CurlFetch` is the real one; tests use a fake.
pub trait Fetch {
    fn fetch(&self, url: &str, to: &std::path::Path) -> Result<(), String>;
}

/// `curl` (on macOS, Linux and Windows 10+), HTTPS only, following redirects.
pub struct CurlFetch;

impl Fetch for CurlFetch {
    fn fetch(&self, url: &str, to: &std::path::Path) -> Result<(), String> {
        let out = std::process::Command::new("curl")
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--retry",
                "3",
                "-o",
            ])
            .arg(to)
            .arg(url)
            .output()
            .map_err(|e| format!("could not run curl: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

/// The folder user-downloaded models live in.
pub struct ModelStore {
    pub dir: std::path::PathBuf,
}

fn sha256_hex(path: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let got = Sha256::digest(std::fs::read(path)?);
    Ok(got.iter().map(|b| format!("{b:02x}")).collect())
}

impl ModelStore {
    pub fn path_of(&self, spec: &ModelSpec) -> std::path::PathBuf {
        self.dir.join(spec.file_name)
    }

    /// Is the pinned file already here, whole and unchanged?
    pub fn is_ready(&self, spec: &ModelSpec) -> bool {
        let p = self.path_of(spec);
        let Some(want) = spec.expected_sha256 else {
            return false;
        };
        std::fs::metadata(&p).is_ok_and(|m| m.len() == spec.size_bytes)
            && file_sha256_matches(&p, want).unwrap_or(false)
    }

    /// The model's path, downloading it first if it is not here. Only a pinned model is ever
    /// fetched, and a file that does not match is deleted rather than kept.
    pub fn ensure(
        &self,
        spec: &ModelSpec,
        fetch: &dyn Fetch,
    ) -> Result<std::path::PathBuf, ModelError> {
        let (Some(url), Some(want)) = (spec.url, spec.expected_sha256) else {
            return Err(ModelError::Unpinned(spec.name.into()));
        };
        let path = self.path_of(spec);
        if self.is_ready(spec) {
            return Ok(path);
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| ModelError::Io(e.to_string()))?;
        let part = path.with_extension("part");
        let _ = std::fs::remove_file(&part);
        fetch.fetch(url, &part).map_err(ModelError::Download)?;
        let size = std::fs::metadata(&part).map_or(0, |m| m.len());
        let sha = sha256_hex(&part).map_err(|e| ModelError::Io(e.to_string()))?;
        if size != spec.size_bytes || !sha.eq_ignore_ascii_case(want) {
            let _ = std::fs::remove_file(&part);
            return Err(ModelError::Mismatch { size, sha });
        }
        std::fs::rename(&part, &path).map_err(|e| ModelError::Io(e.to_string()))?;
        Ok(path)
    }
}

/// Does the file at `path` have this SHA-256 (hex)? Used when a spec carries a hash.
pub fn file_sha256_matches(path: &std::path::Path, expected_hex: &str) -> std::io::Result<bool> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path)?;
    let got = Sha256::digest(&bytes);
    let hex: String = got.iter().map(|b| format!("{b:02x}")).collect();
    Ok(hex.eq_ignore_ascii_case(expected_hex))
}

#[cfg(feature = "onnx")]
pub use onnx::OnnxMatter;

#[cfg(feature = "onnx")]
mod onnx {
    use std::path::Path;

    use ort::session::Session;
    use ort::value::Tensor;

    use super::{apply_matte, model_input_size, prepare_input};
    use crate::frame::Frame;
    use crate::keyer::{Keyer, KeyerError};

    /// A matting network run through ONNX Runtime. The runtime library is loaded at run time from
    /// `runtime` (or `ORT_DYLIB_PATH`); the model file is the user's own download.
    pub struct OnnxMatter {
        _env: ort::environment::Environment,
        session: Session,
        input: String,
        output: String,
        short_side: u32,
    }

    fn err(e: impl std::fmt::Display) -> KeyerError {
        KeyerError::Start(e.to_string())
    }

    impl OnnxMatter {
        /// Load the runtime (once per process) and the model. The model must take one `float32`
        /// input `[1, 3, H, W]` normalised to -1..1 and give one `[1, 1, H, W]` matte in 0..1.
        pub fn load(
            model: &Path,
            runtime: Option<&Path>,
            short_side: u32,
        ) -> Result<Self, KeyerError> {
            let lib = runtime
                .map(Path::to_path_buf)
                .or_else(|| std::env::var_os("ORT_DYLIB_PATH").map(Into::into))
                .ok_or_else(|| err("no ONNX Runtime library given (set ORT_DYLIB_PATH)"))?;
            let env = ort::init_from(&lib)
                .map_err(err)?
                .with_name("snapeye-studio")
                .build()
                .map_err(err)?;
            let session = Session::builder(&env)
                .map_err(err)?
                .commit_from_file(model)
                .map_err(err)?;
            let input = session
                .inputs()
                .first()
                .map(|i| i.name().to_string())
                .ok_or_else(|| err("the model has no input"))?;
            let output = session
                .outputs()
                .first()
                .map(|o| o.name().to_string())
                .ok_or_else(|| err("the model has no output"))?;
            Ok(OnnxMatter {
                _env: env,
                session,
                input,
                output,
                short_side,
            })
        }
    }

    impl Keyer for OnnxMatter {
        fn key(&mut self, f: &Frame) -> Result<Frame, KeyerError> {
            let (dw, dh) = model_input_size(f.width, f.height, self.short_side);
            let data = prepare_input(f, dw, dh);
            let shape = vec![1i64, 3, i64::from(dh), i64::from(dw)];
            let tensor =
                Tensor::from_array((shape, data)).map_err(|e| KeyerError::Io(e.to_string()))?;
            let outputs = self
                .session
                .run(ort::inputs![self.input.as_str() => tensor])
                .map_err(|e| KeyerError::Io(e.to_string()))?;
            let (shape, matte) = outputs[self.output.as_str()]
                .try_extract_tensor::<f32>()
                .map_err(|e| KeyerError::Io(e.to_string()))?;
            let dims: Vec<i64> = shape.iter().copied().collect();
            let (mh, mw) = match dims.as_slice() {
                [_, _, h, w] => (*h as u32, *w as u32),
                other => return Err(KeyerError::Io(format!("unexpected matte shape {other:?}"))),
            };
            Ok(apply_matte(f, matte, mw, mh))
        }
    }
}
