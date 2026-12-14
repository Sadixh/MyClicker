//! The click target: a small topmost window that never takes focus and
//! records every mouse button message it receives, with a timestamp taken
//! as the message is processed.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateSolidBrush, DT_CENTER, DT_VCENTER, DT_WORDBREAK, DeleteObject, DrawTextW,
    EndPaint, FillRect, HGDIOBJ, InvalidateRect, PAINTSTRUCT, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GA_ROOT, GetAncestor, GetClientRect,
    GetMessageExtraInfo, GetMessageW, GetWindowRect, IDC_ARROW, LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW,
    PostQuitMessage, RegisterClassExW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage, WM_APP, WM_DESTROY,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_BORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WindowFromPoint,
};
use windows::core::w;

/// The tag MyClicker puts on every injected event ("MYCL").
pub const TAG: usize = 0x4D59_434C;
const WM_QUIT_TARGET: u32 = WM_APP + 1;

/// Which button and direction a message was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
    MiddleDown,
    MiddleUp,
}

impl Kind {
    pub fn is_down(self) -> bool {
        matches!(self, Kind::LeftDown | Kind::RightDown | Kind::MiddleDown)
    }
}

/// One received mouse button message.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub at: Instant,
    pub kind: Kind,
    /// Screen position in physical pixels.
    pub x: i32,
    pub y: i32,
    /// Carried MyClicker's tag.
    pub tagged: bool,
}

#[derive(Default)]
struct Shared {
    events: Mutex<Vec<Event>>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static COUNT: AtomicIsize = AtomicIsize::new(0);

/// A running target window.
pub struct Target {
    hwnd: isize,
    thread: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Shared>,
}

fn shared() -> &'static Arc<Shared> {
    SHARED.get_or_init(|| Arc::new(Shared::default()))
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let kind = match msg {
        WM_LBUTTONDOWN => Some(Kind::LeftDown),
        WM_LBUTTONUP => Some(Kind::LeftUp),
        WM_RBUTTONDOWN => Some(Kind::RightDown),
        WM_RBUTTONUP => Some(Kind::RightUp),
        WM_MBUTTONDOWN => Some(Kind::MiddleDown),
        WM_MBUTTONUP => Some(Kind::MiddleUp),
        _ => None,
    };
    if let Some(kind) = kind {
        let at = Instant::now();
        // SAFETY: reads the extra info of the message being processed.
        let tagged = unsafe { GetMessageExtraInfo() }.0 as usize == TAG;
        let v = lp.0 as u32;
        let mut p = POINT { x: i32::from((v & 0xFFFF) as u16 as i16), y: i32::from((v >> 16) as u16 as i16) };
        // SAFETY: our window.
        let _ = unsafe { ClientToScreen(hwnd, &mut p) };
        if let Ok(mut e) = shared().events.lock() {
            e.push(Event { at, kind, x: p.x, y: p.y, tagged });
        }
        if kind.is_down() {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
        return LRESULT(0);
    }
    match msg {
        // Clicks never activate the window, so whatever the user is doing keeps focus.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            // SAFETY: our window.
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: paired BeginPaint/EndPaint; GDI objects created and deleted here.
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                let brush = CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x0035_1A0B));
                FillRect(dc, &r, brush);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00F8_ECEC));
                let text = format!(
                    "ClickLab test target\n\nPresses received: {}\n\nPress Esc to stop the test.",
                    COUNT.load(Ordering::Relaxed)
                );
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                let _ = DrawTextW(dc, &mut wide, &mut r, DT_CENTER | DT_VCENTER | DT_WORDBREAK);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_QUIT_TARGET => {
            // SAFETY: our window.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends this thread's loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

impl Target {
    /// Opens the window at `rect` (physical pixels) on its own thread.
    pub fn open(x: i32, y: i32, w: i32, h: i32) -> Target {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: window creation and a standard message loop on this thread.
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
                let hinst = GetModuleHandleW(None).unwrap();
                let class = w!("MyClicker.ClickLab");
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(wndproc),
                    hInstance: hinst.into(),
                    hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassExW(&wc);
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    class,
                    w!("ClickLab target"),
                    WS_POPUP | WS_BORDER,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetTimer(Some(hwnd), 1, 250, None);
                tx.send(hwnd.0 as isize).unwrap();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
        let hwnd = rx.recv().expect("target window");
        Target { hwnd, thread: Some(thread), shared: shared().clone() }
    }

    pub fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    /// Screen rectangle in physical pixels.
    pub fn rect(&self) -> RECT {
        let mut r = RECT::default();
        // SAFETY: our window.
        let _ = unsafe { GetWindowRect(self.hwnd(), &mut r) };
        r
    }

    pub fn center(&self) -> (i32, i32) {
        let r = self.rect();
        ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
    }

    /// True when a click at (x, y) would reach this window (nothing covers it).
    pub fn owns_point(&self, x: i32, y: i32) -> bool {
        // SAFETY: plain queries.
        unsafe {
            let h = WindowFromPoint(POINT { x, y });
            !h.is_invalid() && GetAncestor(h, GA_ROOT) == self.hwnd()
        }
    }

    /// Takes all events received so far.
    pub fn take(&self) -> Vec<Event> {
        self.shared.events.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    pub fn clear(&self) {
        let _ = self.take();
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: asks the target thread to destroy its own window.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_QUIT_TARGET, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
