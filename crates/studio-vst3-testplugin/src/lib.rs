//! A tiny VST3 audio effect with three classes, so the host's tests can prove loading, chain order,
//! bypass, state restore, latency and crash isolation against a real plugin binary:
//!
//! * **Test Gain** multiplies by a gain and delays by a latency, both set by its saved state.
//! * **Test Tone** ignores its input and writes a sine (state: frequency in the gain slot).
//! * **Test Crasher** passes audio through and aborts the process after N blocks (state: N).
//! * **Test Hanger** never returns from its first block of audio (a hung plug-in).
//!
//! State is 8 bytes: an `f32` (gain, frequency) then a `u32` (latency, blocks before the crash).
//! Built from the VST 3 API (MIT since 3.8) through the `vst3` bindings crate.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
#![allow(unsafe_op_in_unsafe_fn)]
// The bindings' integer types differ between platforms, so some casts are no-ops on some of them.
#![allow(clippy::unnecessary_cast, clippy::needless_range_loop)]

use std::ffi::{c_char, c_void, CString};
use std::slice;
use std::sync::{Arc, Mutex};

use vst3::{uid, Class, ComRef, ComWrapper, Steinberg::Vst::*, Steinberg::*};

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let c = CString::new(src).unwrap_or_default();
    let bytes = c.as_bytes_with_nul();
    for (s, d) in bytes.iter().zip(dst.iter_mut()) {
        *d = *s as c_char;
    }
    if bytes.len() > dst.len() {
        if let Some(l) = dst.last_mut() {
            *l = 0;
        }
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut len = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) {
        *d = s as TChar;
        len += 1;
    }
    if len < dst.len() {
        dst[len] = 0;
    } else if let Some(l) = dst.last_mut() {
        *l = 0;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Gain,
    Tone,
    Crasher,
    Hanger,
}

struct Inner {
    kind: Kind,
    a: f32,
    b: u32,
    channels: i32,
    rate: f64,
    phase: f64,
    blocks: u32,
    /// One delay line per channel for the latency.
    lines: Vec<Vec<f32>>,
    pos: usize,
    /// Whether the editor view is attached to a window.
    editor_open: bool,
    /// The host's frame and our view (as a raw pointer), for asking the host to resize.
    frame: Option<FramePtr>,
    view_ptr: usize,
    /// Width the host last told the view it has.
    last_width: i32,
}

struct FramePtr(vst3::ComPtr<IPlugFrame>);
// SAFETY: the host's frame is only called from the thread that asks for the resize.
unsafe impl Send for FramePtr {}

struct TestProcessor {
    inner: Arc<Mutex<Inner>>,
}

impl TestProcessor {
    const GAIN: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000001);
    const TONE: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000002);
    const CRASH: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000003);
    const HANG: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000004);

    fn new(kind: Kind) -> Self {
        TestProcessor {
            inner: Arc::new(Mutex::new(Inner {
                kind,
                a: if kind == Kind::Tone { 440.0 } else { 1.0 },
                b: if kind == Kind::Crasher { 3 } else { 0 },
                channels: 2,
                rate: 48_000.0,
                phase: 0.0,
                blocks: 0,
                lines: vec![],
                pos: 0,
                editor_open: false,
                frame: None,
                view_ptr: 0,
                last_width: 0,
            })),
        }
    }
}

impl Class for TestProcessor {
    type Interfaces = (IComponent, IAudioProcessor, IEditController);
}

const PARAM_GAIN: u32 = 0;
const PARAM_EDITOR: u32 = 1;
/// Read-only: how many times the editor's window has painted (Windows; always 0 elsewhere).
const PARAM_PAINTS: u32 = 2;
/// Writable: set to 1 and the editor asks its host frame for a 480 by 300 view; 0 asks for 320 by 200.
const PARAM_RESIZE: u32 = 3;
/// Read-only: the width the host last gave the view through `onSize`.
const PARAM_WIDTH: u32 = 4;

#[cfg(windows)]
mod gui {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, WM_PAINT, WNDCLASSEXW,
        WS_CHILD, WS_VISIBLE,
    };

    pub static PAINTS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let brush = CreateSolidBrush(COLORREF(0x0000_00FF));
            FillRect(dc, &ps.rcPaint, brush);
            let _ = DeleteObject(brush.into());
            let _ = EndPaint(h, &ps);
            PAINTS.fetch_add(1, Ordering::SeqCst);
            return LRESULT(0);
        }
        DefWindowProcW(h, m, w, l)
    }

    /// A red child window of `parent`, repainting on request.
    pub unsafe fn create_child(parent: *mut c_void, w: i32, h: i32) -> isize {
        let class: Vec<u16> = "StudioTestEditorView\0".encode_utf16().collect();
        let Ok(module) = GetModuleHandleW(None) else {
            return 0;
        };
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: module.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        match CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            w,
            h,
            Some(HWND(parent)),
            None,
            Some(module.into()),
            None,
        ) {
            Ok(hwnd) => hwnd.0 as isize,
            Err(_) => 0,
        }
    }

    pub unsafe fn destroy(h: isize) {
        if h != 0 {
            let _ = DestroyWindow(HWND(h as *mut c_void));
        }
    }
}

#[cfg(target_os = "macos")]
mod gui_mac {
    use std::ffi::c_void;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, MainThreadMarker};
    use objc2_app_kit::NSView;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    /// `CGColorRef`'s pointee, so the message's type encoding matches.
    #[repr(C)]
    pub struct CGColor {
        _p: [u8; 0],
    }
    // SAFETY: the same encoding Core Graphics' own bindings use.
    unsafe impl objc2::encode::RefEncode for CGColor {
        const ENCODING_REF: objc2::encode::Encoding =
            objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGColor", &[]));
    }

    /// A red subview of the host's `NSView` (a layer with a background colour).
    pub unsafe fn create_child(parent: *mut c_void, w: f64, h: f64) -> isize {
        // small numbers are the host tests' stand-in handles, not pointers
        if (parent as usize) < 0x10000 {
            return 0;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return 0;
        };
        let parent = &*(parent as *const NSView);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
        let view: Retained<NSView> = NSView::initWithFrame(mtm.alloc::<NSView>(), frame);
        view.setWantsLayer(true);
        let layer: *mut AnyObject = msg_send![&*view, layer];
        let red: *mut AnyObject = msg_send![class!(NSColor), redColor];
        let cg: *const CGColor = msg_send![red, CGColor];
        let _: () = msg_send![layer, setBackgroundColor: cg];
        parent.addSubview(&view);
        Retained::into_raw(view) as isize
    }

    pub unsafe fn destroy(v: isize) {
        if v != 0 {
            let view: Retained<NSView> = Retained::from_raw(v as *mut NSView).unwrap();
            view.removeFromSuperview();
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod gui_x11 {
    use std::sync::{Mutex, OnceLock};

    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, CreateWindowAux, WindowClass};
    use x11rb::rust_connection::RustConnection;
    use x11rb::COPY_DEPTH_FROM_PARENT;

    static CONN: OnceLock<Mutex<Option<RustConnection>>> = OnceLock::new();

    /// A red child window of the X window `parent` (painted by the server from its background).
    pub fn create_child(parent: u32, w: u16, h: u16) -> u32 {
        let Ok((conn, _)) = x11rb::connect(None) else {
            return 0;
        };
        let Ok(id) = conn.generate_id() else { return 0 };
        let ok = conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                id,
                parent,
                0,
                0,
                w,
                h,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new().background_pixel(0x00FF_0000),
            )
            .is_ok()
            && conn.map_window(id).is_ok()
            && conn.flush().is_ok();
        if !ok {
            return 0;
        }
        *CONN.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(conn);
        id
    }

    pub fn destroy(id: u32) {
        if let Some(Some(c)) = CONN.get().map(|m| m.lock().unwrap().take()) {
            let _ = c.destroy_window(id);
            let _ = c.flush();
        }
    }
}

#[cfg(windows)]
fn paints() -> f64 {
    gui::PAINTS.load(std::sync::atomic::Ordering::SeqCst) as f64
}
#[cfg(not(windows))]
fn paints() -> f64 {
    0.0
}

/// The editor: attaches to a window and says so through the read-only "Editor open" parameter.
struct TestView {
    inner: Arc<Mutex<Inner>>,
    /// The editor's child window, where there is one.
    child: Mutex<isize>,
}

impl Class for TestView {
    type Interfaces = (IPlugView,);
}

unsafe fn platform_ok(t: FIDString) -> bool {
    if t.is_null() {
        return false;
    }
    let name = std::ffi::CStr::from_ptr(t).to_string_lossy();
    matches!(&*name, "HWND" | "NSView" | "X11EmbedWindowID")
}

impl IPlugViewTrait for TestView {
    unsafe fn isPlatformTypeSupported(&self, t: FIDString) -> tresult {
        if platform_ok(t) {
            kResultTrue
        } else {
            kResultFalse
        }
    }
    unsafe fn attached(&self, parent: *mut c_void, t: FIDString) -> tresult {
        if parent.is_null() || !platform_ok(t) {
            return kInvalidArgument;
        }
        #[cfg(windows)]
        {
            *self.child.lock().unwrap() = gui::create_child(parent, 320, 200);
        }
        #[cfg(target_os = "macos")]
        {
            *self.child.lock().unwrap() = gui_mac::create_child(parent, 320.0, 200.0);
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            *self.child.lock().unwrap() =
                gui_x11::create_child(parent as usize as u32, 320, 200) as isize;
        }
        self.inner.lock().unwrap().editor_open = true;
        kResultOk
    }
    unsafe fn removed(&self) -> tresult {
        #[cfg(windows)]
        gui::destroy(std::mem::take(&mut *self.child.lock().unwrap()));
        #[cfg(target_os = "macos")]
        gui_mac::destroy(std::mem::take(&mut *self.child.lock().unwrap()));
        #[cfg(all(unix, not(target_os = "macos")))]
        gui_x11::destroy(std::mem::take(&mut *self.child.lock().unwrap()) as u32);
        let mut i = self.inner.lock().unwrap();
        i.editor_open = false;
        i.frame = None;
        i.view_ptr = 0;
        kResultOk
    }
    unsafe fn onWheel(&self, _d: f32) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyDown(&self, _k: char16, _c: int16, _m: int16) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyUp(&self, _k: char16, _c: int16, _m: int16) -> tresult {
        kResultFalse
    }
    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        *size = ViewRect {
            left: 0,
            top: 0,
            right: 320,
            bottom: 200,
        };
        kResultOk
    }
    unsafe fn onSize(&self, r: *mut ViewRect) -> tresult {
        let r = &*r;
        self.inner.lock().unwrap().last_width = r.right - r.left;
        kResultOk
    }
    unsafe fn onFocus(&self, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setFrame(&self, f: *mut IPlugFrame) -> tresult {
        let mut i = self.inner.lock().unwrap();
        i.frame = vst3::ComRef::from_raw(f).map(|r| FramePtr(r.to_com_ptr()));
        kResultOk
    }
    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }
    unsafe fn checkSizeConstraint(&self, _r: *mut ViewRect) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for TestProcessor {
    unsafe fn setComponentState(&self, _s: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, _s: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _s: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        if self.inner.lock().unwrap().kind == Kind::Gain {
            5
        } else {
            0
        }
    }
    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        let info = &mut *info;
        match index {
            0 => {
                info.id = PARAM_GAIN;
                copy_wstring("Gain", &mut info.title);
                copy_wstring("Gain", &mut info.shortTitle);
                copy_wstring("x2", &mut info.units);
                info.stepCount = 0;
                info.defaultNormalizedValue = 0.5;
                info.unitId = 0;
                info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
                kResultOk
            }
            1 => {
                info.id = PARAM_EDITOR;
                copy_wstring("Editor open", &mut info.title);
                copy_wstring("Editor", &mut info.shortTitle);
                copy_wstring("", &mut info.units);
                info.stepCount = 1;
                info.defaultNormalizedValue = 0.0;
                info.unitId = 0;
                info.flags = ParameterInfo_::ParameterFlags_::kIsReadOnly as i32;
                kResultOk
            }
            2 => {
                info.id = PARAM_PAINTS;
                copy_wstring("Paints", &mut info.title);
                copy_wstring("Paints", &mut info.shortTitle);
                copy_wstring("", &mut info.units);
                info.stepCount = 0;
                info.defaultNormalizedValue = 0.0;
                info.unitId = 0;
                info.flags = ParameterInfo_::ParameterFlags_::kIsReadOnly as i32;
                kResultOk
            }
            3 => {
                info.id = PARAM_RESIZE;
                copy_wstring("Resize", &mut info.title);
                copy_wstring("Resize", &mut info.shortTitle);
                copy_wstring("", &mut info.units);
                info.stepCount = 1;
                info.defaultNormalizedValue = 0.0;
                info.unitId = 0;
                info.flags = 0;
                kResultOk
            }
            4 => {
                info.id = PARAM_WIDTH;
                copy_wstring("Width", &mut info.title);
                copy_wstring("Width", &mut info.shortTitle);
                copy_wstring("", &mut info.units);
                info.stepCount = 0;
                info.defaultNormalizedValue = 0.0;
                info.unitId = 0;
                info.flags = ParameterInfo_::ParameterFlags_::kIsReadOnly as i32;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }
    unsafe fn getParamStringByValue(&self, _id: u32, v: f64, s: *mut String128) -> tresult {
        copy_wstring(&format!("{:.2}", v * 2.0), &mut *s);
        kResultOk
    }
    unsafe fn getParamValueByString(&self, _id: u32, _s: *mut TChar, _v: *mut f64) -> tresult {
        kNotImplemented
    }
    unsafe fn normalizedParamToPlain(&self, _id: u32, v: f64) -> f64 {
        v * 2.0
    }
    unsafe fn plainParamToNormalized(&self, _id: u32, v: f64) -> f64 {
        v / 2.0
    }
    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        let i = self.inner.lock().unwrap();
        match id {
            PARAM_GAIN => i.a as f64 / 2.0,
            PARAM_EDITOR => i.editor_open as u8 as f64,
            PARAM_PAINTS => paints(),
            PARAM_WIDTH => i.last_width as f64,
            _ => 0.0,
        }
    }
    unsafe fn setParamNormalized(&self, id: u32, v: f64) -> tresult {
        if id == PARAM_RESIZE {
            // the editor asks its host for a new size, as a plug-in does when the user
            // changes something in its own window
            let (frame, view) = {
                let i = self.inner.lock().unwrap();
                (i.frame.as_ref().map(|f| f.0.as_ptr()), i.view_ptr)
            };
            if let (Some(f), true) = (frame, view != 0) {
                let (w, h) = if v >= 0.5 { (480, 300) } else { (320, 200) };
                let mut r = ViewRect {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                };
                ((*(*f).vtbl).resizeView)(f, view as *mut IPlugView, &mut r);
            }
            kResultOk
        } else if id == PARAM_GAIN {
            self.inner.lock().unwrap().a = (v * 2.0) as f32;
            kResultOk
        } else {
            kInvalidArgument
        }
    }
    unsafe fn setComponentHandler(&self, _h: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, name: FIDString) -> *mut IPlugView {
        if name.is_null()
            || std::ffi::CStr::from_ptr(name).to_bytes() != b"editor"
            || self.inner.lock().unwrap().kind != Kind::Gain
        {
            return std::ptr::null_mut();
        }
        let view = ComWrapper::new(TestView {
            inner: self.inner.clone(),
            child: Mutex::new(0),
        })
        .to_com_ptr::<IPlugView>()
        .map_or(std::ptr::null_mut(), |p| p.into_raw());
        self.inner.lock().unwrap().view_ptr = view as usize;
        view
    }
}

impl IPluginBaseTrait for TestProcessor {
    unsafe fn initialize(&self, _c: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for TestProcessor {
    unsafe fn getControllerClassId(&self, _id: *mut TUID) -> tresult {
        kNotImplemented
    }
    unsafe fn setIoMode(&self, _m: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> i32 {
        match media as MediaTypes {
            MediaTypes_::kAudio if (dir as BusDirections) <= BusDirections_::kOutput => 1,
            _ => 0,
        }
    }
    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        dir: BusDirection,
        index: i32,
        bus: *mut BusInfo,
    ) -> tresult {
        if media as MediaTypes != MediaTypes_::kAudio || index != 0 {
            return kInvalidArgument;
        }
        let ch = self.inner.lock().unwrap().channels;
        let bus = &mut *bus;
        bus.mediaType = MediaTypes_::kAudio as MediaType;
        bus.direction = dir;
        bus.channelCount = ch;
        copy_wstring(
            if dir as BusDirections == BusDirections_::kInput {
                "Input"
            } else {
                "Output"
            },
            &mut bus.name,
        );
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _i: *mut RoutingInfo, _o: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _m: MediaType, _d: BusDirection, _i: i32, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        let Some(s) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let mut buf = [0u8; 8];
        let mut got = 0;
        s.read(buf.as_mut_ptr() as *mut c_void, 8, &mut got);
        if got != 8 {
            return kResultFalse;
        }
        let mut i = self.inner.lock().unwrap();
        i.a = f32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        i.b = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        kResultOk
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(s) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let i = self.inner.lock().unwrap();
        let mut buf = [0u8; 8];
        buf[..4].copy_from_slice(&i.a.to_le_bytes());
        buf[4..].copy_from_slice(&i.b.to_le_bytes());
        let mut put = 0;
        s.write(buf.as_mut_ptr() as *mut c_void, 8, &mut put);
        if put == 8 {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

impl IAudioProcessorTrait for TestProcessor {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        n_in: i32,
        outputs: *mut SpeakerArrangement,
        n_out: i32,
    ) -> tresult {
        if n_in != 1 || n_out != 1 || *inputs != *outputs {
            return kResultFalse;
        }
        let ch = if *inputs == SpeakerArr::kMono {
            1
        } else if *inputs == SpeakerArr::kStereo {
            2
        } else {
            return kResultFalse;
        };
        self.inner.lock().unwrap().channels = ch;
        kResultTrue
    }
    unsafe fn getBusArrangement(
        &self,
        _d: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        *arr = if self.inner.lock().unwrap().channels == 1 {
            SpeakerArr::kMono
        } else {
            SpeakerArr::kStereo
        };
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultOk
        } else {
            kNotImplemented
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        let i = self.inner.lock().unwrap();
        if i.kind == Kind::Gain {
            i.b
        } else {
            0
        }
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        let mut i = self.inner.lock().unwrap();
        i.rate = (*setup).sampleRate;
        let len = i.b as usize + 1;
        let ch = i.channels as usize;
        i.lines = vec![vec![0.0; len]; ch];
        i.pos = 0;
        kResultOk
    }
    unsafe fn setProcessing(&self, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let d = &*data;
        if d.numInputs != 1 || d.numOutputs != 1 {
            return kResultOk;
        }
        let n = d.numSamples as usize;
        let (ib, ob) = (&*d.inputs, &*d.outputs);
        let ch = ib.numChannels.min(ob.numChannels) as usize;
        let ins = slice::from_raw_parts(ib.__field0.channelBuffers32, ch);
        let outs = slice::from_raw_parts(ob.__field0.channelBuffers32, ch);
        let mut st = self.inner.lock().unwrap();
        st.blocks += 1;
        // automation: the last value of the gain parameter in this block
        if let Some(ch) = ComRef::from_raw(d.inputParameterChanges) {
            for k in 0..ch.getParameterCount() {
                let Some(q) = ComRef::from_raw(ch.getParameterData(k)) else {
                    continue;
                };
                if q.getParameterId() != PARAM_GAIN {
                    continue;
                }
                let points = q.getPointCount();
                if points > 0 {
                    let (mut off, mut v) = (0i32, 0f64);
                    q.getPoint(points - 1, &mut off, &mut v);
                    st.a = (v * 2.0) as f32;
                }
            }
        }
        match st.kind {
            Kind::Hanger => {
                // a plug-in that never returns from process: any deadline is shorter than this
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(3600));
                }
            }
            Kind::Crasher => {
                if st.blocks > st.b {
                    std::process::abort();
                }
                for c in 0..ch {
                    std::ptr::copy(ins[c], outs[c], n);
                }
            }
            Kind::Tone => {
                let step = std::f64::consts::TAU * st.a as f64 / st.rate;
                let start = st.phase;
                for c in 0..ch {
                    let out = slice::from_raw_parts_mut(outs[c], n);
                    for (k, o) in out.iter_mut().enumerate() {
                        *o = 0.5 * (start + step * k as f64).sin() as f32;
                    }
                }
                st.phase = (start + step * n as f64) % std::f64::consts::TAU;
            }
            Kind::Gain => {
                let gain = st.a;
                let lat = st.b as usize;
                let len = lat + 1;
                if st.lines.len() < ch || st.lines.first().map_or(0, |l| l.len()) != len {
                    st.lines = vec![vec![0.0; len]; ch];
                    st.pos = 0;
                }
                let start = st.pos;
                for c in 0..ch {
                    let input = slice::from_raw_parts(ins[c], n);
                    let out = slice::from_raw_parts_mut(outs[c], n);
                    let line = &mut st.lines[c];
                    let mut p = start;
                    for (o, x) in out.iter_mut().zip(input) {
                        line[p] = *x * gain;
                        *o = line[(p + len - lat) % len];
                        p = (p + 1) % len;
                    }
                }
                st.pos = (start + n) % len;
            }
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

const CLASSES: [(TUID, &str, Kind); 4] = [
    (TestProcessor::GAIN, "Studio Test Gain", Kind::Gain),
    (TestProcessor::TONE, "Studio Test Tone", Kind::Tone),
    (TestProcessor::CRASH, "Studio Test Crasher", Kind::Crasher),
    (TestProcessor::HANG, "Studio Test Hanger", Kind::Hanger),
];

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = &mut *info;
        copy_cstring("SnapEye tests", &mut info.vendor);
        copy_cstring("https://github.com/blaineam/SnapEye", &mut info.url);
        copy_cstring("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        CLASSES.len() as i32
    }
    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let Some((cid, name, _)) = CLASSES.get(index as usize) else {
            return kInvalidArgument;
        };
        let info = &mut *info;
        info.cid = *cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring("Audio Module Class", &mut info.category);
        copy_cstring(name, &mut info.name);
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        let want = *(cid as *const TUID);
        let Some((_, _, kind)) = CLASSES.iter().find(|(c, _, _)| *c == want) else {
            return kInvalidArgument;
        };
        let instance = ComWrapper::new(TestProcessor::new(*kind))
            .to_com_ptr::<FUnknown>()
            .unwrap();
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn InitDll() -> bool {
    true
}
#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn ExitDll() -> bool {
    true
}
#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleEntry(_b: *mut c_void) -> bool {
    true
}
#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleExit() -> bool {
    true
}
#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleEntry(_h: *mut c_void) -> bool {
    true
}
#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleExit() -> bool {
    true
}

#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .unwrap()
        .into_raw()
}
