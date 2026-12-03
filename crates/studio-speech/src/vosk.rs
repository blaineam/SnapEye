//! Vosk through its C API, loaded at run time.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::sync::Arc;

use libloading::Library;
use studio_auto::keyword::Hypothesis;
use studio_auto::recogniser::Recogniser;
use studio_core::time::Micros;

#[derive(Debug, thiserror::Error)]
pub enum VoskError {
    #[error("could not load the Vosk library {0}: {1}")]
    Library(String, String),
    #[error("the speech model at {0} could not be loaded (is it an unpacked Vosk model folder?)")]
    Model(String),
    #[error("the recogniser could not be created")]
    Recogniser,
}

type ModelNew = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type Free = unsafe extern "C" fn(*mut c_void);
type RecNewGrm = unsafe extern "C" fn(*mut c_void, f32, *const c_char) -> *mut c_void;
type SetWords = unsafe extern "C" fn(*mut c_void, c_int);
type Accept = unsafe extern "C" fn(*mut c_void, *const i16, c_int) -> c_int;
type Text = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type Reset = unsafe extern "C" fn(*mut c_void);
type LogLevel = unsafe extern "C" fn(c_int);

struct Api {
    model_new: ModelNew,
    model_free: Free,
    rec_new_grm: RecNewGrm,
    rec_free: Free,
    set_words: SetWords,
    accept: Accept,
    result: Text,
    final_result: Text,
    reset: Reset,
    // Dropped last.
    _lib: Library,
}

/// The loaded Vosk library.
pub struct Vosk {
    api: Arc<Api>,
}

impl Vosk {
    /// The file name Vosk's library has on this platform.
    pub fn library_name() -> &'static str {
        if cfg!(windows) {
            "libvosk.dll"
        } else if cfg!(target_os = "macos") {
            "libvosk.dylib"
        } else {
            "libvosk.so"
        }
    }

    /// Load the library from a full path (on Windows its neighbouring DLLs are found beside it).
    pub fn load(path: &Path) -> Result<Vosk, VoskError> {
        let err = |e: String| VoskError::Library(path.display().to_string(), e);
        unsafe {
            let lib = Library::new(path).map_err(|e| err(e.to_string()))?;
            macro_rules! sym {
                ($n:literal, $t:ty) => {
                    *lib.get::<$t>(concat!($n, "\0").as_bytes())
                        .map_err(|e| err(e.to_string()))?
                };
            }
            if let Ok(f) = lib.get::<LogLevel>(b"vosk_set_log_level\0") {
                f(-1);
            }
            let api = Api {
                model_new: sym!("vosk_model_new", ModelNew),
                model_free: sym!("vosk_model_free", Free),
                rec_new_grm: sym!("vosk_recognizer_new_grm", RecNewGrm),
                rec_free: sym!("vosk_recognizer_free", Free),
                set_words: sym!("vosk_recognizer_set_words", SetWords),
                accept: sym!("vosk_recognizer_accept_waveform_s", Accept),
                result: sym!("vosk_recognizer_result", Text),
                final_result: sym!("vosk_recognizer_final_result", Text),
                reset: sym!("vosk_recognizer_reset", Reset),
                _lib: lib,
            };
            Ok(Vosk { api: Arc::new(api) })
        }
    }

    /// Load a speech model from its unpacked folder.
    pub fn model(&self, folder: &Path) -> Result<Model, VoskError> {
        let c = CString::new(folder.to_string_lossy().as_bytes())
            .map_err(|_| VoskError::Model(folder.display().to_string()))?;
        let m = unsafe { (self.api.model_new)(c.as_ptr()) };
        if m.is_null() {
            return Err(VoskError::Model(folder.display().to_string()));
        }
        Ok(Model {
            api: self.api.clone(),
            ptr: m,
        })
    }
}

pub struct Model {
    api: Arc<Api>,
    ptr: *mut c_void,
}

// A model is read-only once loaded and Vosk allows sharing it between recognisers.
unsafe impl Send for Model {}
unsafe impl Sync for Model {}

impl Drop for Model {
    fn drop(&mut self) {
        unsafe { (self.api.model_free)(self.ptr) }
    }
}

/// A recogniser limited to a list of phrases.
pub struct VoskRecogniser {
    model: Arc<Model>,
    rate: u32,
    phrases: Vec<String>,
    rec: *mut c_void,
}

unsafe impl Send for VoskRecogniser {}

impl VoskRecogniser {
    pub fn new(model: Arc<Model>, sample_rate: u32, phrases: &[String]) -> Result<Self, VoskError> {
        let mut r = VoskRecogniser {
            model,
            rate: sample_rate,
            phrases: phrases.to_vec(),
            rec: std::ptr::null_mut(),
        };
        r.rebuild()?;
        Ok(r)
    }

    fn rebuild(&mut self) -> Result<(), VoskError> {
        let api = &self.model.api;
        if !self.rec.is_null() {
            unsafe { (api.rec_free)(self.rec) };
            self.rec = std::ptr::null_mut();
        }
        let grammar = serde_json::to_string(&self.phrases).map_err(|_| VoskError::Recogniser)?;
        let g = CString::new(grammar).map_err(|_| VoskError::Recogniser)?;
        let rec = unsafe { (api.rec_new_grm)(self.model.ptr, self.rate as f32, g.as_ptr()) };
        if rec.is_null() {
            return Err(VoskError::Recogniser);
        }
        unsafe { (api.set_words)(rec, 1) };
        self.rec = rec;
        Ok(())
    }

    fn read(&self, f: Text, at: Micros) -> Option<Hypothesis> {
        let p = unsafe { f(self.rec) };
        if p.is_null() {
            return None;
        }
        let json = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        parse_result(&json, at)
    }

    /// The last words, as if the speaker had stopped. Call at the end of a clip.
    pub fn finish(&mut self, at: Micros) -> Vec<Hypothesis> {
        let f = self.model.api.final_result;
        self.read(f, at).into_iter().collect()
    }
}

impl Drop for VoskRecogniser {
    fn drop(&mut self) {
        if !self.rec.is_null() {
            unsafe { (self.model.api.rec_free)(self.rec) };
        }
    }
}

impl Recogniser for VoskRecogniser {
    fn set_phrases(&mut self, phrases: &[String]) {
        if phrases != self.phrases {
            self.phrases = phrases.to_vec();
            let _ = self.rebuild();
        }
    }

    fn accept(&mut self, at: Micros, pcm: &[i16], sample_rate: u32) -> Vec<Hypothesis> {
        if sample_rate != self.rate {
            self.rate = sample_rate;
            if self.rebuild().is_err() {
                return vec![];
            }
        }
        let end = at + pcm.len() as u64 * 1_000_000 / sample_rate.max(1) as u64;
        let api = &self.model.api;
        let done = unsafe { (api.accept)(self.rec, pcm.as_ptr(), pcm.len() as c_int) };
        if done == 1 {
            let f = api.result;
            self.read(f, end).into_iter().collect()
        } else {
            vec![]
        }
    }

    fn reset(&mut self) {
        unsafe { (self.model.api.reset)(self.rec) };
    }
}

/// Turn Vosk's result JSON into a hypothesis: the text, and the mean of the per-word confidences.
pub fn parse_result(json: &str, at: Micros) -> Option<Hypothesis> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = v.get("text")?.as_str()?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    let confs: Vec<f64> = v
        .get("result")
        .and_then(|r| r.as_array())
        .map(|a| a.iter().filter_map(|w| w.get("conf")?.as_f64()).collect())
        .unwrap_or_default();
    let confidence = if confs.is_empty() {
        0.5
    } else {
        (confs.iter().sum::<f64>() / confs.len() as f64) as f32
    };
    Some(Hypothesis {
        text,
        confidence,
        at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_becomes_a_hypothesis_with_mean_confidence() {
        let j = r#"{"result":[{"conf":1.0,"end":1.0,"start":0.5,"word":"studio"},{"conf":0.5,"end":1.5,"start":1.0,"word":"cut"}],"text":"studio cut"}"#;
        let h = parse_result(j, 7).unwrap();
        assert_eq!((h.text.as_str(), h.at), ("studio cut", 7));
        assert!((h.confidence - 0.75).abs() < 1e-6);
    }

    #[test]
    fn silence_and_junk_make_no_hypothesis() {
        assert!(parse_result(r#"{"text":""}"#, 0).is_none());
        assert!(parse_result("not json", 0).is_none());
        assert!(parse_result(r#"{"partial":"x"}"#, 0).is_none());
    }

    #[test]
    fn a_result_without_word_detail_is_only_half_trusted() {
        assert_eq!(parse_result(r#"{"text":"hi"}"#, 0).unwrap().confidence, 0.5);
    }

    #[test]
    fn a_missing_library_is_a_clear_error() {
        let e = Vosk::load(Path::new("/no/such/libvosk")).err().unwrap();
        assert!(e.to_string().contains("could not load the Vosk library"));
    }
}
