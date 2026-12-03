//! Elgato Stream Deck control: the key layout, the USB HID packets, and the glue to Studio's
//! controls.
//!
//! **What is verified without hardware.** The packet formats below follow the protocol as
//! documented by the open-source `python-elgato-streamdeck` project (MIT) for the "V2" family
//! (Stream Deck Original V2, MK.2, XL): input report layout, the paged JPEG upload with its
//! 8-byte header, the brightness and reset feature reports. They are pinned by tests against a
//! fake device, so the encoding cannot drift, but **no physical Stream Deck has been tried**; the
//! release gate records that as a manual check. Key faces are plain coloured keys (state at a
//! glance); drawn labels come with the text-rendering work.

use crate::surface::SurfaceController;
use font8x8::UnicodeFonts;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeckModel {
    pub name: &'static str,
    pub vendor_id: u16,
    pub product_id: u16,
    pub keys: usize,
    pub columns: usize,
    /// Key image width and height in pixels (square).
    pub image: u32,
}

pub const ELGATO: u16 = 0x0fd9;
pub const MODELS: [DeckModel; 3] = [
    DeckModel {
        name: "Stream Deck",
        vendor_id: ELGATO,
        product_id: 0x006d,
        keys: 15,
        columns: 5,
        image: 72,
    },
    DeckModel {
        name: "Stream Deck MK.2",
        vendor_id: ELGATO,
        product_id: 0x0080,
        keys: 15,
        columns: 5,
        image: 72,
    },
    DeckModel {
        name: "Stream Deck XL",
        vendor_id: ELGATO,
        product_id: 0x006c,
        keys: 32,
        columns: 8,
        image: 96,
    },
];

pub fn model_for(vendor_id: u16, product_id: u16) -> Option<DeckModel> {
    MODELS
        .iter()
        .copied()
        .find(|m| m.vendor_id == vendor_id && m.product_id == product_id)
}

const PAGE: usize = 1024;
const HEADER: usize = 8;

/// Which keys are down, from an input report (`01 00 <n> 00` then one byte per key).
pub fn decode_keys(model: &DeckModel, report: &[u8]) -> Option<Vec<bool>> {
    if report.first() != Some(&1) {
        return None;
    }
    let keys = report.get(4..4 + model.keys)?;
    Some(keys.iter().map(|b| *b != 0).collect())
}

/// Turns successive key states into presses (a key going down).
#[derive(Default)]
pub struct KeyTracker {
    prev: Vec<bool>,
}

impl KeyTracker {
    pub fn presses(&mut self, now: &[bool]) -> Vec<usize> {
        let out = now
            .iter()
            .enumerate()
            .filter(|(i, d)| **d && !self.prev.get(*i).copied().unwrap_or(false))
            .map(|(i, _)| i)
            .collect();
        self.prev = now.to_vec();
        out
    }
}

/// The output reports that upload a JPEG to one key: 1024-byte pages, each with an 8-byte header
/// `02 07 key last len_lo len_hi page_lo page_hi`.
pub fn image_packets(key: u8, jpeg: &[u8]) -> Vec<Vec<u8>> {
    let room = PAGE - HEADER;
    let chunks: Vec<&[u8]> = jpeg.chunks(room).collect();
    chunks
        .iter()
        .enumerate()
        .map(|(page, c)| {
            let mut p = vec![
                0x02,
                0x07,
                key,
                (page + 1 == chunks.len()) as u8,
                c.len() as u8,
                (c.len() >> 8) as u8,
                page as u8,
                (page >> 8) as u8,
            ];
            p.extend_from_slice(c);
            p.resize(PAGE, 0);
            p
        })
        .collect()
}

/// Feature report that sets brightness (0 to 100 percent), padded to 32 bytes.
pub fn brightness_report(percent: u8) -> Vec<u8> {
    let mut r = vec![0x03, 0x08, percent.min(100)];
    r.resize(32, 0);
    r
}

/// Feature report that returns the deck to its logo screen.
pub fn reset_report() -> Vec<u8> {
    let mut r = vec![0x03, 0x02];
    r.resize(32, 0);
    r
}

/// A solid, square JPEG: the face of a key.
pub fn solid_jpeg(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(size, size, image::Rgb(rgb));
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    img.write_with_encoder(enc)
        .expect("encoding a solid image works");
    out
}

/// Break a label into at most `lines` lines of `width` characters (words kept whole when they fit,
/// long words cut, the rest dropped).
pub fn wrap_label(label: &str, width: usize, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in label.split_whitespace() {
        let mut word: Vec<char> = word.chars().collect();
        loop {
            let used = cur.chars().count();
            if used + usize::from(used > 0) + word.len() <= width {
                if used > 0 {
                    cur.push(' ');
                }
                cur.extend(word.iter());
                break;
            }
            if used > 0 {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            // a word longer than the line: cut it
            cur.extend(word.drain(..width.min(word.len())));
            out.push(std::mem::take(&mut cur));
            if word.is_empty() {
                break;
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.truncate(lines);
    out
}

/// A key face: the colour with the control's label drawn in white (8x8 bitmap font, centred; the
/// font is the same one the title and caption layers use). An empty label gives a plain face.
pub fn face_jpeg(size: u32, rgb: [u8; 3], label: &str) -> Vec<u8> {
    let mut img = image::RgbImage::from_pixel(size, size, image::Rgb(rgb));
    let scale = (size / 72).max(1);
    let glyph = 8 * scale;
    let width = (size / glyph).max(1) as usize;
    let lines = wrap_label(label, width, (size / (glyph + scale)).max(1) as usize);
    let line_h = glyph + scale;
    let top = (size.saturating_sub(lines.len() as u32 * line_h)) / 2;
    for (li, line) in lines.iter().enumerate() {
        let w = line.chars().count() as u32 * glyph;
        let x0 = size.saturating_sub(w) / 2;
        let y0 = top + li as u32 * line_h;
        for (ci, ch) in line.chars().enumerate() {
            let g = font8x8::BASIC_FONTS
                .get(ch)
                .or_else(|| font8x8::LATIN_FONTS.get(ch))
                .or_else(|| font8x8::BASIC_FONTS.get('?'))
                .unwrap_or([0; 8]);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..8u32 {
                    if (bits >> col) & 1 == 1 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                let px = x0 + ci as u32 * glyph + col * scale + dx;
                                let py = y0 + row as u32 * scale + dy;
                                if px < size && py < size {
                                    img.put_pixel(px, py, image::Rgb([255, 255, 255]));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
    img.write_with_encoder(enc)
        .expect("encoding a key face works");
    out
}

/// Face colours (none is yellow, gold or amber): lit toggles are green, the main action blue,
/// disabled keys near black, everything else slate.
pub fn face_color(active: bool, primary: bool, disabled: bool) -> [u8; 3] {
    match (disabled, active, primary) {
        (true, _, _) => [24, 26, 30],
        (_, true, _) => [30, 150, 90],
        (_, _, true) => [40, 100, 200],
        _ => [60, 70, 85],
    }
}

/// The device, as the glue needs it. Real: `hidapi` (not wired into this crate yet, see the
/// release gate); tests: [`FakeDeck`].
pub trait HidDevice: Send {
    fn write(&mut self, report: &[u8]) -> Result<(), String>;
    fn send_feature(&mut self, report: &[u8]) -> Result<(), String>;
    /// One input report, if one arrives within the timeout.
    fn read(&mut self, timeout_ms: i32) -> Result<Option<Vec<u8>>, String>;
}

/// Drives a deck: keys run the controls in `layout`, and the faces follow the state.
pub struct Deck {
    dev: Box<dyn HidDevice>,
    model: DeckModel,
    /// Control id for each key (`None` leaves it dark).
    layout: Vec<Option<String>>,
    ctl: SurfaceController,
    tracker: KeyTracker,
    shown: HashMap<usize, ([u8; 3], String)>,
    slides: Option<crate::slides::SlidesHub>,
}

impl Deck {
    pub fn new(
        mut dev: Box<dyn HidDevice>,
        model: DeckModel,
        layout: Vec<Option<String>>,
        ctl: SurfaceController,
        brightness: u8,
    ) -> Result<Self, String> {
        dev.send_feature(&reset_report())?;
        dev.send_feature(&brightness_report(brightness))?;
        let mut layout = layout;
        layout.resize(model.keys, None);
        Ok(Self {
            dev,
            model,
            layout,
            ctl,
            tracker: KeyTracker::default(),
            shown: HashMap::new(),
            slides: None,
        })
    }

    /// Keys with no control bound to them go to the presentation engine as `StreamDeck { key }`.
    pub fn with_slides(mut self, hub: crate::slides::SlidesHub) -> Self {
        self.slides = Some(hub);
        self
    }

    /// Redraw any key whose face changed.
    pub fn refresh(&mut self) -> Result<(), String> {
        let state = self.ctl.state();
        for key in 0..self.model.keys {
            let face = match self.layout[key]
                .as_deref()
                .and_then(|id| state.controls.iter().find(|c| c.id == id))
            {
                Some(c) => (face_color(c.active, c.primary, c.disabled), c.label.clone()),
                None => ([0, 0, 0], String::new()),
            };
            if self.shown.get(&key) != Some(&face) {
                for p in image_packets(key as u8, &face_jpeg(self.model.image, face.0, &face.1)) {
                    self.dev.write(&p)?;
                }
                self.shown.insert(key, face);
            }
        }
        Ok(())
    }

    /// Wait for one report, run what was pressed, redraw. Returns the errors of failed presses
    /// (so the UI can show them), or an `Err` if the device went away.
    pub fn poll(&mut self, timeout_ms: i32) -> Result<Vec<String>, String> {
        let mut failures = vec![];
        if let Some(report) = self.dev.read(timeout_ms)? {
            if let Some(keys) = decode_keys(&self.model, &report) {
                for k in self.tracker.presses(&keys) {
                    if let Some(id) = self.layout[k].clone() {
                        if let Err(e) = self.ctl.press(&id, None) {
                            failures.push(e);
                        }
                    } else if let Some(h) = &self.slides {
                        if let Err(e) = h
                            .lock()
                            .unwrap()
                            .trigger(crate::slides::SlideTrigger::StreamDeck { key: k })
                        {
                            failures.push(e);
                        }
                    }
                }
            }
        }
        self.refresh()?;
        Ok(failures)
    }
}

/// A scripted deck for tests: queue input reports, inspect what was written.
#[derive(Default)]
pub struct FakeDeck {
    pub inputs: std::collections::VecDeque<Vec<u8>>,
    pub writes: Vec<Vec<u8>>,
    pub features: Vec<Vec<u8>>,
}

impl HidDevice for std::sync::Arc<std::sync::Mutex<FakeDeck>> {
    fn write(&mut self, r: &[u8]) -> Result<(), String> {
        self.lock().unwrap().writes.push(r.to_vec());
        Ok(())
    }
    fn send_feature(&mut self, r: &[u8]) -> Result<(), String> {
        self.lock().unwrap().features.push(r.to_vec());
        Ok(())
    }
    fn read(&mut self, _: i32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.lock().unwrap().inputs.pop_front())
    }
}

/// An input report with the given keys down.
pub fn input_report(model: &DeckModel, down: &[usize]) -> Vec<u8> {
    let mut r = vec![1, 0, model.keys as u8, 0];
    r.extend((0..model.keys).map(|k| down.contains(&k) as u8));
    r
}

#[cfg(feature = "streamdeck-hw")]
pub mod hw {
    //! The real device, through `hidapi` (the OS's HID: Windows native, IOKit, hidraw).
    use super::{model_for, DeckModel, HidDevice};

    /// Every Stream Deck of a supported model that is plugged in.
    pub fn find() -> Vec<(DeckModel, String)> {
        let Ok(api) = hidapi::HidApi::new() else {
            return vec![];
        };
        api.device_list()
            .filter_map(|d| {
                let m = model_for(d.vendor_id(), d.product_id())?;
                Some((m, d.path().to_string_lossy().into_owned()))
            })
            .collect()
    }

    pub struct HidDeck {
        dev: hidapi::HidDevice,
    }

    impl HidDeck {
        /// Open the device at `path` (from [`find`]).
        pub fn open(path: &str) -> Result<Self, String> {
            let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
            let c = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
            let dev = api.open_path(&c).map_err(|_| "The Stream Deck could not be opened. Close Elgato's own software, which keeps it to itself, and try again.".to_owned())?;
            Ok(Self { dev })
        }
    }

    impl HidDevice for HidDeck {
        fn write(&mut self, report: &[u8]) -> Result<(), String> {
            self.dev
                .write(report)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        fn send_feature(&mut self, report: &[u8]) -> Result<(), String> {
            self.dev
                .send_feature_report(report)
                .map_err(|e| e.to_string())
        }
        fn read(&mut self, timeout_ms: i32) -> Result<Option<Vec<u8>>, String> {
            let mut buf = [0u8; 64];
            match self.dev.read_timeout(&mut buf, timeout_ms) {
                Ok(0) => Ok(None),
                Ok(n) => Ok(Some(buf[..n].to_vec())),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}
