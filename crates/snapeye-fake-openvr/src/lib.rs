//! A stand-in for Valve's `openvr_api.dll` so CI can test VR capture with no headset.
//!
//! It exports the same C entry points and serves the two function tables SnapEye reads
//! (`IVRCompositor`, `IVRSystem`), laid out as in the vendored `openvr_capi.h`. Everything
//! else in those tables is null. The mirror texture for each eye is a real Direct3D 11
//! texture on the caller's device, rewritten 90 times a second with the picture defined in
//! `snapeye_testkit::vrpattern`, so the left and right eyes are visibly different and move.
//!
//! `FAKE_OPENVR_MODE` picks a failure to imitate: `no-steamvr` (SteamVR not running) or
//! `no-hmd` (no headset). `FAKE_OPENVR_FORMAT=srgb` serves the textures as `R8G8B8A8_UNORM_SRGB`.

#![cfg(windows)]
#![allow(clippy::missing_safety_doc)]

use snapeye_core::vr::Eye;
use snapeye_platform::openvr_abi as abi;
use snapeye_testkit::vrpattern as pattern;
use std::{
    collections::HashMap,
    ffi::{c_char, c_void, CStr},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::{
    core::Interface,
    Win32::Graphics::{
        Direct3D11::{
            ID3D11Device, ID3D11Multithread, ID3D11ShaderResourceView, ID3D11Texture2D,
            D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC,
            D3D11_USAGE_DEFAULT,
        },
        Dxgi::Common::{
            DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
        },
    },
};

fn mode() -> String {
    std::env::var("FAKE_OPENVR_MODE").unwrap_or_default()
}

// ---- entry points the app loads by name

#[no_mangle]
pub unsafe extern "C" fn VR_InitInternal(error: *mut i32, _app_type: i32) -> isize {
    let code = match mode().as_str() {
        "no-steamvr" => abi::INIT_NO_SERVER_FOR_BACKGROUND_APP,
        "no-hmd" => abi::INIT_HMD_NOT_FOUND,
        _ => abi::INIT_NONE,
    };
    if !error.is_null() {
        // SAFETY: the caller passes a valid out-pointer or null.
        unsafe { *error = code };
    }
    if code == 0 {
        1
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn VR_ShutdownInternal() {}

#[no_mangle]
pub extern "C" fn VR_IsHmdPresent() -> bool {
    mode() != "no-hmd"
}

#[no_mangle]
pub extern "C" fn VR_IsRuntimeInstalled() -> bool {
    true
}

#[no_mangle]
pub extern "C" fn VR_GetVRInitErrorAsSymbol(error: i32) -> *const c_char {
    match error {
        0 => c"VRInitError_None",
        abi::INIT_NO_SERVER_FOR_BACKGROUND_APP => c"VRInitError_Init_NoServerForBackgroundApp",
        abi::INIT_HMD_NOT_FOUND => c"VRInitError_Init_HmdNotFound",
        _ => c"VRInitError_Unknown",
    }
    .as_ptr()
}

#[no_mangle]
pub extern "C" fn VR_GetVRInitErrorAsEnglishDescription(error: i32) -> *const c_char {
    match error {
        0 => c"No Error",
        abi::INIT_NO_SERVER_FOR_BACKGROUND_APP => c"SteamVR is not running",
        abi::INIT_HMD_NOT_FOUND => c"No headset found",
        _ => c"Unknown error",
    }
    .as_ptr()
}

type Table<const N: usize> = [usize; N];
static COMPOSITOR: OnceLock<Table<{ abi::COMPOSITOR_FN_COUNT }>> = OnceLock::new();
static SYSTEM: OnceLock<Table<{ abi::SYSTEM_FN_COUNT }>> = OnceLock::new();

#[no_mangle]
pub unsafe extern "C" fn VR_GetGenericInterface(version: *const c_char, error: *mut i32) -> isize {
    // SAFETY: the caller passes a NUL-terminated string.
    let want = unsafe { CStr::from_ptr(version) }.to_string_lossy();
    let found = if want == format!("FnTable:{}", abi::COMPOSITOR_VERSION) {
        let t = COMPOSITOR.get_or_init(|| {
            let mut t = [0usize; abi::COMPOSITOR_FN_COUNT];
            t[abi::COMPOSITOR_GET_MIRROR_TEXTURE_D3D11] = get_mirror_texture as *const () as usize;
            t[abi::COMPOSITOR_RELEASE_MIRROR_TEXTURE_D3D11] =
                release_mirror_texture as *const () as usize;
            t
        });
        t.as_ptr() as isize
    } else if want == format!("FnTable:{}", abi::SYSTEM_VERSION) {
        let t = SYSTEM.get_or_init(|| {
            let mut t = [0usize; abi::SYSTEM_FN_COUNT];
            t[abi::SYSTEM_GET_HIDDEN_AREA_MESH] = get_hidden_area_mesh as *const () as usize;
            t[abi::SYSTEM_GET_STRING_PROPERTY] = get_string_property as *const () as usize;
            t
        });
        t.as_ptr() as isize
    } else {
        0
    };
    if !error.is_null() {
        // SAFETY: valid out-pointer or null.
        unsafe { *error = if found == 0 { 105 } else { 0 } };
    }
    found
}

// ---- IVRSystem

unsafe extern "C" fn get_hidden_area_mesh(_eye: i32, _kind: i32) -> abi::HiddenAreaMesh {
    static MESH: OnceLock<Vec<f32>> = OnceLock::new();
    let m = MESH.get_or_init(|| {
        pattern::hidden_mesh()
            .into_iter()
            .flat_map(|(x, y)| [x, y])
            .collect()
    });
    abi::HiddenAreaMesh {
        vertex_data: m.as_ptr(),
        triangle_count: (m.len() / 6) as u32,
    }
}

unsafe extern "C" fn get_string_property(
    _device: u32,
    _prop: i32,
    buffer: *mut u8,
    size: u32,
    error: *mut i32,
) -> u32 {
    let name = b"SnapEye Fake Headset\0";
    if !error.is_null() {
        // SAFETY: valid out-pointer or null.
        unsafe { *error = 0 };
    }
    if !buffer.is_null() && size as usize >= name.len() {
        // SAFETY: the buffer holds at least `name.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(name.as_ptr(), buffer, name.len()) };
    }
    name.len() as u32
}

// ---- IVRCompositor: the mirror textures

struct Updater {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

static UPDATERS: OnceLock<Mutex<HashMap<usize, Updater>>> = OnceLock::new();

fn updaters() -> &'static Mutex<HashMap<usize, Updater>> {
    UPDATERS.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe extern "C" fn get_mirror_texture(
    eye: i32,
    device: *mut c_void,
    view: *mut *mut c_void,
) -> i32 {
    const FAILED: i32 = 1;
    let Some(eye) = Eye::from_openvr_index(eye as u32) else {
        return 101; // VRCompositorError_IndexOutOfRange
    };
    if device.is_null() || view.is_null() {
        return FAILED;
    }
    // SAFETY: the caller passes an ID3D11Device (or a resource of one) it keeps alive.
    let Some(device) = (unsafe { ID3D11Device::from_raw_borrowed(&device) }) else {
        return FAILED;
    };
    let device = device.clone();
    // The updater thread and the caller share this device's immediate context.
    if let Ok(mt) = device.cast::<ID3D11Multithread>() {
        // SAFETY: plain call on a valid interface.
        let _ = unsafe { mt.SetMultithreadProtected(true) };
    }
    let srgb = std::env::var("FAKE_OPENVR_FORMAT").is_ok_and(|v| v == "srgb");
    let desc = D3D11_TEXTURE2D_DESC {
        Width: pattern::WIDTH,
        Height: pattern::HEIGHT,
        MipLevels: 1,
        ArraySize: 1,
        Format: if srgb {
            DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        } else {
            DXGI_FORMAT_R8G8B8A8_UNORM
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let first = pattern::render_rgba(eye, 0);
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: first.as_ptr().cast(),
        SysMemPitch: pattern::WIDTH * 4,
        SysMemSlicePitch: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    // SAFETY: `desc` and `init` describe a plain texture; `first` outlives the call.
    if unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut texture)) }.is_err() {
        return FAILED;
    }
    let Some(texture) = texture else {
        return FAILED;
    };
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    // SAFETY: the texture was created with a shader-resource bind.
    if unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv)) }.is_err() {
        return FAILED;
    }
    let Some(srv) = srv else {
        return FAILED;
    };

    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let (dev, tex) = (device.clone(), texture);
    let thread = std::thread::spawn(move || {
        // SAFETY: the immediate context is multithread-protected above.
        let Ok(ctx) = (unsafe { dev.GetImmediateContext() }) else {
            return;
        };
        let started = Instant::now();
        let mut last = 0u64;
        while !flag.load(Ordering::SeqCst) {
            let frame = started.elapsed().as_micros() as u64 * u64::from(pattern::FPS) / 1_000_000;
            if frame != last {
                last = frame;
                let img = pattern::render_rgba(eye, frame);
                // SAFETY: `img` is a full WIDTH x HEIGHT RGBA image matching the texture.
                unsafe {
                    ctx.UpdateSubresource(
                        &tex,
                        0,
                        None,
                        img.as_ptr().cast(),
                        pattern::WIDTH * 4,
                        0,
                    );
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let raw = srv.into_raw();
    if let Ok(mut g) = updaters().lock() {
        g.insert(
            raw as usize,
            Updater {
                stop,
                thread: Some(thread),
            },
        );
    }
    // SAFETY: `view` is a valid out-pointer.
    unsafe { *view = raw };
    abi::COMPOSITOR_NONE
}

unsafe extern "C" fn release_mirror_texture(view: *mut c_void) {
    let u = updaters()
        .lock()
        .ok()
        .and_then(|mut g| g.remove(&(view as usize)));
    if let Some(mut u) = u {
        u.stop.store(true, Ordering::SeqCst);
        if let Some(t) = u.thread.take() {
            let _ = t.join();
        }
        // SAFETY: this pointer came from `into_raw` above; this gives that one reference back.
        drop(unsafe { ID3D11ShaderResourceView::from_raw(view) });
    }
}
