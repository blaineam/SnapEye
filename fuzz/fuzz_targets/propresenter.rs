#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // A dropped ProPresenter file (XML, protobuf or a zip of both) is untrusted input.
    let opts = studio_import_propresenter::ImportOptions::default();
    for name in ["a.pro", "a.pro6", "a.proplaylist", "a.zip", "a.probundle"] {
        let _ = studio_import_propresenter::import_bytes(name, data, &opts);
    }
});
