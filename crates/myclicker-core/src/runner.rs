//! The click scheduler: turns a [`ClickPlan`] into timed input operations.
//!
//! The scheduler is pure logic over a [`Backend`] trait, so every timing and
//! stopping rule is tested here with a virtual clock. The Windows engine
//! supplies a backend built on a high-resolution waitable timer and `SendInput`.
//!
//! Rules:
//! * Deadlines are absolute (`start + n × period`), so small wake-up delays never
//!   accumulate into drift.
//! * If the thread falls half a period or more behind (system stall, sleep),
//!   missed clicks are skipped, never replayed in a burst.
//! * Every exit path releases a held button before returning.
//! * Repeated input failures (for example a locked desktop) end the run.

use crate::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target};
use crate::stats::LatencyHistogram;
use std::fmt;

/// How long to wait for the user to let go of Ctrl/Alt/Shift/Win before the
/// first click. Clicking while a modifier is held would send Ctrl+click etc.
pub const MODIFIER_WAIT_NS: u64 = 3_000_000_000;
/// Poll interval while waiting for modifiers.
pub const MODIFIER_POLL_NS: u64 = 10_000_000;
/// Consecutive failed input operations that end a run.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// Result of a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// The deadline passed.
    Reached,
    /// A stop was requested.
    Stopped,
}

/// One input operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputOp {
    /// Press and release (twice for a double click) in a single atomic batch.
    Click {
        /// Button.
        button: MouseButton,
        /// Where.
        target: Target,
        /// Two press/release pairs.
        double: bool,
    },
    /// Press and keep holding.
    Press {
        /// Button.
        button: MouseButton,
        /// Where.
        target: Target,
    },
    /// Release a held button.
    Release {
        /// Button.
        button: MouseButton,
    },
}

/// Why input could not be delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFailure {
    /// Windows accepted none of the events (for example the desktop is locked
    /// or a secure desktop such as UAC is active).
    Rejected(u32),
    /// Only part of a batch was delivered.
    Partial,
}

impl fmt::Display for InputFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InputFailure::Rejected(code) if *code != 0 => {
                write!(f, "Windows rejected the input (error {code})")
            }
            InputFailure::Rejected(_) => write!(f, "Windows rejected the input"),
            InputFailure::Partial => write!(f, "Windows accepted only part of the input"),
        }
    }
}

/// Progress notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunEvent {
    /// Countdown began; the first click is due at `until_ns`.
    Countdown {
        /// Monotonic deadline.
        until_ns: u64,
    },
    /// Waiting for modifier keys to be released.
    WaitingForModifiers,
    /// Clicking began at `at_ns`.
    Started {
        /// Monotonic time.
        at_ns: u64,
    },
    /// A click action completed.
    Clicked {
        /// Total actions so far.
        total: u64,
    },
}

/// Everything the scheduler needs from the platform.
pub trait Backend {
    /// Monotonic time in nanoseconds.
    fn now_ns(&mut self) -> u64;
    /// Blocks until `deadline_ns` or until a stop is requested, whichever comes first.
    fn wait_until(&mut self, deadline_ns: u64) -> Wait;
    /// Delivers an input operation.
    fn send(&mut self, op: InputOp) -> Result<(), InputFailure>;
    /// True while Ctrl, Alt, Shift or Win is physically held.
    fn modifiers_held(&mut self) -> bool;
    /// Receives progress notifications.
    fn event(&mut self, ev: RunEvent);
}

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// The count or duration was reached.
    Completed,
    /// Stopped by the user or the app after clicking began.
    Stopped,
    /// Stopped during the countdown or modifier wait; no click was sent.
    Cancelled,
    /// Modifier keys stayed held; nothing was clicked.
    ModifiersHeld,
    /// Input kept failing.
    InputFailed(InputFailure),
}

/// What happened during a run.
#[derive(Clone, Debug)]
pub struct RunReport {
    /// Why it ended.
    pub reason: EndReason,
    /// Completed click actions.
    pub clicks: u64,
    /// Actions skipped because the scheduler fell behind by half a period or more.
    pub skipped: u64,
    /// Actions Windows did not accept (counted only while the run continued).
    pub failed: u64,
    /// How late each action started relative to its deadline.
    pub lateness: LatencyHistogram,
    /// When clicking began, if it did.
    pub started_ns: Option<u64>,
    /// When the run ended.
    pub ended_ns: u64,
}

struct Run<'a, B: Backend> {
    b: &'a mut B,
    plan: &'a ClickPlan,
    held: Option<MouseButton>,
    failures: u32,
}

enum Step {
    /// The operation was delivered.
    Done,
    /// The operation failed, but not often enough to end the run.
    Missed,
    /// The run must end.
    End(EndReason),
}

impl<B: Backend> Run<'_, B> {
    fn send(&mut self, op: InputOp) -> Step {
        match self.b.send(op) {
            Ok(()) => {
                self.failures = 0;
                Step::Done
            }
            Err(e) => {
                self.failures += 1;
                if self.failures >= MAX_CONSECUTIVE_FAILURES {
                    Step::End(EndReason::InputFailed(e))
                } else {
                    Step::Missed
                }
            }
        }
    }

    fn release_held(&mut self) {
        if let Some(button) = self.held.take() {
            // Best effort; retried once because a stuck button is the worst outcome.
            if self.b.send(InputOp::Release { button }).is_err() {
                let _ = self.b.send(InputOp::Release { button });
            }
        }
    }

    /// One click action (single or double), honouring the press duration.
    fn action(&mut self) -> Step {
        let button = self.plan.button;
        let target = self.plan.target;
        let double = self.plan.kind == ClickKind::Double;
        if self.plan.hold_ns == 0 {
            return self.send(InputOp::Click { button, target, double });
        }
        let presses = if double { 2 } else { 1 };
        let mut result = Step::Done;
        for i in 0..presses {
            if i > 0 {
                let gap_end = self.b.now_ns() + self.plan.hold_ns;
                if self.b.wait_until(gap_end) == Wait::Stopped {
                    return Step::End(EndReason::Stopped);
                }
            }
            match self.send(InputOp::Press { button, target }) {
                Step::End(r) => {
                    // The press may have partly happened; release to be safe.
                    self.held = Some(button);
                    return Step::End(r);
                }
                Step::Missed => result = Step::Missed,
                Step::Done => {}
            }
            self.held = Some(button);
            let release_at = self.b.now_ns() + self.plan.hold_ns;
            let waited = self.b.wait_until(release_at);
            let step = self.send(InputOp::Release { button });
            // The button counts as held until a release succeeds, so
            // `release_held` retries a failed one when the run ends.
            if matches!(step, Step::Done) {
                self.held = None;
            }
            if waited == Wait::Stopped {
                return Step::End(EndReason::Stopped);
            }
            match step {
                Step::End(r) => return Step::End(r),
                Step::Missed => result = Step::Missed,
                Step::Done => {}
            }
        }
        result
    }
}

/// Executes a plan to completion or until stopped.
pub fn run<B: Backend>(plan: &ClickPlan, backend: &mut B) -> RunReport {
    let mut report = RunReport {
        reason: EndReason::Cancelled,
        clicks: 0,
        skipped: 0,
        failed: 0,
        lateness: LatencyHistogram::default(),
        started_ns: None,
        ended_ns: 0,
    };
    let mut run = Run { b: backend, plan, held: None, failures: 0 };

    // Countdown.
    if plan.start_delay_ns > 0 {
        let until = run.b.now_ns() + plan.start_delay_ns;
        run.b.event(RunEvent::Countdown { until_ns: until });
        if run.b.wait_until(until) == Wait::Stopped {
            report.ended_ns = run.b.now_ns();
            return report;
        }
    }

    // Wait for modifier keys to be released.
    if run.b.modifiers_held() {
        run.b.event(RunEvent::WaitingForModifiers);
        let give_up = run.b.now_ns() + MODIFIER_WAIT_NS;
        loop {
            let next = run.b.now_ns() + MODIFIER_POLL_NS;
            if run.b.wait_until(next) == Wait::Stopped {
                report.ended_ns = run.b.now_ns();
                return report;
            }
            if !run.b.modifiers_held() {
                break;
            }
            if run.b.now_ns() >= give_up {
                report.reason = EndReason::ModifiersHeld;
                report.ended_ns = run.b.now_ns();
                return report;
            }
        }
    }

    let t0 = run.b.now_ns();
    report.started_ns = Some(t0);
    run.b.event(RunEvent::Started { at_ns: t0 });
    let period = plan.period_ns.max(1);
    let mut next = t0;

    let reason = loop {
        match plan.stop {
            StopCondition::AfterCount(n) if report.clicks >= n => break EndReason::Completed,
            StopCondition::AfterDuration(d) if next.saturating_sub(t0) >= d => {
                break EndReason::Completed;
            }
            _ => {}
        }
        // Also called for the first click so a stop that arrived during
        // start-up is honoured before any input is sent.
        if run.b.wait_until(next) == Wait::Stopped {
            break EndReason::Stopped;
        }
        let fired = run.b.now_ns();
        report.lateness.record(fired.saturating_sub(next));
        match run.action() {
            Step::Done => {
                report.clicks += 1;
                run.b.event(RunEvent::Clicked { total: report.clicks });
            }
            Step::Missed => report.failed += 1,
            Step::End(r) => break r,
        }

        next += period;
        let now = run.b.now_ns();
        if now >= next + period / 2 {
            // Badly behind (system stall, sleep): skip every deadline that has
            // passed and resume on the grid. Consecutive clicks are therefore
            // never closer than half a period; missed clicks are not replayed.
            let behind = (now - next) / period + 1;
            report.skipped += behind;
            next += behind * period;
        }
    };
    run.release_held();
    report.reason = reason;
    report.ended_ns = run.b.now_ns();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::NS_PER_MS;

    /// Virtual-time backend. Waits jump the clock to the deadline plus a
    /// configurable delay; stops can be scheduled at a virtual time.
    #[derive(Default)]
    struct Fake {
        now: u64,
        wake_delay: u64,
        stop_at: Option<u64>,
        stop_requested: bool,
        ops: Vec<(u64, InputOp)>,
        events: Vec<RunEvent>,
        modifiers_until: u64,
        fail_from: Option<usize>,
        /// Indices of individual ops that fail.
        fail_ops: Vec<usize>,
        send_cost: u64,
        stall_once: Option<(u64, u64)>,
    }

    impl Backend for Fake {
        fn now_ns(&mut self) -> u64 {
            self.now
        }
        fn wait_until(&mut self, deadline: u64) -> Wait {
            if self.stop_requested {
                return Wait::Stopped;
            }
            let target = deadline.max(self.now) + self.wake_delay;
            if let Some(s) = self.stop_at
                && s <= target
            {
                self.now = self.now.max(s);
                self.stop_requested = true;
                return Wait::Stopped;
            }
            self.now = target;
            if let Some((at, extra)) = self.stall_once
                && self.now >= at
            {
                self.now += extra;
                self.stall_once = None;
            }
            Wait::Reached
        }
        fn send(&mut self, op: InputOp) -> Result<(), InputFailure> {
            let n = self.ops.len();
            self.ops.push((self.now, op));
            self.now += self.send_cost;
            match self.fail_from {
                Some(f) if n >= f => Err(InputFailure::Rejected(5)),
                _ if self.fail_ops.contains(&n) => Err(InputFailure::Rejected(5)),
                _ => Ok(()),
            }
        }
        fn modifiers_held(&mut self) -> bool {
            self.now < self.modifiers_until
        }
        fn event(&mut self, ev: RunEvent) {
            self.events.push(ev);
        }
    }

    fn plan(period_ms: u64) -> ClickPlan {
        ClickPlan {
            period_ns: period_ms * NS_PER_MS,
            button: MouseButton::Left,
            kind: ClickKind::Single,
            hold_ns: 0,
            stop: StopCondition::Never,
            target: Target::Cursor,
            start_delay_ns: 0,
            precise_timing: false,
        }
    }

    fn click_times(f: &Fake) -> Vec<u64> {
        f.ops
            .iter()
            .filter(|(_, op)| matches!(op, InputOp::Click { .. } | InputOp::Press { .. }))
            .map(|(t, _)| *t)
            .collect()
    }

    #[test]
    fn count_mode_clicks_exactly_n_times_on_schedule() {
        let mut p = plan(10);
        p.stop = StopCondition::AfterCount(5);
        let mut f = Fake::default();
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Completed);
        assert_eq!(r.clicks, 5);
        let ms: Vec<u64> = click_times(&f).iter().map(|t| t / NS_PER_MS).collect();
        assert_eq!(ms, vec![0, 10, 20, 30, 40]);
        assert_eq!(r.lateness.summary().max_ns, 0);
    }

    #[test]
    fn duration_mode_stops_before_the_deadline() {
        let mut p = plan(100);
        p.stop = StopCondition::AfterDuration(1_000 * NS_PER_MS);
        let mut f = Fake::default();
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Completed);
        assert_eq!(r.clicks, 10); // 0, 100, ..., 900 ms
        let mut p = plan(300);
        p.stop = StopCondition::AfterDuration(1_000 * NS_PER_MS);
        let mut f = Fake::default();
        assert_eq!(run(&p, &mut f).clicks, 4); // 0, 300, 600, 900
        // A duration shorter than one period still clicks once.
        let mut p = plan(500);
        p.stop = StopCondition::AfterDuration(NS_PER_MS);
        let mut f = Fake::default();
        assert_eq!(run(&p, &mut f).clicks, 1);
    }

    #[test]
    fn deadlines_are_absolute_so_delays_do_not_drift() {
        let mut p = plan(10);
        p.stop = StopCondition::AfterCount(1000);
        let mut f = Fake { wake_delay: 300_000, send_cost: 50_000, ..Fake::default() };
        let r = run(&p, &mut f);
        let times = click_times(&f);
        // Click n happens at n*10ms + 0.3ms wake delay; no accumulation.
        assert_eq!(times[999], 999 * 10 * NS_PER_MS + 300_000);
        assert_eq!(r.skipped, 0);
        assert_eq!(r.lateness.summary().max_ns, 300_000);
    }

    #[test]
    fn stalls_skip_missed_clicks_instead_of_bursting() {
        let mut p = plan(10);
        p.stop = StopCondition::AfterCount(10);
        // At t=30ms the thread stalls for 95 ms.
        let mut f = Fake { stall_once: Some((30 * NS_PER_MS, 95 * NS_PER_MS)), ..Fake::default() };
        let r = run(&p, &mut f);
        let ms: Vec<u64> = click_times(&f).iter().map(|t| t / NS_PER_MS).collect();
        // Clicks at 0,10,20 then the 30 ms click fires late at 125 ms; the
        // missed ones are skipped and the schedule resumes on the grid.
        assert_eq!(ms[..5], [0, 10, 20, 125, 130]);
        assert!(ms.windows(2).all(|w| w[1] - w[0] >= 5), "no burst: {ms:?}");
        assert_eq!(r.skipped, 9);
        assert_eq!(r.clicks, 10);
    }

    #[test]
    fn stop_ends_run_and_never_leaves_button_held() {
        let mut p = plan(100);
        p.hold_ns = 50 * NS_PER_MS;
        let mut f = Fake { stop_at: Some(220 * NS_PER_MS), ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Stopped);
        let presses = f.ops.iter().filter(|(_, o)| matches!(o, InputOp::Press { .. })).count();
        let releases = f.ops.iter().filter(|(_, o)| matches!(o, InputOp::Release { .. })).count();
        assert_eq!(presses, releases, "{:?}", f.ops);
        // Stop during a hold: press at 200, stop at 220 must release.
        let mut f = Fake { stop_at: Some(225 * NS_PER_MS), ..Fake::default() };
        p.stop = StopCondition::Never;
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Stopped);
        assert!(matches!(f.ops.last(), Some((_, InputOp::Release { .. }))));
        let presses = f.ops.iter().filter(|(_, o)| matches!(o, InputOp::Press { .. })).count();
        let releases = f.ops.iter().filter(|(_, o)| matches!(o, InputOp::Release { .. })).count();
        assert_eq!(presses, releases);
    }

    #[test]
    fn double_click_with_hold_presses_twice() {
        let mut p = plan(1000);
        p.kind = ClickKind::Double;
        p.hold_ns = 20 * NS_PER_MS;
        p.stop = StopCondition::AfterCount(2);
        let mut f = Fake::default();
        let r = run(&p, &mut f);
        assert_eq!(r.clicks, 2);
        let seq: Vec<(u64, bool)> =
            f.ops.iter().map(|(t, o)| (t / NS_PER_MS, matches!(o, InputOp::Press { .. }))).collect();
        assert_eq!(
            seq,
            vec![
                (0, true),
                (20, false),
                (40, true),
                (60, false),
                (1000, true),
                (1020, false),
                (1040, true),
                (1060, false)
            ]
        );
    }

    #[test]
    fn double_click_without_hold_is_one_atomic_op() {
        let mut p = plan(50);
        p.kind = ClickKind::Double;
        p.stop = StopCondition::AfterCount(3);
        let mut f = Fake::default();
        run(&p, &mut f);
        assert_eq!(f.ops.len(), 3);
        assert!(f.ops.iter().all(|(_, o)| matches!(o, InputOp::Click { double: true, .. })));
    }

    #[test]
    fn countdown_can_be_cancelled_without_clicking() {
        let mut p = plan(10);
        p.start_delay_ns = 3_000 * NS_PER_MS;
        let mut f = Fake { stop_at: Some(1_000 * NS_PER_MS), ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Cancelled);
        assert_eq!(r.clicks, 0);
        assert!(f.ops.is_empty());
        assert_eq!(f.events[0], RunEvent::Countdown { until_ns: 3_000 * NS_PER_MS });
    }

    #[test]
    fn countdown_then_clicks() {
        let mut p = plan(10);
        p.start_delay_ns = 2_000 * NS_PER_MS;
        p.stop = StopCondition::AfterCount(2);
        let mut f = Fake::default();
        let r = run(&p, &mut f);
        assert_eq!(r.started_ns, Some(2_000 * NS_PER_MS));
        assert_eq!(click_times(&f), vec![2_000 * NS_PER_MS, 2_010 * NS_PER_MS]);
    }

    #[test]
    fn waits_for_modifiers_then_gives_up() {
        let mut p = plan(10);
        p.stop = StopCondition::AfterCount(1);
        let mut f = Fake { modifiers_until: 500 * NS_PER_MS, ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Completed);
        assert!(f.ops[0].0 >= 500 * NS_PER_MS);
        assert!(f.events.contains(&RunEvent::WaitingForModifiers));

        let mut f = Fake { modifiers_until: u64::MAX, ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::ModifiersHeld);
        assert!(f.ops.is_empty());
    }

    #[test]
    fn repeated_failures_end_the_run() {
        let p = plan(10);
        let mut f = Fake { fail_from: Some(4), ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::InputFailed(InputFailure::Rejected(5)));
        // 4 successes, then 3 failures; failed attempts are not counted as clicks.
        assert_eq!(f.ops.len(), 4 + MAX_CONSECUTIVE_FAILURES as usize);
        assert_eq!(r.clicks, 4);
        assert_eq!(r.failed, 2);
    }

    #[test]
    fn failed_release_is_retried_when_the_run_ends() {
        let mut p = plan(100);
        p.hold_ns = 50 * NS_PER_MS;
        // Press at 0 succeeds; the stop arrives during the hold and the
        // release that follows fails once. The run must retry it.
        let mut f = Fake { stop_at: Some(20 * NS_PER_MS), fail_ops: vec![1], ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Stopped);
        let releases = f.ops.iter().filter(|(_, o)| matches!(o, InputOp::Release { .. })).count();
        assert_eq!(releases, 2, "{:?}", f.ops);
        assert!(matches!(f.ops.last(), Some((_, InputOp::Release { .. }))));
    }

    #[test]
    fn failure_during_hold_still_releases() {
        let mut p = plan(100);
        p.hold_ns = 10 * NS_PER_MS;
        // Fail every op from the first press onwards.
        let mut f = Fake { fail_from: Some(0), ..Fake::default() };
        let r = run(&p, &mut f);
        assert!(matches!(r.reason, EndReason::InputFailed(_)));
        assert!(matches!(f.ops.last(), Some((_, InputOp::Release { .. }))));
    }

    #[test]
    fn stop_before_first_click_after_start() {
        let p = plan(10);
        let mut f = Fake { stop_requested: true, ..Fake::default() };
        let r = run(&p, &mut f);
        assert_eq!(r.reason, EndReason::Stopped);
        assert_eq!(r.clicks, 0);
        assert!(f.ops.is_empty());
    }
}
