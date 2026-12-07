//! The phone remote's door: paired phones on the local network drive SnapEye and Studio through it.
//!
//! The server knows nothing about SnapEye. The app implements [`Controller`]: it says what a phone
//! sees (a list of buttons and some state) and what to do when one is pressed.
//!
//! Safety, since this opens a port:
//! - off unless the user turns it on;
//! - TLS 1.3 only, with the computer's own key; a phone learns the key's hash from the pairing code
//!   and talks to no other (see [`identity`]). There is no plaintext remote;
//! - a code on the computer's screen, good once and for two minutes, **and** Allow on the computer,
//!   pair a phone. Each phone gets its own secret, listed on the computer and removable on its own;
//! - without that secret every path answers the same empty 401, and wrong tries are slowed;
//! - Studio requests pass `studio_core::remote_policy`: a phone runs the show, it does not reach
//!   files, devices, stream keys or settings. Replies carry no invite codes or computer folders.

mod devices;
mod http;
pub mod identity;
mod notice;
#[cfg(any(test, feature = "test-client"))]
pub mod test_client;

pub use devices::{Device, Pending, ASK_LIFE, CODE_LIFE};
pub use http::{parse_head, Head};
pub use identity::{pin_of, FileIdentity, IdentityStore};

use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

/// What the app provides to the remote.
pub trait Controller: Send + Sync + 'static {
    /// What a phone shows. Shape: `{"title": str, "status": str, "controls": [{"id": str,
    /// "label": str, "active": bool}]}`; extra keys are passed through.
    fn state(&self) -> Value;
    /// A button was pressed. `Err` text is shown on the phone.
    fn press(&self, id: &str) -> Result<(), String>;
    /// A request in Studio's protocol (`design/STUDIO-PROTOCOL.md`), already allowed for a phone.
    /// The default refuses, so plain controllers are unaffected.
    fn studio(&self, _request: &Value) -> Value {
        json!({"ok": false, "error": "this remote does not take studio requests"})
    }
}

/// How to open the door.
pub struct Options {
    /// Usually every interface, so a phone can reach it.
    pub addr: SocketAddr,
    /// The list of paired phones (names and hashes of their secrets).
    pub devices_file: PathBuf,
    /// Where the computer's private key is kept.
    pub identity: Arc<dyn IdentityStore>,
    /// The name a phone shows for this computer.
    pub computer_name: String,
    /// The computer's host name, offered to phones as `<name>.local` besides the address.
    pub local_name: Option<String>,
}

/// A pairing code on offer.
#[derive(serde::Serialize, Clone, Debug)]
pub struct PairCode {
    /// What the QR code holds.
    pub link: String,
    pub expires_in: u64,
}

pub(crate) struct Shared {
    controller: Arc<dyn Controller>,
    computer_name: String,
    local_name: Option<String>,
    store: Arc<dyn IdentityStore>,
    identity: RwLock<identity::Identity>,
    book: Mutex<devices::Book>,
    conns: Mutex<http::Conns>,
    stop: AtomicBool,
}

impl Shared {
    fn lock_book(&self) -> MutexGuard<'_, devices::Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lock_conns(&self) -> MutexGuard<'_, http::Conns> {
        self.conns.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn pin(&self) -> String {
        let id = self.identity.read().unwrap_or_else(|e| e.into_inner());
        id.pin.clone()
    }
    fn tls(&self) -> Arc<rustls::ServerConfig> {
        let id = self.identity.read().unwrap_or_else(|e| e.into_inner());
        id.tls.clone()
    }
}

/// A running remote. Dropping it stops the server and cuts every connection.
pub struct Remote {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    port: u16,
}

impl Remote {
    pub fn start(options: Options, controller: Arc<dyn Controller>) -> Result<Self, String> {
        let book = devices::Book::open(options.devices_file)?;
        // Paired phones know a key. If it cannot be found (a keyring that is away this run), say so
        // rather than quietly make another that none of them would accept.
        if !book.devices().is_empty() && options.identity.load()?.is_none() {
            return Err(identity::unreadable());
        }
        let identity = identity::Identity::open(options.identity.as_ref(), false)?;
        let listener = TcpListener::bind(options.addr).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let shared = Arc::new(Shared {
            controller,
            computer_name: options.computer_name,
            local_name: options.local_name,
            store: options.identity,
            identity: RwLock::new(identity),
            book: Mutex::new(book),
            conns: Mutex::default(),
            stop: AtomicBool::new(false),
        });
        let s = shared.clone();
        let thread = std::thread::spawn(move || {
            for tcp in listener.incoming() {
                if s.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(tcp) = tcp else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let Ok(peer) = tcp.peer_addr() else { continue };
                let Some(id) = s.lock_conns().admit(peer.ip(), &tcp) else {
                    continue;
                };
                let s = s.clone();
                let spawned = std::thread::Builder::new()
                    .name("snapeye-remote".into())
                    .spawn(move || http::serve(&s, tcp, peer.ip(), id));
                if spawned.is_err() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        Ok(Self {
            shared,
            thread: Some(thread),
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Offer a new pairing code (the one before stops working). `host` replaces the computer's own
    /// addresses, for tests.
    pub fn pair_code_for(&self, host: Option<IpAddr>) -> Result<PairCode, String> {
        self.offer(host, CODE_LIFE)
    }

    /// A code that works for longer, for test hosts whose phone takes many minutes to build.
    #[cfg(any(test, feature = "test-client"))]
    pub fn pair_code_lasting(&self, host: IpAddr, life: Duration) -> Result<PairCode, String> {
        self.offer(Some(host), life)
    }

    fn offer(&self, host: Option<IpAddr>, life: Duration) -> Result<PairCode, String> {
        let mut hosts = Vec::new();
        match host.or_else(lan_ip) {
            Some(ip) => hosts.push(ip.to_string()),
            None => return Err("This computer isn't on a network a phone can reach.".into()),
        }
        if host.is_none() {
            let name: String = self
                .shared
                .local_name
                .iter()
                .flat_map(|n| n.trim().trim_end_matches(".local").chars())
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            if !name.is_empty() {
                hosts.push(format!("{name}.local"));
            }
        }
        let code = self.shared.lock_book().new_code(life);
        Ok(PairCode {
            link: pairing_link(&hosts, self.port, &self.shared.pin(), &code),
            expires_in: life.as_secs(),
        })
    }

    pub fn pair_code(&self) -> Result<PairCode, String> {
        self.pair_code_for(None)
    }

    /// Stop offering a code and drop a phone that is waiting.
    pub fn cancel_code(&self) {
        self.shared.lock_book().cancel_code();
    }

    /// The phone waiting for Allow, if any.
    pub fn pending(&self) -> Option<Pending> {
        self.shared.lock_book().pending()
    }

    /// Allow or deny the waiting phone that shows `number` (as [`Remote::pending`] gave it).
    pub fn answer(&self, number: &str, allow: bool) {
        self.shared.lock_book().answer(number, allow);
    }

    /// True once if a code that had been used was tried again: someone else saw it.
    pub fn take_reused_warning(&self) -> bool {
        self.shared.lock_book().take_reused()
    }

    pub fn devices(&self) -> Vec<Device> {
        self.shared.lock_book().devices()
    }

    /// Remove one phone: its next request is refused and its connections are cut.
    pub fn revoke(&self, id: &str) -> Result<(), String> {
        let saved = self.shared.lock_book().remove(id);
        self.shared.lock_conns().cut(Some(id));
        saved
    }

    pub fn remove_all(&self) -> Result<(), String> {
        let saved = self.shared.lock_book().clear();
        self.shared.lock_conns().cut(None);
        saved
    }

    /// A new identity for the computer, with every phone removed.
    pub fn reset(&self) -> Result<(), String> {
        self.remove_all()?;
        let fresh = identity::Identity::open(self.shared.store.as_ref(), true)?;
        *self
            .shared
            .identity
            .write()
            .unwrap_or_else(|e| e.into_inner()) = fresh;
        Ok(())
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so that it sees the flag and closes the port.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
            Duration::from_secs(1),
        );
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.lock_conns().cut(None);
    }
}

/// Start over after a damaged identity or device list: both are removed, and the next
/// [`Remote::start`] makes new ones.
pub fn forget_everything(
    devices_file: &std::path::Path,
    identity: &dyn IdentityStore,
) -> Result<(), String> {
    match std::fs::remove_file(devices_file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    identity::Identity::open(identity, true).map(drop)
}

/// The address a phone on the same network would use to reach this computer, if there is one.
pub fn lan_ip() -> Option<IpAddr> {
    // Connecting a UDP socket sends nothing; it just asks the OS which interface would be used.
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// `snapeye://pair?v=2&h=<address>…&p=<port>&k=<pin>&c=<code>`.
pub fn pairing_link(hosts: &[String], port: u16, pin: &str, code: &str) -> String {
    let hosts: String = hosts.iter().map(|h| format!("&h={h}")).collect();
    format!("snapeye://pair?v=2{hosts}&p={port}&k={pin}&c={code}")
}

/// The link as a QR code (an SVG image), to scan with the SnapEye app.
pub fn qr_svg(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<qrcode::render::svg::Color>()
            .min_dimensions(220, 220)
            .quiet_zone(true)
            .build(),
    )
}

#[cfg(test)]
mod tests;
