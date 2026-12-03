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
