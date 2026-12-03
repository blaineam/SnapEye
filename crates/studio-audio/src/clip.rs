//! The sound of a video file played on a cue: transport (play, pause, seek, loop) over decoded
//! audio that someone else supplies, rendered a block at a time without clicks.
//!
//! The decoder (in `studio-video`) implements [`ClipAudioSource`] and serves samples by position in
//! the clip. Everything about *when* lives here: the player counts samples, so its position is
//! exact and drift-free, and the picture follows that position (audio is the clock for a clip).
//! Pauses, resumes, seeks and loop points are smoothed over a few milliseconds so none of them
//! clicks.

pub use studio_core::audio_track::ClipAudioSource;

/// Where a clip is and what it is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipTransport {
    pub playing: bool,
    pub position_frames: u64,
    pub duration_frames: u64,
}

pub struct ClipPlayer {
    src: Box<dyn ClipAudioSource>,
    rate: u32,
    duration: u64,
    pos: u64,
    playing: bool,
    looping: Option<(u64, u64)>,
    /// Audio later than the picture by this many frames (negative: earlier).
    trim: i64,
    /// Smoothing envelope, 0 (silent) to 1.
    env: f32,
    fade: u64,
    /// Where playback was when it was paused, to resume exactly there.
    resume_at: Option<u64>,
    /// The clip's own level (0 to 1), smoothed over 10 ms, before any mixer fader.
    volume: f32,
    volume_target: f32,
    /// A seek in progress: the old position and how far into the crossfade we are.
    tail: Option<(u64, u64)>,
    pub underruns: u64,
}

const CHUNK: usize = 64;

impl ClipPlayer {
    pub fn new(src: Box<dyn ClipAudioSource>, rate: u32) -> Self {
        let duration = src.duration_frames();
        ClipPlayer {
            src,
            rate,
            duration,
            pos: 0,
            playing: false,
            looping: None,
            trim: 0,
            env: 0.0,
            fade: (rate as u64 / 200).max(8), // 5 ms
            resume_at: None,
            volume: 1.0,
            volume_target: 1.0,
            tail: None,
            underruns: 0,
        }
    }

    pub fn transport(&self) -> ClipTransport {
        ClipTransport {
            playing: self.playing,
            position_frames: self.resume_at.unwrap_or(self.pos),
            duration_frames: self.duration,
        }
    }

    /// The clip's own volume, 0 to 1 (the mixer fader sits on top of it).
    pub fn set_volume(&mut self, v: f32) {
        self.volume_target = v.clamp(0.0, 1.0);
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn us_to_frames(&self, us: u64) -> u64 {
        us * self.rate as u64 / 1_000_000
    }

    pub fn play(&mut self) {
        if self.pos >= self.duration && self.looping.is_none() {
            self.pos = 0; // played to the end: play again from the start
        }
        self.resume_at = None;
        self.playing = true;
    }

    pub fn pause(&mut self) {
        if self.playing {
            self.playing = false;
            self.resume_at = Some(self.pos);
        }
    }

    pub fn stop(&mut self) {
        self.pause();
        self.seek(0);
    }

    pub fn seek(&mut self, frame: u64) {
        let to = frame.min(self.duration);
        let sounding = self.playing || self.env > 0.0;
        if sounding && self.tail.is_none() {
            self.tail = Some((self.resume_at.unwrap_or(self.pos), 0));
        }
        self.pos = to;
        if self.resume_at.is_some() {
            self.resume_at = Some(to);
        }
    }

    /// Loop between two points (frames), or `None` to play through.
    pub fn set_loop(&mut self, region: Option<(u64, u64)>) {
        let fade = self.fade;
        self.looping = region
            .map(|(a, b)| (a.min(self.duration), b.min(self.duration)))
            .filter(|(a, b)| *b > *a + fade * 2);
    }

    /// Move the sound later (positive) or earlier (negative) against the picture.
    pub fn set_trim_frames(&mut self, frames: i64) {
        self.trim = frames;
    }

    /// Stereo audio for `at` (frames, may be negative = before the clip), zeros where there is none.
    fn fetch(&mut self, at: i64, n: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; n * 2];
        let mut skip = 0usize;
        let mut start = at;
        if start < 0 {
            skip = (-start) as usize;
            start = 0;
        }
        if skip >= n {
            return out;
        }
        let want = n - skip;
        let got = self.src.read(start as u64, &mut out[skip * 2..]);
        let at_end = (start as u64 + got as u64) >= self.duration;
        if got < want && !at_end {
            self.underruns += 1;
        }
        out
    }

    /// The next `frames` frames of the clip's sound, stereo interleaved (silence while stopped).
    pub fn render(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        let mut i = 0;
        while i < frames {
            let n = (frames - i).min(CHUNK);
            let idle = !self.playing && self.env <= 0.0 && self.tail.is_none();
            if idle {
                break;
            }
            let (chunk, used) = self.chunk(n);
            out[i * 2..(i + used) * 2].copy_from_slice(&chunk);
            i += used;
        }
        out
    }

    /// Render up to `n` frames; returns them and how many it did (a boundary can cut it short).
    fn chunk(&mut self, n: usize) -> (Vec<f32>, usize) {
        let mut n = n;
        let fade = self.fade;
        // positions: where this chunk reads, and loop handling
        let mut zone: Option<(u64, u64)> = None; // (loop start, offset into the crossfade)
        if self.playing {
            if let Some((a, b)) = self.looping {
                let zone_start = b.saturating_sub(fade);
                if self.pos < zone_start {
                    n = n.min((zone_start - self.pos) as usize);
                } else if self.pos < b {
                    n = n.min((b - self.pos) as usize);
                    zone = Some((a, self.pos - zone_start));
                } else {
                    self.pos = a; // outside the loop (set after the playhead passed it)
                }
            } else if self.pos < self.duration {
                n = n.min((self.duration - self.pos) as usize);
            }
        }
        let read_at = |p: u64, trim: i64| p as i64 - trim;
        let mut a = self.fetch(read_at(self.pos, self.trim), n);
        if let Some((start, off)) = zone {
            let b = self.fetch(read_at(start + off, self.trim), n);
            for f in 0..n {
                let w = (off + f as u64) as f32 / fade as f32;
                for c in 0..2 {
                    a[f * 2 + c] = a[f * 2 + c] * (1.0 - w) + b[f * 2 + c] * w;
                }
            }
        }
        // seek: fade the old position out while the new one fades in
        if let Some((old, done)) = self.tail {
            let m = n.min((fade - done) as usize);
            let o = self.fetch(read_at(old + done, self.trim), m);
            for f in 0..m {
                let w = (done + f as u64) as f32 / fade as f32;
                for c in 0..2 {
                    a[f * 2 + c] = a[f * 2 + c] * w + o[f * 2 + c] * (1.0 - w);
                }
            }
            let done = done + m as u64;
            self.tail = (done < fade).then_some((old, done));
        }
        // play/pause envelope
        let target = if self.playing { 1.0 } else { 0.0 };
        let step = 1.0 / fade as f32;
        for f in 0..n {
            if self.env < target {
                self.env = (self.env + step).min(target);
            } else if self.env > target {
                self.env = (self.env - step).max(target);
            }
            let vstep = 1.0 / (self.rate as f32 * 0.01);
            if self.volume < self.volume_target {
                self.volume = (self.volume + vstep).min(self.volume_target);
            } else if self.volume > self.volume_target {
                self.volume = (self.volume - vstep).max(self.volume_target);
            }
            let g = self.env * self.volume;
            a[f * 2] *= g;
            a[f * 2 + 1] *= g;
        }
        // advance
        if self.playing || self.env > 0.0 || self.resume_at.is_some() {
            if self.playing {
                self.pos += n as u64;
                if let (Some((a_, b)), true) = (self.looping, zone.is_some()) {
                    if self.pos >= b {
                        self.pos = a_ + fade;
                    }
                }
                if self.looping.is_none() && self.pos >= self.duration {
                    self.pos = self.duration;
                    self.playing = false;
                    self.env = 0.0;
                }
            } else if self.env <= 0.0 {
                if let Some(r) = self.resume_at {
                    self.pos = r; // the fade-out is over: the playhead goes back to where it paused
                }
            } else {
                self.pos += n as u64; // still fading out
            }
        }
        (a, n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clip whose sample at frame `f` is `f / 1e6` on the left and `-f / 1e6` on the right, so
    /// every output sample says where in the clip it came from.
    struct Ramp(u64);

    impl ClipAudioSource for Ramp {
        fn read(&mut self, start: u64, out: &mut [f32]) -> usize {
            let n = (out.len() / 2).min(self.0.saturating_sub(start) as usize);
            for i in 0..n {
                let v = (start + i as u64) as f32 / 1e6;
                out[i * 2] = v;
                out[i * 2 + 1] = -v;
            }
            n
        }
        fn duration_frames(&self) -> u64 {
            self.0
        }
    }

    fn player(frames: u64) -> ClipPlayer {
        ClipPlayer::new(Box::new(Ramp(frames)), 48_000)
    }

    fn frame_of(l: f32) -> u64 {
        (l * 1e6).round() as u64
    }

    #[test]
    fn a_stopped_clip_is_silent_and_playing_starts_with_a_short_fade_in() {
        let mut p = player(48_000);
        assert!(p.render(480).iter().all(|v| *v == 0.0));
        p.play();
        let o = p.render(480);
        assert_eq!(o[0], 0.0, "starts from silence");
        assert!(o[2 * 100] > 0.0);
        // after the 5 ms fade the sound is the clip, sample for sample
        for f in 300..480 {
            assert!((o[f * 2] - f as f32 / 1e6).abs() < 1e-9, "frame {f}");
            assert!((o[f * 2 + 1] + f as f32 / 1e6).abs() < 1e-9);
        }
        assert_eq!(p.transport().position_frames, 480);
    }

    #[test]
    fn pause_fades_out_and_resume_continues_exactly_where_it_stopped() {
        let mut p = player(48_000);
        p.play();
        p.render(4800);
        p.pause();
        let o = p.render(960);
        // fading out over 5 ms (240 frames), then silence
        assert!(o[0] != 0.0);
        assert!(o[2 * 400..].iter().all(|v| *v == 0.0));
        let paused_at = p.transport().position_frames;
        assert_eq!(paused_at, 4800, "the playhead is where pause was pressed");
        p.play();
        let o = p.render(960);
        // resumes from the paused frame, not from where the fade ended
        assert_eq!(frame_of(o[2 * 500]), 4800 + 500);
    }

    #[test]
    fn a_seek_while_playing_crossfades_without_a_jump() {
        let mut p = player(480_000);
        p.play();
        p.render(4800);
        p.seek(100_000);
        let o = p.render(960);
        // no sample-to-sample step bigger than the clip's own slope plus the fade
        let worst = (1..960)
            .map(|f| (o[f * 2] - o[(f - 1) * 2]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.0005, "a click of {worst}");
        // after the crossfade it is playing from the new place
        assert_eq!(frame_of(o[2 * 500]), 100_000 + 500);
        // a seek while paused just moves the playhead
        p.pause();
        p.render(480);
        p.seek(20_000);
        assert!(p.render(480).iter().all(|v| *v == 0.0));
        assert_eq!(p.transport().position_frames, 20_000);
    }

    #[test]
    fn a_loop_wraps_at_its_end_with_no_jump_and_keeps_going() {
        let mut p = player(480_000);
        p.set_loop(Some((1_000, 11_000)));
        p.seek(1_000);
        p.play();
        let mut all = vec![];
        for _ in 0..30 {
            all.extend(p.render(960)); // 28 800 frames: nearly three laps
        }
        let l: Vec<f32> = all.chunks(2).map(|f| f[0]).collect();
        let worst = (300..l.len())
            .map(|i| (l[i] - l[i - 1]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.0005, "a click of {worst} at a loop point");
        // it never plays outside the loop
        assert!(l[300..]
            .iter()
            .all(|v| frame_of(*v) >= 1_000 && frame_of(*v) <= 11_000));
        assert!(p.transport().playing);
        assert!(p.transport().position_frames < 11_000);
    }

    #[test]
    fn playing_to_the_end_stops_and_play_again_starts_over() {
        let mut p = player(2_000);
        p.play();
        let o = p.render(4_000);
        assert!(!p.transport().playing);
        assert_eq!(p.transport().position_frames, 2_000);
        assert!(
            o[2 * 2_100..].iter().all(|v| *v == 0.0),
            "silent after the end"
        );
        p.play();
        assert_eq!(p.transport().position_frames, 0, "starts over");
        assert!(p.transport().playing);
    }

    #[test]
    fn a_trim_moves_the_sound_against_the_picture() {
        let mut p = player(48_000);
        p.set_trim_frames(960); // sound 20 ms late
        p.play();
        let o = p.render(2_400);
        // at picture position 2000 the sound is the clip's frame 2000 - 960
        assert_eq!(frame_of(o[2 * 2_000]), 2_000 - 960);
        let mut e = player(48_000);
        e.set_trim_frames(-960); // 20 ms early
        e.play();
        let o = e.render(2_400);
        assert_eq!(frame_of(o[2 * 2_000]), 2_000 + 960);
        // before the clip's own start, a late sound is silence
        let mut l = player(48_000);
        l.set_trim_frames(2_000);
        l.play();
        let o = l.render(1_000);
        assert!(o.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_decoder_that_falls_behind_is_silence_and_counted() {
        struct Slow;
        impl ClipAudioSource for Slow {
            fn read(&mut self, _s: u64, _o: &mut [f32]) -> usize {
                0
            }
            fn duration_frames(&self) -> u64 {
                48_000
            }
        }
        let mut p = ClipPlayer::new(Box::new(Slow), 48_000);
        p.play();
        let o = p.render(960);
        assert!(o.iter().all(|v| *v == 0.0));
        assert!(p.underruns > 0);
        assert_eq!(p.transport().position_frames, 960, "time still moves");
    }

    #[test]
    fn the_clips_own_volume_is_smoothed() {
        let mut p = ClipPlayer::new(Box::new(Dc), 48_000);
        p.play();
        p.render(2_000);
        p.set_volume(0.2);
        let o = p.render(1_000);
        let worst = (1..1_000)
            .map(|f| (o[f * 2] - o[(f - 1) * 2]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.01, "a step of {worst}");
        assert!((o[999 * 2] - 0.1).abs() < 1e-3, "{}", o[999 * 2]);
    }

    struct Dc;
    impl ClipAudioSource for Dc {
        fn read(&mut self, _s: u64, out: &mut [f32]) -> usize {
            out.fill(0.5);
            out.len() / 2
        }
        fn duration_frames(&self) -> u64 {
            1 << 40
        }
    }

    #[test]
    fn the_position_is_exact_over_a_long_clip() {
        // ten minutes, in awkward block sizes: the position is the sample count, to the frame
        let mut p = player(48_000 * 600);
        p.play();
        let mut total = 0u64;
        let sizes = [1600usize, 1597, 480, 1024, 333];
        let mut i = 0;
        while total < 48_000 * 600 - 2_000 {
            let n = sizes[i % sizes.len()];
            p.render(n);
            total += n as u64;
            i += 1;
        }
        assert_eq!(p.transport().position_frames, total);
    }
}
