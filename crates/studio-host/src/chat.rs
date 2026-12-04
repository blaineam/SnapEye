//! Live chat from Twitch and YouTube into the Comments panel: connect and disconnect from a
//! channel or a live video, the newest messages in the state. The YouTube API key is the owner's
//! own, kept in the credential store and never shown back.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use studio_core::time::Micros;
use studio_core::ui::{PressError, StateView, Surface};
use studio_io::chat::{
    connect_twitch, connect_youtube, ChatConnection, ChatHub, ChatState, TwitchEndpoint,
    YOUTUBE_API,
};
use studio_io::secrets::SecretStore;

const YT_KEY_ACCOUNT: &str = "chat-key/youtube";

struct Source {
    id: String,
    platform: &'static str,
    target: String,
    conn: ChatConnection,
}

pub struct ChatSurface {
    hub: ChatHub,
    store: Arc<dyn SecretStore>,
    sources: Mutex<Vec<Source>>,
    twitch: TwitchEndpoint,
    youtube_api: String,
}

impl ChatSurface {
    pub fn hub(&self) -> ChatHub {
        self.hub.clone()
    }

    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self {
            hub: ChatHub::default(),
            store,
            sources: Mutex::new(vec![]),
            twitch: TwitchEndpoint::default(),
            youtube_api: YOUTUBE_API.to_owned(),
        }
    }
}

impl Surface for ChatSurface {
    fn state(&self) -> StateView {
        let sources: Vec<Value> = self
            .sources
            .lock()
            .unwrap()
            .iter()
            .map(|s| {
                let (state, message) = match s.conn.state() {
                    ChatState::Connecting => ("connecting", String::new()),
                    ChatState::Connected => ("connected", String::new()),
                    ChatState::Reconnecting => ("reconnecting", "Lost the connection; trying again.".to_owned()),
                    ChatState::Failed(m) => ("error", m),
                    ChatState::Stopped => ("stopped", String::new()),
                };
                json!({"id": s.id, "platform": s.platform, "target": s.target, "state": state, "message": message})
            })
            .collect();
        StateView {
            items: vec![json!({
                "kind": "chat", "id": "chat",
                "sources": sources,
                "messages": self.hub.recent(100),
                "youtubeKeySet": self.store.get(YT_KEY_ACCOUNT).ok().flatten().is_some(),
            })],
            ..Default::default()
        }
    }

    fn press(&mut self, _now: Micros, id: &str, arg: Option<&Value>) -> Result<(), PressError> {
        let refuse = |m: String| PressError::Refused(m);
        let empty = json!({});
        let a = arg.unwrap_or(&empty);
        let text = |k: &str| {
            a.get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned()
        };
        match id {
            "chat_connect_twitch" => {
                let channel = studio_io::chat::twitch_channel(&text("channel")).map_err(refuse)?;
                let sid = format!("twitch:{channel}");
                let mut src = self.sources.lock().unwrap();
                if src.iter().any(|s| s.id == sid) {
                    return Ok(());
                }
                // `server` (host:port, plain text) points at another chat server of the same kind: a
                // relay of your own, or a stand-in for tests.
                let endpoint = match text("server").split_once(':') {
                    Some((host, port)) => TwitchEndpoint {
                        host: host.to_owned(),
                        port: port
                            .parse()
                            .map_err(|_| refuse("That server address is not host:port.".into()))?,
                        tls: false,
                    },
                    None => self.twitch.clone(),
                };
                let conn = connect_twitch(self.hub.clone(), &channel, endpoint).map_err(refuse)?;
                src.push(Source {
                    id: sid,
                    platform: "twitch",
                    target: channel,
                    conn,
                });
                Ok(())
            }
            "chat_connect_youtube" => {
                if let Some(k) = a.get("key").and_then(Value::as_str) {
                    if k.is_empty() {
                        let _ = self.store.delete(YT_KEY_ACCOUNT);
                    } else {
                        self.store
                            .set(YT_KEY_ACCOUNT, k.trim())
                            .map_err(|e| refuse(e.to_string()))?;
                    }
                }
                let key = self
                    .store
                    .get(YT_KEY_ACCOUNT)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let video = studio_io::chat::youtube_video_id(&text("video")).map_err(refuse)?;
                let sid = format!("youtube:{video}");
                let mut src = self.sources.lock().unwrap();
                if src.iter().any(|s| s.id == sid) {
                    return Ok(());
                }
                let conn = connect_youtube(self.hub.clone(), &key, &video, &self.youtube_api)
                    .map_err(refuse)?;
                src.push(Source {
                    id: sid,
                    platform: "youtube",
                    target: video,
                    conn,
                });
                Ok(())
            }
            "chat_disconnect" => {
                let sid = text("id");
                let mut src = self.sources.lock().unwrap();
                if sid.is_empty() {
                    src.clear();
                } else {
                    src.retain(|s| s.id != sid);
                }
                Ok(())
            }
            other => Err(PressError::Unknown(other.into())),
        }
    }

    fn set_option(&mut self, _now: Micros, id: &str, _v: &Value) -> Result<(), PressError> {
        Err(PressError::Unknown(id.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_io::secrets::MemoryStore;

    #[test]
    fn refusals_are_in_words_and_the_key_never_comes_back() {
        let mut c = ChatSurface::new(Arc::new(MemoryStore::default()));
        let e = c
            .press(0, "chat_connect_twitch", Some(&json!({"channel": "!!"})))
            .unwrap_err();
        assert!(format!("{e:?}").contains("channel name"));
        let e = c
            .press(
                0,
                "chat_connect_youtube",
                Some(&json!({"video": "https://youtu.be/abcdef123"})),
            )
            .unwrap_err();
        assert!(format!("{e:?}").contains("API key"), "{e:?}");
        // a key is stored, not echoed
        let _ = c.press(
            0,
            "chat_connect_youtube",
            Some(&json!({"video": "abcdef123", "key": "SECRET-KEY"})),
        );
        let st = c.state().items[0].to_string();
        assert!(st.contains("\"youtubeKeySet\":true") && !st.contains("SECRET-KEY"));
        c.press(0, "chat_disconnect", None).unwrap();
    }
}
