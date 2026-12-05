#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // RTMP command messages from an untrusted peer.
    let _ = studio_io::amf::decode(data);
});
