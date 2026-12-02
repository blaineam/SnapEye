//! One-shot capture through Windows.Graphics.Capture.
//!
//! A `Session` owns a Direct3D device. Each `grab_*` call starts a capture
//! session on an item (monitor or window), waits for the first frame, copies
//! it into a CPU-readable staging texture, and tears the session down. Video
//! will keep the session open and hand textures to the encoder instead.

use snapeye_core::{Error, Frame, PixelFormat, Result};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface},
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::{
                D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
                D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
                D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
            },
            Dxgi::IDXGIDevice,
            Gdi::HMONITOR,
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            RoInitialize, RO_INIT_MULTITHREADED,
        },
        UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
    },
};

const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(3);

pub fn make_dpi_aware() {
    // SAFETY: no pointers involved.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn backend(e: windows::core::Error) -> Error {
    Error::Backend(format!("Windows capture failed: {e}"))
}

pub struct Session {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt_device: IDirect3DDevice,
    started: Instant,
}

impl Session {
    pub fn new() -> Result<Self> {
        // SAFETY: standard COM/WinRT initialisation; S_FALSE ("already
        // initialised on this thread") and a different apartment are fine.
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        if !windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().map_err(backend)? {
            return Err(Error::Unsupported(
                "Windows.Graphics.Capture needs Windows 10 version 1903 or newer",
            ));
        }
        let (device, context) = create_device()?;
        let dxgi: IDXGIDevice = device.cast().map_err(backend)?;
        // SAFETY: `dxgi` is a valid DXGI device.
        let inspectable =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.map_err(backend)?;
        let winrt_device: IDirect3DDevice = inspectable.cast().map_err(backend)?;
        Ok(Session {
            device,
            context,
            winrt_device,
            started: Instant::now(),
        })
    }

    /// `hdr_white` is the display's SDR white level in nits when it is in HDR mode;
    /// the frame is then captured in 16-bit float and tone-mapped to SDR.
    pub fn grab_monitor(&self, handle: isize, hdr_white: Option<u32>) -> Result<Frame> {
        let interop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(backend)?;
        // SAFETY: `handle` came from EnumDisplayMonitors in this process.
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForMonitor(HMONITOR(handle as *mut _)) }.map_err(backend)?;
        self.grab(&item, hdr_white)
    }

    pub fn grab_window(&self, id: u64, hdr_white: Option<u32>) -> Result<Frame> {
        let interop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(backend)?;
        // SAFETY: an invalid handle makes this return an error, not crash.
        let item: GraphicsCaptureItem =
            unsafe { interop.CreateForWindow(HWND(id as usize as *mut _)) }.map_err(|_| {
                Error::Backend("that window can't be captured (closed or minimised?)".into())
            })?;
        self.grab(&item, hdr_white)
    }

    fn grab(&self, item: &GraphicsCaptureItem, hdr_white: Option<u32>) -> Result<Frame> {
        let size = item.Size().map_err(backend)?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &self.winrt_device,
            if hdr_white.is_some() {
                DirectXPixelFormat::R16G16B16A16Float
            } else {
                DirectXPixelFormat::B8G8R8A8UIntNormalized
            },
            2,
            size,
        )
        .map_err(backend)?;
        let (tx, rx) = mpsc::channel::<()>();
        let token = pool
            .FrameArrived(&TypedEventHandler::new(move |_, _| {
                let _ = tx.send(());
                Ok(())
            }))
            .map_err(backend)?;
        let capture = pool.CreateCaptureSession(item).map_err(backend)?;
        // Stills shouldn't flash a border or hide the cursor. Both are only
        // available on newer Windows, so failures are expected and ignored.
        let _ = capture.SetIsBorderRequired(false);
        // A screenshot shouldn't include the pointer (Apple's doesn't either).
        let _ = capture.SetIsCursorCaptureEnabled(false);
        capture.StartCapture().map_err(backend)?;

        let outcome = rx
            .recv_timeout(FIRST_FRAME_TIMEOUT)
            .map_err(|_| {
                Error::Backend("Windows delivered no frame (is the screen locked?)".into())
            })
            .and_then(|_| self.read_frame(&pool, hdr_white));

        let _ = pool.RemoveFrameArrived(token);
        let _ = capture.Close();
        let _ = pool.Close();
        outcome
    }

    fn read_frame(
        &self,
        pool: &Direct3D11CaptureFramePool,
        hdr_white: Option<u32>,
    ) -> Result<Frame> {
        let frame = pool.TryGetNextFrame().map_err(backend)?;
        let content = frame.ContentSize().map_err(backend)?;
        let surface = frame.Surface().map_err(backend)?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(backend)?;
        // SAFETY: the surface is a D3D11 texture; GetInterface returns it.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(backend)?;

        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `desc` is a valid out-parameter.
        unsafe { texture.GetDesc(&mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;

        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: `desc` describes a staging copy of `texture`.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut staging)) }.map_err(backend)?;
        let staging =
            staging.ok_or_else(|| Error::Backend("could not create a staging texture".into()))?;
        // SAFETY: both textures have the same size and format.
        unsafe { self.context.CopyResource(&staging, &texture) };

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: staging texture was created CPU-readable.
        unsafe {
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(backend)?;

        let width = (content.Width.max(0) as u32).min(desc.Width);
        let height = (content.Height.max(0) as u32).min(desc.Height);
        let (row, data) = if let Some(white) = hdr_white {
            // 16-bit float scRGB, 8 bytes a pixel, tone-mapped down to ordinary BGRA.
            let pitch = mapped.RowPitch as usize;
            let len = pitch * (height as usize).saturating_sub(1) + width as usize * 8;
            // SAFETY: Map succeeded, so pData points at RowPitch * Height bytes
            // that stay valid until Unmap below.
            let converted = unsafe {
                let src = std::slice::from_raw_parts(mapped.pData as *const u8, len);
                snapeye_core::hdr::scrgb_to_bgra8(
                    src,
                    width as usize,
                    height as usize,
                    pitch,
                    white as f32,
                )
            };
            // SAFETY: matches the Map above.
            unsafe { self.context.Unmap(&staging, 0) };
            (width as usize * 4, converted)
        } else {
            let row = width as usize * 4;
            let mut data = Vec::with_capacity(row * height as usize);
            // SAFETY: Map succeeded, so pData points at RowPitch * Height bytes
            // that stay valid until Unmap below.
            unsafe {
                let base = mapped.pData as *const u8;
                for y in 0..height as usize {
                    let line =
                        std::slice::from_raw_parts(base.add(y * mapped.RowPitch as usize), row);
                    data.extend_from_slice(line);
                }
                self.context.Unmap(&staging, 0);
            }
            (row, data)
        };
        let mut data = data;
        if data.is_empty() {
            return Err(Error::Backend("captured an empty frame".into()));
        }
        // Windows leaves alpha undefined for screen content; make it opaque
        // so PNGs and the clipboard don't come out transparent.
        for px in data.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok(Frame {
            width,
            height,
            format: PixelFormat::Bgra8,
            stride: row,
            data,
            pts_us: self.started.elapsed().as_micros() as u64,
        })
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    // Prefer the GPU; fall back to the software rasteriser (virtual machines
    // and CI runners have no GPU but can still capture).
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let mut context = None;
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
                return Ok((d, c));
            }
        }
    }
    Err(Error::Backend("no Direct3D 11 device is available".into()))
}
