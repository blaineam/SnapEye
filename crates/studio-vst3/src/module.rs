//! Loading a VST3 plugin binary and listing what is in it.

use std::ffi::{c_char, c_void};
use std::path::Path;

use libloading::Library;
use vst3::{ComPtr, ComWrapper, Interface, Steinberg::Vst::*, Steinberg::*};

use crate::scan::class_id_hex;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("could not load {0}: {1}")]
    Load(String, String),
    #[error("{0}")]
    Plugin(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassInfo {
    /// 32 hex characters; the stable id used in project files.
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub cid: [u8; 16],
}

/// The host's own `IHostApplication`, which plugins ask for the host's name.
pub struct HostApp;

impl vst3::Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        let n = "SnapEye Studio";
        let dst = &mut *name;
        let mut len = 0;
        for (s, d) in n.encode_utf16().zip(dst.iter_mut()) {
            *d = s as TChar;
            len += 1;
        }
        dst[len] = 0;
        kResultOk
    }
    unsafe fn createInstance(&self, _c: *mut TUID, _i: *mut TUID, _o: *mut *mut c_void) -> tresult {
        kResultFalse
    }
}

pub struct Module {
    // Dropped last: the factory and everything made from it point into this library.
    pub(crate) factory: ComPtr<IPluginFactory>,
    pub(crate) host: ComPtr<FUnknown>,
    exit: Option<unsafe extern "system" fn() -> bool>,
    _lib: Library,
}

impl Module {
    /// Load a plugin binary (a `.vst3` file on Windows, the inner binary elsewhere; see
    /// [`crate::scan::binary_in_bundle`]).
    pub fn load(path: &Path) -> Result<Module, HostError> {
        let err = |e: String| HostError::Load(path.display().to_string(), e);
        unsafe {
            let lib = Library::new(path).map_err(|e| err(e.to_string()))?;
            #[cfg(target_os = "windows")]
            let (entry, exit) = (b"InitDll\0", b"ExitDll\0");
            #[cfg(target_os = "macos")]
            let (entry, exit) = (b"BundleEntry\0", b"BundleExit\0");
            #[cfg(target_os = "linux")]
            let (entry, exit) = (b"ModuleEntry\0", b"ModuleExit\0");
            let exit_fn = lib
                .get::<unsafe extern "system" fn() -> bool>(exit)
                .ok()
                .map(|s| *s);
            if let Ok(f) = lib.get::<unsafe extern "system" fn(*mut c_void) -> bool>(entry) {
                // macOS passes the CFBundleRef; a bare binary has none, which plugins accept.
                if !f(std::ptr::null_mut()) {
                    return Err(err("the plugin's entry point refused to start".into()));
                }
            } else if let Ok(f) = lib.get::<unsafe extern "system" fn() -> bool>(entry) {
                if !f() {
                    return Err(err("the plugin's entry point refused to start".into()));
                }
            }
            let get = lib
                .get::<unsafe extern "system" fn() -> *mut IPluginFactory>(b"GetPluginFactory\0")
                .map_err(|e| err(e.to_string()))?;
            let factory = ComPtr::from_raw(get())
                .ok_or_else(|| err("GetPluginFactory returned nothing".into()))?;
            let host = ComWrapper::new(HostApp)
                .to_com_ptr::<FUnknown>()
                .ok_or_else(|| err("could not make the host object".into()))?;
            Ok(Module {
                factory,
                host,
                exit: exit_fn,
                _lib: lib,
            })
        }
    }

    /// The audio effect classes in the module (not controllers or other kinds).
    pub fn classes(&self) -> Vec<ClassInfo> {
        let mut out = vec![];
        unsafe {
            let vendor = {
                let mut fi: PFactoryInfo = std::mem::zeroed();
                if self.factory.getFactoryInfo(&mut fi) == kResultOk {
                    cstr(&fi.vendor)
                } else {
                    String::new()
                }
            };
            for i in 0..self.factory.countClasses() {
                let mut ci: PClassInfo = std::mem::zeroed();
                if self.factory.getClassInfo(i, &mut ci) != kResultOk {
                    continue;
                }
                if cstr(&ci.category) != "Audio Module Class" {
                    continue;
                }
                let cid: [u8; 16] = ci.cid.map(|b| b as u8);
                out.push(ClassInfo {
                    id: class_id_hex(&cid),
                    name: cstr(&ci.name),
                    vendor: vendor.clone(),
                    cid,
                });
            }
        }
        out
    }

    pub(crate) unsafe fn create<I: Interface>(&self, cid: &[u8; 16]) -> Option<ComPtr<I>> {
        let mut obj: *mut c_void = std::ptr::null_mut();
        let r = self.factory.createInstance(
            cid.as_ptr() as *const c_char,
            I::IID.as_ptr() as *const c_char,
            &mut obj,
        );
        if r == kResultOk {
            ComPtr::from_raw(obj as *mut I)
        } else {
            None
        }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        if let Some(f) = self.exit {
            unsafe { f() };
        }
    }
}

fn cstr(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}
