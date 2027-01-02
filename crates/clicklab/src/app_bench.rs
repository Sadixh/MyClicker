//! Measures the real MyClicker.exe: startup, memory and CPU when idle, hidden
//! and clicking, and the emergency stop as seen by the target window.

use crate::engine_bench::any_button_held;
use crate::report::{Section, summary_json, summary_line};
use crate::target::Target;
use myclicker_core::hotkey::{Hotkey, Mods};
use myclicker_core::model::LocationMode;
use myclicker_core::stats::{fmt_ms, summarize};
use myclicker_core::store::Settings;
use myclicker_core::units::{IntervalSpec, IntervalUnit, Milli};
use serde_json::json;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::GetProcessTimes;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL,
    VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE, WM_DISPLAYCHANGE, WM_POWERBROADCAST,
    WM_QUERYENDSESSION, WM_WTSSESSION_CHANGE,
};
use windows::core::w;

const F23: u16 = 0x86;
pub const F24: u16 = 0x87;
const MS: u64 = 1_000_000;

pub fn combo(key: u16) -> Hotkey {
    Hotkey::new(Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT), key)
}

/// Presses Ctrl+Alt+Shift+`key`. Both are registered shortcuts while the
/// test needs them, so Windows delivers them to MyClicker, not to other apps.
pub fn press_combo(key: u16) {
    let k = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let seq = [
        k(VK_CONTROL.0, false),
        k(VK_MENU.0, false),
        k(VK_SHIFT.0, false),
        k(key, false),
        k(key, true),
        k(VK_SHIFT.0, true),
        k(VK_MENU.0, true),
        k(VK_CONTROL.0, true),
    ];
    // SAFETY: well-formed keyboard inputs.
    unsafe { SendInput(&seq, std::mem::size_of::<INPUT>() as i32) };
}

fn handle(c: &Child) -> HANDLE {
    HANDLE(c.as_raw_handle())
}

struct Mem {
    working_set: usize,
    peak_working_set: usize,
    private: usize,
}

fn memory(c: &Child) -> Mem {
    let mut m = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the EX struct starts with the base struct; cb says which one it is.
    let _ = unsafe {
        GetProcessMemoryInfo(
            handle(c),
            (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            m.cb,
        )
    };
    Mem { working_set: m.WorkingSetSize, peak_working_set: m.PeakWorkingSetSize, private: m.PrivateUsage }
}

fn ft(f: FILETIME) -> u64 {
    (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) * 100
}

fn cpu_ns(c: &Child) -> u64 {
    let (mut a, mut b, mut k, mut u) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: valid process handle and out-pointers.
    let _ = unsafe { GetProcessTimes(handle(c), &mut a, &mut b, &mut k, &mut u) };
    ft(k) + ft(u)
}

/// CPU cycles used so far. `GetProcessTimes` counts whole 15.6 ms ticks, which
/// is far too coarse for short bursts of work a hundred times a second.
fn cycles(c: &Child) -> u64 {
    let mut n = 0;
    // SAFETY: valid process handle and out-pointer.
    let _ = unsafe { QueryProcessCycleTime(handle(c), &mut n) };
    n
}

fn mb(b: usize) -> String {
    format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
}

/// MyClicker main windows, with the process that owns each.
fn main_windows() -> Vec<(HWND, u32)> {
    let mut out = Vec::new();
    let mut after = None;
    // SAFETY: plain top-level window enumeration by class name.
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("MyClicker.Main"), None) } {
        let mut pid = 0u32;
        // SAFETY: valid window handle and out-pointer.
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        out.push((h, pid));
        after = Some(h);
    }
    out
}

/// True if a MyClicker window already exists (for example the user's own
/// copy). ClickLab then refuses to run: its copy would exit at once (one copy
/// per session) and ClickLab must never measure, message or close the user's.
pub fn other_instance_running() -> bool {
    !main_windows().is_empty()
}

/// The main window of the copy ClickLab started, never anyone else's.
fn find_main(c: &Child) -> Option<HWND> {
    main_window_of(c.id())
}

/// The main window that process `id` owns.
pub fn main_window_of(id: u32) -> Option<HWND> {
    main_windows().into_iter().find(|&(_, pid)| pid == id).map(|(h, _)| h)
}

fn wait_for_window(c: &Child, timeout: Duration) -> Option<HWND> {
    let t = Instant::now();
    while t.elapsed() < timeout {
        if let Some(h) = find_main(c) {
            return Some(h);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    None
}

fn close_app(mut c: Child) -> Result<i32, String> {
    if let Some(h) = find_main(&c) {
        // SAFETY: asks MyClicker to close, as the title bar button would.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        if let Ok(Some(status)) = c.try_wait() {
            return Ok(status.code().unwrap_or(-1));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = c.kill();
    Err("MyClicker did not exit within 5 s of WM_CLOSE".into())
}

/// Measures `secs` of CPU and returns (percent of one core, percent of all cores).
fn cpu_over(c: &Child, secs: u64) -> (f64, f64) {
    let c0 = cpu_ns(c);
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_secs(secs));
    let used = cpu_ns(c).saturating_sub(c0) as f64;
    let wall = t0.elapsed().as_nanos() as f64;
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    (used / wall * 100.0, used / wall / cores * 100.0)
}

pub struct AppBench<'a> {
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub target: &'a Target,
    pub abort: &'a crate::Abort,
}

impl AppBench<'_> {
    pub fn settings_dir(&self, name: &str) -> PathBuf {
        let d = self.dir.join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("settings dir");
        d
    }

    fn write_settings(&self, dir: &Path, clicking_at: Option<(i32, i32)>) {
        self.write_settings_with(dir, clicking_at, |_| {});
    }

    /// Like `write_settings`, with changes made by `edit` before saving.
    pub fn write_settings_with(&self, dir: &Path, clicking_at: Option<(i32, i32)>, edit: impl FnOnce(&mut Settings)) {
        let mut st = Settings::default();
        // Keep MyClicker's window away from the target.
        let work = myclicker_engine::display::displays().into_iter().find(|d| d.primary).map(|d| d.work);
        if let Some(w) = work {
            st.window.x = Some(w.left + 40);
            st.window.y = Some(w.top + 40);
        }
        st.hotkeys.start_stop = Some(combo(F23));
        st.hotkeys.emergency_stop = combo(F24);
        if let Some((x, y)) = clicking_at {
            let c = st.profiles.active_click_mut();
            c.interval = IntervalSpec { value: Milli::parse("10").expect("number"), unit: IntervalUnit::Milliseconds };
            c.location.mode = LocationMode::Fixed;
            c.location.x = x;
            c.location.y = y;
        }
        edit(&mut st);
        std::fs::write(dir.join("settings.json"), st.to_json()).expect("write settings");
    }

    fn spawn(&self, args: &[&str], dir: &Path) -> Result<Child, String> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(args).arg("--settings-dir").arg(dir);
        cmd.spawn().map_err(|e| format!("could not start {}: {e}", self.exe.display()))
    }

    pub fn size(&self) -> Section {
        let mut s = Section::new("Executable");
        let len = std::fs::metadata(&self.exe).map(|m| m.len()).unwrap_or(0);
        s.line(format!(
            "{}: {} ({} bytes)",
            self.exe.file_name().unwrap_or_default().to_string_lossy(),
            mb(len as usize),
            len
        ));
        s.check(len < 10 * 1024 * 1024, "under the 10 MB target");
        s.set("bytes", json!(len));
        s
    }

    pub fn startup(&self, runs: usize) -> Result<Section, String> {
        let mut s = Section::new("Startup");
        let dir = self.settings_dir("startup");
        self.write_settings(&dir, None);
        let mut first_paint = Vec::new();
        let mut to_exit = Vec::new();
        for i in 0..runs {
            self.abort.check()?;
            let probe = dir.join(format!("probe-{i}.json"));
            let t0 = Instant::now();
            let mut c = self.spawn(&["--startup-probe", &probe.to_string_lossy()], &dir)?;
            let status = loop {
                if let Ok(Some(st)) = c.try_wait() {
                    break Some(st);
                }
                if t0.elapsed() > Duration::from_secs(10) {
                    let _ = c.kill();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            to_exit.push(t0.elapsed().as_nanos() as u64);
            if status.is_none() {
                return Err("startup probe run did not exit".into());
            }
            let text = std::fs::read_to_string(&probe).map_err(|e| format!("probe file: {e}"))?;
            let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let ms = v["firstPaintMs"].as_f64().ok_or("probe has no firstPaintMs")?;
            first_paint.push((ms * 1e6) as u64);
        }
        let fp = summarize(&first_paint);
        let te = summarize(&to_exit);
        s.line(format!("{runs} launches, each to its first painted frame, then closed"));
        s.line(format!("first launch: {} (cold file cache if the build is new)", fmt_ms(first_paint[0])));
        s.line(summary_line("Process entry to first paint (in-process)", &fp));
        s.line(summary_line("Launch to process exit (outside view: includes loading and shutdown)", &te));
        s.check(fp.p50_ns < 500 * MS, "median under the 500 ms target");
        s.set("first_paint", summary_json(&fp));
        s.set("launch_to_exit", summary_json(&te));
        Ok(s)
    }

    /// Idle memory and CPU, window open and hidden, over `repeats` launches
    /// each. Private bytes (commit charge) and working set (RAM in use) are
    /// reported separately; they measure different things.
    pub fn idle(&self, secs: u64, repeats: usize) -> Result<Section, String> {
        let mut s = Section::new("Idle resources");
        let repeats = repeats.max(1);
        s.line(format!(
            "{repeats} launch(es) per state; each settles 3 s, then CPU is measured over {secs} s and memory read once"
        ));
        for (key, label, args) in
            [("visible", "window open", &[][..]), ("tray", "hidden in the notification area (--tray)", &["--tray"][..])]
        {
            let (mut ws, mut peak, mut private, mut cpu) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for _ in 0..repeats {
                self.abort.check()?;
                let dir = self.settings_dir("idle");
                self.write_settings(&dir, None);
                let c = self.spawn(args, &dir)?;
                if wait_for_window(&c, Duration::from_secs(5)).is_none() {
                    let _ = close_app(c);
                    return Err("MyClicker window did not appear".into());
                }
                std::thread::sleep(Duration::from_secs(3));
                let (one, _) = cpu_over(&c, secs);
                let m = memory(&c);
                ws.push(m.working_set as u64);
                peak.push(m.peak_working_set as u64);
                private.push(m.private as u64);
                cpu.push((one * 1000.0) as u64);
                let code = close_app(c)?;
                s.check(code == 0, format!("closed cleanly ({label}), exit code {code}"));
            }
            let med = |v: &mut Vec<u64>| {
                v.sort_unstable();
                v[v.len() / 2]
            };
            let range = |v: &Vec<u64>| (v[0], v[v.len() - 1]);
            let (w_med, p_med, pr_med, c_med) = (med(&mut ws), med(&mut peak), med(&mut private), med(&mut cpu));
            s.line(format!(
                "{label}: private {} (range {} to {}), working set {} (range {} to {}), peak working set {}, CPU {:.3}% of one core (max {:.3}%)",
                mb(pr_med as usize),
                mb(range(&private).0 as usize),
                mb(range(&private).1 as usize),
                mb(w_med as usize),
                mb(range(&ws).0 as usize),
                mb(range(&ws).1 as usize),
                mb(p_med as usize),
                c_med as f64 / 1000.0,
                range(&cpu).1 as f64 / 1000.0,
            ));
            if args.is_empty() {
                s.check(pr_med < 15 * 1024 * 1024, "median private memory under the 15 MB idle target");
                s.check(c_med < 500, "idle CPU near zero (median under 0.5% of one core)");
            }
            s.set(
                key,
                json!({
                    "runs": repeats,
                    "private_median": pr_med, "private_min": range(&private).0, "private_max": range(&private).1,
                    "working_set_median": w_med, "working_set_min": range(&ws).0, "working_set_max": range(&ws).1,
                    "peak_working_set_median": p_med,
                    "cpu_one_core_pct_median": c_med as f64 / 1000.0, "cpu_one_core_pct_max": range(&cpu).1 as f64 / 1000.0,
                }),
            );
        }
        Ok(s)
    }

    /// Lock, sleep, display changes and shutdown requests must stop clicking.
    pub fn interruptions(&self) -> Result<Section, String> {
        let mut s = Section::new("Stops on lock, sleep, display change and shutdown");
        let at = self.target.center();
        let dir = self.settings_dir("interrupt");
        self.write_settings(&dir, Some(at));
        let c = self.spawn(&[], &dir)?;
        let hwnd = wait_for_window(&c, Duration::from_secs(5)).ok_or("MyClicker window did not appear")?;
        std::thread::sleep(Duration::from_secs(1));
        let cases: [(&str, u32, usize); 5] = [
            ("session locked (WTS_SESSION_LOCK)", WM_WTSSESSION_CHANGE, 7),
            ("console disconnected (WTS_CONSOLE_DISCONNECT)", WM_WTSSESSION_CHANGE, 2),
            ("system suspending (PBT_APMSUSPEND)", WM_POWERBROADCAST, 4),
            ("display settings changed (fixed point)", WM_DISPLAYCHANGE, 32),
            ("shutdown or sign-out requested", WM_QUERYENDSESSION, 0),
        ];
        for (name, msg, wp) in cases {
            self.abort.check()?;
            if !self.target.owns_point(at.0, at.1) {
                return Err("something covers the target; not clicking".into());
            }
            self.target.clear();
            press_combo(F23);
            std::thread::sleep(Duration::from_millis(500));
            let before = self.target.take().iter().filter(|e| e.kind.is_down()).count();
            let t = Instant::now();
            // SAFETY: the same notification Windows would send.
            let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wp), LPARAM(0)) };
            std::thread::sleep(Duration::from_millis(300));
            let late: Vec<_> = self.target.take().into_iter().filter(|e| e.kind.is_down()).collect();
            let last = late.last().map(|e| e.at.duration_since(t));
            std::thread::sleep(Duration::from_millis(300));
            let quiet = self.target.take().iter().filter(|e| e.kind.is_down()).count();
            let ok =
                before > 0 && last.is_none_or(|d| d < Duration::from_millis(20)) && quiet == 0 && !any_button_held();
            s.check(
                ok,
                format!(
                    "{name}: {before} clicks before; stopped{}",
                    last.map(|d| format!(" (last click {} after the message)", fmt_ms(d.as_nanos() as u64)))
                        .unwrap_or_default()
                ),
            );
            if before == 0 {
                break;
            }
        }
        let code = close_app(c)?;
        s.check(code == 0, format!("closed cleanly, exit code {code}"));
        Ok(s)
    }

    pub fn active(&self, secs: u64) -> Result<Section, String> {
        let mut s = Section::new("Clicking (real app, 100 clicks/s at the target)");
        let at = self.target.center();
        if !self.target.owns_point(at.0, at.1) {
            return Err("something covers the target; not clicking".into());
        }
        let dir = self.settings_dir("active");
        self.write_settings(&dir, Some(at));
        let c = self.spawn(&[], &dir)?;
        wait_for_window(&c, Duration::from_secs(5)).ok_or("MyClicker window did not appear")?;
        std::thread::sleep(Duration::from_secs(2));
        self.target.clear();
        let t_start = Instant::now();
        press_combo(F23);
        std::thread::sleep(Duration::from_millis(1000));
        let first = self.target.take();
        let started = first.iter().find(|e| e.kind.is_down()).map(|e| e.at.duration_since(t_start));
        if started.is_none() {
            let _ = close_app(c);
            return Err("MyClicker did not start clicking after its start shortcut".into());
        }
        let cycles_before = cycles(&c);
        let (one, all) = cpu_over(&c, secs);
        let mcycles = (cycles(&c) - cycles_before) as f64 / secs as f64 / 1e6;
        let m = memory(&c);
        let ev = self.target.take();
        if self.abort.is_set() {
            let _ = close_app(c);
            return Err("aborted".into());
        }
        let t_e = Instant::now();
        press_combo(F24);
        std::thread::sleep(Duration::from_millis(600));
        let after = self.target.take();
        let late: Vec<_> = after.iter().filter(|e| e.kind.is_down()).collect();
        let last_late = late.last().map(|e| e.at.duration_since(t_e));
        std::thread::sleep(Duration::from_millis(500));
        let quiet = self.target.take().iter().filter(|e| e.kind.is_down()).count();
        let downs: Vec<_> = ev.iter().filter(|e| e.kind.is_down()).collect();
        let gaps: Vec<u64> = downs.windows(2).map(|w| w[1].at.duration_since(w[0].at).as_nanos() as u64).collect();
        let dev: Vec<u64> = gaps.iter().map(|g| g.abs_diff(10 * MS)).collect();
        let gs = summarize(&gaps);
        let ds = summarize(&dev);
        s.line(format!("start shortcut to first click: {}", fmt_ms(started.unwrap_or_default().as_nanos() as u64)));
        s.line(format!(
            "while clicking: working set {} (peak {}), private {}, CPU {one:.2}% of one core ({all:.3}% of all) over {secs} s",
            mb(m.working_set),
            mb(m.peak_working_set),
            mb(m.private)
        ));
        s.line(format!("CPU cycles while clicking: {mcycles:.1} million per second"));
        s.line(format!("{} presses received in the {secs} s window", downs.len()));
        s.line(summary_line("Gap between presses at the window", &gs));
        s.line(summary_line("Gap deviation from 10 ms", &ds));
        s.line(format!(
            "emergency key: {} press(es) arrived after it{}",
            late.len(),
            last_late.map(|d| format!(", the last {} after the key", fmt_ms(d.as_nanos() as u64))).unwrap_or_default()
        ));
        s.check(m.private < 30 * 1024 * 1024, "private memory under the 30 MB active target");
        s.check(
            last_late.is_none_or(|d| d < Duration::from_millis(20)),
            "clicking stopped within 20 ms of the emergency key",
        );
        s.check(quiet == 0, "no clicks afterwards");
        s.check(!any_button_held(), "no button left held");
        s.set("working_set", json!(m.working_set));
        s.set("private", json!(m.private));
        s.set("cpu_one_core_pct", json!(one));
        s.set("mcycles_per_s", json!(mcycles));
        s.set("gaps", summary_json(&gs));
        s.set("gap_deviation", summary_json(&ds));
        s.set("presses_after_emergency", json!(late.len()));
        let code = close_app(c)?;
        s.check(code == 0, format!("closed cleanly, exit code {code}"));
        Ok(s)
    }
}
