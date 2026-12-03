//! Adding and keeping IP cameras: test an address, add the camera with its login saved in the
//! operating system's credential store, pin a self-signed certificate on first use, and present
//! it all to the Studio page as a [`Surface`] (items `camera`, `discovered`, `iptest` and the
//! presses `ip_discover`, `ip_test`, `ip_add`, `ip_trust`, `ip_remove`).
//!
//! Passwords go in once, are checked by a test, and are kept only in the credential store; they
//! are never part of any state, error or log text.

use crate::camera::{CameraDescriptor, CameraList, Found};
use crate::camera_source::{Health, Level};
use crate::discovery::{discover, Targets};
use crate::http::Url;
use crate::onvif::{OnvifClient, OnvifError};
use crate::rtsp::{Codec, Credentials, Event, RtspConfig, RtspError, RtspSession, TransportMode};
use crate::secrets::SecretStore;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_core::time::Micros;
use studio_core::ui::{Control, PressError, StateView, Surface};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tls {
    None,
    /// A self-signed certificate nobody has trusted yet (its fingerprint, to show the user).
    Untrusted(String),
}

#[derive(Debug, Clone)]
pub struct TestOk {
    pub descriptor: CameraDescriptor,
    pub latency_ms: u64,
    pub tls: Tls,
    pub codec: Option<Codec>,
    pub resolution: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
pub struct TestOptions {
    pub timeout: Duration,
    /// How long to wait for the first picture after connecting.
    pub first_picture: Duration,
    pub transport: TransportMode,
}

impl Default for TestOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(4),
            first_picture: Duration::from_secs(5),
            transport: TransportMode::Auto,
        }
    }
}

const NOT_AN_ADDRESS: &str = "That is not an address I can use. Try 192.168.1.50, or the full stream address such as rtsp://192.168.1.50/stream1.";

fn onvif_error(e: OnvifError, host: &str) -> String {
    match e {
        OnvifError::Unauthorized => "The camera refused that user name or password.".into(),
        OnvifError::Http(h) => h.to_string(),
        OnvifError::NotOnvif => format!("{host} answers, but it does not look like an ONVIF camera. If you know its stream address, enter that (rtsp://...)."),
    }
}

fn rtsp_error(e: &RtspError, host: &str) -> String {
    match e {
        RtspError::Unauthorized => "The camera refused that user name or password.".into(),
        RtspError::Io(_) | RtspError::Protocol(_) => format!("Nothing answered at {host} for video. Check the address and that the camera is on and on this network."),
        other => other.to_string(),
    }
}

/// Try an address with a login: find the camera, read who it is, and receive a picture.
pub fn test_connection(
    address: &str,
    user: &str,
    pass: &str,
    opts: &TestOptions,
) -> Result<TestOk, String> {
    let address = address.trim();
    if address.is_empty() || address.contains(char::is_whitespace) || address.len() > 300 {
        return Err(NOT_AN_ADDRESS.into());
    }
    let creds = (!user.is_empty()).then_some((user, pass));
    let mut d = CameraDescriptor {
        found_via: vec![Found::Manual],
        ..Default::default()
    };
    let mut tls = Tls::None;
    let mut model_known = false;

    // What kind of address is it?
    let (host_for_msgs, rtsp_given, onvif_candidates): (String, Option<String>, Vec<String>) =
        if address.starts_with("rtsp://") || address.starts_with("rtsps://") {
            let c = RtspConfig::from_url(address).map_err(|_| NOT_AN_ADDRESS.to_owned())?;
            let host = c
                .url
                .split("://")
                .nth(1)
                .and_then(|r| r.split('/').next())
                .unwrap_or("")
                .to_owned();
            (host, Some(c.url), vec![])
        } else if let Some(u) = Url::parse(address) {
            let base = format!(
                "{}://{}:{}",
                if u.secure { "https" } else { "http" },
                u.host,
                u.port
            );
            let xaddr = if u.path.len() > 1 {
                address.to_owned()
            } else {
                format!("{base}/onvif/device_service")
            };
            (format!("{}:{}", u.host, u.port), None, vec![xaddr])
        } else if address.contains("://") {
            return Err(NOT_AN_ADDRESS.into());
        } else {
            let (host, port) = match address.rsplit_once(':') {
                Some((h, p)) if p.parse::<u16>().is_ok() => (h, Some(p)),
                _ => (address, None),
            };
            if host.is_empty()
                || !host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            {
                return Err(NOT_AN_ADDRESS.into());
            }
            let ports: Vec<String> = port.map(|p| vec![p.to_owned()]).unwrap_or_else(|| {
                ["80", "8080", "8000", "2020"]
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect()
            });
            (
                address.to_owned(),
                None,
                ports
                    .into_iter()
                    .map(|p| format!("http://{host}:{p}/onvif/device_service"))
                    .collect(),
            )
        };
    d.host = host_for_msgs.split(':').next().unwrap_or("").to_owned();
    d.id = format!("ip:{host_for_msgs}");
    d.name = d.host.clone();

    // ONVIF: identity and the stream address.
    let mut rtsp_url = rtsp_given;
    let mut last_onvif_err: Option<String> = None;
    for x in &onvif_candidates {
        let mut client = OnvifClient::new(x, creds, None);
        let mut result = client.describe();
        // A self-signed HTTPS camera: read its fingerprint so the test can continue and the
        // user can be asked to trust it.
        if let Err(OnvifError::Http(crate::http::HttpError::Tls(_))) = &result {
            if let Some(u) = Url::parse(x) {
                if let Ok(fp) = crate::tls::fetch_fingerprint(&u.host, u.port, opts.timeout) {
                    client = OnvifClient::new(x, creds, Some(&fp));
                    tls = Tls::Untrusted(fp);
                    result = client.describe();
                }
            }
        }
        match result {
            Ok((info, stream)) => {
                d.onvif_xaddr = Some(x.clone());
                d.manufacturer = Some(info.manufacturer.clone()).filter(|s| !s.is_empty());
                d.model = Some(info.model.clone()).filter(|s| !s.is_empty());
                d.firmware = Some(info.firmware.clone()).filter(|s| !s.is_empty());
                d.serial = Some(info.serial.clone()).filter(|s| !s.is_empty());
                if !info.model.is_empty() {
                    d.name = format!("{} {}", info.manufacturer, info.model)
                        .trim()
                        .to_owned();
                }
                model_known = true;
                if rtsp_url.is_none() {
                    rtsp_url = stream.map(|(u, _)| strip_userinfo(&u));
                }
                last_onvif_err = None;
                break;
            }
            Err(OnvifError::Unauthorized) => {
                return Err(onvif_error(OnvifError::Unauthorized, &host_for_msgs))
            }
            Err(e) => last_onvif_err = Some(onvif_error(e, &host_for_msgs)),
        }
    }
    let Some(url) = rtsp_url else {
        return Err(last_onvif_err.unwrap_or_else(|| format!("Nothing answered at {host_for_msgs}. Check the address and that the camera is on and on this network.")));
    };
    d.rtsp_url = Some(url.clone());

    // RTSP: receive the first picture and time it.
    let mut cfg = RtspConfig::from_url(&url).map_err(|e| e.to_string())?;
    cfg.credentials = creds.map(|(u, p)| Credentials::new(u, p));
    cfg.transport = opts.transport;
    cfg.timeout = opts.timeout;
    let started = Instant::now();
    let session = RtspSession::connect(&cfg).map_err(|e| rtsp_error(&e, &host_for_msgs))?;
    let video = session.tracks.iter().find(|t| t.video).cloned();
    let mut latency_ms = None;
    while started.elapsed() < opts.first_picture {
        if let Some(Event::Video { .. }) = session.next(Duration::from_millis(100)) {
            latency_ms = Some(started.elapsed().as_millis() as u64);
            break;
        }
    }
    let latency_ms = latency_ms.ok_or_else(|| "The camera connected but sent no picture. Its stream may be turned off or set to a format Studio cannot receive.".to_owned())?;
    let st = session.stats();
    let _ = model_known;
    Ok(TestOk {
        descriptor: d,
        latency_ms,
        tls,
        codec: video.as_ref().map(|t| t.codec.clone()),
        resolution: video.and_then(|t| t.resolution).or(st.resolution),
    })
}

fn strip_userinfo(u: &str) -> String {
    match RtspConfig::from_url(u) {
        Ok(c) => c.url,
        Err(_) => u.to_owned(),
    }
}

struct Managed {
    desc: CameraDescriptor,
    /// An untrusted certificate seen when the camera was added: waiting for the user's trust.
    pending_fingerprint: Option<String>,
}

/// What the background jobs write and the page reads.
#[derive(Default)]
struct Shared {
    discovered: Vec<CameraDescriptor>,
    last_test: Option<Value>,
    /// The last test that passed: (address, user, password, result). The password lives here only
    /// until the camera is added or another test replaces it.
    passed: Option<(String, String, String, TestOk)>,
    /// `Some("discover")` or `Some("test")` while one runs.
    busy: Option<&'static str>,
}

/// Where running camera sources report their health. Clone it before the manager goes into the
/// engine; the tick thread (or each source's own thread) calls [`HealthHandle::set`].
#[derive(Clone, Default)]
pub struct HealthHandle(Arc<Mutex<HashMap<String, Health>>>);

impl HealthHandle {
    pub fn set(&self, id: &str, h: Health) {
        self.0.lock().unwrap().insert(id.to_owned(), h);
    }
    pub fn clear(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }
    fn get(&self, id: &str) -> Option<Health> {
        self.0.lock().unwrap().get(id).cloned()
    }
}

pub struct CameraManager {
    store: Arc<dyn SecretStore>,
    cameras: Vec<Managed>,
    shared: Arc<Mutex<Shared>>,
    health: HealthHandle,
    /// Run discovery and tests on a thread of their own (the default), so the page keeps
    /// answering while they take their few seconds.
    pub background: bool,
    pub targets: Targets,
    pub discover_window: Duration,
    pub options: TestOptions,
}

impl CameraManager {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self {
            store,
            cameras: vec![],
            shared: Arc::default(),
            health: HealthHandle::default(),
            background: true,
            targets: Targets::default(),
            discover_window: Duration::from_secs(3),
            options: TestOptions::default(),
        }
    }

    /// Cameras to remember between runs (no secrets in them).
    pub fn descriptors(&self) -> Vec<CameraDescriptor> {
        self.cameras.iter().map(|c| c.desc.clone()).collect()
    }

    pub fn load(&mut self, saved: Vec<CameraDescriptor>) {
        self.cameras = saved
            .into_iter()
            .map(|desc| Managed {
                desc,
                pending_fingerprint: None,
            })
            .collect();
    }

    /// The arguments for the camera-control `cam_add` press for an added camera, so control
    /// (ONVIF imaging and PTZ, vendor profiles) connects with the address and login this
    /// manager holds: `{type:"onvif", xaddr, credential_account, name}`; a camera with no ONVIF
    /// address gets `{type:"vendor", address, credential_account, name}`. `None` for an unknown id.
    pub fn cam_add_args(&self, id: &str) -> Option<Value> {
        let d = &self.cameras.iter().find(|c| c.desc.id == id)?.desc;
        Some(match &d.onvif_xaddr {
            Some(x) => {
                json!({"type": "onvif", "xaddr": x, "credential_account": d.credential_account, "name": d.name})
            }
            None => {
                json!({"type": "vendor", "address": d.host, "credential_account": d.credential_account, "name": d.name})
            }
        })
    }

    /// The login for a camera, from the credential store, for the RTSP source and ONVIF control.
    pub fn credentials(&self, id: &str) -> Option<Credentials> {
        let acct = self
            .cameras
            .iter()
            .find(|c| c.desc.id == id)?
            .desc
            .credential_account
            .clone()?;
        Credentials::from_stored(&self.store.get(&acct).ok().flatten()?)
    }

    pub fn set_health(&mut self, id: &str, h: Health) {
        self.health.set(id, h);
    }

    /// A handle for reporting health from other threads.
    pub fn health_handle(&self) -> HealthHandle {
        self.health.clone()
    }

    /// Wait for a running discovery or test to finish (tests and shutdown use this).
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while self.shared.lock().unwrap().busy.is_some() {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    fn camera_item(&self, m: &Managed) -> Value {
        let d = &m.desc;
        let health = self.health.get(&d.id);
        let health = health.as_ref();
        let (level, fps) = health.map_or(("offline", 0.0), |h| {
            (
                match h.level {
                    Level::Good => "good",
                    Level::Fair => "ok",
                    Level::Poor => "poor",
                },
                h.fps,
            )
        });
        let tls = if d.tls_pin.is_some() {
            json!({"state": "pinned", "fingerprint": d.tls_pin})
        } else if let Some(fp) = &m.pending_fingerprint {
            json!({"state": "needs-trust", "fingerprint": fp})
        } else {
            json!({"state": "none", "fingerprint": null})
        };
        let dash = d
            .onvif_xaddr
            .as_deref()
            .and_then(Url::parse)
            .map(|u| format!("{}://{}/", if u.secure { "https" } else { "http" }, u.host))
            .or_else(|| (!d.host.is_empty()).then(|| format!("http://{}/", d.host)));
        json!({
            "kind": "camera", "id": d.id, "name": d.name, "source": "ip", "online": health.is_some_and(|h| h.level != Level::Poor || h.fps > 0.0),
            "health": {"latencyMs": health.map(|h| h.added_latency_ms), "fps": fps, "level": level},
            "ip": {"address": d.host, "model": d.model.clone().unwrap_or_default(), "firmware": d.firmware.clone().unwrap_or_default(), "tls": tls, "credentialsSaved": d.credential_account.is_some(), "dashboardUrl": dash},
        })
    }

    fn do_test(&mut self, arg: &Value) -> Result<(), PressError> {
        let s = |k: &str| arg.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let (address, user, pass) = (s("address"), s("user"), s("password"));
        {
            let mut sh = self.shared.lock().unwrap();
            if sh.busy.is_some() {
                return Err(PressError::Refused(
                    "Hold on, still working on the last request.".into(),
                ));
            }
            sh.busy = Some("test");
            sh.last_test = None;
            sh.passed = None;
        }
        let (shared, opts) = (self.shared.clone(), self.options.clone());
        let job = move || {
            let result = test_connection(&address, &user, &pass, &opts);
            let mut sh = shared.lock().unwrap();
            match result {
                Ok(ok) => {
                    let model = ok.descriptor.model.clone().unwrap_or_default();
                    sh.last_test = Some(json!({
                        "kind": "iptest", "address": address, "ok": true, "model": model, "firmware": ok.descriptor.firmware.clone().unwrap_or_default(),
                        "latencyMs": ok.latency_ms, "tls": match ok.tls { Tls::None => "none", Tls::Untrusted(_) => "untrusted" },
                    }));
                    sh.passed = Some((address, user, pass, ok));
                }
                Err(e) => {
                    sh.last_test = Some(
                        json!({"kind": "iptest", "address": address, "ok": false, "error": e}),
                    );
                    sh.passed = None;
                }
            }
            sh.busy = None;
        };
        self.run(job);
        Ok(())
    }

    fn run(&self, job: impl FnOnce() + Send + 'static) {
        if self.background {
            std::thread::spawn(job);
        } else {
            job();
        }
    }

    fn do_add(&mut self, arg: &Value) -> Result<(), PressError> {
        let s = |k: &str| arg.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let (address, user, pass, name) = (s("address"), s("user"), s("password"), s("name"));
        let mut sh = self.shared.lock().unwrap();
        let ok = match sh.passed.take() {
            Some((a, u, p, ok)) if a == address.trim() && u == user && p == pass => ok,
            other => {
                sh.passed = other;
                return Err(PressError::Refused(
                    "Test the connection first, with the same address and login.".into(),
                ));
            }
        };
        let mut d = ok.descriptor;
        if !name.trim().is_empty() {
            d.name = name.trim().to_owned();
        }
        if self.cameras.iter().any(|c| c.desc.id == d.id) {
            return Err(PressError::Refused("That camera is already added.".into()));
        }
        if !user.is_empty() {
            let account = format!("camera/{}", d.id);
            self.store
                .set(&account, &format!("{user}:{pass}"))
                .map_err(|e| PressError::Refused(e.to_string()))?;
            d.credential_account = Some(account);
        }
        let pending = match ok.tls {
            Tls::Untrusted(fp) => Some(fp),
            Tls::None => None,
        };
        self.cameras.push(Managed {
            desc: d,
            pending_fingerprint: pending,
        });
        sh.last_test = None;
        Ok(())
    }

    fn id_arg(arg: Option<&Value>) -> Option<String> {
        arg.and_then(|a| a.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    }
}

impl Surface for CameraManager {
    fn state(&self) -> StateView {
        let sh = self.shared.lock().unwrap();
        let mut items: Vec<Value> = self.cameras.iter().map(|m| self.camera_item(m)).collect();
        items.extend(sh.discovered.iter().filter(|d| !self.cameras.iter().any(|c| c.desc.same_camera(d))).map(|d| {
            let protocol = d.found_via.first().map_or("manual", |f| match f {
                Found::WsDiscovery => "onvif",
                Found::Ssdp => "ssdp",
                Found::Mdns => "mdns",
                Found::Ndi => "ndi",
                Found::Manual => "manual",
            });
            json!({"kind": "discovered", "id": d.id, "name": d.name, "address": d.host, "protocol": protocol})
        }));
        if let Some(t) = &sh.last_test {
            items.push(t.clone());
        }
        if let Some(what) = sh.busy {
            items.push(json!({"kind": "busy", "what": what}));
        }
        StateView {
            title: "Cameras".into(),
            status: match sh.busy {
                Some("discover") => "Looking on the network…".to_owned(),
                Some(_) => "Testing the connection…".to_owned(),
                None => format!(
                    "{} network camera{}",
                    self.cameras.len(),
                    if self.cameras.len() == 1 { "" } else { "s" }
                ),
            },
            controls: vec![Control::new("ip_discover", "Look on the network")],
            items,
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let empty = json!({});
        let a = arg.unwrap_or(&empty);
        match id {
            "ip_discover" => {
                {
                    let mut sh = self.shared.lock().unwrap();
                    if sh.busy.is_some() {
                        return Err(PressError::Refused(
                            "Hold on, still working on the last request.".into(),
                        ));
                    }
                    sh.busy = Some("discover");
                }
                let (shared, targets, window) = (
                    self.shared.clone(),
                    self.targets.clone(),
                    self.discover_window,
                );
                self.run(move || {
                    let mut list = CameraList::default();
                    for c in discover(&targets, window) {
                        list.add(c);
                    }
                    let mut sh = shared.lock().unwrap();
                    sh.discovered = list.0;
                    sh.busy = None;
                });
                Ok(())
            }
            "ip_test" => self.do_test(a),
            "ip_add" => self.do_add(a),
            "ip_trust" => {
                let cid =
                    Self::id_arg(arg).ok_or_else(|| PressError::Refused("Which camera?".into()))?;
                let m = self
                    .cameras
                    .iter_mut()
                    .find(|c| c.desc.id == cid)
                    .ok_or_else(|| PressError::Unknown(cid.clone()))?;
                let fp = m.pending_fingerprint.take().ok_or_else(|| {
                    PressError::Refused(
                        "This camera's certificate is already trusted, or it does not use one."
                            .into(),
                    )
                })?;
                m.desc.tls_pin = Some(fp);
                Ok(())
            }
            "ip_remove" => {
                let cid =
                    Self::id_arg(arg).ok_or_else(|| PressError::Refused("Which camera?".into()))?;
                let i = self
                    .cameras
                    .iter()
                    .position(|c| c.desc.id == cid)
                    .ok_or_else(|| PressError::Unknown(cid.clone()))?;
                let m = self.cameras.remove(i);
                if let Some(acct) = m.desc.credential_account {
                    let _ = self.store.delete(&acct);
                }
                self.health.clear(&cid);
                Ok(())
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _value: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}
