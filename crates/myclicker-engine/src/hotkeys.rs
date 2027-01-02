//! Global shortcuts on a dedicated thread.
//!
//! Shortcuts are registered with `RegisterHotKey` on a thread that does nothing
//! but wait for them. When a stop shortcut fires, this thread stops the engine
//! directly, so stopping never depends on the UI thread being responsive.
//! No keyboard hook is installed: MyClicker never sees other keystrokes.
//!
//! In hold mode the start/stop shortcut starts a run when it is pressed, and
//! this thread stops the engine when the key is released. Windows does not
//! report the release of a registered shortcut, so while the key is down (and
//! only then) the thread asks for the state of that one key every
//! millisecond. Where that state is unavailable, such as on the lock screen,
//! Windows reports the key as up, which stops the clicking.

use crate::engine::{EngineHandle, StopReason};
use crate::timer::Timer;
use myclicker_core::hotkey::{Hotkey, Mods};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
};

/// Which shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// Start/stop toggle.
    StartStop = 1,
    /// Emergency stop.
    Emergency = 2,
}

impl Slot {
    const ALL: [Slot; 2] = [Slot::StartStop, Slot::Emergency];

    fn from_id(id: usize) -> Option<Slot> {
        match id {
            1 => Some(Slot::StartStop),
            2 => Some(Slot::Emergency),
            _ => None,
        }
    }
}

/// A shortcut fired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyEvent {
    /// Start/stop pressed. `stopped` is true if this press stopped a run
    /// (already done by the hotkey thread); otherwise the app should start one.
    /// In hold mode the app must then start with [`Held::run`].
    StartStop {
        /// The press stopped an active run.
        stopped: bool,
    },
    /// Emergency stop pressed; the engine has already been told to stop.
    Emergency,
}

/// Why a shortcut could not be registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    /// Another program already owns this shortcut.
    InUse,
    /// Windows refused for another reason (error code).
    Failed(u32),
    /// The hotkey thread is not running.
    ServiceUnavailable,
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegisterError::InUse => write!(f, "Another app is already using this shortcut"),
            RegisterError::Failed(c) => write!(f, "Windows could not register the shortcut (error {c})"),
            RegisterError::ServiceUnavailable => write!(f, "The shortcut service is not running"),
        }
    }
}

impl std::error::Error for RegisterError {}

enum Cmd {
    Set(Slot, Option<Hotkey>),
    Suspend(bool),
    Hold(bool),
}

/// How often a held key is checked. Bounds how late a release is noticed.
const HOLD_CHECK_NS: u64 = 1_000_000;

const WM_COMMAND_READY: u32 = WM_APP + 1;

/// A request's number and its result.
type Reply = (u64, Result<(), RegisterError>);

/// Owns the hotkey thread.
pub struct HotkeyService {
    thread_id: u32,
    commands: Sender<(u64, Cmd)>,
    /// Reply channel and the last request number. Replies carry the number
    /// of the request they answer, so a late reply to a request that already
    /// timed out is never taken as the answer to a newer one.
    replies: Mutex<(Receiver<Reply>, u64)>,
    /// True from the press to the release of the shortcut in hold mode.
    held: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl fmt::Debug for HotkeyService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HotkeyService").field("thread_id", &self.thread_id).finish()
    }
}

fn to_win_mods(m: Mods) -> HOT_KEY_MODIFIERS {
    let mut out = MOD_NOREPEAT;
    if m.contains(Mods::CTRL) {
        out |= MOD_CONTROL;
    }
    if m.contains(Mods::ALT) {
        out |= MOD_ALT;
    }
    if m.contains(Mods::SHIFT) {
        out |= MOD_SHIFT;
    }
    if m.contains(Mods::WIN) {
        out |= MOD_WIN;
    }
    out
}

fn register(slot: Slot, hk: Hotkey) -> Result<(), RegisterError> {
    // SAFETY: thread-associated registration (no window).
    match unsafe { RegisterHotKey(None, slot as i32, to_win_mods(hk.mods), u32::from(hk.key)) } {
        Ok(()) => Ok(()),
        Err(_) => {
            // SAFETY: reads thread-local error state.
            let code = unsafe { GetLastError() };
            if code == ERROR_HOTKEY_ALREADY_REGISTERED {
                Err(RegisterError::InUse)
            } else {
                Err(RegisterError::Failed(code.0))
            }
        }
    }
}

fn unregister(slot: Slot) {
    // SAFETY: unregistering an id that is not registered is harmless.
    let _ = unsafe { UnregisterHotKey(None, slot as i32) };
}

struct ThreadState {
    wanted: [Option<Hotkey>; 2],
    active: [Option<Hotkey>; 2],
    suspended: bool,
    /// Present while hold mode is on.
    hold: Option<Timer>,
}

impl ThreadState {
    fn apply(&mut self, slot: Slot, hk: Option<Hotkey>) -> Result<(), RegisterError> {
        let i = slot as usize - 1;
        let previous = self.active[i];
        if self.suspended {
            self.wanted[i] = hk;
            return Ok(());
        }
        if previous == hk {
            self.wanted[i] = hk;
            return Ok(());
        }
        if previous.is_some() {
            unregister(slot);
            self.active[i] = None;
        }
        match hk {
            None => {
                self.wanted[i] = None;
                Ok(())
            }
            Some(h) => match register(slot, h) {
                Ok(()) => {
                    self.active[i] = Some(h);
                    self.wanted[i] = Some(h);
                    Ok(())
                }
                Err(e) => {
                    // Keep the previous shortcut working.
                    if let Some(p) = previous
                        && register(slot, p).is_ok()
                    {
                        self.active[i] = Some(p);
                    }
                    Err(e)
                }
            },
        }
    }

    fn set_hold(&mut self, on: bool) -> Result<(), RegisterError> {
        if !on {
            self.hold = None;
        } else if self.hold.is_none() {
            self.hold = Some(Timer::new().map_err(|e| RegisterError::Failed(e.code().0 as u32))?);
        }
        Ok(())
    }

    fn suspend(&mut self, on: bool) -> Result<(), RegisterError> {
        if on == self.suspended {
            return Ok(());
        }
        if on {
            for slot in Slot::ALL {
                if self.active[slot as usize - 1].take().is_some() {
                    unregister(slot);
                }
            }
            self.suspended = true;
            Ok(())
        } else {
            self.suspended = false;
            let mut result = Ok(());
            for slot in Slot::ALL {
                if let Some(h) = self.wanted[slot as usize - 1] {
                    match register(slot, h) {
                        Ok(()) => self.active[slot as usize - 1] = Some(h),
                        Err(e) => result = Err(e),
                    }
                }
            }
            result
        }
    }
}

/// Whether the shortcut is down in hold mode.
#[derive(Clone, Debug)]
pub struct Held(Arc<AtomicBool>);

impl Held {
    /// Starts a run for a press in hold mode by calling `start`, unless the
    /// key is already up again. If it is released while `start` runs, `stop`
    /// is called afterwards, so a quick tap can never leave a run behind.
    pub fn run<C>(&self, ctx: &mut C, start: impl FnOnce(&mut C), stop: impl FnOnce(&mut C)) {
        // The hotkey thread clears the flag before it stops the engine. If
        // the flag is still set after `start`, that stop is yet to come.
        if self.0.load(Ordering::SeqCst) {
            start(ctx);
            if !self.0.load(Ordering::SeqCst) {
                stop(ctx);
            }
        }
    }
}

impl HotkeyService {
    /// Starts the hotkey thread. `on_event` runs on that thread; keep it short
    /// (typically a `PostMessage` to the UI).
    pub fn start(
        engine: EngineHandle,
        on_event: impl Fn(HotkeyEvent) + Send + 'static,
    ) -> Result<HotkeyService, String> {
        HotkeyService::with_key_state(engine, on_event, |key| {
            // SAFETY: reads the state of one key.
            unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
        })
    }

    /// Like [`HotkeyService::start`], but asks `key_down` whether a key is
    /// held (used by tests).
    pub fn with_key_state(
        engine: EngineHandle,
        on_event: impl Fn(HotkeyEvent) + Send + 'static,
        key_down: impl Fn(u16) -> bool + Send + 'static,
    ) -> Result<HotkeyService, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<(u64, Cmd)>();
        let (reply_tx, reply_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let held = Arc::new(AtomicBool::new(false));
        let join = std::thread::Builder::new()
            .name("myclicker-hotkeys".into())
            .stack_size(128 * 1024)
            .spawn({
                let held = held.clone();
                move || hotkey_thread(engine, on_event, key_down, &held, cmd_rx, reply_tx, ready_tx)
            })
            .map_err(|e| e.to_string())?;
        let thread_id =
            ready_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "hotkey thread did not start".to_string())?;
        Ok(HotkeyService { thread_id, commands: cmd_tx, replies: Mutex::new((reply_rx, 0)), held, join: Some(join) })
    }

    fn request(&self, cmd: Cmd) -> Result<(), RegisterError> {
        let mut guard = self.replies.lock().unwrap_or_else(|e| e.into_inner());
        guard.1 += 1;
        let seq = guard.1;
        self.commands.send((seq, cmd)).map_err(|_| RegisterError::ServiceUnavailable)?;
        // SAFETY: posting to a thread with a message queue (created before `ready`).
        unsafe { PostThreadMessageW(self.thread_id, WM_COMMAND_READY, WPARAM(0), LPARAM(0)) }
            .map_err(|_| RegisterError::ServiceUnavailable)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match guard.0.recv_timeout(left) {
                Ok((s, result)) if s == seq => return result,
                // The answer to an earlier request that timed out: discard.
                Ok(_) => continue,
                Err(_) => return Err(RegisterError::ServiceUnavailable),
            }
        }
    }

    /// Registers (`Some`) or unregisters (`None`) a shortcut. On failure the
    /// previous shortcut for the slot stays active.
    pub fn set(&self, slot: Slot, hotkey: Option<Hotkey>) -> Result<(), RegisterError> {
        self.request(Cmd::Set(slot, hotkey))
    }

    /// Temporarily unregisters everything (while the user records a new
    /// shortcut), or restores it.
    pub fn suspend(&self, suspended: bool) -> Result<(), RegisterError> {
        self.request(Cmd::Suspend(suspended))
    }

    /// Turns hold mode on or off: a run started with the start/stop shortcut
    /// lasts only while the key is down.
    pub fn set_hold(&self, on: bool) -> Result<(), RegisterError> {
        self.request(Cmd::Hold(on))
    }

    /// The state of the key in hold mode, for starting runs safely.
    pub fn held(&self) -> Held {
        Held(self.held.clone())
    }
}

impl Drop for HotkeyService {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to our own thread.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Next message for this thread, or `None` when it should end. While a key is
/// held this returns `Some(false)` after each check without a message.
fn next_message(msg: &mut MSG, holding: Option<&Timer>) -> Option<bool> {
    let Some(timer) = holding else {
        // SAFETY: standard message loop on this thread's queue.
        return (unsafe { GetMessageW(msg, None, 0, 0) }.0 > 0).then_some(true);
    };
    // SAFETY: as above, without waiting.
    if unsafe { PeekMessageW(msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        return (msg.message != WM_QUIT).then_some(true);
    }
    timer.wait_or_message(HOLD_CHECK_NS);
    Some(false)
}

fn hotkey_thread(
    engine: EngineHandle,
    on_event: impl Fn(HotkeyEvent),
    key_down: impl Fn(u16) -> bool,
    held: &AtomicBool,
    commands: Receiver<(u64, Cmd)>,
    replies: Sender<Reply>,
    ready: Sender<u32>,
) {
    let mut msg = MSG::default();
    // SAFETY: creates this thread's message queue before anyone posts to it.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());
    }
    let mut state = ThreadState { wanted: [None; 2], active: [None; 2], suspended: false, hold: None };
    // In hold mode, the start/stop key from its press to its release. The
    // flag `held` says whether that press still powers a run. It doesn't once
    // the emergency key was used or if the press stopped a run. Until the key
    // has been up, any further report of it is a repeat and starts nothing.
    let mut down: Option<u16> = None;
    // Order matters: see `Held::run`.
    let release = |down: &mut Option<u16>| {
        if down.take().is_some() && held.swap(false, Ordering::SeqCst) {
            engine.stop(StopReason::Hotkey);
        }
    };
    loop {
        if down.is_some_and(|key| !key_down(key)) {
            release(&mut down);
        }
        let Some(got) = next_message(&mut msg, state.hold.as_ref().filter(|_| down.is_some())) else { break };
        if !got {
            continue;
        }
        match msg.message {
            WM_HOTKEY => match Slot::from_id(msg.wParam.0) {
                Some(Slot::StartStop) => {
                    if down.is_some() {
                        continue;
                    }
                    let was_active = engine.is_active();
                    if was_active {
                        engine.stop(StopReason::Hotkey);
                    }
                    if state.hold.is_some()
                        && let Some(h) = state.active[Slot::StartStop as usize - 1].filter(Hotkey::can_hold)
                    {
                        down = Some(h.key);
                        held.store(!was_active, Ordering::SeqCst);
                    }
                    on_event(HotkeyEvent::StartStop { stopped: was_active });
                }
                Some(Slot::Emergency) => {
                    held.store(false, Ordering::SeqCst);
                    engine.stop(StopReason::Emergency);
                    on_event(HotkeyEvent::Emergency);
                }
                None => {}
            },
            WM_COMMAND_READY => {
                while let Ok((seq, cmd)) = commands.try_recv() {
                    // Whatever changes the shortcut or the mode ends a hold.
                    // Setting the emergency key does not: every start does it.
                    if !matches!(cmd, Cmd::Set(Slot::Emergency, _)) {
                        release(&mut down);
                    }
                    let r = match cmd {
                        Cmd::Set(slot, hk) => state.apply(slot, hk),
                        Cmd::Suspend(on) => state.suspend(on),
                        Cmd::Hold(on) => state.set_hold(on),
                    };
                    let _ = replies.send((seq, r));
                }
            }
            _ => {}
        }
    }
    release(&mut down);
    for slot in Slot::ALL {
        if state.active[slot as usize - 1].is_some() {
            unregister(slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::recording::Recording;
    use myclicker_core::hotkey::vk;
    use myclicker_core::model::{ClickKind, ClickPlan, MouseButton, StopCondition, Target};

    /// A service with a pretend key. `press` delivers what Windows sends for
    /// a registered shortcut, so no real keystroke is involved.
    struct Rig {
        svc: HotkeyService,
        engine: Engine,
        events: Receiver<HotkeyEvent>,
        rec: Recording,
        down: Arc<AtomicBool>,
    }

    impl Rig {
        fn new() -> Rig {
            let rec = Recording::new();
            let r2 = rec.clone();
            let engine = Engine::with_sink(|_| {}, move || r2.sink()).unwrap();
            let (tx, events) = mpsc::channel();
            let down = Arc::new(AtomicBool::new(false));
            let d2 = down.clone();
            let svc = HotkeyService::with_key_state(
                engine.handle(),
                move |e| {
                    let _ = tx.send(e);
                },
                move |key| key == vk::F24 && d2.load(Ordering::SeqCst),
            )
            .unwrap();
            svc.set(Slot::StartStop, Some(Hotkey::new(Mods::NONE, vk::F24))).unwrap();
            svc.set_hold(true).unwrap();
            Rig { svc, engine, events, rec, down }
        }

        fn fire(&self, slot: Slot) -> HotkeyEvent {
            // SAFETY: posts to the service's own thread.
            unsafe { PostThreadMessageW(self.svc.thread_id, WM_HOTKEY, WPARAM(slot as usize), LPARAM(0)) }.unwrap();
            self.events.recv_timeout(Duration::from_secs(2)).unwrap()
        }

        /// A repeat of the start/stop key that the service may ignore.
        fn fire_again(&self) -> Option<HotkeyEvent> {
            // SAFETY: as above.
            unsafe { PostThreadMessageW(self.svc.thread_id, WM_HOTKEY, WPARAM(Slot::StartStop as usize), LPARAM(0)) }
                .unwrap();
            self.events.recv_timeout(Duration::from_millis(50)).ok()
        }

        /// What the app does with the event of a press.
        fn start_if_held(&self) {
            self.svc.held().run(
                &mut (),
                |()| {
                    let _ = self.engine.start(plan(0));
                },
                |()| self.engine.stop(StopReason::Hotkey),
            );
        }

        fn press(&self) {
            self.press_expecting(false);
        }

        /// Presses the key as a person does: after it has been up for a while.
        fn press_expecting(&self, stopped: bool) {
            for _ in 0..100 {
                self.release();
                std::thread::sleep(Duration::from_millis(3));
                self.down.store(true, Ordering::SeqCst);
                if let Some(e) = self.fire_again() {
                    assert_eq!(e, HotkeyEvent::StartStop { stopped });
                    return;
                }
            }
            panic!("the press was never reported");
        }

        fn release(&self) {
            self.down.store(false, Ordering::SeqCst);
        }

        fn assert_stays_stopped(&self) {
            assert!(self.engine.wait_idle(Duration::from_secs(2)), "still running");
            let n = self.rec.ops().len();
            std::thread::sleep(Duration::from_millis(30));
            assert_eq!(self.rec.ops().len(), n, "clicks after the release");
            assert!(!self.engine.is_active() && !self.rec.button_held());
        }
    }

    fn plan(start_delay_ns: u64) -> ClickPlan {
        ClickPlan {
            period_ns: 2_000_000,
            button: MouseButton::Left,
            kind: ClickKind::Single,
            hold_ns: 0,
            stop: StopCondition::Never,
            target: Target::Cursor,
            start_delay_ns,
            precise_timing: false,
        }
    }

    /// Shortcuts are system-wide: one test at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn clicks_only_while_the_key_is_held() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let r = Rig::new();
        let mut late = Vec::new();
        for _ in 0..40 {
            r.press();
            r.start_if_held();
            std::thread::sleep(Duration::from_millis(15));
            assert!(r.engine.is_active());
            let t = Instant::now();
            r.release();
            assert!(r.engine.wait_idle(Duration::from_secs(2)));
            late.push(t.elapsed().as_nanos() as u64);
            assert_eq!(r.engine.last_report().unwrap().stop_reason, Some(StopReason::Hotkey));
        }
        r.assert_stays_stopped();
        let s = myclicker_core::stats::summarize(&late);
        println!("release -> stopped: p50 {:.3} ms, p99 {:.3} ms", s.p50_ns as f64 / 1e6, s.p99_ns as f64 / 1e6);
        assert!(s.p50_ns < 20_000_000, "typically {} ns", s.p50_ns);
        r.svc.set(Slot::StartStop, None).unwrap();

        // Taps of every length around the start: whatever the order, nothing
        // may keep running.
        let r = Rig::new();
        for i in 0..200u64 {
            r.press();
            let (down, wait) = (r.down.clone(), Duration::from_micros(i * 15));
            let t = std::thread::spawn(move || {
                std::thread::sleep(wait);
                down.store(false, Ordering::SeqCst);
            });
            if i % 3 == 0 {
                std::thread::sleep(Duration::from_micros(i * 10));
            }
            r.start_if_held();
            t.join().unwrap();
            assert!(r.engine.wait_idle(Duration::from_secs(2)), "tap {i} left a run behind");
        }
        r.assert_stays_stopped();

        // The app reacts only after the key is already up: nothing starts.
        let before = r.rec.ops().len();
        r.press();
        r.release();
        std::thread::sleep(Duration::from_millis(40));
        r.start_if_held();
        assert_eq!(r.rec.ops().len(), before);

        // Released during the countdown: cancelled.
        r.press();
        r.engine.start(plan(5_000_000_000)).unwrap();
        r.release();
        assert!(r.engine.wait_idle(Duration::from_secs(2)));
        assert_eq!(r.rec.ops().len(), before);

        // The emergency stop wins while the key stays down, and the key has
        // to be pressed again before anything starts.
        r.press();
        r.start_if_held();
        assert_eq!(r.fire(Slot::Emergency), HotkeyEvent::Emergency);
        assert!(r.engine.wait_idle(Duration::from_secs(2)));
        assert_eq!(r.engine.last_report().unwrap().stop_reason, Some(StopReason::Emergency));
        r.start_if_held();
        r.assert_stays_stopped();

        // Not even if Windows reports the held key again, as it does for
        // keys that a remapping tool repeats.
        assert_eq!(r.fire_again(), None);
        r.start_if_held();
        r.assert_stays_stopped();

        // Repeats during a hold neither stop nor restart the run.
        r.press();
        r.start_if_held();
        assert_eq!(r.fire_again(), None);
        assert!(r.engine.is_active());
        r.release();
        r.assert_stays_stopped();

        // A press that stops a run (started with the button) starts nothing
        // while the key stays down, and its release stops nothing later.
        r.engine.start(plan(0)).unwrap();
        r.press_expecting(true);
        assert_eq!(r.fire_again(), None);
        r.start_if_held();
        r.assert_stays_stopped();
        r.engine.start(plan(0)).unwrap();
        r.release();
        std::thread::sleep(Duration::from_millis(20));
        assert!(r.engine.is_active());
        r.engine.stop(StopReason::User);
        r.assert_stays_stopped();

        // Registering the emergency key, as every start does, keeps the hold;
        // changing the shortcut or the mode ends it.
        r.release();
        r.press();
        r.start_if_held();
        r.svc.set(Slot::Emergency, None).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        assert!(r.engine.is_active());
        r.svc.set_hold(false).unwrap();
        r.assert_stays_stopped();

        // With hold mode off the same press toggles: releasing does nothing.
        r.press();
        r.engine.start(plan(0)).unwrap();
        r.release();
        std::thread::sleep(Duration::from_millis(20));
        assert!(r.engine.is_active());
        assert_eq!(r.fire(Slot::StartStop), HotkeyEvent::StartStop { stopped: true });
        r.assert_stays_stopped();
        r.svc.set(Slot::StartStop, None).unwrap();
    }

    #[test]
    fn a_shortcut_with_modifiers_is_never_held() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let r = Rig::new();
        let mods = Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT);
        r.svc.set(Slot::StartStop, Some(Hotkey::new(mods, vk::F24))).unwrap();
        r.press();
        let mut started = false;
        r.svc.held().run(&mut started, |s| *s = true, |_| {});
        assert!(!started);
        r.svc.set(Slot::StartStop, None).unwrap();
    }
}
