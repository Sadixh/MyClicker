//! Notification-area icon. It switches to an icon with a green dot while
//! clicking, so background activity is always visible.

use crate::platform::icon_from_ico;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetSystemMetrics, HICON, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, PostMessageW, SM_CXSMICON, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenuEx, WM_APP, WM_NULL,
};
use windows::core::HSTRING;

pub const WM_TRAY: u32 = WM_APP + 10;
const UID: u32 = 1;

pub const CMD_OPEN: usize = 1;
pub const CMD_START: usize = 2;
pub const CMD_QUIT: usize = 3;
pub const CMD_STOP: usize = 4;

/// What a menu command does, given whether a run is active when it is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Start,
    Stop,
    Quit,
}

/// Maps a chosen menu command to an action. The menu shows "Start" or "Stop"
/// for the state when it opened; the run may have ended (or started) while it
/// was open, so a command only ever does what its label said: "Stop" never
/// starts a run and "Start" never stops one.
pub fn action_for(cmd: usize, active: bool) -> Option<TrayAction> {
    match cmd {
        CMD_OPEN => Some(TrayAction::Open),
        CMD_START if !active => Some(TrayAction::Start),
        CMD_STOP if active => Some(TrayAction::Stop),
        CMD_QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

pub static ICON: &[u8] = include_bytes!("../../../assets/myclicker.ico");
static ICON_ACTIVE: &[u8] = include_bytes!("../../../assets/myclicker-active.ico");

pub struct Tray {
    hwnd: HWND,
    idle: Option<HICON>,
    active_icon: Option<HICON>,
    active: bool,
    tip: String,
    added: bool,
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let n = dst.len() - 1;
    let mut i = 0;
    for c in s.encode_utf16().take(n) {
        dst[i] = c;
        i += 1;
    }
    dst[i] = 0;
}

impl Tray {
    pub fn new(hwnd: HWND, dpi: u32) -> Tray {
        let mut t = Tray { hwnd, idle: None, active_icon: None, active: false, tip: "MyClicker".into(), added: false };
        t.load_icons(dpi);
        t
    }

    fn icon_size(dpi: u32) -> u32 {
        // SAFETY: no preconditions.
        let base = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        (base * dpi / 96).max(16)
    }

    /// Reloads icons for a new DPI.
    pub fn load_icons(&mut self, dpi: u32) {
        self.free_icons();
        let size = Self::icon_size(dpi);
        self.idle = icon_from_ico(ICON, size);
        self.active_icon = icon_from_ico(ICON_ACTIVE, size);
        if self.added {
            self.modify(NIF_ICON);
        }
    }

    fn free_icons(&mut self) {
        for i in [self.idle.take(), self.active_icon.take()].into_iter().flatten() {
            // SAFETY: icons we created.
            let _ = unsafe { DestroyIcon(i) };
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: UID,
            uCallbackMessage: WM_TRAY,
            Anonymous: NOTIFYICONDATAW_0 { uVersion: NOTIFYICON_VERSION_4 },
            ..Default::default()
        };
        d.hIcon = (if self.active { self.active_icon } else { self.idle }).unwrap_or_default();
        copy_wide(&mut d.szTip, &self.tip);
        d
    }

    pub fn add(&mut self) {
        let mut d = self.data();
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        // SAFETY: fully initialized struct.
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
            if self.added {
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
            }
        }
    }

    /// After Explorer restarts (TaskbarCreated).
    pub fn re_add(&mut self) {
        self.added = false;
        self.add();
    }

    fn modify(&self, flags: windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS) {
        if !self.added {
            return;
        }
        let mut d = self.data();
        d.uFlags = flags | NIF_SHOWTIP;
        // SAFETY: fully initialized struct.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    pub fn set_state(&mut self, active: bool, tip: &str) {
        if self.active == active && self.tip == tip {
            return;
        }
        let icon_changed = self.active != active;
        self.active = active;
        self.tip = tip.to_string();
        self.modify(if icon_changed { NIF_ICON | NIF_TIP } else { NIF_TIP });
    }

    /// A quiet notification (no sound; respects Do Not Disturb).
    pub fn notify(&self, title: &str, text: &str) {
        if !self.added {
            return;
        }
        let mut d = self.data();
        d.uFlags = NIF_INFO;
        copy_wide(&mut d.szInfoTitle, title);
        copy_wide(&mut d.szInfo, text);
        d.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        // SAFETY: fully initialized struct.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    pub fn remove(&mut self) {
        if self.added {
            let d = self.data();
            // SAFETY: removing our own icon.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            }
            self.added = false;
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.remove();
        self.free_icons();
    }
}

/// Shows the tray menu (runs a modal loop; call without holding app state).
/// Returns the chosen command.
pub fn show_menu(hwnd: HWND, at: POINT, running: bool, can_start: bool, shortcut: Option<&str>) -> Option<usize> {
    // SAFETY: menu created and destroyed here; SetForegroundWindow is required
    // so the menu closes when clicking elsewhere.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let toggle = match (running, shortcut) {
            (true, Some(k)) => format!("Stop clicking\t{k}"),
            (true, None) => "Stop clicking".to_string(),
            (false, Some(k)) => format!("Start clicking\t{k}"),
            (false, None) => "Start clicking".to_string(),
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, &HSTRING::from("Open MyClicker"));
        let flags = if running || can_start { MF_STRING } else { MF_STRING | MF_GRAYED };
        let cmd = if running { CMD_STOP } else { CMD_START };
        let _ = AppendMenuW(menu, flags, cmd, &HSTRING::from(toggle));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, &HSTRING::from("Quit MyClicker"));
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0, at.x, at.y, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, Default::default(), Default::default());
        let _ = DestroyMenu(menu);
        (cmd.0 > 0).then_some(cmd.0 as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_never_starts_and_start_never_stops() {
        assert_eq!(action_for(CMD_STOP, true), Some(TrayAction::Stop));
        // The run ended while the menu was open: "Stop clicking" does nothing.
        assert_eq!(action_for(CMD_STOP, false), None);
        assert_eq!(action_for(CMD_START, false), Some(TrayAction::Start));
        // A run started (by its shortcut) while the menu was open.
        assert_eq!(action_for(CMD_START, true), None);
        assert_eq!(action_for(CMD_OPEN, true), Some(TrayAction::Open));
        assert_eq!(action_for(CMD_QUIT, false), Some(TrayAction::Quit));
        assert_eq!(action_for(99, false), None);
    }
}
