//! VR per-eye capture through SteamVR (OpenVR).
//!
//! `openvr_api.dll` is loaded at run time and never shipped with SnapEye. SnapEye connects
//! as a *background* application, which can read the compositor but never starts SteamVR
//! or takes the headset over. `IVRCompositor::GetMirrorTextureD3D11` gives each eye's
//! finished, lens-corrected image as a Direct3D 11 texture; a small shader pass copies the
//! visible part of it (the hidden-area border cropped away) into a BGRA texture of our own,
//! which the existing recorder encodes or the still path reads back.

use crate::openvr_abi as abi;
use snapeye_core::{
    vr::{crop_rect, insets_from_hidden_mesh, Eye, VrStatus},
    Error, Frame, PixelFormat, Rect, Result,
};
use std::{
    ffi::{c_void, CStr, CString},
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, PCSTR, PCWSTR},
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        Graphics::{
            Direct3D::{
                Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3},
                ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
                D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
            },
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
                ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
                ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
                D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER,
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_FLOAT32_MAX, D3D11_MAPPED_SUBRESOURCE,
                D3D11_MAP_READ, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC,
                D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
                D3D11_VIEWPORT,
            },
            Dxgi::Common::{
                DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
            },
        },
        System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
            LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_SYSTEM32,
            LOAD_LIBRARY_SEARCH_USER_DIRS,
        },
    },
};

/// Names the DLL can be given to this process by the user, for tests and unusual installs.
pub const DLL_ENV: &str = "SNAPEYE_OPENVR_DLL";

const GET_MIRROR_ATTEMPTS: u32 = 40;

fn be(e: windows::core::Error) -> Error {
    Error::Backend(format!("VR capture failed: {e}"))
}

// ---- finding and connecting to the runtime

pub fn friendly_init_error(code: i32, description: &str) -> String {
    match code {
        abi::INIT_NO_SERVER_FOR_BACKGROUND_APP => {
            "SteamVR isn't running. Start SteamVR with your headset connected, then try again."
                .into()
        }
        abi::INIT_HMD_NOT_FOUND | abi::INIT_HMD_NOT_FOUND_PRESENCE_FAILED => {
            "SteamVR is running but no headset is connected. Connect and switch on your headset, then try again."
                .into()
        }
        _ => format!("SteamVR couldn't be used ({description}, code {code})."),
    }
}

fn dll_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = std::env::var_os(DLL_ENV) {
        v.push(PathBuf::from(p));
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(var) {
            v.push(
                PathBuf::from(base)
                    .join("Steam")
                    .join("steamapps")
                    .join("common")
                    .join("SteamVR")
                    .join("bin")
                    .join("win64")
                    .join("openvr_api.dll"),
            );
        }
    }
    v
}

fn load_library(path: Option<&PathBuf>) -> Option<HMODULE> {
    let wide: Vec<u16> = match path {
        Some(p) => p
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .collect::<Vec<u16>>(),
        None => "openvr_api.dll".encode_utf16().collect::<Vec<u16>>(),
    }
    .into_iter()
    .chain(Some(0))
    .collect();
    // Never the current folder or PATH: only the app's own folder, System32, and folders added
    // on purpose, so a stray openvr_api.dll next to a document can't be picked up.
    let flags = if path.is_some() {
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS
    } else {
        LOAD_LIBRARY_SEARCH_APPLICATION_DIR
            | LOAD_LIBRARY_SEARCH_SYSTEM32
            | LOAD_LIBRARY_SEARCH_USER_DIRS
    };
    // SAFETY: a NUL-terminated wide path; the flags only restrict where Windows looks.
    unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, flags) }.ok()
}

/// A connection to SteamVR. One per process, shared by everything capturing.
pub struct Runtime {
    lib: HMODULE,
    shutdown: abi::ShutdownInternal,
    compositor: *const usize,
    system: *const usize,
}

// SAFETY: OpenVR's function tables are plain function pointers into the DLL, which stays
// loaded for the life of the Runtime; the API is callable from any thread.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

static SHARED: Mutex<Weak<Runtime>> = Mutex::new(Weak::new());

impl Runtime {
    /// The shared connection, made if nobody holds one yet.
    pub fn shared() -> Result<Arc<Runtime>> {
        let mut slot = SHARED
            .lock()
            .map_err(|_| Error::Backend("VR connection lock poisoned".into()))?;
        if let Some(rt) = slot.upgrade() {
            return Ok(rt);
        }
        let rt = Arc::new(Runtime::connect()?);
        *slot = Arc::downgrade(&rt);
        Ok(rt)
    }

    fn connect() -> Result<Runtime> {
        let mut lib = None;
        for c in dll_candidates() {
            if c.is_file() {
                lib = load_library(Some(&c));
                if lib.is_some() {
                    break;
                }
            }
        }
        let lib = lib.or_else(|| load_library(None)).ok_or_else(|| {
            Error::Backend(format!(
                "VR capture needs SteamVR's openvr_api.dll, and SnapEye couldn't find it. Install SteamVR from Steam, or put openvr_api.dll next to snapeye (or set {DLL_ENV} to its full path), then try again."
            ))
        })?;
        match Self::init(lib) {
            Ok(rt) => Ok(rt),
            Err(e) => {
                // SAFETY: we loaded this module just above and hold nothing from it.
                let _ = unsafe { FreeLibrary(lib) };
                Err(e)
            }
        }
    }

    fn init(lib: HMODULE) -> Result<Runtime> {
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: looking a name up in a module we loaded.
                match unsafe { GetProcAddress(lib, PCSTR(concat!($name, "\0").as_ptr())) } {
                    // SAFETY: the OpenVR C API defines this export with this signature.
                    Some(f) => unsafe {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    },
                    None => {
                        return Err(Error::Backend(format!(
                            "this openvr_api.dll doesn't look right: it has no {}",
                            $name
                        )))
                    }
                }
            }};
        }
        let init: abi::InitInternal = sym!("VR_InitInternal", abi::InitInternal);
        let shutdown: abi::ShutdownInternal = sym!("VR_ShutdownInternal", abi::ShutdownInternal);
        let iface: abi::GetGenericInterface =
            sym!("VR_GetGenericInterface", abi::GetGenericInterface);
        let describe: abi::GetInitErrorDescription = sym!(
            "VR_GetVRInitErrorAsEnglishDescription",
            abi::GetInitErrorDescription
        );
        let installed: abi::IsRuntimeInstalled =
            sym!("VR_IsRuntimeInstalled", abi::IsRuntimeInstalled);
        // SAFETY: plain calls into the OpenVR C API with valid out-pointers.
        unsafe {
            if !installed() {
                return Err(Error::Backend(
                    "SteamVR isn't installed. Install SteamVR from Steam to capture a headset."
                        .into(),
                ));
            }
            let mut err = 0i32;
            init(&mut err, abi::APP_BACKGROUND);
            if err != abi::INIT_NONE {
                let d = describe(err);
                let text = if d.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(d.cast()).to_string_lossy().into_owned()
                };
                return Err(Error::Backend(friendly_init_error(err, &text)));
            }
            let table = |version: &str| -> Option<*const usize> {
                let name = CString::new(format!("FnTable:{version}")).ok()?;
                let mut e = 0i32;
                let p = iface(name.as_ptr().cast(), &mut e);
                (e == 0 && p != 0).then_some(p as *const usize)
            };
            let (Some(compositor), system) = (
                table(abi::COMPOSITOR_VERSION),
                table(abi::SYSTEM_VERSION).unwrap_or(std::ptr::null()),
            ) else {
                shutdown();
                return Err(Error::Backend(
                    "this SteamVR is too old for SnapEye. Update SteamVR in Steam and try again."
                        .into(),
                ));
            };
            Ok(Runtime {
                lib,
                shutdown,
                compositor,
                system,
            })
        }
    }

    fn compositor_fn<T: Copy>(&self, index: usize) -> T {
        // SAFETY: `compositor` points at a function table of COMPOSITOR_FN_COUNT pointers
        // (checked against the vendored header by tests), and T is a pointer-sized fn type.
        unsafe { std::mem::transmute_copy::<usize, T>(&*self.compositor.add(index)) }
    }

    fn system_fn<T: Copy>(&self, index: usize) -> Option<T> {
        if self.system.is_null() {
            return None;
        }
        // SAFETY: as for `compositor_fn`.
        let p = unsafe { *self.system.add(index) };
        (p != 0).then(|| unsafe { std::mem::transmute_copy::<usize, T>(&p) })
    }

    pub fn headset_name(&self) -> String {
        let Some(f) = self.system_fn::<abi::GetStringProperty>(abi::SYSTEM_GET_STRING_PROPERTY)
        else {
            return "VR headset".into();
        };
        let mut buf = [0u8; 256];
        let mut err = 0i32;
        // SAFETY: the buffer is valid for its stated size.
        let n = unsafe {
            f(
                abi::DEVICE_HMD,
                abi::PROP_MODEL_NUMBER,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut err,
            )
        };
        if err != 0 || n <= 1 || n as usize > buf.len() {
            return "VR headset".into();
        }
        String::from_utf8_lossy(&buf[..n as usize - 1]).into_owned()
    }

    /// The headset's hidden-area mesh as vertices in 0..1 image coordinates, if it has one.
    fn hidden_mesh(&self, eye: Eye) -> Vec<(f32, f32)> {
        let Some(f) = self.system_fn::<abi::GetHiddenAreaMeshFn>(abi::SYSTEM_GET_HIDDEN_AREA_MESH)
        else {
            return Vec::new();
        };
        // SAFETY: OpenVR returns a pointer to `triangle_count * 3` vertices of two floats that
        // stay valid while the runtime is up.
        unsafe {
            let m = f(eye.openvr_index() as i32, abi::HIDDEN_AREA_STANDARD);
            if m.vertex_data.is_null() || m.triangle_count == 0 || m.triangle_count > 10_000 {
                return Vec::new();
            }
            std::slice::from_raw_parts(m.vertex_data, m.triangle_count as usize * 6)
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| (p[0], p[1]))
                .collect()
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: ends the connection made in `init`, then lets go of the DLL.
        unsafe {
            (self.shutdown)();
            let _ = FreeLibrary(self.lib);
        }
    }
}

/// Can SteamVR be captured right now? Cheap enough for the tray to ask every few seconds.
pub fn status() -> VrStatus {
    match Runtime::shared() {
        Ok(rt) => VrStatus::Ready {
            headset: rt.headset_name(),
        },
        Err(e) => VrStatus::Unavailable(e.to_string()),
    }
}

// ---- Direct3D plumbing

pub fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let (mut device, mut context) = (None, None);
        // SAFETY: out-parameters are valid for the call.
        let made = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        };
        if made.is_ok() {
            if let (Some(d), Some(c)) = (device, context) {
                // SAFETY: valid interface on a device we just made.
                unsafe {
                    if let Ok(mt) = d.cast::<ID3D11Multithread>() {
                        let _ = mt.SetMultithreadProtected(true);
                    }
                }
                return Ok((d, c));
            }
        }
    }
    Err(Error::Backend("no Direct3D 11 device is available".into()))
}

const SHADER: &str = r#"
Texture2D src : register(t0);
SamplerState pt : register(s0);
struct VO { float4 p : SV_Position; float2 uv : TEXCOORD0; };
VO vs(uint id : SV_VertexID) {
    VO o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.p = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
float4 ps(VO i) : SV_Target {
    float4 c = src.Sample(pt, i.uv);
#ifdef REENCODE_SRGB
    // The source view hands back linear light; the video wants the sRGB-encoded numbers.
    float3 lo = c.rgb * 12.92;
    float3 hi = 1.055 * pow(max(c.rgb, 0.0), 1.0 / 2.4) - 0.055;
    c.rgb = lerp(hi, lo, step(c.rgb, 0.0031308));
#endif
    return float4(c.rgb, 1.0);
}
"#;

fn compile(entry: &str, target: &str, define_srgb: bool) -> Result<ID3DBlob> {
    let (entry, target) = (CString::new(entry).unwrap(), CString::new(target).unwrap());
    let define_name = c"REENCODE_SRGB";
    let define_value = c"1";
    let defines = [
        windows::Win32::Graphics::Direct3D::D3D_SHADER_MACRO {
            Name: PCSTR(define_name.as_ptr().cast()),
            Definition: PCSTR(define_value.as_ptr().cast()),
        },
        windows::Win32::Graphics::Direct3D::D3D_SHADER_MACRO::default(),
    ];
    let (mut blob, mut errors): (Option<ID3DBlob>, Option<ID3DBlob>) = (None, None);
    // SAFETY: the source and names outlive the call; out-parameters are valid.
    let r = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            define_srgb.then_some(defines.as_ptr()),
            None,
            PCSTR(entry.as_ptr().cast()),
            PCSTR(target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut errors),
        )
    };
    if let Err(e) = r {
        let detail = errors
            .map(|b| {
                // SAFETY: the error blob holds a text buffer of the stated size.
                unsafe {
                    String::from_utf8_lossy(std::slice::from_raw_parts(
                        b.GetBufferPointer().cast::<u8>(),
                        b.GetBufferSize(),
                    ))
                    .into_owned()
                }
            })
            .unwrap_or_default();
        return Err(Error::Backend(format!(
            "VR capture: the colour-copy shader didn't compile: {e} {detail}"
        )));
    }
    blob.ok_or_else(|| Error::Backend("the shader compiler returned nothing".into()))
}

fn blob_bytes(b: &ID3DBlob) -> &[u8] {
    // SAFETY: a blob owns a buffer of exactly this size for as long as it lives.
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()) }
}

/// A render target to draw an eye into: a BGRA texture and its view.
pub struct Target {
    view: ID3D11RenderTargetView,
}

/// One eye's mirror texture, ready to copy from.
pub struct Feed {
    rt: Arc<Runtime>,
    raw_view: *mut c_void,
    srv: ID3D11ShaderResourceView,
    /// Size of the whole mirror texture.
    pub source: (u32, u32),
    /// The part of it worth keeping (hidden-area border removed), in pixels.
    pub crop: Rect,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    device: ID3D11Device,
}

// SAFETY: the raw view pointer is only used to hand back to the runtime on drop, and the D3D11
// interfaces belong to a multithread-protected device.
unsafe impl Send for Feed {}

impl Feed {
    pub fn open(device: &ID3D11Device, eye: Eye) -> Result<Feed> {
        let rt = Runtime::shared()?;
        let get: abi::GetMirrorTextureD3D11 =
            rt.compositor_fn(abi::COMPOSITOR_GET_MIRROR_TEXTURE_D3D11);
        let mut raw: *mut c_void = std::ptr::null_mut();
        let mut code = -1;
        // The compositor may need a moment after SteamVR starts before it has a frame to share.
        for _ in 0..GET_MIRROR_ATTEMPTS {
            // SAFETY: `device` is a live ID3D11Device; `raw` is a valid out-pointer.
            code = unsafe { get(eye.openvr_index() as i32, device.as_raw(), &mut raw) };
            if code == abi::COMPOSITOR_NONE && !raw.is_null() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if code != abi::COMPOSITOR_NONE || raw.is_null() {
            return Err(Error::Backend(format!(
                "SteamVR didn't hand over the {eye} eye's picture (compositor error {code}). Is a VR app or SteamVR Home showing in the headset?"
            )));
        }
        let release: abi::ReleaseMirrorTextureD3D11 =
            rt.compositor_fn(abi::COMPOSITOR_RELEASE_MIRROR_TEXTURE_D3D11);
        let built = (|| -> Result<_> {
            // SAFETY: `raw` is the ID3D11ShaderResourceView the runtime just returned; it stays
            // owned by the runtime (released with ReleaseMirrorTextureD3D11), so only borrow it.
            let srv = unsafe { ID3D11ShaderResourceView::from_raw_borrowed(&raw) }
                .ok_or_else(|| Error::Backend("SteamVR returned no picture".into()))?
                .clone();
            // SAFETY: a plain query on a valid view.
            let res = unsafe { srv.GetResource() }.map_err(be)?;
            let tex: ID3D11Texture2D = res.cast().map_err(be)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            // SAFETY: valid out-parameter.
            unsafe { tex.GetDesc(&mut desc) };
            let source = (desc.Width, desc.Height);
            let insets = insets_from_hidden_mesh(&rt.hidden_mesh(eye));
            let crop = crop_rect(source.0, source.1, insets);
            let srgb_source = desc.Format == DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
                || desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;
            let vs_blob = compile("vs", "vs_4_0", false)?;
            let ps_blob = compile("ps", "ps_4_0", srgb_source)?;
            let (mut vs, mut ps, mut sampler) = (None, None, None);
            // SAFETY: the blobs hold compiled shaders; out-parameters are valid.
            unsafe {
                device
                    .CreateVertexShader(blob_bytes(&vs_blob), None, Some(&mut vs))
                    .map_err(be)?;
                device
                    .CreatePixelShader(blob_bytes(&ps_blob), None, Some(&mut ps))
                    .map_err(be)?;
                let sd = D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxLOD: D3D11_FLOAT32_MAX,
                    ..Default::default()
                };
                device
                    .CreateSamplerState(&sd, Some(&mut sampler))
                    .map_err(be)?;
            }
            let none = || Error::Backend("could not create the VR copy shader".into());
            Ok((
                srv,
                source,
                crop,
                vs.ok_or_else(none)?,
                ps.ok_or_else(none)?,
                sampler.ok_or_else(none)?,
            ))
        })();
        match built {
            Ok((srv, source, crop, vs, ps, sampler)) => Ok(Feed {
                rt,
                raw_view: raw,
                srv,
                source,
                crop,
                vs,
                ps,
                sampler,
                device: device.clone(),
            }),
            Err(e) => {
                // SAFETY: gives the view back to the runtime that made it.
                unsafe { release(raw) };
                Err(e)
            }
        }
    }

    /// A render target over `texture`, which must be at least as large as the crop and BGRA.
    pub fn target(&self, texture: &ID3D11Texture2D) -> Result<Target> {
        let mut view = None;
        // SAFETY: the texture was created with a render-target bind.
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))
        }
        .map_err(be)?;
        Ok(Target {
            view: view.ok_or_else(|| Error::Backend("no render target".into()))?,
        })
    }

    /// Copy the eye's current visible picture into `target`, from its top-left corner.
    pub fn render(&self, ctx: &ID3D11DeviceContext, target: &Target) {
        let viewport = D3D11_VIEWPORT {
            TopLeftX: -(self.crop.x as f32),
            TopLeftY: -(self.crop.y as f32),
            Width: self.source.0 as f32,
            Height: self.source.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        // SAFETY: every object belongs to this feed's device; the draw covers the viewport.
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(target.view.clone())]), None);
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetShaderResources(0, Some(&[Some(self.srv.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        let release: abi::ReleaseMirrorTextureD3D11 = self
            .rt
            .compositor_fn(abi::COMPOSITOR_RELEASE_MIRROR_TEXTURE_D3D11);
        // SAFETY: returns the view obtained in `open` to the runtime that made it.
        unsafe { release(self.raw_view) };
    }
}

fn bgra_target_texture(device: &ID3D11Device, w: u32, h: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        ..Default::default()
    };
    let mut t = None;
    // SAFETY: `desc` describes a plain GPU texture.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t)) }.map_err(be)?;
    t.ok_or_else(|| Error::Backend("could not create a texture".into()))
}

/// What a recording needs to know before it starts.
pub struct Probe {
    pub source: (u32, u32),
    pub crop: Rect,
}

pub fn probe(eye: Eye) -> Result<Probe> {
    let (device, _ctx) = create_device()?;
    let feed = Feed::open(&device, eye)?;
    Ok(Probe {
        source: feed.source,
        crop: feed.crop,
    })
}

fn is_black(data: &[u8]) -> bool {
    data.as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
}

/// A still of one eye. Waits briefly for a picture that isn't all black, since SteamVR can
/// take a moment to put the first frame in the mirror.
pub fn capture_still(eye: Eye) -> Result<Frame> {
    let started = Instant::now();
    let (device, ctx) = create_device()?;
    let feed = Feed::open(&device, eye)?;
    let (w, h) = (feed.crop.width, feed.crop.height);
    let dest = bgra_target_texture(&device, w, h)?;
    let target = feed.target(&dest)?;

    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut staging = None;
    // SAFETY: a CPU-readable staging copy of the same size and format.
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging)) }.map_err(be)?;
    let staging: ID3D11Texture2D =
        staging.ok_or_else(|| Error::Backend("could not create a staging texture".into()))?;

    let mut frame;
    loop {
        feed.render(&ctx, &target);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: copy then map the staging texture; rows are read within RowPitch * height.
        let data = unsafe {
            ctx.CopyResource(&staging, &dest);
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(be)?;
            let row = w as usize * 4;
            let base = mapped.pData as *const u8;
            let mut data = Vec::with_capacity(row * h as usize);
            for y in 0..h as usize {
                data.extend_from_slice(std::slice::from_raw_parts(
                    base.add(y * mapped.RowPitch as usize),
                    row,
                ));
            }
            ctx.Unmap(&staging, 0);
            data
        };
        let black = is_black(&data);
        frame = Some(data);
        if !black || started.elapsed() > Duration::from_millis(1500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut data = frame.unwrap_or_default();
    for px in data.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    Ok(Frame {
        width: w,
        height: h,
        format: PixelFormat::Bgra8,
        stride: w as usize * 4,
        data,
        pts_us: started.elapsed().as_micros() as u64,
    })
}
