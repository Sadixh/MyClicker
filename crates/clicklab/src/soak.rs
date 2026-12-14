//! Long-duration run of the real engine (thread, timer, scheduling) with a
//! recording sink, so it can run for many minutes without moving the mouse.

use crate::cpu_time_ns;
use crate::report::{Section, summary_json, summary_line};
use myclicker_core::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target};
use myclicker_core::runner::InputOp;
use myclicker_core::stats::{LatencyHistogram, fmt_ms};
use myclicker_engine::recording::Recording;
use myclicker_engine::{Engine, StopReason};
use serde_json::json;
use std::time::{Duration, Instant};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::GetCurrentProcess;

fn private_bytes() -> usize {
    let mut m = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the EX struct starts with the base struct; cb says which one it is.
    let _ = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut m as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            m.cb,
        )
    };
    m.PrivateUsage
}

pub fn run(secs: u64, period_ns: u64, precise: bool) -> Result<Section, String> {
    let rate = 1e9 / period_ns as f64;
    let mut s = Section::new(format!(
        "Soak: {} min at {rate:.0} clicks/s, {} (recording sink)",
        secs / 60,
        if precise { "precise" } else { "efficient" }
    ));
    let rec = Recording::new();
    let r2 = rec.clone();
    let engine = Engine::with_sink(|_| {}, move || r2.sink()).map_err(|e| e.to_string())?;
    let plan = ClickPlan {
        period_ns,
        button: MouseButton::Left,
        kind: ClickKind::Single,
        hold_ns: 0,
        stop: StopCondition::Never,
        target: Target::Point { x: 100, y: 100 },
        start_delay_ns: 0,
        precise_timing: precise,
    };
    let mem0 = private_bytes();
    let cpu0 = cpu_time_ns();
    let t0 = Instant::now();
    engine.start(plan).map_err(|e| e.to_string())?;
    // A fixed-size histogram, so the harness itself does not grow during the run.
    // It records deviation from the period: log buckets are fine-grained near
    // zero but too coarse for the raw ~10 ms gaps.
    let mut devs = LatencyHistogram::default();
    let mut last: Option<Instant> = None;
    let mut first: Option<Instant> = None;
    let mut clicks = 0u64;
    let mut mem_samples = Vec::new();
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(5));
        let ops = rec.ops();
        rec.clear();
        for o in ops {
            if matches!(o.op, InputOp::Click { .. }) {
                if let Some(l) = last {
                    let g = o.at.duration_since(l).as_nanos() as u64;
                    devs.record(g.abs_diff(period_ns));
                }
                first.get_or_insert(o.at);
                last = Some(o.at);
                clicks += 1;
            }
        }
        mem_samples.push(private_bytes());
    }
    engine.stop_and_wait(StopReason::User, Duration::from_secs(2));
    let wall = t0.elapsed();
    let cpu = cpu_time_ns().saturating_sub(cpu0);
    let r = engine.last_report().ok_or("no report")?;
    let ds = devs.summary();
    let span = match (first, last) {
        (Some(a), Some(b)) => b.duration_since(a).as_nanos() as u64,
        _ => 0,
    };
    // Skipped deadlines are part of the schedule, so they count toward the ideal span.
    let ideal = period_ns * (clicks.saturating_sub(1) + r.skipped);
    s.line(format!(
        "{} clicks in {:.0} s; engine counted {}, skipped {}, failed {}",
        clicks,
        wall.as_secs_f64(),
        r.clicks,
        r.skipped,
        r.failed
    ));
    s.line(summary_line("Engine lateness vs deadline", &r.lateness));
    s.line("Deviation percentiles come from a log-bucket histogram (upper bucket edge), as in the app.");
    s.line(summary_line("Gap deviation from the period", &ds));
    s.line(format!(
        "Drift over the run: {} ({} observed vs {} ideal)",
        fmt_ms(span.abs_diff(ideal)),
        fmt_ms(span),
        fmt_ms(ideal)
    ));
    let cpu_pct = cpu as f64 / wall.as_nanos() as f64 * 100.0;
    s.line(format!("Process CPU: {cpu_pct:.2}% of one core"));
    let mem_first = mem_samples.first().copied().unwrap_or(mem0);
    let mem_last = mem_samples.last().copied().unwrap_or(mem0);
    s.line(format!(
        "Private memory: {:.2} MB at start, {:.2} MB after the first 5 s, {:.2} MB at the end",
        mem0 as f64 / 1048576.0,
        mem_first as f64 / 1048576.0,
        mem_last as f64 / 1048576.0
    ));
    s.check(r.failed == 0 && r.clicks == clicks, "every scheduled click delivered, none failed");
    s.check(span.abs_diff(ideal) < period_ns, "drift under one period over the whole run");
    s.check(mem_last <= mem_first + 512 * 1024, "no memory growth beyond 0.5 MB");
    s.check(!rec.button_held(), "no button left held");
    s.set("clicks", json!(clicks));
    s.set("skipped", json!(r.skipped));
    s.set("lateness", summary_json(&r.lateness));
    s.set("gap_deviation", summary_json(&ds));
    s.set("drift_ns", json!(span as i64 - ideal as i64));
    s.set("cpu_percent_one_core", json!(cpu_pct));
    s.set("private_bytes", json!({"start": mem0, "first_sample": mem_first, "end": mem_last}));
    Ok(s)
}
