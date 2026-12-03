use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use studio_captions::Cue;
use studio_io::caption_post::CaptionOutbox;

#[derive(Debug, Clone)]
struct Req {
    path: String,
    body: String,
}

/// A caption server that can fail on demand: `fail[n]` for the n-th request is "500", "hang up
/// without answering" or "accept it but hang up before answering" (the case that tempts a
/// client into sending twice).
fn server(fail: Vec<&'static str>) -> (String, Arc<Mutex<Vec<Req>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let log: Arc<Mutex<Vec<Req>>> = Arc::default();
    let l2 = log.clone();
    std::thread::spawn(move || {
        for (n, s) in l.incoming().enumerate() {
            let mut s = s.unwrap();
            let mut buf = vec![0u8; 8192];
            let mut got = 0;
            let (head_end, len) = loop {
                let k = s.read(&mut buf[got..]).unwrap_or(0);
                if k == 0 {
                    break (0, 0);
                }
                got += k;
                let text = String::from_utf8_lossy(&buf[..got]).into_owned();
                if let Some(h) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if got >= h + 4 + len {
                        break (h + 4, len);
                    }
                }
            };
            if head_end == 0 {
                continue;
            }
            let text = String::from_utf8_lossy(&buf[..head_end + len]).into_owned();
            let path = text.split_whitespace().nth(1).unwrap().to_owned();
            let req = Req {
                path,
                body: text[head_end..].to_owned(),
            };
            match fail.get(n).copied().unwrap_or("ok") {
                "hangup" => continue,
                "500" => {
                    let _ = s.write_all(
                        b"HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
                "lose-reply" => l2.lock().unwrap().push(req),
                _ => {
                    l2.lock().unwrap().push(req);
                    let _ = s.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            }
        }
    });
    (
        format!("http://127.0.0.1:{port}/closedcaption?cid=SECRET-CID&signature=ABC"),
        log,
    )
}

fn cue(id: u64, t: &str) -> Cue {
    Cue {
        id,
        start_us: id * 1_000_000,
        end_us: id * 1_000_000 + 900_000,
        text: t.into(),
        provisional: false,
    }
}

#[test]
fn batches_go_out_with_increasing_sequence_numbers() {
    let (url, log) = server(vec![]);
    let mut o = CaptionOutbox::new(&url, 1_700_000_000_000).unwrap();
    assert!(o.push_cue(cue(1, "One")));
    assert!(
        !o.push_cue(cue(1, "One again")),
        "same id is not queued twice"
    );
    assert!(!o.push_cue(Cue {
        provisional: true,
        ..cue(9, "guess")
    }));
    o.flush().unwrap();
    o.push_cue(cue(2, "Two"));
    o.push_cue(cue(3, "Three"));
    o.flush().unwrap();
    o.flush().unwrap(); // nothing pending: nothing sent
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    assert!(
        log[0].path.ends_with("&seq=1") && log[1].path.ends_with("&seq=2"),
        "{log:?}"
    );
    assert!(log[0]
        .path
        .starts_with("/closedcaption?cid=SECRET-CID&signature=ABC"));
    assert!(log[1].body.contains("Two\n") && log[1].body.contains("Three\n"));
    assert_eq!(o.backlog(), 0);
}

#[test]
fn failures_keep_the_batch_and_the_sequence_number_until_it_is_accepted() {
    // Request 0: server error. 1: hangs up. 2: accepted but the reply is lost. 3+: fine.
    let (url, log) = server(vec!["500", "hangup", "lose-reply"]);
    let mut o = CaptionOutbox::new(&url, 0).unwrap();
    o.push_cue(cue(1, "First"));
    assert!(o.flush().is_err());
    assert!(o.flush().is_err());
    // While the first batch is stuck, new cues wait behind it and do not change it.
    o.push_cue(cue(2, "Second"));
    assert!(o.flush().is_err()); // accepted by the server, reply lost: the client cannot know
    assert_eq!(o.backlog(), 2);
    o.flush().unwrap(); // the identical batch is sent again with the identical number
    o.flush().unwrap(); // now the second cue goes, as seq 2
    let log = log.lock().unwrap();
    let by_seq: Vec<(&str, &str)> = log
        .iter()
        .map(|r| (r.path.rsplit("seq=").next().unwrap(), r.body.as_str()))
        .collect();
    assert_eq!(by_seq[0].0, "1");
    assert_eq!(
        by_seq[1], by_seq[0],
        "the retry is byte for byte the same batch"
    );
    assert_eq!(by_seq[2].0, "2");
    assert!(by_seq[2].1.contains("Second") && !by_seq[2].1.contains("First"));
    // A server that keeps one copy per sequence number ends with every cue exactly once.
    let mut unique: Vec<(&str, &str)> = by_seq.clone();
    unique.dedup_by_key(|r| r.0);
    assert_eq!(unique.len(), 2);
    assert_eq!(o.backlog(), 0);
}

#[test]
fn errors_never_contain_the_secret_address() {
    let (url, _) = server(vec!["500"]);
    let mut o = CaptionOutbox::new(&url, 0).unwrap();
    o.push_cue(cue(1, "x"));
    let e = o.flush().unwrap_err();
    assert!(!e.contains("SECRET-CID") && !e.contains("signature"), "{e}");
    assert!(e.contains("500"));
}
