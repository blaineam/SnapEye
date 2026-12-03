//! The host's `IBStream`: a growable in-memory buffer, used to save and restore plugin state.

use std::ffi::c_void;
use std::sync::Mutex;

use vst3::{Class, Steinberg::*};

#[derive(Default)]
pub struct MemStream {
    inner: Mutex<(Vec<u8>, usize)>,
}

impl MemStream {
    pub fn with_data(data: &[u8]) -> Self {
        MemStream {
            inner: Mutex::new((data.to_vec(), 0)),
        }
    }
    pub fn take(&self) -> Vec<u8> {
        std::mem::take(&mut self.inner.lock().unwrap().0)
    }
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, num: i32, read: *mut i32) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let (data, pos) = &mut *g;
        let n = (num.max(0) as usize).min(data.len() - *pos);
        std::ptr::copy_nonoverlapping(data.as_ptr().add(*pos), buffer as *mut u8, n);
        *pos += n;
        if !read.is_null() {
            *read = n as i32;
        }
        kResultOk
    }
    unsafe fn write(&self, buffer: *mut c_void, num: i32, written: *mut i32) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let (data, pos) = &mut *g;
        let n = num.max(0) as usize;
        let src = std::slice::from_raw_parts(buffer as *const u8, n);
        if *pos + n > data.len() {
            data.resize(*pos + n, 0);
        }
        data[*pos..*pos + n].copy_from_slice(src);
        *pos += n;
        if !written.is_null() {
            *written = n as i32;
        }
        kResultOk
    }
    unsafe fn seek(&self, pos: i64, mode: i32, result: *mut i64) -> tresult {
        let mut g = self.inner.lock().unwrap();
        let (data, cur) = &mut *g;
        let base = match mode {
            0 => 0,
            1 => *cur as i64,
            2 => data.len() as i64,
            _ => return kInvalidArgument,
        };
        let new = base + pos;
        if new < 0 {
            return kInvalidArgument;
        }
        *cur = new as usize;
        if !result.is_null() {
            *result = new;
        }
        kResultOk
    }
    unsafe fn tell(&self, pos: *mut i64) -> tresult {
        *pos = self.inner.lock().unwrap().1 as i64;
        kResultOk
    }
}
