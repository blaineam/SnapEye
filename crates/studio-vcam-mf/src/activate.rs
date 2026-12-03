//! The COM object the Frame Server actually creates for the registered CLSID: an `IMFActivate`
//! whose `ActivateObject` hands out the media source. (`MFCreateVirtualCamera` takes the CLSID of an
//! activation object for a software camera source, not of the media source itself; asking the
//! source class for `IMFActivate` is what produced `E_NOINTERFACE` from `IMFVirtualCamera::Start`.)
//! The attribute methods forward to an ordinary Media Foundation attribute store.
use std::ffi::c_void;

use windows::core::{Interface, GUID};
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{implement, IUnknown, Ref, PCWSTR, PWSTR};

#[implement(IMFActivate)]
pub struct Activate {
    attrs: IMFAttributes,
}

// SAFETY: Media Foundation attribute stores are free-threaded (they lock internally).
unsafe impl Send for Activate {}
unsafe impl Sync for Activate {}

pub fn new_activate() -> windows_core::Result<IMFActivate> {
    let mut a: Option<IMFAttributes> = None;
    // SAFETY: plain Media Foundation constructor writing into a local.
    unsafe { MFCreateAttributes(&mut a, 0)? };
    Ok(Activate {
        attrs: a.ok_or(E_POINTER)?,
    }
    .into())
}

macro_rules! fwd {
    ($self:ident . $m:ident ( $($a:expr),* )) => {{
        // SAFETY: forwards to the attribute store's own vtable with the caller's arguments.
        unsafe { (Interface::vtable(&$self.attrs).$m)(Interface::as_raw(&$self.attrs), $($a),*).ok() }
    }};
}

fn raw(r: &Ref<IMFAttributes>) -> *mut c_void {
    r.as_ref().map_or(std::ptr::null_mut(), |x| x.as_raw())
}

impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, k: *const GUID, v: *mut PROPVARIANT) -> windows_core::Result<()> {
        fwd!(self.GetItem(k, v))
    }
    fn GetItemType(&self, k: *const GUID) -> windows_core::Result<MF_ATTRIBUTE_TYPE> {
        let mut t = MF_ATTRIBUTE_TYPE::default();
        fwd!(self.GetItemType(k, &mut t)).map(|()| t)
    }
    fn CompareItem(
        &self,
        k: *const GUID,
        v: *const PROPVARIANT,
    ) -> windows_core::Result<windows_core::BOOL> {
        let mut b = windows_core::BOOL(0);
        fwd!(self.CompareItem(k, v, &mut b)).map(|()| b)
    }
    fn Compare(
        &self,
        theirs: Ref<IMFAttributes>,
        m: MF_ATTRIBUTES_MATCH_TYPE,
    ) -> windows_core::Result<windows_core::BOOL> {
        let mut b = windows_core::BOOL(0);
        fwd!(self.Compare(raw(&theirs), m, &mut b)).map(|()| b)
    }
    fn GetUINT32(&self, k: *const GUID) -> windows_core::Result<u32> {
        let mut v = 0;
        fwd!(self.GetUINT32(k, &mut v)).map(|()| v)
    }
    fn GetUINT64(&self, k: *const GUID) -> windows_core::Result<u64> {
        let mut v = 0;
        fwd!(self.GetUINT64(k, &mut v)).map(|()| v)
    }
    fn GetDouble(&self, k: *const GUID) -> windows_core::Result<f64> {
        let mut v = 0.0;
        fwd!(self.GetDouble(k, &mut v)).map(|()| v)
    }
    fn GetGUID(&self, k: *const GUID) -> windows_core::Result<GUID> {
        let mut v = GUID::zeroed();
        fwd!(self.GetGUID(k, &mut v)).map(|()| v)
    }
    fn GetStringLength(&self, k: *const GUID) -> windows_core::Result<u32> {
        let mut v = 0;
        fwd!(self.GetStringLength(k, &mut v)).map(|()| v)
    }
    fn GetString(
        &self,
        k: *const GUID,
        buf: PWSTR,
        cch: u32,
        len: *mut u32,
    ) -> windows_core::Result<()> {
        fwd!(self.GetString(k, buf, cch, len))
    }
    fn GetAllocatedString(
        &self,
        k: *const GUID,
        buf: *mut PWSTR,
        len: *mut u32,
    ) -> windows_core::Result<()> {
        fwd!(self.GetAllocatedString(k, buf, len))
    }
    fn GetBlobSize(&self, k: *const GUID) -> windows_core::Result<u32> {
        let mut v = 0;
        fwd!(self.GetBlobSize(k, &mut v)).map(|()| v)
    }
    fn GetBlob(
        &self,
        k: *const GUID,
        buf: *mut u8,
        cb: u32,
        out: *mut u32,
    ) -> windows_core::Result<()> {
        fwd!(self.GetBlob(k, buf, cb, out))
    }
    fn GetAllocatedBlob(
        &self,
        k: *const GUID,
        buf: *mut *mut u8,
        cb: *mut u32,
    ) -> windows_core::Result<()> {
        fwd!(self.GetAllocatedBlob(k, buf, cb))
    }
    fn GetUnknown(
        &self,
        k: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        fwd!(self.GetUnknown(k, riid, ppv))
    }
    fn SetItem(&self, k: *const GUID, v: *const PROPVARIANT) -> windows_core::Result<()> {
        fwd!(self.SetItem(k, v))
    }
    fn DeleteItem(&self, k: *const GUID) -> windows_core::Result<()> {
        fwd!(self.DeleteItem(k))
    }
    fn DeleteAllItems(&self) -> windows_core::Result<()> {
        fwd!(self.DeleteAllItems())
    }
    fn SetUINT32(&self, k: *const GUID, v: u32) -> windows_core::Result<()> {
        fwd!(self.SetUINT32(k, v))
    }
    fn SetUINT64(&self, k: *const GUID, v: u64) -> windows_core::Result<()> {
        fwd!(self.SetUINT64(k, v))
    }
    fn SetDouble(&self, k: *const GUID, v: f64) -> windows_core::Result<()> {
        fwd!(self.SetDouble(k, v))
    }
    fn SetGUID(&self, k: *const GUID, v: *const GUID) -> windows_core::Result<()> {
        fwd!(self.SetGUID(k, v))
    }
    fn SetString(&self, k: *const GUID, v: &PCWSTR) -> windows_core::Result<()> {
        fwd!(self.SetString(k, *v))
    }
    fn SetBlob(&self, k: *const GUID, b: *const u8, cb: u32) -> windows_core::Result<()> {
        fwd!(self.SetBlob(k, b, cb))
    }
    fn SetUnknown(&self, k: *const GUID, u: Ref<IUnknown>) -> windows_core::Result<()> {
        let p = u.as_ref().map_or(std::ptr::null_mut(), |x| x.as_raw());
        fwd!(self.SetUnknown(k, p))
    }
    fn LockStore(&self) -> windows_core::Result<()> {
        fwd!(self.LockStore())
    }
    fn UnlockStore(&self) -> windows_core::Result<()> {
        fwd!(self.UnlockStore())
    }
    fn GetCount(&self) -> windows_core::Result<u32> {
        let mut v = 0;
        fwd!(self.GetCount(&mut v)).map(|()| v)
    }
    fn GetItemByIndex(
        &self,
        i: u32,
        k: *mut GUID,
        v: *mut PROPVARIANT,
    ) -> windows_core::Result<()> {
        fwd!(self.GetItemByIndex(i, k, v))
    }
    fn CopyAllItems(&self, dest: Ref<IMFAttributes>) -> windows_core::Result<()> {
        fwd!(self.CopyAllItems(raw(&dest)))
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut c_void) -> windows_core::Result<()> {
        let src = crate::source::new_source()?;
        // SAFETY: COM contract: riid and ppv are valid pointers from the caller.
        unsafe { src.query(riid, ppv).ok() }
    }
    fn ShutdownObject(&self) -> windows_core::Result<()> {
        Ok(())
    }
    fn DetachObject(&self) -> windows_core::Result<()> {
        Ok(())
    }
}
