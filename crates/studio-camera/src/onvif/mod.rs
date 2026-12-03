//! ONVIF control: PTZ and imaging over SOAP with WS-Security (UsernameToken, password digest).
//!
//! The camera is found through its device-service address (`onvif_xaddr`, from discovery or
//! "add by address"); this module asks it where its PTZ and imaging services are, picks a media
//! profile, and then drives them. Plain HTTP only here ([`HttpTransport`]); a TLS transport can be
//! supplied through [`SoapTransport`]. [`sim`] is an ONVIF server for tests.

pub mod sim;
pub mod xml;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use sha1::{Digest, Sha1};

use crate::control::*;
use xml::{escape, Node};

pub const NS_SOAP: &str = "http://www.w3.org/2003/05/soap-envelope";
pub const NS_DEVICE: &str = "http://www.onvif.org/ver10/device/wsdl";
pub const NS_MEDIA: &str = "http://www.onvif.org/ver10/media/wsdl";
pub const NS_PTZ: &str = "http://www.onvif.org/ver20/ptz/wsdl";
pub const NS_IMG: &str = "http://www.onvif.org/ver20/imaging/wsdl";
pub const NS_SCHEMA: &str = "http://www.onvif.org/ver10/schema";
const WSSE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";
const WSU: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd";
const PW_DIGEST: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest";
const NONCE_ENC: &str = "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub user: String,
    pub password: String,
}

impl Credentials {
    /// From the `user:password` text kept in the secret store.
    pub fn parse(s: &str) -> Option<Credentials> {
        let (u, p) = s.split_once(':')?;
        Some(Credentials {
            user: u.into(),
            password: p.into(),
        })
    }
}

// ---- time ----

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `2026-12-02T10:30:00Z` for seconds since the Unix epoch.
pub fn format_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

pub fn parse_utc(s: &str) -> Option<i64> {
    let s = s.trim().trim_end_matches('Z');
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, m, dd) = (
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
        d.next()?.parse().ok()?,
    );
    let time = time.split('.').next()?;
    let mut t = time.split(':');
    let (h, mi, se): (i64, i64, i64) = (
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
        t.next()?.parse().ok()?,
    );
    Some(days_from_civil(y, m, dd) * 86_400 + h * 3600 + mi * 60 + se)
}

// ---- WS-Security ----

/// `Base64(SHA1(nonce + created + password))`, the UsernameToken password digest.
pub fn password_digest(nonce: &[u8], created: &str, password: &str) -> String {
    let mut h = Sha1::new();
    h.update(nonce);
    h.update(created.as_bytes());
    h.update(password.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

pub fn security_header(c: &Credentials, nonce: &[u8], created: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(nonce);
    format!(
        "<Security xmlns=\"{WSSE}\" xmlns:s=\"{NS_SOAP}\" s:mustUnderstand=\"1\"><UsernameToken><Username>{}</Username><Password Type=\"{PW_DIGEST}\">{}</Password><Nonce EncodingType=\"{NONCE_ENC}\">{b64}</Nonce><Created xmlns=\"{WSU}\">{created}</Created></UsernameToken></Security>",
        escape(&c.user),
        password_digest(nonce, created, &c.password),
    )
}

pub fn envelope(header: &str, body: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"{NS_SOAP}\"><s:Header>{header}</s:Header><s:Body>{body}</s:Body></s:Envelope>")
}

// ---- transport ----

pub trait SoapTransport: Send {
    /// POST a SOAP envelope; return the response body. A 401 is `Unauthorized`; a SOAP fault in a
    /// 500 reply is returned as the body for the caller to read.
    fn post(&mut self, url: &str, envelope: &str) -> Result<String>;
}

impl SoapTransport for Box<dyn SoapTransport> {
    fn post(&mut self, url: &str, envelope: &str) -> Result<String> {
        (**self).post(url, envelope)
    }
}

pub struct HttpTransport {
    pub timeout: Duration,
}

impl Default for HttpTransport {
    fn default() -> Self {
        HttpTransport {
            timeout: Duration::from_secs(5),
        }
    }
}

pub fn split_url(url: &str) -> Result<(String, String)> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        CamError::Io(format!(
            "only http:// ONVIF addresses are supported here, got {url}"
        ))
    })?;
    let (host, path) = rest
        .split_once('/')
        .map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let host = if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:80")
    };
    Ok((host, path))
}

impl SoapTransport for HttpTransport {
    fn post(&mut self, url: &str, envelope: &str) -> Result<String> {
        let (host, path) = split_url(url)?;
        let addr = host
            .to_socket_addrs()
            .map_err(|e| CamError::Io(e.to_string()))?
            .next()
            .ok_or_else(|| CamError::Io(format!("no address for {host}")))?;
        let mut s = TcpStream::connect_timeout(&addr, self.timeout)
            .map_err(|e| CamError::Io(e.to_string()))?;
        s.set_read_timeout(Some(self.timeout))
            .map_err(|e| CamError::Io(e.to_string()))?;
        s.set_write_timeout(Some(self.timeout))
            .map_err(|e| CamError::Io(e.to_string()))?;
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/soap+xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{envelope}",
            envelope.len()
        );
        s.write_all(req.as_bytes())
            .map_err(|e| CamError::Io(e.to_string()))?;
        let mut raw = Vec::new();
        match s.read_to_end(&mut raw) {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if raw.is_empty() {
                    return Err(CamError::Timeout);
                }
            }
            Err(e) => return Err(CamError::Io(e.to_string())),
        }
        parse_http_response(&raw)
    }
}

pub fn parse_http_response(raw: &[u8]) -> Result<String> {
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| CamError::Protocol("the camera's HTTP reply has no header end".into()))?;
    let head = String::from_utf8_lossy(&raw[..sep]).into_owned();
    let mut body = raw[sep + 4..].to_vec();
    let status: u16 = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| CamError::Protocol("no HTTP status".into()))?;
    if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        body = dechunk(&body)?;
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    match status {
        200..=299 => Ok(text),
        401 | 403 => Err(CamError::Unauthorized),
        400 | 500 if text.contains("Fault") => Ok(text),
        s => Err(CamError::Protocol(format!("HTTP {s} from the camera"))),
    }
}

pub(crate) fn dechunk(b: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let eol = b[i..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| CamError::Protocol("bad chunk".into()))?;
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[i..i + eol]).trim(), 16)
            .map_err(|_| CamError::Protocol("bad chunk size".into()))?;
        i += eol + 2;
        if size == 0 {
            return Ok(out);
        }
        if i + size > b.len() {
            return Err(CamError::Protocol("short chunk".into()));
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
}

// ---- the camera ----

pub struct OnvifCamera<T: SoapTransport> {
    t: T,
    device_url: String,
    creds: Option<Credentials>,
    ptz_url: Option<String>,
    imaging_url: Option<String>,
    profile: String,
    video_source: String,
    /// Camera clock minus ours, seconds (WS-Security wants the camera's idea of "now").
    clock_offset: i64,
    now: Box<dyn Fn() -> i64 + Send>,
    nonce: Box<dyn FnMut() -> Vec<u8> + Send>,
    presets: BTreeMap<u8, String>,
    options: Option<BTreeMap<Control, Capability>>,
    ptz_present: bool,
}

fn system_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(crate) fn random_nonce() -> Vec<u8> {
    use std::hash::{BuildHasher, Hasher};
    let mut out = Vec::with_capacity(16);
    for i in 0..2u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(
            i ^ SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64),
        );
        out.extend_from_slice(&h.finish().to_le_bytes());
    }
    out
}

impl<T: SoapTransport> OnvifCamera<T> {
    /// Connect through the device-service address. Reads the camera's clock, finds the PTZ and
    /// imaging services and a media profile.
    pub fn connect(t: T, device_url: &str, creds: Option<Credentials>) -> Result<OnvifCamera<T>> {
        let mut c = OnvifCamera {
            t,
            device_url: device_url.to_string(),
            creds,
            ptz_url: None,
            imaging_url: None,
            profile: String::new(),
            video_source: String::new(),
            clock_offset: 0,
            now: Box::new(system_now),
            nonce: Box::new(random_nonce),
            presets: BTreeMap::new(),
            options: None,
            ptz_present: false,
        };
        c.discover()?;
        Ok(c)
    }

    /// For tests: a fixed clock and nonce.
    pub fn with_clock(mut self, now: impl Fn() -> i64 + Send + 'static) -> Self {
        self.now = Box::new(now);
        self
    }

    pub fn with_nonce(mut self, n: impl FnMut() -> Vec<u8> + Send + 'static) -> Self {
        self.nonce = Box::new(n);
        self
    }

    fn call(&mut self, url: &str, body: &str, auth: bool) -> Result<Node> {
        let header = match (&self.creds, auth) {
            (Some(c), true) => {
                let created = format_utc((self.now)() + self.clock_offset);
                security_header(c, &(self.nonce)(), &created)
            }
            _ => String::new(),
        };
        let reply = self.t.post(url, &envelope(&header, body))?;
        let tree =
            xml::parse(&reply).map_err(|e| CamError::Protocol(format!("unreadable reply: {e}")))?;
        if let Some(f) = tree.find("Fault") {
            let reason = f.text_of("Text").unwrap_or("fault").to_string();
            let code = f
                .find("Subcode")
                .and_then(|s| s.text_of("Value"))
                .unwrap_or_default()
                .to_string();
            if code.contains("NotAuthorized")
                || reason.to_ascii_lowercase().contains("not authorized")
                || reason
                    .to_ascii_lowercase()
                    .contains("sender not authorized")
            {
                return Err(CamError::Unauthorized);
            }
            return Err(CamError::Rejected(reason));
        }
        Ok(tree)
    }

    fn discover(&mut self) -> Result<()> {
        let url = self.device_url.clone();
        // The clock first, unauthenticated, so the signed requests carry the camera's time.
        let t = self.call(
            &url,
            &format!("<GetSystemDateAndTime xmlns=\"{NS_DEVICE}\"/>"),
            false,
        )?;
        if let Some(u) = t.find("UTCDateTime") {
            let g = |p: &str, n: &str| {
                u.find(p)
                    .and_then(|x| x.text_of(n))
                    .and_then(|v| v.parse::<i64>().ok())
            };
            if let (Some(h), Some(mi), Some(s), Some(y), Some(mo), Some(d)) = (
                g("Time", "Hour"),
                g("Time", "Minute"),
                g("Time", "Second"),
                g("Date", "Year"),
                g("Date", "Month"),
                g("Date", "Day"),
            ) {
                self.clock_offset =
                    days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s - (self.now)();
            }
        }
        let caps = self.call(
            &url,
            &format!(
                "<GetCapabilities xmlns=\"{NS_DEVICE}\"><Category>All</Category></GetCapabilities>"
            ),
            true,
        )?;
        let xaddr = |svc: &str| {
            caps.find(svc)
                .and_then(|n| n.text_of("XAddr"))
                .map(str::to_string)
        };
        self.ptz_url = xaddr("PTZ");
        self.imaging_url = xaddr("Imaging");
        let media = xaddr("Media").unwrap_or_else(|| url.clone());
        let profiles = self.call(
            &media,
            &format!("<GetProfiles xmlns=\"{NS_MEDIA}\"/>"),
            true,
        )?;
        let mut all = Vec::new();
        profiles.find_all("Profiles", &mut all);
        let pick = all
            .iter()
            .find(|p| p.find("PTZConfiguration").is_some())
            .or_else(|| all.first());
        let p =
            pick.ok_or_else(|| CamError::Protocol("the camera lists no media profile".into()))?;
        self.profile = p
            .attr("token")
            .ok_or_else(|| CamError::Protocol("profile without a token".into()))?
            .to_string();
        self.ptz_present = self.ptz_url.is_some() && p.find("PTZConfiguration").is_some();
        self.video_source = p
            .find("VideoSourceConfiguration")
            .and_then(|v| v.text_of("SourceToken").map(str::to_string))
            .unwrap_or_default();
        Ok(())
    }

    pub fn profile_token(&self) -> &str {
        &self.profile
    }

    fn ptz(&mut self, body: &str) -> Result<Node> {
        let url = self
            .ptz_url
            .clone()
            .filter(|_| self.ptz_present)
            .ok_or(CamError::Unsupported("pan/tilt/zoom"))?;
        self.call(&url, body, true)
    }

    fn imaging(&mut self, body: &str) -> Result<Node> {
        let url = self
            .imaging_url
            .clone()
            .filter(|_| !self.video_source.is_empty())
            .ok_or(CamError::Unsupported("image settings"))?;
        self.call(&url, body, true)
    }

    fn load_options(&mut self) -> Result<BTreeMap<Control, Capability>> {
        if let Some(o) = &self.options {
            return Ok(o.clone());
        }
        let mut map = BTreeMap::new();
        if self.imaging_url.is_some() && !self.video_source.is_empty() {
            let vs = escape(&self.video_source.clone());
            let o = self.imaging(&format!("<GetOptions xmlns=\"{NS_IMG}\"><VideoSourceToken>{vs}</VideoSourceToken></GetOptions>"))?;
            let rng = |n: &Node, name: &str| -> Option<Range> {
                let r = n.find(name)?;
                let (min, max) = (
                    r.text_of("Min")?.parse().ok()?,
                    r.text_of("Max")?.parse().ok()?,
                );
                Some(Range {
                    min,
                    max,
                    step: 0.0,
                    default: min,
                })
            };
            let simple = [
                (Control::Brightness, "Brightness"),
                (Control::Saturation, "ColorSaturation"),
                (Control::Contrast, "Contrast"),
                (Control::Sharpness, "Sharpness"),
            ];
            for (c, n) in simple {
                if let Some(r) = rng(&o, n) {
                    map.insert(
                        c,
                        Capability {
                            range: r,
                            auto: false,
                        },
                    );
                }
            }
            if let Some(e) = o.find("Exposure") {
                let auto = e.find("Mode").is_some();
                for (c, n) in [
                    (Control::Exposure, "ExposureTime"),
                    (Control::Gain, "Gain"),
                    (Control::Iris, "Iris"),
                ] {
                    if let Some(r) = rng(e, n) {
                        map.insert(c, Capability { range: r, auto });
                    }
                }
            }
            if let Some(w) = o.find("WhiteBalance") {
                for (c, n) in [
                    (Control::WbRedGain, "YrGain"),
                    (Control::WbBlueGain, "YbGain"),
                ] {
                    if let Some(r) = rng(w, n) {
                        map.insert(
                            c,
                            Capability {
                                range: r,
                                auto: true,
                            },
                        );
                    }
                }
            }
            if let Some(f) = o.find("Focus") {
                if f.find("AutoFocusModes").is_some() {
                    map.insert(
                        Control::Focus,
                        Capability {
                            range: Range {
                                min: 0.0,
                                max: 1.0,
                                step: 0.0,
                                default: 0.0,
                            },
                            auto: true,
                        },
                    );
                }
            }
        }
        self.options = Some(map.clone());
        Ok(map)
    }

    fn settings(&mut self) -> Result<Node> {
        let vs = escape(&self.video_source.clone());
        self.imaging(&format!("<GetImagingSettings xmlns=\"{NS_IMG}\"><VideoSourceToken>{vs}</VideoSourceToken></GetImagingSettings>"))
    }

    fn set_imaging(&mut self, inner: &str) -> Result<()> {
        let vs = escape(&self.video_source.clone());
        self.imaging(&format!(
            "<SetImagingSettings xmlns=\"{NS_IMG}\"><VideoSourceToken>{vs}</VideoSourceToken><ImagingSettings>{inner}</ImagingSettings><ForcePersistence>false</ForcePersistence></SetImagingSettings>"
        ))
        .map(|_| ())
    }

    fn mode_xml(c: Control, auto: bool) -> Option<String> {
        let m = |on| if on { "AUTO" } else { "MANUAL" };
        Some(match c {
            Control::Exposure | Control::Iris | Control::Gain => {
                format!(
                    "<Exposure xmlns=\"{NS_SCHEMA}\"><Mode>{}</Mode></Exposure>",
                    m(auto)
                )
            }
            Control::WbRedGain | Control::WbBlueGain | Control::WhiteBalance => {
                format!(
                    "<WhiteBalance xmlns=\"{NS_SCHEMA}\"><Mode>{}</Mode></WhiteBalance>",
                    m(auto)
                )
            }
            Control::Focus => format!(
                "<Focus xmlns=\"{NS_SCHEMA}\"><AutoFocusMode>{}</AutoFocusMode></Focus>",
                m(auto)
            ),
            _ => return None,
        })
    }
}

fn vec_xml(pan: f32, tilt: f32, zoom: f32) -> String {
    format!(
        "<PanTilt xmlns=\"{NS_SCHEMA}\" x=\"{pan:.4}\" y=\"{tilt:.4}\"/><Zoom xmlns=\"{NS_SCHEMA}\" x=\"{zoom:.4}\"/>"
    )
}

impl<T: SoapTransport> CameraControl for OnvifCamera<T> {
    fn name(&self) -> String {
        format!("ONVIF {}", self.device_url)
    }

    fn capabilities(&mut self) -> Result<Caps> {
        let controls = self.load_options()?;
        let ptz = if self.ptz_present {
            PtzCaps {
                pan_tilt: true,
                zoom: true,
                velocity: true,
                absolute: true,
                presets: 255,
            }
        } else {
            PtzCaps::default()
        };
        Ok(Caps { controls, ptz })
    }

    fn get(&mut self, c: Control) -> Result<Reading> {
        let s = self.settings()?;
        let (name, mode_parent) = match c {
            Control::Brightness => ("Brightness", None),
            Control::Saturation => ("ColorSaturation", None),
            Control::Contrast => ("Contrast", None),
            Control::Sharpness => ("Sharpness", None),
            Control::Exposure => ("ExposureTime", Some("Exposure")),
            Control::Gain => ("Gain", Some("Exposure")),
            Control::Iris => ("Iris", Some("Exposure")),
            Control::WbRedGain => ("CrGain", Some("WhiteBalance")),
            Control::WbBlueGain => ("CbGain", Some("WhiteBalance")),
            Control::Focus => ("DefaultSpeed", Some("Focus")),
            other => return Err(CamError::Unsupported(other.label())),
        };
        let value = s
            .text_of(name)
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.0);
        let auto = mode_parent
            .and_then(|p| s.find(p))
            .and_then(|p| p.text_of("Mode").or_else(|| p.text_of("AutoFocusMode")))
            .is_some_and(|m| m.eq_ignore_ascii_case("AUTO"));
        Ok(Reading { value, auto })
    }

    fn set(&mut self, c: Control, value: f32) -> Result<()> {
        let caps = self.load_options()?;
        let cap = caps.get(&c).ok_or(CamError::Unsupported(c.label()))?;
        if !cap.range.contains(value) {
            return Err(CamError::OutOfRange {
                what: c.label(),
                min: cap.range.min,
                max: cap.range.max,
                got: value,
            });
        }
        let xml = match c {
            Control::Brightness => format!("<Brightness xmlns=\"{NS_SCHEMA}\">{value}</Brightness>"),
            Control::Saturation => format!("<ColorSaturation xmlns=\"{NS_SCHEMA}\">{value}</ColorSaturation>"),
            Control::Contrast => format!("<Contrast xmlns=\"{NS_SCHEMA}\">{value}</Contrast>"),
            Control::Sharpness => format!("<Sharpness xmlns=\"{NS_SCHEMA}\">{value}</Sharpness>"),
            Control::Exposure | Control::Gain | Control::Iris => {
                let tag = match c {
                    Control::Exposure => "ExposureTime",
                    Control::Gain => "Gain",
                    _ => "Iris",
                };
                format!("<Exposure xmlns=\"{NS_SCHEMA}\"><Mode>MANUAL</Mode><{tag}>{value}</{tag}></Exposure>")
            }
            Control::WbRedGain => format!("<WhiteBalance xmlns=\"{NS_SCHEMA}\"><Mode>MANUAL</Mode><CrGain>{value}</CrGain></WhiteBalance>"),
            Control::WbBlueGain => format!("<WhiteBalance xmlns=\"{NS_SCHEMA}\"><Mode>MANUAL</Mode><CbGain>{value}</CbGain></WhiteBalance>"),
            other => return Err(CamError::Unsupported(other.label())),
        };
        self.set_imaging(&xml)
    }

    fn set_auto(&mut self, c: Control, on: bool) -> Result<()> {
        let caps = self.load_options()?;
        if !caps.get(&c).is_some_and(|k| k.auto) {
            return Err(CamError::Unsupported("auto"));
        }
        let xml = Self::mode_xml(c, on).ok_or(CamError::Unsupported("auto"))?;
        self.set_imaging(&xml)
    }

    fn ptz_velocity(&mut self, pan: f32, tilt: f32, zoom: f32) -> Result<()> {
        let tok = escape(&self.profile.clone());
        if pan == 0.0 && tilt == 0.0 && zoom == 0.0 {
            self.ptz(&format!("<Stop xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken><PanTilt>true</PanTilt><Zoom>true</Zoom></Stop>"))?;
        } else {
            let v = vec_xml(
                pan.clamp(-1.0, 1.0),
                tilt.clamp(-1.0, 1.0),
                zoom.clamp(-1.0, 1.0),
            );
            self.ptz(&format!("<ContinuousMove xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken><Velocity>{v}</Velocity></ContinuousMove>"))?;
        }
        Ok(())
    }

    fn ptz_goto(&mut self, p: Pose) -> Result<()> {
        let tok = escape(&self.profile.clone());
        let v = vec_xml(
            p.pan.clamp(-1.0, 1.0),
            p.tilt.clamp(-1.0, 1.0),
            p.zoom.clamp(0.0, 1.0),
        );
        self.ptz(&format!("<AbsoluteMove xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken><Position>{v}</Position></AbsoluteMove>"))?;
        Ok(())
    }

    fn ptz_position(&mut self) -> Result<Pose> {
        let tok = escape(&self.profile.clone());
        let r = self.ptz(&format!(
            "<GetStatus xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken></GetStatus>"
        ))?;
        let pos = r
            .find("Position")
            .ok_or_else(|| CamError::Protocol("no position in the status".into()))?;
        let num = |n: &Node, a: &str| n.attr(a).and_then(|v| v.parse::<f32>().ok());
        let pt = pos.find("PanTilt");
        let z = pos.find("Zoom");
        Ok(Pose {
            pan: pt.and_then(|n| num(n, "x")).unwrap_or(0.0),
            tilt: pt.and_then(|n| num(n, "y")).unwrap_or(0.0),
            zoom: z.and_then(|n| num(n, "x")).unwrap_or(0.0),
        })
    }

    fn preset_store(&mut self, slot: u8) -> Result<()> {
        let tok = escape(&self.profile.clone());
        let existing = self.presets.get(&slot).cloned();
        let name = format!("se-{slot}");
        let tk = existing
            .map(|t| format!("<PresetToken>{}</PresetToken>", escape(&t)))
            .unwrap_or_default();
        let r = self.ptz(&format!("<SetPreset xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken><PresetName>{name}</PresetName>{tk}</SetPreset>"))?;
        let token = r
            .text_of("PresetToken")
            .ok_or_else(|| CamError::Protocol("no preset token in the reply".into()))?
            .to_string();
        self.presets.insert(slot, token);
        Ok(())
    }

    fn preset_recall(&mut self, slot: u8) -> Result<()> {
        let tok = escape(&self.profile.clone());
        let token = match self.presets.get(&slot) {
            Some(t) => t.clone(),
            None => {
                // Learn presets made earlier (by us in a previous run) from the camera's list.
                let r = self.ptz(&format!("<GetPresets xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken></GetPresets>"))?;
                let mut list = Vec::new();
                r.find_all("Preset", &mut list);
                for p in list {
                    if let (Some(t), Some(n)) = (p.attr("token"), p.text_of("Name")) {
                        if let Some(s) = n.strip_prefix("se-").and_then(|s| s.parse::<u8>().ok()) {
                            self.presets.insert(s, t.to_string());
                        }
                    }
                }
                self.presets
                    .get(&slot)
                    .cloned()
                    .ok_or_else(|| CamError::Rejected(format!("preset {slot} is empty")))?
            }
        };
        self.ptz(&format!("<GotoPreset xmlns=\"{NS_PTZ}\"><ProfileToken>{tok}</ProfileToken><PresetToken>{}</PresetToken></GotoPreset>", escape(&token)))?;
        Ok(())
    }
}
