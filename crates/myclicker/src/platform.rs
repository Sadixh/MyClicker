//! Small wrappers over Windows services: folders, registry, theme settings,
//! clipboard, file dialogs, icons and the window frame.
//!
//! Registry use is limited to reading the theme and high-contrast settings
//! and, only when the user turns it on, one value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.

use crate::theme::{Color, SystemColors};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_SUCCESS, GlobalFree, HANDLE, HGLOBAL, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetMonitorInfoW, GetSysColor, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_RoamingAppData, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, GetCaretBlinkTime, HICON, LR_DEFAULTCOLOR, SPI_GETCLIENTAREAANIMATION,
    SPI_GETHIGHCONTRAST, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

pub const APP_NAME: &str = "MyClicker";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// A file with this name next to the executable switches on portable mode.
pub const PORTABLE_MARKER: &str = "myclicker.portable";

pub fn exe_path() -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: buffer is valid for its length.
        let n = unsafe { GetModuleFileNameW(None, &mut buf) } as usize;
        if n == 0 {
            return None;
        }
        if n < buf.len() {
            return Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
        }
        if buf.len() >= 32 * 1024 {
            return None;
        }
        buf.resize(buf.len() * 2, 0);
    }
}

/// Where settings live, and whether this is a portable install.
pub struct Paths {
    pub dir: PathBuf,
    pub file: PathBuf,
    pub portable: bool,
}

pub fn paths(override_dir: Option<PathBuf>) -> Option<Paths> {
    if let Some(dir) = override_dir {
        return Some(Paths { file: dir.join("settings.json"), dir, portable: false });
    }
    if let Some(exe_dir) = exe_path().and_then(|p| p.parent().map(Path::to_path_buf))
        && exe_dir.join(PORTABLE_MARKER).exists()
    {
        return Some(Paths { file: exe_dir.join("settings.json"), dir: exe_dir, portable: true });
    }
    // SAFETY: the returned string is freed with CoTaskMemFree.
    let base = unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s?
    };
    let dir = PathBuf::from(base).join(APP_NAME);
    Some(Paths { file: dir.join("settings.json"), dir, portable: false })
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let mut size = 0u32;
    let (k, v) = (HSTRING::from(key), HSTRING::from(value));
    // SAFETY: size query with null buffer.
    let r = unsafe { RegGetValueW(root, &k, &v, RRF_RT_REG_SZ, None, None, Some(&mut size)) };
    if r != ERROR_SUCCESS || size == 0 || size > 64 * 1024 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: buffer of `size` bytes.
    let r = unsafe { RegGetValueW(root, &k, &v, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

fn reg_dword(root: HKEY, key: &str, value: &str) -> Option<u32> {
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: 4-byte buffer for a DWORD.
    let r = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(value),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (r == ERROR_SUCCESS).then_some(data)
}

fn autostart_command() -> Option<String> {
    exe_path().map(|p| format!("\"{}\" --tray", p.display()))
}

/// True if the Run entry exists and points at this executable.
pub fn autostart_enabled() -> bool {
    match (reg_string(HKEY_CURRENT_USER, RUN_KEY, APP_NAME), autostart_command()) {
        (Some(v), Some(cmd)) => v.eq_ignore_ascii_case(&cmd),
        _ => false,
    }
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let key = HSTRING::from(RUN_KEY);
    let name = HSTRING::from(APP_NAME);
    if on {
        let cmd = autostart_command().ok_or("Could not find MyClicker.exe")?;
        let data: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: data is a NUL-terminated UTF-16 string of the stated size.
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_SZ.0,
                Some(data.as_ptr().cast()),
                (data.len() * 2) as u32,
            )
        };
        if r != ERROR_SUCCESS {
            return Err(format!("Windows refused the change (error {})", r.0));
        }
    } else {
        // SAFETY: deleting one value from our own Run entry.
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
        if r != ERROR_SUCCESS && r.0 != 2 {
            return Err(format!("Windows refused the change (error {})", r.0));
        }
    }
    Ok(())
}

/// Windows "app mode" is dark.
pub fn system_prefers_dark() -> bool {
    reg_dword(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme")
        == Some(0)
}

/// High-contrast colors, if high contrast is on.
pub fn high_contrast() -> Option<SystemColors> {
    let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: struct with its size set.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    if !hc.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    // SAFETY: GetSysColor has no preconditions.
    let c = |i| Color::from_colorref(unsafe { GetSysColor(i) });
    Some(SystemColors {
        window: c(COLOR_WINDOW),
        window_text: c(COLOR_WINDOWTEXT),
        highlight: c(COLOR_HIGHLIGHT),
        highlight_text: c(COLOR_HIGHLIGHTTEXT),
        gray_text: c(COLOR_GRAYTEXT),
        hotlight: c(COLOR_HOTLIGHT),
    })
}

/// "Show animations in Windows" is off.
pub fn reduced_motion() -> bool {
    let mut on = BOOL(1);
    // SAFETY: BOOL out-parameter.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut on as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && !on.as_bool()
}

/// Caret blink interval, or None if blinking is off.
pub fn caret_blink_ms() -> Option<u32> {
    // SAFETY: no preconditions.
    let t = unsafe { GetCaretBlinkTime() };
    (t != 0 && t != u32::MAX).then_some(t)
}

pub fn clipboard_get(hwnd: HWND) -> Option<String> {
    // SAFETY: standard clipboard protocol; the handle is only read while locked.
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let result = (|| {
            let h = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            // Another program supplied this block: never read past its end,
            // even if the text isn't terminated.
            let units = (GlobalSize(g) / 2).min(4096);
            let mut len = 0usize;
            while len < units && *p.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        result
    }
}

pub fn clipboard_set(hwnd: HWND, text: &str) -> bool {
    let data: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: standard clipboard protocol; ownership of the memory passes to
    // the clipboard on success.
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard().ok()?;
            let g = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2).ok()?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                let _ = GlobalFree(Some(g));
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
            let _ = GlobalUnlock(g);
            if SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(g.0))).is_err() {
                // The clipboard didn't take ownership; free it ourselves.
                let _ = GlobalFree(Some(g));
                return None;
            }
            Some(())
        })()
        .is_some();
        let _ = CloseClipboard();
        ok
    }
}

/// Dark title bar and a caption color that matches the window background.
pub fn style_frame(hwnd: HWND, dark: bool, caption: Color, text: Color) {
    let dark = BOOL::from(dark);
    let caption = caption.to_colorref();
    let text = text.to_colorref();
    // SAFETY: attribute sizes match; older Windows versions ignore unknown attributes.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), (&dark as *const BOOL).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(35), (&caption as *const u32).cast(), 4);
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(36), (&text as *const u32).cast(), 4);
    }
}

/// Creates an icon of `size` pixels from an .ico file's bytes (PNG entries).
pub fn icon_from_ico(ico: &[u8], size: u32) -> Option<HICON> {
    if ico.len() < 6 || ico[0..4] != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let e = 6 + i * 16;
        let entry = ico.get(e..e + 16)?;
        let dim = if entry[0] == 0 { 256 } else { u32::from(entry[0]) };
        let len = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let data = ico.get(off..off.checked_add(len)?)?;
        // Prefer the smallest image at least as large as wanted, else the largest.
        let better = match best {
            None => true,
            Some((d, _)) => (dim >= size && (d < size || dim < d)) || (d < size && dim > d),
        };
        if better {
            best = Some((dim, data));
        }
    }
    let (_, data) = best?;
    // SAFETY: data is a complete PNG image; Windows copies it.
    unsafe { CreateIconFromResourceEx(data, true, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR).ok() }
}

/// Work area of the monitor nearest to `hwnd` (physical pixels).
pub fn work_area(hwnd: HWND) -> RECT {
    // SAFETY: struct with size set; monitor handle from Windows.
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        mi.rcWork
    }
}

/// Work area of the primary monitor, and whether a point is on any monitor.
pub fn primary_work_area() -> RECT {
    // SAFETY: as above.
    unsafe {
        let m = MonitorFromPoint(windows::Win32::Foundation::POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut mi);
        mi.rcWork
    }
}

pub fn point_on_screen(x: i32, y: i32) -> bool {
    // SAFETY: no preconditions.
    !unsafe { MonitorFromPoint(windows::Win32::Foundation::POINT { x, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
}

pub fn open_folder(path: &Path) {
    let p = HSTRING::from(path.as_os_str());
    // SAFETY: opens a local folder in Explorer.
    unsafe {
        ShellExecuteW(None, w!("open"), &p, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn filters() -> [COMDLG_FILTERSPEC; 2] {
    [
        COMDLG_FILTERSPEC { pszName: w!("MyClicker profiles (*.json)"), pszSpec: w!("*.json") },
        COMDLG_FILTERSPEC { pszName: w!("All files (*.*)"), pszSpec: w!("*.*") },
    ]
}

/// Shows an Open dialog. Returns None if cancelled.
pub fn open_file_dialog(owner: HWND) -> Option<PathBuf> {
    // SAFETY: COM is initialized on this thread (see main); standard dialog use.
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let f = filters();
        d.SetFileTypes(&f).ok()?;
        d.SetTitle(w!("Import profiles")).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST).ok()?;
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Shows a Save dialog. Returns None if cancelled.
pub fn save_file_dialog(owner: HWND, suggested: &str) -> Option<PathBuf> {
    // SAFETY: as above.
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let f = filters();
        d.SetFileTypes(&f).ok()?;
        d.SetTitle(w!("Export profiles")).ok()?;
        d.SetDefaultExtension(w!("json")).ok()?;
        d.SetFileName(&HSTRING::from(suggested)).ok()?;
        let opts = d.GetOptions().ok()?;
        d.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST).ok()?;
        d.Show(Some(owner)).ok()?;
        let item = d.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// "Windows 11 Pro 24H2 (build 26100.1234)" style description for diagnostics.
pub fn os_description() -> String {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let product = reg_string(HKEY_LOCAL_MACHINE, key, "ProductName").unwrap_or_else(|| "Windows".into());
    let display = reg_string(HKEY_LOCAL_MACHINE, key, "DisplayVersion").unwrap_or_default();
    let build = reg_string(HKEY_LOCAL_MACHINE, key, "CurrentBuild").unwrap_or_default();
    let ubr = reg_dword(HKEY_LOCAL_MACHINE, key, "UBR").map(|u| format!(".{u}")).unwrap_or_default();
    // ProductName still says "Windows 10" on Windows 11; the build number tells them apart.
    let product = match build.parse::<u32>() {
        Ok(b) if b >= 22000 => product.replace("Windows 10", "Windows 11"),
        _ => product,
    };
    format!("{product} {display} (build {build}{ubr})").replace("  ", " ")
}

/// `path` with the user's profile folders written as `%APPDATA%` or
/// `%USERPROFILE%`, so diagnostics pasted into a public issue do not reveal
/// the Windows user name.
pub fn display_path(path: &str) -> String {
    let vars: Vec<(&str, String)> = ["APPDATA", "USERPROFILE"]
        .iter()
        .filter_map(|v| std::env::var(v).ok().filter(|p| !p.is_empty()).map(|p| (*v, p)))
        .collect();
    shorten_path(path, &vars)
}

/// Replaces the first matching prefix (case-insensitive, whole folder names
/// only) with `%NAME%`.
fn shorten_path(path: &str, vars: &[(&str, String)]) -> String {
    for (name, prefix) in vars {
        let prefix = prefix.trim_end_matches('\\');
        let Some(head) = path.get(..prefix.len()) else { continue };
        let rest = &path[prefix.len()..];
        if head.eq_ignore_ascii_case(prefix) && (rest.is_empty() || rest.starts_with('\\')) {
            return format!("%{name}%{rest}");
        }
    }
    path.to_string()
}

#[cfg(test)]
mod tests {
    use super::shorten_path;

    #[test]
    fn profile_folders_are_hidden_in_diagnostics() {
        let vars = [("APPDATA", r"C:\Users\Ada\AppData\Roaming".to_string()), ("USERPROFILE", r"C:\Users\Ada".into())];
        assert_eq!(
            shorten_path(r"C:\Users\Ada\AppData\Roaming\MyClicker\settings.json", &vars),
            r"%APPDATA%\MyClicker\settings.json"
        );
        assert_eq!(shorten_path(r"c:\users\ada\Desktop\settings.json", &vars), r"%USERPROFILE%\Desktop\settings.json");
        // Only whole folder names: C:\Users\Adam is someone else.
        assert_eq!(shorten_path(r"C:\Users\Adam\settings.json", &vars), r"C:\Users\Adam\settings.json");
        assert_eq!(shorten_path(r"D:\Tools\settings.json", &vars), r"D:\Tools\settings.json");
    }
}
