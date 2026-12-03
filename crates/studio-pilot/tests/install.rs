//! The speech engine installer against a local server serving small fake archives (no real
//! download here; the real URLs and checksums are exercised by `official_install` when
//! `STUDIO_NET_INSTALL=1`, in the audio CI job).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use studio_core::ui::dispatch;
use studio_pilot::host::PilotHost;
use studio_pilot::installer::{installed, Artifact, Phase, Plan};
use studio_pilot::surface::PilotSurface;

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(vec![]);
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        for (name, data) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// Serves `/lib.zip` and `/model.zip` on localhost until dropped.
struct Server {
    port: u16,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn serve(lib: Vec<u8>, model: Vec<u8>) -> Server {
    let srv = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = srv.server_addr().to_ip().unwrap().port();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        while !flag.load(std::sync::atomic::Ordering::SeqCst) {
            if let Ok(Some(rq)) = srv.recv_timeout(Duration::from_millis(50)) {
                let body = match rq.url() {
                    "/lib.zip" => lib.clone(),
                    "/model.zip" => model.clone(),
                    _ => {
                        let _ = rq.respond(tiny_http::Response::empty(404));
                        continue;
                    }
                };
                let _ = rq.respond(tiny_http::Response::from_data(body));
            }
        }
    });
    Server { port, stop }
}

fn good_lib() -> Vec<u8> {
    zip_of(&[
        ("vosk-fake/libvosk.so", b"not a real library"),
        ("vosk-fake/libother.so", b"x"),
    ])
}

fn good_model() -> Vec<u8> {
    zip_of(&[
        ("vosk-model-small-en-us-0.15/am/final.mdl", b"model"),
        ("vosk-model-small-en-us-0.15/conf/model.conf", b"conf"),
    ])
}

fn plan(port: u16, lib_sha: &str, model_sha: &str) -> Plan {
    let art = |label: &str, path: &str, sha: &str, dest: &str, flatten: bool| Artifact {
        label: label.into(),
        url: format!("http://127.0.0.1:{port}/{path}"),
        sha256: sha.into(),
        size: 100,
        dest: dest.into(),
        flatten,
    };
    Plan {
        artifacts: vec![
            art("Speech engine", "lib.zip", lib_sha, "vosk", true),
            art("English model", "model.zip", model_sha, "model", false),
        ],
        lib_file: "libvosk.so".into(),
        model_dir: "vosk-model-small-en-us-0.15".into(),
        allow_http: true,
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("studio-pilot-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn item(r: &Value) -> Value {
    r["state"]["items"][0].clone()
}

fn wait_done(s: &mut PilotSurface) -> Value {
    let t = Instant::now();
    loop {
        let r = dispatch(s, 0, &json!({"op":"state"}));
        let phase = item(&r)["install"]["phase"].as_str().unwrap().to_string();
        if phase == "ready" || phase == "failed" {
            return item(&r);
        }
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "install took too long: {r}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn installs_through_the_protocol_with_progress_and_unpacks_where_expected() {
    let (lib, model) = (good_lib(), good_model());
    let srv = serve(lib.clone(), model.clone());
    let dir = tmp("ok");
    let mut h = PilotHost::default();
    let p = plan(srv.port, &sha(&lib), &sha(&model));
    h.set_install(p.clone(), dir.clone());
    assert!(!h.has_model());
    let host = Arc::new(Mutex::new(h));
    let mut s = PilotSurface(host.clone());
    let r = dispatch(&mut s, 0, &json!({"op":"state"}));
    assert_eq!(item(&r)["canInstall"], true);
    assert_eq!(item(&r)["hasModel"], false);
    let r = dispatch(&mut s, 0, &json!({"op":"press","id":"follow_install"}));
    assert_eq!(r["ok"], true, "{r}");
    let done = wait_done(&mut s);
    assert_eq!(done["install"]["phase"], "ready", "{done}");
    let (l, m) = installed(&dir, &p).expect("installed on disk");
    assert!(l.ends_with("vosk/libvosk.so"), "the library is flat: {l:?}");
    assert!(
        m.join("am/final.mdl").is_file(),
        "the model keeps its layout"
    );
    assert!(dir.join("vosk/libother.so").is_file());
    assert!(!dir.join("vosk.part").exists() && !dir.join("model.part").exists());
    // The next tick notices the engine is there.
    host.lock().unwrap().tick(1_000_000);
    assert_eq!(
        item(&dispatch(&mut s, 0, &json!({"op":"state"})))["hasModel"],
        true
    );
    // Installing again says it is already done.
    let r = dispatch(&mut s, 0, &json!({"op":"press","id":"follow_install"}));
    assert_eq!(r["ok"], false);
}

#[test]
fn a_checksum_mismatch_installs_nothing() {
    let (lib, model) = (good_lib(), good_model());
    let srv = serve(lib.clone(), model);
    let dir = tmp("bad");
    let mut h = PilotHost::default();
    // The pinned sum is for different bytes than the server sends.
    h.set_install(
        plan(srv.port, &sha(&lib), &sha(b"something else")),
        dir.clone(),
    );
    let mut s = PilotSurface(Arc::new(Mutex::new(h)));
    dispatch(&mut s, 0, &json!({"op":"press","id":"follow_install"}));
    let done = wait_done(&mut s);
    assert_eq!(done["install"]["phase"], "failed");
    let why = done["install"]["error"].as_str().unwrap();
    assert!(why.contains("checksum"), "{why}");
    assert!(!dir.join("model").exists(), "no model folder");
    assert!(
        !dir.join("model.part").exists(),
        "the bad download is deleted"
    );
    assert_eq!(done["hasModel"], false);
}

#[test]
fn an_archive_that_escapes_its_folder_is_refused() {
    let evil = zip_of(&[("../escaped.txt", b"x")]);
    let model = good_model();
    let srv = serve(evil.clone(), model.clone());
    let dir = tmp("evil");
    let mut h = PilotHost::default();
    h.set_install(plan(srv.port, &sha(&evil), &sha(&model)), dir.clone());
    let mut s = PilotSurface(Arc::new(Mutex::new(h)));
    dispatch(&mut s, 0, &json!({"op":"press","id":"follow_install"}));
    let done = wait_done(&mut s);
    assert_eq!(done["install"]["phase"], "failed", "{done}");
    assert!(!dir.parent().unwrap().join("escaped.txt").exists());
}

#[test]
fn plain_http_is_refused_unless_a_test_allows_it() {
    let dir = tmp("http");
    let mut p = plan(1, "00", "00");
    p.allow_http = false;
    let mut h = PilotHost::default();
    h.set_install(p, dir);
    let mut s = PilotSurface(Arc::new(Mutex::new(h)));
    dispatch(&mut s, 0, &json!({"op":"press","id":"follow_install"}));
    let done = wait_done(&mut s);
    assert!(done["install"]["error"].as_str().unwrap().contains("https"));
}

#[test]
fn an_engine_already_on_disk_is_used_without_downloading() {
    let (lib, model) = (good_lib(), good_model());
    let srv = serve(lib.clone(), model.clone());
    let dir = tmp("have");
    let p = plan(srv.port, &sha(&lib), &sha(&model));
    // Install once, then a fresh host over the same folder finds it.
    let mut h = PilotHost::default();
    h.set_install(p.clone(), dir.clone());
    h.start_install().unwrap();
    let t = Instant::now();
    while h.installer.status().phase != Phase::Ready {
        assert!(t.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut again = PilotHost::default();
    again.set_install(p, dir);
    assert!(again.has_model());
    assert!(again.start_install().is_err());
}

#[test]
fn arming_without_an_engine_points_at_the_installer() {
    let mut h = PilotHost::default();
    h.set_install(plan(1, "00", "00"), tmp("none"));
    let mut s = PilotSurface(Arc::new(Mutex::new(h)));
    dispatch(
        &mut s,
        0,
        &json!({"op":"press","id":"follow_load","arg":{"mode":"songs","slides":[{"id":"a","lines":["x y z"]}]}}),
    );
    let r = dispatch(
        &mut s,
        0,
        &json!({"op":"press","id":"follow_arm","arg":true}),
    );
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("Install the speech model"),
        "{r}"
    );
}

/// The real URLs and pinned checksums, downloaded for real and loaded into Vosk.
#[test]
fn official_install() {
    if std::env::var_os("STUDIO_NET_INSTALL").is_none() {
        eprintln!("skipped: STUDIO_NET_INSTALL not set");
        return;
    }
    let Some(plan) = studio_pilot::installer::official_plan() else {
        eprintln!("skipped: no official library for this platform");
        return;
    };
    let dir = tmp("official");
    let mut h = PilotHost::default();
    h.set_install(plan.clone(), dir.clone());
    h.start_install().unwrap();
    let t = Instant::now();
    loop {
        let st = h.installer.status();
        match st.phase {
            Phase::Ready => break,
            Phase::Failed => panic!("install failed: {}", st.error),
            _ => {}
        }
        assert!(t.elapsed() < Duration::from_secs(900), "too slow: {st:?}");
        std::thread::sleep(Duration::from_millis(500));
    }
    let (lib, model) = installed(&dir, &plan).expect("installed");
    let _factory = studio_pilot::host::vosk_factory(Path::new(&lib), Path::new(&model))
        .expect("the installed engine loads");
}
