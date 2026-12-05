#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The phone-source code arrives from a scanned QR code or a pasted string: any text must be refused or decoded, never panic.
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = studio_io::phone_code::decode(s);
        let _ = studio_io::phone_code::decode_with_name(s);
        let _ = snapeye_remote::valid_code(s);
    }
});
