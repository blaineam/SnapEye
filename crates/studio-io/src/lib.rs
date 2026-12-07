//! Studio's network and device I/O.
//!
//! - [`ndi`]: NDI input and output through the NDI runtime, loaded at run time (never linked or
//!   bundled; see the licensing note in `design/STUDIO.md`).
//! - [`rtmp`], [`amf`], [`avc`]: publishing to RTMP(S) endpoints.
//! - [`rtmp_server`]: a test ingest that records what a publisher sent.
pub mod amf;
pub mod avc;
pub mod broadcast;
pub mod callback_encoder;
pub mod camera;
pub mod camera_source;
pub mod cameras;
pub mod caption;
pub mod caption_post;
pub mod chat;
pub mod discovery;
pub mod encode;
pub mod flv;
pub mod http;
pub mod jpeg_tables;
pub mod midi;
pub mod mp4;
pub mod ndi;
pub mod onvif;
#[doc(hidden)]
pub mod onvif_server;
pub mod phone_code;
pub mod phone_decode;
#[cfg(feature = "webrtc-stack")]
pub mod phone_source;
pub mod presets;
pub mod qr;
pub mod remote_identity;
#[cfg(feature = "webrtc-stack")]
pub mod rtcio;
pub mod rtmp;
#[doc(hidden)]
pub mod rtmp_server;
pub mod rtp;
pub mod rtsp;
#[doc(hidden)]
pub mod rtsp_server;
pub mod secrets;
pub mod slides;
pub mod soap;
#[cfg(feature = "srt")]
pub mod srt;
pub mod stream;
pub mod streamdeck;
pub mod surface;
pub mod tls;
pub mod ts;
#[cfg(windows)]
pub mod win_encode;
