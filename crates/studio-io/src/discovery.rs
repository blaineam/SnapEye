//! Finding IP cameras on the local network: ONVIF WS-Discovery, SSDP and mDNS (NDI discovery is
//! in [`crate::ndi`]). Each probe sends one multicast question, listens for a few seconds and
//! returns what answered as [`CameraDescriptor`]s. The destination address is a parameter so
//! tests aim them at a responder on loopback; the real addresses are the constants below.

use crate::camera::{CameraDescriptor, CameraList, Found};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const WS_DISCOVERY_ADDR: &str = "239.255.255.250:3702";
pub const SSDP_ADDR: &str = "239.255.255.250:1900";
pub const MDNS_ADDR: &str = "224.0.0.251:5353";

fn socket(timeout: Duration) -> std::io::Result<UdpSocket> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    s.set_read_timeout(Some(
        timeout
            .min(Duration::from_millis(200))
            .max(Duration::from_millis(20)),
    ))?;
    let _ = s.set_multicast_ttl_v4(2);
    Ok(s)
}

/// Send `probe` to `target`, then collect datagrams until `window` has passed.
fn ask(target: &str, probe: &[u8], window: Duration) -> Vec<(SocketAddr, Vec<u8>)> {
    let Ok(s) = socket(window) else { return vec![] };
    let Ok(to) = target.parse::<SocketAddr>() else {
        return vec![];
    };
    // Twice: UDP is allowed to lose the first.
    for _ in 0..2 {
        let _ = s.send_to(probe, to);
    }
    let end = Instant::now() + window;
    let mut out = vec![];
    let mut buf = vec![0u8; 65536];
    while Instant::now() < end {
        if let Ok((n, from)) = s.recv_from(&mut buf) {
            out.push((from, buf[..n].to_vec()));
        }
    }
    out
}

/// The text between `<prefix:tag ...>` and `</prefix:tag>` for any (or no) namespace prefix.
pub fn xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(rel) = xml[from..].find('<') {
        let start = from + rel + 1;
        let rest = &xml[start..];
        let name_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '/')?;
        let name = &rest[..name_end];
        let local = name.rsplit(':').next().unwrap_or(name);
        if local == tag && !name.starts_with('/') {
            let open_end = rest.find('>')?;
            if rest[..open_end].ends_with('/') {
                return Some("");
            }
            let body_start = start + open_end + 1;
            let close = xml[body_start..].find("</")?;
            return Some(xml[body_start..body_start + close].trim());
        }
        from = start;
    }
    None
}

/// Every text body of a repeated tag.
pub fn xml_tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = vec![];
    let mut rest = xml;
    while let Some(t) = xml_tag(rest, tag) {
        out.push(t);
        let off = t.as_ptr() as usize - rest.as_ptr() as usize + t.len();
        rest = &rest[off..];
    }
    out
}

fn host_of(url: &str) -> String {
    let after = url.split("://").nth(1).unwrap_or(url);
    let hostport = after.split('/').next().unwrap_or("");
    hostport
        .rsplit_once(':')
        .map_or(hostport, |(h, _)| h)
        .trim_matches(['[', ']'])
        .to_owned()
}

// ---- WS-Discovery -------------------------------------------------------------------------

pub fn ws_probe_message(message_id: &str) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<e:Envelope xmlns:e=\"http://www.w3.org/2003/05/soap-envelope\" xmlns:w=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" ",
            "xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\">",
            "<e:Header><w:MessageID>uuid:{id}</w:MessageID><w:To e:mustUnderstand=\"true\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To>",
            "<w:Action e:mustUnderstand=\"true\">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action></e:Header>",
            "<e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>"
        ),
        id = message_id
    )
}

/// One ProbeMatch (or all of them in a reply) as cameras.
pub fn parse_ws_reply(xml: &str, from: &str) -> Vec<CameraDescriptor> {
    let mut out = vec![];
    for m in xml.split("ProbeMatch>").skip(1).step_by(2) {
        let xaddrs = xml_tag(m, "XAddrs").unwrap_or("");
        let scopes = xml_tag(m, "Scopes").unwrap_or("");
        let id = xml_tag(m, "Address").unwrap_or("").to_owned();
        let xaddr = xaddrs
            .split_whitespace()
            .find(|a| a.starts_with("http"))
            .map(str::to_owned);
        let scope = |key: &str| -> Option<String> {
            scopes
                .split_whitespace()
                .find_map(|s| s.split(&format!("onvif://www.onvif.org/{key}/")).nth(1))
                .map(|v| pct(v))
        };
        let host = xaddr
            .as_deref()
            .map(host_of)
            .unwrap_or_else(|| from.to_owned());
        out.push(CameraDescriptor {
            id: if id.is_empty() { host.clone() } else { id },
            name: scope("name").unwrap_or_else(|| host.clone()),
            host,
            onvif_xaddr: xaddr,
            manufacturer: scope("hardware")
                .is_some()
                .then(|| scope("name").unwrap_or_default())
                .filter(|s| !s.is_empty()),
            model: scope("hardware"),
            found_via: vec![Found::WsDiscovery],
            ..Default::default()
        });
    }
    out
}

fn pct(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'_' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn ws_discovery(target: &str, window: Duration) -> Vec<CameraDescriptor> {
    let probe = ws_probe_message("5d8d9a50-0000-4000-8000-736e61706579");
    let mut list = CameraList::default();
    for (from, data) in ask(target, probe.as_bytes(), window) {
        for c in parse_ws_reply(&String::from_utf8_lossy(&data), &from.ip().to_string()) {
            list.add(c);
        }
    }
    list.0
}

// ---- SSDP ---------------------------------------------------------------------------------

pub fn ssdp_search_message() -> String {
    "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: ssdp:all\r\n\r\n".to_owned()
}

const CAMERA_HINTS: [&str; 12] = [
    "camera",
    "ipcam",
    "onvif",
    "hikvision",
    "dahua",
    "axis",
    "amcrest",
    "reolink",
    "foscam",
    "ubnt",
    "unifi",
    "networkvideo",
];

/// A search response as a camera, if its text says it is one.
pub fn parse_ssdp_reply(text: &str, from: &str) -> Option<CameraDescriptor> {
    let hdr = |k: &str| {
        text.lines().find_map(|l| {
            l.split_once(':')
                .filter(|(n, _)| n.trim().eq_ignore_ascii_case(k))
                .map(|(_, v)| v.trim().to_owned())
        })
    };
    let (server, st, usn, loc) = (
        hdr("server").unwrap_or_default(),
        hdr("st").unwrap_or_default(),
        hdr("usn").unwrap_or_default(),
        hdr("location"),
    );
    let hay = format!("{server} {st} {usn}").to_ascii_lowercase();
    if !CAMERA_HINTS.iter().any(|h| hay.contains(h)) {
        return None;
    }
    let host = loc
        .as_deref()
        .map(host_of)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| from.to_owned());
    Some(CameraDescriptor {
        id: usn
            .split("::")
            .next()
            .filter(|u| !u.is_empty())
            .unwrap_or(&host)
            .to_owned(),
        name: server.split_whitespace().last().unwrap_or(&host).to_owned(),
        host,
        found_via: vec![Found::Ssdp],
        ..Default::default()
    })
}

pub fn ssdp_discovery(target: &str, window: Duration) -> Vec<CameraDescriptor> {
    let mut list = CameraList::default();
    for (from, data) in ask(target, ssdp_search_message().as_bytes(), window) {
        if let Some(c) = parse_ssdp_reply(&String::from_utf8_lossy(&data), &from.ip().to_string()) {
            list.add(c);
        }
    }
    list.0
}

// ---- mDNS ---------------------------------------------------------------------------------

fn dns_name(name: &str, out: &mut Vec<u8>) {
    for l in name.trim_end_matches('.').split('.') {
        out.push(l.len() as u8);
        out.extend_from_slice(l.as_bytes());
    }
    out.push(0);
}

/// A question for PTR records of `service` (for example `_rtsp._tcp.local`), asking for a
/// unicast answer so no port 5353 listener is needed.
pub fn mdns_query(service: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    dns_name(service, &mut q);
    q.extend_from_slice(&[0, 12, 0x80, 1]); // PTR, class IN with the unicast-response bit
    q
}

fn read_name(m: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *m.get(pos)? as usize;
        if len == 0 {
            return Some((
                name.trim_end_matches('.').to_owned(),
                end.unwrap_or(pos + 1),
            ));
        }
        if len & 0xc0 == 0xc0 {
            let ptr = ((len & 0x3f) << 8) | *m.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            continue;
        }
        name.push_str(std::str::from_utf8(m.get(pos + 1..pos + 1 + len)?).ok()?);
        name.push('.');
        pos += 1 + len;
    }
    None
}

#[derive(Debug, Default)]
struct DnsRecords {
    ptr: Vec<(String, String)>,
    srv: Vec<(String, u16, String)>,
    a: Vec<(String, Ipv4Addr)>,
    txt: Vec<(String, Vec<String>)>,
}

fn parse_dns(m: &[u8]) -> Option<DnsRecords> {
    let n = |i: usize| -> Option<usize> {
        Some(usize::from(u16::from_be_bytes([
            *m.get(i)?,
            *m.get(i + 1)?,
        ])))
    };
    let (qd, an, ns, ar) = (n(4)?, n(6)?, n(8)?, n(10)?);
    let mut pos = 12;
    for _ in 0..qd {
        pos = read_name(m, pos)?.1 + 4;
    }
    let mut r = DnsRecords::default();
    for _ in 0..an + ns + ar {
        let (name, p) = read_name(m, pos)?;
        let (ty, len) = (n(p)?, n(p + 8)?);
        let d = p + 10;
        match ty {
            12 => r.ptr.push((name, read_name(m, d)?.0)),
            33 => r.srv.push((name, n(d + 4)? as u16, read_name(m, d + 6)?.0)),
            1 => r.a.push((
                name,
                Ipv4Addr::new(*m.get(d)?, *m.get(d + 1)?, *m.get(d + 2)?, *m.get(d + 3)?),
            )),
            16 => {
                let mut i = d;
                let mut strs = vec![];
                while i < d + len {
                    let l = *m.get(i)? as usize;
                    strs.push(String::from_utf8_lossy(m.get(i + 1..i + 1 + l)?).into_owned());
                    i += 1 + l;
                }
                r.txt.push((name, strs));
            }
            _ => {}
        }
        pos = d + len;
    }
    Some(r)
}

/// Cameras from an mDNS answer for `_rtsp._tcp`: the instance name, address, port and path.
pub fn parse_mdns_reply(m: &[u8], from: &str) -> Vec<CameraDescriptor> {
    let Some(r) = parse_dns(m) else { return vec![] };
    r.ptr
        .iter()
        .map(|(_, inst)| {
            let (port, target) = r
                .srv
                .iter()
                .find(|s| &s.0 == inst)
                .map(|s| (s.1, s.2.clone()))
                .unwrap_or((554, String::new()));
            let host =
                r.a.iter()
                    .find(|a| a.0 == target)
                    .map_or_else(|| from.to_owned(), |a| a.1.to_string());
            let path = r
                .txt
                .iter()
                .find(|t| &t.0 == inst)
                .and_then(|t| {
                    t.1.iter()
                        .find_map(|s| s.strip_prefix("path=").map(str::to_owned))
                })
                .unwrap_or_default();
            CameraDescriptor {
                id: format!("mdns:{inst}"),
                name: inst.split("._").next().unwrap_or(inst).to_owned(),
                rtsp_url: Some(format!(
                    "rtsp://{host}:{port}/{}",
                    path.trim_start_matches('/')
                )),
                host,
                found_via: vec![Found::Mdns],
                ..Default::default()
            }
        })
        .collect()
}

pub fn mdns_discovery(target: &str, window: Duration) -> Vec<CameraDescriptor> {
    let mut list = CameraList::default();
    for service in ["_rtsp._tcp.local", "_onvif._tcp.local"] {
        for (from, data) in ask(target, &mdns_query(service), window / 2) {
            for c in parse_mdns_reply(&data, &from.ip().to_string()) {
                list.add(c);
            }
        }
    }
    list.0
}

/// Where each probe asks. The defaults are the standard multicast groups.
pub struct Targets {
    pub ws: String,
    pub ssdp: String,
    pub mdns: String,
}

impl Default for Targets {
    fn default() -> Self {
        Self {
            ws: WS_DISCOVERY_ADDR.into(),
            ssdp: SSDP_ADDR.into(),
            mdns: MDNS_ADDR.into(),
        }
    }
}

/// All the probes at once, merged into one list.
pub fn discover(targets: &Targets, window: Duration) -> Vec<CameraDescriptor> {
    let (a, b, c) = (
        targets.ws.clone(),
        targets.ssdp.clone(),
        targets.mdns.clone(),
    );
    let h = [
        std::thread::spawn(move || ws_discovery(&a, window)),
        std::thread::spawn(move || ssdp_discovery(&b, window)),
        std::thread::spawn(move || mdns_discovery(&c, window)),
    ];
    let mut list = CameraList::default();
    for t in h {
        for cam in t.join().unwrap_or_default() {
            list.add(cam);
        }
    }
    list.0
}

#[doc(hidden)]
/// An mDNS answer as a camera would send it: PTR, SRV, TXT and A records, with the instance
/// name compressed against the service name.
pub fn test_mdns_answer(instance: &str, host: &str, ip: [u8; 4], port: u16, path: &str) -> Vec<u8> {
    let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
    let svc_at = m.len();
    dns_name("_rtsp._tcp.local", &mut m);
    let ptr_name =
        |m: &mut Vec<u8>| m.extend_from_slice(&[0xc0 | (svc_at >> 8) as u8, svc_at as u8]);
    // PTR _rtsp._tcp.local -> "<instance>._rtsp._tcp.local"
    m.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
    let mut rd = vec![instance.len() as u8];
    rd.extend_from_slice(instance.as_bytes());
    rd.extend_from_slice(&[0xc0 | (svc_at >> 8) as u8, svc_at as u8]);
    m.extend_from_slice(&(rd.len() as u16).to_be_bytes());
    let inst_at = m.len();
    m.extend_from_slice(&rd);
    let at = |pos: usize| [0xc0 | (pos >> 8) as u8, pos as u8];
    // SRV
    m.extend_from_slice(&at(inst_at));
    m.extend_from_slice(&[0, 33, 0, 1, 0, 0, 0, 120]);
    let mut srv = vec![0, 0, 0, 0];
    srv.extend_from_slice(&port.to_be_bytes());
    dns_name(host, &mut srv);
    m.extend_from_slice(&(srv.len() as u16).to_be_bytes());
    m.extend_from_slice(&srv);
    // TXT
    m.extend_from_slice(&at(inst_at));
    let txt = format!("path={path}");
    m.extend_from_slice(&[0, 16, 0, 1, 0, 0, 0, 120]);
    m.extend_from_slice(&((txt.len() + 1) as u16).to_be_bytes());
    m.push(txt.len() as u8);
    m.extend_from_slice(txt.as_bytes());
    // A
    dns_name(host, &mut m);
    m.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 120, 0, 4]);
    m.extend_from_slice(&ip);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_tags_are_found_with_any_namespace_prefix() {
        let x = "<a:Env><d:XAddrs> http://1.2.3.4/onvif http://[fe80::1]/x </d:XAddrs><XAddrs>plain</XAddrs><b:Empty/></a:Env>";
        assert_eq!(
            xml_tag(x, "XAddrs"),
            Some("http://1.2.3.4/onvif http://[fe80::1]/x")
        );
        assert_eq!(xml_tags(x, "XAddrs").len(), 2);
        assert_eq!(xml_tag(x, "Missing"), None);
        assert_eq!(xml_tag(x, "Empty"), Some(""));
    }

    #[test]
    fn a_probe_match_becomes_a_camera_with_name_model_and_address() {
        let reply = r#"<?xml version="1.0"?><s:Envelope xmlns:s="x"><s:Body><d:ProbeMatches><d:ProbeMatch><a:EndpointReference><a:Address>urn:uuid:11111111-2222-3333-4444-555555555555</a:Address></a:EndpointReference>
<d:Types>dn:NetworkVideoTransmitter</d:Types><d:Scopes>onvif://www.onvif.org/type/video_encoder onvif://www.onvif.org/name/Lobby_Cam onvif://www.onvif.org/hardware/IPC-X100 onvif://www.onvif.org/location/country/us</d:Scopes>
<d:XAddrs>http://192.168.1.50:8080/onvif/device_service http://[fe80::1]/onvif/device_service</d:XAddrs></d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"#;
        let v = parse_ws_reply(reply, "192.168.1.50");
        assert_eq!(v.len(), 1);
        let c = &v[0];
        assert_eq!(
            (
                c.id.as_str(),
                c.name.as_str(),
                c.host.as_str(),
                c.model.as_deref()
            ),
            (
                "urn:uuid:11111111-2222-3333-4444-555555555555",
                "Lobby Cam",
                "192.168.1.50",
                Some("IPC-X100")
            )
        );
        assert_eq!(
            c.onvif_xaddr.as_deref(),
            Some("http://192.168.1.50:8080/onvif/device_service")
        );
        assert!(parse_ws_reply("<junk/>", "x").is_empty());
    }

    #[test]
    fn ssdp_keeps_cameras_and_ignores_other_devices() {
        let cam = "HTTP/1.1 200 OK\r\nST: urn:schemas-upnp-org:device:Basic:1\r\nUSN: uuid:abc::urn:schemas-upnp-org:device:Basic:1\r\nSERVER: Linux/3.0 UPnP/1.0 IPCamera/1.0\r\nLOCATION: http://192.168.1.60:49152/desc.xml\r\n\r\n";
        let tv = "HTTP/1.1 200 OK\r\nST: upnp:rootdevice\r\nUSN: uuid:tv::upnp:rootdevice\r\nSERVER: Samsung TV UPnP/1.0\r\nLOCATION: http://192.168.1.70/d.xml\r\n\r\n";
        let c = parse_ssdp_reply(cam, "192.168.1.60").unwrap();
        assert_eq!(
            (c.id.as_str(), c.host.as_str()),
            ("uuid:abc", "192.168.1.60")
        );
        assert!(parse_ssdp_reply(tv, "192.168.1.70").is_none());
    }

    #[test]
    fn mdns_queries_and_answers_round_trip_with_name_compression() {
        let q = mdns_query("_rtsp._tcp.local");
        assert_eq!(&q[..12], [0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert!(q.ends_with(&[0, 12, 0x80, 1]));
        assert_eq!(read_name(&q, 12).unwrap().0, "_rtsp._tcp.local");
        let reply = super::test_mdns_answer(
            "Front Door",
            "front.local",
            [192, 168, 1, 77],
            8554,
            "/h264",
        );
        let v = parse_mdns_reply(&reply, "192.168.1.77");
        assert_eq!(v.len(), 1);
        assert_eq!(
            (v[0].name.as_str(), v[0].rtsp_url.as_deref()),
            ("Front Door", Some("rtsp://192.168.1.77:8554/h264"))
        );
        assert!(
            parse_mdns_reply(&reply[..20], "x").is_empty(),
            "a truncated answer is ignored"
        );
    }
}
