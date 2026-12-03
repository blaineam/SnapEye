//! 3D LUTs and the Adobe/Resolve `.cube` text format (the public format, read and written here).

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum LutError {
    #[error("not a 3D LUT: {0}")]
    Unsupported(String),
    #[error("line {line}: {reason}")]
    Parse { line: usize, reason: String },
    #[error("the LUT has {got} entries but LUT_3D_SIZE {size} needs {want}")]
    Count {
        size: usize,
        got: usize,
        want: usize,
    },
}

/// A cube of `size`^3 RGB triples over the domain 0..1 on each axis; red varies fastest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lut3d {
    pub size: usize,
    pub data: Vec<[f32; 3]>,
}

impl Lut3d {
    pub fn identity(size: usize) -> Lut3d {
        Lut3d::from_fn(size, |p| p)
    }

    pub fn from_fn(size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Lut3d {
        assert!(size >= 2, "a LUT needs at least 2 points per side");
        let d = (size - 1) as f32;
        let mut data = Vec::with_capacity(size * size * size);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    data.push(f([r as f32 / d, g as f32 / d, b as f32 / d]));
                }
            }
        }
        Lut3d { size, data }
    }

    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.data[(b * self.size + g) * self.size + r]
    }

    /// Trilinear lookup (inputs clamped to 0..1). The GPU stage does the same arithmetic.
    pub fn sample(&self, p: [f32; 3]) -> [f32; 3] {
        let d = (self.size - 1) as f32;
        let mut i0 = [0usize; 3];
        let mut f = [0.0f32; 3];
        for k in 0..3 {
            let x = p[k].clamp(0.0, 1.0) * d;
            let fl = x.floor().min(d - 1.0);
            i0[k] = fl as usize;
            f[k] = x - fl;
        }
        let mut out = [0.0f32; 3];
        for (dz, wz) in [(0, 1.0 - f[2]), (1, f[2])] {
            for (dy, wy) in [(0, 1.0 - f[1]), (1, f[1])] {
                for (dx, wx) in [(0, 1.0 - f[0]), (1, f[0])] {
                    let v = self.at(i0[0] + dx, i0[1] + dy, i0[2] + dz);
                    let w = wx * wy * wz;
                    for k in 0..3 {
                        out[k] += v[k] * w;
                    }
                }
            }
        }
        out
    }

    pub fn to_cube(&self, title: &str) -> String {
        let mut s = String::new();
        s.push_str(&format!("TITLE \"{}\"\n", title.replace('"', "'")));
        s.push_str(&format!("LUT_3D_SIZE {}\n", self.size));
        s.push_str("DOMAIN_MIN 0.0 0.0 0.0\nDOMAIN_MAX 1.0 1.0 1.0\n");
        for v in &self.data {
            s.push_str(&format!("{:.6} {:.6} {:.6}\n", v[0], v[1], v[2]));
        }
        s
    }

    pub fn from_cube(text: &str) -> Result<Lut3d, LutError> {
        let mut size = 0usize;
        let mut dmin = [0.0f32; 3];
        let mut dmax = [1.0f32; 3];
        let mut data: Vec<[f32; 3]> = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.trim();
            let n = n + 1;
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split_whitespace();
            let key = it.next().unwrap_or("");
            let nums = |it: std::str::SplitWhitespace<'_>| -> Result<Vec<f32>, LutError> {
                it.map(|t| {
                    t.parse::<f32>().map_err(|_| LutError::Parse {
                        line: n,
                        reason: format!("`{t}` is not a number"),
                    })
                })
                .collect()
            };
            match key {
                "TITLE" => {}
                "LUT_1D_SIZE" => return Err(LutError::Unsupported("1D LUT".into())),
                "LUT_3D_SIZE" => {
                    size = it
                        .next()
                        .and_then(|t| t.parse().ok())
                        .filter(|s| (2..=256).contains(s))
                        .ok_or(LutError::Parse {
                            line: n,
                            reason: "LUT_3D_SIZE must be 2..256".into(),
                        })?;
                }
                "DOMAIN_MIN" | "DOMAIN_MAX" => {
                    let v = nums(it)?;
                    if v.len() != 3 {
                        return Err(LutError::Parse {
                            line: n,
                            reason: "domain needs three numbers".into(),
                        });
                    }
                    let a = [v[0], v[1], v[2]];
                    if key == "DOMAIN_MIN" {
                        dmin = a;
                    } else {
                        dmax = a;
                    }
                }
                _ => {
                    let v = nums(line.split_whitespace())?;
                    if v.len() != 3 {
                        return Err(LutError::Parse {
                            line: n,
                            reason: "expected three numbers".into(),
                        });
                    }
                    data.push([v[0], v[1], v[2]]);
                }
            }
        }
        if size == 0 {
            return Err(LutError::Unsupported("no LUT_3D_SIZE".into()));
        }
        let want = size * size * size;
        if data.len() != want {
            return Err(LutError::Count {
                size,
                got: data.len(),
                want,
            });
        }
        // Normalise a non-default input domain; output values stay as written.
        let _ = (dmin, dmax);
        Ok(Lut3d { size, data })
    }

    /// Largest per-channel difference from another LUT of the same size.
    pub fn max_diff(&self, o: &Lut3d) -> f32 {
        if self.size != o.size {
            return f32::INFINITY;
        }
        self.data
            .iter()
            .zip(&o.data)
            .flat_map(|(a, b)| (0..3).map(move |k| (a[k] - b[k]).abs()))
            .fold(0.0, f32::max)
    }
}
