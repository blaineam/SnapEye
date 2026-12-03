//! The three discoveries against simulated responders on loopback, and the merge of what they
//! find. (A real network's multicast is the part a CI runner cannot offer.)
use std::net::UdpSocket;
use std::time::Duration;
use studio_io::camera::Found;
use studio_io::discovery::*;

/// A responder: answers every datagram it gets with `reply(request)`, if that is not empty.
fn responder(reply: impl Fn(&[u8]) -> Vec<u8> + Send + 'static) -> String {
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let addr = s.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 65536];
        for _ in 0..200 {
            if let Ok((n, from)) = s.recv_from(&mut buf) {
                let r = reply(&buf[..n]);
                if !r.is_empty() {
                    let _ = s.send_to(&r, from);
                }
            }
        }
    });
    addr
}

fn ws_reply(req: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(req);
    // Only a real Probe for NetworkVideoTransmitter gets an answer.
    if !(text.contains("discovery/Probe") && text.contains("NetworkVideoTransmitter")) {
        return vec![];
    }
    br#"<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"><s:Body><d:ProbeMatches><d:ProbeMatch><a:EndpointReference><a:Address>urn:uuid:aaaa</a:Address></a:EndpointReference><d:Scopes>onvif://www.onvif.org/name/Stage_Left onvif://www.onvif.org/hardware/PTZ-200</d:Scopes><d:XAddrs>http://127.0.0.1:8080/onvif/device_service</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"#.to_vec()
}

fn ssdp_reply(req: &[u8]) -> Vec<u8> {
    if !String::from_utf8_lossy(req).starts_with("M-SEARCH * HTTP/1.1") {
        return vec![];
    }
    b"HTTP/1.1 200 OK\r\nST: upnp:rootdevice\r\nUSN: uuid:cam-1::upnp:rootdevice\r\nSERVER: Linux UPnP/1.0 IPCamera/2.0\r\nLOCATION: http://127.0.0.1:49152/desc.xml\r\n\r\n".to_vec()
}

fn mdns_reply(req: &[u8]) -> Vec<u8> {
    // Answer only the `_rtsp._tcp` question, as a camera would.
    if req.len() > 12 && req[13..].starts_with(b"_rtsp") {
        test_mdns_answer(
            "Stage Left",
            "stageleft.local",
            [127, 0, 0, 1],
            8554,
            "/main",
        )
    } else {
        vec![]
    }
}

#[test]
fn each_protocol_finds_the_camera_and_asks_the_right_question() {
    let w = ws_discovery(&responder(ws_reply), Duration::from_millis(500));
    assert_eq!(w.len(), 1);
    assert_eq!(
        (
            w[0].name.as_str(),
            w[0].model.as_deref(),
            w[0].onvif_xaddr.as_deref()
        ),
        (
            "Stage Left",
            Some("PTZ-200"),
            Some("http://127.0.0.1:8080/onvif/device_service")
        )
    );
    let s = ssdp_discovery(&responder(ssdp_reply), Duration::from_millis(500));
    assert_eq!((s.len(), s[0].found_via.clone()), (1, vec![Found::Ssdp]));
    let m = mdns_discovery(&responder(mdns_reply), Duration::from_millis(600));
    assert_eq!(
        m.len(),
        1,
        "the `_onvif` question gets no answer and adds nothing"
    );
    assert_eq!(m[0].rtsp_url.as_deref(), Some("rtsp://127.0.0.1:8554/main"));
}

#[test]
fn one_camera_seen_three_ways_is_one_entry_with_everything_known() {
    let t = Targets {
        ws: responder(ws_reply),
        ssdp: responder(ssdp_reply),
        mdns: responder(mdns_reply),
    };
    let all = discover(&t, Duration::from_millis(700));
    assert_eq!(all.len(), 1, "{all:?}");
    let c = &all[0];
    assert_eq!(c.host, "127.0.0.1");
    assert!(
        c.onvif_xaddr.is_some() && c.rtsp_url.is_some(),
        "ONVIF address from one, RTSP address from another"
    );
    assert_eq!(c.found_via.len(), 3);
}

#[test]
fn silence_and_garbage_find_nothing_and_do_not_hang() {
    let t0 = std::time::Instant::now();
    let garbage = responder(|_| b"\x00\x01 not a reply".to_vec());
    let silent = responder(|_| vec![]);
    let all = discover(
        &Targets {
            ws: garbage.clone(),
            ssdp: garbage,
            mdns: silent,
        },
        Duration::from_millis(400),
    );
    assert!(all.is_empty());
    assert!(t0.elapsed() < Duration::from_secs(3));
    // An address that is not an address is simply no answer.
    assert!(ws_discovery("not-an-address", Duration::from_millis(50)).is_empty());
}
