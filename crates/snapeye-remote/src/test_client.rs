//! A phone, for tests: pinned TLS 1.3, the pairing steps, requests on one kept-open connection.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde_json::{json, Value};
use std::io::{Error, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

/// Accepts the one key whose hash the pairing code gave, and nothing else. Names and dates mean
/// nothing here; the handshake signature is still checked, so a copied certificate is no use.
#[derive(Debug)]
struct Pinned {
    pin: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let cert = rustls::server::ParsedCertificate::try_from(end_entity)?;
        if crate::pin_of(cert.subject_public_key_info().as_ref()) == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("wrong pin".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// One reply.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: String,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

pub struct Client {
    addr: SocketAddr,
    pin: String,
    stream: Option<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>,
    /// `<device>.<secret>` once paired.
    pub credential: Option<String>,
}

impl Client {
    pub fn new(addr: SocketAddr, pin: &str) -> Self {
        Self {
            addr,
            pin: pin.to_owned(),
            stream: None,
            credential: None,
        }
    }

    /// The pin this client holds (tests that need a second client for the same computer).
    pub fn pin_for_tests(&self) -> String {
        self.pin.clone()
    }

    /// A client for a pairing link (its first address), and the link's code.
    pub fn from_link(link: &str) -> Option<(Self, String)> {
        let query = link.strip_prefix("snapeye://pair?")?;
        let field = |name: &str| {
            query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_owned())
        };
        let addr = SocketAddr::new(field("h")?.parse().ok()?, field("p")?.parse().ok()?);
        Some((Self::new(addr, &field("k")?), field("c")?))
    }

    fn connect(&self) -> std::io::Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(Error::other)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                pin: self.pin.clone(),
                provider,
            }))
            .with_no_client_auth();
        let name = ServerName::try_from("snapeye.local").map_err(Error::other)?;
        let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(Error::other)?;
        let tcp = TcpStream::connect_timeout(&self.addr, Duration::from_secs(5))?;
        tcp.set_read_timeout(Some(Duration::from_secs(30)))?;
        let mut stream = rustls::StreamOwned::new(conn, tcp);
        while stream.conn.is_handshaking() {
            stream.conn.complete_io(&mut stream.sock)?;
        }
        Ok(stream)
    }

    pub fn request(&mut self, method: &str, path: &str, body: &str) -> std::io::Result<Reply> {
        let mut request = format!("{method} {path} HTTP/1.1\r\nHost: snapeye\r\n");
        if let Some(c) = &self.credential {
            request.push_str(&format!("Authorization: SnapEye {c}\r\n"));
        }
        request.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        self.raw(request.as_bytes())
    }

    /// Send `bytes` as they are and read one reply.
    pub fn raw(&mut self, bytes: &[u8]) -> std::io::Result<Reply> {
        let mut stream = match self.stream.take() {
            Some(s) => s,
            None => self.connect()?,
        };
        stream.write_all(bytes)?;
        stream.flush()?;
        let mut got = Vec::new();
        let mut chunk = [0u8; 4096];
        let (end, length) = loop {
            if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&got[..i]).to_ascii_lowercase();
                let length = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                break (i + 4, length);
            }
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            got.extend_from_slice(&chunk[..n]);
        };
        while got.len() < end + length {
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            got.extend_from_slice(&chunk[..n]);
        }
        let head = String::from_utf8_lossy(&got[..end]).into_owned();
        let reply = Reply {
            status: head
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse().ok())
                .ok_or_else(|| Error::other("not HTTP"))?,
            body: String::from_utf8_lossy(&got[end..end + length]).into_owned(),
            head,
        };
        if !reply.head.contains("Connection: close") {
            self.stream = Some(stream);
        }
        Ok(reply)
    }

    /// The whole pairing: claim the code, let `answer` act for the person at the computer, collect
    /// the credential. `Err` carries the reply that refused.
    pub fn pair(&mut self, code: &str, name: &str, answer: impl FnOnce(&str)) -> Result<(), Reply> {
        let io = |e: std::io::Error| Reply {
            status: 0,
            head: String::new(),
            body: e.to_string(),
        };
        let r = self
            .request(
                "POST",
                "/pair",
                &json!({"code": code, "name": name}).to_string(),
            )
            .map_err(io)?;
        if r.status != 200 {
            return Err(r);
        }
        let v = r.json();
        answer(v["number"].as_str().unwrap_or_default());
        let ticket = v["ticket"].as_str().unwrap_or_default().to_owned();
        let r = self
            .request("GET", &format!("/pair/{ticket}"), "")
            .map_err(io)?;
        let v = r.json();
        match (
            v["status"].as_str(),
            v["device"].as_str(),
            v["secret"].as_str(),
        ) {
            (Some("allowed"), Some(d), Some(s)) => {
                self.credential = Some(format!("{d}.{s}"));
                Ok(())
            }
            _ => Err(r),
        }
    }
}

/// A remote on this computer serving `controller`, and a phone already paired with it. Its files
/// are in a temporary folder of their own.
pub fn paired(controller: Arc<dyn crate::Controller>) -> (crate::Remote, Client) {
    let dir =
        std::env::temp_dir().join(format!("snapeye-remote-{}", crate::devices::random_hex(8)));
    let here = std::net::Ipv4Addr::LOCALHOST;
    let remote = crate::Remote::start(
        crate::Options {
            addr: SocketAddr::from((here, 0)),
            devices_file: dir.join("devices.json"),
            identity: Arc::new(crate::FileIdentity(dir.join("identity"))),
            computer_name: "Test computer".into(),
            local_name: None,
        },
        controller,
    )
    .expect("the remote starts");
    let code = remote.pair_code_for(Some(here.into())).expect("a code");
    let (mut client, code) = Client::from_link(&code.link).expect("a link");
    client
        .pair(&code, "Test phone", |number| remote.answer(number, true))
        .expect("allowed");
    (remote, client)
}
