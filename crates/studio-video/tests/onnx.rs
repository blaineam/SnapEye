//! The ONNX Runtime path with a tiny hand-built model, so the whole route (load the runtime,
//! load the model, run, read the matte, key the picture) is exercised without a real network.
//! Needs the `onnx` feature and ONNX Runtime's library (`ORT_DYLIB_PATH`); without them the test
//! skips, unless `STUDIO_REQUIRE_ORT=1` (the `studio-onnx` CI job), when it fails instead.
#![cfg(feature = "onnx")]

use studio_video::keyer::Keyer;
use studio_video::neural::OnnxMatter;
use studio_video::Frame;

fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}
fn field(num: u32, wire: u32, body: &[u8], out: &mut Vec<u8>) {
    varint(u64::from(num << 3 | wire), out);
    if wire == 2 {
        varint(body.len() as u64, out);
    }
    out.extend_from_slice(body);
}
fn string(num: u32, s: &str, out: &mut Vec<u8>) {
    field(num, 2, s.as_bytes(), out);
}
fn int(num: u32, n: u64, out: &mut Vec<u8>) {
    varint(u64::from(num << 3), out);
    varint(n, out);
}

fn value_info(name: &str, dims: &[Result<u64, &str>]) -> Vec<u8> {
    let mut shape = Vec::new();
    for d in dims {
        let mut dim = Vec::new();
        match d {
            Ok(n) => int(1, *n, &mut dim),
            Err(p) => string(2, p, &mut dim),
        }
        field(1, 2, &dim, &mut shape);
    }
    let mut tensor = Vec::new();
    int(1, 1, &mut tensor); // float
    field(2, 2, &shape, &mut tensor);
    let mut ty = Vec::new();
    field(1, 2, &tensor, &mut ty);
    let mut vi = Vec::new();
    string(1, name, &mut vi);
    field(2, 2, &ty, &mut vi);
    vi
}

fn node(op: &str, input: &str, output: &str, attrs: &[Vec<u8>]) -> Vec<u8> {
    let mut n = Vec::new();
    string(1, input, &mut n);
    string(2, output, &mut n);
    string(4, op, &mut n);
    for a in attrs {
        field(5, 2, a, &mut n);
    }
    n
}

/// output = Sigmoid(ReduceMean(input over channels)): white gives 0.731, black 0.269.
fn model_bytes() -> Vec<u8> {
    let mut axes = Vec::new();
    string(1, "axes", &mut axes);
    int(8, 1, &mut axes); // ints: [1]
    int(20, 7, &mut axes); // type INTS
    let mut keep = Vec::new();
    string(1, "keepdims", &mut keep);
    int(3, 1, &mut keep);
    int(20, 2, &mut keep); // type INT
    let mut graph = Vec::new();
    field(
        1,
        2,
        &node("ReduceMean", "input", "mean", &[axes, keep]),
        &mut graph,
    );
    field(1, 2, &node("Sigmoid", "mean", "output", &[]), &mut graph);
    string(2, "tiny_matte", &mut graph);
    field(
        11,
        2,
        &value_info("input", &[Ok(1), Ok(3), Err("h"), Err("w")]),
        &mut graph,
    );
    field(
        12,
        2,
        &value_info("output", &[Ok(1), Ok(1), Err("h"), Err("w")]),
        &mut graph,
    );
    let mut opset = Vec::new();
    int(2, 13, &mut opset);
    let mut model = Vec::new();
    int(1, 8, &mut model); // ir_version
    field(8, 2, &opset, &mut model);
    field(7, 2, &graph, &mut model);
    model
}

#[test]
fn a_model_runs_through_onnx_runtime_and_keys_a_picture() {
    if std::env::var_os("ORT_DYLIB_PATH").is_none() {
        assert!(
            std::env::var("STUDIO_REQUIRE_ORT").is_err(),
            "STUDIO_REQUIRE_ORT=1 but ORT_DYLIB_PATH is not set"
        );
        eprintln!("skipping: no ONNX Runtime library");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tiny.onnx");
    std::fs::write(&path, model_bytes()).unwrap();
    let mut m = OnnxMatter::load(&path, None, 64).unwrap();
    let white = m
        .key(&Frame::solid(100, 60, [255, 255, 255, 255], 7))
        .unwrap();
    let black = m.key(&Frame::solid(100, 60, [0, 0, 0, 255], 8)).unwrap();
    let (w, b) = (white.pixel(50, 30)[3], black.pixel(50, 30)[3]);
    assert!(w.abs_diff(186) <= 2, "sigmoid(1) is 0.731: got {w}");
    assert!(b.abs_diff(69) <= 2, "sigmoid(-1) is 0.269: got {b}");
    assert_eq!(white.pixel(0, 0)[..3], [255, 255, 255], "colours are kept");
    assert_eq!(white.pts, 7);
    // Running again gives the same answer.
    assert_eq!(
        m.key(&Frame::solid(100, 60, [255, 255, 255, 255], 7))
            .unwrap(),
        white
    );
}

#[test]
fn a_missing_model_or_runtime_is_a_plain_error() {
    if std::env::var_os("ORT_DYLIB_PATH").is_none() {
        assert!(OnnxMatter::load(std::path::Path::new("nope.onnx"), None, 64).is_err());
    }
    assert!(OnnxMatter::load(
        std::path::Path::new("nope.onnx"),
        Some(std::path::Path::new("no-such-lib")),
        64
    )
    .is_err());
}
