//! Live chat from the platforms into one feed for the Comments panel.
//!
//! - **Twitch** chat is read anonymously over IRC (`justinfan` user, no password, no account): the
//!   same way any public chat viewer does. TLS on the standard port by default.
//! - **YouTube Live** chat needs the owner's own API key (a settings field; the key is kept in the
//!   credential store and never in state): the video's live chat is found with the Data API and its
//!   messages are polled at the interval the service asks for. The messages endpoint costs API
//!   quota on the owner's key; this is an owner item to confirm against their quota.
//! - Facebook and others only offer chat through their official APIs with the user's own token;
//!   they are not built.
//!
//! Every message becomes a [`ChatMessage`] in a [`ChatHub`], which keeps the newest few hundred.

use crate::http::{request, Url};
use crate::rtmp::Transport;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ChatMessage {
    /// Increases with each message the hub takes in (a feed asks for "after n").
    pub seq: u64,
    pub id: String,
    pub platform: &'static str,
    pub author: String,
    pub text: String,
    /// Milliseconds since the Unix epoch, as the platform says (now when it does not).
    pub at_ms: u64,
}

#[derive(Default)]
struct HubInner {
    seq: u64,
    messages: VecDeque<ChatMessage>,
}

#[derive(Clone, Default)]
pub struct ChatHub(Arc<Mutex<HubInner>>);

impl ChatHub {
    const KEEP: usize = 300;

    pub fn push(&self, platform: &'static str, id: &str, author: &str, text: &str, at_ms: u64) {
        let mut h = self.0.lock().unwrap();
        h.seq += 1;
        let seq = h.seq;
        h.messages.push_back(ChatMessage {
            seq,
            id: id.to_owned(),
            platform,
            author: author.to_owned(),
            text: text.to_owned(),
            at_ms,
        });
        while h.messages.len() > Self::KEEP {
            h.messages.pop_front();
        }
    }

    /// The newest `n` messages, oldest first.
    pub fn recent(&self, n: usize) -> Vec<ChatMessage> {
        let h = self.0.lock().unwrap();
        let skip = h.messages.len().saturating_sub(n);
        h.messages.iter().skip(skip).cloned().collect()
    }

    /// Messages after sequence number `seq`.
    pub fn after(&self, seq: u64) -> Vec<ChatMessage> {
        let h = self.0.lock().unwrap();
        h.messages.iter().filter(|m| m.seq > seq).cloned().collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChatState {
    Connecting,
    Connected,
    Reconnecting,
    /// Cannot work without the user doing something; the text is fit to show.
    Failed(String),
    Stopped,
}

/// A running chat reader.
#[derive(Debug)]
pub struct ChatConnection {
    state: Arc<Mutex<ChatState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ChatConnection {
    pub fn state(&self) -> ChatState {
        self.state.lock().unwrap().clone()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        *self.state.lock().unwrap() = ChatState::Stopped;
    }
}

impl Drop for ChatConnection {
    fn drop(&mut self) {
        self.stop();
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

// ------------------------------------------------------------------ Twitch

/// Where Twitch chat is (tests point it at a stand-in).
#[derive(Clone, Debug)]
pub struct TwitchEndpoint {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

impl Default for TwitchEndpoint {
    fn default() -> Self {
        Self {
            host: "irc.chat.twitch.tv".into(),
            port: 6697,
            tls: true,
        }
    }
}

/// A channel name as people write it: `name`, `#name` or the channel's web address.
pub fn twitch_channel(input: &str) -> Result<String, String> {
    let t = input.trim().trim_end_matches('/');
    let t = t.rsplit('/').next().unwrap_or(t).trim_start_matches('#');
    let t = t.to_ascii_lowercase();
    if (1..=25).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(t)
    } else {
        Err("That is not a Twitch channel name. Use the name from the channel's address, such as 'shroud'.".into())
    }
}

fn unescape_tag(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('s') => out.push(' '),
                Some(':') => out.push(';'),
                Some('r') => out.push('\r'),
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One IRC line: tags, source nick, command, parameters, trailing text.
struct Irc<'a> {
    tags: Vec<(&'a str, String)>,
    nick: &'a str,
    command: &'a str,
    params: &'a str,
    trailing: &'a str,
}

fn parse_irc(line: &str) -> Option<Irc<'_>> {
    let mut rest = line.trim_end_matches(['\r', '\n']);
    let mut tags = vec![];
    if let Some(r) = rest.strip_prefix('@') {
        let (t, after) = r.split_once(' ')?;
        for kv in t.split(';') {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            tags.push((k, unescape_tag(v)));
        }
        rest = after.trim_start();
    }
    let mut nick = "";
    if let Some(r) = rest.strip_prefix(':') {
        let (src, after) = r.split_once(' ')?;
        nick = src.split('!').next().unwrap_or(src);
        rest = after.trim_start();
    }
    let (head, trailing) = match rest.split_once(" :") {
        Some((h, t)) => (h, t),
        None => (rest, ""),
    };
    let (command, params) = head.split_once(' ').unwrap_or((head, ""));
    Some(Irc {
        tags,
        nick,
        command,
        params,
        trailing,
    })
}

/// Read a Twitch channel's chat into `hub`, reconnecting by itself.
pub fn connect_twitch(
    hub: ChatHub,
    channel: &str,
    endpoint: TwitchEndpoint,
) -> Result<ChatConnection, String> {
    let channel = twitch_channel(channel)?;
    let state = Arc::new(Mutex::new(ChatState::Connecting));
    let stop = Arc::new(AtomicBool::new(false));
    let (st, sp) = (state.clone(), stop.clone());
    let thread = std::thread::spawn(move || {
        let mut attempt = 0u32;
        while !sp.load(Ordering::SeqCst) {
            match twitch_session(&hub, &channel, &endpoint, &st, &sp) {
                Ok(()) => attempt = 0,
                Err(SessionEnd::Fatal(m)) => {
                    *st.lock().unwrap() = ChatState::Failed(m);
                    return;
                }
                Err(SessionEnd::Lost) => attempt += 1,
            }
            if sp.load(Ordering::SeqCst) {
                break;
            }
            *st.lock().unwrap() = ChatState::Reconnecting;
            let wait = Duration::from_millis(250u64 << attempt.min(6)).min(Duration::from_secs(15));
            let until = Instant::now() + wait;
            while Instant::now() < until && !sp.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    Ok(ChatConnection {
        state,
        stop,
        thread: Some(thread),
    })
}

enum SessionEnd {
    /// Retrying will not help.
    Fatal(String),
    /// The connection ended; try again.
    Lost,
}

fn twitch_session(
    hub: &ChatHub,
    channel: &str,
    ep: &TwitchEndpoint,
    state: &Arc<Mutex<ChatState>>,
    stop: &AtomicBool,
) -> Result<(), SessionEnd> {
    let timeout = Duration::from_millis(500);
    let mut io: Box<dyn Transport> = if ep.tls {
        crate::tls::connect(&ep.host, ep.port, timeout, crate::tls::client_config(&[]))
            .map_err(|_| SessionEnd::Lost)?
    } else {
        Box::new(
            crate::rtmp::tcp_connect(&ep.host, ep.port, timeout).map_err(|_| SessionEnd::Lost)?,
        )
    };
    let mut nick = [0u8; 2];
    let _ = getrandom::fill(&mut nick);
    let hello = format!(
        "CAP REQ :twitch.tv/tags twitch.tv/commands\r\nPASS SCHMOOPIIE\r\nNICK justinfan{}\r\nJOIN #{channel}\r\n",
        10_000 + u32::from(u16::from_le_bytes(nick)) % 80_000
    );
    io.write_all(hello.as_bytes())
        .map_err(|_| SessionEnd::Lost)?;
    io.flush().map_err(|_| SessionEnd::Lost)?;
    let mut buf: Vec<u8> = vec![];
    let mut chunk = [0u8; 4096];
    let mut joined = false;
    let mut last_data = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        match io.read(&mut chunk) {
            Ok(0) => return Err(SessionEnd::Lost),
            Ok(n) => {
                last_data = Instant::now();
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                // Twitch pings every few minutes; a long silence means the link is dead.
                if last_data.elapsed() > Duration::from_secs(400) {
                    return Err(SessionEnd::Lost);
                }
                continue;
            }
            Err(_) => return Err(SessionEnd::Lost),
        }
        while let Some(p) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=p).collect();
            let line = String::from_utf8_lossy(&line).into_owned();
            let Some(m) = parse_irc(&line) else { continue };
            match m.command {
                "PING" => {
                    let pong = format!(
                        "PONG :{}\r\n",
                        if m.trailing.is_empty() {
                            "tmi.twitch.tv"
                        } else {
                            m.trailing
                        }
                    );
                    let _ = io.write_all(pong.as_bytes());
                    let _ = io.flush();
                }
                "JOIN" | "366" | "ROOMSTATE" if !joined => {
                    joined = true;
                    *state.lock().unwrap() = ChatState::Connected;
                }
                "RECONNECT" => return Err(SessionEnd::Lost),
                "NOTICE" => {
                    let id = m
                        .tags
                        .iter()
                        .find(|(k, _)| *k == "msg-id")
                        .map(|(_, v)| v.as_str());
                    match id {
                        Some("msg_channel_suspended") => {
                            return Err(SessionEnd::Fatal(
                                "That Twitch channel is suspended.".into(),
                            ))
                        }
                        Some("msg_banned") => {
                            return Err(SessionEnd::Fatal(
                                "Twitch does not let this connection read that channel.".into(),
                            ))
                        }
                        _ => {}
                    }
                }
                "PRIVMSG" => {
                    let tag = |k: &str| {
                        m.tags
                            .iter()
                            .find(|(x, _)| *x == k)
                            .map(|(_, v)| v.as_str())
                    };
                    let author = tag("display-name")
                        .filter(|v| !v.is_empty())
                        .unwrap_or(m.nick);
                    let text = m.trailing.strip_prefix("\u{1}ACTION ").map_or_else(
                        || m.trailing.to_owned(),
                        |t| format!("/me {}", t.trim_end_matches('\u{1}')),
                    );
                    let at = tag("tmi-sent-ts")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or_else(now_ms);
                    hub.push("twitch", tag("id").unwrap_or(""), author, &text, at);
                    let _ = m.params;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

// ----------------------------------------------------------------- YouTube

/// Where the YouTube Data API is (tests point it at a stand-in).
pub const YOUTUBE_API: &str = "https://www.googleapis.com/youtube/v3";

/// A video id from what people paste: the id, a watch address, a share address or a live address.
pub fn youtube_video_id(input: &str) -> Result<String, String> {
    let t = input.trim();
    let id = if let Some((_, q)) = t.split_once("v=") {
        q.split(['&', '#']).next().unwrap_or(q)
    } else if t.contains("youtu.be/") || t.contains("/live/") {
        t.rsplit('/')
            .next()
            .unwrap_or(t)
            .split(['?', '#'])
            .next()
            .unwrap_or(t)
    } else {
        t
    };
    if id.len() >= 6
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Ok(id.to_owned())
    } else {
        Err("That is not a YouTube video address. Paste the address of the live video.".into())
    }
}

fn api_get(base: &str, path: &str, query: &str) -> Result<serde_json::Value, String> {
    let url =
        Url::parse(&format!("{base}/{path}?{query}")).ok_or("The YouTube address is not valid.")?;
    let r = request(
        &url,
        "GET",
        &[("Accept", "application/json".to_owned())],
        "",
        Duration::from_secs(10),
        None,
    )
    .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
    match r.status {
        200 => Ok(v),
        400 | 403 | 404 => {
            let reason = v["error"]["errors"][0]["reason"].as_str().unwrap_or("");
            Err(match reason {
                "quotaExceeded" | "rateLimitExceeded" => {
                    "The YouTube API key has used up its daily allowance. Try again tomorrow or use another key.".into()
                }
                "keyInvalid" | "badRequest" => "YouTube did not accept that API key. Check it in Settings.".into(),
                "liveChatDisabled" => "Chat is turned off for that live video.".into(),
                "liveChatEnded" => "That live video's chat has ended.".into(),
                "forbidden" | "accessNotConfigured" => "That key is not allowed to use the YouTube Data API. Turn the API on for it in Google Cloud.".into(),
                _ => format!("YouTube refused the request (code {}).", r.status),
            })
        }
        s => Err(format!("YouTube answered with an error ({s}).")),
    }
}

/// Read a YouTube live video's chat with the owner's own API key.
pub fn connect_youtube(
    hub: ChatHub,
    api_key: &str,
    video: &str,
    api_base: &str,
) -> Result<ChatConnection, String> {
    if api_key.trim().is_empty() {
        return Err("Paste your YouTube API key in Settings first (a free key from Google Cloud with the YouTube Data API turned on).".into());
    }
    let video = youtube_video_id(video)?;
    let (key, base) = (
        api_key.trim().to_owned(),
        api_base.trim_end_matches('/').to_owned(),
    );
    let state = Arc::new(Mutex::new(ChatState::Connecting));
    let stop = Arc::new(AtomicBool::new(false));
    let (st, sp) = (state.clone(), stop.clone());
    let thread =
        std::thread::spawn(move || {
            let fail = |m: String| *st.lock().unwrap() = ChatState::Failed(m);
            let details = match api_get(
                &base,
                "videos",
                &format!("part=liveStreamingDetails&id={video}&key={key}"),
            ) {
                Ok(v) => v,
                Err(e) => return fail(e),
            };
            let Some(chat_id) = details["items"][0]["liveStreamingDetails"]["activeLiveChatId"]
                .as_str()
                .map(str::to_owned)
            else {
                return fail("That video has no live chat right now (is it live?).".into());
            };
            *st.lock().unwrap() = ChatState::Connected;
            let mut page = String::new();
            let mut seen = std::collections::HashSet::new();
            while !sp.load(Ordering::SeqCst) {
                let q =
                    format!(
                "liveChatId={chat_id}&part=snippet,authorDetails&maxResults=200&key={key}{}",
                if page.is_empty() { String::new() } else { format!("&pageToken={page}") }
            );
                let wait = match api_get(&base, "liveChat/messages", &q) {
                    Ok(v) => {
                        *st.lock().unwrap() = ChatState::Connected;
                        for m in v["items"].as_array().cloned().unwrap_or_default() {
                            let id = m["id"].as_str().unwrap_or("").to_owned();
                            if !seen.insert(id.clone()) {
                                continue;
                            }
                            let text = m["snippet"]["displayMessage"].as_str().unwrap_or("");
                            if text.is_empty() {
                                continue;
                            }
                            hub.push(
                                "youtube",
                                &id,
                                m["authorDetails"]["displayName"]
                                    .as_str()
                                    .unwrap_or("Viewer"),
                                text,
                                now_ms(),
                            );
                        }
                        page = v["nextPageToken"].as_str().unwrap_or("").to_owned();
                        Duration::from_millis(
                            v["pollingIntervalMillis"]
                                .as_u64()
                                .unwrap_or(5000)
                                .clamp(200, 30_000),
                        )
                    }
                    Err(e)
                        if e.contains("allowance")
                            || e.contains("API key")
                            || e.contains("not allowed")
                            || e.contains("ended") =>
                    {
                        return fail(e)
                    }
                    Err(_) => {
                        *st.lock().unwrap() = ChatState::Reconnecting;
                        Duration::from_secs(5)
                    }
                };
                let until = Instant::now() + wait;
                while Instant::now() < until && !sp.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
    Ok(ChatConnection {
        state,
        stop,
        thread: Some(thread),
    })
}
