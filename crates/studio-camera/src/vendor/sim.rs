//! Simulated vendor HTTP cameras: one configurable server per built-in profile that enforces the
//! sign-in (Basic or Digest, or Reolink's token), answers the way the vendor's documentation says,
//! keeps state, and logs every request exactly as it arrived so tests can assert paths, query
//! strings, bodies and auth.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use md5::{Digest, Md5};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Axis,
    Dahua,
    Hikvision,
    Reolink,
    PtzOptics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthMode {
    None,
    Basic,
    Digest,
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub method: String,
    /// Path and query exactly as sent.
    pub target: String,
    pub body: String,
    /// The request carried valid credentials (or none were required).
    pub authed: bool,
    pub authorization: Option<String>,
}

pub struct State {
    pub vendor: Vendor,
    pub auth: AuthMode,
    pub user: String,
    pub password: String,
    /// Image values by the vendor's own parameter name.
    pub values: BTreeMap<String, f32>,
    /// Image parameters this model does not have (reads answer with the vendor's "no such" reply).
    pub missing: Vec<String>,
    pub has_ptz: bool,
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
    /// What the last PTZ move command was, in the vendor's own terms ("up 5 5", "continuous 40,0").
    pub last_move: String,
    pub presets: BTreeMap<String, (f32, f32, f32)>,
    pub log: Vec<Logged>,
    /// Answer the next request with this status and no body.
    pub status_next: Option<u16>,
    pub delay: Duration,
    pub frame_headers: Vec<(String, String)>,
    pub token: String,
    nonce: String,
    last_nc: u32,
}

fn img_defaults(v: Vendor) -> BTreeMap<String, f32> {
    let names: &[(&str, f32)] = match v {
        Vendor::Axis => &[
            ("Brightness", 50.0),
            ("Contrast", 50.0),
            ("ColorLevel", 50.0),
            ("Sharpness", 50.0),
        ],
        Vendor::Dahua => &[
            ("Brightness", 50.0),
            ("Contrast", 50.0),
            ("Saturation", 50.0),
        ],
        Vendor::Hikvision => &[
            ("brightnessLevel", 50.0),
            ("contrastLevel", 50.0),
            ("saturationLevel", 50.0),
            ("sharpnessLevel", 50.0),
        ],
        Vendor::Reolink => &[
            ("bright", 128.0),
            ("contrast", 128.0),
            ("satur", 128.0),
            ("sharpen", 128.0),
        ],
        Vendor::PtzOptics => &[],
    };
    names.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

pub struct SimHttpCamera {
    pub port: u16,
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl SimHttpCamera {
    pub fn start(vendor: Vendor, auth: AuthMode) -> SimHttpCamera {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        l.set_nonblocking(true).expect("nonblocking");
        let port = l.local_addr().expect("addr").port();
        let state = Arc::new(Mutex::new(State {
            vendor,
            auth,
            user: "admin".into(),
            password: "s3cret".into(),
            values: img_defaults(vendor),
            missing: vec![],
            has_ptz: true,
            pan: 0.0,
            tilt: 0.0,
            zoom: match vendor {
                Vendor::Axis => 1.0,
                Vendor::Hikvision => 10.0,
                _ => 0.0,
            },
            last_move: String::new(),
            presets: BTreeMap::new(),
            log: vec![],
            status_next: None,
            delay: Duration::ZERO,
            frame_headers: vec![],
            token: "tok-7f3a".into(),
            nonce: "dcd98b7102dd2f0e8b11d0f600bfb0c093".into(),
            last_nc: 0,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let st = st.clone();
                        std::thread::spawn(move || serve(s, st));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        SimHttpCamera {
            port,
            state,
            stop,
            handle: Some(handle),
        }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn log(&self) -> Vec<Logged> {
        self.state.lock().map(|s| s.log.clone()).unwrap_or_default()
    }

    /// Targets of the requests that passed sign-in, in order.
    pub fn targets(&self) -> Vec<String> {
        self.log()
            .into_iter()
            .filter(|l| l.authed)
            .map(|l| format!("{} {}", l.method, l.target))
            .collect()
    }

    pub fn clear_log(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.log.clear();
        }
    }
}

impl Drop for SimHttpCamera {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Method, target, headers (lower-cased names), body.
type Parsed = (String, String, Vec<(String, String)>, String);

fn read_req(s: &mut TcpStream) -> Option<Parsed> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..p]).into_owned();
            let mut lines = head.lines();
            let first = lines.next()?;
            let mut it = first.split_whitespace();
            let (method, target) = (it.next()?.to_string(), it.next()?.to_string());
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| {
                    l.split_once(':')
                        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                })
                .collect();
            let len = headers
                .iter()
                .find(|(k, _)| k == "content-length")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(0);
            while buf.len() < p + 4 + len {
                let n = s.read(&mut chunk).ok()?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            return Some((
                method,
                target,
                headers,
                String::from_utf8_lossy(&buf[p + 4..]).into_owned(),
            ));
        }
    }
}

fn md5h(s: &str) -> String {
    Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn dparams(h: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    // Split on commas outside quotes (a uri may contain commas).
    let (mut parts, mut cur, mut quoted) = (vec![], String::new(), false);
    for ch in h.trim_start_matches("Digest").chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                cur.push(ch);
            }
            ',' if !quoted => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    parts.push(cur);
    for part in parts {
        if let Some((k, v)) = part.split_once('=') {
            m.insert(
                k.trim().to_ascii_lowercase(),
                v.trim().trim_matches('"').to_string(),
            );
        }
    }
    m
}

fn check_auth(st: &mut State, method: &str, target: &str, authz: Option<&str>) -> bool {
    match st.auth {
        AuthMode::None => true,
        AuthMode::Basic => {
            use base64::Engine;
            authz
                .and_then(|a| a.strip_prefix("Basic "))
                .is_some_and(|b| {
                    base64::engine::general_purpose::STANDARD
                        .decode(b)
                        .ok()
                        .and_then(|d| String::from_utf8(d).ok())
                        == Some(format!("{}:{}", st.user, st.password))
                })
        }
        AuthMode::Digest => {
            let Some(a) = authz.filter(|a| a.starts_with("Digest ")) else {
                return false;
            };
            let p = dparams(a);
            let get = |k: &str| p.get(k).cloned().unwrap_or_default();
            // The uri in the header must be the request target, as RFC 7616 says.
            if get("uri") != target || get("username") != st.user || get("nonce") != st.nonce {
                return false;
            }
            let ha1 = md5h(&format!("{}:{}:{}", st.user, get("realm"), st.password));
            let ha2 = md5h(&format!("{method}:{}", get("uri")));
            let want = if get("qop") == "auth" {
                let nc = u32::from_str_radix(&get("nc"), 16).unwrap_or(0);
                if nc <= st.last_nc && st.last_nc != 0 && nc == 0 {
                    return false;
                }
                st.last_nc = nc;
                md5h(&format!(
                    "{ha1}:{}:{}:{}:auth:{ha2}",
                    st.nonce,
                    get("nc"),
                    get("cnonce")
                ))
            } else {
                md5h(&format!("{ha1}:{}:{ha2}", st.nonce))
            };
            get("response") == want && get("realm") == "SimCam"
        }
    }
}

fn write(s: &mut TcpStream, status: u16, headers: &[(String, String)], body: &str) {
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut r = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    r.push_str("\r\n");
    r.push_str(body);
    let _ = s.write_all(r.as_bytes());
}

fn serve(mut s: TcpStream, state: Arc<Mutex<State>>) {
    let Some((method, target, headers, body)) = read_req(&mut s) else {
        return;
    };
    let delay = state.lock().map_or(Duration::ZERO, |g| g.delay);
    std::thread::sleep(delay);
    let Ok(mut st) = state.lock() else { return };
    let authz = headers
        .iter()
        .find(|(k, _)| k == "authorization")
        .map(|(_, v)| v.clone());
    let ok = check_auth(&mut st, &method, &target, authz.as_deref());
    st.log.push(Logged {
        method: method.clone(),
        target: target.clone(),
        body: body.clone(),
        authed: ok,
        authorization: authz,
    });
    if !ok {
        let ch = match st.auth {
            AuthMode::Basic => "Basic realm=\"SimCam\"".to_string(),
            _ => format!("Digest realm=\"SimCam\", qop=\"auth\", nonce=\"{}\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\", algorithm=MD5", st.nonce),
        };
        write(
            &mut s,
            401,
            &[("WWW-Authenticate".into(), ch)],
            "Unauthorized",
        );
        return;
    }
    if let Some(code) = st.status_next.take() {
        write(&mut s, code, &[], "");
        return;
    }
    let (status, reply) = match st.vendor {
        Vendor::Axis => axis(&mut st, &target),
        Vendor::Dahua => dahua(&mut st, &target),
        Vendor::Hikvision => hikvision(&mut st, &method, &target, &body),
        Vendor::Reolink => reolink(&mut st, &target, &body),
        Vendor::PtzOptics => ptzoptics(&mut st, &target),
    };
    let hs = st.frame_headers.clone();
    write(&mut s, status, &hs, &reply);
}

fn query(target: &str) -> (&str, Vec<(String, String)>) {
    let (path, q) = target.split_once('?').unwrap_or((target, ""));
    let pairs = q
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            p.split_once('=')
                .map_or((p.to_string(), String::new()), |(k, v)| {
                    (k.to_string(), v.to_string())
                })
        })
        .collect();
    (path, pairs)
}

fn qget<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
    q.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

// ---- Axis VAPIX ----

fn axis(st: &mut State, target: &str) -> (u16, String) {
    let (path, q) = query(target);
    match path {
        "/axis-cgi/param.cgi" => match qget(&q, "action") {
            Some("list") => {
                let g = qget(&q, "group").unwrap_or("");
                if g == "Brand.Brand" {
                    return (200, "root.Brand.Brand=AXIS\n".into());
                }
                if let Some(p) = g.strip_prefix("ImageSource.I0.Sensor.") {
                    if let (Some(v), false) = (st.values.get(p), st.missing.iter().any(|m| m == p))
                    {
                        return (200, format!("root.{g}={}\n", *v as i64));
                    }
                }
                (
                    200,
                    format!("# Error: Error -1 getting param in group '{g}'\n"),
                )
            }
            Some("update") => {
                let mut out = String::from("OK\n");
                for (k, v) in &q {
                    if let Some(p) = k.strip_prefix("ImageSource.I0.Sensor.") {
                        match v.parse::<f32>() {
                            Ok(n)
                                if (0.0..=100.0).contains(&n)
                                    && st.values.contains_key(p)
                                    && !st.missing.iter().any(|m| m == p) =>
                            {
                                st.values.insert(p.to_string(), n);
                            }
                            _ => out = format!("# Error: Error setting '{k}' to '{v}'\n"),
                        }
                    }
                }
                (200, out)
            }
            _ => (404, String::new()),
        },
        "/axis-cgi/com/ptz.cgi" => {
            if !st.has_ptz {
                return (200, "Error: PTZ not supported\n".into());
            }
            if qget(&q, "query") == Some("position") {
                return (
                    200,
                    format!(
                        "pan={:.2}\ntilt={:.2}\nzoom={}\n",
                        st.pan, st.tilt, st.zoom as i64
                    ),
                );
            }
            if let Some(v) = qget(&q, "continuouspantiltmove") {
                st.last_move = format!("pantilt {v}");
                return (200, String::new());
            }
            if let Some(v) = qget(&q, "continuouszoommove") {
                st.last_move = format!("zoom {v}");
                return (200, String::new());
            }
            if let Some(n) = qget(&q, "gotoserverpresetname") {
                return match st.presets.get(n).copied() {
                    Some((p, t, z)) => {
                        (st.pan, st.tilt, st.zoom) = (p, t, z);
                        (200, String::new())
                    }
                    None => (200, format!("Error: no preset named {n}\n")),
                };
            }
            let f = |k: &str| qget(&q, k).and_then(|v| v.parse::<f32>().ok());
            if let (Some(p), Some(t), Some(z)) = (f("pan"), f("tilt"), f("zoom")) {
                if (-170.0..=170.0).contains(&p)
                    && (-90.0..=90.0).contains(&t)
                    && (1.0..=9999.0).contains(&z)
                {
                    (st.pan, st.tilt, st.zoom) = (p, t, z);
                    st.last_move = "absolute".into();
                    return (200, String::new());
                }
                return (200, "Error: position out of range\n".into());
            }
            (200, "Error: unknown request\n".into())
        }
        "/axis-cgi/com/ptzconfig.cgi" => match qget(&q, "setserverpresetname") {
            Some(n) => {
                st.presets.insert(n.to_string(), (st.pan, st.tilt, st.zoom));
                (200, format!("Created preset {n}\n"))
            }
            None => (200, "Error\n".into()),
        },
        _ => (404, String::new()),
    }
}

// ---- Dahua / Amcrest CGI ----

fn dahua(st: &mut State, target: &str) -> (u16, String) {
    let (path, q) = query(target);
    match path {
        "/cgi-bin/magicBox.cgi" => (200, "deviceType=IPC-HDW\r\nserialNumber=SIM0001\r\n".into()),
        "/cgi-bin/configManager.cgi" => match qget(&q, "action") {
            Some("getConfig") => {
                let mut out = String::new();
                for (k, v) in &st.values {
                    if !st.missing.contains(k) {
                        out.push_str(&format!("table.VideoColor[0][0].{k}={}\r\n", *v as i64));
                    }
                }
                (200, out)
            }
            Some("setConfig") => {
                for (k, v) in &q {
                    if let Some(p) = k.strip_prefix("VideoColor[0][0].") {
                        match v.parse::<f32>() {
                            Ok(n) if (0.0..=100.0).contains(&n) && st.values.contains_key(p) => {
                                st.values.insert(p.to_string(), n);
                            }
                            _ => return (200, "Error\r\nBad Request!\r\n".into()),
                        }
                    }
                }
                (200, "OK\r\n".into())
            }
            _ => (400, String::new()),
        },
        "/cgi-bin/ptz.cgi" => {
            if !st.has_ptz {
                return (200, "Error\r\nNot supported\r\n".into());
            }
            let (action, code) = (
                qget(&q, "action").unwrap_or(""),
                qget(&q, "code").unwrap_or(""),
            );
            match (action, code) {
                ("getStatus", _) => (200, "status.Postion[0]=0\r\nstatus.Postion[1]=0\r\n".into()),
                ("start", "SetPreset") => {
                    st.presets.insert(
                        qget(&q, "arg2").unwrap_or("").to_string(),
                        (st.pan, st.tilt, st.zoom),
                    );
                    (200, "OK\r\n".into())
                }
                ("start", "GotoPreset") => {
                    match st.presets.get(qget(&q, "arg2").unwrap_or("")).copied() {
                        Some((p, t, z)) => {
                            (st.pan, st.tilt, st.zoom) = (p, t, z);
                            (200, "OK\r\n".into())
                        }
                        None => (200, "Error\r\nNo such preset\r\n".into()),
                    }
                }
                ("start", c) => {
                    st.last_move = format!("{c} speed {}", qget(&q, "arg1").unwrap_or(""));
                    (200, "OK\r\n".into())
                }
                ("stop", c) => {
                    st.last_move = format!("stop {c}");
                    (200, "OK\r\n".into())
                }
                _ => (200, "Error\r\n".into()),
            }
        }
        _ => (404, String::new()),
    }
}

// ---- Hikvision ISAPI ----

fn xml_ok() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ResponseStatus><statusCode>1</statusCode><statusString>OK</statusString></ResponseStatus>".into()
}

fn xml_fail() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ResponseStatus><statusCode>3</statusCode><statusString>Invalid Operation</statusString></ResponseStatus>".into()
}

fn xml_el(body: &str, name: &str) -> Option<String> {
    let (a, b) = (format!("<{name}>"), format!("</{name}>"));
    let i = body.find(&a)? + a.len();
    let j = body[i..].find(&b)? + i;
    Some(body[i..j].to_string())
}

fn hikvision(st: &mut State, method: &str, target: &str, body: &str) -> (u16, String) {
    let path = target.split('?').next().unwrap_or("");
    match (method, path) {
        ("GET", "/ISAPI/System/deviceInfo") => (200, "<?xml version=\"1.0\"?><DeviceInfo version=\"2.0\"><deviceName>SimCam</deviceName><model>DS-SIM</model></DeviceInfo>".into()),
        ("GET", "/ISAPI/Image/channels/1/color") | ("GET", "/ISAPI/Image/channels/1/sharpness") => {
            let want = if path.ends_with("color") { ["brightnessLevel", "contrastLevel", "saturationLevel"] } else { ["sharpnessLevel", "", ""] };
            let mut inner = String::new();
            for k in want.iter().filter(|k| !k.is_empty()) {
                if let (Some(v), false) = (st.values.get(*k), st.missing.iter().any(|m| m == k)) {
                    inner.push_str(&format!("<{k}>{}</{k}>", *v as i64));
                }
            }
            if inner.is_empty() {
                return (404, "<ResponseStatus><statusCode>4</statusCode><statusString>Invalid Operation</statusString></ResponseStatus>".into());
            }
            let tag = if path.ends_with("color") { "Color" } else { "Sharpness" };
            (200, format!("<?xml version=\"1.0\"?><{tag}>{inner}</{tag}>"))
        }
        ("PUT", "/ISAPI/Image/channels/1/color") | ("PUT", "/ISAPI/Image/channels/1/sharpness") => {
            for k in ["brightnessLevel", "contrastLevel", "saturationLevel", "sharpnessLevel"] {
                if let Some(v) = xml_el(body, k) {
                    match v.trim().parse::<f32>() {
                        Ok(n) if (0.0..=100.0).contains(&n) => {
                            st.values.insert(k.to_string(), n);
                        }
                        _ => return (200, xml_fail()),
                    }
                }
            }
            (200, xml_ok())
        }
        ("PUT", "/ISAPI/PTZCtrl/channels/1/continuous") => {
            let g = |k: &str| xml_el(body, k).unwrap_or_default();
            st.last_move = format!("continuous pan={} tilt={} zoom={}", g("pan"), g("tilt"), g("zoom"));
            (200, xml_ok())
        }
        ("PUT", "/ISAPI/PTZCtrl/channels/1/absolute") => {
            let f = |k: &str| xml_el(body, k).and_then(|v| v.trim().parse::<f32>().ok());
            match (f("azimuth"), f("elevation"), f("absoluteZoom")) {
                (Some(p), Some(t), Some(z)) if (0.0..=3600.0).contains(&p) && (-900.0..=900.0).contains(&t) && (10.0..=1000.0).contains(&z) => {
                    (st.pan, st.tilt, st.zoom) = (p, t, z);
                    (200, xml_ok())
                }
                _ => (200, xml_fail()),
            }
        }
        ("GET", "/ISAPI/PTZCtrl/channels/1/status") => {
            if !st.has_ptz {
                return (404, xml_fail());
            }
            (200, format!("<PTZStatus><AbsoluteHigh><elevation>{}</elevation><azimuth>{}</azimuth><absoluteZoom>{}</absoluteZoom></AbsoluteHigh></PTZStatus>", st.tilt as i64, st.pan as i64, st.zoom as i64))
        }
        ("PUT", p) if p.starts_with("/ISAPI/PTZCtrl/channels/1/presets/") => {
            let rest = &p["/ISAPI/PTZCtrl/channels/1/presets/".len()..];
            if let Some(id) = rest.strip_suffix("/goto") {
                return match st.presets.get(id).copied() {
                    Some((a, b, c)) => {
                        (st.pan, st.tilt, st.zoom) = (a, b, c);
                        (200, xml_ok())
                    }
                    None => (200, xml_fail()),
                };
            }
            st.presets.insert(rest.to_string(), (st.pan, st.tilt, st.zoom));
            (200, xml_ok())
        }
        _ => (404, String::new()),
    }
}

// ---- Reolink ----

fn reolink(st: &mut State, target: &str, body: &str) -> (u16, String) {
    let (_, q) = query(target);
    let cmd = qget(&q, "cmd").unwrap_or("").to_string();
    let reply = |code: i32, value: Value| {
        (
            200,
            serde_json::to_string(&json!([{"cmd": cmd, "code": code, "value": value}]))
                .unwrap_or_default(),
        )
    };
    let fail = |detail: &str, rsp: i32| {
        (
            200,
            serde_json::to_string(
                &json!([{"cmd": cmd, "code": 1, "error": {"detail": detail, "rspCode": rsp}}]),
            )
            .unwrap_or_default(),
        )
    };
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let param = &parsed[0]["param"];
    if cmd == "GetDevInfo" {
        return reply(0, json!({"DevInfo": {"model": "RLC-SIM"}}));
    }
    if cmd == "Login" {
        let u = &param["User"];
        return if u["userName"] == st.user.as_str() && u["password"] == st.password.as_str() {
            reply(0, json!({"Token": {"leaseTime": 3600, "name": st.token}}))
        } else {
            fail("login failed", -7)
        };
    }
    if qget(&q, "token") != Some(st.token.as_str()) {
        return fail("please login first", -6);
    }
    match cmd.as_str() {
        "GetImage" => {
            let mut img = serde_json::Map::new();
            for (k, v) in &st.values {
                if !st.missing.contains(k) {
                    img.insert(k.clone(), json!(*v as i64));
                }
            }
            reply(0, json!({"Image": img}))
        }
        "SetImage" => {
            if let Some(m) = param["Image"].as_object() {
                for (k, v) in m {
                    if k == "channel" {
                        continue;
                    }
                    match v.as_f64() {
                        Some(n) if (0.0..=255.0).contains(&n) && st.values.contains_key(k) => {
                            st.values.insert(k.clone(), n as f32);
                        }
                        _ => return fail("param error", -4),
                    }
                }
            }
            reply(0, json!({"rspCode": 200}))
        }
        "PtzCtrl" => {
            if !st.has_ptz {
                return fail("not support", -9);
            }
            let op = param["op"].as_str().unwrap_or("");
            if op == "ToPos" {
                let id = param["id"].to_string();
                return match st.presets.get(&id).copied() {
                    Some((a, b, c)) => {
                        (st.pan, st.tilt, st.zoom) = (a, b, c);
                        reply(0, json!({"rspCode": 200}))
                    }
                    None => fail("preset not found", -4),
                };
            }
            st.last_move = format!("{op} {}", param["speed"]);
            reply(0, json!({"rspCode": 200}))
        }
        "GetPtzPreset" => {
            if !st.has_ptz {
                return fail("not support", -9);
            }
            reply(0, json!({"PtzPreset": []}))
        }
        "SetPtzPreset" => {
            let id = param["PtzPreset"]["id"].to_string();
            st.presets.insert(id, (st.pan, st.tilt, st.zoom));
            reply(0, json!({"rspCode": 200}))
        }
        _ => fail("unknown cmd", -9),
    }
}

// ---- PTZOptics HTTP-CGI ----

fn ptzoptics(st: &mut State, target: &str) -> (u16, String) {
    let (path, _) = target.split_once('?').map_or((target, ""), |(a, b)| (a, b));
    match path {
        "/cgi-bin/param.cgi" => (200, "devname=PTZOptics-20X-SIM\n".into()),
        "/cgi-bin/ptzctrl.cgi" => {
            if !st.has_ptz {
                return (404, String::new());
            }
            let cmd: Vec<&str> = target
                .split_once('?')
                .map_or("", |(_, q)| q)
                .split('&')
                .collect();
            match cmd.as_slice() {
                ["ptzcmd", "poscall", n] => match st.presets.get(*n).copied() {
                    Some((a, b, c)) => {
                        (st.pan, st.tilt, st.zoom) = (a, b, c);
                        (200, "Response: 'poscall' ok".into())
                    }
                    None => (200, "Response: 'poscall' no preset".into()),
                },
                ["ptzcmd", "posset", n] => {
                    st.presets
                        .insert((*n).to_string(), (st.pan, st.tilt, st.zoom));
                    (200, "Response: 'posset' ok".into())
                }
                ["ptzcmd", rest @ ..] => {
                    st.last_move = rest.join(" ");
                    (200, "Response: 'ok'".into())
                }
                _ => (400, String::new()),
            }
        }
        _ => (404, String::new()),
    }
}
