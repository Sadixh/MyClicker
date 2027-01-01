//! The main window: Win32 messages in, UI frames out, and the glue to the
//! automation engine, shortcuts, tray icon, settings file and accessibility.
//!
//! Re-entrancy: Win32 calls that can send messages back to this window
//! (dialogs, menus, SetWindowPos, ShowWindow, ...) are queued as `Deferred`
//! and run after the app state is released.

use crate::draw::TextStyle;
use crate::gfx::Gfx;
use crate::picker::{self, WM_PICK_CANCEL, WM_PICK_DONE, WM_PICK_MOVE};
use crate::platform::{self, Paths};
use crate::state::{DisplayInfo, FieldKey, LastRun, Outcome, RunView, ShortcutMsg, State, ToastKind, role_index};
use crate::theme::Theme;
use crate::tray::{self, Tray, WM_TRAY};
use crate::ui::{self, Cursor, Event, Host, KeyMods, Memory, Output, ROOT_ID, UiAction};
use crate::view::{self, Effect, ViewOut};
use accesskit::{ActionData, ActionHandler, ActionRequest, ActivationHandler, NodeId, TreeId, TreeInfo, TreeUpdate};
use myclicker_core::hotkey::{Hotkey, HotkeyRole, Mods, is_modifier_key, vk};
use myclicker_core::model::LocationMode;
use myclicker_core::runner::EndReason;
use myclicker_core::stats::fmt_ms;
use myclicker_core::store::{self, LoadOutcome, Settings, ThemePreference, WindowSettings};
use myclicker_engine::display;
use myclicker_engine::hotkeys::{HotkeyEvent, HotkeyService, Slot};
use myclicker_engine::input::EXTRA_INFO_TAG;
use myclicker_engine::{Engine, EngineEvent, Phase, SessionEnd, SessionReport, StopReason};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, ScreenToClient};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyIcon, DestroyWindow, GWLP_USERDATA, GetClientRect, GetMessageExtraInfo, GetWindowLongPtrW,
    GetWindowRect, HICON, HTCLIENT, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_IBEAM, IsIconic,
    IsWindowVisible, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterWindowMessageW, SM_CXICON,
    SM_CXSMICON, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW,
    SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_APP, WM_CHAR, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETOBJECT, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFOCUS, WM_SETICON, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOLORCHANGE, WM_SYSKEYDOWN, WM_THEMECHANGED, WM_TIMER,
    WM_WTSSESSION_CHANGE, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::core::{HSTRING, w};

pub const WM_ENGINE: u32 = WM_APP + 1;
pub const WM_HOTKEY_EVENT: u32 = WM_APP + 2;
pub const WM_A11Y: u32 = WM_APP + 3;
pub const WM_ACTIVATE_INSTANCE: u32 = WM_APP + 4;
const WM_SYNC: u32 = WM_APP + 11;
/// Defined in the Controls headers; kept local to avoid a feature for one constant.
const WM_MOUSELEAVE: u32 = 0x02A3;

const TIMER_ANIM: usize = 1;
const TIMER_LIVE: usize = 2;
const TIMER_SAVE: usize = 3;
const TIMER_CARET: usize = 4;
const TIMER_TOAST: usize = 5;
const TIMER_TIP: usize = 6;

static STARTED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static MARKS: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

/// Sets the time zero for startup marks.
pub fn mark_start(t: Instant) {
    let _ = STARTED.set(t);
}

/// Records how long startup took to reach `name` (for the startup probe).
pub fn mark(name: &'static str) {
    if let (Some(s), Ok(mut m)) = (STARTED.get(), MARKS.lock()) {
        m.push((name, s.elapsed().as_secs_f64() * 1000.0));
    }
}

fn marks_json() -> String {
    let m = MARKS.lock().map(|m| m.clone()).unwrap_or_default();
    let items: Vec<String> = m.iter().map(|(n, ms)| format!("{{\"name\":\"{n}\",\"ms\":{ms:.3}}}")).collect();
    format!("[{}]", items.join(","))
}

pub const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);
pub const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(0);

/// Command-line options.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Start hidden in the notification area (used by "Start with Windows").
    pub tray: bool,
    /// Use this folder for settings (testing and benchmarks).
    pub settings_dir: Option<PathBuf>,
    /// Write startup timing to this file after the first paint, then exit.
    pub startup_probe: Option<PathBuf>,
    /// Draw with the Direct2D software rasterizer.
    pub software: bool,
}

enum Deferred {
    SetPos { x: i32, y: i32, w: i32, h: i32, move_: bool },
    Show,
    Hide,
    Destroy,
    Topmost(bool),
    Import,
    Export,
    OpenFolder,
    Pick,
    CancelPick,
    TrayMenu(POINT),
    Raise(accesskit_windows::QueuedEvents),
}

/// Owned by `main`; the window's user data points at it.
pub struct Shared {
    pub app: RefCell<App>,
    missed: Cell<bool>,
}

impl Shared {
    pub fn new(app: App) -> Shared {
        Shared { app: RefCell::new(app), missed: Cell::new(false) }
    }
}

struct A11yHandler {
    queue: Arc<Mutex<VecDeque<ActionRequest>>>,
    hwnd: isize,
}

impl ActionHandler for A11yHandler {
    fn do_action(&mut self, request: ActionRequest) {
        if let Ok(mut q) = self.queue.lock() {
            q.push_back(request);
        }
        // SAFETY: posting to our window from any thread.
        let _ = unsafe { PostMessageW(Some(HWND(self.hwnd as *mut _)), WM_A11Y, WPARAM(0), LPARAM(0)) };
    }
}

struct InitialTree(Option<TreeUpdate>);

impl ActivationHandler for InitialTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.take()
    }
}

/// Text metrics and clipboard for the UI toolkit.
struct HostImpl<'a> {
    gfx: &'a Gfx,
    hwnd: HWND,
}

impl Host for HostImpl<'_> {
    fn text_width(&self, text: &str, style: TextStyle) -> f32 {
        self.gfx.text_width(text, style)
    }
    fn line_height(&self, style: TextStyle) -> f32 {
        self.gfx.line_height(style)
    }
    fn paragraph_height(&self, text: &str, style: TextStyle, width: f32) -> f32 {
        self.gfx.paragraph_height(text, style, width)
    }
    fn caret_x(&self, text: &str, style: TextStyle, index: usize) -> f32 {
        self.gfx.caret_x(text, style, index)
    }
    fn hit_index(&self, text: &str, style: TextStyle, x: f32) -> usize {
        self.gfx.hit_index(text, style, x)
    }
    fn clipboard_get(&self) -> Option<String> {
        platform::clipboard_get(self.hwnd)
    }
}

pub struct App {
    hwnd: HWND,
    gfx: Gfx,
    mem: Memory,
    s: State,
    theme: Theme,
    engine: Engine,
    hotkeys: Option<HotkeyService>,
    adapter: accesskit_windows::Adapter,
    a11y_queue: Arc<Mutex<VecDeque<ActionRequest>>>,
    a11y_initialized: bool,
    tray: Tray,
    window_icons: [Option<HICON>; 2],
    picker: Option<HWND>,
    paths: Option<Paths>,
    deferred: Vec<Deferred>,
    dpi: u32,
    body_h: f32,
    last_hot: Option<ui::Id>,
    cursor: Cursor,
    tracking_mouse: bool,
    high_surrogate: Option<u16>,
    timers: [bool; 7],
    caret_last_activity: Instant,
    paint_repaints: u32,
    told_about_tray: bool,
    exiting: bool,
    save_failed: bool,
    /// Settings on disk could not be read or kept safe at startup: never save.
    settings_protected: bool,
    dirty: bool,
    taskbar_created: u32,
    last_tip_update: Instant,
    last_report: Option<SessionReport>,
    opts: Options,
    started: Instant,
    first_paint: Option<Duration>,
}

fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

fn point_from_lparam(lp: LPARAM) -> (i32, i32) {
    let v = lp.0 as u32;
    (i32::from((v & 0xFFFF) as u16 as i16), i32::from(((v >> 16) & 0xFFFF) as u16 as i16))
}

fn key_down(vk: u16) -> bool {
    // SAFETY: no preconditions.
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

fn current_mods() -> Mods {
    let mut m = Mods::NONE;
    if key_down(VK_CONTROL.0) {
        m = m.with(Mods::CTRL);
    }
    if key_down(VK_MENU.0) {
        m = m.with(Mods::ALT);
    }
    if key_down(VK_SHIFT.0) {
        m = m.with(Mods::SHIFT);
    }
    if key_down(VK_LWIN.0) || key_down(VK_RWIN.0) {
        m = m.with(Mods::WIN);
    }
    m
}

fn ui_mods() -> KeyMods {
    KeyMods { ctrl: key_down(VK_CONTROL.0), shift: key_down(VK_SHIFT.0), alt: key_down(VK_MENU.0) }
}

fn unix_stamp() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Shows a path with the user-profile part replaced by `%APPDATA%`.
fn display_path(p: &std::path::Path) -> String {
    platform::display_path(&p.display().to_string())
}

fn outcome_of(r: &SessionReport) -> Outcome {
    let by_reason = |default: Outcome| match r.stop_reason {
        Some(StopReason::Emergency) => Outcome::Emergency,
        Some(StopReason::SessionChange) => Outcome::Locked,
        Some(StopReason::Suspend) => Outcome::Sleep,
        Some(StopReason::DisplayChanged) => Outcome::DisplaysChanged,
        _ => default,
    };
    match r.end {
        SessionEnd::Crashed => {
            Outcome::Failed("Clicking stopped after an internal error. All buttons were released.".into())
        }
        SessionEnd::TimerUnavailable => {
            Outcome::Failed("Windows could not create a timer, so nothing was clicked.".into())
        }
        SessionEnd::Finished(reason) => match reason {
            EndReason::Completed => Outcome::Finished,
            EndReason::Stopped => by_reason(Outcome::Stopped),
            EndReason::Cancelled => by_reason(Outcome::Cancelled),
            EndReason::ModifiersHeld => Outcome::ModifiersHeld,
            EndReason::InputFailed(_) => Outcome::InputBlocked,
        },
    }
}

impl App {
    pub fn new(hwnd: HWND, opts: Options) -> windows::core::Result<App> {
        let paths = platform::paths(opts.settings_dir.clone());
        let mut startup_messages: Vec<(String, ToastKind)> = Vec::new();
        let mut settings_protected = false;
        let settings = match &paths {
            Some(p) => match store::load(&p.file, unix_stamp()) {
                LoadOutcome::FirstRun(s) => s,
                LoadOutcome::Loaded(s, repairs) => {
                    if let Some(r) = repairs.first() {
                        startup_messages.push((r.to_string(), ToastKind::Info));
                    }
                    s
                }
                LoadOutcome::Reset { settings, backup, error } => {
                    let name = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    startup_messages.push((
                        format!("Settings weren't valid and were reset ({error}). The old file was kept as {name}."),
                        ToastKind::Error,
                    ));
                    settings
                }
                LoadOutcome::Protected { settings, error, .. } => {
                    settings_protected = true;
                    startup_messages.push((
                        format!(
                            "Settings couldn't be read safely ({error}). Changes in this session won't be saved, so the file stays as it is."
                        ),
                        ToastKind::Error,
                    ));
                    settings
                }
            },
            None => Settings::default(),
        };
        mark("settings loaded");
        let gfx = Gfx::new(hwnd, opts.software)?;
        mark("graphics factories");
        let hwnd_bits = hwnd.0 as isize;
        let engine = Engine::new(move |e| {
            let (wp, lp) = match e {
                EngineEvent::Phase(p) => (1usize, p as u8 as isize),
                EngineEvent::Ended(n) => (2usize, n as isize),
            };
            // SAFETY: posting to the main window from the engine thread.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd_bits as *mut _)), WM_ENGINE, WPARAM(wp), LPARAM(lp)) };
        })?;
        mark("engine thread");
        let hotkeys = HotkeyService::start(engine.handle(), move |e| {
            let code = match e {
                HotkeyEvent::StartStop { stopped: false } => 0usize,
                HotkeyEvent::StartStop { stopped: true } => 1,
                HotkeyEvent::Emergency => 2,
            };
            // SAFETY: posting to the main window from the hotkey thread.
            let _ = unsafe { PostMessageW(Some(HWND(hwnd_bits as *mut _)), WM_HOTKEY_EVENT, WPARAM(code), LPARAM(0)) };
        })
        .ok();
        mark("shortcut thread");
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let adapter =
            accesskit_windows::Adapter::new(hwnd, false, A11yHandler { queue: queue.clone(), hwnd: hwnd_bits });
        // SAFETY: plain query on our window.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let mut s = State::new(settings);
        s.portable = paths.as_ref().is_some_and(|p| p.portable);
        s.custom_settings_dir = opts.settings_dir.is_some();
        s.settings_path =
            paths.as_ref().map(|p| display_path(&p.file)).unwrap_or_else(|| "Settings can't be saved".into());
        s.autostart = platform::autostart_enabled();
        // SAFETY: registering for lock/unlock notifications on our window.
        let _ = unsafe { WTSRegisterSessionNotification(hwnd, 0) };
        // SAFETY: plain call.
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        let mut app = App {
            hwnd,
            gfx,
            mem: Memory::default(),
            s,
            theme: Theme::light(),
            engine,
            hotkeys,
            adapter,
            a11y_queue: queue,
            a11y_initialized: false,
            tray: Tray::new(hwnd, dpi),
            window_icons: [None, None],
            picker: None,
            paths,
            deferred: Vec::new(),
            dpi,
            body_h: 560.0,
            last_hot: None,
            cursor: Cursor::Arrow,
            tracking_mouse: false,
            high_surrogate: None,
            timers: [false; 7],
            caret_last_activity: Instant::now(),
            paint_repaints: 0,
            told_about_tray: false,
            exiting: false,
            save_failed: false,
            settings_protected,
            dirty: false,
            taskbar_created,
            last_tip_update: Instant::now(),
            last_report: None,
            opts,
            started: Instant::now(),
            first_paint: None,
        };
        app.gfx.set_dpi(dpi);
        app.refresh_theme();
        app.refresh_displays();
        app.set_window_icons();
        mark("theme and displays");
        app.tray.add();
        mark("notification icon");
        app.register_start_stop();
        if app.hotkeys.is_none() {
            startup_messages
                .push(("Shortcuts are unavailable. Use the Start and Stop buttons.".into(), ToastKind::Error));
        }
        if app.paths.is_none() {
            startup_messages.push(("Settings can't be saved: no settings folder.".into(), ToastKind::Error));
        }
        if let Some((m, k)) = startup_messages.into_iter().next() {
            app.toast(m, k);
        }
        // Lay out once so the window can be sized to its content.
        let (_, vo) = app.frame(Event::None);
        app.body_h = vo.body_height;
        mark("first layout");
        Ok(app)
    }

    /// Process start time, for the startup probe.
    pub fn set_started(&mut self, t: Instant) {
        self.started = t;
    }

    /// Title bar and taskbar icons at the current DPI (also works for
    /// builds without embedded resources).
    fn set_window_icons(&mut self) {
        self.free_window_icons();
        for (i, (which, metric)) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)].into_iter().enumerate() {
            // SAFETY: plain metric query.
            let base = unsafe { GetSystemMetricsForDpi(metric, self.dpi) }.max(16) as u32;
            if let Some(icon) = platform::icon_from_ico(tray::ICON, base) {
                // SAFETY: our window; we keep ownership of the icon and free it later.
                unsafe {
                    SendMessageW(self.hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)))
                };
                self.window_icons[i] = Some(icon);
            }
        }
    }

    fn free_window_icons(&mut self) {
        for icon in self.window_icons.iter_mut().filter_map(Option::take) {
            // SAFETY: icons we created; the window no longer uses them after this.
            let _ = unsafe { DestroyIcon(icon) };
        }
    }

    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn client_size(&self) -> (u32, u32) {
        let mut r = RECT::default();
        // SAFETY: our window.
        let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
        ((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32)
    }

    fn invalidate(&self) {
        // SAFETY: our window.
        let _ = unsafe { InvalidateRect(Some(self.hwnd), None, false) };
    }

    fn set_timer(&mut self, id: usize, ms: u32) {
        // SAFETY: timer on our window.
        unsafe { SetTimer(Some(self.hwnd), id, ms, None) };
        self.timers[id] = true;
    }

    fn kill_timer(&mut self, id: usize) {
        if self.timers[id] {
            // SAFETY: timer on our window.
            let _ = unsafe { KillTimer(Some(self.hwnd), id) };
            self.timers[id] = false;
        }
    }

    fn visible(&self) -> bool {
        // SAFETY: plain query.
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }

    fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.s.show_toast(text, kind);
        let secs = if kind == ToastKind::Error { 6000 } else { 4000 };
        self.set_timer(TIMER_TOAST, secs);
        self.invalidate();
    }

    // ---- frames -------------------------------------------------------------------

    fn frame(&mut self, ev: Event) -> (Output, ViewOut) {
        let host = HostImpl { gfx: &self.gfx, hwnd: self.hwnd };
        let scale = self.dpi as f32 / 96.0;
        let h = {
            let mut r = RECT::default();
            // SAFETY: our window.
            let _ = unsafe { GetClientRect(self.hwnd, &mut r) };
            let h = (r.bottom - r.top) as f32 / scale;
            if h < 100.0 { view::wanted_height(self.body_h) } else { h }
        };
        let window = crate::geom::Rect::new(0.0, 0.0, view::WIDTH, h);
        let title = if self.s.run.is_active() { "MyClicker, clicking" } else { "MyClicker" };
        let mut u = ui::Ui::new(&mut self.mem, &self.theme, &host, &ev, scale, window, title);
        let vo = view::build(&mut u, &mut self.s, h);
        (u.finish(), vo)
    }

    fn input(&mut self, ev: Event) {
        let is_move = matches!(ev, Event::MouseMove);
        let (out, vo) = self.frame(ev);
        let hot_changed = out.hot != self.last_hot;
        self.last_hot = out.hot;
        let need = !is_move || hot_changed || out.repaint || self.mem.active.is_some();
        self.after_frame(out, vo, false);
        if need {
            self.invalidate();
        }
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: paired with EndPaint below.
        unsafe { BeginPaint(self.hwnd, &mut ps) };
        let first = self.first_paint.is_none();
        let (out, vo) = self.frame(Event::None);
        if first {
            mark("frame built");
        }
        let (w, h) = self.client_size();
        let bg = self.theme.bg;
        // A lost device drops the target; draw again on a new one.
        let lost = matches!(self.gfx.render(&out.draw, w, h, bg), Ok(true));
        if first {
            mark("frame rendered");
        }
        // SAFETY: paired with BeginPaint.
        let _ = unsafe { EndPaint(self.hwnd, &ps) };
        self.gfx.evict();
        self.last_hot = out.hot;
        let repaint = out.repaint || lost;
        self.after_frame(out, vo, true);
        if repaint && self.paint_repaints < 4 {
            self.paint_repaints += 1;
            self.invalidate();
        } else {
            self.paint_repaints = 0;
        }
        if self.first_paint.is_none() && w > 0 {
            let t = self.started.elapsed();
            self.first_paint = Some(t);
            if let Some(p) = self.opts.startup_probe.clone() {
                let json = format!(
                    "{{\"firstPaintMs\":{:.3},\"renderer\":\"{}\",\"marks\":{}}}\n",
                    t.as_secs_f64() * 1000.0,
                    if self.gfx.software { "software" } else { "hardware" },
                    marks_json()
                );
                let _ = std::fs::write(&p, json);
                self.exiting = true;
                // SAFETY: ask our own window to close.
                let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
        }
    }

    fn after_frame(&mut self, out: Output, vo: ViewOut, painted: bool) {
        let Output {
            nodes,
            a11y_focus,
            animating,
            cursor,
            background_click,
            clipboard_set,
            caret_activity,
            editing,
            tip_due,
            ..
        } = out;
        match tip_due {
            Some(d) => self.set_timer(TIMER_TIP, d.as_millis() as u32 + 1),
            None => self.kill_timer(TIMER_TIP),
        }
        if painted {
            let update = TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(NodeId(ROOT_ID))),
                tree_id: TreeId::ROOT,
                focus: a11y_focus,
            };
            if let Some(events) = self.adapter.update_if_active(|| update) {
                self.deferred.push(Deferred::Raise(events));
            }
        }
        if let Some(text) = clipboard_set {
            platform::clipboard_set(self.hwnd, &text);
        }
        if background_click && self.s.menu.is_some() {
            self.s.menu = None;
            self.invalidate();
        }
        self.cursor = cursor;
        for e in vo.effects {
            self.apply(e);
        }
        // Caret blinking only while a field has focus and recently changed.
        if editing && self.has_focus() {
            if caret_activity {
                self.mem.caret_visible = true;
                self.caret_last_activity = Instant::now();
                if let Some(ms) = platform::caret_blink_ms() {
                    self.set_timer(TIMER_CARET, ms);
                }
            } else if !self.timers[TIMER_CARET]
                && self.caret_last_activity.elapsed() < Duration::from_secs(10)
                && let Some(ms) = platform::caret_blink_ms()
            {
                self.set_timer(TIMER_CARET, ms);
            }
        } else {
            self.kill_timer(TIMER_CARET);
            self.mem.caret_visible = true;
        }
        if animating {
            if !self.timers[TIMER_ANIM] {
                self.set_timer(TIMER_ANIM, 15);
            }
        } else {
            self.kill_timer(TIMER_ANIM);
        }
        if (vo.body_height - self.body_h).abs() > 0.5 {
            self.body_h = vo.body_height;
            self.fit_window();
        }
    }

    fn has_focus(&self) -> bool {
        // SAFETY: plain query.
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == self.hwnd }
    }

    // ---- window sizing ----------------------------------------------------------------

    fn outer_size(&self, cw: i32, ch: i32) -> (i32, i32) {
        let mut r = RECT { left: 0, top: 0, right: cw, bottom: ch };
        // SAFETY: plain computation.
        let _ = unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, false, EX_STYLE, self.dpi) };
        (r.right - r.left, r.bottom - r.top)
    }

    /// Wanted window rectangle (x, y, w, h) in physical pixels.
    fn wanted_rect(&self) -> (i32, i32, i32, i32) {
        let s = self.scale();
        let cw = (view::WIDTH * s).round() as i32;
        let ch = (view::wanted_height(self.body_h) * s).round() as i32;
        let work = platform::work_area(self.hwnd);
        let (fw, fh) = self.outer_size(0, 0);
        let max_ch = (work.bottom - work.top - fh).max(200);
        let ch = ch.min(max_ch);
        let (w, h) = (cw + fw, ch + fh);
        let mut wr = RECT::default();
        // SAFETY: our window.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut wr) };
        let mut y = wr.top;
        if y + h > work.bottom {
            y = (work.bottom - h).max(work.top);
        }
        (wr.left, y, w, h)
    }

    fn fit_window(&mut self) {
        let (x, y, w, h) = self.wanted_rect();
        let mut wr = RECT::default();
        // SAFETY: our window.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut wr) };
        if wr.right - wr.left != w || wr.bottom - wr.top != h || wr.top != y {
            self.deferred.push(Deferred::SetPos { x, y, w, h, move_: wr.top != y });
        }
    }

    /// Initial placement: saved position if it is on screen, else centered.
    pub fn initial_rect(&self) -> (i32, i32, i32, i32) {
        let s = self.scale();
        let cw = (view::WIDTH * s).round() as i32;
        let ch = (view::wanted_height(self.body_h) * s).round() as i32;
        let (fw, fh) = self.outer_size(0, 0);
        let work = platform::primary_work_area();
        let ch = ch.min(work.bottom - work.top - fh);
        let (w, h) = (cw + fw, ch + fh);
        let ws = &self.s.settings.window;
        if let (Some(x), Some(y)) = (ws.x, ws.y)
            && platform::point_on_screen(x + 40, y + 10)
            && platform::point_on_screen(x + w - 40, y + 10)
        {
            return (x, y, w, h);
        }
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;
        (x, y.max(work.top), w, h)
    }

    pub fn start_hidden(&self) -> bool {
        self.opts.tray
    }

    pub fn always_on_top(&self) -> bool {
        self.s.settings.window.always_on_top
    }

    fn remember_position(&mut self) {
        let mut wr = RECT::default();
        // SAFETY: our window.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut wr) };
        // SAFETY: plain query.
        if unsafe { IsIconic(self.hwnd).as_bool() } {
            return;
        }
        let w = &mut self.s.settings.window;
        if w.x != Some(wr.left) || w.y != Some(wr.top) {
            w.x = Some(wr.left);
            w.y = Some(wr.top);
            self.mark_dirty();
        }
    }

    // ---- settings, theme, displays --------------------------------------------------

    fn mark_dirty(&mut self) {
        self.dirty = true;
        self.set_timer(TIMER_SAVE, 700);
    }

    fn save(&mut self) {
        self.kill_timer(TIMER_SAVE);
        if !self.dirty || self.opts.startup_probe.is_some() {
            return;
        }
        if self.settings_protected {
            // The file on disk couldn't be read or set aside at startup;
            // writing now could destroy the user's real settings.
            self.dirty = false;
            return;
        }
        let Some(p) = &self.paths else { return };
        let json = self.s.settings.to_json();
        let result = std::fs::create_dir_all(&p.dir).and_then(|_| store::write_atomic(&p.file, &json));
        match result {
            Ok(()) => {
                self.dirty = false;
                self.save_failed = false;
            }
            Err(e) => {
                if !self.save_failed {
                    self.save_failed = true;
                    self.toast(format!("Settings could not be saved: {e}"), ToastKind::Error);
                }
            }
        }
    }

    fn refresh_theme(&mut self) {
        self.mem.reduced_motion = platform::reduced_motion();
        self.theme = match platform::high_contrast() {
            Some(c) => Theme::high_contrast(&c),
            None => match self.s.settings.theme {
                ThemePreference::Light => Theme::light(),
                ThemePreference::Dark => Theme::dark(),
                ThemePreference::System => {
                    if platform::system_prefers_dark() {
                        Theme::dark()
                    } else {
                        Theme::light()
                    }
                }
            },
        };
        platform::style_frame(self.hwnd, self.theme.is_dark(), self.theme.bg, self.theme.text);
        self.invalidate();
    }

    fn refresh_displays(&mut self) {
        self.s.displays = display::displays()
            .into_iter()
            .map(|d| DisplayInfo {
                number: d.number,
                bounds: d.bounds,
                scale_percent: d.scale_percent(),
                primary: d.primary,
            })
            .collect();
    }

    // ---- shortcuts --------------------------------------------------------------------------

    fn register_start_stop(&mut self) {
        let key = self.s.settings.hotkeys.start_stop;
        self.s.start_stop_registered = false;
        let Some(k) = key else { return };
        let Some(h) = &self.hotkeys else { return };
        match h.set(Slot::StartStop, Some(k)) {
            Ok(()) => {
                self.s.start_stop_registered = true;
                self.s.shortcut_msg[0] = None;
                self.apply_hold(self.s.settings.hotkeys.hold);
            }
            Err(e) => {
                let msg = format!("{k}: {e}. Choose another shortcut.");
                self.s.shortcut_msg[0] = Some(ShortcutMsg { text: msg.clone(), error: true });
                self.toast(format!("The {k} shortcut is not available. {e}."), ToastKind::Error);
            }
        }
    }

    /// Turns hold to click on or off, as far as the shortcut allows it.
    fn apply_hold(&mut self, on: bool) {
        let Some(svc) = &self.hotkeys else { return };
        let on = on && self.s.settings.hotkeys.start_stop.is_some_and(|k| k.can_hold());
        let on = match svc.set_hold(on) {
            Ok(()) => on,
            Err(e) => {
                self.toast(format!("Hold to click is not available. {e}."), ToastKind::Error);
                false
            }
        };
        if self.s.settings.hotkeys.hold != on {
            self.s.settings.hotkeys.hold = on;
            self.mark_dirty();
        }
    }

    fn end_capture(&mut self) {
        if self.s.capture.take().is_some()
            && let Some(h) = &self.hotkeys
            && let Err(e) = h.suspend(false)
        {
            self.s.start_stop_registered = false;
            self.s.shortcut_msg[0] = Some(ShortcutMsg { text: e.to_string(), error: true });
        }
        self.invalidate();
    }

    fn capture_key(&mut self, key: u16) {
        let Some(role) = self.s.capture else { return };
        if is_modifier_key(key) {
            return;
        }
        let mods = current_mods();
        if mods.is_empty() && key == vk::TAB {
            self.end_capture();
            self.input(Event::Key { vk: vk::TAB, mods: ui_mods() });
            return;
        }
        if mods.is_empty() && key == vk::ESCAPE && role == HotkeyRole::StartStop {
            self.end_capture();
            return;
        }
        let hk = Hotkey::new(mods, key);
        let other = match role {
            HotkeyRole::StartStop => Some(self.s.settings.hotkeys.emergency_stop),
            HotkeyRole::EmergencyStop => self.s.settings.hotkeys.start_stop,
        };
        match hk.validate(role, other) {
            Err(e) => {
                self.s.shortcut_msg[role_index(role)] = Some(ShortcutMsg { text: e.to_string(), error: true });
            }
            Ok(warnings) => {
                self.apply_hotkey(role, Some(hk));
                if let Some(w) = warnings.first()
                    && self.s.shortcut_msg[role_index(role)].is_none()
                {
                    self.s.shortcut_msg[role_index(role)] = Some(ShortcutMsg { text: w.to_string(), error: false });
                }
            }
        }
        self.invalidate();
    }

    fn apply_hotkey(&mut self, role: HotkeyRole, hk: Option<Hotkey>) {
        let idx = role_index(role);
        let was_capturing = self.s.capture.take().is_some();
        self.s.shortcut_msg[idx] = None;
        let Some(svc) = &self.hotkeys else {
            self.s.shortcut_msg[idx] = Some(ShortcutMsg { text: "Shortcuts are unavailable.".into(), error: true });
            return;
        };
        match role {
            HotkeyRole::StartStop => {
                let old = self.s.settings.hotkeys.start_stop;
                let mut r = svc.set(Slot::StartStop, hk);
                if was_capturing {
                    let r2 = svc.suspend(false);
                    r = r.and(r2);
                }
                match r {
                    Ok(()) => {
                        self.s.settings.hotkeys.start_stop = hk;
                        self.s.start_stop_registered = hk.is_some();
                        self.mark_dirty();
                        if self.s.settings.hotkeys.hold && !hk.is_some_and(|k| k.can_hold()) {
                            self.apply_hold(false);
                            self.s.shortcut_msg[idx] = Some(ShortcutMsg {
                                text: "Hold to click is now off. It needs a function key on its own.".into(),
                                error: false,
                            });
                        }
                    }
                    Err(e) => {
                        let restored = svc.set(Slot::StartStop, old).is_ok();
                        self.s.start_stop_registered = restored && old.is_some();
                        let name = hk.map(|k| k.to_string()).unwrap_or_default();
                        let kept = old.map(|k| format!(" Kept {k}.")).unwrap_or_default();
                        self.s.shortcut_msg[idx] =
                            Some(ShortcutMsg { text: format!("{name}: {e}.{kept}"), error: true });
                    }
                }
            }
            HotkeyRole::EmergencyStop => {
                let hk = hk.unwrap_or(Hotkey::DEFAULT_EMERGENCY);
                let mut r = Ok(());
                if was_capturing {
                    r = svc.suspend(false);
                }
                // Check that Windows will accept it, without keeping it registered.
                let test = svc.set(Slot::Emergency, Some(hk));
                let _ = svc.set(Slot::Emergency, None);
                match test {
                    Ok(()) => {
                        self.s.settings.hotkeys.emergency_stop = hk;
                        self.mark_dirty();
                    }
                    Err(e) => {
                        self.s.shortcut_msg[idx] = Some(ShortcutMsg {
                            text: format!("{hk}: {e}. Kept {}.", self.s.settings.hotkeys.emergency_stop),
                            error: true,
                        });
                    }
                }
                if let Err(e) = r {
                    self.s.start_stop_registered = false;
                    self.s.shortcut_msg[0] = Some(ShortcutMsg { text: e.to_string(), error: true });
                }
            }
        }
        self.invalidate();
    }

    // ---- automation ------------------------------------------------------------------------

    fn start(&mut self) {
        if self.engine.is_active() || self.s.picking.is_some() || self.s.capture.is_some() {
            return;
        }
        self.refresh_displays();
        let plan = match self.s.plan() {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("Can't start: {e}");
                if !self.visible() {
                    self.tray.notify("MyClicker can't start", &e);
                }
                self.toast(msg, ToastKind::Error);
                return;
            }
        };
        let emergency = self.s.settings.hotkeys.emergency_stop;
        match &self.hotkeys {
            Some(h) => {
                if let Err(e) = h.set(Slot::Emergency, Some(emergency)) {
                    self.toast(
                        format!(
                            "The emergency stop key ({emergency}) is unavailable: {e}. Choose another in Settings."
                        ),
                        ToastKind::Error,
                    );
                    return;
                }
            }
            None => {
                self.toast(
                    "Shortcuts are unavailable, so the emergency stop can't work. Not starting.",
                    ToastKind::Error,
                );
                return;
            }
        }
        match self.engine.start(plan) {
            Ok(_) => {
                self.s.last = None;
                self.s.menu = None;
                self.s.run = RunView::Starting;
                self.s.hold_run = false;
                self.set_timer(TIMER_LIVE, 100);
                self.update_tray(true);
                self.set_title();
                // Not for every press of a held shortcut.
                if !self.visible() && self.s.hold_key().is_none() {
                    self.tray.notify("Clicking started", &format!("Press {emergency} to stop."));
                }
            }
            Err(e) => {
                if let Some(h) = &self.hotkeys {
                    let _ = h.set(Slot::Emergency, None);
                }
                self.toast(e.to_string(), ToastKind::Error);
            }
        }
        self.invalidate();
    }

    /// The start/stop shortcut was pressed while nothing was running.
    fn start_from_shortcut(&mut self) {
        let held = match &self.hotkeys {
            Some(h) if self.s.hold_key().is_some() => h.held(),
            _ => return self.start(),
        };
        held.run(
            self,
            |a| {
                a.start();
                a.s.hold_run = a.engine.is_active();
            },
            |a| a.stop(StopReason::Hotkey),
        );
    }

    /// Everything except the profiles and the window position back to
    /// defaults.
    fn reset_settings(&mut self) {
        if self.engine.is_active() || self.s.capture.is_some() {
            return;
        }
        let old = &self.s.settings;
        let window = WindowSettings { x: old.window.x, y: old.window.y, ..Default::default() };
        self.s.settings = Settings { profiles: old.profiles.clone(), window, ..Default::default() };
        self.s.shortcut_msg = [None, None];
        if let Some(h) = &self.hotkeys {
            let _ = h.set(Slot::StartStop, None);
        }
        self.apply_hold(false);
        self.register_start_stop();
        self.refresh_theme();
        self.deferred.push(Deferred::Topmost(false));
        let autostart = !self.s.autostart || platform::set_autostart(false).is_ok();
        self.s.autostart = platform::autostart_enabled();
        self.mark_dirty();
        if !autostart {
            self.toast("Settings reset, but \"Start with Windows\" couldn't be turned off", ToastKind::Error);
        } else if self.s.start_stop_registered {
            self.toast("Settings reset. Your profiles are unchanged.", ToastKind::Success);
        }
    }

    fn sync_run(&mut self) {
        let snap = self.engine.snapshot();
        self.s.run = match snap.phase {
            Phase::Idle => RunView::Idle,
            Phase::Starting => RunView::Starting,
            Phase::Countdown => RunView::Countdown {
                remaining_ms: snap.countdown_until_ns.map_or(0, |u| u.saturating_sub(snap.now_ns) / 1_000_000),
            },
            Phase::WaitingForModifiers => RunView::WaitingForModifiers,
            Phase::Running => RunView::Running {
                clicks: snap.clicks,
                elapsed_ns: snap.started_ns.map_or(0, |s| snap.now_ns.saturating_sub(s)),
            },
        };
    }

    fn on_engine(&mut self, code: usize) {
        self.sync_run();
        if code == 2 && !self.engine.is_active() {
            if let Some(h) = &self.hotkeys {
                let _ = h.set(Slot::Emergency, None);
            }
            self.kill_timer(TIMER_LIVE);
            self.s.run = RunView::Idle;
            if let Some(r) = self.engine.last_report() {
                let outcome = outcome_of(&r);
                if !self.visible() && outcome.is_problem() {
                    self.tray.notify(outcome.title(), &outcome.detail().unwrap_or_default());
                }
                self.s.last = Some(LastRun { outcome, clicks: r.clicks, elapsed_ns: r.clicking_ns });
                self.last_report = Some(r);
            }
            self.update_tray(false);
            self.set_title();
        }
        self.invalidate();
    }

    fn update_tray(&mut self, active: bool) {
        let tip = match self.s.run {
            RunView::Running { clicks, .. } => {
                format!("MyClicker: clicking ({} clicks)", myclicker_core::units::group_thousands(clicks))
            }
            RunView::Idle => "MyClicker".to_string(),
            _ => "MyClicker: starting".to_string(),
        };
        self.tray.set_state(active, &tip);
        self.last_tip_update = Instant::now();
    }

    fn set_title(&self) {
        let t = if self.engine.is_active() { "MyClicker: clicking" } else { "MyClicker" };
        // SAFETY: our window.
        let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(t)) };
    }

    fn stop(&mut self, reason: StopReason) {
        self.engine.stop(reason);
    }

    fn diagnostics(&self) -> String {
        let mut d = String::new();
        let arch = std::env::consts::ARCH;
        d.push_str(&format!("MyClicker {} ({arch})\n", self.s.version));
        d.push_str(&format!("Windows: {}\n", platform::os_description()));
        for disp in &self.s.displays {
            d.push_str(&format!(
                "Display {}: {} x {} at ({}, {}), {}%{}\n",
                disp.number,
                disp.bounds.width(),
                disp.bounds.height(),
                disp.bounds.left,
                disp.bounds.top,
                disp.scale_percent,
                if disp.primary { ", main" } else { "" }
            ));
        }
        d.push_str(&format!(
            "Renderer: Direct2D {}, font {}\n",
            if self.gfx.software { "software" } else { "hardware" },
            self.gfx.font_family()
        ));
        d.push_str(&format!(
            "Settings: {}{}\n",
            self.s.settings_path,
            if self.s.portable { " (portable)" } else { "" }
        ));
        d.push_str(&format!(
            "Shortcuts: start/stop {} ({}), emergency {}\n",
            self.s.settings.hotkeys.start_stop.map(|k| k.to_string()).unwrap_or_else(|| "none".into()),
            if self.s.start_stop_registered { "registered" } else { "not registered" },
            self.s.settings.hotkeys.emergency_stop
        ));
        if let Some(t) = self.first_paint {
            d.push_str(&format!("Startup to first paint: {:.1} ms\n", t.as_secs_f64() * 1000.0));
        }
        match &self.last_report {
            Some(r) => {
                d.push_str(&format!(
                    "Last run: {:?}, {} clicks, {} skipped, {} failed, high-resolution timer: {}\n",
                    r.end,
                    r.clicks,
                    r.skipped,
                    r.failed,
                    if r.high_resolution_timer { "yes" } else { "no" }
                ));
                d.push_str(&format!(
                    "Lateness: p50 {}, p95 {}, p99 {}, max {}\n",
                    fmt_ms(r.lateness.p50_ns),
                    fmt_ms(r.lateness.p95_ns),
                    fmt_ms(r.lateness.p99_ns),
                    fmt_ms(r.lateness.max_ns)
                ));
                if let Some(l) = r.stop_latency_ns {
                    d.push_str(&format!("Stop latency: {}\n", fmt_ms(l)));
                }
            }
            None => d.push_str("Last run: none\n"),
        }
        d
    }

    fn apply(&mut self, e: Effect) {
        match e {
            Effect::Start => self.start(),
            Effect::Stop => self.stop(StopReason::User),
            Effect::Changed => {
                if !self.s.run.is_active() {
                    self.s.last = None;
                }
                self.mark_dirty();
            }
            Effect::ThemeChanged => self.refresh_theme(),
            Effect::TopmostChanged => self.deferred.push(Deferred::Topmost(self.s.settings.window.always_on_top)),
            Effect::Autostart(on) => match platform::set_autostart(on) {
                Ok(()) => {
                    self.s.autostart = platform::autostart_enabled();
                    let msg = if on {
                        "MyClicker will open in the notification area when you sign in"
                    } else {
                        "MyClicker won't start with Windows"
                    };
                    self.toast(msg, ToastKind::Success);
                }
                Err(e) => self.toast(format!("Couldn't change this: {e}"), ToastKind::Error),
            },
            Effect::BeginCapture(role) => {
                if self.engine.is_active() {
                    return;
                }
                if let Some(h) = &self.hotkeys {
                    let _ = h.suspend(true);
                }
                self.s.capture = Some(role);
                self.s.shortcut_msg[role_index(role)] = None;
            }
            Effect::CancelCapture => self.end_capture(),
            Effect::SetHotkey(role, hk) => self.apply_hotkey(role, hk),
            Effect::SetHold(on) => self.apply_hold(on),
            Effect::ResetSettings => self.reset_settings(),
            Effect::PickPoint => self.deferred.push(Deferred::Pick),
            Effect::CancelPick => self.deferred.push(Deferred::CancelPick),
            Effect::Import => self.deferred.push(Deferred::Import),
            Effect::Export => self.deferred.push(Deferred::Export),
            Effect::OpenSettingsFolder => self.deferred.push(Deferred::OpenFolder),
            Effect::CopyDiagnostics => {
                let text = self.diagnostics();
                if platform::clipboard_set(self.hwnd, &text) {
                    self.toast("Diagnostics copied. Nothing was sent anywhere.", ToastKind::Success);
                } else {
                    self.toast("Couldn't open the clipboard", ToastKind::Error);
                }
            }
        }
        self.invalidate();
    }

    fn import_from(&mut self, path: &std::path::Path) {
        let result = store::read_limited(path).and_then(|t| store::import_profiles(&t));
        match result {
            Ok(profiles) => match self.s.settings.profiles.import(profiles) {
                Ok(names) => {
                    self.s.reload_fields();
                    self.mark_dirty();
                    let msg = match names.len() {
                        1 => format!("Imported \"{}\"", names[0]),
                        n => format!("Imported {n} profiles"),
                    };
                    self.toast(msg, ToastKind::Success);
                }
                Err(e) => self.toast(format!("Import failed: {e}"), ToastKind::Error),
            },
            Err(e) => self.toast(format!("Import failed: {e}"), ToastKind::Error),
        }
    }

    fn export_to(&mut self, path: &std::path::Path) {
        let json = store::export_profiles(self.s.settings.profiles.all());
        match store::write_atomic(path, &json) {
            Ok(()) => {
                let n = self.s.profiles().len();
                self.toast(format!("Exported {n} profile{}", if n == 1 { "" } else { "s" }), ToastKind::Success);
            }
            Err(e) => self.toast(format!("Export failed: {e}"), ToastKind::Error),
        }
    }

    // ---- accessibility ---------------------------------------------------------------------------

    fn get_object(&mut self, wp: WPARAM, lp: LPARAM) -> Option<impl Into<LRESULT> + use<>> {
        let initial = if self.a11y_initialized {
            None
        } else {
            let (out, _) = self.frame(Event::None);
            Some(TreeUpdate {
                nodes: out.nodes,
                tree: Some(TreeInfo::new(NodeId(ROOT_ID))),
                tree_id: TreeId::ROOT,
                focus: out.a11y_focus,
            })
        };
        let mut handler = InitialTree(initial);
        let r = self.adapter.handle_wm_getobject(wp, lp, &mut handler);
        if handler.0.is_none() {
            self.a11y_initialized = true;
        }
        r
    }

    fn drain_a11y(&mut self) {
        let requests: Vec<ActionRequest> = match self.a11y_queue.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => Vec::new(),
        };
        for r in requests {
            let action = match r.action {
                accesskit::Action::Click => UiAction::Click,
                accesskit::Action::Focus => UiAction::Focus,
                accesskit::Action::Increment => UiAction::Increment,
                accesskit::Action::Decrement => UiAction::Decrement,
                accesskit::Action::Expand => UiAction::Expand,
                accesskit::Action::Collapse => UiAction::Collapse,
                accesskit::Action::SetValue => match r.data {
                    Some(ActionData::Value(v)) => UiAction::SetValue(v.to_string()),
                    Some(ActionData::NumericValue(n)) => UiAction::SetValue(n.to_string()),
                    _ => continue,
                },
                _ => continue,
            };
            self.input(Event::Action { target: r.target_node.0, action });
        }
    }

    // ---- messages ---------------------------------------------------------------------------------

    fn mouse_pos(&self, lp: LPARAM) -> crate::geom::Point {
        let (x, y) = point_from_lparam(lp);
        let s = self.scale();
        crate::geom::Point::new(x as f32 / s, y as f32 / s)
    }

    fn injected_by_us() -> bool {
        // SAFETY: reads the extra info of the message being processed.
        unsafe { GetMessageExtraInfo() }.0 as usize == EXTRA_INFO_TAG
    }

    fn show(&mut self) {
        self.deferred.push(Deferred::Show);
    }

    fn on_close(&mut self) {
        if self.s.settings.window.close_to_tray && !self.exiting {
            self.remember_position();
            self.deferred.push(Deferred::Hide);
            if !self.told_about_tray {
                self.told_about_tray = true;
                self.tray
                    .notify("MyClicker is still running", "Shortcuts keep working. Right-click this icon to quit.");
            }
        } else {
            self.quit();
        }
    }

    fn quit(&mut self) {
        self.exiting = true;
        self.engine.stop_and_wait(StopReason::Exit, Duration::from_secs(2));
        self.remember_position();
        self.save();
        self.deferred.push(Deferred::Destroy);
    }

    fn shutdown(&mut self) {
        for t in 1..self.timers.len() {
            self.kill_timer(t);
        }
        if let Some(p) = self.picker.take() {
            picker::cancel(p);
        }
        self.engine.stop_and_wait(StopReason::Exit, Duration::from_secs(2));
        self.save();
        self.tray.remove();
        self.free_window_icons();
        // SAFETY: paired with the registration in `new`.
        let _ = unsafe { WTSUnRegisterSessionNotification(self.hwnd) };
    }

    fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                self.paint();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_SIZE => {
                let (w, h) = self.client_size();
                if w > 0 && h > 0 {
                    self.gfx.resize(w, h);
                    self.invalidate();
                }
                None
            }
            WM_DPICHANGED => {
                self.dpi = (loword(wp.0)).max(96);
                self.gfx.set_dpi(self.dpi);
                self.tray.load_icons(self.dpi);
                self.set_window_icons();
                // SAFETY: lParam points to the suggested RECT for this message.
                let r = unsafe { *(lp.0 as *const RECT) };
                self.deferred.push(Deferred::SetPos {
                    x: r.left,
                    y: r.top,
                    w: r.right - r.left,
                    h: r.bottom - r.top,
                    move_: true,
                });
                self.fit_window();
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if Self::injected_by_us() {
                    return Some(LRESULT(0));
                }
                self.mem.mouse = Some(self.mouse_pos(lp));
                if !self.tracking_mouse {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: struct with size set.
                    self.tracking_mouse = unsafe { TrackMouseEvent(&mut t) }.is_ok();
                }
                self.input(Event::MouseMove);
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.tracking_mouse = false;
                self.mem.mouse = None;
                self.kill_timer(TIMER_TIP);
                if self.last_hot.is_some() {
                    self.last_hot = None;
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                // Ignore our own synthetic clicks so clicking at the pointer
                // never presses MyClicker's own buttons.
                if Self::injected_by_us() {
                    return Some(LRESULT(0));
                }
                // SAFETY: our window.
                unsafe { SetCapture(self.hwnd) };
                let p = self.mouse_pos(lp);
                self.input(Event::MouseDown(p));
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                if Self::injected_by_us() {
                    return Some(LRESULT(0));
                }
                // SAFETY: releasing our own capture.
                let _ = unsafe { ReleaseCapture() };
                let p = self.mouse_pos(lp);
                self.input(Event::MouseUp(p));
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
                let (sx, sy) = point_from_lparam(lp);
                let mut p = POINT { x: sx, y: sy };
                // SAFETY: our window.
                let _ = unsafe { ScreenToClient(self.hwnd, &mut p) };
                let s = self.scale();
                let pos = crate::geom::Point::new(p.x as f32 / s, p.y as f32 / s);
                self.input(Event::Wheel { pos, delta: f32::from(delta) / 120.0 * 48.0 });
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let key = wp.0 as u16;
                if self.s.capture.is_some() {
                    self.capture_key(key);
                } else {
                    self.input(Event::Key { vk: key, mods: ui_mods() });
                }
                Some(LRESULT(0))
            }
            WM_SYSKEYDOWN => {
                if self.s.capture.is_some() {
                    self.capture_key(wp.0 as u16);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_CHAR => {
                let unit = wp.0 as u16;
                if self.s.capture.is_some() {
                    return Some(LRESULT(0));
                }
                let c = if (0xD800..0xDC00).contains(&unit) {
                    self.high_surrogate = Some(unit);
                    return Some(LRESULT(0));
                } else if (0xDC00..0xE000).contains(&unit) {
                    match self.high_surrogate.take() {
                        Some(hi) => char::decode_utf16([hi, unit]).next().and_then(Result::ok),
                        None => None,
                    }
                } else {
                    char::from_u32(u32::from(unit))
                };
                if let Some(c) = c
                    && !c.is_control()
                {
                    self.input(Event::Char(c));
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if loword(lp.0 as usize) == HTCLIENT {
                    let id = if self.cursor == Cursor::Text { IDC_IBEAM } else { IDC_ARROW };
                    // SAFETY: system cursors.
                    unsafe {
                        if let Ok(c) = LoadCursorW(None, id) {
                            SetCursor(Some(c));
                        }
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                if let Some(ev) = self.adapter.update_window_focus_state(msg == WM_SETFOCUS) {
                    self.deferred.push(Deferred::Raise(ev));
                }
                if msg == WM_KILLFOCUS && self.s.capture.is_some() {
                    self.end_capture();
                }
                self.invalidate();
                None
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_ANIM => self.invalidate(),
                    TIMER_LIVE => {
                        self.sync_run();
                        if self.last_tip_update.elapsed() >= Duration::from_secs(1) {
                            self.update_tray(true);
                        }
                        self.invalidate();
                    }
                    TIMER_TIP => {
                        self.kill_timer(TIMER_TIP);
                        self.invalidate();
                    }
                    TIMER_SAVE => self.save(),
                    TIMER_CARET => {
                        if self.caret_last_activity.elapsed() > Duration::from_secs(10) {
                            self.mem.caret_visible = true;
                            self.kill_timer(TIMER_CARET);
                        } else {
                            self.mem.caret_visible = !self.mem.caret_visible;
                        }
                        self.invalidate();
                    }
                    TIMER_TOAST => {
                        let expired = self.s.toast.as_ref().is_none_or(|t| Instant::now() >= t.until);
                        if expired {
                            self.s.toast = None;
                            self.kill_timer(TIMER_TOAST);
                            self.invalidate();
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_ENGINE => {
                self.on_engine(wp.0);
                Some(LRESULT(0))
            }
            WM_HOTKEY_EVENT => {
                if wp.0 == 0 && !self.engine.is_active() {
                    if self.s.capture.is_none() && self.s.picking.is_none() {
                        self.start_from_shortcut();
                    }
                } else {
                    self.sync_run();
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_A11Y => {
                self.drain_a11y();
                Some(LRESULT(0))
            }
            WM_ACTIVATE_INSTANCE => {
                self.show();
                Some(LRESULT(0))
            }
            WM_TRAY => {
                let event = loword(lp.0 as usize);
                const NIN_SELECT: u32 = 0x400;
                const NIN_KEYSELECT: u32 = 0x401;
                match event {
                    NIN_SELECT | NIN_KEYSELECT => {
                        if self.visible() {
                            self.deferred.push(Deferred::Hide);
                        } else {
                            self.show();
                        }
                    }
                    e if e == WM_CONTEXTMENU || e == WM_RBUTTONUP => {
                        let (x, y) = point_from_lparam(LPARAM(wp.0 as isize));
                        self.deferred.push(Deferred::TrayMenu(POINT { x, y }));
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_PICK_MOVE => {
                if self.s.picking.is_some() {
                    self.s.picking = Some(Some((wp.0 as isize as i32, lp.0 as i32)));
                    self.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_PICK_DONE | WM_PICK_CANCEL => {
                self.picker = None;
                if self.s.picking.take().is_some() && msg == WM_PICK_DONE {
                    let (x, y) = (wp.0 as isize as i32, lp.0 as i32);
                    *self.s.fields.get_mut(FieldKey::X) = x.to_string();
                    *self.s.fields.get_mut(FieldKey::Y) = y.to_string();
                    self.s.apply_field(FieldKey::X);
                    self.s.apply_field(FieldKey::Y);
                    self.s.click_mut().location.mode = LocationMode::Fixed;
                    self.s.last = None;
                    self.refresh_displays();
                    self.mark_dirty();
                }
                self.show();
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_WTSSESSION_CHANGE => {
                // Lock (7), console/remote disconnect (2, 4), logoff (6).
                if matches!(wp.0, 2 | 4 | 6 | 7) {
                    self.stop(StopReason::SessionChange);
                }
                None
            }
            WM_POWERBROADCAST => {
                const PBT_APMSUSPEND: usize = 4;
                if wp.0 == PBT_APMSUSPEND {
                    self.stop(StopReason::Suspend);
                    self.save();
                }
                Some(LRESULT(1))
            }
            WM_DISPLAYCHANGE => {
                self.refresh_displays();
                if self.engine.is_active() && self.s.click().location.mode == LocationMode::Fixed {
                    self.stop(StopReason::DisplayChanged);
                }
                self.fit_window();
                self.invalidate();
                None
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                self.refresh_theme();
                None
            }
            WM_EXITSIZEMOVE => {
                self.remember_position();
                None
            }
            WM_CLOSE => {
                self.on_close();
                Some(LRESULT(0))
            }
            WM_QUERYENDSESSION => {
                self.stop(StopReason::Exit);
                self.remember_position();
                self.save();
                Some(LRESULT(1))
            }
            WM_ENDSESSION => {
                // ENDSESSION_CLOSEAPP: Restart Manager (an installer or
                // updater) asks this app alone to exit, so it must actually
                // quit. For a real shutdown, Windows ends the process itself.
                const ENDSESSION_CLOSEAPP: isize = 0x1;
                if wp.0 != 0 {
                    if lp.0 & ENDSESSION_CLOSEAPP != 0 {
                        self.quit();
                    } else {
                        self.engine.stop_and_wait(StopReason::Exit, Duration::from_secs(1));
                        self.save();
                    }
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                self.shutdown();
                // SAFETY: ends the message loop.
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            WM_SYNC => {
                let (w, h) = self.client_size();
                self.gfx.resize(w, h);
                // SAFETY: plain query.
                let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
                if dpi != self.dpi {
                    self.dpi = dpi;
                    self.gfx.set_dpi(dpi);
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            m if m == self.taskbar_created && m != 0 => {
                self.tray.re_add();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

fn run_deferred(shared: &Shared, hwnd: HWND, list: Vec<Deferred>) {
    for d in list {
        // SAFETY (all arms): Win32 calls on our own windows, made while the
        // app state is not borrowed, so re-entrant messages are handled normally.
        unsafe {
            match d {
                Deferred::SetPos { x, y, w, h, move_ } => {
                    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
                    if !move_ {
                        flags |= SWP_NOMOVE;
                    }
                    let _ = SetWindowPos(hwnd, None, x, y, w, h, flags);
                }
                Deferred::Show => {
                    let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
                    let _ = SetForegroundWindow(hwnd);
                }
                Deferred::Hide => {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    if let Ok(mut app) = shared.app.try_borrow_mut() {
                        app.gfx.release_target();
                    }
                }
                Deferred::Destroy => {
                    let _ = DestroyWindow(hwnd);
                }
                Deferred::Topmost(on) => {
                    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
                    let _ = SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                Deferred::Import => {
                    if let Some(p) = platform::open_file_dialog(hwnd)
                        && let Ok(mut app) = shared.app.try_borrow_mut()
                    {
                        app.import_from(&p);
                    }
                }
                Deferred::Export => {
                    if let Some(p) = platform::save_file_dialog(hwnd, "MyClicker profiles.json")
                        && let Ok(mut app) = shared.app.try_borrow_mut()
                    {
                        app.export_to(&p);
                    }
                }
                Deferred::OpenFolder => {
                    let dir = shared.app.try_borrow().ok().and_then(|a| a.paths.as_ref().map(|p| p.dir.clone()));
                    if let Some(dir) = dir {
                        let _ = std::fs::create_dir_all(&dir);
                        platform::open_folder(&dir);
                    }
                }
                Deferred::Pick => {
                    if let Some(p) = picker::start(hwnd)
                        && let Ok(mut app) = shared.app.try_borrow_mut()
                    {
                        app.picker = Some(p);
                        app.s.picking = Some(None);
                        app.invalidate();
                    }
                }
                Deferred::CancelPick => {
                    let p = shared.app.try_borrow_mut().ok().and_then(|mut a| {
                        a.s.picking = None;
                        a.invalidate();
                        a.picker.take()
                    });
                    if let Some(p) = p {
                        picker::cancel(p);
                    }
                }
                Deferred::TrayMenu(at) => {
                    let info = shared.app.try_borrow().ok().map(|a| {
                        (
                            a.engine.is_active(),
                            a.s.can_start(),
                            a.s.settings
                                .hotkeys
                                .start_stop
                                .filter(|_| a.s.start_stop_registered)
                                .map(|k| k.to_string()),
                        )
                    });
                    if let Some((running, can_start, key)) = info {
                        let cmd = tray::show_menu(hwnd, at, running, can_start, key.as_deref());
                        if let Some(cmd) = cmd
                            && let Ok(mut app) = shared.app.try_borrow_mut()
                        {
                            match tray::action_for(cmd, app.engine.is_active()) {
                                Some(tray::TrayAction::Open) => app.show(),
                                Some(tray::TrayAction::Start) => app.start(),
                                Some(tray::TrayAction::Stop) => app.stop(StopReason::User),
                                Some(tray::TrayAction::Quit) => app.quit(),
                                None => {}
                            }
                            let more = std::mem::take(&mut app.deferred);
                            drop(app);
                            run_deferred(shared, hwnd, more);
                        }
                    }
                }
                Deferred::Raise(events) => events.raise(),
            }
        }
    }
}

/// The main window procedure.
pub extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: user data is either 0 or a pointer to `Shared` owned by `main`,
    // which outlives the window.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Shared;
    if ptr.is_null() {
        // SAFETY: default handling.
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // SAFETY: see above.
    let shared = unsafe { &*ptr };
    if msg == WM_GETOBJECT {
        let r = match shared.app.try_borrow_mut() {
            Ok(mut app) => app.get_object(wp, lp),
            Err(_) => None,
        };
        // The UIA call behind `into()` may send nested WM_GETOBJECT; the app is not borrowed now.
        return match r {
            Some(r) => r.into(),
            // SAFETY: default handling.
            None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        };
    }
    let (result, deferred) = match shared.app.try_borrow_mut() {
        Ok(mut app) => {
            let r = app.handle(msg, wp, lp);
            (r, std::mem::take(&mut app.deferred))
        }
        Err(_) => {
            shared.missed.set(true);
            (None, Vec::new())
        }
    };
    run_deferred(shared, hwnd, deferred);
    if shared.missed.get()
        && msg != WM_NCDESTROY
        && let Ok(app) = shared.app.try_borrow()
    {
        shared.missed.set(false);
        if !app.exiting {
            // SAFETY: posting to our own window.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_SYNC, WPARAM(0), LPARAM(0)) };
        }
    }
    match result {
        Some(r) => r,
        // SAFETY: default handling.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
