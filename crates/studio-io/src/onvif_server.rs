//! A pretend ONVIF camera's device and media services (HTTP or HTTPS), for tests: verifies the
//! WS-Security digest, and answers GetDeviceInformation, GetCapabilities, GetProfiles and
//! GetStreamUri with the values it was given.

use crate::discovery::xml_tag;
use crate::onvif::password_digest;
use crate::rtmp::Transport;
use base64::Engine;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone)]
pub struct OnvifConfig {
    pub user: String,
    pub pass: String,
    /// Answer without checking credentials (cameras that allow anonymous reads).
    pub open: bool,
    pub manufacturer: String,
    pub model: String,
    pub firmware: String,
    pub serial: String,
    pub rtsp_uri: String,
    /// Also demand HTTP Digest sign-in (a 401 challenge, then the checked response) before
    /// anything is answered, as cameras that protect the whole device service do.
    pub http_digest: bool,
}

pub struct OnvifTestServer {
    port: u16,
    stop: Arc<AtomicBool>,
    pub requests: Arc<AtomicU32>,
}

impl OnvifTestServer {
    pub fn start(
        cfg: OnvifConfig,
        tls: Option<Arc<rustls::ServerConfig>>,
    ) -> std::io::Result<Self> {
        let l = TcpListener::bind("127.0.0.1:0")?;
        l.set_nonblocking(true)?;
        let port = l.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(AtomicU32::new(0));
        let (st, rq) = (stop.clone(), requests.clone());
        std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                        let (cfg, tls, rq) = (cfg.clone(), tls.clone(), rq.clone());
                        let secure = tls.is_some();
                        std::thread::spawn(move || {
                            let io: Box<dyn Transport> = match tls {
                                Some(c) => match rustls::ServerConnection::new(c) {
                                    Ok(conn) => Box::new(rustls::StreamOwned::new(conn, s)),
                                    Err(_) => return,
                                },
                                None => Box::new(s),
                            };
                            rq.fetch_add(1, Ordering::Relaxed);
                            let _ = serve(io, &cfg, port, secure);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Self {
            port,
            stop,
            requests,
        })
    }

    pub fn url(&self, scheme: &str) -> String {
        format!("{scheme}://127.0.0.1:{}/onvif/device_service", self.port)
    }
}

impl Drop for OnvifTestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn authorized(cfg: &OnvifConfig, body: &str) -> bool {
    if cfg.open {
        return true;
    }
    let (Some(user), Some(digest), Some(nonce), Some(created)) = (
        xml_tag(body, "Username"),
        xml_tag(body, "Password"),
        xml_tag(body, "Nonce"),
        xml_tag(body, "Created"),
    ) else {
        return false;
    };
    let Ok(nonce) = base64::engine::general_purpose::STANDARD.decode(nonce) else {
        return false;
    };
    user == cfg.user && digest == password_digest(&nonce, created, &cfg.pass)
}

fn serve(
    mut io: Box<dyn Transport>,
    cfg: &OnvifConfig,
    port: u16,
    secure: bool,
) -> std::io::Result<()> {
    let mut buf = vec![];
    let mut tmp = [0u8; 4096];
    let (body, head) = loop {
        let n = io.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        let text = String::from_utf8_lossy(&buf).into_owned();
        if let Some(h) = text.find("\r\n\r\n") {
            let len = text
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if buf.len() >= h + 4 + len {
                break (text[h + 4..].to_owned(), text[..h].to_owned());
            }
        }
    };
    if cfg.http_digest && !http_digest_ok(cfg, &head) {
        let out = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"onvif\", nonce=\"abc123nonce\", qop=\"auth\", algorithm=MD5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        io.write_all(out.as_bytes())?;
        return io.flush();
    }
    let reply = |xml: String, status: &str| {
        format!("HTTP/1.1 {status}\r\nContent-Type: application/soap+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len())
    };
    let env = |inner: &str| {
        format!("<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\"><s:Body>{inner}</s:Body></s:Envelope>")
    };
    let out = if !authorized(cfg, &body) {
        reply(env("<s:Fault><s:Code><s:Value>s:Sender</s:Value><s:Subcode><s:Value>ter:NotAuthorized</s:Value></s:Subcode></s:Code><s:Reason><s:Text>Sender not Authorized</s:Text></s:Reason></s:Fault>"), "400 Bad Request")
    } else if body.contains("GetDeviceInformation") {
        reply(env(&format!("<tds:GetDeviceInformationResponse><tds:Manufacturer>{}</tds:Manufacturer><tds:Model>{}</tds:Model><tds:FirmwareVersion>{}</tds:FirmwareVersion><tds:SerialNumber>{}</tds:SerialNumber></tds:GetDeviceInformationResponse>", cfg.manufacturer, cfg.model, cfg.firmware, cfg.serial)), "200 OK")
    } else if body.contains("GetCapabilities") {
        reply(env(&format!("<tds:GetCapabilitiesResponse><tds:Capabilities><tt:Media><tt:XAddr>{}://127.0.0.1:{port}/onvif/media_service</tt:XAddr></tt:Media></tds:Capabilities></tds:GetCapabilitiesResponse>", if secure { "https" } else { "http" })), "200 OK")
    } else if body.contains("GetProfiles") {
        reply(env("<trt:GetProfilesResponse><trt:Profiles token=\"sub\" fixed=\"true\"><tt:VideoEncoderConfiguration><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>640</tt:Width><tt:Height>360</tt:Height></tt:Resolution></tt:VideoEncoderConfiguration></trt:Profiles><trt:Profiles token=\"main\" fixed=\"true\"><tt:VideoEncoderConfiguration><tt:Encoding>H264</tt:Encoding><tt:Resolution><tt:Width>1920</tt:Width><tt:Height>1080</tt:Height></tt:Resolution></tt:VideoEncoderConfiguration></trt:Profiles></trt:GetProfilesResponse>"), "200 OK")
    } else if body.contains("GetStreamUri") {
        let which = if body.contains(">main<") {
            "main"
        } else {
            "sub"
        };
        reply(env(&format!("<trt:GetStreamUriResponse><trt:MediaUri><tt:Uri>{}?profile={which}&amp;x=1</tt:Uri></trt:MediaUri></trt:GetStreamUriResponse>", cfg.rtsp_uri)), "200 OK")
    } else {
        reply(
            env("<s:Fault><s:Reason><s:Text>unknown</s:Text></s:Reason></s:Fault>"),
            "500 Internal Server Error",
        )
    };
    io.write_all(out.as_bytes())?;
    io.flush()
}

fn md5_hex(s: &str) -> String {
    use md5::Digest;
    md5::Md5::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Check the `Authorization: Digest` header of a request against the configured login.
fn http_digest_ok(cfg: &OnvifConfig, head: &str) -> bool {
    let Some(line) = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
    else {
        return false;
    };
    let Some(rest) = line.split_once("Digest") else {
        return false;
    };
    let field = |k: &str| -> Option<String> {
        let at = rest.1.find(&format!("{k}="))?;
        let v = &rest.1[at + k.len() + 1..];
        Some(if let Some(q) = v.strip_prefix('"') {
            q[..q.find('"')?].to_owned()
        } else {
            v[..v.find(',').unwrap_or(v.len())].trim().to_owned()
        })
    };
    let (Some(user), Some(nonce), Some(uri), Some(resp), Some(nc), Some(cnonce)) = (
        field("username"),
        field("nonce"),
        field("uri"),
        field("response"),
        field("nc"),
        field("cnonce"),
    ) else {
        return false;
    };
    if user != cfg.user || nonce != "abc123nonce" {
        return false;
    }
    let ha1 = md5_hex(&format!("{}:onvif:{}", cfg.user, cfg.pass));
    let ha2 = md5_hex(&format!("POST:{uri}"));
    resp == md5_hex(&format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}"))
}
