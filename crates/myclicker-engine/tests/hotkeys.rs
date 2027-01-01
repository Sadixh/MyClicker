//! Hotkey lifecycle tests.
//!
//! Registration tests use an obscure combination (Ctrl+Alt+Shift+F23/F24)
//! that no real app uses. The injection test presses keys through `SendInput`
//! and is ignored by default; run it with `cargo test -- --ignored`.

#![cfg(windows)]

use myclicker_core::hotkey::{Hotkey, Mods};
use myclicker_core::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target};
use myclicker_engine::engine::{Engine, StopReason};
use myclicker_engine::hotkeys::{HotkeyEvent, HotkeyService, RegisterError, Slot};
use myclicker_engine::recording::Recording;
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

const F23: u16 = 0x86;
const F24: u16 = 0x87;

/// Shortcuts are system-wide, so tests that register them must not overlap.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn combo(key: u16) -> Hotkey {
    Hotkey::new(Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT), key)
}

fn service() -> (HotkeyService, Engine, mpsc::Receiver<HotkeyEvent>, Recording) {
    let rec = Recording::new();
    let r2 = rec.clone();
    let engine = Engine::with_sink(|_| {}, move || r2.sink()).unwrap();
    let (tx, rx) = mpsc::channel();
    let svc = HotkeyService::start(engine.handle(), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    (svc, engine, rx, rec)
}

#[test]
fn register_conflict_unregister_lifecycle() {
    let _serial = serial();
    let (a, _ea, _rxa, _) = service();
    let (b, _eb, _rxb, _) = service();
    a.set(Slot::StartStop, Some(combo(F23))).unwrap();
    // Same combination from another registrant is reported as in use.
    assert_eq!(b.set(Slot::StartStop, Some(combo(F23))), Err(RegisterError::InUse));
    // Setting it again on the owner is a no-op success.
    a.set(Slot::StartStop, Some(combo(F23))).unwrap();
    // Unregister: now the other one can take it.
    a.set(Slot::StartStop, None).unwrap();
    b.set(Slot::StartStop, Some(combo(F23))).unwrap();
    b.set(Slot::StartStop, None).unwrap();
}

#[test]
fn failed_change_keeps_previous_shortcut() {
    let _serial = serial();
    let (a, _ea, _rxa, _) = service();
    let (b, _eb, _rxb, _) = service();
    b.set(Slot::StartStop, Some(combo(F24))).unwrap(); // b owns F24
    a.set(Slot::StartStop, Some(combo(F23))).unwrap();
    assert_eq!(a.set(Slot::StartStop, Some(combo(F24))), Err(RegisterError::InUse));
    // a still owns F23: b cannot take it.
    assert_eq!(b.set(Slot::Emergency, Some(combo(F23))), Err(RegisterError::InUse));
    drop(a); // dropping the service unregisters everything
    b.set(Slot::Emergency, Some(combo(F23))).unwrap();
}

#[test]
fn suspend_releases_and_resume_restores() {
    let _serial = serial();
    let (a, _ea, _rxa, _) = service();
    let (b, _eb, _rxb, _) = service();
    a.set(Slot::StartStop, Some(combo(F23))).unwrap();
    a.suspend(true).unwrap();
    // While suspended, the shortcut is free.
    b.set(Slot::StartStop, Some(combo(F23))).unwrap();
    b.set(Slot::StartStop, None).unwrap();
    a.suspend(false).unwrap();
    assert_eq!(b.set(Slot::StartStop, Some(combo(F23))), Err(RegisterError::InUse));
}

#[test]
fn many_register_cycles_do_not_leak() {
    let _serial = serial();
    let (a, _e, _rx, _) = service();
    for i in 0..500 {
        let key = if i % 2 == 0 { F23 } else { F24 };
        a.set(Slot::StartStop, Some(combo(key))).unwrap();
        a.set(Slot::Emergency, Some(Hotkey::new(Mods::CTRL.with(Mods::ALT), key))).unwrap();
    }
    a.set(Slot::StartStop, None).unwrap();
    a.set(Slot::Emergency, None).unwrap();
}

fn press_combo(key: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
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
    // SAFETY: valid INPUT array.
    unsafe { SendInput(&seq, std::mem::size_of::<INPUT>() as i32) };
}

#[test]
#[ignore = "injects keystrokes; run with --ignored on an interactive desktop"]
fn emergency_shortcut_stops_engine_without_ui_thread() {
    let _serial = serial();
    let (svc, engine, rx, rec) = service();
    svc.set(Slot::Emergency, Some(combo(F24))).unwrap();
    let mut latencies = Vec::new();
    for _ in 0..20 {
        engine
            .start(ClickPlan {
                period_ns: 5_000_000,
                button: MouseButton::Left,
                kind: ClickKind::Single,
                hold_ns: 0,
                stop: StopCondition::Never,
                target: Target::Cursor,
                start_delay_ns: 0,
                precise_timing: false,
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let t = Instant::now();
        press_combo(F24);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(HotkeyEvent::Emergency));
        assert!(engine.wait_idle(Duration::from_secs(2)));
        latencies.push(t.elapsed().as_nanos() as u64);
        assert_eq!(engine.last_report().unwrap().stop_reason, Some(StopReason::Emergency));
        assert!(!rec.button_held());
    }
    let s = myclicker_core::stats::summarize(&latencies);
    println!(
        "key press -> engine stopped: p50 {} p95 {} p99 {}",
        myclicker_core::stats::fmt_ms(s.p50_ns),
        myclicker_core::stats::fmt_ms(s.p95_ns),
        myclicker_core::stats::fmt_ms(s.p99_ns)
    );
}

#[test]
#[ignore = "injects keystrokes; run with --ignored on an interactive desktop"]
fn start_stop_shortcut_toggles() {
    let _serial = serial();
    let (svc, engine, rx, _rec) = service();
    svc.set(Slot::StartStop, Some(combo(F23))).unwrap();
    // Idle: the press asks the app to start.
    press_combo(F23);
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(HotkeyEvent::StartStop { stopped: false }));
    // Active: the press stops directly.
    engine
        .start(ClickPlan {
            period_ns: 10_000_000,
            button: MouseButton::Left,
            kind: ClickKind::Single,
            hold_ns: 0,
            stop: StopCondition::Never,
            target: Target::Cursor,
            start_delay_ns: 0,
            precise_timing: false,
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    press_combo(F23);
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(HotkeyEvent::StartStop { stopped: true }));
    assert!(engine.wait_idle(Duration::from_secs(2)));
    assert_eq!(engine.last_report().unwrap().stop_reason, Some(StopReason::Hotkey));
}

/// Presses or releases one key.
fn key(vk: u16, up: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let input = INPUT {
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
    // SAFETY: one valid INPUT.
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

#[test]
#[ignore = "injects keystrokes; run with --ignored on an interactive desktop"]
fn holding_the_shortcut_clicks_until_it_is_released() {
    let _serial = serial();
    let (svc, engine, rx, rec) = service();
    svc.set(Slot::StartStop, Some(Hotkey::new(Mods::NONE, F24))).unwrap();
    svc.set_hold(true).unwrap();
    let plan = ClickPlan {
        period_ns: 5_000_000,
        button: MouseButton::Left,
        kind: ClickKind::Single,
        hold_ns: 0,
        stop: StopCondition::Never,
        target: Target::Cursor,
        start_delay_ns: 0,
        precise_timing: false,
    };
    let mut latencies = Vec::new();
    for _ in 0..30 {
        rec.clear();
        key(F24, false);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(HotkeyEvent::StartStop { stopped: false }));
        svc.held().run(
            &mut (),
            |()| {
                engine.start(plan).unwrap();
            },
            |()| engine.stop(StopReason::Hotkey),
        );
        // Keyboards repeat a held key; that must not start or stop anything.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(10));
            key(F24, false);
        }
        assert!(engine.is_active(), "stopped while the key was down");
        let t = Instant::now();
        key(F24, true);
        assert!(engine.wait_idle(Duration::from_secs(2)));
        latencies.push(t.elapsed().as_nanos() as u64);
        let n = rec.ops().len();
        assert!(n >= 5, "{n} clicks in 40 ms");
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(rec.ops().len(), n, "clicked after the release");
    }
    assert!(rx.try_recv().is_err(), "a repeated key was taken for a new press");
    let s = myclicker_core::stats::summarize(&latencies);
    println!(
        "key release -> engine stopped: p50 {} p99 {}",
        myclicker_core::stats::fmt_ms(s.p50_ns),
        myclicker_core::stats::fmt_ms(s.p99_ns)
    );
}
