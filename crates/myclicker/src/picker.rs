//! Point picker: a nearly invisible window over the whole virtual desktop
//! that turns the pointer into a crosshair and reports where the user clicks.
//!
//! Keyboard: arrow keys move the pointer by 1 px (Shift: 10 px), Enter picks,
//! Esc cancels. Coordinates are physical virtual-desktop pixels, the same
//! space the engine clicks in.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetCursorPos, GetSystemMetrics,
    GetWindowLongPtrW, IDC_CROSS, LWA_ALPHA, LoadCursorW, PostMessageW, RegisterClassExW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOW, SetCursorPos, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowLongPtrW, ShowWindow, WINDOW_EX_STYLE, WM_APP, WM_KEYDOWN, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::w;

pub const WM_PICK_MOVE: u32 = WM_APP + 5;
pub const WM_PICK_DONE: u32 = WM_APP + 6;
pub const WM_PICK_CANCEL: u32 = WM_APP + 7;

fn owner(hwnd: HWND) -> HWND {
    // SAFETY: reading our own window's user data.
    HWND(unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut _)
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: out-pointer to a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

fn post(owner: HWND, msg: u32, p: POINT) {
    // SAFETY: posting to our own main window; coordinates travel as i32 bits.
    let _ = unsafe { PostMessageW(Some(owner), msg, WPARAM(p.x as isize as usize), LPARAM(p.y as isize)) };
}

fn finish(hwnd: HWND, msg: u32) {
    let o = owner(hwnd);
    // Clear the owner first so WM_KILLFOCUS during destruction does not post a cancel.
    // SAFETY: our own window.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !o.is_invalid() {
            post(o, msg, cursor());
        }
        let _ = DestroyWindow(hwnd);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let o = owner(hwnd);
            if !o.is_invalid() {
                post(o, WM_PICK_MOVE, cursor());
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            finish(hwnd, WM_PICK_DONE);
            LRESULT(0)
        }
        WM_RBUTTONDOWN | WM_KILLFOCUS => {
            if !owner(hwnd).is_invalid() {
                finish(hwnd, WM_PICK_CANCEL);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            // SAFETY: no preconditions.
            let step = if unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0 { 10 } else { 1 };
            let p = cursor();
            let moved = match key {
                k if k == VK_LEFT.0 => Some((p.x - step, p.y)),
                k if k == VK_RIGHT.0 => Some((p.x + step, p.y)),
                k if k == VK_UP.0 => Some((p.x, p.y - step)),
                k if k == VK_DOWN.0 => Some((p.x, p.y + step)),
                _ => None,
            };
            if let Some((x, y)) = moved {
                // SAFETY: moving the pointer at the user's request while picking.
                let _ = unsafe { SetCursorPos(x, y) };
                post(owner(hwnd), WM_PICK_MOVE, cursor());
            } else if key == VK_RETURN.0 || key == VK_SPACE.0 {
                finish(hwnd, WM_PICK_DONE);
            } else if key == VK_ESCAPE.0 {
                finish(hwnd, WM_PICK_CANCEL);
            }
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Opens the picker. Results arrive at `owner` as `WM_PICK_*` messages.
pub fn start(owner: HWND) -> Option<HWND> {
    // SAFETY: class registration and window creation with valid parameters.
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class = w!("MyClicker.Picker");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).ok()?,
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc); // Fails harmlessly if already registered.
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let cx = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let cy = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WINDOW_EX_STYLE(0),
            class,
            w!("Pick a point"),
            WS_POPUP,
            x,
            y,
            cx,
            cy,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .ok()?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, owner.0 as isize);
        // Alpha 1 of 255: invisible, but still receives the click.
        let _ = SetLayeredWindowAttributes(hwnd, Default::default(), 1, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        Some(hwnd)
    }
}

/// Closes the picker without a result.
pub fn cancel(hwnd: HWND) {
    // SAFETY: our own window; clearing the owner avoids a second notification.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
}
