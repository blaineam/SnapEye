#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]
#![allow(unsafe_op_in_unsafe_fn)]

use std::ffi::{c_char, c_void, CStr};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, MainThreadMarker};
use objc2_foundation::NSRect;
use studio_audio::plugin::{
    ParamInfo, PluginError, PluginFormat, PluginHost, PluginInfo, PluginInstance,
};

type OSStatus = i32;
type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDataRef = *const c_void;
type AudioComponent = *mut c_void;
type AudioUnit = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioComponentDescription {
    component_type: u32,
    component_sub_type: u32,
    component_manufacturer: u32,
    component_flags: u32,
    component_flags_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SMPTETime {
    subframes: i16,
    subframe_divisor: i16,
    counter: u32,
    kind: u32,
    flags: u32,
    hours: i16,
    minutes: i16,
    seconds: i16,
    frames: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioTimeStamp {
    sample_time: f64,
    host_time: u64,
    rate_scalar: f64,
    word_clock_time: u64,
    smpte: SMPTETime,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioBuffer {
    channels: u32,
    byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList2 {
    count: u32,
    buffers: [AudioBuffer; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StreamDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct RenderCallback {
    proc_: extern "C" fn(
        *mut c_void,
        *mut u32,
        *const AudioTimeStamp,
        u32,
        u32,
        *mut AudioBufferList2,
    ) -> OSStatus,
    refcon: *mut c_void,
}

#[repr(C)]
struct ParameterInfoRaw {
    name: [c_char; 52],
    unit_name: CFStringRef,
    clump_id: u32,
    cf_name: CFStringRef,
    unit: u32,
    min: f32,
    max: f32,
    default: f32,
    flags: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioComponentFindNext(
        prev: AudioComponent,
        desc: *const AudioComponentDescription,
    ) -> AudioComponent;
    fn AudioComponentGetDescription(
        c: AudioComponent,
        d: *mut AudioComponentDescription,
    ) -> OSStatus;
    fn AudioComponentCopyName(c: AudioComponent, name: *mut CFStringRef) -> OSStatus;
    fn AudioComponentInstanceNew(c: AudioComponent, u: *mut AudioUnit) -> OSStatus;
    fn AudioComponentInstanceDispose(u: AudioUnit) -> OSStatus;
    fn AudioUnitInitialize(u: AudioUnit) -> OSStatus;
    fn AudioUnitUninitialize(u: AudioUnit) -> OSStatus;
    fn AudioUnitSetProperty(
        u: AudioUnit,
        id: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> OSStatus;
    fn AudioUnitGetProperty(
        u: AudioUnit,
        id: u32,
        scope: u32,
        element: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> OSStatus;
    fn AudioUnitGetPropertyInfo(
        u: AudioUnit,
        id: u32,
        scope: u32,
        element: u32,
        size: *mut u32,
        writable: *mut u8,
    ) -> OSStatus;
    fn AudioUnitSetParameter(
        u: AudioUnit,
        id: u32,
        scope: u32,
        element: u32,
        value: f32,
        offset: u32,
    ) -> OSStatus;
    fn AudioUnitGetParameter(
        u: AudioUnit,
        id: u32,
        scope: u32,
        element: u32,
        value: *mut f32,
    ) -> OSStatus;
    fn AudioUnitRender(
        u: AudioUnit,
        flags: *mut u32,
        ts: *const AudioTimeStamp,
        bus: u32,
        frames: u32,
        data: *mut AudioBufferList2,
    ) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(x: CFTypeRef);
    fn CFStringGetCString(s: CFStringRef, buf: *mut c_char, size: isize, enc: u32) -> u8;
    fn CFPropertyListCreateData(
        alloc: CFTypeRef,
        plist: CFTypeRef,
        format: isize,
        options: usize,
        error: *mut CFTypeRef,
    ) -> CFDataRef;
    fn CFPropertyListCreateWithData(
        alloc: CFTypeRef,
        data: CFDataRef,
        options: usize,
        format: *mut isize,
        error: *mut CFTypeRef,
    ) -> CFTypeRef;
    fn CFDataCreate(alloc: CFTypeRef, bytes: *const u8, len: isize) -> CFDataRef;
    fn CFDataGetBytePtr(d: CFDataRef) -> *const u8;
    fn CFDataGetLength(d: CFDataRef) -> isize;
}

#[link(name = "CoreAudioKit", kind = "framework")]
extern "C" {}

/// `AudioUnit`'s pointee, so Objective-C message type encodings match.
#[repr(C)]
struct OpaqueAudioUnit {
    _p: [u8; 0],
}
// SAFETY: the encoding Apple's headers give `AudioComponentInstance`.
unsafe impl objc2::encode::RefEncode for OpaqueAudioUnit {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(
        &objc2::encode::Encoding::Struct("OpaqueAudioComponentInstance", &[]),
    );
}

const UTF8: u32 = 0x0800_0100;
const GLOBAL: u32 = 0;
const INPUT: u32 = 1;
const OUTPUT: u32 = 2;
const P_CLASS_INFO: u32 = 0;
const P_PARAM_LIST: u32 = 3;
const P_PARAM_INFO: u32 = 4;
const P_STREAM_FORMAT: u32 = 8;
const P_LATENCY: u32 = 12;
const P_MAX_FRAMES: u32 = 14;
const P_RENDER_CALLBACK: u32 = 23;
const FLAG_WRITABLE: u32 = 1 << 31;
const FLAG_READABLE: u32 = 1 << 30;
const MAX_FRAMES: u32 = 4096;

fn four(s: &str) -> u32 {
    s.bytes().fold(0, |a, b| (a << 8) | b as u32)
}

fn unfour(v: u32) -> String {
    v.to_be_bytes().iter().map(|&b| b as char).collect()
}

/// Plug-in ids are `au:<type>/<subtype>/<manufacturer>` as four-character codes.
fn id_of(d: &AudioComponentDescription) -> String {
    format!(
        "au:{}/{}/{}",
        unfour(d.component_type),
        unfour(d.component_sub_type),
        unfour(d.component_manufacturer)
    )
}

fn desc_of(id: &str) -> Option<AudioComponentDescription> {
    let rest = id.strip_prefix("au:")?;
    let p: Vec<&str> = rest.split('/').collect();
    if p.len() != 3 || p.iter().any(|s| s.len() != 4) {
        return None;
    }
    Some(AudioComponentDescription {
        component_type: four(p[0]),
        component_sub_type: four(p[1]),
        component_manufacturer: four(p[2]),
        ..Default::default()
    })
}

unsafe fn cf_string(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut buf = [0 as c_char; 256];
    if CFStringGetCString(s, buf.as_mut_ptr(), 256, UTF8) != 0 {
        CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
    } else {
        String::new()
    }
}

/// Lists and loads the effect Audio Units installed on this Mac.
#[derive(Default)]
pub struct AuHost;

impl AuHost {
    pub fn new() -> AuHost {
        AuHost
    }
}

impl PluginHost for AuHost {
    fn scan(&mut self) -> Vec<PluginInfo> {
        let want = AudioComponentDescription {
            component_type: four("aufx"),
            ..Default::default()
        };
        let mut out = vec![];
        unsafe {
            let mut c: AudioComponent = std::ptr::null_mut();
            loop {
                c = AudioComponentFindNext(c, &want);
                if c.is_null() {
                    break;
                }
                let mut d = AudioComponentDescription::default();
                if AudioComponentGetDescription(c, &mut d) != 0 {
                    continue;
                }
                let mut name: CFStringRef = std::ptr::null();
                AudioComponentCopyName(c, &mut name);
                let full = cf_string(name);
                if !name.is_null() {
                    CFRelease(name);
                }
                // names come as "Vendor: Name"
                let (vendor, title) = match full.split_once(": ") {
                    Some((v, n)) => (v.to_string(), n.to_string()),
                    None => (unfour(d.component_manufacturer), full),
                };
                out.push(PluginInfo {
                    id: id_of(&d),
                    name: title,
                    vendor,
                    format: PluginFormat::Auv3,
                });
            }
        }
        out
    }

    fn load(
        &mut self,
        plugin: &str,
        sample_rate: u32,
    ) -> Result<Box<dyn PluginInstance>, PluginError> {
        let d = desc_of(plugin).ok_or_else(|| PluginError::Missing(plugin.to_string()))?;
        AuPlugin::new(plugin, &d, sample_rate).map(|p| Box::new(p) as Box<dyn PluginInstance>)
    }

    /// Third-party Audio Units run in this process (AUv3 extensions run in their own).
    fn sandboxed(&self) -> bool {
        false
    }
}

/// The audio the render callback hands to the unit.
struct Feed {
    input: Vec<f32>,
}

extern "C" fn pull_input(
    refcon: *mut c_void,
    _flags: *mut u32,
    _ts: *const AudioTimeStamp,
    _bus: u32,
    frames: u32,
    data: *mut AudioBufferList2,
) -> OSStatus {
    unsafe {
        let feed = &*(refcon as *const Feed);
        let list = &mut *data;
        let n = (frames as usize).min(feed.input.len());
        let count = list.count.min(2) as usize;
        for buf in &list.buffers[..count] {
            let out = std::slice::from_raw_parts_mut(buf.data as *mut f32, frames as usize);
            out[..n].copy_from_slice(&feed.input[..n]);
            out[n..].fill(0.0);
        }
    }
    0
}

pub struct AuPlugin {
    name: String,
    unit: AudioUnit,
    channels: u32,
    rate: u32,
    sample_time: f64,
    feed: Box<Feed>,
    out: [Vec<f32>; 2],
    params: Vec<(u32, f32, f32, f32, String, bool)>,
    editor: Option<Retained<AnyObject>>,
}

// SAFETY: the unit is only touched through `&mut self`; the engine moves a plugin between threads
// but never uses it from two at once.
unsafe impl Send for AuPlugin {}

fn status(what: &str, s: OSStatus) -> Result<(), PluginError> {
    if s == 0 {
        Ok(())
    } else {
        Err(PluginError::Failed(format!("{what} failed ({s})")))
    }
}

impl AuPlugin {
    fn new(id: &str, d: &AudioComponentDescription, rate: u32) -> Result<AuPlugin, PluginError> {
        let fail = |m: String| PluginError::LoadFailed(id.to_string(), m);
        unsafe {
            let comp = AudioComponentFindNext(std::ptr::null_mut(), d);
            if comp.is_null() {
                return Err(PluginError::Missing(id.to_string()));
            }
            let mut unit: AudioUnit = std::ptr::null_mut();
            let s = AudioComponentInstanceNew(comp, &mut unit);
            if s != 0 || unit.is_null() {
                return Err(fail(format!("could not create the unit ({s})")));
            }
            let mut p = AuPlugin {
                name: id.to_string(),
                unit,
                channels: 1,
                rate,
                sample_time: 0.0,
                feed: Box::new(Feed { input: vec![] }),
                out: [vec![], vec![]],
                params: vec![],
                editor: None,
            };
            // mono if the unit takes it, else stereo (both sides carry the same signal)
            if p.configure(1, rate).is_err() {
                p.configure(2, rate).map_err(|e| fail(e.to_string()))?;
            }
            p.read_params();
            Ok(p)
        }
    }

    unsafe fn configure(&mut self, channels: u32, rate: u32) -> Result<(), PluginError> {
        AudioUnitUninitialize(self.unit);
        let f = StreamDescription {
            sample_rate: rate as f64,
            format_id: four("lpcm"),
            format_flags: 1 | 8 | 32, // float, packed, non-interleaved
            bytes_per_packet: 4,
            frames_per_packet: 1,
            bytes_per_frame: 4,
            channels_per_frame: channels,
            bits_per_channel: 32,
            reserved: 0,
        };
        let size = std::mem::size_of::<StreamDescription>() as u32;
        for scope in [INPUT, OUTPUT] {
            status(
                "setting the audio format",
                AudioUnitSetProperty(
                    self.unit,
                    P_STREAM_FORMAT,
                    scope,
                    0,
                    &f as *const _ as *const c_void,
                    size,
                ),
            )?;
        }
        let max = MAX_FRAMES;
        AudioUnitSetProperty(
            self.unit,
            P_MAX_FRAMES,
            GLOBAL,
            0,
            &max as *const u32 as *const c_void,
            4,
        );
        let cb = RenderCallback {
            proc_: pull_input,
            refcon: &*self.feed as *const Feed as *mut c_void,
        };
        status(
            "setting the input",
            AudioUnitSetProperty(
                self.unit,
                P_RENDER_CALLBACK,
                INPUT,
                0,
                &cb as *const _ as *const c_void,
                std::mem::size_of::<RenderCallback>() as u32,
            ),
        )?;
        status("initialising", AudioUnitInitialize(self.unit))?;
        self.channels = channels;
        Ok(())
    }

    unsafe fn read_params(&mut self) {
        let mut size = 0u32;
        let mut w = 0u8;
        if AudioUnitGetPropertyInfo(self.unit, P_PARAM_LIST, GLOBAL, 0, &mut size, &mut w) != 0
            || size == 0
        {
            return;
        }
        let mut ids = vec![0u32; size as usize / 4];
        if AudioUnitGetProperty(
            self.unit,
            P_PARAM_LIST,
            GLOBAL,
            0,
            ids.as_mut_ptr() as *mut c_void,
            &mut size,
        ) != 0
        {
            return;
        }
        for id in ids {
            let mut info: ParameterInfoRaw = std::mem::zeroed();
            let mut sz = std::mem::size_of::<ParameterInfoRaw>() as u32;
            if AudioUnitGetProperty(
                self.unit,
                P_PARAM_INFO,
                GLOBAL,
                id,
                &mut info as *mut _ as *mut c_void,
                &mut sz,
            ) != 0
            {
                continue;
            }
            let name = CStr::from_ptr(info.name.as_ptr())
                .to_string_lossy()
                .into_owned();
            let writable = info.flags & FLAG_WRITABLE != 0 && info.flags & FLAG_READABLE != 0;
            self.params
                .push((id, info.min, info.max, info.default, name, writable));
        }
    }

    fn render(&mut self, input: &[f32], out: &mut [f32]) -> Result<(), PluginError> {
        let n = input.len();
        self.feed.input.clear();
        self.feed.input.extend_from_slice(input);
        for o in &mut self.out {
            o.clear();
            o.resize(n, 0.0);
        }
        let ts = AudioTimeStamp {
            sample_time: self.sample_time,
            rate_scalar: 1.0,
            flags: 1 | 2, // sample time and host time valid (host time left at zero)
            ..Default::default()
        };
        let mut list = AudioBufferList2 {
            count: self.channels,
            buffers: [
                AudioBuffer {
                    channels: 1,
                    byte_size: (n * 4) as u32,
                    data: self.out[0].as_mut_ptr() as *mut c_void,
                },
                AudioBuffer {
                    channels: 1,
                    byte_size: (n * 4) as u32,
                    data: self.out[1].as_mut_ptr() as *mut c_void,
                },
            ],
        };
        let mut flags = 0u32;
        let s = unsafe { AudioUnitRender(self.unit, &mut flags, &ts, 0, n as u32, &mut list) };
        status("rendering", s)?;
        self.sample_time += n as f64;
        out.copy_from_slice(&self.out[0][..n]);
        Ok(())
    }
}

impl PluginInstance for AuPlugin {
    fn latency_samples(&self) -> u32 {
        let mut secs = 0f64;
        let mut size = 8u32;
        let s = unsafe {
            AudioUnitGetProperty(
                self.unit,
                P_LATENCY,
                GLOBAL,
                0,
                &mut secs as *mut f64 as *mut c_void,
                &mut size,
            )
        };
        if s == 0 {
            (secs * self.rate as f64).round().max(0.0) as u32
        } else {
            0
        }
    }

    fn process(&mut self, block: &mut [f32]) -> Result<(), PluginError> {
        for piece in block.chunks_mut(MAX_FRAMES as usize) {
            let input = piece.to_vec();
            self.render(&input, piece)
                .map_err(|e| PluginError::Failed(format!("{}: {e}", self.name)))?;
        }
        Ok(())
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        unsafe {
            let mut plist: CFTypeRef = std::ptr::null();
            let mut size = std::mem::size_of::<CFTypeRef>() as u32;
            if AudioUnitGetProperty(
                self.unit,
                P_CLASS_INFO,
                GLOBAL,
                0,
                &mut plist as *mut _ as *mut c_void,
                &mut size,
            ) != 0
                || plist.is_null()
            {
                return None;
            }
            // 200 is kCFPropertyListBinaryFormat_v1_0
            let data =
                CFPropertyListCreateData(std::ptr::null(), plist, 200, 0, std::ptr::null_mut());
            CFRelease(plist);
            if data.is_null() {
                return None;
            }
            let bytes =
                std::slice::from_raw_parts(CFDataGetBytePtr(data), CFDataGetLength(data) as usize)
                    .to_vec();
            CFRelease(data);
            Some(bytes)
        }
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), PluginError> {
        unsafe {
            let data = CFDataCreate(std::ptr::null(), state.as_ptr(), state.len() as isize);
            if data.is_null() {
                return Err(PluginError::Failed("no memory for the settings".into()));
            }
            let mut fmt = 0isize;
            let plist = CFPropertyListCreateWithData(
                std::ptr::null(),
                data,
                0,
                &mut fmt,
                std::ptr::null_mut(),
            );
            CFRelease(data);
            if plist.is_null() {
                return Err(PluginError::Failed(
                    "the saved settings are not readable".into(),
                ));
            }
            let s = AudioUnitSetProperty(
                self.unit,
                P_CLASS_INFO,
                GLOBAL,
                0,
                &plist as *const _ as *const c_void,
                std::mem::size_of::<CFTypeRef>() as u32,
            );
            CFRelease(plist);
            status("restoring the settings", s)
        }
    }

    fn parameters(&mut self) -> Vec<ParamInfo> {
        self.params
            .iter()
            .filter(|p| p.5)
            .map(|(id, min, max, def, name, _)| ParamInfo {
                id: *id,
                name: name.clone(),
                default: if max > min {
                    ((*def - *min) / (*max - *min)) as f64
                } else {
                    0.0
                },
                steps: 0,
            })
            .collect()
    }

    fn param(&mut self, id: u32) -> Option<f64> {
        let (_, min, max, ..) = self.params.iter().find(|p| p.0 == id)?;
        let mut v = 0f32;
        let s = unsafe { AudioUnitGetParameter(self.unit, id, GLOBAL, 0, &mut v) };
        (s == 0 && max > min).then(|| ((v - min) / (max - min)) as f64)
    }

    /// The unit's own view if it has one, else Apple's generic parameter view, added to the
    /// `NSView` `parent`. Main thread only.
    fn open_editor(&mut self, parent: u64) -> Result<(u32, u32), PluginError> {
        let fail = |m: &str| PluginError::Failed(m.to_string());
        MainThreadMarker::new().ok_or_else(|| fail("editors open on the main thread"))?;
        if parent == 0 {
            return Err(fail("no window to put the editor in"));
        }
        self.close_editor();
        let class = AnyClass::get(c"AUGenericView").ok_or_else(|| fail("no generic view here"))?;
        // SAFETY: Objective-C calls on the main thread with objects that outlive them; the view
        // is retained by `self.editor` until it is removed.
        unsafe {
            let alloc: *mut AnyObject = msg_send![class, alloc];
            let view: *mut AnyObject =
                msg_send![alloc, initWithAudioUnit: self.unit as *mut OpaqueAudioUnit];
            let view = Retained::from_raw(view).ok_or_else(|| fail("the unit has no view"))?;
            let parent = parent as usize as *mut AnyObject;
            let _: () = msg_send![parent, addSubview: &*view];
            let frame: NSRect = msg_send![&*view, frame];
            let size = (frame.size.width as u32, frame.size.height as u32);
            self.editor = Some(view);
            Ok(size)
        }
    }

    fn close_editor(&mut self) {
        if let Some(v) = self.editor.take() {
            // SAFETY: the view is alive (we hold it) and this is the main thread.
            unsafe {
                let _: () = msg_send![&*v, removeFromSuperview];
            }
        }
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<(), PluginError> {
        let Some((_, min, max, ..)) = self.params.iter().find(|p| p.0 == id) else {
            return Ok(());
        };
        let v = *min + (value.clamp(0.0, 1.0) as f32) * (*max - *min);
        status("setting a parameter", unsafe {
            AudioUnitSetParameter(self.unit, id, GLOBAL, 0, v, 0)
        })
    }
}

impl Drop for AuPlugin {
    fn drop(&mut self) {
        unsafe {
            AudioUnitUninitialize(self.unit);
            AudioComponentInstanceDispose(self.unit);
        }
    }
}
