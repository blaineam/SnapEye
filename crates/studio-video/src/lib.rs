//! SnapEye Studio's video engine: a GPU compositor (wgpu: Metal, Vulkan and Direct3D 12 from one
//! shader) with layers, crops, keys and transitions, the program delay buffer, sources, and
//! ISO and program recording with the re-render path.
//!
//! Everything that can run without a camera or a window is tested on a software adapter in CI.

pub mod bug;
pub mod callbacks;
pub mod caption;
pub mod capture_source;
pub mod chroma;
pub mod clip;
#[cfg(not(windows))]
pub mod clip_gst;
#[cfg(windows)]
pub mod clip_win;
pub mod colorstage;
pub mod compositor;
pub mod delay;
pub mod designrender;
pub mod engine;
pub mod fonts;
pub mod format;
pub mod frame;
pub mod gpu;
pub mod gst_guard;
pub mod gstcamera;
pub mod gstmedia;
pub mod guides;
pub mod h264live;
pub mod htmltitle;
pub mod keyer;
pub mod neural;
pub mod outputs;
pub mod overlay;
pub mod pause;
pub mod perf;
pub mod program;
pub mod qos;
pub mod record;
pub mod rerender;
pub mod rerender_audio;
pub mod rerender_job;
pub mod rerender_media;
pub mod sources;
pub mod stinger;
pub mod thumbs;
pub mod titleraster;
pub mod visualizer;
pub mod writer_thread;

pub use compositor::{pick_key_color, ChromaKey, Compositor, GpuImage, SceneFx};
pub use frame::Frame;
pub use gpu::{gpu_for_tests, gpu_required_for_tests, Gpu, GpuError, Prefer};

#[cfg(windows)]
pub mod win;

/// MP4 files for ISO and program recording with the platform's own encoder: Media Foundation on
/// Windows, GStreamer (VideoToolbox, VA-API, NVENC, x264, OpenH264) elsewhere. `None` when the
/// machine has no usable H.264 encoder, in which case recording is refused with a reason.
pub fn default_sinks(hardware: bool) -> Option<Box<dyn record::SinkFactory>> {
    #[cfg(windows)]
    {
        Some(Box::new(win::Mp4Sinks { hardware }))
    }
    #[cfg(not(windows))]
    {
        // The host app's own writer (VideoToolbox through Swift on iOS and macOS) comes first.
        if let Some(cb) = callbacks::sink_callbacks() {
            let _ = hardware;
            return Some(Box::new(callbacks::CallbackSinks(cb)));
        }
        gstmedia::GstSinks::new(hardware).map(|s| Box::new(s) as Box<dyn record::SinkFactory>)
    }
}

/// The platform's cameras and capture cards: Media Foundation on Windows, GStreamer (V4L2 on Linux,
/// AVFoundation on macOS) elsewhere. On Linux and macOS this needs GStreamer installed; without it
/// only the device list is empty and opening any camera says why.
pub fn default_cameras() -> Box<dyn sources::CameraProvider> {
    #[cfg(windows)]
    {
        Box::new(win::WinCameras)
    }
    #[cfg(not(windows))]
    {
        Box::new(gstcamera::GstCameras)
    }
}

/// Opens one ISO or program MP4 of a recording as a re-render input.
pub fn open_iso(
    path: &std::path::Path,
    width: u32,
    height: u32,
    fps: studio_core::time::Fps,
) -> Result<Box<dyn rerender::IsoReader>, sources::SourceError> {
    #[cfg(windows)]
    {
        let _ = (width, height, fps);
        win::Mp4Iso::open(path).map(|r| Box::new(r) as Box<dyn rerender::IsoReader>)
    }
    #[cfg(not(windows))]
    {
        if let Some(cb) = callbacks::reader_callbacks() {
            let _ = (width, height, fps);
            return callbacks::CallbackIso::open(cb, path)
                .map(|r| Box::new(r) as Box<dyn rerender::IsoReader>);
        }
        gstmedia::GstIso::open(path, width, height, fps)
            .map(|r| Box::new(r) as Box<dyn rerender::IsoReader>)
    }
}

/// Do the slow looking-around for recording now (which encoders work, whether AAC is available),
/// on a background thread, so the first Record press is quick. Call when Studio opens or Record is
/// armed. Harmless to call more than once.
pub fn prewarm_recording() {
    #[cfg(not(windows))]
    {
        // With the app's own writer (VideoToolbox) there is nothing to look for.
        if callbacks::sink_callbacks().is_none() {
            let _ = gstmedia::prewarm();
        }
    }
}
