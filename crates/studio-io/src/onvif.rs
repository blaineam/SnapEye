//! The part of ONVIF Studio needs to add a camera: who it is (GetDeviceInformation), where its
//! media service is (GetCapabilities), what streams it offers (GetProfiles) and the RTSP address
//! of one (GetStreamUri). Controlling the camera (PTZ, imaging, presets) is `studio-cam`'s.
//!
//! Authentication is WS-Security UsernameToken with a password digest, which every ONVIF camera
//! accepts; the password never leaves this computer, and never appears in an error.

use crate::discovery::xml_tag;
use crate::http::{request, HttpError, Url};
use base64::Engine;
use sha1::{Digest, Sha1};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeviceInfo {
    pub manufacturer: String,
    pub model: String,
    pub firmware: String,
    pub serial: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub token: String,
    pub encoding: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum OnvifError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("The camera did not accept the user name or password.")]
    Unauthorized,
    #[error("That address answers, but it does not look like an ONVIF camera.")]
    NotOnvif,
}

/// `Base64(SHA1(nonce + created + password))` as WS-Security specifies.
pub fn password_digest(nonce: &[u8], created: &str, password: &str) -> String {
    let mut h = Sha1::new();
    h.update(nonce);
    h.update(created.as_bytes());
    h.update(password.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(h.finalize())
}

fn security_header(user: &str, pass: &str, created: &str, nonce: &[u8]) -> String {
    format!(
        concat!(
            "<s:Header><Security xmlns=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd\" s:mustUnderstand=\"1\"><UsernameToken>",
            "<Username>{user}</Username>",
            "<Password Type=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest\">{digest}</Password>",
            "<Nonce EncodingType=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary\">{nonce}</Nonce>",
            "<Created xmlns=\"http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd\">{created}</Created>",
            "</UsernameToken></Security></s:Header>"
        ),
        user = xml_escape(user),
        digest = password_digest(nonce, created, pass),
        nonce = base64::engine::general_purpose::STANDARD.encode(nonce),
        created = created
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn envelope(header: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:tds=\"http://www.onvif.org/ver10/device/wsdl\" xmlns:trt=\"http://www.onvif.org/ver10/media/wsdl\" xmlns:tt=\"http://www.onvif.org/ver10/schema\">{header}<s:Body>{body}</s:Body></s:Envelope>"
    )
}

pub struct OnvifClient {
    pub xaddr: String,
    creds: Option<(String, String)>,
    pin: Option<String>,
    timeout: Duration,
    /// Seconds-resolution clock for the Created field; tests fix it.
    now: Box<dyn Fn() -> String + Send>,
}

impl OnvifClient {
    pub fn new(xaddr: &str, creds: Option<(&str, &str)>, pin: Option<&str>) -> Self {
        Self {
            xaddr: xaddr.to_owned(),
            creds: creds.map(|(u, p)| (u.to_owned(), p.to_owned())),
            pin: pin.map(str::to_owned),
            timeout: Duration::from_secs(5),
            now: Box::new(|| {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                let t = crate::caption_post::iso_utc(ms);
                format!("{}Z", &t[..19])
            }),
        }
    }

    pub fn with_clock(mut self, f: impl Fn() -> String + Send + 'static) -> Self {
        self.now = Box::new(f);
        self
    }

    fn call(&self, service_url: &str, action: &str, body: &str) -> Result<String, OnvifError> {
        let url = Url::parse(service_url).ok_or(OnvifError::NotOnvif)?;
        let header = match &self.creds {
            Some((u, p)) => {
                let mut nonce = [0u8; 16];
                let _ = getrandom::fill(&mut nonce);
                security_header(u, p, &(self.now)(), &nonce)
            }
            None => String::new(),
        };
        let xml = envelope(&header, body);
        let ctype = (
            "Content-Type",
            format!("application/soap+xml; charset=utf-8; action=\"{action}\""),
        );
        let mut r = request(
            &url,
            "POST",
            std::slice::from_ref(&ctype),
            &xml,
            self.timeout,
            self.pin.as_deref(),
        )?;
        // Some cameras guard the whole service with HTTP Digest as well: answer the challenge
        // once with the same login (MD5 only; anything else is reported as unauthorised).
        if r.status == 401 {
            if let (Some((u, p)), Some(ch)) = (
                &self.creds,
                r.header("www-authenticate")
                    .and_then(studio_camera::http::parse_digest),
            ) {
                if ch.algorithm.eq_ignore_ascii_case("MD5") {
                    let mut c = [0u8; 8];
                    let _ = getrandom::fill(&mut c);
                    let cnonce: String = c.iter().map(|b| format!("{b:02x}")).collect();
                    let auth = studio_camera::http::digest_header(
                        &ch,
                        &studio_camera::onvif::Credentials {
                            user: u.clone(),
                            password: p.clone(),
                        },
                        "POST",
                        &url.path,
                        1,
                        &cnonce,
                    );
                    r = request(
                        &url,
                        "POST",
                        &[ctype, ("Authorization", auth)],
                        &xml,
                        self.timeout,
                        self.pin.as_deref(),
                    )?;
                }
            }
        }
        let sender_fault = r.body.contains("NotAuthorized")
            || r.body.contains("Sender not Authorized")
            || r.body.contains("not authorized");
        if r.status == 401 || r.status == 403 || sender_fault {
            return Err(OnvifError::Unauthorized);
        }
        if !(200..300).contains(&r.status) || !r.body.contains("Envelope") {
            return Err(OnvifError::NotOnvif);
        }
        Ok(r.body)
    }

    pub fn device_info(&self) -> Result<DeviceInfo, OnvifError> {
        let b = self.call(
            &self.xaddr,
            "http://www.onvif.org/ver10/device/wsdl/GetDeviceInformation",
            "<tds:GetDeviceInformation/>",
        )?;
        let get = |t: &str| xml_tag(&b, t).unwrap_or("").to_owned();
        let info = DeviceInfo {
            manufacturer: get("Manufacturer"),
            model: get("Model"),
            firmware: get("FirmwareVersion"),
            serial: get("SerialNumber"),
        };
        if info.manufacturer.is_empty() && info.model.is_empty() {
            return Err(OnvifError::NotOnvif);
        }
        Ok(info)
    }

    /// The media service address, from GetCapabilities (falls back to the device address).
    pub fn media_xaddr(&self) -> Result<String, OnvifError> {
        let b = self.call(
            &self.xaddr,
            "http://www.onvif.org/ver10/device/wsdl/GetCapabilities",
            "<tds:GetCapabilities><tds:Category>Media</tds:Category></tds:GetCapabilities>",
        )?;
        Ok(xml_tag(xml_tag(&b, "Media").unwrap_or(""), "XAddr")
            .map(str::to_owned)
            .unwrap_or_else(|| self.xaddr.clone()))
    }

    pub fn profiles(&self, media: &str) -> Result<Vec<Profile>, OnvifError> {
        let b = self.call(
            media,
            "http://www.onvif.org/ver10/media/wsdl/GetProfiles",
            "<trt:GetProfiles/>",
        )?;
        let mut out = vec![];
        for chunk in b.split("Profiles ").skip(1) {
            let Some(token) = chunk
                .split("token=\"")
                .nth(1)
                .and_then(|r| r.split('"').next())
            else {
                continue;
            };
            let num = |t: &str| xml_tag(chunk, t).and_then(|v| v.parse().ok()).unwrap_or(0);
            out.push(Profile {
                token: token.to_owned(),
                encoding: xml_tag(chunk, "Encoding").unwrap_or("").to_owned(),
                width: num("Width"),
                height: num("Height"),
            });
        }
        Ok(out)
    }

    pub fn stream_uri(&self, media: &str, profile: &str) -> Result<String, OnvifError> {
        let body = format!("<trt:GetStreamUri><trt:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup><trt:ProfileToken>{}</trt:ProfileToken></trt:GetStreamUri>", xml_escape(profile));
        let b = self.call(
            media,
            "http://www.onvif.org/ver10/media/wsdl/GetStreamUri",
            &body,
        )?;
        xml_tag(&b, "Uri")
            .map(|u| u.replace("&amp;", "&"))
            .filter(|u| u.starts_with("rtsp"))
            .ok_or(OnvifError::NotOnvif)
    }

    /// Everything Studio needs to add the camera: identity and the RTSP address of the best
    /// (largest) stream.
    pub fn describe(&self) -> Result<(DeviceInfo, Option<(String, Profile)>), OnvifError> {
        let info = self.device_info()?;
        let media = self.media_xaddr()?;
        let best = self.profiles(&media).ok().and_then(|mut p| {
            p.sort_by_key(|p| std::cmp::Reverse(u64::from(p.width) * u64::from(p.height)));
            p.into_iter().next()
        });
        let stream = best.and_then(|p| self.stream_uri(&media, &p.token).ok().map(|u| (u, p)));
        Ok((info, stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_is_base64_sha1_of_nonce_created_and_password() {
        // The value was computed independently (Python's hashlib) from the same three inputs.
        let nonce = base64::engine::general_purpose::STANDARD
            .decode("WScqanjCEAC4mQoBE07sAQ==")
            .unwrap();
        assert_eq!(
            password_digest(&nonce, "2003-07-16T01:24:32Z", "taadtaadpstcsm"),
            "AtYMdWClJo7PIuTpqmhmEEoEZyc="
        );
    }

    #[test]
    fn the_header_carries_a_digest_never_the_password() {
        let h = security_header("admin", "hunter2-secret", "2026-01-01T00:00:00Z", &[1; 16]);
        assert!(
            !h.contains("hunter2")
                && h.contains("PasswordDigest")
                && h.contains("<Username>admin</Username>")
        );
        assert!(security_header("a<b&", "p", "t", &[0; 16]).contains("a&lt;b&amp;"));
    }
}
