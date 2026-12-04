#![allow(dead_code)]
//! Locates (building if need be) the test plugin binary.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Class ids depend on the platform's byte order for the 16-byte id, so look them up by name.
fn class_id(name: &str) -> String {
    let m = studio_vst3::Module::load(&plugin_binary()).unwrap();
    m.classes().into_iter().find(|c| c.name == name).unwrap().id
}
pub fn gain() -> String {
    class_id("Studio Test Gain")
}
pub fn tone() -> String {
    class_id("Studio Test Tone")
}
pub fn hang() -> String {
    class_id("Studio Test Hanger")
}
pub fn crash() -> String {
    class_id("Studio Test Crasher")
}

pub fn plugin_binary() -> PathBuf {
    static P: OnceLock<PathBuf> = OnceLock::new();
    P.get_or_init(build_plugin).clone()
}

/// Build the test plugin (a no-op if it is up to date) and ask cargo where it put the library.
fn build_plugin() -> PathBuf {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()));
    c.args([
        "build",
        "--locked",
        "-p",
        "studio-vst3-testplugin",
        "--message-format=json",
    ]);
    if !cfg!(debug_assertions) {
        c.arg("--release");
    }
    let out = c.output().expect("running cargo");
    assert!(out.status.success(), "building the test plugin");
    let ext = if cfg!(windows) {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if !line.contains("compiler-artifact") || !line.contains("studio-vst3-testplugin") {
            continue;
        }
        let Some(i) = line.find("\"filenames\":[") else {
            continue;
        };
        let rest = &line[i + 13..];
        let list = &rest[..rest.find(']').unwrap()];
        for f in list.split(',') {
            let f = f.trim().trim_matches('"').replace("\\\\", "\\");
            if f.ends_with(ext) {
                return PathBuf::from(f);
            }
        }
    }
    panic!("cargo did not report the test plugin's library");
}

pub fn state(a: f32, b: u32) -> Vec<u8> {
    let mut v = a.to_le_bytes().to_vec();
    v.extend(b.to_le_bytes());
    v
}
