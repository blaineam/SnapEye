//! The media source and its single stream.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use studio_vcam::config::VcamFormat;
use studio_vcam::platform::reader::RingReader;
use studio_vcam::platform::windows_layout::ring_path;
use studio_vcam::transform::bgra_to_nv12;
use windows::core::{GUID, HRESULT};
use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, E_UNEXPECTED};
use windows::Win32::Media::KernelStreaming::{IKsControl, IKsControl_Impl, KSIDENTIFIER};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows_core::{implement, ComObject, IUnknown, IUnknownImpl, Interface, Ref};

/// ERROR_SET_NOT_FOUND as an HRESULT: "this property is not supported", which camera clients expect
/// for controls a source does not have.
const SET_NOT_FOUND: HRESULT = HRESULT(0x8007_0492_u32 as i32);
const PINNAME_VIDEO_CAPTURE: GUID = GUID::from_u128(0xfb6c4281_0353_11d1_905f_0000c0cc16ba);

/// The sizes offered, default first. Everything is NV12.
pub const MODES: [(u32, u32, u32); 5] = [
    (1280, 720, 30),
    (1920, 1080, 30),
    (640, 360, 30),
    (1280, 720, 60),
    (1920, 1080, 60),
];

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn nv12_type(w: u32, h: u32, fps: u32) -> windows_core::Result<IMFMediaType> {
    // SAFETY: plain Media Foundation calls on a fresh media type.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE, w * h * 3 / 2)?;
        t.SetUINT32(&MF_MT_AVG_BITRATE, w * h * 12 * fps)?;
        Ok(t)
    }
}

/// What the stream worker needs, shared with the COM object. COM interface pointers here are
/// free-threaded (the event queue and Media Foundation samples are agile), so moving them between
/// threads is sound.
struct Core {
    queue: IMFMediaEventQueue,
    tokens: Mutex<VecDeque<Option<IUnknown>>>,
    running: AtomicBool,
    format: Mutex<VcamFormat>,
    reader: Mutex<RingReader>,
}

// SAFETY: see the type comment; IMFMediaEventQueue is free-threaded.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}

struct Worker(JoinHandle<()>);

#[implement(IMFMediaStream2, IKsControl)]
struct Stream {
    core: Arc<Core>,
    source: IMFMediaSource,
    descriptor: IMFStreamDescriptor,
    worker: Mutex<Option<Worker>>,
}

unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

impl Stream {
    fn start(&self, f: VcamFormat) {
        self.stop();
        *self.core.format.lock().expect("format") = f;
        self.core.running.store(true, Ordering::SeqCst);
        let core = self.core.clone();
        let h = std::thread::spawn(move || run(core));
        *self.worker.lock().expect("worker") = Some(Worker(h));
    }

    fn stop(&self) {
        self.core.running.store(false, Ordering::SeqCst);
        if let Some(Worker(h)) = self.worker.lock().expect("worker").take() {
            let _ = h.join();
        }
    }
}

fn run(core: Arc<Core>) {
    let t0 = Instant::now();
    let mut next = t0;
    while core.running.load(Ordering::SeqCst) {
        let f = *core.format.lock().expect("format");
        next += Duration::from_micros(f.interval_us());
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_millis(250) {
            next = now;
        }
        let token = core.tokens.lock().expect("tokens").pop_front();
        let Some(token) = token else { continue };
        let bgra = core.reader.lock().expect("reader").frame(f, Instant::now());
        let nv12 = bgra_to_nv12(&bgra, f.width as usize, f.height as usize);
        let at = (Instant::now() - t0).as_nanos() as i64 / 100;
        // SAFETY: building a sample from memory we own and queueing it.
        let r = unsafe {
            make_sample(
                &nv12,
                at,
                10_000_000 / i64::from(f.fps.max(1)),
                token.as_ref(),
            )
        };
        if let Ok(s) = r {
            // SAFETY: queue is valid for the life of core.
            unsafe {
                let u: IUnknown = s.into();
                let _ = core.queue.QueueEventParamUnk(
                    MEMediaSample.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    &u,
                );
            }
        }
    }
}

unsafe fn make_sample(
    data: &[u8],
    at: i64,
    dur: i64,
    token: Option<&IUnknown>,
) -> windows_core::Result<IMFSample> {
    // SAFETY: the buffer is locked for the copy and unlocked after.
    unsafe {
        let buf = MFCreateMemoryBuffer(data.len() as u32)?;
        let mut p = std::ptr::null_mut();
        buf.Lock(&mut p, None, None)?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        buf.Unlock()?;
        buf.SetCurrentLength(data.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&buf)?;
        s.SetSampleTime(at)?;
        s.SetSampleDuration(dur)?;
        if let Some(t) = token {
            s.SetUnknown(&MFSampleExtension_Token, t)?;
        }
        Ok(s)
    }
}

impl IMFMediaEventGenerator_Impl for Stream_Impl {
    fn GetEvent(
        &self,
        flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    ) -> windows_core::Result<IMFMediaEvent> {
        // SAFETY: forwarding to the queue.
        unsafe { self.core.queue.GetEvent(flags.0) }
    }
    fn BeginGetEvent(
        &self,
        cb: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.core.queue.BeginGetEvent(cb.ok()?, state.as_ref()) }
    }
    fn EndGetEvent(&self, res: Ref<IMFAsyncResult>) -> windows_core::Result<IMFMediaEvent> {
        // SAFETY: as above.
        unsafe { self.core.queue.EndGetEvent(res.ok()?) }
    }
    fn QueueEvent(
        &self,
        met: u32,
        ext: *const GUID,
        hr: HRESULT,
        val: *const PROPVARIANT,
    ) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.core.queue.QueueEventParamVar(met, ext, hr, val) }
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> windows_core::Result<IMFMediaSource> {
        Ok(self.source.clone())
    }
    fn GetStreamDescriptor(&self) -> windows_core::Result<IMFStreamDescriptor> {
        Ok(self.descriptor.clone())
    }
    fn RequestSample(&self, token: Ref<IUnknown>) -> windows_core::Result<()> {
        if !self.core.running.load(Ordering::SeqCst) {
            return Err(MF_E_SHUTDOWN.into());
        }
        let mut q = self.core.tokens.lock().expect("tokens");
        if q.len() > 8 {
            q.pop_front(); // a client that never returns samples must not grow this without bound
        }
        q.push_back(token.as_ref().cloned());
        Ok(())
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, _value: MF_STREAM_STATE) -> windows_core::Result<()> {
        Ok(())
    }
    fn GetStreamState(&self) -> windows_core::Result<MF_STREAM_STATE> {
        Ok(if self.core.running.load(Ordering::SeqCst) {
            MF_STREAM_STATE_RUNNING
        } else {
            MF_STREAM_STATE_STOPPED
        })
    }
}

impl IKsControl_Impl for Stream_Impl {
    fn KsProperty(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
    fn KsMethod(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
    fn KsEvent(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
}

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl)]
struct Source {
    queue: IMFMediaEventQueue,
    attrs: IMFAttributes,
    pd: IMFPresentationDescriptor,
    stream: Mutex<Option<ComObject<Stream>>>,
    started: AtomicBool,
    shut: AtomicBool,
}

unsafe impl Send for Source {}
unsafe impl Sync for Source {}

pub fn new_source() -> windows_core::Result<IMFMediaSourceEx> {
    // SAFETY: Media Foundation object construction.
    unsafe {
        let queue = MFCreateEventQueue()?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 2)?;
        let attrs = attrs.ok_or(E_UNEXPECTED)?;

        let types: Vec<Option<IMFMediaType>> = MODES
            .iter()
            .map(|&(w, h, f)| nv12_type(w, h, f).map(Some))
            .collect::<windows_core::Result<_>>()?;
        let sd = MFCreateStreamDescriptor(0, &types)?;
        sd.GetMediaTypeHandler()?
            .SetCurrentMediaType(types[0].as_ref().ok_or(E_UNEXPECTED)?)?;
        sd.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, 0)?;
        sd.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        sd.SetUINT32(
            &MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES,
            MFFrameSourceTypes_Color.0 as u32,
        )?;
        let pd = MFCreatePresentationDescriptor(Some(&[Some(sd.clone())]))?;
        pd.SelectStream(0)?;

        let pdata = std::env::var_os("ProgramData")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
        let reader = RingReader::new(ring_path(&pdata, "camera"), Instant::now());

        let obj = ComObject::new(Source {
            queue: queue.clone(),
            attrs,
            pd,
            stream: Mutex::new(None),
            started: AtomicBool::new(false),
            shut: AtomicBool::new(false),
        });
        let src: IMFMediaSource = obj.to_interface::<IMFMediaSourceEx>().cast()?;
        let core = Arc::new(Core {
            queue: MFCreateEventQueue()?,
            tokens: Mutex::new(VecDeque::new()),
            running: AtomicBool::new(false),
            format: Mutex::new(VcamFormat::DEFAULT),
            reader: Mutex::new(reader),
        });
        let stream = ComObject::new(Stream {
            core,
            source: src,
            descriptor: sd,
            worker: Mutex::new(None),
        });
        *obj.stream.lock().expect("stream") = Some(stream);
        Ok(obj.to_interface())
    }
}

impl IMFMediaEventGenerator_Impl for Source_Impl {
    fn GetEvent(
        &self,
        flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS,
    ) -> windows_core::Result<IMFMediaEvent> {
        // SAFETY: forwarding to the queue.
        unsafe { self.queue.GetEvent(flags.0) }
    }
    fn BeginGetEvent(
        &self,
        cb: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.queue.BeginGetEvent(cb.ok()?, state.as_ref()) }
    }
    fn EndGetEvent(&self, res: Ref<IMFAsyncResult>) -> windows_core::Result<IMFMediaEvent> {
        // SAFETY: as above.
        unsafe { self.queue.EndGetEvent(res.ok()?) }
    }
    fn QueueEvent(
        &self,
        met: u32,
        ext: *const GUID,
        hr: HRESULT,
        val: *const PROPVARIANT,
    ) -> windows_core::Result<()> {
        // SAFETY: as above.
        unsafe { self.queue.QueueEventParamVar(met, ext, hr, val) }
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> windows_core::Result<u32> {
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }
    fn CreatePresentationDescriptor(&self) -> windows_core::Result<IMFPresentationDescriptor> {
        // SAFETY: cloning a valid descriptor.
        unsafe { self.pd.Clone() }
    }
    fn Start(
        &self,
        pd: Ref<IMFPresentationDescriptor>,
        _fmt: *const GUID,
        pos: *const PROPVARIANT,
    ) -> windows_core::Result<()> {
        if self.shut.load(Ordering::SeqCst) {
            return Err(MF_E_SHUTDOWN.into());
        }
        let pd = pd.ok()?;
        // SAFETY: reading the chosen type from descriptors we created.
        unsafe {
            let (mut sel, mut sd) = (windows_core::BOOL(0), None);
            pd.GetStreamDescriptorByIndex(0, &mut sel, &mut sd)?;
            let sd = sd.ok_or(E_UNEXPECTED)?;
            let t = sd.GetMediaTypeHandler()?.GetCurrentMediaType()?;
            let size = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let rate = t.GetUINT64(&MF_MT_FRAME_RATE)?;
            let f = VcamFormat {
                width: (size >> 32) as u32,
                height: size as u32,
                fps: ((rate >> 32) as u32).max(1),
            }
            .clamped();
            let stream = self.stream.lock().expect("stream");
            let stream = stream.as_ref().ok_or(E_UNEXPECTED)?;
            let si: IUnknown = stream.to_interface::<IMFMediaStream2>().into();
            let first = !self.started.swap(true, Ordering::SeqCst);
            let ev = if first { MENewStream } else { MEUpdatedStream };
            self.queue
                .QueueEventParamUnk(ev.0 as u32, &GUID::zeroed(), HRESULT(0), &si)?;
            stream.start(f);
            stream.core.queue.QueueEventParamVar(
                MEStreamStarted.0 as u32,
                &GUID::zeroed(),
                HRESULT(0),
                std::ptr::null(),
            )?;
            self.queue.QueueEventParamVar(
                MESourceStarted.0 as u32,
                &GUID::zeroed(),
                HRESULT(0),
                pos,
            )?;
        }
        Ok(())
    }
    fn Stop(&self) -> windows_core::Result<()> {
        if let Some(s) = self.stream.lock().expect("stream").as_ref() {
            s.stop();
            // SAFETY: queueing a status event.
            unsafe {
                let _ = s.core.queue.QueueEventParamVar(
                    MEStreamStopped.0 as u32,
                    &GUID::zeroed(),
                    HRESULT(0),
                    std::ptr::null(),
                );
            }
        }
        // SAFETY: as above.
        unsafe {
            self.queue.QueueEventParamVar(
                MESourceStopped.0 as u32,
                &GUID::zeroed(),
                HRESULT(0),
                std::ptr::null(),
            )
        }
    }
    fn Pause(&self) -> windows_core::Result<()> {
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }
    fn Shutdown(&self) -> windows_core::Result<()> {
        self.shut.store(true, Ordering::SeqCst);
        if let Some(s) = self.stream.lock().expect("stream").take() {
            s.stop();
            // SAFETY: shutting down the queue ends event delivery.
            unsafe {
                let _ = s.core.queue.Shutdown();
            }
        }
        // SAFETY: as above.
        unsafe { self.queue.Shutdown() }
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> windows_core::Result<IMFAttributes> {
        Ok(self.attrs.clone())
    }
    fn GetStreamAttributes(&self, id: u32) -> windows_core::Result<IMFAttributes> {
        if id != 0 {
            return Err(E_NOINTERFACE.into());
        }
        let stream = self.stream.lock().expect("stream");
        let s = stream.as_ref().ok_or(E_UNEXPECTED)?;
        s.descriptor.cast()
    }
    fn SetD3DManager(&self, _: Ref<IUnknown>) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(
        &self,
        _service: *const GUID,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> windows_core::Result<()> {
        // SAFETY: COM contract for riid/out.
        unsafe {
            if *riid == IKsControl::IID {
                let me: IUnknown = self.to_interface();
                return me.query(riid, out).ok();
            }
        }
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IKsControl_Impl for Source_Impl {
    fn KsProperty(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
    fn KsMethod(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
    fn KsEvent(
        &self,
        _: *const KSIDENTIFIER,
        _: u32,
        _: *mut c_void,
        _: u32,
        _: *mut u32,
    ) -> windows_core::Result<()> {
        Err(SET_NOT_FOUND.into())
    }
}
