//! ClickLab: a local test target and benchmark runner for MyClicker.
//!
//! It opens a small topmost window that never takes focus, points the
//! engine (or the real MyClicker.exe) at it, and measures what the window
//! actually receives. Nothing is clicked outside that window: every run
//! first checks that the window is what sits under the click point.
//!
//! ```text
//! clicklab target                  open the target and print what it receives
//! clicklab engine [--long SECS]    engine tests with real input
//! clicklab measure <MyClicker.exe> size, startup and idle memory/CPU only;
//!                                  sends no input and registers no keys
//! clicklab app <MyClicker.exe>     startup, memory, CPU and emergency stop of the app
//! clicklab interrupt <exe>        only the lock/sleep/display/shutdown stops
//! clicklab hold <MyClicker.exe>    Hold to click with real F6 presses
//! clicklab hold-admin <exe>        the same with an administrator window in front;
//!                                  run this one as administrator
//! clicklab all <MyClicker.exe>     everything except hold-admin
//! clicklab soak [--long SECS]      long engine run with a recording sink (no real input)
//!   --out DIR                      where to write clicklab-report.md/.json (default: .)
//!   --runs N                       launches for startup (default 10); idle uses N too
//!                                  (default 1, at most 5 in app/all, 10 in measure)
//! ```
//!
//! Modes that start MyClicker.exe refuse to run while any MyClicker window
//! exists, so ClickLab never measures, messages or closes the user's copy.
//!
//! Press Esc at any time to stop (the engine tests register it as their
//! emergency stop).

#[cfg(windows)]
mod app_bench;
#[cfg(windows)]
mod engine_bench;
#[cfg(windows)]
mod hold_bench;
#[cfg(windows)]
mod report;
#[cfg(windows)]
mod soak;
#[cfg(windows)]
mod target;

#[cfg(not(windows))]
fn main() {
    eprintln!("ClickLab needs Windows.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    std::process::exit(win::run());
}

/// Set when the user presses Esc; every step checks it.
#[cfg(windows)]
#[derive(Clone, Default)]
pub struct Abort(std::sync::Arc<std::sync::atomic::AtomicBool>);

#[cfg(windows)]
impl Abort {
    pub fn set(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    pub fn is_set(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.is_set() { Err("stopped with Esc".into()) } else { Ok(()) }
    }
}

/// CPU time used by this process so far.
#[cfg(windows)]
pub fn cpu_time_ns() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut a, mut b, mut k, mut u) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: pseudo-handle of this process and out-pointers to locals.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
    let f = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) * 100;
    f(k) + f(u)
}

#[cfg(windows)]
mod win {
    use crate::Abort;
    use crate::app_bench::AppBench;
    use crate::engine_bench::Bench;
    use crate::hold_bench;
    use crate::report::{self, Section};
    use crate::soak;
    use crate::target::{Kind, Target};
    use myclicker_core::hotkey::Hotkey;
    use myclicker_engine::Engine;
    use myclicker_engine::display;
    use myclicker_engine::hotkeys::{HotkeyEvent, HotkeyService, Slot};
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

    struct Args {
        mode: String,
        exe: Option<PathBuf>,
        out: PathBuf,
        long_secs: u64,
        runs: Option<usize>,
    }

    fn parse() -> Result<Args, String> {
        let mut it = std::env::args().skip(1);
        let mode =
            it.next().ok_or(
                "usage: clicklab <target|engine|measure|app|active|interrupt|hold|hold-admin|all|soak> [MyClicker.exe] [--long SECS] [--runs N] [--out DIR]",
            )?;
        let mut a = Args { mode, exe: None, out: PathBuf::from("."), long_secs: 0, runs: None };
        while let Some(x) = it.next() {
            match x.as_str() {
                "--out" => a.out = PathBuf::from(it.next().ok_or("--out needs a folder")?),
                "--runs" => {
                    let n: usize =
                        it.next().ok_or("--runs needs a number")?.parse().map_err(|_| "--runs needs a number")?;
                    a.runs = Some(n.clamp(1, 1000));
                }
                "--long" => {
                    a.long_secs =
                        it.next().ok_or("--long needs seconds")?.parse().map_err(|_| "--long needs seconds")?
                }
                other if a.exe.is_none() && !other.starts_with("--") => a.exe = Some(PathBuf::from(other)),
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(a)
    }

    fn cmd_output(program: &str, args: &[&str]) -> String {
        Command::new(program)
            .args(args)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }

    fn environment() -> Vec<(String, String)> {
        let mut env = Vec::new();
        let ver = cmd_output("cmd", &["/c", "ver"]);
        env.push(("Windows".into(), ver.trim_start_matches("Microsoft Windows").trim().to_string()));
        let cpu = cmd_output(
            "reg",
            &["query", r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "/v", "ProcessorNameString"],
        );
        let cpu = cpu.lines().find_map(|l| l.split("REG_SZ").nth(1)).unwrap_or("unknown").trim().to_string();
        env.push((
            "CPU".into(),
            format!("{cpu}, {} logical processors", std::thread::available_parallelism().map_or(0, |n| n.get())),
        ));
        for d in display::displays() {
            env.push((
                format!("Display {}", d.number),
                format!(
                    "{} x {} at ({}, {}), {}%{}",
                    d.bounds.width(),
                    d.bounds.height(),
                    d.bounds.left,
                    d.bounds.top,
                    d.scale_percent(),
                    if d.primary { ", primary" } else { "" }
                ),
            ));
        }
        env.push((
            "ClickLab build".into(),
            if cfg!(debug_assertions) { "debug (numbers are not representative)".into() } else { "release".into() },
        ));
        env
    }

    fn open_target() -> Target {
        let work = display::displays().into_iter().find(|d| d.primary).map(|d| d.work);
        let (w, h) = (360, 240);
        let (x, y) = work.map_or((100, 100), |r| (r.right - w - 40, r.top + 40));
        Target::open(x, y, w, h)
    }

    fn watch() -> i32 {
        let target = open_target();
        println!("ClickLab target is open. Point MyClicker at it; press Ctrl+C here to quit.");
        loop {
            std::thread::sleep(Duration::from_millis(200));
            for e in target.take() {
                if e.kind.is_down() || matches!(e.kind, Kind::LeftUp) {
                    println!("{:?} at {}, {}{}", e.kind, e.x, e.y, if e.tagged { " (MyClicker)" } else { "" });
                }
            }
        }
    }

    /// Size, startup and idle resources of MyClicker.exe. No input is sent,
    /// no shortcut is registered and no target window is opened.
    fn measure(args: &Args) -> i32 {
        let Some(exe) = args.exe.clone() else {
            eprintln!("give the path to MyClicker.exe");
            return 2;
        };
        let abort = Abort::default();
        // The target is never clicked here; it only satisfies AppBench.
        let target = open_target();
        let dir = std::env::temp_dir().join(format!("clicklab-{}", std::process::id()));
        let ab = AppBench { exe, dir: dir.clone(), target: &target, abort: &abort };
        let env = environment();
        let mut sections = vec![ab.size()];
        for (r, name) in [
            (ab.startup(args.runs.unwrap_or(10)), "Startup"),
            (ab.idle(10, args.runs.map_or(1, |n| n.min(10))), "Idle resources"),
        ] {
            sections.push(r.unwrap_or_else(|e| {
                let mut s = Section::new(name);
                s.check(false, format!("not completed: {e}"));
                s
            }));
        }
        let _ = std::fs::remove_dir_all(&dir);
        drop(target);
        let md = report::markdown("ClickLab measurements (no input sent)", &env, &sections);
        println!("{md}");
        let _ = std::fs::create_dir_all(&args.out);
        let _ = std::fs::write(args.out.join("clicklab-measure.md"), &md);
        let _ = std::fs::write(
            args.out.join("clicklab-measure.json"),
            serde_json::to_string_pretty(&report::to_json(&env, &sections)).unwrap_or_default(),
        );
        i32::from(sections.iter().any(|s| s.passed == Some(false)))
    }

    /// The second process of `hold-admin`, started by ClickLab itself.
    fn feed() -> Option<i32> {
        let a: Vec<_> = std::env::args().skip(1).collect();
        let [mode, file, x, y] = a.as_slice() else { return None };
        if mode != "target-feed" {
            return None;
        }
        display::enable_per_monitor_dpi_awareness();
        Some(hold_bench::run_feed(file.as_ref(), x.parse().ok()?, y.parse().ok()?))
    }

    pub fn run() -> i32 {
        if let Some(code) = feed() {
            return code;
        }
        let args = match parse() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        };
        display::enable_per_monitor_dpi_awareness();
        if args.mode == "target" {
            return watch();
        }
        if args.mode == "soak" {
            let secs = if args.long_secs > 0 { args.long_secs } else { 600 };
            let env = environment();
            let sections = vec![soak::run(secs, 10_000_000, false).unwrap_or_else(|e| {
                let mut s = Section::new("Soak");
                s.check(false, e);
                s
            })];
            let md = report::markdown("ClickLab soak report", &env, &sections);
            println!("{md}");
            let _ = std::fs::create_dir_all(&args.out);
            let _ = std::fs::write(args.out.join("clicklab-soak.md"), &md);
            let _ = std::fs::write(
                args.out.join("clicklab-soak.json"),
                serde_json::to_string_pretty(&report::to_json(&env, &sections)).unwrap_or_default(),
            );
            return i32::from(sections.iter().any(|s| s.passed == Some(false)));
        }
        if matches!(args.mode.as_str(), "measure" | "app" | "active" | "interrupt" | "hold" | "hold-admin" | "all")
            && crate::app_bench::other_instance_running()
        {
            eprintln!(
                "A MyClicker window is open. Close MyClicker first: ClickLab starts its own copy with \
                 temporary settings and must not touch yours."
            );
            return 2;
        }
        if args.mode == "measure" {
            return measure(&args);
        }
        let do_engine = matches!(args.mode.as_str(), "engine" | "all");
        let do_app = matches!(args.mode.as_str(), "app" | "all");
        let do_interrupt = do_app || args.mode == "interrupt";
        // Only the clicking section, repeated, to compare builds.
        let do_active = args.mode == "active";
        let do_hold = matches!(args.mode.as_str(), "hold" | "all");
        let do_hold_admin = args.mode == "hold-admin";
        let needs_app = do_interrupt || do_active || do_hold || do_hold_admin;
        if !do_engine && !needs_app {
            eprintln!("unknown mode {}", args.mode);
            return 2;
        }
        if needs_app && args.exe.is_none() {
            eprintln!("give the path to MyClicker.exe");
            return 2;
        }

        let abort = Abort::default();
        let engine = match Engine::new(|_| {}) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("engine: {e}");
                return 1;
            }
        };
        // Esc stops everything, as in the app.
        let a2 = abort.clone();
        let hotkeys = HotkeyService::start(engine.handle(), move |e| {
            if e == HotkeyEvent::Emergency {
                a2.set();
            }
        });
        let esc_ok = hotkeys.as_ref().is_ok_and(|h| h.set(Slot::Emergency, Some(Hotkey::DEFAULT_EMERGENCY)).is_ok());
        if !esc_ok {
            eprintln!("Could not register Esc as the stop key; not running tests that click.");
            return 1;
        }
        let target = open_target();
        std::thread::sleep(Duration::from_millis(300));
        let env = environment();
        let mut sections: Vec<Section> = Vec::new();
        let mut push = |r: Result<Section, String>, name: &str| match r {
            Ok(s) => {
                eprintln!(
                    "{}: {}",
                    s.name,
                    match s.passed {
                        Some(true) => "pass",
                        Some(false) => "FAIL",
                        None => "done",
                    }
                );
                sections.push(s);
            }
            Err(e) => {
                eprintln!("{name}: not completed: {e}");
                let mut s = Section::new(name);
                s.check(false, format!("not completed: {e}"));
                sections.push(s);
            }
        };

        if do_engine {
            let b = Bench { target: &target, engine: &engine, abort: &abort };
            push(b.coordinates(), "Coordinates and tagging");
            push(b.buttons(), "Buttons and click types");
            push(
                b.timing("Timing: 100 clicks/s, efficient", 10_000_000, 500, false),
                "Timing: 100 clicks/s, efficient",
            );
            push(b.timing("Timing: 100 clicks/s, precise", 10_000_000, 500, true), "Timing: 100 clicks/s, precise");
            push(
                b.timing("Timing: 1,000 clicks/s, efficient", 1_000_000, 2000, false),
                "Timing: 1,000 clicks/s, efficient",
            );
            push(b.timing("Timing: 1,000 clicks/s, precise", 1_000_000, 2000, true), "Timing: 1,000 clicks/s, precise");
            push(b.stop_latency(30), "Stop latency (engine stop request)");
            push(b.cycles(200), "Start/stop stress");
            if args.long_secs > 0 {
                let n = args.long_secs * 50;
                let name = format!("Long run: {} s at 50 clicks/s, efficient", args.long_secs);
                push(b.timing(&name, 20_000_000, n, false), &name);
            }
        }
        if needs_app {
            // MyClicker uses Ctrl+Alt+Shift+F23/F24 here, so Esc stays ClickLab's abort key.
            let exe = args.exe.clone().unwrap_or_default();
            let dir = std::env::temp_dir().join(format!("clicklab-{}", std::process::id()));
            let ab = AppBench { exe, dir: dir.clone(), target: &target, abort: &abort };
            if do_app {
                push(Ok(ab.size()), "Executable");
                push(ab.startup(args.runs.unwrap_or(10)), "Startup");
                push(ab.idle(10, args.runs.map_or(1, |n| n.min(5))), "Idle resources");
                push(ab.active(10), "Clicking (real app)");
            }
            if do_active {
                for _ in 0..args.runs.unwrap_or(1) {
                    push(ab.active(10), "Clicking (real app)");
                }
            }
            if do_interrupt {
                push(ab.interruptions(), "Stops on lock, sleep, display change and shutdown");
            }
            if do_hold {
                push(hold_bench::normal(&ab), "Hold to click");
            }
            if do_hold_admin {
                push(hold_bench::with_admin_window(&ab), "Hold to click with an administrator window in front");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
        drop(push);
        drop(target);
        drop(hotkeys);

        let title = "ClickLab report";
        let md = report::markdown(title, &env, &sections);
        let json = report::to_json(&env, &sections);
        println!("{md}");
        let _ = std::fs::create_dir_all(&args.out);
        let _ = std::fs::write(args.out.join("clicklab-report.md"), &md);
        let _ = std::fs::write(
            args.out.join("clicklab-report.json"),
            serde_json::to_string_pretty(&json).unwrap_or_default(),
        );
        if sections.iter().any(|s| s.passed == Some(false)) { 1 } else { 0 }
    }
}
