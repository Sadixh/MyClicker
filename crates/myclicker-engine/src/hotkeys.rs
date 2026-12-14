//! Global shortcuts on a dedicated thread.
//!
//! Shortcuts are registered with `RegisterHotKey` on a thread that does nothing
//! but wait for them. When a stop shortcut fires, this thread stops the engine
//! directly, so stopping never depends on the UI thread being responsive.
//! No keyboard hook is installed: MyClicker never sees other keystrokes.

use crate::engine::{EngineHandle, StopReason};
use myclicker_core::hotkey::{Hotkey, Mods};
use std::fmt;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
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
}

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

impl HotkeyService {
    /// Starts the hotkey thread. `on_event` runs on that thread; keep it short
    /// (typically a `PostMessage` to the UI).
    pub fn start(
        engine: EngineHandle,
        on_event: impl Fn(HotkeyEvent) + Send + 'static,
    ) -> Result<HotkeyService, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<(u64, Cmd)>();
        let (reply_tx, reply_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("myclicker-hotkeys".into())
            .stack_size(128 * 1024)
            .spawn(move || hotkey_thread(engine, on_event, cmd_rx, reply_tx, ready_tx))
            .map_err(|e| e.to_string())?;
        let thread_id =
            ready_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "hotkey thread did not start".to_string())?;
        Ok(HotkeyService { thread_id, commands: cmd_tx, replies: Mutex::new((reply_rx, 0)), join: Some(join) })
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

fn hotkey_thread(
    engine: EngineHandle,
    on_event: impl Fn(HotkeyEvent),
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
    let mut state = ThreadState { wanted: [None; 2], active: [None; 2], suspended: false };
    loop {
        // SAFETY: standard message loop on this thread's queue.
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break; // WM_QUIT or error
        }
        match msg.message {
            WM_HOTKEY => match Slot::from_id(msg.wParam.0) {
                Some(Slot::StartStop) => {
                    let was_active = engine.is_active();
                    if was_active {
                        engine.stop(StopReason::Hotkey);
                    }
                    on_event(HotkeyEvent::StartStop { stopped: was_active });
                }
                Some(Slot::Emergency) => {
                    engine.stop(StopReason::Emergency);
                    on_event(HotkeyEvent::Emergency);
                }
                None => {}
            },
            WM_COMMAND_READY => {
                while let Ok((seq, cmd)) = commands.try_recv() {
                    let r = match cmd {
                        Cmd::Set(slot, hk) => state.apply(slot, hk),
                        Cmd::Suspend(on) => state.suspend(on),
                    };
                    let _ = replies.send((seq, r));
                }
            }
            _ => {}
        }
    }
    for slot in Slot::ALL {
        if state.active[slot as usize - 1].is_some() {
            unregister(slot);
        }
    }
}
