//! Displays, DPI awareness and the cursor position.

use myclicker_core::model::ScreenRect;
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
    MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

/// One connected display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    /// 1-based position in the list (primary first).
    pub number: usize,
    /// Full bounds in physical pixels.
    pub bounds: ScreenRect,
    /// Work area (bounds minus the taskbar).
    pub work: ScreenRect,
    /// The primary display.
    pub primary: bool,
    /// Effective DPI (96 = 100 %).
    pub dpi: u32,
}

impl Display {
    /// Scale factor as a percentage (100, 125, 150, ...).
    pub fn scale_percent(&self) -> u32 {
        (self.dpi * 100 + 48) / 96
    }
}

/// Makes the whole process per-monitor DPI aware (v2, falling back to v1).
/// Call before creating any window. Harmless if a manifest already did it.
pub fn enable_per_monitor_dpi_awareness() {
    // SAFETY: plain FFI calls; failure means awareness was already set.
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
        }
    }
}

/// Makes the calling thread per-monitor DPI aware so coordinates and system
/// metrics are physical pixels.
pub fn make_thread_dpi_aware() {
    // SAFETY: plain FFI call.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn to_rect(r: RECT) -> ScreenRect {
    ScreenRect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

unsafe extern "system" fn collect(hmon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the &mut Vec passed by `displays` for this call only.
    let list = unsafe { &mut *(data.0 as *mut Vec<Display>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a properly sized MONITORINFOEXW.
    if unsafe { GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: valid monitor handle and out pointers.
        if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_err() {
            dx = 96;
        }
        list.push(Display {
            number: 0,
            bounds: to_rect(info.monitorInfo.rcMonitor),
            work: to_rect(info.monitorInfo.rcWork),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            dpi: dx,
        });
    }
    true.into()
}

/// Lists connected displays, primary first, then left to right.
///
/// Coordinates are physical pixels when the calling thread is per-monitor DPI
/// aware; this function makes no assumption and returns what Windows reports.
pub fn displays() -> Vec<Display> {
    let mut list: Vec<Display> = Vec::new();
    // SAFETY: the callback only runs during this call and receives `list`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|d| (!d.primary, d.bounds.left, d.bounds.top));
    for (i, d) in list.iter_mut().enumerate() {
        d.number = i + 1;
    }
    list
}

/// Bounds of every display.
pub fn display_rects() -> Vec<ScreenRect> {
    displays().into_iter().map(|d| d.bounds).collect()
}

/// The display containing a point, if any.
pub fn display_at(x: i32, y: i32) -> Option<Display> {
    displays().into_iter().find(|d| d.bounds.contains(x, y))
}

/// Current cursor position in screen coordinates.
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: valid out pointer.
    unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_at_least_one_display_with_sane_values() {
        make_thread_dpi_aware();
        let list = displays();
        assert!(!list.is_empty());
        assert_eq!(list.iter().filter(|d| d.primary).count(), 1);
        assert!(list[0].primary);
        for d in &list {
            assert!(d.bounds.width() > 0 && d.bounds.height() > 0);
            assert!(d.dpi >= 96);
            assert!(d.work.width() <= d.bounds.width());
        }
        let p = &list[0];
        let centre = display_at(p.bounds.left + 1, p.bounds.top + 1).unwrap();
        assert_eq!(centre.number, 1);
    }
}
