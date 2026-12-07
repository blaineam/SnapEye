//! Who may call: the paired phones, the code that pairs a new one, and the brake on wrong guesses.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a pairing code works.
pub const CODE_LIFE: Duration = Duration::from_secs(120);
/// How long the computer has to say Allow before the answer is Deny.
pub const ASK_LIFE: Duration = Duration::from_secs(60);
const FAILS_BEFORE_WAIT: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
const ADDRESSES_REMEMBERED: usize = 512;
const MOST_DEVICES: usize = 64;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct Record {
    id: String,
    name: String,
    /// SHA-256 of the phone's secret, in hex. The secret itself is never kept.
    hash: String,
    paired_at: u64,
    last_used: u64,
}

/// A paired phone, as the computer lists it.
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub paired_at: u64,
    pub last_used: u64,
}

/// A phone waiting for Allow.
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub name: String,
    pub number: String,
}

struct Asking {
    ticket: String,
    name: String,
    number: String,
    since: Instant,
    answer: Option<bool>,
}

#[derive(Default)]
struct Brake {
    fails: u32,
    waits: u32,
    until: Option<Instant>,
    seen: Option<Instant>,
}

/// What `POST /pair` found.
pub(crate) enum Claim {
    Waiting { ticket: String, number: String },
    WrongCode,
    Busy,
}

/// What `GET /pair/<ticket>` found.
pub(crate) enum Poll {
    Pending,
    Denied,
    Allowed { device: String, secret: String },
    Unknown,
}

pub(crate) struct Book {
    file: PathBuf,
    records: Vec<Record>,
    saved_use: Instant,
    /// The code on offer and when it stops working.
    code: Option<(String, Instant)>,
    used_codes: Vec<String>,
    /// A used code was tried again: somebody else saw it.
    reused: bool,
    asking: Option<Asking>,
    brakes: HashMap<IpAddr, Brake>,
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::fill(&mut b).expect("the system random source works");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub(crate) fn constant_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A name a stranger chose, made safe to show: no control or direction characters, not too long.
pub(crate) fn clean_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{2069}' | '\u{061c}' | '\u{feff}')
        })
        .take(40)
        .collect();
    let kept = kept.trim();
    if kept.is_empty() {
        "Phone".into()
    } else {
        kept.into()
    }
}

impl Book {
    /// The paired phones in `file`. A list that cannot be read is an error, not an empty list.
    pub fn open(file: PathBuf) -> Result<Self, String> {
        let records = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "The list of paired phones is damaged. Reset pairing.".to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            file,
            records,
            saved_use: Instant::now(),
            code: None,
            used_codes: Vec::new(),
            reused: false,
            asking: None,
            brakes: HashMap::new(),
        })
    }

    fn save(&mut self) -> Result<(), String> {
        self.saved_use = Instant::now();
        let bytes = serde_json::to_vec_pretty(&self.records).map_err(|e| e.to_string())?;
        crate::identity::write_private(&self.file, &bytes).map_err(|e| e.to_string())
    }

    pub fn devices(&self) -> Vec<Device> {
        self.records
            .iter()
            .map(|r| Device {
                id: r.id.clone(),
                name: r.name.clone(),
                paired_at: r.paired_at,
                last_used: r.last_used,
            })
            .collect()
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.records.retain(|r| r.id != id);
        self.save()
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.records.clear();
        self.code = None;
        self.asking = None;
        self.save()
    }

    /// The device this `<id>.<secret>` belongs to, if it is still paired.
    pub fn check(&mut self, credential: &str) -> Option<String> {
        let (id, secret) = credential.split_once('.')?;
        let given = hash(secret);
        let record = self.records.iter_mut().find(|r| r.id == id)?;
        if !constant_eq(&record.hash, &given) {
            return None;
        }
        record.last_used = now();
        // The time of last use is written now and then, not on every poll.
        if self.saved_use.elapsed() > Duration::from_secs(60) {
            let _ = self.save();
        }
        Some(id.to_owned())
    }

    /// A new code; the one before stops working.
    pub fn new_code(&mut self, life: Duration) -> String {
        let code = random_hex(16);
        self.code = Some((code.clone(), Instant::now() + life));
        self.reused = false;
        // A person at the computer asked for this. A phone removed a moment ago, still knocking with
        // its dead credential, must not be kept from pairing again.
        self.brakes.clear();
        code
    }

    pub fn cancel_code(&mut self) {
        self.code = None;
        self.asking = None;
    }

    pub fn take_reused(&mut self) -> bool {
        std::mem::take(&mut self.reused)
    }

    pub fn claim(&mut self, code: &str, name: &str) -> Claim {
        self.expire();
        let good = self
            .code
            .as_ref()
            .is_some_and(|(c, until)| constant_eq(c, code) && Instant::now() < *until);
        if !good {
            if self.used_codes.iter().any(|c| constant_eq(c, code)) {
                self.reused = true;
            }
            return Claim::WrongCode;
        }
        if self.asking.is_some() {
            return Claim::Busy;
        }
        self.used_codes.push(code.to_owned());
        if self.used_codes.len() > 8 {
            self.used_codes.remove(0);
        }
        self.code = None;
        let mut n = [0u8; 4];
        getrandom::fill(&mut n).expect("the system random source works");
        let number = format!("{:04}", u32::from_le_bytes(n) % 10_000);
        let ticket = random_hex(16);
        self.asking = Some(Asking {
            ticket: ticket.clone(),
            name: clean_name(name),
            number: number.clone(),
            since: Instant::now(),
            answer: None,
        });
        Claim::Waiting { ticket, number }
    }

    fn expire(&mut self) {
        if self
            .asking
            .as_ref()
            .is_some_and(|a| a.since.elapsed() >= ASK_LIFE)
        {
            self.asking = None;
        }
    }

    pub fn pending(&mut self) -> Option<Pending> {
        self.expire();
        self.asking
            .as_ref()
            .filter(|a| a.answer.is_none())
            .map(|a| Pending {
                name: a.name.clone(),
                number: a.number.clone(),
            })
    }

    /// Answers the phone showing `number`: not one that took its place since the person looked.
    pub fn answer(&mut self, number: &str, allow: bool) {
        self.expire();
        if let Some(a) = self
            .asking
            .as_mut()
            .filter(|a| a.answer.is_none() && a.number == number)
        {
            a.answer = Some(allow);
        }
    }

    pub fn poll(&mut self, ticket: &str) -> Poll {
        let late = self
            .asking
            .as_ref()
            .is_some_and(|a| constant_eq(&a.ticket, ticket) && a.since.elapsed() >= ASK_LIFE);
        if late {
            self.asking = None;
            return Poll::Denied;
        }
        let Some(a) = self
            .asking
            .as_ref()
            .filter(|a| constant_eq(&a.ticket, ticket))
        else {
            return Poll::Unknown;
        };
        match a.answer {
            None => Poll::Pending,
            Some(false) => {
                self.asking = None;
                Poll::Denied
            }
            Some(true) => {
                let name = a.name.clone();
                self.asking = None;
                let (id, secret) = (random_hex(8), random_hex(32));
                if self.records.len() >= MOST_DEVICES {
                    // The one unused longest makes room.
                    if let Some(i) =
                        (0..self.records.len()).min_by_key(|&i| self.records[i].last_used)
                    {
                        self.records.remove(i);
                    }
                }
                self.records.push(Record {
                    id: id.clone(),
                    name,
                    hash: hash(&secret),
                    paired_at: now(),
                    last_used: now(),
                });
                if self.save().is_err() {
                    self.records.pop();
                    return Poll::Denied;
                }
                Poll::Allowed { device: id, secret }
            }
        }
    }

    /// Seconds this address still has to wait before another unpaired or wrong request is heard.
    pub fn waiting(&mut self, ip: IpAddr) -> Option<u64> {
        let until = self.brakes.get(&ip)?.until?;
        let left = until.checked_duration_since(Instant::now())?;
        Some(left.as_secs().max(1))
    }

    /// Count a failure from `ip`. Only failures are ever slowed: a good credential is checked first.
    pub fn failed(&mut self, ip: IpAddr) {
        if self.brakes.len() >= ADDRESSES_REMEMBERED && !self.brakes.contains_key(&ip) {
            if let Some(oldest) = self
                .brakes
                .iter()
                .min_by_key(|(_, b)| b.seen)
                .map(|(k, _)| *k)
            {
                self.brakes.remove(&oldest);
            }
        }
        let b = self.brakes.entry(ip).or_default();
        b.seen = Some(Instant::now());
        if b.until.is_some_and(|u| Instant::now() < u) {
            return;
        }
        b.fails += 1;
        if b.fails >= FAILS_BEFORE_WAIT {
            let wait = FIRST_WAIT
                .saturating_mul(1 << b.waits.min(8))
                .min(LONGEST_WAIT);
            b.until = Some(Instant::now() + wait);
            b.waits += 1;
            b.fails = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        let file = std::env::temp_dir().join(format!("snapeye-book-{}.json", random_hex(8)));
        Book::open(file).unwrap()
    }

    #[test]
    fn a_code_pairs_one_phone_once_and_only_after_allow() {
        let mut b = book();
        let code = b.new_code(CODE_LIFE);
        let Claim::Waiting { ticket, number } = b.claim(&code, "Pixel") else {
            panic!("the code is good")
        };
        assert_eq!(number.len(), 4);
        assert!(matches!(b.poll(&ticket), Poll::Pending));
        assert!(matches!(b.claim(&code, "Other"), Claim::WrongCode));
        assert!(b.take_reused(), "somebody else had the code");
        b.answer("none", true);
        assert!(matches!(b.poll(&ticket), Poll::Pending), "another number");
        b.answer(&number, true);
        let Poll::Allowed { device, secret } = b.poll(&ticket) else {
            panic!("allowed")
        };
        assert!(matches!(b.poll(&ticket), Poll::Unknown), "given once");
        assert_eq!(b.check(&format!("{device}.{secret}")), Some(device.clone()));
        assert_eq!(b.check(&format!("{device}.{}", random_hex(32))), None);
        let on_disk = std::fs::read_to_string(&b.file).unwrap();
        assert!(!on_disk.contains(&secret), "only the hash is kept");
        let mut again = Book::open(b.file.clone()).unwrap();
        assert_eq!(again.devices().len(), 1);
        again.remove(&device).unwrap();
        assert_eq!(again.check(&format!("{device}.{secret}")), None);
        std::fs::remove_file(&b.file).unwrap();
    }

    #[test]
    fn deny_expiry_and_a_second_phone() {
        let mut b = book();
        let code = b.new_code(CODE_LIFE);
        b.code = Some((code.clone(), Instant::now()));
        assert!(matches!(b.claim(&code, "x"), Claim::WrongCode), "expired");
        let code = b.new_code(CODE_LIFE);
        let Claim::Waiting { ticket, number } = b.claim(&code, "x") else {
            panic!()
        };
        let second = b.new_code(CODE_LIFE);
        assert!(matches!(b.claim(&second, "y"), Claim::Busy));
        b.answer(&number, false);
        assert!(matches!(b.poll(&ticket), Poll::Denied));
        let code = b.new_code(CODE_LIFE);
        let Claim::Waiting { ticket, number } = b.claim(&code, "x") else {
            panic!()
        };
        b.asking.as_mut().unwrap().since = Instant::now() - ASK_LIFE;
        b.answer(&number, true);
        assert!(
            !matches!(b.poll(&ticket), Poll::Allowed { .. }),
            "no answer in time means no"
        );
        assert!(b.devices().is_empty());
    }

    #[test]
    fn names_are_made_safe_and_wrong_guesses_are_slowed() {
        assert_eq!(clean_name("  Ann's\u{202e}\nphone "), "Ann'sphone");
        assert_eq!(clean_name("\u{200f}"), "Phone");
        assert_eq!(clean_name(&"x".repeat(100)).len(), 40);
        let mut b = book();
        let ip: IpAddr = "192.168.1.9".parse().unwrap();
        for _ in 0..FAILS_BEFORE_WAIT {
            assert_eq!(b.waiting(ip), None);
            b.failed(ip);
        }
        assert!(b.waiting(ip).unwrap() > 50);
        assert_eq!(b.waiting("192.168.1.10".parse().unwrap()), None);
        for i in 0..2000u32 {
            b.failed(IpAddr::from(std::net::Ipv4Addr::from(i)));
        }
        assert!(b.brakes.len() <= ADDRESSES_REMEMBERED);
    }
}
