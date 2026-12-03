//! Parameter changes handed to a plugin with a block of audio: the host side of `IParameterChanges`
//! and `IParamValueQueue`. Each change is one point at offset 0 of the block it is sent with; the
//! engine cuts blocks at the sample where a recorded move must land, so the offset stays 0.

use vst3::{Class, ComPtr, ComWrapper, Steinberg::Vst::*, Steinberg::*};

struct Queue {
    id: u32,
    value: f64,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> u32 {
        self.id
    }
    unsafe fn getPointCount(&self) -> i32 {
        1
    }
    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut f64) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        *offset = 0;
        *value = self.value;
        kResultOk
    }
    unsafe fn addPoint(&self, _o: i32, _v: f64, _i: *mut i32) -> tresult {
        kResultFalse // plugins do not write into input changes
    }
}

pub struct Changes {
    queues: Vec<ComPtr<IParamValueQueue>>,
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl Changes {
    pub fn new(changes: &[(u32, f64)]) -> ComWrapper<Changes> {
        ComWrapper::new(Changes {
            queues: changes
                .iter()
                .filter_map(|&(id, value)| {
                    ComWrapper::new(Queue { id, value }).to_com_ptr::<IParamValueQueue>()
                })
                .collect(),
        })
    }
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        self.queues.len() as i32
    }
    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        self.queues
            .get(index as usize)
            .map_or(std::ptr::null_mut(), |q| q.as_ptr())
    }
    unsafe fn addParameterData(&self, _id: *const u32, _index: *mut i32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

/// The host's `IPlugFrame`: a plug-in editor asks for a new size through it, and the host picks the
/// request up with [`take_request`](FrameState::take) and resizes its window.
#[derive(Default, Clone)]
pub struct FrameState(pub std::sync::Arc<std::sync::Mutex<Option<(u32, u32)>>>);

impl FrameState {
    pub fn take(&self) -> Option<(u32, u32)> {
        self.0.lock().ok()?.take()
    }
}

pub struct Frame {
    pub state: FrameState,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, _view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        let r = &*size;
        if let Ok(mut g) = self.state.0.lock() {
            *g = Some((
                (r.right - r.left).max(0) as u32,
                (r.bottom - r.top).max(0) as u32,
            ));
        }
        kResultOk
    }
}
