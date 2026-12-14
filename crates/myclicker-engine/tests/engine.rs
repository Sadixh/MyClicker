//! Engine integration tests on the real thread, timer and stop path.
//!
//! These use the recording sink, so they never move the mouse and are safe to
//! run anywhere. Timing assertions are deliberately loose (CI machines are
//! noisy); `clicklab bench` reports the precise figures.

#![cfg(windows)]

use myclicker_core::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target};
use myclicker_core::runner::{EndReason, InputOp, Wait};
use myclicker_core::stats::{fmt_ms, summarize};
use myclicker_engine::engine::{Engine, EngineEvent, Phase, SessionEnd, StartError, StopReason};
use myclicker_engine::recording::Recording;
use myclicker_engine::timer::{Event, Timer};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MS: u64 = 1_000_000;

fn plan(period_ms: u64, stop: StopCondition) -> ClickPlan {
    ClickPlan {
        period_ns: period_ms * MS,
        button: MouseButton::Left,
        kind: ClickKind::Single,
        hold_ns: 0,
        stop,
        target: Target::Cursor,
        start_delay_ns: 0,
        precise_timing: false,
    }
}

fn engine(rec: &Recording) -> Engine {
    let rec = rec.clone();
    Engine::with_sink(|_| {}, move || rec.sink()).unwrap()
}

#[test]
fn timer_wakes_close_to_the_deadline() {
    let timer = Timer::new().unwrap();
    let stop = Event::new().unwrap();
    for wait_ms in [1u64, 5, 10] {
        let mut late = Vec::new();
        for _ in 0..40 {
            let t = Instant::now();
            assert_eq!(timer.wait(wait_ms * MS, &stop), Wait::Reached);
            let elapsed = t.elapsed().as_nanos() as u64;
            late.push(elapsed.saturating_sub(wait_ms * MS));
        }
        let s = summarize(&late);
        println!(
            "wait {wait_ms} ms (high-res: {}): late p50 {} p95 {} p99 {} max {}",
            timer.is_high_resolution(),
            fmt_ms(s.p50_ns),
            fmt_ms(s.p95_ns),
            fmt_ms(s.p99_ns),
            fmt_ms(s.max_ns)
        );
        assert!(s.p50_ns < 3 * MS, "median lateness too high: {}", fmt_ms(s.p50_ns));
    }
}

#[test]
fn timer_wait_is_interrupted_by_stop() {
    let timer = Timer::new().unwrap();
    let stop = Arc::new(Event::new().unwrap());
    let s2 = Arc::clone(&stop);
    let t = Instant::now();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        s2.set();
    });
    assert_eq!(timer.wait(10_000 * MS, &stop), Wait::Stopped);
    assert!(t.elapsed() < Duration::from_millis(500));
    h.join().unwrap();
}

#[test]
fn count_run_delivers_exactly_n_clicks_on_schedule() {
    let rec = Recording::new();
    let e = engine(&rec);
    e.start(plan(2, StopCondition::AfterCount(250))).unwrap();
    assert!(e.wait_idle(Duration::from_secs(10)));
    let report = e.last_report().unwrap();
    assert_eq!(report.end, SessionEnd::Finished(EndReason::Completed));
    assert_eq!(report.clicks, 250);
    let ops = rec.ops();
    assert_eq!(ops.len(), 250);
    assert!(ops.iter().all(|r| matches!(r.op, InputOp::Click { double: false, .. })));
    let gaps: Vec<u64> = ops.windows(2).map(|w| (w[1].at - w[0].at).as_nanos() as u64).collect();
    let s = summarize(&gaps);
    println!(
        "2 ms interval: p50 {} p95 {} p99 {} (lateness p99 {})",
        fmt_ms(s.p50_ns),
        fmt_ms(s.p95_ns),
        fmt_ms(s.p99_ns),
        fmt_ms(report.lateness.p99_ns)
    );
    // Absolute deadlines: total elapsed is ~249 periods, regardless of jitter.
    let total = (ops[249].at - ops[0].at).as_nanos() as u64;
    assert!(total >= 249 * 2 * MS - MS, "ran too fast: {}", fmt_ms(total));
    assert!(total < 249 * 2 * MS + 100 * MS, "drifted: {}", fmt_ms(total));
    assert!(!rec.button_held());
}

#[test]
fn precise_mode_reduces_lateness() {
    let rec = Recording::new();
    let e = engine(&rec);
    let mut p = plan(2, StopCondition::AfterCount(250));
    p.precise_timing = true;
    e.start(p).unwrap();
    assert!(e.wait_idle(Duration::from_secs(10)));
    let report = e.last_report().unwrap();
    assert_eq!(report.clicks, 250);
    let ops = rec.ops();
    let gaps: Vec<u64> = ops.windows(2).map(|w| (w[1].at - w[0].at).as_nanos() as u64).collect();
    let s = summarize(&gaps);
    println!(
        "precise 2 ms interval: p50 {} p95 {} p99 {} (lateness p50 {} p99 {})",
        fmt_ms(s.p50_ns),
        fmt_ms(s.p95_ns),
        fmt_ms(s.p99_ns),
        fmt_ms(report.lateness.p50_ns),
        fmt_ms(report.lateness.p99_ns)
    );
    assert!(report.lateness.p50_ns < MS / 2, "lateness {}", fmt_ms(report.lateness.p50_ns));
}

#[test]
fn duration_run_ends_on_time() {
    let rec = Recording::new();
    let e = engine(&rec);
    let t = Instant::now();
    e.start(plan(10, StopCondition::AfterDuration(300 * MS))).unwrap();
    assert!(e.wait_idle(Duration::from_secs(5)));
    let elapsed = t.elapsed();
    assert_eq!(e.last_report().unwrap().clicks, 30);
    assert!(elapsed >= Duration::from_millis(290) && elapsed < Duration::from_millis(600), "{elapsed:?}");
}

#[test]
fn runs_never_overlap() {
    let rec = Recording::new();
    let e = engine(&rec);
    e.start(plan(50, StopCondition::Never)).unwrap();
    assert_eq!(e.start(plan(50, StopCondition::Never)), Err(StartError::AlreadyActive));
    assert!(e.is_active());
    e.stop(StopReason::User);
    assert!(e.wait_idle(Duration::from_secs(2)));
    assert!(!e.is_active());
    e.start(plan(50, StopCondition::AfterCount(1))).unwrap();
    assert!(e.wait_idle(Duration::from_secs(2)));
}

#[test]
fn stop_latency_is_low() {
    let rec = Recording::new();
    let e = engine(&rec);
    let mut caller_side = Vec::new();
    let mut engine_side = Vec::new();
    for i in 0..100u64 {
        e.start(plan(10, StopCondition::Never)).unwrap();
        std::thread::sleep(Duration::from_millis(3 + i % 17));
        let t = Instant::now();
        e.stop(StopReason::User);
        assert!(e.wait_idle(Duration::from_secs(2)));
        caller_side.push(t.elapsed().as_nanos() as u64);
        engine_side.push(e.last_report().unwrap().stop_latency_ns.unwrap());
        assert!(!rec.button_held());
    }
    let c = summarize(&caller_side);
    let s = summarize(&engine_side);
    println!(
        "stop latency (request -> thread joined): p50 {} p95 {} p99 {} max {}",
        fmt_ms(c.p50_ns),
        fmt_ms(c.p95_ns),
        fmt_ms(c.p99_ns),
        fmt_ms(c.max_ns)
    );
    println!(
        "stop latency (request -> buttons released): p50 {} p95 {} p99 {}",
        fmt_ms(s.p50_ns),
        fmt_ms(s.p95_ns),
        fmt_ms(s.p99_ns)
    );
    assert!(c.p95_ns < 20 * MS, "p95 stop latency {}", fmt_ms(c.p95_ns));
}

#[test]
fn no_clicks_after_stop_returns() {
    let rec = Recording::new();
    let e = engine(&rec);
    for _ in 0..30 {
        rec.clear();
        e.start(plan(1, StopCondition::Never)).unwrap();
        std::thread::sleep(Duration::from_millis(15));
        e.stop(StopReason::User);
        assert!(e.wait_idle(Duration::from_secs(2)));
        let n = rec.ops().len();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(rec.ops().len(), n, "input after the run ended");
    }
}

#[test]
fn emergency_stop_from_another_thread_wins() {
    let rec = Recording::new();
    let e = engine(&rec);
    e.start(plan(5, StopCondition::Never)).unwrap();
    let h = e.handle();
    std::thread::sleep(Duration::from_millis(20));
    // Emergency from another thread, then an ordinary stop racing it: the
    // ordinary request must not downgrade the recorded reason.
    std::thread::spawn(move || h.stop(StopReason::Emergency)).join().unwrap();
    e.stop(StopReason::User);
    assert!(e.wait_idle(Duration::from_secs(2)));
    assert_eq!(e.last_report().unwrap().stop_reason, Some(StopReason::Emergency));
    // Stopping an idle engine is a harmless no-op.
    e.stop(StopReason::User);
    assert!(!e.is_active());
}

#[test]
fn stop_during_hold_releases_the_button() {
    let rec = Recording::new();
    let e = engine(&rec);
    let mut p = plan(200, StopCondition::Never);
    p.hold_ns = 150 * MS;
    e.start(p).unwrap();
    std::thread::sleep(Duration::from_millis(60)); // inside the first hold
    assert!(rec.button_held());
    e.stop(StopReason::Emergency);
    assert!(e.wait_idle(Duration::from_secs(2)));
    assert!(!rec.button_held());
    let ops = rec.ops();
    assert!(matches!(ops.last().unwrap().op, InputOp::Release { .. }));
}

#[test]
fn countdown_cancel_sends_nothing() {
    let rec = Recording::new();
    let events = Arc::new(Mutex::new(Vec::new()));
    let ev2 = Arc::clone(&events);
    let r2 = rec.clone();
    let e = Engine::with_sink(move |ev| ev2.lock().unwrap().push(ev), move || r2.sink()).unwrap();
    let mut p = plan(10, StopCondition::Never);
    p.start_delay_ns = 5_000 * MS;
    e.start(p).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let snap = e.snapshot();
    assert_eq!(snap.phase, Phase::Countdown);
    assert!(snap.countdown_until_ns.unwrap() > snap.now_ns);
    e.stop(StopReason::Hotkey);
    assert!(e.wait_idle(Duration::from_secs(1)));
    let report = e.last_report().unwrap();
    assert_eq!(report.end, SessionEnd::Finished(EndReason::Cancelled));
    assert!(rec.ops().is_empty());
    let events = events.lock().unwrap().clone();
    assert_eq!(events.first(), Some(&EngineEvent::Phase(Phase::Starting)));
    assert!(events.contains(&EngineEvent::Phase(Phase::Countdown)));
    assert!(!events.contains(&EngineEvent::Phase(Phase::Running)));
    assert!(matches!(events.last(), Some(EngineEvent::Ended(_))));
}

#[test]
fn waits_for_modifier_release() {
    let rec = Recording::new();
    rec.set_modifiers_held(true);
    let e = engine(&rec);
    e.start(plan(10, StopCondition::AfterCount(3))).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(e.snapshot().phase, Phase::WaitingForModifiers);
    assert!(rec.ops().is_empty());
    rec.set_modifiers_held(false);
    assert!(e.wait_idle(Duration::from_secs(2)));
    assert_eq!(rec.ops().len(), 3);
}

#[test]
fn rapid_start_stop_stress() {
    let rec = Recording::new();
    let e = engine(&rec);
    let t = Instant::now();
    for i in 0..1000u32 {
        e.start(plan(1, StopCondition::Never)).unwrap();
        if i % 3 == 0 {
            std::thread::yield_now();
        }
        e.stop(StopReason::User);
        assert!(e.wait_idle(Duration::from_secs(2)), "cycle {i} did not stop");
        assert!(!e.is_active());
        assert!(!rec.button_held());
    }
    println!("1000 start/stop cycles in {:?}", t.elapsed());
}
