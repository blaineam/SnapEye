//! Closed captions inside the video: CEA-608 (channel CC1, pop-on style) carried in CEA-708
//! `cc_data` in an H.264 SEI message, the way broadcast and YouTube's "embedded 608/708" option
//! expect. Cues come from `studio-captions` (already shifted to the delayed program's clock).
//!
//! What this does and does not do:
//! - Pop-on captions of up to two lines of 32 columns, placed on rows 14 and 15, loaded into the
//!   hidden memory ahead of time so they appear at `cue.start_us` and clear at `cue.end_us`.
//!   Provisional cues are never sent (a caption that is replaced would flash on screen).
//! - A cue longer than two lines keeps only its last two (the studio-captions rules keep cues
//!   within that; this is the safety net).
//! - 608 character set only (ASCII plus common Latin accents); anything else becomes `?`.
//! - One pair of bytes per video frame, so a full 64-character caption needs about a second and
//!   a half to load; the encoder starts early for that reason. Captions are in decode order.
//! - YouTube accepts one caption track, and documents "Embedded 608/708" as a setting. It does
//!   not say, in the pages we could read, whether RTMP ingest honours it; that is a check against
//!   a real stream, recorded in the release gate.

use std::collections::HashSet;
use studio_captions::Cue;

const RCL: [u8; 2] = [0x14, 0x20];
const ENM: [u8; 2] = [0x14, 0x2e];
const EDM: [u8; 2] = [0x14, 0x2c];
const EOC: [u8; 2] = [0x14, 0x2f];

/// Odd parity on the low seven bits, as every 608 byte carries.
pub fn parity(b: u8) -> u8 {
    let b = b & 0x7f;
    if b.count_ones().is_multiple_of(2) {
        b | 0x80
    } else {
        b
    }
}

fn pair(a: u8, b: u8) -> [u8; 2] {
    [parity(a), parity(b)]
}

/// Preamble address code for a row (1 to 15), white, indent 0.
fn pac(row: u8) -> [u8; 2] {
    let (a, base) = match row {
        1 => (0x11, 0x40),
        2 => (0x11, 0x60),
        3 => (0x12, 0x40),
        4 => (0x12, 0x60),
        5 => (0x15, 0x40),
        6 => (0x15, 0x60),
        7 => (0x16, 0x40),
        8 => (0x16, 0x60),
        9 => (0x17, 0x40),
        10 => (0x17, 0x60),
        11 => (0x10, 0x40),
        12 => (0x13, 0x40),
        13 => (0x13, 0x60),
        14 => (0x14, 0x40),
        _ => (0x14, 0x60),
    };
    pair(a, base | 0x10)
}

/// The 608 byte for a character, if it has one.
fn char_code(c: char) -> u8 {
    match c {
        'á' => 0x2a,
        'é' => 0x5c,
        'í' => 0x5e,
        'ó' => 0x5f,
        'ú' => 0x60,
        'ç' => 0x7b,
        'Ñ' => 0x7d,
        'ñ' => 0x7e,
        '\u{2019}' | '\u{2018}' | '`' => b'\'',
        '\u{201c}' | '\u{201d}' => b'"',
        '\u{2013}' | '\u{2014}' | '_' | '~' => b'-',
        '*' | '^' | '\\' | '{' | '|' | '}' => b'/',
        c if (' '..='~').contains(&c) => c as u8,
        _ => b'?',
    }
}

fn char_back(b: u8) -> char {
    match b {
        0x2a => 'á',
        0x5c => 'é',
        0x5e => 'í',
        0x5f => 'ó',
        0x60 => 'ú',
        0x7b => 'ç',
        0x7d => 'Ñ',
        0x7e => 'ñ',
        0x20..=0x7f => b as char,
        _ => '?',
    }
}

/// Break text into at most two lines of 32 columns, on word boundaries.
pub fn layout(text: &str) -> Vec<String> {
    let mut lines = layout_all(text);
    // Keep the last two lines (what was said most recently).
    let skip = lines.len().saturating_sub(2);
    lines.split_off(skip)
}

/// All the lines of 32 columns the text needs, on word boundaries.
pub fn layout_all(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for w in para.split_whitespace() {
            let w: String = w.chars().take(32).collect();
            if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > 32 {
                lines.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(&w);
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

/// Every byte pair that loads `text` into hidden memory and then flips it on screen.
/// Control codes are sent twice, as the standard asks.
pub fn load_sequence(text: &str) -> Vec<[u8; 2]> {
    let lines = layout(text);
    let mut out = vec![];
    let dbl = |out: &mut Vec<[u8; 2]>, p: [u8; 2]| {
        out.push(p);
        out.push(p);
    };
    dbl(&mut out, pair(RCL[0], RCL[1]));
    dbl(&mut out, pair(ENM[0], ENM[1]));
    let first_row = 16 - lines.len() as u8;
    for (i, l) in lines.iter().enumerate() {
        dbl(&mut out, pac(first_row + i as u8));
        let codes: Vec<u8> = l.chars().map(char_code).collect();
        for c in codes.chunks(2) {
            out.push(pair(c[0], *c.get(1).unwrap_or(&0)));
        }
    }
    dbl(&mut out, pair(EOC[0], EOC[1]));
    out
}

pub fn clear_sequence() -> Vec<[u8; 2]> {
    let p = pair(EDM[0], EDM[1]);
    vec![p, p]
}

#[derive(Debug, Clone)]
struct Due {
    at_us: u64,
    pair: [u8; 2],
    /// The cue this belongs to, and whether it is the clear at the end.
    cue: u64,
    clear: bool,
}

/// Turns cues into one byte pair per video frame.
pub struct Cea608Encoder {
    frame_us: u64,
    cues: Vec<Cue>,
    seen: HashSet<u64>,
    queue: Vec<Due>,
    /// When the next frame's pair can be sent (pairs are one per frame).
    last_send_us: Option<u64>,
}

impl Cea608Encoder {
    pub fn new(fps: f64) -> Self {
        Self {
            frame_us: (1_000_000.0 / fps) as u64,
            cues: vec![],
            seen: HashSet::new(),
            queue: vec![],
            last_send_us: None,
        }
    }

    /// Add a final cue. A cue id already taken, or a provisional cue, is ignored, so feeding the
    /// same cue twice (after a reconnect, or from a rebuilt buffer) never repeats a caption.
    ///
    /// The caption lines of `studio-captions` are up to 42 characters but 608 has 32 columns, so
    /// a cue that needs more than two 608 lines is shown as consecutive two-line captions, the
    /// cue's time shared out by length, rather than dropping words.
    pub fn push_cue(&mut self, cue: Cue) -> bool {
        if cue.provisional || cue.text.trim().is_empty() || !self.seen.insert(cue.id) {
            return false;
        }
        let lines = layout_all(&cue.text);
        if lines.len() <= 2 {
            self.push_one(cue);
            return true;
        }
        let pages: Vec<String> = lines.chunks(2).map(|c| c.join("\n")).collect();
        let total: u64 = pages.iter().map(|p| p.len() as u64).sum::<u64>().max(1);
        let span = cue.end_us.saturating_sub(cue.start_us);
        let (mut at, mut used) = (cue.start_us, 0u64);
        let n = pages.len();
        for (k, text) in pages.into_iter().enumerate() {
            used += text.len() as u64;
            let end = if k + 1 == n {
                cue.end_us
            } else {
                cue.start_us + span * used / total
            };
            // Parts get ids that cannot clash with real cue ids.
            let id = (1 << 63) | (cue.id << 8) | k as u64;
            self.push_one(Cue {
                id,
                start_us: at,
                end_us: end,
                text,
                provisional: false,
            });
            at = end;
        }
        true
    }

    fn push_one(&mut self, cue: Cue) {
        // Cues that this one starts inside (or right at the end of) lose their clear.
        let (start, id) = (cue.start_us, cue.id);
        let runs_into: Vec<u64> = self
            .cues
            .iter()
            .filter(|o| o.start_us <= start && o.end_us >= start)
            .map(|o| o.id)
            .collect();
        self.queue
            .retain(|d| !(d.clear && runs_into.contains(&d.cue) && d.cue != id));
        self.cues.push(cue.clone());
        self.schedule(&cue, None);
    }

    /// Queue the load for `cue`. `now_us` set means "it is on screen already": load immediately.
    fn schedule(&mut self, cue: &Cue, now_us: Option<u64>) {
        let seq = load_sequence(&cue.text);
        let n = seq.len() as u64;
        let start_load = match now_us {
            Some(now) => now,
            None => cue.start_us.saturating_sub(n * self.frame_us),
        };
        for (i, p) in seq.into_iter().enumerate() {
            self.queue.push(Due {
                at_us: start_load + i as u64 * self.frame_us,
                pair: p,
                cue: cue.id,
                clear: false,
            });
        }
        // A cue that runs into the next one needs no clear: the next one's "end of caption"
        // swaps the screen, and a clear sent after it would blank the new caption.
        let followed = self
            .cues
            .iter()
            .any(|o| o.id != cue.id && o.start_us >= cue.start_us && o.start_us <= cue.end_us);
        if !followed {
            for (i, p) in clear_sequence().into_iter().enumerate() {
                self.queue.push(Due {
                    at_us: cue.end_us + i as u64 * self.frame_us,
                    pair: p,
                    cue: cue.id,
                    clear: true,
                });
            }
        }
    }

    /// The pair for the frame at `pts_us`, if one is due. Call once per video frame, in order.
    pub fn on_frame(&mut self, pts_us: u64) -> Option<[u8; 2]> {
        if self.last_send_us.is_some_and(|l| pts_us <= l) {
            return None;
        }
        let i = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, d)| d.at_us <= pts_us)
            .min_by_key(|(i, d)| (d.at_us, *i))
            .map(|(i, _)| i)?;
        self.last_send_us = Some(pts_us);
        Some(self.queue.remove(i).pair)
    }

    /// After a dropped connection the viewer's decoder may have missed part of a caption. Throw
    /// away what was queued and rebuild it from the cues that have not ended: the one on screen
    /// loads again at once, later ones load on schedule, and with nothing on screen the display
    /// is cleared. Returns how many cues were re-sent.
    pub fn resync(&mut self, now_us: u64) -> usize {
        self.cues.retain(|c| c.end_us + 10_000_000 > now_us);
        self.queue.clear();
        self.last_send_us = None;
        let cues = self.cues.clone();
        let mut shown = 0;
        let mut active = false;
        for c in cues.iter().filter(|c| c.end_us > now_us) {
            if c.start_us <= now_us {
                self.schedule(c, Some(now_us));
                active = true;
                shown += 1;
            } else {
                self.schedule(c, None);
            }
        }
        if !active {
            for (i, p) in clear_sequence().into_iter().enumerate() {
                self.queue.push(Due {
                    at_us: now_us + i as u64 * self.frame_us,
                    pair: p,
                    cue: 0,
                    clear: true,
                });
            }
        }
        shown
    }
}

/// Two encoders fed the same cues: one for the stream (which is re-synchronised after a dropped
/// connection) and one for the local backup (which never is, so it carries each caption exactly
/// once).
pub struct CaptionFeed {
    pub stream: std::sync::Mutex<Cea608Encoder>,
    pub backup: std::sync::Mutex<Cea608Encoder>,
}

impl CaptionFeed {
    pub fn new(fps: f64) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            stream: std::sync::Mutex::new(Cea608Encoder::new(fps)),
            backup: std::sync::Mutex::new(Cea608Encoder::new(fps)),
        })
    }

    /// Add a final cue to both. Duplicates and provisional cues are ignored; returns whether it was taken.
    pub fn push_cue(&self, cue: Cue) -> bool {
        let a = self.backup.lock().unwrap().push_cue(cue.clone());
        self.stream.lock().unwrap().push_cue(cue) && a
    }
}

/// What a 608 decoder shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Text(String),
    Cleared,
}

/// A small CC1 pop-on decoder: used by tests to read captions back out of a received stream, and
/// by the "are my captions arriving" check.
#[derive(Default)]
pub struct Cea608Decoder {
    hidden: Vec<(u8, String)>,
    row: u8,
    last: Option<[u8; 2]>,
    pop_on: bool,
}

impl Cea608Decoder {
    pub fn feed(&mut self, p: [u8; 2]) -> Option<Shown> {
        let a = p[0] & 0x7f;
        let b = p[1] & 0x7f;
        if a == 0 && b == 0 {
            return None;
        }
        if a < 0x20 {
            // Control code: the second copy of a doubled code is ignored.
            if self.last == Some(p) {
                self.last = None;
                return None;
            }
            self.last = Some(p);
            return match (a, b) {
                (0x14, 0x20) => {
                    self.pop_on = true;
                    self.hidden.clear();
                    None
                }
                (0x14, 0x2e) => {
                    self.hidden.clear();
                    None
                }
                (0x14, 0x2c) => Some(Shown::Cleared),
                (0x14, 0x2f) => {
                    let text = self
                        .hidden
                        .iter()
                        .map(|(_, t)| t.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.hidden.clear();
                    Some(Shown::Text(text))
                }
                (0x10..=0x17, 0x40..=0x7f) => {
                    self.row = match (a, b >= 0x60) {
                        (0x11, false) => 1,
                        (0x11, true) => 2,
                        (0x12, false) => 3,
                        (0x12, true) => 4,
                        (0x15, false) => 5,
                        (0x15, true) => 6,
                        (0x16, false) => 7,
                        (0x16, true) => 8,
                        (0x17, false) => 9,
                        (0x17, true) => 10,
                        (0x10, _) => 11,
                        (0x13, false) => 12,
                        (0x13, true) => 13,
                        (0x14, false) => 14,
                        _ => 15,
                    };
                    self.hidden.push((self.row, String::new()));
                    None
                }
                _ => None,
            };
        }
        self.last = None;
        if !self.pop_on {
            return None;
        }
        if let Some((_, line)) = self.hidden.last_mut() {
            line.push(char_back(a));
            if b >= 0x20 {
                line.push(char_back(b));
            }
        }
        None
    }
}

/// An H.264 SEI NAL carrying `cc_data` for these pairs (ATSC A/53 `GA94`, field-1 608 data).
pub fn sei_nal(pairs: &[[u8; 2]]) -> Vec<u8> {
    let n = pairs.len().min(31);
    let mut payload = vec![
        0xb5,
        0x00,
        0x31,
        b'G',
        b'A',
        b'9',
        b'4',
        0x03,
        0x40 | n as u8,
        0xff,
    ];
    for p in &pairs[..n] {
        payload.extend_from_slice(&[0xfc, p[0], p[1]]);
    }
    payload.push(0xff);
    let mut rbsp = vec![4u8, payload.len() as u8];
    rbsp.extend_from_slice(&payload);
    rbsp.push(0x80);
    let mut nal = vec![0x06];
    let mut zeros = 0;
    for b in rbsp {
        if zeros >= 2 && b <= 3 {
            nal.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        nal.push(b);
    }
    nal
}

/// Put caption data at the front of an AVCC access unit.
pub fn insert_sei(avcc: &[u8], pairs: &[[u8; 2]]) -> Vec<u8> {
    if pairs.is_empty() {
        return avcc.to_vec();
    }
    let nal = sei_nal(pairs);
    let mut out = (nal.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&nal);
    out.extend_from_slice(avcc);
    out
}

/// Read caption pairs back out of an AVCC access unit.
pub fn extract_pairs(avcc: &[u8]) -> Vec<[u8; 2]> {
    let mut out = vec![];
    let mut pos = 0;
    while pos + 4 <= avcc.len() {
        let len = u32::from_be_bytes(avcc[pos..pos + 4].try_into().unwrap()) as usize;
        let Some(nal) = avcc.get(pos + 4..pos + 4 + len) else {
            break;
        };
        pos += 4 + len;
        if nal.first().map(|b| b & 0x1f) != Some(6) {
            continue;
        }
        // Remove emulation prevention.
        let mut rbsp = vec![];
        let mut zeros = 0;
        for &b in &nal[1..] {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            rbsp.push(b);
        }
        if rbsp.len() < 12 || rbsp[0] != 4 {
            continue;
        }
        let p = &rbsp[2..];
        if p.get(..7) != Some(&[0xb5, 0x00, 0x31, b'G', b'A', b'9', b'4'][..])
            || p.get(7) != Some(&3)
        {
            continue;
        }
        let count = (p[8] & 0x1f) as usize;
        for t in p[10..].as_chunks::<3>().0.iter().take(count) {
            if t[0] & 0x04 != 0 && t[0] & 0x03 == 0 {
                out.push([t[1], t[2]]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(id: u64, s: u64, e: u64, t: &str) -> Cue {
        Cue {
            id,
            start_us: s,
            end_us: e,
            text: t.into(),
            provisional: false,
        }
    }

    fn decode_all(pairs: impl IntoIterator<Item = [u8; 2]>) -> Vec<Shown> {
        let mut d = Cea608Decoder::default();
        pairs.into_iter().filter_map(|p| d.feed(p)).collect()
    }

    #[test]
    fn parity_is_odd_and_known_codes_match_the_standard() {
        for b in 0..0x80u8 {
            assert_eq!(parity(b).count_ones() % 2, 1, "{b:#x}");
        }
        // RCL is 14 20 on the wire (0x94 0x20); EOC 94 2F; EDM 94 2C.
        assert_eq!(pair(0x14, 0x20), [0x94, 0x20]);
        assert_eq!(pair(0x14, 0x2f), [0x94, 0x2f]);
        assert_eq!(pair(0x14, 0x2c), [0x94, 0x2c]);
        // Row 15 PAC white indent 0 is 14 70 (0x94 0x70); row 14 is 14 50 (0x94 0xd0).
        assert_eq!(pac(15), [0x94, 0x70]);
        assert_eq!(pac(14), [0x94, 0xd0]);
    }

    #[test]
    fn layout_wraps_on_words_and_keeps_two_lines() {
        assert_eq!(layout("Hello there"), vec!["Hello there"]);
        let l = layout("This is a long sentence that will need two lines to fit nicely");
        assert_eq!(l.len(), 2);
        assert!(l.iter().all(|x| x.chars().count() <= 32));
        assert_eq!(layout("a\nb\nc").len(), 2);
        assert_eq!(layout("   ").len(), 0);
    }

    #[test]
    fn a_cue_round_trips_through_the_608_decoder() {
        for text in [
            "Hello, everyone.",
            "Good morning,\nand welcome to Grace",
            "Señor José — café ñ",
        ] {
            let shown = decode_all(load_sequence(text));
            let want = layout(text).join("\n");
            let want: String = want
                .chars()
                .map(|c| {
                    if c == '\n' {
                        c
                    } else {
                        char_back(char_code(c))
                    }
                })
                .collect();
            assert_eq!(shown, vec![Shown::Text(want)], "{text}");
        }
        assert_eq!(decode_all(clear_sequence()), vec![Shown::Cleared]);
    }

    #[test]
    fn captions_appear_at_the_cue_start_and_clear_at_the_end() {
        let mut enc = Cea608Encoder::new(30.0);
        assert!(enc.push_cue(cue(1, 2_000_000, 4_000_000, "Hello there everyone")));
        assert!(
            !enc.push_cue(cue(1, 2_000_000, 4_000_000, "Hello there everyone")),
            "same id is a duplicate"
        );
        assert!(!enc.push_cue(Cue {
            provisional: true,
            ..cue(2, 5_000_000, 6_000_000, "guess")
        }));
        let mut d = Cea608Decoder::default();
        let mut events = vec![];
        for f in 0..180u64 {
            let pts = f * 1_000_000 / 30;
            if let Some(p) = enc.on_frame(pts) {
                if let Some(s) = d.feed(p) {
                    events.push((pts, s));
                }
            }
        }
        assert_eq!(events.len(), 2, "{events:?}");
        let (t_on, on) = &events[0];
        let (t_off, off) = &events[1];
        assert_eq!(on, &Shown::Text("Hello there everyone".into()));
        assert!((1_900_000..2_100_000).contains(t_on), "appears at {t_on}");
        assert_eq!(off, &Shown::Cleared);
        assert!((4_000_000..4_150_000).contains(t_off), "clears at {t_off}");
    }

    #[test]
    fn a_long_cue_is_shown_as_consecutive_captions_not_cut_short() {
        // Two 42-column lines (the studio-captions limit) need three or four 32-column lines.
        let text = "Brothers and sisters, welcome to this morning's service\nwhere we will read from the book of Romans";
        let mut enc = Cea608Encoder::new(30.0);
        assert!(enc.push_cue(cue(5, 2_000_000, 8_000_000, text)));
        let mut d = Cea608Decoder::default();
        let mut shown = vec![];
        for f in 0..300u64 {
            if let Some(s) = enc.on_frame(f * 1_000_000 / 30) {
                shown.extend(d.feed(s));
            }
        }
        let texts: Vec<String> = shown
            .iter()
            .filter_map(|s| {
                if let Shown::Text(t) = s {
                    Some(t.clone())
                } else {
                    None
                }
            })
            .collect();
        assert!(texts.len() >= 2, "{shown:?}");
        let words: Vec<&str> = texts.iter().flat_map(|t| t.split_whitespace()).collect();
        let want: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(words, want, "every word, once, in order");
        assert!(texts
            .iter()
            .all(|t| t.lines().count() <= 2 && t.lines().all(|l| l.chars().count() <= 32)));
        assert_eq!(shown.last(), Some(&Shown::Cleared));
    }

    #[test]
    fn sei_carries_the_pairs_and_survives_emulation_prevention() {
        let pairs = vec![[0x80, 0x80], [0x94, 0x20], [0x00, 0x00], [0x00, 0x01]];
        let nal = sei_nal(&pairs);
        assert_eq!(nal[0], 0x06);
        let slice = [0, 0, 0, 2, 0x65, 0x88];
        let au = insert_sei(&slice, &pairs);
        assert_eq!(&au[au.len() - 6..], &slice, "the picture is untouched");
        assert_eq!(extract_pairs(&au), pairs);
        assert!(
            !nal.windows(3)
                .any(|w| w == [0, 0, 0] || w == [0, 0, 1] || w == [0, 0, 2]),
            "no start-code lookalikes"
        );
        assert_eq!(insert_sei(&slice, &[]), slice);
        assert!(extract_pairs(&slice).is_empty());
    }

    #[test]
    fn resync_reloads_what_is_on_screen_and_clears_when_nothing_is() {
        let mut enc = Cea608Encoder::new(30.0);
        enc.push_cue(cue(1, 1_000_000, 10_000_000, "Still talking"));
        // Run to 5 s, then pretend the connection dropped and came back.
        for f in 0..150u64 {
            enc.on_frame(f * 1_000_000 / 30);
        }
        assert_eq!(enc.resync(5_000_000), 1);
        let mut d = Cea608Decoder::default();
        let shown: Vec<Shown> = (0..60u64)
            .filter_map(|f| enc.on_frame(5_000_000 + f * 33_333))
            .filter_map(|p| d.feed(p))
            .collect();
        assert_eq!(shown[0], Shown::Text("Still talking".into()));
        // A cue that ended while we were away: the viewer's screen is cleared.
        let mut enc = Cea608Encoder::new(30.0);
        enc.push_cue(cue(1, 1_000_000, 3_000_000, "Gone"));
        assert_eq!(enc.resync(6_000_000), 0);
        let mut d = Cea608Decoder::default();
        let shown: Vec<Shown> = (0..10u64)
            .filter_map(|f| enc.on_frame(6_000_000 + f * 33_333))
            .filter_map(|p| d.feed(p))
            .collect();
        assert_eq!(shown, vec![Shown::Cleared]);
    }
}
