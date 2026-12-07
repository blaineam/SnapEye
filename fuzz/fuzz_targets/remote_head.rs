#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The head of a request to the phone remote comes from anyone on the network: refused or read, never a panic.
    let _ = snapeye_remote::parse_head(data);
});
