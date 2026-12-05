use std::sync::Arc;
use studio_io::onvif::*;
use studio_io::onvif_server::*;

fn cfg(open: bool) -> OnvifConfig {
    OnvifConfig {
        user: "admin".into(),
        pass: "hunter2-secret".into(),
        open,
        manufacturer: "Acme".into(),
        model: "IPC-9000".into(),
        firmware: "V5.7.1 build 2024".into(),
        serial: "SN12345".into(),
        http_digest: false,
        rtsp_uri: "rtsp://127.0.0.1:554/live".into(),
    }
}

#[test]
fn a_camera_describes_itself_and_gives_its_best_stream() {
    let s = OnvifTestServer::start(cfg(false), None).unwrap();
    let c = OnvifClient::new(&s.url("http"), Some(("admin", "hunter2-secret")), None);
    let (info, stream) = c.describe().unwrap();
    assert_eq!(
        (
            info.manufacturer.as_str(),
            info.model.as_str(),
            info.firmware.as_str(),
            info.serial.as_str()
        ),
        ("Acme", "IPC-9000", "V5.7.1 build 2024", "SN12345")
    );
    let (uri, p) = stream.unwrap();
    assert_eq!(
        (p.token.as_str(), p.width, p.height, p.encoding.as_str()),
        ("main", 1920, 1080, "H264"),
        "the largest profile wins"
    );
    assert_eq!(
        uri, "rtsp://127.0.0.1:554/live?profile=main&x=1",
        "entities in the address are decoded"
    );
}

#[test]
fn wrong_or_missing_credentials_are_reported_as_such_and_the_password_stays_private() {
    let s = OnvifTestServer::start(cfg(false), None).unwrap();
    for creds in [Some(("admin", "wrong-pw-777")), None] {
        let e = OnvifClient::new(&s.url("http"), creds, None)
            .device_info()
            .unwrap_err();
        assert!(matches!(e, OnvifError::Unauthorized), "{e:?}");
        let msg = format!("{e} {e:?}");
        assert!(
            !msg.contains("wrong-pw-777") && !msg.contains("hunter2"),
            "{msg}"
        );
    }
    // A camera that allows anonymous reads needs no credentials.
    let open = OnvifTestServer::start(cfg(true), None).unwrap();
    assert_eq!(
        OnvifClient::new(&open.url("http"), None, None)
            .device_info()
            .unwrap()
            .model,
        "IPC-9000"
    );
}

#[test]
fn something_that_is_not_a_camera_is_said_so_and_a_closed_port_is_unreachable() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for s in l.incoming().flatten().take(2) {
            let mut s = s;
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\nHello, world!",
            );
        }
    });
    let e = OnvifClient::new(&format!("http://127.0.0.1:{port}/x"), None, None)
        .device_info()
        .unwrap_err();
    assert!(matches!(e, OnvifError::NotOnvif), "{e:?}");
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = gone.local_addr().unwrap().port();
    drop(gone);
    let e = OnvifClient::new(&format!("http://127.0.0.1:{p}/x"), None, None)
        .device_info()
        .unwrap_err();
    assert!(e.to_string().contains("Nothing answered"), "{e}");
}

fn self_signed() -> (
    rustls::pki_types::CertificateDer<'static>,
    Arc<rustls::ServerConfig>,
) {
    let ck =
        rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string(), "localhost".to_string()])
            .unwrap();
    let der = ck.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::try_from(ck.signing_key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der.clone()], key)
        .unwrap();
    (der, Arc::new(cfg))
}

#[test]
fn a_self_signed_camera_is_refused_until_its_certificate_is_pinned_and_then_only_that_one() {
    let (der, tls) = self_signed();
    let s = OnvifTestServer::start(cfg(false), Some(tls)).unwrap();
    let url = s.url("https");
    let creds = Some(("admin", "hunter2-secret"));
    // Unknown self-signed certificate: refused, in words.
    let e = OnvifClient::new(&url, creds, None)
        .device_info()
        .unwrap_err();
    assert!(e.to_string().contains("secure connection"), "{e}");
    // The user is shown the fingerprint and trusts it (trust on first use) ...
    let fp = studio_io::tls::fetch_fingerprint(
        "127.0.0.1",
        url.split(':')
            .nth(2)
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap(),
        std::time::Duration::from_secs(3),
    )
    .unwrap();
    assert_eq!(fp, studio_io::tls::fingerprint(&der));
    assert_eq!(fp.len(), 64);
    // ... and from then on that certificate works,
    assert_eq!(
        OnvifClient::new(&url, creds, Some(&fp))
            .device_info()
            .unwrap()
            .model,
        "IPC-9000"
    );
    // while a different pin (a camera swapped for an impostor) does not.
    let e = OnvifClient::new(&url, creds, Some(&"ab".repeat(32)))
        .device_info()
        .unwrap_err();
    assert!(e.to_string().contains("secure connection"), "{e}");
}

#[test]
fn the_soap_transport_for_camera_control_speaks_https_and_honours_the_pin() {
    use studio_camera::onvif::SoapTransport;
    let (der, tls) = self_signed();
    let s = OnvifTestServer::start(cfg(true), Some(tls)).unwrap();
    let url = s.url("https");
    let env = "<s:Envelope><s:Body><tds:GetDeviceInformation/></s:Body></s:Envelope>";
    // Unknown self-signed certificate: refused in words.
    let e = studio_io::soap::TlsSoapTransport::new(None)
        .post(&url, env)
        .unwrap_err()
        .to_string();
    assert!(e.contains("secure connection"), "{e}");
    // Pinned: works. A different pin: refused.
    let pin = studio_io::tls::fingerprint(&der);
    let body = studio_io::soap::TlsSoapTransport::new(Some(pin))
        .post(&url, env)
        .unwrap();
    assert!(body.contains("IPC-9000"));
    assert!(
        studio_io::soap::TlsSoapTransport::new(Some("cd".repeat(32)))
            .post(&url, env)
            .is_err()
    );
    // Plain http works through the same transport.
    let plain = OnvifTestServer::start(cfg(true), None).unwrap();
    assert!(studio_io::soap::TlsSoapTransport::new(None)
        .post(&plain.url("http"), env)
        .unwrap()
        .contains("Acme"));
    // A device that does not answer is a timeout-style error, not a hang.
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let p = gone.local_addr().unwrap().port();
    drop(gone);
    assert!(studio_io::soap::TlsSoapTransport::new(None)
        .post(&format!("http://127.0.0.1:{p}/x"), env)
        .is_err());
}

#[test]
fn vendor_http_profiles_work_over_https_with_a_pin_and_credentials_come_from_the_store() {
    use studio_camera::http::{Http, HttpRequest};
    use studio_io::secrets::{MemoryStore, SecretStore};
    let (der, tls) = self_signed();
    let s = OnvifTestServer::start(cfg(true), Some(tls)).unwrap();
    let url = s.url("https");
    let req = HttpRequest {
        method: "POST".into(),
        url: url.clone(),
        headers: vec![("X-Test".into(), "1".into())],
        body: Some((
            "application/soap+xml".into(),
            "<GetDeviceInformation/>".into(),
        )),
    };
    assert!(
        studio_io::soap::TlsHttp::new(None).send(&req).is_err(),
        "untrusted certificate"
    );
    let r = studio_io::soap::TlsHttp::new(Some(studio_io::tls::fingerprint(&der)))
        .send(&req)
        .unwrap();
    assert_eq!(r.status, 200);
    assert!(
        r.body.contains("IPC-9000") && r.headers.iter().all(|(k, _)| *k == k.to_ascii_lowercase())
    );
    // The credential lookup reads the secret store (and says nothing for an unknown account).
    let store = std::sync::Arc::new(MemoryStore::default());
    store.set("camera/ip:10.0.0.5", "admin:hunter2").unwrap();
    let look = studio_io::soap::credential_lookup(store);
    assert_eq!(look("camera/ip:10.0.0.5").as_deref(), Some("admin:hunter2"));
    assert_eq!(look("camera/other"), None);
}

#[test]
fn a_camera_that_wants_http_digest_as_well_is_answered() {
    let mut c = cfg(false);
    c.http_digest = true;
    let s = OnvifTestServer::start(c, None).unwrap();
    let good = OnvifClient::new(&s.url("http"), Some(("admin", "hunter2-secret")), None);
    let (info, _) = good.describe().unwrap();
    assert_eq!(info.manufacturer, "Acme");
    let bad = OnvifClient::new(&s.url("http"), Some(("admin", "wrong")), None);
    assert!(matches!(bad.describe(), Err(OnvifError::Unauthorized)));
    let none = OnvifClient::new(&s.url("http"), None, None);
    assert!(matches!(none.describe(), Err(OnvifError::Unauthorized)));
}
