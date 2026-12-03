//! One plugin running in this process, processing one mono channel.

use std::sync::Arc;

use vst3::{ComPtr, ComWrapper, Steinberg::Vst::*, Steinberg::*};

use crate::module::{HostError, Module};
use crate::params::{Changes, Frame, FrameState};
use crate::stream::MemStream;

pub struct Instance {
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    /// 1 if the plugin took a mono bus, 2 if it insisted on stereo (we feed both sides).
    channels: usize,
    max_block: usize,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
    controller: Option<ComPtr<IEditController>>,
    /// True when the controller is its own object (initialised and terminated by us).
    own_controller: bool,
    /// Parameter moves to hand to the plugin with the next block.
    pending: Vec<(u32, f64)>,
    view: Option<ComPtr<IPlugView>>,
    frame: Option<(ComWrapper<Frame>, FrameState)>,
    // Keeps the library loaded for as long as the plugin lives (fields drop in order, so this
    // is declared last).
    _module: Arc<Module>,
}

fn ok(r: tresult) -> bool {
    r == kResultOk || r == kResultTrue
}

impl Instance {
    pub fn new(
        module: Arc<Module>,
        cid: &[u8; 16],
        sample_rate: u32,
        max_block: usize,
    ) -> Result<Instance, HostError> {
        let fail = |what: &str| HostError::Plugin(what.to_string());
        unsafe {
            let component: ComPtr<IComponent> = module
                .create(cid)
                .ok_or_else(|| fail("the plugin would not create the component"))?;
            if !ok(component.initialize(module.host.as_ptr())) {
                return Err(fail("the plugin did not initialise"));
            }
            let processor = component
                .cast::<IAudioProcessor>()
                .ok_or_else(|| fail("the component is not an audio processor"))?;
            if processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as i32) != kResultOk {
                return Err(fail("the plugin cannot process 32-bit audio"));
            }
            let mut channels = 1;
            let mut mono = SpeakerArr::kMono;
            if !ok(processor.setBusArrangements(&mut mono, 1, &mut mono, 1)) {
                let mut st = SpeakerArr::kStereo;
                if !ok(processor.setBusArrangements(&mut st, 1, &mut st, 1)) {
                    return Err(fail("the plugin takes neither a mono nor a stereo bus"));
                }
                channels = 2;
            }
            component.activateBus(
                MediaTypes_::kAudio as i32,
                BusDirections_::kInput as i32,
                0,
                1,
            );
            component.activateBus(
                MediaTypes_::kAudio as i32,
                BusDirections_::kOutput as i32,
                0,
                1,
            );
            let mut setup = ProcessSetup {
                processMode: ProcessModes_::kRealtime as i32,
                symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
                maxSamplesPerBlock: max_block as i32,
                sampleRate: sample_rate as f64,
            };
            if !ok(processor.setupProcessing(&mut setup)) {
                return Err(fail("the plugin refused the sample rate or block size"));
            }
            if !ok(component.setActive(1)) {
                return Err(fail("the plugin would not activate"));
            }
            processor.setProcessing(1);
            // The edit controller: the component itself, or a separate class it names.
            let mut controller = component.cast::<IEditController>();
            let mut own_controller = false;
            if controller.is_none() {
                let mut cid: TUID = [0; 16];
                if ok(component.getControllerClassId(&mut cid)) {
                    let bytes: [u8; 16] = std::mem::transmute(cid);
                    if let Some(c) = module.create::<IEditController>(&bytes) {
                        if ok(c.initialize(module.host.as_ptr())) {
                            own_controller = true;
                            // let the two halves find each other, then give the controller the
                            // component's settings
                            if let (Some(a), Some(b)) = (
                                component.cast::<IConnectionPoint>(),
                                c.cast::<IConnectionPoint>(),
                            ) {
                                a.connect(b.as_ptr());
                                b.connect(a.as_ptr());
                            }
                            let stream = ComWrapper::new(MemStream::default());
                            if let Some(p) = stream.to_com_ptr::<IBStream>() {
                                if ok(component.getState(p.as_ptr())) {
                                    let data = stream.take();
                                    let s2 = ComWrapper::new(MemStream::with_data(&data));
                                    if let Some(p2) = s2.to_com_ptr::<IBStream>() {
                                        c.setComponentState(p2.as_ptr());
                                    }
                                }
                            }
                            controller = Some(c);
                        }
                    }
                }
            }
            Ok(Instance {
                controller,
                own_controller,
                pending: vec![],
                view: None,
                frame: None,
                component,
                processor,
                channels,
                max_block,
                in_bufs: vec![vec![0.0; max_block]; channels],
                out_bufs: vec![vec![0.0; max_block]; channels],
                _module: module,
            })
        }
    }

    pub fn latency_samples(&self) -> u32 {
        unsafe { self.processor.getLatencySamples() }
    }

    /// Process in place, in pieces of at most the block size given at creation.
    pub fn process(&mut self, block: &mut [f32]) -> Result<(), HostError> {
        for piece in block.chunks_mut(self.max_block) {
            self.process_piece(piece)?;
        }
        Ok(())
    }

    fn process_piece(&mut self, piece: &mut [f32]) -> Result<(), HostError> {
        let n = piece.len();
        for c in 0..self.channels {
            self.in_bufs[c][..n].copy_from_slice(piece);
        }
        let mut in_ptrs: Vec<*mut f32> = self.in_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let mut out_ptrs: Vec<*mut f32> =
            self.out_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        unsafe {
            let mut inb: AudioBusBuffers = std::mem::zeroed();
            inb.numChannels = self.channels as i32;
            inb.__field0.channelBuffers32 = in_ptrs.as_mut_ptr();
            let mut outb: AudioBusBuffers = std::mem::zeroed();
            outb.numChannels = self.channels as i32;
            outb.__field0.channelBuffers32 = out_ptrs.as_mut_ptr();
            let mut data: ProcessData = std::mem::zeroed();
            data.processMode = ProcessModes_::kRealtime as i32;
            data.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as i32;
            data.numSamples = n as i32;
            data.numInputs = 1;
            data.numOutputs = 1;
            data.inputs = &mut inb;
            data.outputs = &mut outb;
            let changes = if self.pending.is_empty() {
                None
            } else {
                Some(Changes::new(&self.pending))
            };
            if let Some(c) = &changes {
                if let Some(p) = c.to_com_ptr::<IParameterChanges>() {
                    data.inputParameterChanges = p.as_ptr();
                }
            }
            let r = self.processor.process(&mut data);
            self.pending.clear();
            if !ok(r) {
                return Err(HostError::Plugin(format!(
                    "the plugin's process returned {r}"
                )));
            }
        }
        piece.copy_from_slice(&self.out_bufs[0][..n]);
        Ok(())
    }

    /// The parameters the plugin lets a host automate.
    pub fn parameters(&self) -> Vec<ParamDesc> {
        let Some(c) = &self.controller else {
            return vec![];
        };
        let mut out = vec![];
        unsafe {
            for i in 0..c.getParameterCount() {
                let mut info: ParameterInfo = std::mem::zeroed();
                if !ok(c.getParameterInfo(i, &mut info)) {
                    continue;
                }
                let f = info.flags;
                let automatable = f & (ParameterInfo_::ParameterFlags_::kCanAutomate as i32) != 0;
                let read_only = f & (ParameterInfo_::ParameterFlags_::kIsReadOnly as i32) != 0;
                if !automatable || read_only {
                    continue;
                }
                let end = info.title.iter().position(|&c| c == 0).unwrap_or(128);
                out.push(ParamDesc {
                    id: info.id,
                    name: String::from_utf16_lossy(&info.title[..end]),
                    default: info.defaultNormalizedValue,
                    steps: info.stepCount.max(0) as u32,
                });
            }
        }
        out
    }

    pub fn param(&self, id: u32) -> Option<f64> {
        self.controller
            .as_ref()
            .map(|c| unsafe { c.getParamNormalized(id) })
    }

    /// Move a parameter: the controller learns of it now and the processor with the next block.
    pub fn set_param(&mut self, id: u32, value: f64) {
        let value = value.clamp(0.0, 1.0);
        if let Some(c) = &self.controller {
            unsafe { c.setParamNormalized(id, value) };
        }
        self.pending.retain(|(i, _)| *i != id);
        self.pending.push((id, value));
    }

    /// Put the plugin's editor into the native window `parent` (an `HWND`, `NSView` or X11 window
    /// id). Returns its size in pixels.
    pub fn open_editor(&mut self, parent: u64) -> Result<(u32, u32), HostError> {
        let fail = |m: &str| HostError::Plugin(m.to_string());
        self.close_editor();
        let c = self
            .controller
            .as_ref()
            .ok_or_else(|| fail("this plugin has no controller"))?;
        unsafe {
            let view = c
                .createView(c"editor".as_ptr())
                .pipe_nonnull()
                .and_then(|p| ComPtr::from_raw(p))
                .ok_or_else(|| fail("this plugin has no editor"))?;
            let kind: &std::ffi::CStr = if cfg!(target_os = "windows") {
                c"HWND"
            } else if cfg!(target_os = "macos") {
                c"NSView"
            } else {
                c"X11EmbedWindowID"
            };
            if !ok(view.isPlatformTypeSupported(kind.as_ptr())) {
                return Err(fail("the editor does not support this kind of window"));
            }
            if !ok(view.attached(parent as usize as *mut _, kind.as_ptr())) {
                return Err(fail("the editor would not attach to the window"));
            }
            let mut r: ViewRect = std::mem::zeroed();
            let state = FrameState::default();
            let frame = ComWrapper::new(Frame {
                state: state.clone(),
            });
            if let Some(f) = frame.to_com_ptr::<IPlugFrame>() {
                view.setFrame(f.as_ptr());
            }
            view.getSize(&mut r);
            self.frame = Some((frame, state));
            self.view = Some(view);
            Ok((
                (r.right - r.left).max(0) as u32,
                (r.bottom - r.top).max(0) as u32,
            ))
        }
    }

    pub fn close_editor(&mut self) {
        if let Some(v) = self.view.take() {
            unsafe {
                v.removed();
                v.setFrame(std::ptr::null_mut());
            }
        }
        self.frame = None;
    }

    /// A size the editor asked for through its frame since the last call, in pixels. The host
    /// resizes its window to it, then calls [`editor_resized`](Self::editor_resized).
    pub fn take_resize_request(&self) -> Option<(u32, u32)> {
        self.frame.as_ref().and_then(|(_, s)| s.take())
    }

    /// Tell the editor the size its window now has.
    pub fn editor_resized(&self, width: u32, height: u32) {
        if let Some(v) = &self.view {
            let mut r = ViewRect {
                left: 0,
                top: 0,
                right: width as i32,
                bottom: height as i32,
            };
            unsafe { v.onSize(&mut r) };
        }
    }

    /// The plugin's own saved settings.
    pub fn save_state(&self) -> Result<Vec<u8>, HostError> {
        unsafe {
            let stream = ComWrapper::new(MemStream::default());
            let ptr = stream
                .to_com_ptr::<IBStream>()
                .ok_or_else(|| HostError::Plugin("no stream".into()))?;
            if !ok(self.component.getState(ptr.as_ptr())) {
                return Err(HostError::Plugin(
                    "the plugin could not save its state".into(),
                ));
            }
            Ok(stream.take())
        }
    }

    pub fn load_state(&self, state: &[u8]) -> Result<(), HostError> {
        unsafe {
            let stream = ComWrapper::new(MemStream::with_data(state));
            let ptr = stream
                .to_com_ptr::<IBStream>()
                .ok_or_else(|| HostError::Plugin("no stream".into()))?;
            if !ok(self.component.setState(ptr.as_ptr())) {
                return Err(HostError::Plugin(
                    "the plugin rejected the saved state".into(),
                ));
            }
            Ok(())
        }
    }
}

/// One automatable parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDesc {
    pub id: u32,
    pub name: String,
    pub default: f64,
    pub steps: u32,
}

trait NonNull: Sized {
    fn pipe_nonnull(self) -> Option<Self>;
}

impl<T> NonNull for *mut T {
    fn pipe_nonnull(self) -> Option<Self> {
        (!self.is_null()).then_some(self)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.close_editor();
        unsafe {
            if self.own_controller {
                if let Some(c) = &self.controller {
                    c.terminate();
                }
            }
            self.processor.setProcessing(0);
            self.component.setActive(0);
            self.component.terminate();
        }
    }
}
