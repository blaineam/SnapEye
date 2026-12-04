//! The live loop on recorded audio: WAV clips go through the real recogniser (Vosk) inside
//! `PilotHost` exactly as microphone blocks would, and the show must advance. Needs
//! `STUDIO_VOSK_LIB`, `STUDIO_VOSK_MODEL` and `STUDIO_FOLLOW_CLIPS` (see
//! `scripts/ci/follow-clips.sh`); skipped without them unless `STUDIO_REQUIRE_SPEECH` is set.
//!
//! The "singing" is the same robotic approximation as in studio-follow's audio test, and the room is
//! silent: this proves the plumbing and the safety, not accuracy on a real band (design note).

use std::path::PathBuf;

use serde_json::{json, Value};
use studio_core::ui::{dispatch, Surface};
use studio_pilot::host::{vosk_factory, PilotHost};
use studio_pilot::surface::PilotSurface;
use studio_speech::audio::{read_wav, to_16k_i16};

struct Env {
    lib: PathBuf,
    model: PathBuf,
    clips: PathBuf,
    data: PathBuf,
}

fn env() -> Option<Env> {
    let get = |k| std::env::var_os(k).map(PathBuf::from);
    let (Some(lib), Some(model), Some(clips)) = (
        get("STUDIO_VOSK_LIB"),
        get("STUDIO_VOSK_MODEL"),
        get("STUDIO_FOLLOW_CLIPS"),
    ) else {
        assert!(
            std::env::var_os("STUDIO_REQUIRE_SPEECH").is_none(),
            "speech test environment missing"
        );
        eprintln!("skipped: no Vosk library, model and clips configured");
        return None;
    };
    Some(Env {
        lib,
        model,
        clips,
        data: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../studio-follow/tests/data"),
    })
}

fn clips(env: &Env, prefix: &str) -> Vec<(String, Vec<f32>)> {
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(&env.clips)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    v.sort();
    v.into_iter()
        .map(|(n, p)| {
            let (rate, f) = read_wav(&std::fs::read(&p).unwrap()).unwrap();
            let pcm = to_16k_i16(&f, rate);
            (n, pcm.iter().map(|&s| s as f32 / 32768.0).collect())
        })
        .collect()
}

/// Clips end to end with `gap_s` of silence after each, as 16 kHz blocks of 100 ms.
fn stream(clips: &[&Vec<f32>], gap_s: f64) -> Vec<Vec<f32>> {
    let mut all = vec![0.0f32; 16_000];
    for c in clips {
        all.extend(c.iter());
        all.extend(vec![0.0f32; (16_000.0 * gap_s) as usize]);
    }
    all.extend(vec![0.0f32; 16_000 * 4]);
    all.chunks(1600).map(<[f32]>::to_vec).collect()
}

fn index_of(s: &PilotSurface) -> Option<usize> {
    let v = serde_json::to_value(s.state()).unwrap();
    v["items"][0]["shown"].as_u64().map(|x| x as usize)
}

/// Feed the blocks through the host while ticking its clock, return the slide on air over time.
fn run(host: &std::sync::Arc<std::sync::Mutex<PilotHost>>, blocks: &[Vec<f32>]) -> Vec<usize> {
    let s = PilotSurface(host.clone());
    let mut seen: Vec<usize> = vec![];
    for b in blocks {
        host.lock().unwrap().feed(b, 16_000);
        if let Some(i) = index_of(&s) {
            if seen.last() != Some(&i) {
                seen.push(i);
            }
        }
    }
    seen
}

fn host(env: &Env) -> std::sync::Arc<std::sync::Mutex<PilotHost>> {
    let mut h = PilotHost::default();
    h.set_factory(vosk_factory(&env.lib, &env.model).expect("Vosk loads"));
    std::sync::Arc::new(std::sync::Mutex::new(h))
}

fn arm_at_start(host: &std::sync::Arc<std::sync::Mutex<PilotHost>>, spec: Value) {
    let mut s = PilotSurface(host.clone());
    let r = dispatch(
        &mut s,
        0,
        &json!({"op":"press","id":"follow_load","arg":spec}),
    );
    assert_eq!(r["ok"], true, "{r}");
    dispatch(
        &mut s,
        0,
        &json!({"op":"press","id":"slides_action","arg":{"type":"goto","index":0}}),
    );
    host.lock().unwrap().tick(10_000_000); // the operator's own pause is over
    let r = dispatch(
        &mut s,
        0,
        &json!({"op":"press","id":"follow_arm","arg":true}),
    );
    assert_eq!(r["ok"], true, "{r}");
}

/// The song deck as slide JSON and the clips to sing: verse 1 from its second line, chorus, verse 2.
fn song_case(env: &Env) -> (Value, Vec<Vec<f32>>) {
    let text = std::fs::read_to_string(env.data.join("song.txt")).unwrap();
    let mut secs: Vec<(String, Vec<String>)> = vec![];
    for l in text.lines().filter(|l| !l.is_empty()) {
        let (n, line) = l.split_once('|').unwrap();
        match secs.last_mut() {
            Some(s) if s.0 == n => s.1.push(line.into()),
            _ => secs.push((n.into(), vec![line.into()])),
        }
    }
    let label = |n: &str| match n {
        "v1" => "Verse 1",
        "c" => "Chorus",
        "v2" => "Verse 2",
        _ => "Bridge",
    };
    // The deck in show order: verse 1, chorus, verse 2, chorus again, bridge.
    let order = ["v1", "c", "v2", "c", "b"];
    let slides: Vec<Value> = order
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let lines = &secs.iter().find(|s| s.0 == *n).unwrap().1;
            json!({"id": format!("{n}{i}"), "group": label(n), "lines": lines})
        })
        .collect();
    let sung = clips(env, "sung-");
    let of = |n: &str| -> Vec<&Vec<f32>> {
        sung.iter()
            .filter(|(f, _)| f.trim_end_matches(".wav").ends_with(&format!("-{n}")))
            .map(|(_, a)| a)
            .collect()
    };
    // Sing: verse 1 from its second line (the first slide is already up), chorus, verse 2.
    let mut audio: Vec<&Vec<f32>> = of("v1").into_iter().skip(1).collect();
    audio.extend(of("c"));
    audio.extend(of("v2"));
    (
        json!({"mode": "songs", "slides": slides, "lead_ms": 0}),
        audio.into_iter().cloned().collect(),
    )
}

#[test]
fn recorded_singing_advances_the_slides_through_the_real_recogniser() {
    let Some(env) = env() else { return };
    let (spec, audio) = song_case(&env);
    let refs: Vec<&Vec<f32>> = audio.iter().collect();
    let h = host(&env);
    arm_at_start(&h, spec);
    let seen = run(&h, &stream(&refs, 1.5));
    eprintln!("slides on air over time: {seen:?}");
    assert!(
        seen.windows(2).all(|w| w[1] > w[0]),
        "only forward through the song, never a wild jump: {seen:?}"
    );
    assert!(
        seen.contains(&2),
        "got through the chorus to verse 2: {seen:?}"
    );
    assert!(h.lock().unwrap().heard_words > 40);
}

/// The same singing, but arriving the way the Linux microphone does: a recorder program's raw
/// 16 kHz output read by `start_command_mic` (here `cat` of a file), into the host.
#[cfg(unix)]
#[test]
fn a_recorder_program_feeds_the_loop_like_the_linux_microphone() {
    let Some(env) = env() else { return };
    let (spec, audio) = song_case(&env);
    let refs: Vec<&Vec<f32>> = audio.iter().collect();
    let pcm: Vec<u8> = stream(&refs, 1.5)
        .concat()
        .iter()
        .flat_map(|&x| ((x * 32767.0) as i16).to_le_bytes())
        .collect();
    let file = std::env::temp_dir().join(format!("studio-pilot-mic-{}.raw", std::process::id()));
    std::fs::write(&file, pcm).unwrap();
    let h = host(&env);
    arm_at_start(&h, spec);
    let mic = studio_pilot::host::start_command_mic(h.clone(), "cat", &[file.to_str().unwrap()])
        .expect("the recorder starts");
    let t = std::time::Instant::now();
    while h.lock().unwrap().listening() {
        assert!(t.elapsed().as_secs() < 120, "the recorder never ended");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    drop(mic);
    let g = h.lock().unwrap();
    assert!(
        g.error.contains("microphone stopped"),
        "running out of audio is reported, not silent: {}",
        g.error
    );
    let shown = g.pilot().unwrap().show.index();
    assert!(
        shown >= Some(2),
        "slides advanced from the recorder's audio: {shown:?}"
    );
    assert!(g.heard_words > 40);
}

#[test]
fn a_recorded_talk_advances_the_slides_by_key_points_and_a_reference() {
    let Some(env) = env() else { return };
    let spoken = clips(&env, "talk-");
    assert!(spoken.len() >= 10);
    let slides = json!([
        {"id":"s0","lines":["Welcome and the heart of hospitality"],"notes":"open doors table neighbours welcome strangers kitchen invitation generosity"},
        {"id":"s1","lines":["Hospitality is a practice not a mood"],"notes":"habit practice rhythm schedule dinner weekly commitment routine"},
        {"id":"s2","lines":["Barriers that keep us closed"],"notes":"fear busyness pride comparison clutter perfect house excuses"},
        {"id":"s3","lines":["What Jesus did at the table"],"notes":"Zacchaeus tax collector sinners bread cup dinner reputation scandal"},
        {"id":"s4","lines":["John 3:16","For God so loved the world, that he gave his only begotten Son"]},
        {"id":"s5","lines":["Making room this week"],"notes":"invite neighbour coworker meal calendar text message one person"}
    ]);
    let all: Vec<&Vec<f32>> = spoken.iter().map(|(_, a)| a).collect();
    let h = host(&env);
    arm_at_start(
        &h,
        json!({"mode": "speech", "slides": slides, "lead_ms": 0,
               "reference": std::fs::read_to_string(env.data.join("reference_text.txt")).unwrap()}),
    );
    let seen = run(&h, &stream(&all, 0.75));
    eprintln!("slides on air over time: {seen:?}");
    assert!(
        seen.windows(2).all(|w| w[1] > w[0]),
        "only forward through the talk: {seen:?}"
    );
    assert!(
        seen.last().is_some_and(|&l| l >= 3),
        "followed the talk at least to the fourth point: {seen:?}"
    );
}

/// The real Linux path: PipeWire's PulseAudio interface with a virtual microphone, the sung clips
/// played into it, `start_system_mic` (parec) reading the default source. Needs a sound server
/// (see `scripts/ci/linux-sound.sh`); runs only with `STUDIO_LINUX_MIC=1`.
#[cfg(target_os = "linux")]
#[test]
fn the_linux_microphone_hears_a_virtual_microphone_and_the_slides_advance() {
    if std::env::var_os("STUDIO_LINUX_MIC").is_none() {
        eprintln!("skipped: STUDIO_LINUX_MIC not set");
        return;
    }
    let env = env().expect("speech environment");
    let (spec, audio) = song_case(&env);
    let refs: Vec<&Vec<f32>> = audio.iter().collect();
    let samples: Vec<i16> = stream(&refs, 1.5)
        .concat()
        .iter()
        .map(|&x| (x * 32767.0) as i16)
        .collect();
    let mut wav = Vec::new();
    let data_len = (samples.len() * 2) as u32;
    wav.extend(b"RIFF");
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(16_000u32.to_le_bytes());
    wav.extend(32_000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());
    wav.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    let file = std::env::temp_dir().join(format!("studio-pilot-mic-{}.wav", std::process::id()));
    std::fs::write(&file, wav).unwrap();

    let h = host(&env);
    arm_at_start(&h, spec);
    let mic = studio_pilot::host::start_system_mic(h.clone()).expect("a recorder starts");
    let mut player = std::process::Command::new("paplay")
        .arg("--device=snapeye_mic")
        .arg(&file)
        .spawn()
        .expect("paplay starts");
    let t = std::time::Instant::now();
    let mut reached = false;
    while t.elapsed().as_secs() < 150 {
        if h.lock().unwrap().pilot().unwrap().show.index() >= Some(2) {
            reached = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let _ = player.kill();
    let _ = player.wait();
    drop(mic);
    let g = h.lock().unwrap();
    assert!(
        reached,
        "slides never advanced; heard {} words; {}",
        g.heard_words, g.error
    );
}
