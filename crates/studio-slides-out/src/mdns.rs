//! Chromecast discovery: a one-shot multicast DNS query for `_googlecast._tcp.local` and the parsing
//! of the answers (PTR, SRV, TXT, A) into devices. The query is sent from an ordinary port, so
//! responders reply by unicast to us and we never clash with a system mDNS responder on port 5353.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::cast::CastDevice;

pub const SERVICE: &str = "_googlecast._tcp.local";
pub const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

fn put_name(out: &mut Vec<u8>, name: &str) {
    for label in name.split('.').filter(|l| !l.is_empty()) {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

/// A PTR query for the service (ID 0, one question).
pub fn build_query() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    put_name(&mut q, SERVICE);
    q.extend_from_slice(&[0, 12, 0, 1]); // PTR, IN
    q
}

fn read_name(p: &[u8], mut i: usize) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut end = None;
    let mut hops = 0;
    loop {
        let len = *p.get(i)? as usize;
        if len == 0 {
            i += 1;
            break;
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *p.get(i + 1)? as usize;
            end.get_or_insert(i + 2);
            i = ptr;
            hops += 1;
            if hops > 16 {
                return None;
            }
            continue;
        }
        let label = p.get(i + 1..i + 1 + len)?;
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(&String::from_utf8_lossy(label));
        i += 1 + len;
    }
    Some((out, end.unwrap_or(i)))
}

#[derive(Default, Debug)]
struct Records {
    ptr: Vec<(String, String)>,          // service -> instance
    srv: HashMap<String, (String, u16)>, // instance -> (host, port)
    txt: HashMap<String, HashMap<String, String>>,
    a: HashMap<String, Ipv4Addr>,
}

fn parse_records(p: &[u8], r: &mut Records) -> Option<()> {
    let qd = u16::from_be_bytes([*p.get(4)?, *p.get(5)?]) as usize;
    let rr = u16::from_be_bytes([*p.get(6)?, *p.get(7)?]) as usize
        + u16::from_be_bytes([*p.get(8)?, *p.get(9)?]) as usize
        + u16::from_be_bytes([*p.get(10)?, *p.get(11)?]) as usize;
    let mut i = 12;
    for _ in 0..qd {
        let (_, n) = read_name(p, i)?;
        i = n + 4;
    }
    for _ in 0..rr {
        let (name, n) = read_name(p, i)?;
        let ty = u16::from_be_bytes([*p.get(n)?, *p.get(n + 1)?]);
        let rdlen = u16::from_be_bytes([*p.get(n + 8)?, *p.get(n + 9)?]) as usize;
        let rd = n + 10;
        let data = p.get(rd..rd + rdlen)?;
        match ty {
            12 => {
                let (inst, _) = read_name(p, rd)?;
                r.ptr.push((name, inst));
            }
            33 if data.len() >= 6 => {
                let port = u16::from_be_bytes([data[4], data[5]]);
                let (host, _) = read_name(p, rd + 6)?;
                r.srv.insert(name, (host, port));
            }
            16 => {
                let mut kv = HashMap::new();
                let mut j = 0;
                while j < data.len() {
                    let l = data[j] as usize;
                    let s = String::from_utf8_lossy(data.get(j + 1..j + 1 + l)?).into_owned();
                    if let Some((k, v)) = s.split_once('=') {
                        kv.insert(k.to_owned(), v.to_owned());
                    }
                    j += 1 + l;
                }
                r.txt.insert(name, kv);
            }
            1 if data.len() == 4 => {
                r.a.insert(name, Ipv4Addr::new(data[0], data[1], data[2], data[3]));
            }
            _ => {}
        }
        i = rd + rdlen;
    }
    Some(())
}

fn devices_from(r: &Records) -> Vec<CastDevice> {
    let mut out = Vec::new();
    for (svc, inst) in &r.ptr {
        if !svc.eq_ignore_ascii_case(SERVICE) {
            continue;
        }
        let (Some((host, port)), Some(txt)) = (r.srv.get(inst), r.txt.get(inst)) else {
            continue;
        };
        let Some(ip) = r.a.get(host) else { continue };
        out.push(CastDevice {
            name: txt.get("fn").cloned().unwrap_or_else(|| inst.clone()),
            model: txt.get("md").cloned().unwrap_or_default(),
            id: txt.get("id").cloned().unwrap_or_default(),
            addr: IpAddr::V4(*ip),
            port: *port,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.id == b.id && !a.id.is_empty());
    out
}

/// Parse a set of response packets into devices (separate from the network so it is testable).
pub fn parse_responses(packets: &[Vec<u8>]) -> Vec<CastDevice> {
    let mut r = Records::default();
    for p in packets {
        let _ = parse_records(p, &mut r);
    }
    devices_from(&r)
}

/// Ask the network for Chromecasts and listen for `listen_for`. `target` is the multicast group, or a
/// test responder's address.
pub fn discover(target: SocketAddr, listen_for: Duration) -> std::io::Result<Vec<CastDevice>> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    sock.set_read_timeout(Some(Duration::from_millis(200)))?;
    sock.send_to(&build_query(), target)?;
    let start = Instant::now();
    let mut packets = Vec::new();
    let mut buf = [0u8; 9000];
    while start.elapsed() < listen_for {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            packets.push(buf[..n].to_vec());
        }
    }
    Ok(parse_responses(&packets))
}

/// Build the response a Chromecast sends (used by the test responder).
pub fn build_response(
    instance: &str,
    host: &str,
    ip: Ipv4Addr,
    port: u16,
    txt: &[(&str, &str)],
) -> Vec<u8> {
    let full = format!("{instance}.{SERVICE}");
    let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
    let rec = |p: &mut Vec<u8>, name: &str, ty: u16, rdata: Vec<u8>| {
        put_name(p, name);
        p.extend_from_slice(&ty.to_be_bytes());
        p.extend_from_slice(&[0x80, 1, 0, 0, 0, 120]);
        p.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        p.extend_from_slice(&rdata);
    };
    let mut ptr = Vec::new();
    put_name(&mut ptr, &full);
    rec(&mut p, SERVICE, 12, ptr);
    let mut srv = vec![0, 0, 0, 0];
    srv.extend_from_slice(&port.to_be_bytes());
    put_name(&mut srv, host);
    rec(&mut p, &full, 33, srv);
    let mut t = Vec::new();
    for (k, v) in txt {
        let s = format!("{k}={v}");
        t.push(s.len() as u8);
        t.extend_from_slice(s.as_bytes());
    }
    rec(&mut p, &full, 16, t);
    rec(&mut p, host, 1, ip.octets().to_vec());
    p
}
