#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // RTP packets off the network.
    let _ = studio_io::rtp::parse_rtp(data);
});
