//! A stand-in "computer" for browser interoperability tests: makes the offer a phone page answers,
//! prints it, reads the answer code from stdin, then reports what arrived.
//!   prints `OFFER=<code>`, `ACCEPTED`, then `GOT video=<n> audio=<n> keyframe=<bool>`.
//! Usage: browser_receiver [seconds to listen, default 8]
use std::io::BufRead;
use std::time::{Duration, Instant};
use studio_io::rtcio::{Incoming, Receiver};

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(8);
    let (rx, offer) = Receiver::offer("127.0.0.1:0").expect("offer");
    println!("OFFER={offer}");
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .expect("answer line");
    if let Err(e) = rx.accept_answer(line.trim()) {
        println!("ERR={e:?}");
        std::process::exit(2);
    }
    println!("ACCEPTED");
    let (mut v, mut a, mut idr) = (0u32, 0u32, false);
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        match rx.next(Duration::from_millis(200)) {
            Some(Incoming::Video { annexb, .. }) => {
                v += 1;
                idr |= annexb
                    .windows(5)
                    .any(|w| w[..4] == [0, 0, 0, 1] && w[4] & 0x1f == 5)
                    || annexb
                        .windows(4)
                        .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5);
            }
            Some(Incoming::Audio { .. }) => a += 1,
            _ => {}
        }
        if v >= 10 && a >= 10 {
            break;
        }
    }
    println!("GOT video={v} audio={a} keyframe={idr}");
    rx.close();
}
