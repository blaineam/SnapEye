//! Making a camera back end from what a setup form gives: `{type, address | device, name, user,
//! password | credential_account, profile}`. Used by the `cam_add` press on the camera surface.

use serde_json::Value;

use crate::control::CameraControl;
use crate::http::{Client, Http, TcpHttp};
use crate::onvif::{Credentials, HttpTransport, OnvifCamera, SoapTransport};
use crate::vendor::{builtin, dashboard_panel, detect, DashboardPanel, HttpCamera};
use crate::visca::{UdpTransport, ViscaCamera, UDP_PORT};

/// A camera ready to go into the rig.
pub struct NewCamera {
    pub name: String,
    /// `uvc`, `ip` or `ndi` (what the UI groups by).
    pub kind: &'static str,
    pub ctrl: Box<dyn CameraControl>,
    /// The camera's own web page, when it has one we know of.
    pub dashboard: Option<DashboardPanel>,
}

/// Looks up `user:password` for a credential-store account (the host wraps the OS store).
pub type CredentialLookup = Box<dyn Fn(&str) -> Option<String> + Send>;

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

fn credentials(arg: &Value, lookup: &CredentialLookup) -> Option<Credentials> {
    if let Some(acct) = s(arg, "credential_account") {
        return lookup(acct).and_then(|c| Credentials::parse(&c));
    }
    Some(Credentials {
        user: s(arg, "user")?.to_string(),
        password: s(arg, "password").unwrap_or("").to_string(),
    })
}

fn base_url(address: &str) -> String {
    if address.starts_with("http://") || address.starts_with("https://") {
        address.trim_end_matches('/').to_string()
    } else {
        format!("http://{address}")
    }
}

/// How network requests are made: plain HTTP by default; the host supplies TLS-capable ones (with a
/// pinned certificate, from the descriptor's `tls_pin`, passed as the `tls_pin` field of the form).
pub type MakeHttp = Box<dyn Fn(Option<&str>) -> Box<dyn Http> + Send>;
pub type MakeSoap = Box<dyn Fn(Option<&str>) -> Box<dyn SoapTransport> + Send>;

pub struct Transports {
    pub http: MakeHttp,
    pub soap: MakeSoap,
}

impl Default for Transports {
    fn default() -> Self {
        Transports {
            http: Box::new(|_| Box::new(TcpHttp::default())),
            soap: Box::new(|_| Box::new(HttpTransport::default())),
        }
    }
}

/// The standard factory: VISCA over IP, ONVIF, vendor HTTP profiles (auto-detected unless `profile`
/// is given), Windows UVC, and plain digital zoom.
pub fn standard(
    lookup: CredentialLookup,
) -> impl FnMut(&Value) -> Result<NewCamera, String> + Send {
    standard_with(lookup, Transports::default())
}

/// As [`standard`], with the host's own transports (for HTTPS and certificate pinning).
pub fn standard_with(
    lookup: CredentialLookup,
    tr: Transports,
) -> impl FnMut(&Value) -> Result<NewCamera, String> + Send {
    move |arg: &Value| {
        let pin = s(arg, "tls_pin");
        let kind = s(arg, "type").ok_or("which kind of camera? (type)")?;
        let name = s(arg, "name");
        match kind {
            "visca" if s(arg, "serial").is_some() => {
                let port = s(arg, "serial").unwrap_or_default();
                let baud = arg.get("baud").and_then(Value::as_u64).unwrap_or(9600) as u32;
                let mut c = crate::serial::visca_serial(port, baud).map_err(|e| e.to_string())?;
                if let Some(a) = arg.get("visca_address").and_then(Value::as_u64) {
                    c = c.with_address(a.clamp(1, 7) as u8);
                }
                Ok(NewCamera {
                    name: name.unwrap_or(port).to_string(),
                    kind: "ip",
                    ctrl: Box::new(c),
                    dashboard: None,
                })
            }
            "visca" => {
                let addr = s(arg, "address").ok_or("give the camera's address")?;
                let (host, port) = match addr.rsplit_once(':') {
                    Some((h, p)) if p.parse::<u16>().is_ok() => (h, p.parse().unwrap_or(UDP_PORT)),
                    _ => (addr, UDP_PORT),
                };
                let t = UdpTransport::connect(host, port).map_err(|e| e.to_string())?;
                let mut c = ViscaCamera::new(t);
                if let Some(a) = arg.get("visca_address").and_then(Value::as_u64) {
                    c = c.with_address(a.clamp(1, 7) as u8);
                }
                Ok(NewCamera {
                    name: name.unwrap_or(addr).to_string(),
                    kind: "ip",
                    ctrl: Box::new(c),
                    dashboard: None,
                })
            }
            "onvif" => {
                let addr = s(arg, "xaddr")
                    .or_else(|| s(arg, "address"))
                    .ok_or("give the camera's address")?;
                let url = if addr.contains("/onvif/") {
                    addr.to_string()
                } else {
                    format!("{}/onvif/device_service", base_url(addr))
                };
                let c = OnvifCamera::connect((tr.soap)(pin), &url, credentials(arg, &lookup))
                    .map_err(|e| e.to_string())?;
                let host_base = url.split("/onvif/").next().unwrap_or(&url).to_string();
                let mut probe = Client::new((tr.http)(pin), credentials(arg, &lookup));
                let panel = dashboard_panel(
                    &mut probe,
                    &host_base,
                    "/",
                    name.unwrap_or(addr),
                    s(arg, "credential_account"),
                );
                Ok(NewCamera {
                    name: name.unwrap_or(addr).to_string(),
                    kind: "ip",
                    ctrl: Box::new(c),
                    dashboard: Some(panel),
                })
            }
            "vendor" => {
                let addr = s(arg, "address").ok_or("give the camera's address")?;
                let base = base_url(addr);
                let mut client = Client::new((tr.http)(pin), credentials(arg, &lookup));
                let profiles = builtin();
                let profile = match s(arg, "profile") {
                    Some(id) => profiles.into_iter().find(|p| p.id == id).ok_or_else(|| format!("no camera profile called '{id}'"))?,
                    None => detect(&mut client, &base, &profiles)
                        .map_err(|e| e.to_string())?
                        .ok_or("this camera's brand is not recognised; try ONVIF, or open its own dashboard")?,
                };
                let label = profile.name.clone();
                let panel = dashboard_panel(
                    &mut client,
                    &base,
                    &profile.dashboard,
                    &label,
                    s(arg, "credential_account"),
                );
                Ok(NewCamera {
                    name: name.map_or(label, str::to_string),
                    kind: "ip",
                    ctrl: Box::new(HttpCamera::new(client, &base, profile)),
                    dashboard: Some(panel),
                })
            }
            "uvc" => {
                #[cfg(windows)]
                {
                    let c = crate::uvc::win::WinUvc::open(s(arg, "device"))
                        .map_err(|e| e.to_string())?;
                    Ok(NewCamera {
                        name: name.or(s(arg, "device")).unwrap_or("Webcam").to_string(),
                        kind: "uvc",
                        ctrl: Box::new(c),
                        dashboard: None,
                    })
                }
                #[cfg(target_os = "linux")]
                {
                    let dev = s(arg, "device").unwrap_or("/dev/video0");
                    let c = crate::v4l2::dev::open(dev).map_err(|e| e.to_string())?;
                    Ok(NewCamera {
                        name: name.unwrap_or(dev).to_string(),
                        kind: "uvc",
                        ctrl: Box::new(c),
                        dashboard: None,
                    })
                }
                #[cfg(not(any(windows, target_os = "linux")))]
                {
                    Err("webcam controls are not available on this computer; use digital zoom, or an IP camera".into())
                }
            }
            "digital" => {
                let z = arg.get("max_zoom").and_then(Value::as_f64).unwrap_or(3.0) as f32;
                Ok(NewCamera {
                    name: name.unwrap_or("Digital zoom").to_string(),
                    kind: "uvc",
                    ctrl: Box::new(crate::digital::DigitalCamera::new(z)),
                    dashboard: None,
                })
            }
            other => Err(format!(
                "'{other}' is not a kind of camera Studio can control"
            )),
        }
    }
}
