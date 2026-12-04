//! Live chat against stand-in servers on loopback: an IRC server that speaks as Twitch does
//! (tags, PING, RECONNECT, a message with escapes and an emote action) and a stand-in for the
//! YouTube Data API (video details, then chat pages with the polling interval).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use studio_io::chat::*;

fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(secs), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn names_and_addresses_are_read_as_people_write_them() {
    assert_eq!(twitch_channel("#Shroud").unwrap(), "shroud");
    assert_eq!(
        twitch_channel("https://www.twitch.tv/Some_One/").unwrap(),
        "some_one"
    );
    assert!(twitch_channel("not a channel!")
        .unwrap_err()
        .contains("channel name"));
    assert_eq!(
        youtube_video_id("https://www.youtube.com/watch?v=abc123XYZ_-&t=5").unwrap(),
        "abc123XYZ_-"
    );
    assert_eq!(
        youtube_video_id("https://youtu.be/abc123XYZ_-?si=q").unwrap(),
        "abc123XYZ_-"
    );
    assert_eq!(
        youtube_video_id("https://www.youtube.com/live/abc123XYZ_-").unwrap(),
        "abc123XYZ_-"
    );
    assert!(youtube_video_id("hello world").is_err());
}

/// An IRC stand-in: first connection gets two messages and a PING (expects a PONG), then a
/// RECONNECT; the second connection gets one more message.
fn irc_server() -> (u16, Arc<Mutex<Vec<String>>>, Arc<AtomicU32>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let conns = Arc::new(AtomicU32::new(0));
    let (s2, c2) = (seen.clone(), conns.clone());
    std::thread::spawn(move || {
        for sock in l.incoming().flatten() {
            let n = c2.fetch_add(1, Ordering::SeqCst) + 1;
            let s3 = s2.clone();
            std::thread::spawn(move || serve(sock, n, s3));
        }
    });
    (port, seen, conns)
}

fn serve(mut sock: TcpStream, n: u32, seen: Arc<Mutex<Vec<String>>>) {
    let mut r = BufReader::new(sock.try_clone().unwrap());
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        seen.lock().unwrap().push(line.trim().to_owned());
        if line.starts_with("JOIN") {
            break;
        }
    }
    let msgs = if n == 1 {
        "@badge-info=;color=#FF0000;display-name=Alice\\sB;id=m1;tmi-sent-ts=1700000000123 :alice!alice@alice.tmi.twitch.tv PRIVMSG #chan :hello world\r\n\
         @display-name=;id=m2 :bob!bob@bob.tmi.twitch.tv PRIVMSG #chan :\u{1}ACTION waves\u{1}\r\n\
         PING :tmi.twitch.tv\r\n"
    } else {
        "@display-name=Carol;id=m3 :carol!carol@carol.tmi.twitch.tv PRIVMSG #chan :back again\r\n"
    };
    sock.write_all(b":tmi.twitch.tv 001 justinfan1 :Welcome\r\n:justinfan1!justinfan1@justinfan1.tmi.twitch.tv JOIN #chan\r\n").unwrap();
    sock.write_all(msgs.as_bytes()).unwrap();
    if n == 1 {
        // wait for the PONG, then ask the client to reconnect
        loop {
            line.clear();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            seen.lock().unwrap().push(line.trim().to_owned());
            if line.starts_with("PONG") {
                break;
            }
        }
        sock.write_all(b":tmi.twitch.tv RECONNECT\r\n").unwrap();
    } else {
        std::thread::sleep(Duration::from_secs(5));
    }
}

#[test]
fn twitch_chat_is_read_anonymously_answers_pings_and_reconnects() {
    let (port, seen, conns) = irc_server();
    let hub = ChatHub::default();
    let mut c = connect_twitch(
        hub.clone(),
        "#Chan",
        TwitchEndpoint {
            host: "127.0.0.1".into(),
            port,
            tls: false,
        },
    )
    .unwrap();
    wait("three messages across a reconnect", 20, || {
        hub.recent(10).len() >= 3
    });
    let m = hub.recent(10);
    assert_eq!(
        (
            m[0].author.as_str(),
            m[0].text.as_str(),
            m[0].at_ms,
            m[0].platform
        ),
        ("Alice B", "hello world", 1_700_000_000_123, "twitch"),
        "tags are read and unescaped"
    );
    assert_eq!(
        (m[1].author.as_str(), m[1].text.as_str()),
        ("bob", "/me waves")
    );
    assert_eq!(m[2].text, "back again");
    assert!(
        conns.load(Ordering::SeqCst) >= 2,
        "reconnected after RECONNECT"
    );
    assert_eq!(c.state(), ChatState::Connected);
    let sent = seen.lock().unwrap().join("|");
    assert!(sent.contains("NICK justinfan"), "anonymous: {sent}");
    assert!(sent.contains("PASS SCHMOOPIIE") && sent.contains("JOIN #chan"));
    assert!(sent.contains("twitch.tv/tags"), "asks for tags");
    assert!(sent.contains("PONG"), "answers the PING");
    assert_eq!(hub.after(m[1].seq).len(), 1);
    c.stop();
    assert_eq!(c.state(), ChatState::Stopped);
}

/// A stand-in for the YouTube Data API.
fn youtube_api(live: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let reqs = Arc::new(Mutex::new(Vec::<String>::new()));
    let r2 = reqs.clone();
    let polls = Arc::new(AtomicU32::new(0));
    std::thread::spawn(move || {
        for mut sock in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..n]).into_owned();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_owned();
            r2.lock().unwrap().push(path.clone());
            let (status, body) = if path.starts_with("/videos") {
                if path.contains("key=BAD") {
                    (
                        "403 Forbidden",
                        r#"{"error":{"errors":[{"reason":"keyInvalid"}]}}"#.to_owned(),
                    )
                } else if live {
                    (
                        "200 OK",
                        r#"{"items":[{"liveStreamingDetails":{"activeLiveChatId":"CHAT1"}}]}"#
                            .to_owned(),
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"items":[{"liveStreamingDetails":{}}]}"#.to_owned(),
                    )
                }
            } else if path.starts_with("/liveChat/messages") {
                let n = polls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    ("200 OK", r#"{"pollingIntervalMillis":250,"nextPageToken":"P2","items":[
                      {"id":"y1","snippet":{"displayMessage":"first!"},"authorDetails":{"displayName":"Dana"}},
                      {"id":"y2","snippet":{"displayMessage":"second"},"authorDetails":{"displayName":"Eli"}}]}"#.to_owned())
                } else {
                    ("200 OK", r#"{"pollingIntervalMillis":250,"nextPageToken":"P3","items":[
                      {"id":"y2","snippet":{"displayMessage":"second"},"authorDetails":{"displayName":"Eli"}},
                      {"id":"y3","snippet":{"displayMessage":"third"},"authorDetails":{"displayName":"Fay"}}]}"#.to_owned())
                }
            } else {
                ("404 Not Found", "{}".to_owned())
            };
            let _ = sock.write_all(
                format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes(),
            );
        }
    });
    (base, reqs)
}

#[test]
fn youtube_chat_is_polled_with_the_owners_key_without_repeats() {
    let (base, reqs) = youtube_api(true);
    let hub = ChatHub::default();
    let mut c = connect_youtube(hub.clone(), "KEY123", "https://youtu.be/vid12345", &base).unwrap();
    wait("three distinct messages", 15, || hub.recent(10).len() >= 3);
    let texts: Vec<String> = hub.recent(10).iter().map(|m| m.text.clone()).collect();
    assert_eq!(
        texts,
        ["first!", "second", "third"],
        "the repeated message appears once"
    );
    assert_eq!(hub.recent(1)[0].author, "Fay");
    let r = reqs.lock().unwrap().join(" ");
    assert!(
        r.contains("id=vid12345") && r.contains("liveChatId=CHAT1") && r.contains("pageToken=P2"),
        "{r}"
    );
    c.stop();
}

#[test]
fn youtube_problems_are_said_in_words() {
    let hub = ChatHub::default();
    assert!(connect_youtube(hub.clone(), "", "vid12345", "http://x")
        .unwrap_err()
        .contains("API key"));
    assert!(connect_youtube(hub.clone(), "K", "!!", "http://x")
        .unwrap_err()
        .contains("not a YouTube"));
    let (base, _) = youtube_api(false);
    let c = connect_youtube(hub.clone(), "K", "vid12345", &base).unwrap();
    wait("not live", 10, || matches!(c.state(), ChatState::Failed(_)));
    match c.state() {
        ChatState::Failed(m) => assert!(m.contains("no live chat"), "{m}"),
        s => panic!("{s:?}"),
    }
    let c = connect_youtube(hub, "BAD", "vid12345", &base).unwrap();
    wait("bad key", 10, || matches!(c.state(), ChatState::Failed(_)));
    match c.state() {
        ChatState::Failed(m) => assert!(m.contains("API key") && !m.contains("BAD"), "{m}"),
        s => panic!("{s:?}"),
    }
}
