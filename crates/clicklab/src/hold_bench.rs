//! Hold to click on the real MyClicker.exe with real F6 presses: in front of
//! normal windows, and with a window running as administrator in front.
//!
//! Windows hides some input from a normal program while an administrator
//! window is in front, so the second part needs both sides at once. ClickLab
//! itself runs as administrator there. It starts MyClicker, and a second
//! click target, with the rights of a normal program.

use crate::app_bench::{AppBench, F24, combo, main_window_of, press_combo};
use crate::engine_bench::any_button_held;
use crate::report::{Section, summary_json, summary_line};
use crate::target::{Kind, Target};
use myclicker_core::hotkey::{Hotkey, Mods};
use myclicker_core::stats::{fmt_ms, summarize};
use serde_json::json;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Security::{
    CreateRestrictedToken, CreateWellKnownSid, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
    LUA_TOKEN, PSID, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel, WinMediumLabelSid,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_F6, VK_F8, VK_F22, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, PostMessageW,
    SetForegroundWindow, WM_CLOSE, WindowFromPoint,
};
use windows::core::{PCWSTR, PWSTR, w};

/// How late a press may still arrive after the key is released.
const LATE: Duration = Duration::from_millis(20);
/// How long to watch for stray clicks after each release.
const WATCH: Duration = Duration::from_millis(250);
/// Integrity level of a program running as administrator.
const HIGH: u32 = 0x3000;
const MEDIUM: u32 = 0x2000;

fn key(vk: VIRTUAL_KEY, up: bool) {
    // SAFETY: plain lookup, then one well-formed keyboard input.
    unsafe {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) as u16,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

/// The performance counter in nanoseconds: the same clock in every process.
fn clock_ns() -> i128 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: out-pointers to locals.
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    i128::from(c) * 1_000_000_000 / i128::from(f.max(1))
}

/// A process this harness started, and may therefore close.
struct Proc {
    handle: OwnedHandle,
    pid: u32,
}

impl Proc {
    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    fn start(exe: &Path, args: &[&str]) -> Result<Proc, String> {
        let c = Command::new(exe).args(args).spawn().map_err(|e| format!("could not start {}: {e}", exe.display()))?;
        let pid = c.id();
        Ok(Proc { handle: c.into(), pid })
    }

    /// Starts a program with the rights of a normal program, although
    /// ClickLab runs as administrator.
    fn start_normal(exe: &Path, args: &[&str]) -> Result<Proc, String> {
        let token = normal_token().map_err(|e| format!("token: {e}"))?;
        let app: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        let mut line = format!("\"{}\"", exe.display());
        for a in args {
            line.push_str(&format!(" \"{a}\""));
        }
        let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();
        let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: zero-terminated buffers that outlive the call; the returned
        // handles are owned from here on.
        unsafe {
            CreateProcessAsUserW(
                Some(HANDLE(token.as_raw_handle())),
                PCWSTR(app.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                PROCESS_CREATION_FLAGS(0),
                None,
                None,
                &si,
                &mut pi,
            )
            .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
            drop(OwnedHandle::from_raw_handle(pi.hThread.0));
            Ok(Proc { handle: OwnedHandle::from_raw_handle(pi.hProcess.0), pid: pi.dwProcessId })
        }
    }

    fn exited(&self, wait: Duration) -> bool {
        // SAFETY: valid process handle.
        unsafe { WaitForSingleObject(self.raw(), wait.as_millis() as u32) == WAIT_OBJECT_0 }
    }

    fn end(&self) {
        // SAFETY: a process this harness started.
        let _ = unsafe { TerminateProcess(self.raw(), 1) };
    }

    /// Closes MyClicker as its title bar button would.
    fn close(self) -> Result<u32, String> {
        if let Some(h) = main_window_of(self.pid) {
            // SAFETY: a window of the process this harness started.
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        if !self.exited(Duration::from_secs(5)) {
            self.end();
            return Err("MyClicker did not exit within 5 s of WM_CLOSE".into());
        }
        let mut code = 0;
        // SAFETY: valid process handle and out-pointer.
        let _ = unsafe { GetExitCodeProcess(self.raw(), &mut code) };
        Ok(code)
    }
}

/// This process's own rights, reduced to those of a normal program.
fn normal_token() -> windows::core::Result<OwnedHandle> {
    let mut own = HANDLE::default();
    let mut cut = HANDLE::default();
    let mut sid = [0u32; 17];
    let mut len = std::mem::size_of_val(&sid) as u32;
    // SAFETY: out-pointers to locals; handles are owned as soon as they exist;
    // the SID buffer is large enough for any SID and outlives its use.
    unsafe {
        let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
        OpenProcessToken(GetCurrentProcess(), access, &mut own)?;
        let own = OwnedHandle::from_raw_handle(own.0);
        CreateRestrictedToken(HANDLE(own.as_raw_handle()), LUA_TOKEN, None, None, None, &mut cut)?;
        let cut = OwnedHandle::from_raw_handle(cut.0);
        let psid = PSID(sid.as_mut_ptr().cast());
        CreateWellKnownSid(WinMediumLabelSid, None, Some(psid), &mut len)?;
        // 0x20 is SE_GROUP_INTEGRITY.
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: psid, Attributes: 0x20 } };
        SetTokenInformation(
            HANDLE(cut.as_raw_handle()),
            TokenIntegrityLevel,
            (&raw const label).cast(),
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + len,
        )?;
        Ok(cut)
    }
}

/// Integrity level of a process: 0x2000 for a normal one, 0x3000 as administrator.
fn integrity(process: HANDLE) -> u32 {
    let mut token = HANDLE::default();
    let mut buf = [0u64; 16];
    let mut len = 0;
    // SAFETY: the buffer is aligned and large enough for the label and its
    // SID; it is read only if the call succeeded.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_err() {
            return 0;
        }
        let token = OwnedHandle::from_raw_handle(token.0);
        let size = std::mem::size_of_val(&buf) as u32;
        let p = buf.as_mut_ptr().cast::<core::ffi::c_void>();
        if GetTokenInformation(HANDLE(token.as_raw_handle()), TokenIntegrityLevel, Some(p), size, &mut len).is_err() {
            return 0;
        }
        let sid = (*p.cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        *GetSidSubAuthority(sid, u32::from(*GetSidSubAuthorityCount(sid)).saturating_sub(1))
    }
}

/// A click target in a second ClickLab process with normal rights. It writes
/// what it receives to a file, with times on the shared clock.
struct Feed {
    proc: Proc,
    file: PathBuf,
    read: std::cell::Cell<usize>,
    /// Key changes a normal program saw since the last call of `take`.
    keys: std::cell::RefCell<Vec<(Instant, String)>>,
    hwnd: HWND,
    at: (i32, i32),
}

const FEED_W: i32 = 360;
const FEED_H: i32 = 200;

/// The other side of [`Feed`]: `clicklab target-feed FILE X Y`.
pub fn run_feed(file: &Path, x: i32, y: i32) -> i32 {
    use std::io::Write;
    let Ok(mut out) = std::fs::File::create(file) else { return 1 };
    let target = Target::open(x, y, FEED_W, FEED_H);
    let (clock, instant) = (clock_ns(), Instant::now());
    let mut keys = None;
    // Ends by itself should the ClickLab that started it be gone.
    while instant.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(5));
        let mut text = String::new();
        // How a normal program sees the keys, for explaining failures.
        // SAFETY: plain state queries.
        let now = [VK_F6, VK_MENU].map(|k| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0);
        if keys.replace(now) != Some(now) {
            let word = |down| if down { "down" } else { "up" };
            text.push_str(&format!("{} K F6 {}, Alt {}\n", clock_ns(), word(now[0]), word(now[1])));
        }
        for e in target.take() {
            let ns = clock + e.at.saturating_duration_since(instant).as_nanos() as i128;
            text.push_str(&format!("{ns} {}\n", if e.kind.is_down() { 'D' } else { 'U' }));
        }
        if !text.is_empty() && out.write_all(text.as_bytes()).is_err() {
            return 1;
        }
    }
    0
}

impl Feed {
    fn open(file: PathBuf, x: i32, y: i32) -> Result<Feed, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&file);
        let path = file.to_string_lossy().into_owned();
        let proc = Proc::start_normal(&me, &["target-feed", &path, &x.to_string(), &y.to_string()])?;
        let t = Instant::now();
        let hwnd = loop {
            if let Some(h) = feed_window(proc.pid) {
                break h;
            }
            if t.elapsed() > Duration::from_secs(5) {
                proc.end();
                return Err("the normal click target did not open".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        Ok(Feed {
            proc,
            file,
            read: std::cell::Cell::new(0),
            keys: Default::default(),
            hwnd,
            at: (x + FEED_W / 2, y + FEED_H / 2),
        })
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.proc.end();
    }
}

fn feed_window(pid: u32) -> Option<HWND> {
    let mut after = None;
    // SAFETY: plain top-level window enumeration by class name.
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("MyClicker.ClickLab"), None) } {
        let mut owner = 0u32;
        // SAFETY: window handle and out-pointer.
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if owner == pid {
            return Some(h);
        }
        after = Some(h);
    }
    None
}

/// Where clicks are counted.
enum Seen<'a> {
    Here(&'a Target),
    There(&'a Feed),
}

impl Seen<'_> {
    fn window(&self) -> HWND {
        match self {
            Seen::Here(t) => t.hwnd(),
            Seen::There(f) => f.hwnd,
        }
    }

    fn at(&self) -> (i32, i32) {
        match self {
            Seen::Here(t) => t.center(),
            Seen::There(f) => f.at,
        }
    }

    fn uncovered(&self) -> bool {
        let (x, y) = self.at();
        // SAFETY: plain queries.
        unsafe {
            let h = WindowFromPoint(POINT { x, y });
            !h.is_invalid() && GetAncestor(h, GA_ROOT) == self.window()
        }
    }

    /// The key changes that belong to the last `take`, relative to `t`.
    fn keys(&self, t: Instant) -> String {
        let Seen::There(f) = self else { return String::new() };
        let ms = |at: Instant| at.saturating_duration_since(t).as_secs_f64() * 1e3;
        f.keys.borrow().iter().map(|(at, k)| format!("[{:.0} ms: {k}]", ms(*at))).collect::<Vec<_>>().join(" ")
    }

    /// Button messages received since the last call: when, and whether down.
    fn take(&self) -> Vec<(Instant, bool)> {
        match self {
            Seen::Here(t) => t.take().iter().map(|e| (e.at, e.kind != Kind::LeftUp)).collect(),
            Seen::There(f) => {
                let text = std::fs::read_to_string(&f.file).unwrap_or_default();
                let end = text.rfind('\n').map_or(0, |i| i + 1);
                let new = text.get(f.read.get()..end).unwrap_or_default();
                f.read.set(end);
                let (clock, now) = (clock_ns(), Instant::now());
                let mut keys = f.keys.borrow_mut();
                keys.clear();
                new.lines()
                    .filter_map(|l| {
                        let (ns, kind) = l.split_once(' ')?;
                        let ago = u64::try_from(clock - ns.parse::<i128>().ok()?).ok()?;
                        let at = now.checked_sub(Duration::from_nanos(ago))?;
                        if let Some(k) = kind.strip_prefix("K ") {
                            keys.push((at, k.to_string()));
                            return None;
                        }
                        Some((at, kind == "D"))
                    })
                    .collect()
            }
        }
    }
}

/// Brings a window to the front. With `alt`, after a tap of Alt, much as
/// Alt+Tab does it.
fn to_front(h: HWND, alt: bool) -> bool {
    if alt {
        key(VK_MENU, false);
        key(VK_MENU, true);
    }
    for _ in 0..20 {
        // SAFETY: windows that belong to this test.
        unsafe {
            let _ = SetForegroundWindow(h);
            if GetForegroundWindow() == h {
                return true;
            }
        }
        // Windows lets the program that sent the latest input change windows.
        // F22 stands for any key here: nothing uses it.
        key(VK_F22, false);
        key(VK_F22, true);
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn title(h: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: reads a window title into a local buffer.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap_or(0)])
}

/// What the running MyClicker says in its title: clicking or not.
fn app_title() -> String {
    // SAFETY: plain window lookup.
    unsafe { FindWindowExW(None, None, w!("MyClicker.Main"), None) }.map(title).unwrap_or_default()
}

/// The title of the window in front, and which process owns it.
fn in_front() -> String {
    let mut pid = 0u32;
    // SAFETY: plain queries.
    let h = unsafe {
        let h = GetForegroundWindow();
        GetWindowThreadProcessId(h, Some(&mut pid));
        h
    };
    format!("\"{}\" ({pid})", title(h))
}

/// What one press of F6 caused.
struct Hold {
    /// Presses received while the key was down, and the last of them.
    during: usize,
    lasted: Duration,
    /// Presses received after the release, and how late the last one was.
    late: usize,
    latest: Duration,
    ok: bool,
    /// What was in front and what the app said at the release, for failures.
    notes: String,
}

/// Holds F6 for `ms`, repeating like a real keyboard, with `midway` called
/// halfway, and watches what arrives.
fn hold(seen: &Seen, ms: u64, mut midway: impl FnMut()) -> Hold {
    let _ = seen.take();
    let length = Duration::from_millis(ms);
    let t = Instant::now();
    key(VK_F6, false);
    let mut repeat = Duration::from_millis(250);
    let mut half = false;
    while t.elapsed() < length {
        if !half && t.elapsed() >= length / 2 {
            half = true;
            midway();
        }
        if t.elapsed() >= repeat {
            key(VK_F6, false);
            repeat += Duration::from_millis(33);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let notes = format!("in front: {}, app: \"{}\"", in_front(), app_title());
    let up = Instant::now();
    key(VK_F6, true);
    std::thread::sleep(WATCH);
    let ev = seen.take();
    let downs: Vec<Instant> = ev.iter().filter(|e| e.1).map(|e| e.0).collect();
    let after: Vec<&Instant> = downs.iter().filter(|d| **d >= up).collect();
    let latest = after.last().map(|d| d.duration_since(up)).unwrap_or_default();
    let released = ev.len() == 2 * downs.len() && !any_button_held();
    Hold {
        during: downs.len() - after.len(),
        lasted: downs.iter().rfind(|d| **d < up).map(|d| d.duration_since(t)).unwrap_or_default(),
        late: after.len(),
        latest,
        ok: latest < LATE && released,
        notes: format!("{notes}; keys: {}", seen.keys(t)),
    }
}

/// Reports a set of holds. `full`: clicking must have lasted until the release.
fn judge(s: &mut Section, name: &str, holds: &[(u64, Hold)], full: bool) {
    let n = holds.len();
    let during: usize = holds.iter().map(|h| h.1.during).sum();
    let late: usize = holds.iter().map(|h| h.1.late).sum();
    let latest = holds.iter().map(|h| h.1.latest).max().unwrap_or_default();
    let early =
        holds.iter().filter(|(ms, h)| h.lasted + Duration::from_millis(60) < Duration::from_millis(*ms)).count();
    let bad = holds.iter().filter(|h| !h.1.ok).count();
    s.line(format!(
        "{name}: {n} holds, {during} clicks while held; {early} stopped before the release; {late} click(s) arrived after a release, the last {} after it",
        fmt_ms(latest.as_nanos() as u64)
    ));
    s.check(bad == 0, format!("{name}: never clicked on after the release, no button left held"));
    if full {
        for (i, (ms, h)) in holds.iter().enumerate() {
            if h.lasted + Duration::from_millis(60) < Duration::from_millis(*ms) {
                s.line(format!(
                    "  hold {}: {ms} ms, {} clicks, the last {} after the press; {}",
                    i + 1,
                    h.during,
                    fmt_ms(h.lasted.as_nanos() as u64),
                    h.notes
                ));
            }
        }
        s.check(early == 0 && holds.iter().all(|h| h.1.during > 0), format!("{name}: clicked until the release"));
    }
    s.set(
        name,
        json!({ "holds": n, "clicks": during, "stopped_early": early, "late": late, "latest_ns": latest.as_nanos() as u64, "failed": bad }),
    );
}

const LENGTHS: [u64; 5] = [120, 200, 320, 450, 650];

fn series(
    s: &mut Section,
    b: &AppBench,
    seen: &Seen,
    (name, n, full): (&str, usize, bool),
    mut before: impl FnMut() -> Result<(), String>,
    mut midway: impl FnMut(),
) -> Result<(), String> {
    let mut holds = Vec::new();
    for i in 0..n {
        b.abort.check()?;
        before()?;
        if !seen.uncovered() {
            return Err("something covers the target; not clicking".into());
        }
        let ms = LENGTHS[i % LENGTHS.len()];
        let h = hold(seen, ms, &mut midway);
        let ok = h.ok;
        holds.push((ms, h));
        if !ok {
            // Whatever went wrong must not keep clicking.
            press_combo(F24);
            break;
        }
    }
    judge(s, name, &holds, full);
    Ok(())
}

fn start_app(b: &AppBench, at: (i32, i32), hold: bool, normal: bool, emergency: Hotkey) -> Result<Proc, String> {
    let dir = b.settings_dir("hold");
    b.write_settings_with(&dir, Some(at), |st| {
        st.hotkeys.start_stop = Some(Hotkey::DEFAULT_START_STOP);
        st.hotkeys.emergency_stop = emergency;
        st.hotkeys.hold = hold;
    });
    let dir = dir.to_string_lossy().into_owned();
    let args = ["--settings-dir", dir.as_str()];
    let app = if normal { Proc::start_normal(&b.exe, &args)? } else { Proc::start(&b.exe, &args)? };
    let t = Instant::now();
    while main_window_of(app.pid).is_none() {
        if t.elapsed() > Duration::from_secs(5) {
            app.end();
            return Err("MyClicker window did not appear".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // The first start with another token takes a while on the test machine.
    std::thread::sleep(Duration::from_secs(if normal { 4 } else { 1 }));
    Ok(app)
}

fn finish(s: &mut Section, app: Proc, r: Result<(), String>) -> Result<(), String> {
    key(VK_F6, true);
    let closed = app.close();
    r?;
    let code = closed?;
    s.check(code == 0, format!("closed cleanly, exit code {code}"));
    Ok(())
}

/// F6 held, tapped, and overruled by the emergency key.
pub fn normal(b: &AppBench) -> Result<Section, String> {
    let mut s = Section::new("Hold to click (real app, real F6)");
    let seen = Seen::Here(b.target);
    let app = start_app(b, seen.at(), true, false, combo(F24))?;
    let r = normal_cases(b, &mut s, &seen);
    finish(&mut s, app, r)?;
    Ok(s)
}

fn normal_cases(b: &AppBench, s: &mut Section, seen: &Seen) -> Result<(), String> {
    series(s, b, seen, ("F6 held", 30, true), || Ok(()), || {})?;

    // A tap may be over before the first click; it must never leave a run.
    let mut taps = Vec::new();
    for i in 0..40u64 {
        b.abort.check()?;
        taps.push((i % 4, hold(seen, i % 4 * 5, || {})));
    }
    let ended: Vec<u64> = taps.iter().filter(|t| t.1.late > 0).map(|t| t.1.latest.as_nanos() as u64).collect();
    if !ended.is_empty() {
        s.line(summary_line("Last click after a quick tap", &summarize(&ended)));
        s.set("tap_latest", summary_json(&summarize(&ended)));
    }
    judge(s, "F6 tapped (0 to 15 ms)", &taps, false);

    // The emergency key ends the run although F6 stays down. A keyboard
    // repeats only the key pressed last, so F6 is then silent; remapping
    // tools may go on repeating it.
    for (repeats, name) in [(false, "F6 stays down"), (true, "F6 stays down and repeats")] {
        let (mut bad, mut worst) = (0, Duration::ZERO);
        for _ in 0..10 {
            b.abort.check()?;
            let _ = seen.take();
            key(VK_F6, false);
            std::thread::sleep(Duration::from_millis(200));
            let t = Instant::now();
            press_combo(F24);
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(33));
                if repeats {
                    key(VK_F6, false);
                }
            }
            key(VK_F6, true);
            std::thread::sleep(Duration::from_millis(50));
            let downs: Vec<Instant> = seen.take().iter().filter(|e| e.1).map(|e| e.0).collect();
            let before = downs.iter().any(|d| *d < t);
            let latest = downs.last().map(|d| d.saturating_duration_since(t)).unwrap_or_default();
            worst = worst.max(latest);
            bad += usize::from(!before || latest >= LATE || any_button_held());
        }
        s.check(
            bad == 0,
            format!(
                "emergency key while {name}: stopped for good {} of 10 times, last click {} after the key",
                10 - bad,
                fmt_ms(worst.as_nanos() as u64)
            ),
        );
    }
    series(s, b, seen, ("F6 held again afterwards", 5, true), || Ok(()), || {})
}

/// One way to end a run that was started with F6 and is not held.
#[derive(Clone, Copy)]
struct Stop {
    name: &'static str,
    admin: bool,
    /// The key pressed to stop, and for how long. None: nothing is pressed.
    press: Option<(VIRTUAL_KEY, u64)>,
    /// Press an unrelated key first.
    other_first: bool,
}

const STOPS: [Stop; 7] = {
    const fn stop(name: &'static str, admin: bool, press: Option<(VIRTUAL_KEY, u64)>, other_first: bool) -> Stop {
        Stop { name, admin, press, other_first }
    }
    [
        stop("no key, administrator window", true, None, false),
        stop("F6, normal window", false, Some((VK_F6, 60)), false),
        stop("emergency key F8, normal window", false, Some((VK_F8, 60)), false),
        stop("F6, administrator window", true, Some((VK_F6, 60)), false),
        stop("F6 as a 0 ms tap, administrator window", true, Some((VK_F6, 0)), false),
        stop("F6 after another key, administrator window", true, Some((VK_F6, 60)), true),
        stop("emergency key F8, administrator window", true, Some((VK_F8, 60)), false),
    ]
};

fn press(vk: VIRTUAL_KEY, ms: u64) {
    key(vk, false);
    std::thread::sleep(Duration::from_millis(ms));
    key(vk, true);
}

fn stop_series(s: &mut Section, b: &AppBench, seen: &Seen, stop: Stop, front: HWND, main: HWND) -> Result<(), String> {
    const TRIALS: usize = 8;
    let show = |h: HWND| if to_front(h, false) { Ok(()) } else { Err("could not bring a test window to the front") };
    let running = || title(main) != "MyClicker";
    let (mut started, mut behind, mut stopped, mut back) = (0, 0, 0, 0);
    for _ in 0..TRIALS {
        b.abort.check()?;
        show(seen.window())?;
        let _ = seen.take();
        press(VK_F6, 60);
        std::thread::sleep(Duration::from_millis(150));
        started += usize::from(seen.take().iter().any(|e| e.1) && running());
        show(front)?;
        std::thread::sleep(Duration::from_millis(50));
        let _ = seen.take();
        std::thread::sleep(Duration::from_millis(100));
        behind += seen.take().iter().filter(|e| e.1).count();
        if stop.other_first {
            press(VK_F22, 30);
        }
        if let Some((vk, ms)) = stop.press {
            press(vk, ms);
        }
        std::thread::sleep(Duration::from_millis(60));
        stopped += usize::from(!running());
        let _ = seen.take();
        show(seen.window())?;
        std::thread::sleep(WATCH);
        back += seen.take().iter().filter(|e| e.1).count();
        // Ready for the next round, whatever happened.
        press(VK_F8, 30);
        std::thread::sleep(Duration::from_millis(60));
        if running() || any_button_held() {
            return Err(format!("{}: MyClicker kept running", stop.name));
        }
    }
    s.line(format!(
        "stop with {}: {started} of {TRIALS} runs started, {behind} clicks before the key, {stopped} stopped by it, {back} clicks once the normal window was back",
        stop.name
    ));
    if stop.press.is_none() {
        s.check(
            started == TRIALS && stopped == 0 && back > 0,
            "a run that isn't stopped goes on, so these checks mean something",
        );
    } else {
        s.check(
            started == TRIALS && stopped == TRIALS && back == 0,
            format!("{}: ended the run every time", stop.name),
        );
    }
    s.set(stop.name, json!({ "runs": TRIALS, "started": started, "stopped": stopped, "clicks_behind": behind, "clicks_after": back }));
    Ok(())
}

/// The same with a window running as administrator in front.
pub fn with_admin_window(b: &AppBench) -> Result<Section, String> {
    let mut s = Section::new("Hold to click with an administrator window in front");
    // SAFETY: pseudo-handle of this process.
    let own = integrity(unsafe { GetCurrentProcess() });
    if own < HIGH {
        return Err("needs to run as administrator".into());
    }
    let admin = b.target.hwnd();
    let r = b.target.rect();
    let _ = std::fs::create_dir_all(&b.dir);
    let feed = Feed::open(b.dir.join("feed.txt"), r.left, r.bottom + 20)?;
    std::thread::sleep(Duration::from_millis(300));
    let seen = Seen::There(&feed);
    let front = |h: HWND, alt: bool| {
        move || if to_front(h, alt) { Ok(()) } else { Err("could not bring a test window to the front".into()) }
    };

    s.line(format!("normal target: process {}; administrator window: process {}", feed.proc.pid, std::process::id()));
    let app = start_app(b, seen.at(), true, true, combo(F24))?;
    let level = integrity(app.raw());
    s.check(
        level == MEDIUM,
        format!("MyClicker runs as a normal program (0x{level:x}), the other window as administrator (0x{own:x})"),
    );
    let missed = std::cell::Cell::new(0);
    let switch = |h: HWND| {
        let missed = &missed;
        move || missed.set(missed.get() + u32::from(!to_front(h, false)))
    };
    let r = (|| {
        series(&mut s, b, &seen, ("normal window in front", 10, true), front(feed.hwnd, false), || {})?;
        series(
            &mut s,
            b,
            &seen,
            ("normal window in front after a tap of Alt", 10, true),
            front(feed.hwnd, true),
            || {},
        )?;
        series(&mut s, b, &seen, ("administrator window in front", 20, false), front(admin, false), || {})?;
        series(
            &mut s,
            b,
            &seen,
            ("administrator window appears during the hold", 15, false),
            front(feed.hwnd, false),
            switch(admin),
        )?;
        series(
            &mut s,
            b,
            &seen,
            ("administrator window leaves during the hold", 15, false),
            front(admin, false),
            switch(feed.hwnd),
        )?;
        series(&mut s, b, &seen, ("normal window in front again", 5, true), front(feed.hwnd, false), || {})
    })();
    finish(&mut s, app, r)?;
    s.check(missed.get() == 0, "every window switch during a hold took place");

    // Without hold, a run goes on behind an administrator window, where
    // Windows blocks its clicks. The shortcuts must still end it: nothing may
    // click once a normal window is in front again.
    let app = start_app(b, seen.at(), false, true, Hotkey::new(Mods::NONE, VK_F8.0))?;
    let main = main_window_of(app.pid).ok_or("MyClicker window is gone")?;
    let r = (|| {
        for stop in STOPS {
            stop_series(&mut s, b, &seen, stop, if stop.admin { admin } else { feed.hwnd }, main)?;
        }
        Ok(())
    })();
    finish(&mut s, app, r)?;

    // Proof that Windows keeps the two apart here: clicks aimed at the
    // administrator window never reach it.
    let app = start_app(b, b.target.center(), true, true, combo(F24))?;
    let here = Seen::Here(b.target);
    let r = (|| {
        front(feed.hwnd, false)()?;
        if !here.uncovered() {
            return Err("something covers the target; not clicking".to_string());
        }
        let got: usize = (0..3).map(|_| hold(&here, 300, || {})).map(|h| h.during + h.late).sum();
        s.check(got == 0, format!("clicks aimed at the administrator window are blocked by Windows ({got} arrived)"));
        Ok(())
    })();
    finish(&mut s, app, r)?;
    Ok(s)
}
