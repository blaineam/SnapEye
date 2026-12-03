//! Windows: register the camera source DLL for the current user (no driver, no admin) and create
//! the Media Foundation virtual camera (`MFCreateVirtualCamera`, Windows 11 22H2 or newer).
//!
//! The virtual camera is created with session lifetime, so Windows removes it by itself when
//! SnapEye exits or crashes; `Drop` removes it explicitly for a clean off.

use std::path::Path;

use windows::core::{w, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Media::MediaFoundation::{
    IMFAsyncCallback, IMFVirtualCamera, MFCreateVirtualCamera, MFShutdown, MFStartup,
    MFVirtualCameraAccess_CurrentUser, MFVirtualCameraLifetime_Session,
    MFVirtualCameraType_SoftwareCameraSource, MFSTARTUP_FULL, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};

use super::windows_layout::{CAMERA_FRIENDLY_NAME, SOURCE_CLSID};
use crate::capability::WIN_MF_VCAM_MIN_BUILD;

#[derive(Debug, thiserror::Error)]
pub enum WinError {
    #[error("Windows reported: {0}")]
    Os(#[from] windows::core::Error),
    #[error("{step} failed: {source}")]
    Step {
        step: &'static str,
        source: windows::core::Error,
    },
    #[error("the SnapEye virtual camera is already on (Quick mode and Studio share one camera)")]
    AlreadyOn,
    #[error("the virtual camera needs Windows 11 22H2 or newer (this is build {0})")]
    TooOld(u32),
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(e: WIN32_ERROR) -> windows::core::Result<()> {
    if e == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(windows::core::Error::from(e.to_hresult()))
    }
}

/// The Windows build number (22621 is Windows 11 22H2), from the registry.
pub fn build_number() -> u32 {
    // SAFETY: plain registry reads into local buffers.
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            None,
            KEY_READ,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return 0;
        }
        let mut buf = [0u16; 32];
        let mut len = (buf.len() * 2) as u32;
        let r = RegQueryValueExW(
            key,
            w!("CurrentBuildNumber"),
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        if r != ERROR_SUCCESS {
            return 0;
        }
        String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)])
            .trim()
            .parse()
            .unwrap_or(0)
    }
}

pub fn supported() -> bool {
    build_number() >= WIN_MF_VCAM_MIN_BUILD
}

fn clsid_key() -> String {
    format!(r"Software\Classes\CLSID\{SOURCE_CLSID}")
}

/// Where to register the COM class: the current user (default, no admin) or the whole machine
/// (needs an elevated process; some Windows builds only look there for the Frame Server).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    CurrentUser,
    Machine,
}

fn root(s: Scope) -> HKEY {
    match s {
        Scope::CurrentUser => HKEY_CURRENT_USER,
        Scope::Machine => HKEY_LOCAL_MACHINE,
    }
}

unsafe fn set_default_string(key: HKEY, name: PCWSTR, value: &str) -> windows::core::Result<()> {
    let v = wide(value);
    // SAFETY: `v` is a valid NUL-terminated UTF-16 buffer for the duration of the call.
    unsafe {
        let bytes = std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), v.len() * 2);
        check(RegSetValueExW(key, name, None, REG_SZ, Some(bytes)))
    }
}

/// Register the camera source DLL as a COM in-process server. Writes only under
/// `Software\Classes\CLSID\{our id}`; [`unregister_source`] removes exactly that.
pub fn register_source(dll: &Path, scope: Scope) -> Result<(), WinError> {
    let dll = dll.canonicalize().unwrap_or_else(|_| dll.to_path_buf());
    let dll = dll
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();
    // SAFETY: registry calls with valid wide strings; the key handles are closed.
    unsafe {
        let mut clsid = HKEY::default();
        check(RegCreateKeyExW(
            root(scope),
            &HSTRING::from(clsid_key()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &mut clsid,
            None,
        ))?;
        let _ = set_default_string(clsid, PCWSTR::null(), CAMERA_FRIENDLY_NAME);
        let mut inproc = HKEY::default();
        let r = check(RegCreateKeyExW(
            clsid,
            w!("InprocServer32"),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE | KEY_WOW64_64KEY,
            None,
            &mut inproc,
            None,
        ))
        .and_then(|()| {
            set_default_string(inproc, PCWSTR::null(), &dll)?;
            set_default_string(inproc, w!("ThreadingModel"), "Both")
        });
        let _ = RegCloseKey(inproc);
        let _ = RegCloseKey(clsid);
        r?;
    }
    Ok(())
}

/// Remove the registration. Succeeds when nothing was registered.
pub fn unregister_source(scope: Scope) -> Result<(), WinError> {
    // SAFETY: as above.
    unsafe {
        let e = RegDeleteTreeW(root(scope), &HSTRING::from(clsid_key()));
        if e != ERROR_SUCCESS && e != ERROR_FILE_NOT_FOUND {
            check(e)?;
        }
    }
    Ok(())
}

/// Whether the class is registered in `scope` (used by uninstall tests).
pub fn is_registered(scope: Scope) -> bool {
    // SAFETY: as above.
    unsafe {
        let mut key = HKEY::default();
        let r = RegOpenKeyExW(
            root(scope),
            &HSTRING::from(clsid_key()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        );
        if r == ERROR_SUCCESS {
            let _ = RegCloseKey(key);
            true
        } else {
            false
        }
    }
}

/// A live Media Foundation virtual camera. Dropping it removes the camera.
pub struct VirtualCamera {
    cam: IMFVirtualCamera,
}

// SAFETY: the camera is created in the multithreaded COM apartment and `IMFVirtualCamera` is
// free-threaded; it is only ever used to Stop/Remove on drop.
unsafe impl Send for VirtualCamera {}

/// One camera per process: Quick mode and Studio would otherwise fight over the same ring file.
static CAMERA_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl VirtualCamera {
    pub fn start(name: &str) -> Result<VirtualCamera, WinError> {
        let b = build_number();
        if b < WIN_MF_VCAM_MIN_BUILD {
            return Err(WinError::TooOld(b));
        }
        if CAMERA_ON.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Err(WinError::AlreadyOn);
        }
        let r = Self::start_inner(name);
        if r.is_err() {
            CAMERA_ON.store(false, std::sync::atomic::Ordering::SeqCst);
        }
        r
    }

    fn start_inner(name: &str) -> Result<VirtualCamera, WinError> {
        // SAFETY: MFStartup is balanced by MFShutdown in Drop; CoInitializeEx may report it was
        // already initialised, which is fine.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|source| WinError::Step {
                step: "MFStartup",
                source,
            })?;
            let guid = SOURCE_CLSID;
            let cam = MFCreateVirtualCamera(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session,
                MFVirtualCameraAccess_CurrentUser,
                &HSTRING::from(name),
                &HSTRING::from(guid),
                None,
            )
            .map_err(|source| WinError::Step {
                step: "MFCreateVirtualCamera",
                source,
            })?;
            cam.Start(None::<&IMFAsyncCallback>)
                .map_err(|source| WinError::Step {
                    step: "IMFVirtualCamera::Start",
                    source,
                })?;
            Ok(VirtualCamera { cam })
        }
    }
}

impl Drop for VirtualCamera {
    fn drop(&mut self) {
        // SAFETY: the camera was created in `start`.
        unsafe {
            let _ = self.cam.Stop();
            let _ = self.cam.Remove();
            let _ = MFShutdown();
        }
        CAMERA_ON.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Parsed form of [`SOURCE_CLSID`] for the camera DLL.
pub fn source_guid() -> GUID {
    GUID::from_u128(super::windows_layout::SOURCE_CLSID_U128)
}

/// Create the ring's folder and let the Frame Server (LOCAL SERVICE) and ordinary users read it.
/// The ring only carries pictures SnapEye is already sending to a camera.
pub fn prepare_ring_dir(ring_file: &Path) -> std::io::Result<()> {
    let dir = ring_file
        .parent()
        .ok_or_else(|| std::io::Error::other("ring path has no folder"))?;
    std::fs::create_dir_all(dir)?;
    let st = std::process::Command::new("icacls")
        .arg(dir)
        .args([
            "/grant",
            "*S-1-5-19:(OI)(CI)R",
            "*S-1-5-32-545:(OI)(CI)R",
            "/T",
            "/Q",
        ])
        .status()?;
    if st.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("icacls failed: {st}")))
    }
}

/// Remove the ring and its folders, leaving nothing behind.
pub fn remove_ring_dir(ring_file: &Path) {
    let _ = std::fs::remove_file(ring_file);
    if let Some(vcam) = ring_file.parent() {
        let _ = std::fs::remove_dir(vcam);
        if let Some(snapeye) = vcam.parent() {
            let _ = std::fs::remove_dir(snapeye); // only if empty: other SnapEye data stays
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_number_is_read() {
        assert!(build_number() > 7000, "got {}", build_number());
    }

    #[test]
    fn register_and_unregister_leave_nothing_behind() {
        assert!(
            !is_registered(Scope::CurrentUser) || unregister_source(Scope::CurrentUser).is_ok()
        );
        let dir = std::env::temp_dir().join("snapeye-vcam-regtest");
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake.dll");
        std::fs::write(&fake, b"x").unwrap();
        register_source(&fake, Scope::CurrentUser).unwrap();
        assert!(is_registered(Scope::CurrentUser));
        unregister_source(Scope::CurrentUser).unwrap();
        assert!(!is_registered(Scope::CurrentUser));
        // removing again is fine
        unregister_source(Scope::CurrentUser).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ring_folder_is_created_readable_and_removed() {
        let pd = std::env::temp_dir().join("snapeye-vcam-pd");
        let ring = super::super::windows_layout::ring_path(&pd, "camera");
        prepare_ring_dir(&ring).unwrap();
        assert!(ring.parent().unwrap().exists());
        std::fs::write(&ring, b"x").unwrap();
        remove_ring_dir(&ring);
        assert!(!ring.exists() && !ring.parent().unwrap().exists());
        let _ = std::fs::remove_dir_all(&pd);
    }
}
