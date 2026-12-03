//! A simulated ONVIF camera: an HTTP/SOAP server on localhost with device, media, PTZ and imaging
//! services that checks WS-Security (digest, nonce reuse, clock window), keeps state and records
//! every request.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;

use super::xml::{self, Node};
use super::*;

pub struct State {
    pub user: String,
    pub password: String,
    pub require_auth: bool,
    /// Camera clock minus real time, seconds.
    pub clock_skew: i64,
    pub has_ptz: bool,
    pub has_imaging: bool,
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
    pub velocity: (f32, f32, f32),
    /// (token, name, pose)
    pub presets: Vec<(String, String, Pose)>,
    pub values: BTreeMap<String, f32>,
    pub exposure_mode: String,
    pub wb_mode: String,
    pub focus_mode: String,
    /// `(action, raw body)` of every request that reached a service, in order.
    pub requests: Vec<(String, String)>,
    pub auth_failures: u32,
    /// Answer the next authenticated request with a SOAP fault carrying this text.
    pub fault_next: Option<String>,
    /// Close the connection on the next request without answering.
    pub drop_next: bool,
    /// Wait this long before answering.
    pub delay: Duration,
    nonces: HashSet<String>,
    next_token: u32,
}

impl State {
    fn new() -> State {
        let v = |k: &str, x: f32| (k.to_string(), x);
        State {
            user: "admin".into(),
            password: "secret".into(),
            require_auth: true,
            clock_skew: 0,
            has_ptz: true,
            has_imaging: true,
            pan: 0.0,
            tilt: 0.0,
            zoom: 0.0,
            velocity: (0.0, 0.0, 0.0),
            presets: vec![],
            values: [
                v("Brightness", 50.0),
                v("ColorSaturation", 50.0),
                v("Contrast", 50.0),
                v("Sharpness", 50.0),
                v("ExposureTime", 20.0),
                v("Gain", 0.0),
                v("Iris", 0.0),
                v("CrGain", 128.0),
                v("CbGain", 128.0),
            ]
            .into_iter()
            .collect(),
            exposure_mode: "AUTO".into(),
            wb_mode: "AUTO".into(),
            focus_mode: "AUTO".into(),
            requests: vec![],
            auth_failures: 0,
            fault_next: None,
            drop_next: false,
            delay: Duration::ZERO,
            nonces: HashSet::new(),
            next_token: 1,
        }
    }

    /// Integrate speed moves (full speed crosses the range in 4 s).
    pub fn advance(&mut self, dt: f32) {
        self.pan = (self.pan + self.velocity.0 * dt / 2.0).clamp(-1.0, 1.0);
        self.tilt = (self.tilt + self.velocity.1 * dt / 2.0).clamp(-1.0, 1.0);
        self.zoom = (self.zoom + self.velocity.2 * dt / 4.0).clamp(0.0, 1.0);
    }

    pub fn actions(&self) -> Vec<&str> {
        self.requests.iter().map(|(a, _)| a.as_str()).collect()
    }
}

pub struct SimOnvif {
    pub port: u16,
    pub state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl SimOnvif {
    pub fn start() -> SimOnvif {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        l.set_nonblocking(true).expect("nonblocking");
        let port = l.local_addr().expect("addr").port();
        let state = Arc::new(Mutex::new(State::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        let handle = std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let st = st.clone();
                        std::thread::spawn(move || serve(s, st, port));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        SimOnvif {
            port,
            state,
            stop,
            handle: Some(handle),
        }
    }

    pub fn device_url(&self) -> String {
        format!("http://127.0.0.1:{}/onvif/device_service", self.port)
    }
}

impl Drop for SimOnvif {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn read_request(s: &mut TcpStream) -> Option<String> {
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
            let len = head
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            while buf.len() < p + 4 + len {
                let n = s.read(&mut chunk).ok()?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            return Some(String::from_utf8_lossy(&buf[p + 4..]).into_owned());
        }
    }
}

fn respond(s: &mut TcpStream, status: &str, body: &str) {
    let r = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(r.as_bytes());
}

fn fault(code: &str, text: &str) -> String {
    envelope(
        "",
        &format!(
            "<s:Fault><s:Code><s:Value>s:Sender</s:Value><s:Subcode><s:Value>{code}</s:Value></s:Subcode></s:Code><s:Reason><s:Text xml:lang=\"en\">{}</s:Text></s:Reason></s:Fault>",
            escape(text)
        ),
    )
}

fn check_auth(st: &mut State, root: &Node) -> bool {
    let Some(tok) = root.find("UsernameToken") else {
        return false;
    };
    let (Some(user), Some(digest), Some(nonce_b64), Some(created)) = (
        tok.text_of("Username"),
        tok.text_of("Password"),
        tok.text_of("Nonce"),
        tok.text_of("Created"),
    ) else {
        return false;
    };
    let Ok(nonce) = base64::engine::general_purpose::STANDARD.decode(nonce_b64) else {
        return false;
    };
    if user != st.user || digest != password_digest(&nonce, created, &st.password) {
        return false;
    }
    let Some(t) = parse_utc(created) else {
        return false;
    };
    if (t - (now() + st.clock_skew)).abs() > 300 {
        return false;
    }
    st.nonces.insert(nonce_b64.to_string())
}

fn serve(mut s: TcpStream, state: Arc<Mutex<State>>, port: u16) {
    let Some(body) = read_request(&mut s) else {
        return;
    };
    let delay = state.lock().map_or(Duration::ZERO, |g| g.delay);
    std::thread::sleep(delay);
    let Ok(mut st) = state.lock() else { return };
    if std::mem::take(&mut st.drop_next) {
        return;
    }
    let Ok(root) = xml::parse(&body) else {
        respond(
            &mut s,
            "400 Bad Request",
            &fault("ter:InvalidArgVal", "malformed XML"),
        );
        return;
    };
    let Some(action_node) = root.find("Body").and_then(|b| b.children.first()) else {
        respond(
            &mut s,
            "400 Bad Request",
            &fault("ter:InvalidArgVal", "no body"),
        );
        return;
    };
    let action = action_node.name.clone();
    let open = action == "GetSystemDateAndTime";
    if st.require_auth && !open && !check_auth(&mut st, &root) {
        st.auth_failures += 1;
        respond(
            &mut s,
            "400 Bad Request",
            &fault("ter:NotAuthorized", "Sender not authorized"),
        );
        return;
    }
    st.requests.push((action.clone(), body.clone()));
    if let Some(text) = st.fault_next.take() {
        respond(
            &mut s,
            "500 Internal Server Error",
            &fault("ter:Action", &text),
        );
        return;
    }
    let base = format!("http://127.0.0.1:{port}");
    match handle(&mut st, &action, action_node, &base) {
        Ok(b) => respond(&mut s, "200 OK", &envelope("", &b)),
        Err((code, text)) => respond(&mut s, "500 Internal Server Error", &fault(code, &text)),
    }
}

fn num(n: &Node, name: &str) -> Option<f32> {
    n.find(name).and_then(|x| x.text.trim().parse().ok())
}

fn range_xml(name: &str, lo: f32, hi: f32) -> String {
    format!("<{name}><Min>{lo}</Min><Max>{hi}</Max></{name}>")
}

fn handle(
    st: &mut State,
    action: &str,
    a: &Node,
    base: &str,
) -> std::result::Result<String, (&'static str, String)> {
    let bad = |t: &str| ("ter:InvalidArgVal", t.to_string());
    let attr = |n: Option<&Node>, k: &str| {
        n.and_then(|n| n.attr(k))
            .and_then(|s| s.parse::<f32>().ok())
    };
    match action {
        "GetSystemDateAndTime" => {
            let t = now() + st.clock_skew;
            let (y, m, d) = civil_from_days(t.div_euclid(86_400));
            let rem = t.rem_euclid(86_400);
            Ok(format!("<tds:GetSystemDateAndTimeResponse xmlns:tds=\"{NS_DEVICE}\"><tds:SystemDateAndTime><tt:UTCDateTime xmlns:tt=\"{NS_SCHEMA}\"><tt:Time><tt:Hour>{}</tt:Hour><tt:Minute>{}</tt:Minute><tt:Second>{}</tt:Second></tt:Time><tt:Date><tt:Year>{y}</tt:Year><tt:Month>{m}</tt:Month><tt:Day>{d}</tt:Day></tt:Date></tt:UTCDateTime></tds:SystemDateAndTime></tds:GetSystemDateAndTimeResponse>", rem / 3600, rem % 3600 / 60, rem % 60))
        }
        "GetCapabilities" => {
            let ptz = if st.has_ptz { format!("<tt:PTZ><tt:XAddr>{base}/onvif/ptz</tt:XAddr></tt:PTZ>") } else { String::new() };
            let img = if st.has_imaging { format!("<tt:Imaging><tt:XAddr>{base}/onvif/imaging</tt:XAddr></tt:Imaging>") } else { String::new() };
            Ok(format!("<tds:GetCapabilitiesResponse xmlns:tds=\"{NS_DEVICE}\" xmlns:tt=\"{NS_SCHEMA}\"><tds:Capabilities><tt:Media><tt:XAddr>{base}/onvif/media</tt:XAddr></tt:Media>{ptz}{img}</tds:Capabilities></tds:GetCapabilitiesResponse>"))
        }
        "GetProfiles" => {
            let ptz = if st.has_ptz { "<tt:PTZConfiguration token=\"ptzcfg1\"><tt:Name>ptz</tt:Name></tt:PTZConfiguration>" } else { "" };
            Ok(format!("<trt:GetProfilesResponse xmlns:trt=\"{NS_MEDIA}\" xmlns:tt=\"{NS_SCHEMA}\"><trt:Profiles token=\"profile_1\" fixed=\"true\"><tt:Name>main</tt:Name><tt:VideoSourceConfiguration token=\"vsc1\"><tt:Name>vs</tt:Name><tt:SourceToken>VideoSource_1</tt:SourceToken></tt:VideoSourceConfiguration>{ptz}</trt:Profiles></trt:GetProfilesResponse>"))
        }
        "ContinuousMove" => {
            let v = a.find("Velocity").ok_or_else(|| bad("no velocity"))?;
            let pt = v.find("PanTilt");
            st.velocity = (attr(pt, "x").unwrap_or(0.0), attr(pt, "y").unwrap_or(0.0), attr(v.find("Zoom"), "x").unwrap_or(0.0));
            Ok(format!("<tptz:ContinuousMoveResponse xmlns:tptz=\"{NS_PTZ}\"/>"))
        }
        "Stop" => {
            st.velocity = (0.0, 0.0, 0.0);
            Ok(format!("<tptz:StopResponse xmlns:tptz=\"{NS_PTZ}\"/>"))
        }
        "AbsoluteMove" => {
            let p = a.find("Position").ok_or_else(|| bad("no position"))?;
            let (pt, z) = (p.find("PanTilt"), p.find("Zoom"));
            let (x, y, zz) = (
                attr(pt, "x").unwrap_or(st.pan),
                attr(pt, "y").unwrap_or(st.tilt),
                attr(z, "x").unwrap_or(st.zoom),
            );
            if !(-1.0..=1.0).contains(&x) || !(-1.0..=1.0).contains(&y) || !(0.0..=1.0).contains(&zz) {
                return Err(bad("position out of range"));
            }
            st.velocity = (0.0, 0.0, 0.0);
            (st.pan, st.tilt, st.zoom) = (x, y, zz);
            Ok(format!("<tptz:AbsoluteMoveResponse xmlns:tptz=\"{NS_PTZ}\"/>"))
        }
        "GetStatus" => Ok(format!(
            "<tptz:GetStatusResponse xmlns:tptz=\"{NS_PTZ}\" xmlns:tt=\"{NS_SCHEMA}\"><tptz:PTZStatus><tt:Position><tt:PanTilt x=\"{}\" y=\"{}\"/><tt:Zoom x=\"{}\"/></tt:Position><tt:MoveStatus><tt:PanTilt>IDLE</tt:PanTilt></tt:MoveStatus></tptz:PTZStatus></tptz:GetStatusResponse>",
            st.pan, st.tilt, st.zoom
        )),
        "SetPreset" => {
            let name = a.text_of("PresetName").unwrap_or("").to_string();
            let pose = Pose { pan: st.pan, tilt: st.tilt, zoom: st.zoom };
            let token = match a.text_of("PresetToken") {
                Some(t) => {
                    let t = t.to_string();
                    let e = st.presets.iter_mut().find(|p| p.0 == t).ok_or_else(|| bad("unknown preset token"))?;
                    e.1 = name;
                    e.2 = pose;
                    t
                }
                None => {
                    let t = format!("P{}", st.next_token);
                    st.next_token += 1;
                    st.presets.push((t.clone(), name, pose));
                    t
                }
            };
            Ok(format!("<tptz:SetPresetResponse xmlns:tptz=\"{NS_PTZ}\"><tptz:PresetToken>{token}</tptz:PresetToken></tptz:SetPresetResponse>"))
        }
        "GotoPreset" => {
            let t = a.text_of("PresetToken").ok_or_else(|| bad("no preset token"))?;
            let p = st.presets.iter().find(|p| p.0 == t).map(|p| p.2).ok_or_else(|| bad("unknown preset token"))?;
            (st.pan, st.tilt, st.zoom) = (p.pan, p.tilt, p.zoom);
            st.velocity = (0.0, 0.0, 0.0);
            Ok(format!("<tptz:GotoPresetResponse xmlns:tptz=\"{NS_PTZ}\"/>"))
        }
        "GetPresets" => {
            let list: String = st
                .presets
                .iter()
                .map(|(t, n, _)| format!("<tptz:Preset token=\"{t}\"><tt:Name>{}</tt:Name></tptz:Preset>", escape(n)))
                .collect();
            Ok(format!("<tptz:GetPresetsResponse xmlns:tptz=\"{NS_PTZ}\" xmlns:tt=\"{NS_SCHEMA}\">{list}</tptz:GetPresetsResponse>"))
        }
        "GetOptions" => Ok(format!(
            "<timg:GetOptionsResponse xmlns:timg=\"{NS_IMG}\"><timg:ImagingOptions>{}{}{}{}<Exposure><Mode>AUTO</Mode><Mode>MANUAL</Mode>{}{}{}</Exposure><WhiteBalance><Mode>AUTO</Mode><Mode>MANUAL</Mode>{}{}</WhiteBalance><Focus><AutoFocusModes>AUTO</AutoFocusModes><AutoFocusModes>MANUAL</AutoFocusModes></Focus></timg:ImagingOptions></timg:GetOptionsResponse>",
            range_xml("Brightness", 0.0, 100.0),
            range_xml("ColorSaturation", 0.0, 100.0),
            range_xml("Contrast", 0.0, 100.0),
            range_xml("Sharpness", 0.0, 100.0),
            range_xml("ExposureTime", 1.0, 40.0),
            range_xml("Gain", 0.0, 30.0),
            range_xml("Iris", 0.0, 20.0),
            range_xml("YrGain", 0.0, 255.0),
            range_xml("YbGain", 0.0, 255.0)
        )),
        "GetImagingSettings" => {
            let v = |k: &str| st.values.get(k).copied().unwrap_or(0.0);
            Ok(format!(
                "<timg:GetImagingSettingsResponse xmlns:timg=\"{NS_IMG}\" xmlns:tt=\"{NS_SCHEMA}\"><timg:ImagingSettings><tt:Brightness>{}</tt:Brightness><tt:ColorSaturation>{}</tt:ColorSaturation><tt:Contrast>{}</tt:Contrast><tt:Sharpness>{}</tt:Sharpness><tt:Exposure><tt:Mode>{}</tt:Mode><tt:ExposureTime>{}</tt:ExposureTime><tt:Gain>{}</tt:Gain><tt:Iris>{}</tt:Iris></tt:Exposure><tt:WhiteBalance><tt:Mode>{}</tt:Mode><tt:CrGain>{}</tt:CrGain><tt:CbGain>{}</tt:CbGain></tt:WhiteBalance><tt:Focus><tt:AutoFocusMode>{}</tt:AutoFocusMode></tt:Focus></timg:ImagingSettings></timg:GetImagingSettingsResponse>",
                v("Brightness"), v("ColorSaturation"), v("Contrast"), v("Sharpness"), st.exposure_mode, v("ExposureTime"), v("Gain"), v("Iris"), st.wb_mode, v("CrGain"), v("CbGain"), st.focus_mode
            ))
        }
        "SetImagingSettings" => {
            let s = a.find("ImagingSettings").ok_or_else(|| bad("no settings"))?;
            let limits: [(&str, f32, f32); 9] = [
                ("Brightness", 0.0, 100.0),
                ("ColorSaturation", 0.0, 100.0),
                ("Contrast", 0.0, 100.0),
                ("Sharpness", 0.0, 100.0),
                ("ExposureTime", 1.0, 40.0),
                ("Gain", 0.0, 30.0),
                ("Iris", 0.0, 20.0),
                ("CrGain", 0.0, 255.0),
                ("CbGain", 0.0, 255.0),
            ];
            for (k, lo, hi) in limits {
                if let Some(v) = num(s, k) {
                    if !(lo..=hi).contains(&v) {
                        return Err(bad(&format!("{k} out of range")));
                    }
                    st.values.insert(k.to_string(), v);
                }
            }
            if let Some(m) = s.find("Exposure").and_then(|e| e.text_of("Mode")) {
                st.exposure_mode = m.to_string();
            }
            if let Some(m) = s.find("WhiteBalance").and_then(|e| e.text_of("Mode")) {
                st.wb_mode = m.to_string();
            }
            if let Some(m) = s.find("Focus").and_then(|e| e.text_of("AutoFocusMode")) {
                st.focus_mode = m.to_string();
            }
            Ok(format!("<timg:SetImagingSettingsResponse xmlns:timg=\"{NS_IMG}\"/>"))
        }
        other => Err(("ter:ActionNotSupported", format!("{other} is not implemented"))),
    }
}
