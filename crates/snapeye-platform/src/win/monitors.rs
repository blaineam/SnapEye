use snapeye_core::{MonitorInfo, Rect};
use windows::core::BOOL;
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
        out.push(Found {
            info: MonitorInfo {
                index: 0, // assigned after sorting
                name: String::from_utf16_lossy(&mi.szDevice[..name_len]),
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
