//! Engine tests with real input: the engine clicks the target window through
//! SendInput and the window reports what arrived.

use crate::report::{Section, summary_json, summary_line};
use crate::target::{Event, Kind, Target};
use crate::{Abort, cpu_time_ns};
use myclicker_core::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target as ClickTarget};
use myclicker_core::stats::{fmt_ms, summarize};
use myclicker_engine::{Engine, SessionReport, StopReason};
use serde_json::json;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};

const MS: u64 = 1_000_000;

pub struct Bench<'a> {
    pub target: &'a Target,
    pub engine: &'a Engine,
    pub abort: &'a Abort,
}

fn plan(
    period_ns: u64,
    button: MouseButton,
    kind: ClickKind,
    stop: StopCondition,
    at: (i32, i32),
    precise: bool,
) -> ClickPlan {
    ClickPlan {
        period_ns,
        button,
        kind,
        hold_ns: 0,
        stop,
        target: ClickTarget::Point { x: at.0, y: at.1 },
        start_delay_ns: 0,
        precise_timing: precise,
    }
}

/// True if Windows thinks any mouse button is down.
pub fn any_button_held() -> bool {
    // SAFETY: plain state queries.
    unsafe { [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| GetAsyncKeyState(i32::from(k.0)) < 0) }
}

fn downs(ev: &[Event]) -> Vec<&Event> {
    ev.iter().filter(|e| e.kind.is_down()).collect()
}

/// Down and up counts match for every button.
fn balanced(ev: &[Event]) -> bool {
    let n = |k: Kind| ev.iter().filter(|e| e.kind == k).count();
    n(Kind::LeftDown) == n(Kind::LeftUp)
        && n(Kind::RightDown) == n(Kind::RightUp)
        && n(Kind::MiddleDown) == n(Kind::MiddleUp)
}

fn gaps_ns(ev: &[&Event]) -> Vec<u64> {
    ev.windows(2).map(|w| w[1].at.duration_since(w[0].at).as_nanos() as u64).collect()
}

impl Bench<'_> {
    fn run(&self, plan: ClickPlan, timeout: Duration) -> Result<SessionReport, String> {
        self.abort.check()?;
        if let ClickTarget::Point { x, y } = plan.target
            && !self.target.owns_point(x, y)
        {
            return Err(format!("something covers the target at {x}, {y}; not clicking"));
        }
        self.engine.start(plan).map_err(|e| e.to_string())?;
        if !self.engine.wait_idle(timeout) {
            self.engine.stop_and_wait(StopReason::User, Duration::from_secs(2));
            return Err("run did not finish in time".into());
        }
        // Let the target process the last messages.
        std::thread::sleep(Duration::from_millis(60));
        let r = self.engine.last_report().ok_or("no report")?;
        if r.stop_reason == Some(StopReason::Emergency) {
            self.abort.set();
            return Err("stopped with Esc".into());
        }
        Ok(r)
    }

    pub fn coordinates(&self) -> Result<Section, String> {
        let mut s = Section::new("Coordinates and tagging");
        let r = self.target.rect();
        let points = [
            self.target.center(),
            (r.left + 6, r.top + 6),
            (r.right - 7, r.top + 6),
            (r.left + 6, r.bottom - 7),
            (r.right - 7, r.bottom - 7),
        ];
        let mut all_ok = true;
        let mut total = 0;
        for p in points {
            self.target.clear();
            self.run(
                plan(20 * MS, MouseButton::Left, ClickKind::Single, StopCondition::AfterCount(2), p, false),
                Duration::from_secs(3),
            )?;
            let ev = self.target.take();
            total += ev.len();
            let ok = ev.len() == 4 && ev.iter().all(|e| e.x == p.0 && e.y == p.1 && e.tagged);
            if !ok {
                s.line(format!(
                    "point {p:?}: got {:?}",
                    ev.iter().map(|e| (e.kind, e.x, e.y, e.tagged)).collect::<Vec<_>>()
                ));
            }
            all_ok &= ok;
        }
        s.check(
            all_ok,
            format!("{} points, {total} button messages, every one at the exact pixel and tagged MYCL", points.len()),
        );
        s.check(!any_button_held(), "no button left held");
        s.set("points", json!(points.len()));
        Ok(s)
    }

    pub fn buttons(&self) -> Result<Section, String> {
        let mut s = Section::new("Buttons and click types");
        let at = self.target.center();
        for button in MouseButton::ALL {
            for kind in ClickKind::ALL {
                self.target.clear();
                let actions = 3u64;
                self.run(
                    plan(60 * MS, button, kind, StopCondition::AfterCount(actions), at, false),
                    Duration::from_secs(3),
                )?;
                let ev = self.target.take();
                let want_down = match button {
                    MouseButton::Left => Kind::LeftDown,
                    MouseButton::Right => Kind::RightDown,
                    MouseButton::Middle => Kind::MiddleDown,
                };
                let per = if kind == ClickKind::Double { 2 } else { 1 };
                let n_down = ev.iter().filter(|e| e.kind == want_down).count() as u64;
                let only_this = downs(&ev).iter().all(|e| e.kind == want_down);
                let ok = n_down == actions * per && only_this && balanced(&ev) && ev.iter().all(|e| e.tagged);
                s.check(
                    ok,
                    format!(
                        "{} {}: {n_down} presses for {actions} actions, all released",
                        button.label(),
                        kind.label().to_lowercase()
                    ),
                );
            }
        }
        s.check(!any_button_held(), "no button left held");
        Ok(s)
    }

    pub fn timing(&self, name: &str, period_ns: u64, clicks: u64, precise: bool) -> Result<Section, String> {
        let mut s = Section::new(name);
        let at = self.target.center();
        self.target.clear();
        let cpu0 = cpu_time_ns();
        let t0 = Instant::now();
        let r = self.run(
            plan(period_ns, MouseButton::Left, ClickKind::Single, StopCondition::AfterCount(clicks), at, precise),
            Duration::from_nanos(period_ns * clicks) + Duration::from_secs(5),
        )?;
        let wall = t0.elapsed();
        let cpu = cpu_time_ns().saturating_sub(cpu0);
        let ev = self.target.take();
        let d = downs(&ev);
        let gaps = gaps_ns(&d);
        let dev: Vec<u64> = gaps.iter().map(|g| g.abs_diff(period_ns)).collect();
        let gs = summarize(&gaps);
        let ds = summarize(&dev);
        s.line(format!(
            "period {} · {} clicks · {} timing",
            fmt_ms(period_ns),
            clicks,
            if precise { "precise" } else { "efficient" }
        ));
        s.check(
            d.len() as u64 == clicks && r.clicks == clicks && r.failed == 0,
            format!("received {} of {} clicks (engine: {} done, {} failed)", d.len(), clicks, r.clicks, r.failed),
        );
        // A deadline missed by more than half a period is skipped rather than
        // made up with a burst; the run still delivers the requested count.
        s.line(format!("Deadlines skipped after a stall: {}", r.skipped));
        s.set("skipped", json!(r.skipped));
        s.check(balanced(&ev) && !any_button_held(), "every press released");
        s.line(summary_line("Engine lateness vs deadline", &r.lateness));
        s.line(summary_line("Gap between presses at the window", &gs));
        s.line(summary_line("Gap deviation from the period", &ds));
        if let (Some(first), Some(last)) = (d.first(), d.last()) {
            let span = last.at.duration_since(first.at).as_nanos() as u64;
            // Skipped deadlines are part of the schedule, so they count toward the ideal span.
            let ideal = period_ns * (d.len() as u64 - 1 + r.skipped);
            s.line(format!(
                "Drift over the run: {} ({} observed vs {} ideal)",
                fmt_ms(span.abs_diff(ideal)),
                fmt_ms(span),
                fmt_ms(ideal)
            ));
            s.set("drift_ns", json!(span as i64 - ideal as i64));
        }
        let cpu_pct = cpu as f64 / wall.as_nanos() as f64 * 100.0;
        s.line(format!("ClickLab process CPU while clicking (engine and target window): {cpu_pct:.1}% of one core"));
        s.set("period_ns", json!(period_ns));
        s.set("precise", json!(precise));
        s.set("received", json!(d.len()));
        s.set("engine_lateness", summary_json(&r.lateness));
        s.set("gaps", summary_json(&gs));
        s.set("gap_deviation", summary_json(&ds));
        s.set("cpu_percent_one_core", json!(cpu_pct));
        s.set("high_resolution_timer", json!(r.high_resolution_timer));
        Ok(s)
    }

    pub fn stop_latency(&self, runs: usize) -> Result<Section, String> {
        let mut s = Section::new("Stop latency (engine stop request)");
        let at = self.target.center();
        let mut joined = Vec::new();
        let mut reported = Vec::new();
        let mut late_presses = 0;
        let mut seed = 0x2545_F491_u64;
        self.target.clear();
        for _ in 0..runs {
            self.abort.check()?;
            if !self.target.owns_point(at.0, at.1) {
                return Err("something covers the target; not clicking".into());
            }
            self.engine
                .start(plan(5 * MS, MouseButton::Left, ClickKind::Single, StopCondition::Never, at, false))
                .map_err(|e| e.to_string())?;
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            std::thread::sleep(Duration::from_millis(40 + seed % 50));
            let t0 = Instant::now();
            self.engine.stop(StopReason::User);
            let ok = self.engine.wait_idle(Duration::from_secs(2));
            let t1 = Instant::now();
            if !ok {
                return Err("engine did not stop within 2 s".into());
            }
            joined.push(t1.duration_since(t0).as_nanos() as u64);
            let r = self.engine.last_report().ok_or("no report")?;
            if r.stop_reason == Some(StopReason::Emergency) {
                self.abort.set();
                return Err("stopped with Esc".into());
            }
            if let Some(l) = r.stop_latency_ns {
                reported.push(l);
            }
            std::thread::sleep(Duration::from_millis(30));
            let ev = self.target.take();
            late_presses += ev.iter().filter(|e| e.kind.is_down() && e.at > t1).count();
            if !balanced(&ev) || any_button_held() {
                s.check(false, "a press was not released after stop");
                return Ok(s);
            }
        }
        let js = summarize(&joined);
        let rs = summarize(&reported);
        s.line(format!("{runs} runs at 200 clicks/s, stopped at random moments"));
        s.line(summary_line("stop() to engine idle (measured here)", &js));
        s.line(summary_line("Stop request to buttons released (engine's own measure)", &rs));
        s.check(js.p99_ns < 20 * MS, "p99 under the 20 ms target");
        s.check(late_presses == 0, format!("presses that arrived after stop returned: {late_presses}"));
        s.check(!any_button_held(), "no button left held");
        s.set("to_idle", summary_json(&js));
        s.set("to_released", summary_json(&rs));
        Ok(s)
    }

    pub fn cycles(&self, n: usize) -> Result<Section, String> {
        let mut s = Section::new("Start/stop stress");
        let at = self.target.center();
        self.target.clear();
        let t0 = Instant::now();
        for i in 0..n {
            self.abort.check()?;
            if !self.target.owns_point(at.0, at.1) {
                return Err("something covers the target; not clicking".into());
            }
            self.engine
                .start(plan(2 * MS, MouseButton::Left, ClickKind::Single, StopCondition::Never, at, false))
                .map_err(|e| e.to_string())?;
            std::thread::sleep(Duration::from_millis((i % 6) as u64));
            if !self.engine.stop_and_wait(StopReason::User, Duration::from_secs(2)) {
                s.check(false, format!("cycle {i}: engine did not stop"));
                return Ok(s);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
        let ev = self.target.take();
        s.line(format!("{n} cycles in {:.1} s, {} presses received", t0.elapsed().as_secs_f64(), downs(&ev).len()));
        s.check(balanced(&ev), "every press released");
        s.check(!any_button_held(), "no button left held");
        s.check(ev.iter().all(|e| e.tagged), "all events tagged");
        Ok(s)
    }
}
