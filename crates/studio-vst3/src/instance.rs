//! One plugin running in this process, processing one mono channel.

use std::sync::Arc;

use vst3::{ComPtr, ComWrapper, Steinberg::Vst::*, Steinberg::*};

use crate::module::{HostError, Module};
use crate::stream::MemStream;

pub struct Instance {
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    /// 1 if the plugin took a mono bus, 2 if it insisted on stereo (we feed both sides).
    channels: usize,
    max_block: usize,
    in_bufs: Vec<Vec<f32>>,
    out_bufs: Vec<Vec<f32>>,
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
            Ok(Instance {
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
            let r = self.processor.process(&mut data);
            if !ok(r) {
                return Err(HostError::Plugin(format!(
                    "the plugin's process returned {r}"
                )));
            }
        }
        piece.copy_from_slice(&self.out_bufs[0][..n]);
        Ok(())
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

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            self.processor.setProcessing(0);
            self.component.setActive(0);
            self.component.terminate();
        }
    }
}
