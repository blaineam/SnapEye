# Studio self-tuning clean-up (`studio-clean`)

Check boxes on a microphone, a camera's sound, a music feed or the master; the sound tunes itself
live. Our own algorithms from published techniques, in pure Rust with no operating-system code
(it builds for Windows, macOS, Linux, WebAssembly, iOS and Android). Commercial VST3 plug-ins stay
supported beside it by the plug-in host; nothing here copies any vendor's code or models.

## What it is

`studio_clean::Cleanup` is one chain object per feed (mono or linked stereo) or for the master.
The processors that are ticked run in this fixed order:

1. **Hum removal**: auto-detects 50 or 60 Hz mains and which harmonics are present (Hann-windowed
   Goertzel lines on a decimated copy, one second blocks, two-of-three vote), then removes each line
   with a synchronous detector (demodulate at the harmonic, average about 0.6 s, subtract). A
   detector that narrow has no ringing, so speech that crosses a harmonic is left alone (a Q 40
   notch cost 3 to 4 dB of SNR under speech in testing; this gains 4 to 6 dB).
2. **The spectral stage** (one STFT: 512 point at 48 kHz, 75 percent overlap, sqrt-Hann, latency
   one frame), sharing one analysis between:
   - **Noise reduction**: Wiener gain with the decision-directed a priori SNR (Ephraim and Malah
     1984), noise floor from a per-bin minimum follower (fast down, 5 dB per second up), gain smoothed
     in time and frequency, floor and over-subtraction set by strength.
   - **Room (reverb) reduction**: late-reverberation spectral subtraction (Lebart et al. 2001): the tail
     is estimated from the smoothed power 60 ms earlier and removed only where the sound is dying
     away, never at onsets or steady parts.
   - **Tone balance**: long-term (6 s) 1/3-octave band energy against a target curve for the
     detected source (voice, music, instrument, room), bounded corrections (3 to 9 dB cuts, half that
     for boosts, never boosting into the noise, a 1 dB dead band), moving at most about 2 dB per second,
     plus bounded narrow cuts (up to 6 dB) where a bin stays 7 dB above its neighbourhood.
   - **Feedback guard**: a narrow peak that stays 25 times above its neighbours and keeps growing
     (1.2x or more per quarter second, twice running) gets a 10 to 24 dB cut, held for as long as the
     peak is still there; a steady instrument tone does not grow, so it is left alone.
   - **Voice or music detection**: level variation over 2 s and the share of energy in 100 Hz to 4 kHz,
     with hysteresis; it picks the tone target when the source is "auto".
3. **Gate/expander**: a noise floor taken as the quietest 10 ms of the last two seconds, a 5 ms
   look-ahead (the audio is delayed so the gate opens before the word), hold, and a smooth 2:1 downward
   expansion that closes quickly and opens faster than it closes.
4. **De-ess**: splits at 4.8 kHz, compares the high band with the voice body against the voice's own
   median ratio, and turns only the high part down while it stands out, 1 ms look-ahead.
5. **Compressor**: threshold from the median of the feed's level distribution (a histogram), ratio
   from its spread (a steady feed is left alone: ratio 1), release from the same, all slewed; the
   gain moves at most 60 dB per second down and 25 up.
6. **Leveller**: BS.1770 K-weighted, gated (400 ms windows, absolute and relative gates) loudness over
   10 s, feed-forward, rate-limited, never raised while the feed is quiet; on the master a slow
   feedback trim from the output absorbs whatever the limiter takes.
7. **True-peak limiter** (master): 4x oversampled detection (129-tap polyphase, phases exactly on
   0, 1/4, 1/2 and 3/4 sample), look-ahead sliding minimum and a box smoother, so no reconstructed
   peak passes the ceiling (default -1 dBTP; the detector keeps 0.15 dB in hand).

Beside the chain: **`Ducker`** (music under speech: a band-passed speech detector with its own
floor, 6 to 20 dB depth, 40 dB per second down and 10 up) and **`Masker`** (mic-to-mic: gain sharing
that turns a mic well below the leading one down by up to 4 to 16 dB, with a bounded 2.6 kHz
presence dip so the leading voice is not masked). They are separate objects because they need other
feeds; the host wires the key signal in.

Every processor has a bypass (the check box), a strength (0 to 1), a "working" value for its meter,
and a place in `Status`. `Settings` is a serialisable struct with presets (`Preset::Microphone`,
`CameraSound`, `Music`, `Master`, `QuickMic`). **Learn** speeds every adaptive part up for
`learn_seconds`, then keeps what it found; **Freeze** stops all adaptation and holds it. The whole
chain has an A/B **bypass** that crossfades (20 ms) to the delayed dry sound.

### Real-time and determinism rules

- No allocation and no lock on the audio thread (a test counts allocations with a global allocator).
- The latency is constant and reported (`latency_samples`): a stage that is not ticked stays a
  delay, so nothing shifts when a box is ticked.
- Processing is driven sample by sample and all control updates sit on a 64-sample grid, so the
  output does not depend on how the audio is cut into blocks. Whole-buffer (the edit-list re-render)
  and any live block size give **bit-identical** output when settings changes land on the same samples.
- Every input sample is sanitised (NaN, infinity, huge values, subnormals) before it can reach state.

## Noise reduction: the decision and the licence check

| Candidate | Licence | `deny.toml` | Quality | Latency / cost | Fit |
|---|---|---|---|---|---|
| RNNoise / `nnnoiseless` (Rust port) | BSD-3-Clause (model weights too) | allowed | strong on speech in non-stationary noise at 48 kHz | 10 ms, light | needs the model blob in the build; fixed 10 ms frame; output not bit-reproducible across SIMD paths unless pinned |
| DeepFilterNet | MIT or Apache-2.0 | allowed | best of the three | 40 ms, runs a neural net (tract/ONNX), heavy on weak PCs | large runtime and model, hard on wasm/iOS/Android |
| WebRTC audio processing | BSD-3-Clause | allowed | moderate | 10 ms | C++ build and cross-compiling for six targets; its own adaptive state is not offline-reproducible |
| **Own Wiener + minimum follower** (chosen) | ours (AGPL) | n/a | good on stationary noise (hiss, fans, rumble, room tone); weaker on babble and clicks | 10.7 ms, about 1 percent of a core | pure Rust, no model, identical on every target, and live == offline |

**Decision:** our own classical stage, because a church's noise is mostly stationary (HVAC, hiss, hum,
room tone), because live and the edit-list re-render must be bit-identical, and because the same
crate must build for WebAssembly, iOS and Android with nothing but `std`. Every candidate above
passes the licence gate, so a learned denoiser can be added later behind the same `Cleanup` surface
(for example `nnnoiseless` for non-stationary noise) if listening tests ask for it; that is a future
option, not a plan. Dev-only: `ebur128` (MIT) cross-checks our loudness and true peak.

## What the tests check (CI, objective, deterministic)

`crates/studio-clean/tests` with the metrics and signals in `crates/studio-clean-metrics`
(SNR, a STOI-style intelligibility measure, BS.1770 loudness and an 8x true-peak meter, band energies,
line levels, word error rate, gain-motion statistics; a seeded speech-like synthesiser with labelled
sibilants and pauses, music-like signals, hum, white and pink noise, synthetic room impulse
responses). Real speech: `crates/studio-speech/tests/clean_wer.rs` runs the clean-up on
espeak-ng and Windows-speech clips in noise and compares **Vosk word error rate** before and after
(CI only: needs the Vosk model). Measured values (not just thresholds) are printed by the tests.

| Claim | Test | Threshold | Measured here |
|---|---|---|---|
| Loudness lands on target | `loudness_lands_within_one_lu...` | within ±1 LU of -23, -16, -14 for any start level (-45 to -14), after 5 s lock-in | within 0.4 LU (worst -14.38 for a -14 target) |
| True peak under the ceiling | `true_peak_stays_under...` | BS.1770 4x meter (the `ebur128` crate) at or under the ceiling for inter-sample, clipped and burst material; our 8x meter within 0.05 dB (inter-sample) | passes |
| Our loudness meter is right | `..._agrees_with_the_ebur128_crate` | integrated loudness within 0.1 LU, true peak within 0.3 dB, also at 44.1 and 96 kHz | passes |
| Noise reduction improves SNR | `noise_reduction_improves_snr...` | at least +6 dB (white, 10 and 0 dB in), +3 dB (pink, 5 dB in) | +7.0, +4.3, +8.7 |
| ...without hurting intelligibility | same, STOI-style; Vosk WER in CI | STOI-style within 0.02; WER no worse than +0.10 | STOI-style within 0.005 of the noisy input (0.975 to 0.972, 0.914 to 0.910, 0.910 to 0.915); Vosk numbers print in CI |
| Hum lines drop | `hum_lines_drop...` | each of 5 harmonics at least 20 dB (50 and 60 Hz); +3 dB SNR with speech on top; detects the right mains | more than 45 dB on a hiss; +4.4 to +6.1 dB under speech |
| No false hum removal | `hum_removal_does_nothing...` | hum-free speech altered by under 1e-3 | passes |
| De-ess only during sibilants | `de_ess_reduces...` | sibilant band at least 3 dB down; voiced body within 0.3 dB; voiced high band within 1 dB | 10.5 dB down; 0.0 and 0.1 dB |
| Gate keeps word starts | `gate_removes_noise_between_words...` | pauses at least 6 dB quieter; every one of 75 word starts within 1.5 dB | 6.5 dB; 0.00 dB |
| The compressor never pumps | `compressor_never_pumps...` | steady noise and tone: gain sd under 0.25 dB, rate under 6 dB per second (the compressor holds ratio 1 on steady material, so the gain is dead still); dynamic speech: level spread reduced and gain rate under 75 dB per second | steady: sd 0.000 dB; dynamic: spread 25.7 to 21.4 dB, peak rate 66 dB per second |
| Tone balance moves toward the target | `tone_balance_moves...` | distance to the voice curve down by 20 percent or more (bass-heavy voice); bounded cut and 8 dB per second at most | 5.5 -> 2.6 dB; 4 dB per second |
| Feedback guard | `feedback_guard_...` | a growing 2.5 kHz howl cut 12 dB or more with speech unchanged; a steady tone untouched | 16.5 dB |
| Room reduction | `room_reduction_...` | tail between words 2 dB down, direct sound within 2 dB | 3.6 dB; 0.5 dB |
| Voice vs music | `voice_and_music_are_told_apart` | three seeds each | passes |
| Ducking, masking | `ducker_...`, `mic_masking_...` | music under speech 10 dB down and back; bleed 5 dB down, a lone speaker within 1 dB | 14.4 dB; 9.8 dB, 0.0 dB |
| Silence in, silence out | `silence_in...`, `near_silence...` | exact zeros out; -100 dBFS hiss not boosted | passes |
| Stability | `survives_extreme_input`, `survives_random_settings...` | NaN, infinity, 1e9, DC, subnormals, random settings changes: finite, no denormals, bounded | passes |
| Latency is what is reported | `reported_latency_matches...` | an impulse arrives exactly `latency_samples` later for every preset and role | exact |
| Live == offline | `live_and_offline_are_bit_identical` | any block sizes, both roles, bit for bit; settings changes at the same sample replay identically | exact |
| Allocation free | `the_audio_thread_never_allocates` | zero allocations in `process`, `set_settings`, `learn`, `status` | zero |
| Cost | `ten_minutes_of_audio_costs...` | under 5 percent of one core (ratio asserted, release build in CI) | 2.3 percent (feed), 1.5 percent (master) on a laptop |
| Hosted in the engine | `engine_host.rs` | per input with compensated latency (+7 dB SNR through the mixer), on the master bus, bypass is the dry sound | passes |
| Quick mode | `snapeye-core/tests/micclean.rs` | a noisy microphone recording through the recorders' packet path is at least 3 dB cleaner, the same for any packet size | passes |

The thresholds are floors chosen from what the algorithms deliver with room to spare; they are
raised, not lowered, as the DSP improves.

## Integration

- **Audio engine** (`studio-audio-rt`): `studio_clean::plugin::CleanPlugin` (feature `plugin`)
  implements `PluginInstance`. Register one factory per channel under `builtin:clean:<channel>`; the
  factory keeps the `Control` handle (`set_settings`, `learn`, `set_frozen`, `status`) for the
  control surface. Settings are also saved in the chain slot's state (JSON). The master bus runs two
  mono instances (one per side) today, which levels each side on its own; **for the master use
  `Cleanup::new(rate, 2, Role::Master, ...)` with `process_stereo`** (linked dynamics, one limiter
  gain) as soon as the engine can host a stereo slot.
- **Control surface** (agreed with the UI): per feed an item
  `{"kind":"cleanup","channel":<id or "master">,"source":...,"bypass","frozen","learn":"idle|learning|learned","features":{<id>:{"on","strength","working"}},"loudness"?:{...}}`
  with feature ids `tone, level, noise, hum, gate, deess, room, feedback, ducking, masking` (master
  adds `limiter` and `loudness`), and presses `cleanup_feature`, `cleanup_strength`, `cleanup_bypass`,
  `cleanup_learn`, `cleanup_freeze`, `cleanup_loudness`. `Status::working(id)` is the 0 to 1 meter.
- **Quick mode**: `snapeye_core::micclean::MicCleaner` on the microphone packets (settings
  `video.audio.clean_microphone`, "Clean up microphone" in the toolbar), wired into the Windows
  recorder. Other platforms' recorders can use the same type.

## What only a human ear on real rooms can judge (for the owner)

The numbers above say the processing does what it claims on synthetic and synthetic-speech signals.
They cannot say how it *sounds*:

1. **Artefacts**: "musical noise" or watery speech from noise reduction at high strength, on real voices and real room noise (HVAC, projector fans, a band next door, children).
2. **Tone balance taste**: whether the target curves suit your sanctuary's microphones and your speakers; whether it ever dulls a soloist or thins a bass voice.
3. **Breathing**: whether the compressor and leveller pump on real preaching, singing, applause and long pauses.
4. **Gate chatter** on soft speakers and trailing word ends; breaths cut too hard.
5. **De-esser lisp** on real voices; whether it spares "t", "ch", cymbals.
6. **Room reduction** on a very live space: whether it dries the voice without making it papery.
7. **Feedback guard** in a real loop (the test injects a howl; a real one reacts to our cut). Whether it lets a real howl bloom first.
8. **Auto-ducking** feel (speed, depth) and **masking** between real, bleeding lapel mics.
9. **Voice/music detection** on real material (choirs with spoken parts, spoken word over a pad).
10. **Loudness** against a hardware meter of your choice for your streaming service (platforms differ on how they normalise), and whether -16 LUFS web feels right for your audience.
11. **Latency** of about 11 ms on a feed is fine for a stream; judge it for a performer monitoring through the system.
12. Real **Vosk** intelligibility with real (not text-to-speech) voices.

Known limits: noise reduction is built for steady noise and does little for babble, clicks or music
in the background; tone balance and room reduction are conservative on purpose; the true-peak detector
is the 4x BS.1770 kind (full-band hard-clipped material can read about 1 dB higher under an ideal
8x reconstruction); a hum with a drifting frequency (a generator) needs the nominal 50 or 60 Hz to
be close.
