//! A tiny VST3 audio effect with three classes, so the host's tests can prove loading, chain order,
//! bypass, state restore, latency and crash isolation against a real plugin binary:
//!
//! * **Test Gain** multiplies by a gain and delays by a latency, both set by its saved state.
//! * **Test Tone** ignores its input and writes a sine (state: frequency in the gain slot).
//! * **Test Crasher** passes audio through and aborts the process after N blocks (state: N).
//!
//! State is 8 bytes: an `f32` (gain, frequency) then a `u32` (latency, blocks before the crash).
//! Built from the VST 3 API (MIT since 3.8) through the `vst3` bindings crate.

#![allow(non_upper_case_globals, non_camel_case_types, non_snake_case)]
#![allow(unsafe_op_in_unsafe_fn)]
// The bindings' integer types differ between platforms, so some casts are no-ops on some of them.
#![allow(clippy::unnecessary_cast, clippy::needless_range_loop)]

use std::ffi::{c_char, c_void, CString};
use std::slice;
use std::sync::Mutex;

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
}

struct TestProcessor {
    inner: Mutex<Inner>,
}

impl TestProcessor {
    const GAIN: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000001);
    const TONE: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000002);
    const CRASH: TUID = uid(0x5A7E0001, 0x7E57F00D, 0x5EEDCAFE, 0x00000003);

    fn new(kind: Kind) -> Self {
        TestProcessor {
            inner: Mutex::new(Inner {
                kind,
                a: if kind == Kind::Tone { 440.0 } else { 1.0 },
                b: if kind == Kind::Crasher { 3 } else { 0 },
                channels: 2,
                rate: 48_000.0,
                phase: 0.0,
                blocks: 0,
                lines: vec![],
                pos: 0,
            }),
        }
    }
}

impl Class for TestProcessor {
    type Interfaces = (IComponent, IAudioProcessor);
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
        match st.kind {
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

const CLASSES: [(TUID, &str, Kind); 3] = [
    (TestProcessor::GAIN, "Studio Test Gain", Kind::Gain),
    (TestProcessor::TONE, "Studio Test Tone", Kind::Tone),
    (TestProcessor::CRASH, "Studio Test Crasher", Kind::Crasher),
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
