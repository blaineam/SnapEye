//! Which applications can have their sound recorded on its own: finding a program by name,
//! and listing the ones that are playing sound.

use super::windows_list;
use snapeye_core::{
    recording::{AudioApp, AudioAppInfo},
    Error, Result,
};
use std::collections::{HashMap, HashSet};
use windows::{
    core::Interface,
    Win32::{
        Foundation::{CloseHandle, HWND},
        Media::Audio::{
            eConsole, eRender, AudioSessionStateActive, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
        },
        UI::WindowsAndMessaging::GetWindowThreadProcessId,
    },
};

/// One running process.
#[derive(Debug, Clone)]
struct Proc {
    pid: u32,
    parent: u32,
    /// Program name without `.exe`.
    name: String,
}

fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    // SAFETY: a snapshot handle is read with the documented first/next calls, then closed.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(e.szExeFile.len());
            let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
            let name = exe
                .strip_suffix(".exe")
                .or_else(|| exe.strip_suffix(".EXE"))
                .unwrap_or(&exe)
                .to_owned();
            out.push(Proc {
                pid: e.th32ProcessID,
                parent: e.th32ParentProcessID,
                name,
            });
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Of the processes with this name, the one that started the others (its sound includes theirs).
fn root_of(matching: &[&Proc]) -> Option<u32> {
    let pids: HashSet<u32> = matching.iter().map(|p| p.pid).collect();
    matching
        .iter()
        .filter(|p| !pids.contains(&p.parent))
        .map(|p| p.pid)
        .min()
}

/// The process to record for `app`: a given id as it is, a name looked up among what is running.
pub fn resolve(app: &AudioApp) -> Result<u32> {
    match app {
        AudioApp::Pid(pid) => {
            if processes().iter().any(|p| p.pid == *pid) {
                Ok(*pid)
            } else {
                Err(Error::Backend(format!(
                    "no program is running with process id {pid}"
                )))
            }
        }
        AudioApp::Name(name) => {
            let all = processes();
            let matching: Vec<&Proc> = all.iter().filter(|p| app.matches_name(&p.name)).collect();
            root_of(&matching).ok_or_else(|| {
                Error::Backend(format!(
                    "no running program is called \"{name}\" (see `snapeye audio-apps` for what is playing)"
                ))
            })
        }
    }
}

/// Processes with an audio session on the default output, and whether each is playing now.
fn audio_sessions() -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    // SAFETY: COM calls with valid arguments; every result is checked.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(en) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return out;
        };
        let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return out;
        };
        let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
            return out;
        };
        let Ok(list) = mgr.GetSessionEnumerator() else {
            return out;
        };
        for i in 0..list.GetCount().unwrap_or(0) {
            let Ok(ctl) = list.GetSession(i) else {
                continue;
            };
            let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue; // the system's own sounds
            }
            let playing = ctl.GetState().is_ok_and(|s| s == AudioSessionStateActive);
            let e = out.entry(pid).or_insert(false);
            *e |= playing;
        }
    }
    out
}

/// Programs worth offering: those with an audio session, then those with a window.
pub fn list() -> Vec<AudioAppInfo> {
    let procs = processes();
    let names: HashMap<u32, &str> = procs.iter().map(|p| (p.pid, p.name.as_str())).collect();
    let me = std::process::id();
    let mut found: Vec<AudioAppInfo> = Vec::new();
    let mut add = |pid: u32, playing: bool| {
        let Some(name) = names.get(&pid) else { return };
        if pid == me || name.to_ascii_lowercase().starts_with("snapeye") {
            return;
        }
        if let Some(existing) = found.iter_mut().find(|a| a.name.eq_ignore_ascii_case(name)) {
            existing.playing |= playing;
        } else {
            found.push(AudioAppInfo {
                pid,
                name: (*name).to_owned(),
                playing,
            });
        }
    };
    for (pid, playing) in audio_sessions() {
        add(pid, playing);
    }
    for w in windows_list::list() {
        let mut pid = 0u32;
        // SAFETY: the window id came from the window list in this process; failure leaves pid 0.
        unsafe {
            GetWindowThreadProcessId(HWND(w.id as usize as *mut _), Some(&mut pid));
        }
        if pid != 0 {
            add(pid, false);
        }
    }
    found.sort_by(|a, b| {
        b.playing.cmp(&a.playing).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, name: &str) -> Proc {
        Proc {
            pid,
            parent,
            name: name.into(),
        }
    }

    #[test]
    fn the_program_that_started_the_others_is_chosen() {
        let a = [p(40, 4, "chrome"), p(41, 40, "chrome"), p(42, 40, "chrome")];
        assert_eq!(root_of(&a.iter().collect::<Vec<_>>()), Some(40));
        let b = [p(10, 1, "tone"), p(11, 1, "tone")];
        assert_eq!(
            root_of(&b.iter().collect::<Vec<_>>()),
            Some(10),
            "two unrelated copies: the oldest id"
        );
        assert_eq!(root_of(&[]), None);
    }
}
