use snapeye_core::{MonitorInfo, Rect};
use windows::core::BOOL;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

const MONITORINFOF_PRIMARY: u32 = 1;

struct Found {
    info: MonitorInfo,
    handle: isize,
}

// DISPLAYCONFIG_DEVICE_INFO_TYPE values for the HDR queries (not all are named in the bindings).
const GET_ADVANCED_COLOR_INFO: i32 = 9;
const GET_SDR_WHITE_LEVEL: i32 = 11;

#[repr(C)]
struct AdvancedColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// bit 0: supported, bit 1: enabled
    value: u32,
    encoding: u32,
    bits_per_channel: u32,
}

#[repr(C)]
struct SdrWhiteLevel {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    /// 1000 means 80 nits.
    level: u32,
}

/// Whether "Use HDR" is on for the display with this GDI name, and its SDR
/// white brightness in nits.
fn hdr_state(gdi_name: &str) -> (bool, u32) {
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: standard two-step DisplayConfig query; buffers are sized by the first call.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).is_err() {
            return (false, 80);
        }
        let mut path_buf = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode_buf = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_buf.as_mut_ptr(),
            &mut modes,
            mode_buf.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return (false, 80);
        }
        for path in &path_buf[..paths as usize] {
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header.r#type =
                windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            name.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            name.header.adapterId = path.sourceInfo.adapterId;
            name.header.id = path.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut name.header) != 0 {
                continue;
            }
            let len = name
                .viewGdiDeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(0);
            if String::from_utf16_lossy(&name.viewGdiDeviceName[..len]) != gdi_name {
                continue;
            }
            // The monitor itself is the path's target.
            let header = |kind: i32, size: usize| DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
                size: size as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            };
            let mut color = AdvancedColorInfo {
                header: header(
                    GET_ADVANCED_COLOR_INFO,
                    std::mem::size_of::<AdvancedColorInfo>(),
                ),
                value: 0,
                encoding: 0,
                bits_per_channel: 0,
            };
            let hdr = DisplayConfigGetDeviceInfo(&mut color.header) == 0 && color.value & 0b10 != 0;
            if !hdr {
                return (false, 80);
            }
            let mut white = SdrWhiteLevel {
                header: header(GET_SDR_WHITE_LEVEL, std::mem::size_of::<SdrWhiteLevel>()),
                level: 1000,
            };
            let nits = if DisplayConfigGetDeviceInfo(&mut white.header) == 0 && white.level > 0 {
                white.level * 80 / 1000
            } else {
                80
            };
            return (true, nits);
        }
    }
    (false, 80)
}

/// 100 for 96 dpi, 150 for 144 dpi and so on; 100 if Windows won't say.
fn scale_percent(monitor: HMONITOR) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    // SAFETY: out-parameters are valid for the call.
    match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => ((x * 100 + 48) / 96 + 2) / 5 * 5, // nearest 5%
        _ => 100,
    }
}

unsafe extern "system" fn collect(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<Found>` passed by `enumerate` below and
    // is only used for the duration of that call.
    let out = unsafe { &mut *(data.0 as *mut Vec<Found>) };
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `mi` is a valid MONITORINFOEXW with cbSize set.
    if unsafe { GetMonitorInfoW(monitor, &mut mi as *mut _ as *mut MONITORINFO) }.as_bool() {
        let r = mi.monitorInfo.rcMonitor;
        let name_len = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&mi.szDevice[..name_len]);
        let (hdr, sdr_white_nits) = hdr_state(&name);
        out.push(Found {
            info: MonitorInfo {
                index: 0, // assigned after sorting
                name,
                hdr,
                sdr_white_nits,
                rect: Rect::new(
                    r.left,
                    r.top,
                    (r.right - r.left) as u32,
                    (r.bottom - r.top) as u32,
                ),
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                scale_percent: scale_percent(monitor),
            },
            handle: monitor.0 as isize,
        });
    }
    true.into()
}

fn enumerate() -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    // SAFETY: the callback only touches `found` while this call runs.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut found as *mut _ as isize),
        );
    }
    // Left to right, then top to bottom, so "display 1" is predictable.
    found.sort_by_key(|f| (f.info.rect.x, f.info.rect.y));
    for (i, f) in found.iter_mut().enumerate() {
        f.info.index = i as u32;
    }
    found
}

pub fn list() -> Vec<MonitorInfo> {
    enumerate().into_iter().map(|f| f.info).collect()
}

pub fn handle_for(index: u32) -> Option<isize> {
    enumerate()
        .into_iter()
        .find(|f| f.info.index == index)
        .map(|f| f.handle)
}
