#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // RTSP session descriptions and the H.264 parameter sets they carry.
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = studio_io::rtsp::parse_sdp(s);
        let _ = studio_io::rtp::parse_sprop(s);
    }
    let _ = studio_io::avc::parse_avc_config(data);
    let _ = studio_io::avc::parse_aac_config(data);
});
