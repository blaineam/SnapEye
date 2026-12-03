//! Builds the fake NDI runtime once per test binary.
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

pub fn fake_ndi() -> &'static PathBuf {
    static P: OnceLock<PathBuf> = OnceLock::new();
    P.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("studio-io-fake-ndi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) {
            "fake_ndi.dll"
        } else if cfg!(target_os = "macos") {
            "libfake_ndi.dylib"
        } else {
            "libfake_ndi.so"
        };
        let out = dir.join(name);
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_ndi/lib.rs");
        let st = Command::new(rustc)
            .args(["--edition", "2021", "--crate-type", "cdylib", "-O", "-o"])
            .arg(&out)
            .arg(src)
            .status()
            .expect("rustc runs");
        assert!(st.success(), "building the fake NDI runtime failed");
        out
    })
}
