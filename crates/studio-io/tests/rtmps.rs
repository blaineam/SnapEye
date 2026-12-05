use std::sync::Arc;
use std::time::Duration;
use studio_io::rtmp::{RtmpError, RtmpPublisher, RtmpUrl, StreamInfo};
use studio_io::rtmp_server::RtmpTestServer;
use studio_io::tls::client_config;

fn cert(
    names: &[&str],
) -> (
    rustls::pki_types::CertificateDer<'static>,
    Arc<rustls::ServerConfig>,
) {
    let ck =
        rcgen::generate_simple_self_signed(names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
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

fn info() -> StreamInfo {
    StreamInfo {
        width: 1280,
        height: 720,
        fps: 30.0,
        video_kbps: 4500,
        sample_rate: 48000,
        channels: 2,
        audio_kbps: 128,
    }
}

#[test]
fn publishes_over_tls_when_the_certificate_is_trusted() {
    let (der, cfg) = cert(&["localhost"]);
    let server = RtmpTestServer::start_tls(cfg).unwrap();
    let url = RtmpUrl::new(&server.secure_url("localhost", "live2"), "tls-key").unwrap();
    let mut p =
        RtmpPublisher::connect_with(&url, Duration::from_secs(5), client_config(&[der])).unwrap();
    p.send_metadata(&info()).unwrap();
    p.send_audio_config(&[0x11, 0x90]).unwrap();
    p.flush().unwrap();
    p.finish();
    let t = std::time::Instant::now();
    while server
        .sessions()
        .first()
        .is_none_or(|s| s.asc.is_none() || !s.ended_cleanly)
    {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "server never saw the stream"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let s = &server.sessions()[0];
    assert_eq!(s.key, "tls-key");
    assert_eq!(s.audio_format(), Some((48000, 2)));
}

#[test]
fn an_untrusted_certificate_is_refused_with_a_plain_message() {
    let (_der, cfg) = cert(&["localhost"]);
    let server = RtmpTestServer::start_tls(cfg).unwrap();
    let url = RtmpUrl::new(&server.secure_url("localhost", "live2"), "k").unwrap();
    // The system roots do not include our throwaway certificate.
    let Err(e) = RtmpPublisher::connect(&url, Duration::from_secs(5)) else {
        panic!("must not connect")
    };
    let RtmpError::Protocol(msg) = e else {
        panic!("{e}")
    };
    assert!(
        msg.contains("secure connection") && msg.contains("date and time"),
        "{msg}"
    );
}

#[test]
fn a_certificate_for_the_wrong_name_is_refused() {
    let (der, cfg) = cert(&["other.example"]);
    let server = RtmpTestServer::start_tls(cfg).unwrap();
    let url = RtmpUrl::new(&server.secure_url("localhost", "live2"), "k").unwrap();
    assert!(
        RtmpPublisher::connect_with(&url, Duration::from_secs(5), client_config(&[der])).is_err()
    );
}
