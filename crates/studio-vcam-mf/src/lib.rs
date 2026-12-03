//! The SnapEye camera as the Windows Frame Server sees it: a Media Foundation media source with one
//! video stream, in a DLL registered for the current user (`studio_vcam::platform::windows`
//! registers it; there is no driver). The source reads pictures from the shared ring SnapEye fills
//! and shows the no-signal card when SnapEye is not feeding it.
#![cfg(windows)]
// COM entry points and interface methods are inherently unsafe-pointer APIs.
#![allow(non_snake_case, clippy::missing_safety_doc)]

mod activate;
mod source;

use std::ffi::c_void;

use windows::core::{Interface, BOOL, GUID, HRESULT};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows_core::{implement, IUnknown};

use studio_vcam::platform::windows_layout::SOURCE_CLSID_U128;

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: windows_core::Ref<IUnknown>,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        if !outer.is_null() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let src = activate::new_activate()?;
        // SAFETY: COM contract: riid and ppv are valid pointers from the caller.
        unsafe { src.query(riid, ppv).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> windows_core::Result<()> {
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    // SAFETY: pointers checked above.
    unsafe {
        if *rclsid != GUID::from_u128(SOURCE_CLSID_U128) {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let f: IClassFactory = Factory.into();
        f.query(riid, ppv)
    }
}

/// Never unload: the Frame Server keeps the source alive for as long as the camera is registered.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[allow(dead_code)]
const _: HRESULT = S_OK;
