//! VISCA over a real (pseudo-terminal) serial line: the camera simulator sits on the master side of
//! a pty and the code under test opens the slave by path, so termios setup, read timeouts and the
//! 0xFF framing all run against a real kernel driver.
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use studio_camera::control::*;
use studio_camera::serial::*;
use studio_camera::visca::sim::*;

fn pty() -> (std::fs::File, String) {
    let (mut m, mut s) = (0, 0);
    let mut name = [0 as libc::c_char; 128];
    // SAFETY: out parameters are valid; name is large enough for a tty path.
    let r = unsafe {
        libc::openpty(
            &mut m,
            &mut s,
            name.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(r, 0, "openpty");
    // Keep the slave open for the life of the test so the master never sees a hang-up.
    std::mem::forget(unsafe { std::fs::File::from_raw_fd(s) });
    // SAFETY: openpty gave us a fresh descriptor.
    let master = unsafe { std::fs::File::from_raw_fd(m) };
    // SAFETY: openpty NUL-terminates the name.
    let path = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    (master, path)
}

/// Answer VISCA messages arriving on `master` with the simulator until the file closes.
fn serve(master: std::fs::File, cam: Shared) {
    let mut w = master.try_clone().unwrap();
    let mut r = master;
    std::thread::spawn(move || {
        let mut buf = vec![];
        let mut b = [0u8; 64];
        loop {
            match r.read(&mut b) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&b[..n]),
            }
            while let Some(i) = buf.iter().position(|&x| x == 0xFF) {
                let msg: Vec<u8> = buf.drain(..=i).collect();
                for reply in cam.lock().unwrap().handle(&msg) {
                    if w.write_all(&reply).is_err() {
                        return;
                    }
                }
            }
        }
    });
}

#[test]
fn zoom_and_position_work_over_a_serial_line() {
    let (master, path) = pty();
    let cam = shared();
    serve(master, cam.clone());
    let mut c = visca_serial(&path, 9600).unwrap();
    let caps = c.capabilities().unwrap();
    assert!(caps.ptz.pan_tilt);
    c.ptz_goto(Pose {
        pan: 0.5,
        tilt: -0.25,
        zoom: 0.5,
    })
    .unwrap();
    {
        let sim = cam.lock().unwrap();
        assert!(sim.pan > 0 && sim.tilt < 0 && sim.zoom > 0);
        assert!(sim
            .received
            .iter()
            .any(|m| m[1] == 0x01 && m[2] == 0x06 && m[3] == 0x02));
    }
    let p = c.ptz_position().unwrap();
    assert!((p.pan - 0.5).abs() < 0.05, "{p:?}");
}

#[test]
fn a_silent_camera_times_out_instead_of_hanging() {
    let (master, path) = pty();
    let _keep = master; // nobody answers
    let mut c = visca_serial(&path, 38400).unwrap();
    let t = std::time::Instant::now();
    let r = c.ptz_goto(Pose::default());
    assert!(r.is_err(), "{r:?}");
    assert!(t.elapsed() < Duration::from_secs(30));
}

#[test]
fn bad_baud_and_non_serial_paths_are_refused_with_words() {
    assert!(matches!(
        SerialPort::open("/dev/null", 9600),
        Err(CamError::Io(m)) if m.contains("not a serial port")
    ));
    let (_m, path) = pty();
    assert!(matches!(
        SerialPort::open(&path, 12345),
        Err(CamError::Io(m)) if m.contains("baud")
    ));
    assert!(matches!(
        SerialPort::open("/dev/does-not-exist", 9600),
        Err(CamError::Io(_))
    ));
}

#[test]
fn bytes_written_arrive_on_the_other_side_unchanged() {
    // 0x81 / 0xFF and every high bit must survive raw mode (no CR/LF or parity rewriting).
    let (mut master, path) = pty();
    let mut p = SerialPort::open(&path, 9600).unwrap();
    let data = [0x81u8, 0x01, 0x06, 0x01, 0x0A, 0x0D, 0x03, 0x03, 0x01, 0xFF];
    p.write_all(&data).unwrap();
    p.flush().unwrap();
    let got = Arc::new(Mutex::new(vec![]));
    let mut buf = [0u8; 16];
    while got.lock().unwrap().len() < data.len() {
        let n = master.read(&mut buf).unwrap();
        got.lock().unwrap().extend_from_slice(&buf[..n]);
    }
    assert_eq!(*got.lock().unwrap(), data);
}
