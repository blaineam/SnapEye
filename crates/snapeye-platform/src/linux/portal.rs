//! The XDG desktop portal over D-Bus: screenshots and global shortcuts on Wayland (and on any
//! desktop that has the portal). Every portal call is a "request": the answer comes back as a
//! `Response` signal on a path derived from our connection name and a token we choose, so the
//! signal is subscribed to *before* the call.

use crate::{keysyms, linux::Listener};
use snapeye_core::{hotkey::Hotkey, Error, Result};
use std::{collections::HashMap, sync::mpsc, time::Duration};
use zbus::{
    blocking::{Connection, MessageIterator, Proxy},
    message::Type as MsgType,
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
    MatchRule,
};

pub const DEST: &str = "org.freedesktop.portal.Desktop";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

fn be(what: &str, e: impl std::fmt::Display) -> Error {
    Error::Backend(format!("{what}: {e}"))
}

pub type Results = HashMap<String, OwnedValue>;

pub struct Portal {
    conn: Connection,
}

impl Portal {
    pub fn connect() -> Result<Portal> {
        let conn = Connection::session().map_err(|e| be("no D-Bus session bus", e))?;
        Ok(Portal { conn })
    }

    fn proxy(&self, iface: &'static str) -> Result<Proxy<'_>> {
        Proxy::new(&self.conn, DEST, PATH, iface).map_err(|e| be("portal", e))
    }

    /// The version of a portal interface, if the running portal has it.
    pub fn version(&self, iface: &'static str) -> Option<u32> {
        self.proxy(iface).ok()?.get_property::<u32>("version").ok()
    }

    /// Make a request: `call` gets the `handle_token` to put in its options and returns the
    /// request handle the portal answers with. Returns the response code and results.
    fn request(
        &self,
        timeout: Duration,
        call: impl FnOnce(&str) -> zbus::Result<OwnedObjectPath>,
    ) -> Result<(u32, Results)> {
        let sender = self
            .conn
            .unique_name()
            .map(|n| n.as_str().trim_start_matches(':').replace('.', "_"))
            .ok_or_else(|| Error::Backend("D-Bus gave no connection name".into()))?;
        let token = format!("snapeye{}", next_token());
        let expected = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let iter = response_iter(&self.conn, &expected)?;
        let handle = call(&token).map_err(|e| be("the desktop portal refused", e))?;
        // Old portals answered on a different path than we guessed.
        let iter = if handle.as_str() == expected {
            iter
        } else {
            response_iter(&self.conn, handle.as_str())?
        };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut iter = iter;
            let _ = tx.send(iter.next());
        });
        let msg = rx
            .recv_timeout(timeout)
            .map_err(|_| Error::Backend("the desktop portal did not answer in time".into()))?
            .ok_or_else(|| Error::Backend("the D-Bus connection closed".into()))?
            .map_err(|e| be("D-Bus", e))?;
        msg.body()
            .deserialize::<(u32, Results)>()
            .map_err(|e| be("unreadable portal answer", e))
    }

    /// Take a screenshot of the whole desktop; returns the file's path.
    pub fn screenshot(&self) -> Result<std::path::PathBuf> {
        let proxy = self.proxy("org.freedesktop.portal.Screenshot")?;
        let (code, results) = self.request(Duration::from_secs(120), |token| {
            let mut opts: HashMap<&str, Value> = HashMap::new();
            opts.insert("handle_token", Value::from(token));
            opts.insert("modal", Value::from(false));
            opts.insert("interactive", Value::from(false));
            proxy.call("Screenshot", &("", opts))
        })?;
        if code != 0 {
            return Err(Error::PermissionDenied);
        }
        let uri: String = results
            .get("uri")
            .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
            .ok_or_else(|| Error::Backend("the portal sent no screenshot".into()))?;
        uri_to_path(&uri)
    }
}

fn next_token() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    (u64::from(std::process::id()) << 20) + N.fetch_add(1, Ordering::Relaxed)
}

fn response_iter(conn: &Connection, path: &str) -> Result<MessageIterator> {
    let rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(path.to_owned()))
        .map_err(|e| be("D-Bus match", e))?
        .build();
    MessageIterator::for_match_rule(rule, conn, Some(1)).map_err(|e| be("D-Bus subscribe", e))
}

/// `file:///tmp/a%20b.png` to a path.
pub fn uri_to_path(uri: &str) -> Result<std::path::PathBuf> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| Error::Backend(format!("unexpected screenshot location {uri}")))?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&rest[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    Ok(std::path::PathBuf::from(String::from_utf8(out).map_err(
        |_| Error::Backend("bad screenshot path".into()),
    )?))
}

/// Global shortcuts through the GlobalShortcuts portal (GNOME 48+, KDE Plasma 5.27+, recent
/// wlroots portals).
pub fn listen_shortcuts(bindings: &[(u32, Hotkey)]) -> Result<Listener> {
    const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
    let portal = Portal::connect()?;
    if portal.version(IFACE).is_none() {
        return Err(Error::Unsupported(
            "this desktop's portal has no GlobalShortcuts interface",
        ));
    }
    let proxy = portal.proxy(IFACE)?;
    let (code, results) = portal.request(Duration::from_secs(30), |token| {
        let mut opts: HashMap<&str, Value> = HashMap::new();
        opts.insert("handle_token", Value::from(token));
        opts.insert("session_handle_token", Value::from(format!("{token}s")));
        proxy.call("CreateSession", &(opts,))
    })?;
    if code != 0 {
        return Err(Error::PermissionDenied);
    }
    let session: String = results
        .get("session_handle")
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .ok_or_else(|| Error::Backend("the portal gave no shortcuts session".into()))?;
    let session_path = ObjectPath::try_from(session.as_str()).map_err(|e| be("session path", e))?;

    // Listen before binding so no press is missed.
    let rule = MatchRule::builder()
        .msg_type(MsgType::Signal)
        .interface(IFACE)
        .and_then(|b| b.member("Activated"))
        .map_err(|e| be("D-Bus match", e))?
        .build();
    let activations = MessageIterator::for_match_rule(rule, &portal.conn, Some(8))
        .map_err(|e| be("D-Bus subscribe", e))?;

    let mut shortcuts: Vec<(String, HashMap<&str, Value>)> = Vec::new();
    for (id, hk) in bindings {
        let trigger = keysyms::portal_trigger(hk)
            .ok_or_else(|| Error::InvalidHotkey(format!("{hk}: unsupported key")))?;
        let mut m: HashMap<&str, Value> = HashMap::new();
        m.insert("description", Value::from(format!("SnapEye {hk}")));
        m.insert("preferred_trigger", Value::from(trigger));
        shortcuts.push((format!("snapeye-{id}"), m));
    }
    let (code, _) = portal.request(Duration::from_secs(120), |token| {
        let mut opts: HashMap<&str, Value> = HashMap::new();
        opts.insert("handle_token", Value::from(token));
        proxy.call("BindShortcuts", &(&session_path, &shortcuts, "", opts))
    })?;
    if code != 0 {
        return Err(Error::PermissionDenied);
    }

    let (tx, events) = mpsc::channel::<u32>();
    let wanted = session.clone();
    std::thread::spawn(move || {
        for msg in activations.flatten() {
            let Ok((s, id, _ts, _opts)) = msg
                .body()
                .deserialize::<(OwnedObjectPath, String, u64, Results)>()
            else {
                continue;
            };
            if s.as_str() != wanted {
                continue;
            }
            if let Some(n) = id.strip_prefix("snapeye-").and_then(|n| n.parse().ok()) {
                if tx.send(n).is_err() {
                    break;
                }
            }
        }
    });
    let conn = portal.conn.clone();
    Ok(Listener::new(events, move || {
        let _ = Proxy::new(
            &conn,
            DEST,
            session.as_str(),
            "org.freedesktop.portal.Session",
        )
        .and_then(|p| p.call::<_, _, ()>("Close", &()));
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uris() {
        assert_eq!(
            uri_to_path("file:///tmp/a%20b%C3%A9.png").unwrap(),
            std::path::PathBuf::from("/tmp/a bé.png")
        );
        assert!(uri_to_path("http://x/y.png").is_err());
    }
}
