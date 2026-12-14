//! The automation engine: one dedicated thread per run.
//!
//! The engine never touches the UI. It runs the core scheduler on its own
//! high-priority thread with a high-resolution timer, publishes progress
//! through atomics, and calls a notifier on phase changes. Stopping is a flag
//! plus an event the thread is always waiting on, so it takes effect within
//! microseconds from any thread (UI, hotkey thread, session handlers).

use crate::display::make_thread_dpi_aware;
use crate::input::{InputSink, SendInputSink, VirtualScreen, virtual_screen};
use crate::timer::{Event, Timer};
use myclicker_core::model::{ClickPlan, Target};
use myclicker_core::runner::{self, Backend, EndReason, InputFailure, InputOp, RunEvent, Wait};
use myclicker_core::stats::Summary;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadInformation, SetThreadPriority, THREAD_POWER_THROTTLING_CURRENT_VERSION,
    THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, THREAD_PRIORITY_HIGHEST,
    ThreadPowerThrottling, WaitForSingleObject,
};

/// What the engine is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Phase {
    /// Not running.
    Idle = 0,
    /// Thread starting.
    Starting = 1,
    /// Counting down before the first click.
    Countdown = 2,
    /// Waiting for the user to release modifier keys.
    WaitingForModifiers = 3,
    /// Clicking.
    Running = 4,
}

impl Phase {
    fn from_u8(v: u8) -> Phase {
        match v {
            1 => Phase::Starting,
            2 => Phase::Countdown,
            3 => Phase::WaitingForModifiers,
            4 => Phase::Running,
            _ => Phase::Idle,
        }
    }
}

/// Who or what asked the engine to stop. Higher values win when several
/// requests race, so an emergency stop is never reported as an ordinary one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum StopReason {
    /// The Stop button.
    User = 1,
    /// The start/stop shortcut.
    Hotkey = 2,
    /// The app is closing.
    Exit = 3,
    /// Displays changed and the fixed point is no longer valid.
    DisplayChanged = 4,
    /// The session was locked, disconnected or is ending.
    SessionChange = 5,
    /// The system is going to sleep.
    Suspend = 6,
    /// The emergency stop shortcut.
    Emergency = 7,
}

impl StopReason {
    fn from_u8(v: u8) -> Option<StopReason> {
        Some(match v {
            1 => StopReason::User,
            2 => StopReason::Hotkey,
            3 => StopReason::Exit,
            4 => StopReason::DisplayChanged,
            5 => StopReason::SessionChange,
            6 => StopReason::Suspend,
            7 => StopReason::Emergency,
            _ => return None,
        })
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    /// The scheduler returned normally.
    Finished(EndReason),
    /// The automation thread panicked; buttons were released.
    Crashed,
    /// The timer could not be created; nothing was clicked.
    TimerUnavailable,
}

/// Summary of a finished run.
#[derive(Clone, Debug)]
pub struct SessionReport {
    /// Run number (increments per start).
    pub session: u64,
    /// How it ended.
    pub end: SessionEnd,
    /// Who requested the stop, if anyone.
    pub stop_reason: Option<StopReason>,
    /// Completed click actions.
    pub clicks: u64,
    /// Actions skipped after stalls.
    pub skipped: u64,
    /// Actions Windows did not accept.
    pub failed: u64,
    /// Lateness of click starts relative to their deadlines.
    pub lateness: Summary,
    /// Time spent clicking (0 if clicking never began).
    pub clicking_ns: u64,
    /// From the stop request to the thread having released everything.
    pub stop_latency_ns: Option<u64>,
    /// Whether the high-resolution timer was available.
    pub high_resolution_timer: bool,
}

/// Point-in-time view of the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Current phase.
    pub phase: Phase,
    /// Run number.
    pub session: u64,
    /// Completed clicks in the current or last run.
    pub clicks: u64,
    /// Engine clock now.
    pub now_ns: u64,
    /// When clicking began.
    pub started_ns: Option<u64>,
    /// When the countdown ends.
    pub countdown_until_ns: Option<u64>,
}

/// Notifications from the engine thread. Keep handlers short and non-blocking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    /// The phase changed.
    Phase(Phase),
    /// A run ended; its report is available from [`Engine::last_report`].
    Ended(u64),
}

/// Why a run could not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    /// A run is already active. Runs never overlap.
    AlreadyActive,
    /// The OS refused to create the thread.
    Thread(String),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartError::AlreadyActive => write!(f, "Automation is already running"),
            StartError::Thread(e) => write!(f, "Could not start the automation thread: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

type Notifier = Arc<dyn Fn(EngineEvent) + Send + Sync>;
type SinkFactory = Arc<dyn Fn() -> Box<dyn InputSink> + Send + Sync>;

struct Shared {
    epoch: Instant,
    stop_event: Event,
    done_event: Event,
    stop_flag: AtomicBool,
    stop_reason: AtomicU8,
    stop_requested_ns: AtomicU64,
    phase: AtomicU8,
    session: AtomicU64,
    clicks: AtomicU64,
    started_ns: AtomicU64,
    countdown_until_ns: AtomicU64,
    last_report: Mutex<Option<SessionReport>>,
    notify: Notifier,
}

impl Shared {
    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    fn set_phase(&self, p: Phase) {
        let old = self.phase.swap(p as u8, Ordering::SeqCst);
        if old != p as u8 {
            (self.notify)(EngineEvent::Phase(p));
        }
    }

    fn request_stop(&self, reason: StopReason) {
        if self.phase.load(Ordering::SeqCst) == Phase::Idle as u8 {
            return;
        }
        let _ = self.stop_requested_ns.compare_exchange(0, self.now_ns().max(1), Ordering::SeqCst, Ordering::SeqCst);
        self.stop_reason.fetch_max(reason as u8, Ordering::SeqCst);
        self.stop_flag.store(true, Ordering::SeqCst);
        self.stop_event.set();
    }
}

/// Cheap, cloneable handle that can only stop and observe the engine.
/// Given to the hotkey thread so stopping never waits for the UI thread.
#[derive(Clone)]
pub struct EngineHandle(Arc<Shared>);

impl EngineHandle {
    /// Requests a stop. Returns immediately.
    pub fn stop(&self, reason: StopReason) {
        self.0.request_stop(reason);
    }

    /// True from `start` until the run has fully ended.
    pub fn is_active(&self) -> bool {
        self.0.phase.load(Ordering::SeqCst) != Phase::Idle as u8
    }
}

impl fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineHandle").field("active", &self.is_active()).finish()
    }
}

/// The automation engine.
pub struct Engine {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
    sink_factory: SinkFactory,
}

impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine").field("snapshot", &self.snapshot()).finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A poisoned lock only means a panic happened while it was held; the data
    // (an Option) is still meaningful.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Engine {
    /// Creates an engine that clicks with `SendInput`.
    pub fn new(notify: impl Fn(EngineEvent) + Send + Sync + 'static) -> windows::core::Result<Engine> {
        Engine::with_sink(notify, || Box::new(SendInputSink) as Box<dyn InputSink>)
    }

    /// Creates an engine with a custom input sink (used by tests and benchmarks).
    pub fn with_sink(
        notify: impl Fn(EngineEvent) + Send + Sync + 'static,
        sink: impl Fn() -> Box<dyn InputSink> + Send + Sync + 'static,
    ) -> windows::core::Result<Engine> {
        let shared = Arc::new(Shared {
            epoch: Instant::now(),
            stop_event: Event::new()?,
            done_event: Event::new()?,
            stop_flag: AtomicBool::new(false),
            stop_reason: AtomicU8::new(0),
            stop_requested_ns: AtomicU64::new(0),
            phase: AtomicU8::new(Phase::Idle as u8),
            session: AtomicU64::new(0),
            clicks: AtomicU64::new(0),
            started_ns: AtomicU64::new(0),
            countdown_until_ns: AtomicU64::new(0),
            last_report: Mutex::new(None),
            notify: Arc::new(notify),
        });
        shared.done_event.set();
        Ok(Engine { shared, worker: Mutex::new(None), sink_factory: Arc::new(sink) })
    }

    /// A stop-only handle for other threads.
    pub fn handle(&self) -> EngineHandle {
        EngineHandle(Arc::clone(&self.shared))
    }

    /// Engine clock (monotonic nanoseconds since the engine was created).
    pub fn now_ns(&self) -> u64 {
        self.shared.now_ns()
    }

    /// Starts a run. Fails if one is already active.
    pub fn start(&self, plan: ClickPlan) -> Result<u64, StartError> {
        let mut worker = lock(&self.worker);
        let s = &self.shared;
        if s.phase.load(Ordering::SeqCst) != Phase::Idle as u8 {
            return Err(StartError::AlreadyActive);
        }
        if let Some(h) = worker.take() {
            // The previous run has reported Idle; its thread is finishing or gone.
            let _ = h.join();
        }
        s.stop_flag.store(false, Ordering::SeqCst);
        s.stop_reason.store(0, Ordering::SeqCst);
        s.stop_requested_ns.store(0, Ordering::SeqCst);
        s.clicks.store(0, Ordering::SeqCst);
        s.started_ns.store(0, Ordering::SeqCst);
        s.countdown_until_ns.store(0, Ordering::SeqCst);
        s.stop_event.reset();
        s.done_event.reset();
        let session = s.session.fetch_add(1, Ordering::SeqCst) + 1;
        s.set_phase(Phase::Starting);

        let shared = Arc::clone(&self.shared);
        let factory = Arc::clone(&self.sink_factory);
        let spawned = std::thread::Builder::new()
            .name("myclicker-automation".into())
            .stack_size(256 * 1024)
            .spawn(move || automation_thread(shared, factory, plan, session));
        match spawned {
            Ok(h) => {
                *worker = Some(h);
                Ok(session)
            }
            Err(e) => {
                s.done_event.set();
                s.set_phase(Phase::Idle);
                Err(StartError::Thread(e.to_string()))
            }
        }
    }

    /// Requests a stop. Returns immediately; see [`Engine::wait_idle`].
    pub fn stop(&self, reason: StopReason) {
        self.shared.request_stop(reason);
    }

    /// Waits until no run is active. Returns false on timeout.
    pub fn wait_idle(&self, timeout: Duration) -> bool {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: valid event handle owned by `shared`.
        let signaled = unsafe { WaitForSingleObject(self.shared.done_event.raw(), ms) } == WAIT_OBJECT_0;
        if signaled && let Some(h) = lock(&self.worker).take() {
            let _ = h.join();
        }
        signaled
    }

    /// Stops and waits (used on exit).
    pub fn stop_and_wait(&self, reason: StopReason, timeout: Duration) -> bool {
        self.stop(reason);
        self.wait_idle(timeout)
    }

    /// True from `start` until the run has fully ended.
    pub fn is_active(&self) -> bool {
        self.shared.phase.load(Ordering::SeqCst) != Phase::Idle as u8
    }

    /// Current state.
    pub fn snapshot(&self) -> Snapshot {
        let s = &self.shared;
        let nz = |v: u64| (v != 0).then_some(v);
        Snapshot {
            phase: Phase::from_u8(s.phase.load(Ordering::SeqCst)),
            session: s.session.load(Ordering::SeqCst),
            clicks: s.clicks.load(Ordering::Relaxed),
            now_ns: s.now_ns(),
            started_ns: nz(s.started_ns.load(Ordering::SeqCst)),
            countdown_until_ns: nz(s.countdown_until_ns.load(Ordering::SeqCst)),
        }
    }

    /// Report of the most recent finished run.
    pub fn last_report(&self) -> Option<SessionReport> {
        lock(&self.shared.last_report).clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop_and_wait(StopReason::Exit, Duration::from_secs(2));
    }
}

/// In precise mode the timer wakes the thread this long before a deadline and
/// the rest is spent spinning. Blocking waits on Windows typically wake
/// 0.5-1.2 ms late, so 1.5 ms covers them.
const SPIN_WINDOW_NS: u64 = 1_500_000;

struct WinBackend<'a> {
    shared: &'a Shared,
    timer: &'a Timer,
    sink: &'a mut dyn InputSink,
    vs: VirtualScreen,
    precise: bool,
}

impl Backend for WinBackend<'_> {
    fn now_ns(&mut self) -> u64 {
        self.shared.now_ns()
    }

    fn wait_until(&mut self, deadline_ns: u64) -> Wait {
        let stopped = || self.shared.stop_flag.load(Ordering::SeqCst);
        loop {
            let now = self.shared.now_ns();
            if deadline_ns <= now {
                return if stopped() { Wait::Stopped } else { Wait::Reached };
            }
            let remaining = deadline_ns - now;
            if self.precise && remaining <= SPIN_WINDOW_NS {
                while self.shared.now_ns() < deadline_ns {
                    if stopped() {
                        return Wait::Stopped;
                    }
                    std::hint::spin_loop();
                }
                return if stopped() { Wait::Stopped } else { Wait::Reached };
            }
            let sleep = if self.precise { remaining - SPIN_WINDOW_NS } else { remaining };
            if self.timer.wait(sleep, &self.shared.stop_event) == Wait::Stopped {
                return Wait::Stopped;
            }
            // Timers may fire a few microseconds early relative to this clock;
            // loop until the deadline has really passed.
        }
    }

    fn send(&mut self, op: InputOp) -> Result<(), InputFailure> {
        let target = match op {
            InputOp::Click { target, .. } | InputOp::Press { target, .. } => Some(target),
            InputOp::Release { .. } => None,
        };
        if target.is_some() && self.shared.stop_flag.load(Ordering::SeqCst) {
            // A stop arrived between the wait and this call: send nothing new.
            return Err(InputFailure::Rejected(0));
        }
        if matches!(target, Some(Target::Point { .. })) && virtual_screen() != self.vs {
            // Displays changed since the run started, so the fixed point no
            // longer maps to the same place. The UI also stops on
            // WM_DISPLAYCHANGE; this closes the gap before that arrives.
            self.shared.request_stop(StopReason::DisplayChanged);
            return Err(InputFailure::Rejected(0));
        }
        self.sink.deliver(&op, self.vs)
    }

    fn modifiers_held(&mut self) -> bool {
        self.sink.modifiers_held()
    }

    fn event(&mut self, ev: RunEvent) {
        let s = self.shared;
        match ev {
            RunEvent::Countdown { until_ns } => {
                s.countdown_until_ns.store(until_ns, Ordering::SeqCst);
                s.set_phase(Phase::Countdown);
            }
            RunEvent::WaitingForModifiers => s.set_phase(Phase::WaitingForModifiers),
            RunEvent::Started { at_ns } => {
                s.started_ns.store(at_ns.max(1), Ordering::SeqCst);
                s.set_phase(Phase::Running);
            }
            RunEvent::Clicked { total } => s.clicks.store(total, Ordering::Relaxed),
        }
    }
}

fn raise_thread_priority() {
    // SAFETY: operates on the current thread's pseudo-handle.
    unsafe {
        let thread = GetCurrentThread();
        let _ = SetThreadPriority(thread, THREAD_PRIORITY_HIGHEST);
        // Opt out of EcoQoS execution-speed throttling so timing stays accurate
        // while MyClicker is minimized (Windows 11). Ignored on older systems.
        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetThreadInformation(
            thread,
            ThreadPowerThrottling,
            &state as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        );
    }
}

fn automation_thread(shared: Arc<Shared>, factory: SinkFactory, plan: ClickPlan, session: u64) {
    // Everything that could panic runs under `catch_unwind`, so the thread
    // always reaches the end below: report, signal completion, go Idle.
    // Otherwise a panic would leave the engine busy for good.
    let setup = catch_unwind(AssertUnwindSafe(|| {
        make_thread_dpi_aware();
        raise_thread_priority();
        (factory(), virtual_screen())
    }));
    let (mut sink, vs) = match setup {
        Ok(v) => (Some(v.0), v.1),
        Err(_) => (None, VirtualScreen { left: 0, top: 0, width: 1, height: 1 }),
    };

    let (end, run_report, high_res) = match (sink.as_mut(), Timer::new()) {
        (None, _) => (SessionEnd::Crashed, None, false),
        (Some(_), Err(_)) => (SessionEnd::TimerUnavailable, None, false),
        (Some(sink), Ok(timer)) => {
            let high_res = timer.is_high_resolution();
            let result = catch_unwind(AssertUnwindSafe(|| {
                let mut backend = WinBackend {
                    shared: &shared,
                    timer: &timer,
                    sink: sink.as_mut(),
                    vs,
                    precise: plan.precise_timing,
                };
                runner::run(&plan, &mut backend)
            }));
            match result {
                Ok(r) => (SessionEnd::Finished(r.reason), Some(r), high_res),
                Err(_) => (SessionEnd::Crashed, None, high_res),
            }
        }
    };
    // Whatever happened, nothing stays pressed.
    if let Some(mut sink) = sink {
        let _ = catch_unwind(AssertUnwindSafe(move || {
            sink.release_all();
            drop(sink);
        }));
    }

    let stopped_at = shared.now_ns();
    let requested = shared.stop_requested_ns.load(Ordering::SeqCst);
    let report = SessionReport {
        session,
        end,
        stop_reason: StopReason::from_u8(shared.stop_reason.load(Ordering::SeqCst)),
        clicks: run_report.as_ref().map_or(shared.clicks.load(Ordering::SeqCst), |r| r.clicks),
        skipped: run_report.as_ref().map_or(0, |r| r.skipped),
        failed: run_report.as_ref().map_or(0, |r| r.failed),
        lateness: run_report.as_ref().map(|r| r.lateness.summary()).unwrap_or_default(),
        clicking_ns: run_report.as_ref().and_then(|r| r.started_ns.map(|s| r.ended_ns.saturating_sub(s))).unwrap_or(0),
        stop_latency_ns: (requested != 0).then(|| stopped_at.saturating_sub(requested)),
        high_resolution_timer: high_res,
    };
    if let Some(r) = &run_report {
        shared.clicks.store(r.clicks, Ordering::SeqCst);
    }
    *lock(&shared.last_report) = Some(report);
    // Signal completion before reporting Idle: a new run can only start once
    // the phase is Idle, and it resets this event, so the order cannot let an
    // old run's completion be mistaken for the new one's.
    shared.done_event.set();
    shared.set_phase(Phase::Idle);
    (shared.notify)(EngineEvent::Ended(session));
}
