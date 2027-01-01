//! Interruptible high-resolution waits.
//!
//! Uses a waitable timer created with `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`
//! (Windows 10 1803+), which wakes within a fraction of a millisecond without
//! raising the global timer resolution. On older systems it falls back to a
//! normal waitable timer plus `timeBeginPeriod(1)` for the life of the timer.
//!
//! Every wait also waits on a stop event, so a stop request wakes the thread
//! immediately instead of after the current interval.

use myclicker_core::runner::Wait;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateEventW, CreateWaitableTimerExW, INFINITE, ResetEvent, SetEvent,
    SetWaitableTimer, TIMER_ALL_ACCESS, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT};
use windows::core::PCWSTR;

/// An owned Win32 event handle (manual reset).
#[derive(Debug)]
pub struct Event(HANDLE);

// SAFETY: event handles may be used from any thread.
unsafe impl Send for Event {}
// SAFETY: SetEvent/ResetEvent/Wait are thread-safe on a shared handle.
unsafe impl Sync for Event {}

impl Event {
    /// Creates a manual-reset event, initially not signaled.
    pub fn new() -> windows::core::Result<Event> {
        // SAFETY: plain FFI call with no pointers other than null.
        let h = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
        Ok(Event(h))
    }

    /// Signals the event.
    pub fn set(&self) {
        // SAFETY: the handle is valid for the life of `self`.
        let _ = unsafe { SetEvent(self.0) };
    }

    /// Clears the event.
    pub fn reset(&self) {
        // SAFETY: the handle is valid for the life of `self`.
        let _ = unsafe { ResetEvent(self.0) };
    }

    /// True if currently signaled (does not block).
    pub fn is_set(&self) -> bool {
        // SAFETY: zero-timeout wait on a valid handle.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }

    /// Raw handle, valid while `self` lives.
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A waitable timer used by one thread.
#[derive(Debug)]
pub struct Timer {
    handle: HANDLE,
    high_resolution: bool,
}

// SAFETY: the handle is owned and only used by the thread holding the Timer.
unsafe impl Send for Timer {}

impl Timer {
    /// Creates a timer, preferring the high-resolution kind.
    pub fn new() -> windows::core::Result<Timer> {
        // SAFETY: FFI calls with null attributes/name.
        unsafe {
            if let Ok(h) =
                CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
            {
                return Ok(Timer { handle: h, high_resolution: true });
            }
            let h = CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0)?;
            timeBeginPeriod(1);
            Ok(Timer { handle: h, high_resolution: false })
        }
    }

    /// Whether the high-resolution timer is in use.
    pub fn is_high_resolution(&self) -> bool {
        self.high_resolution
    }

    /// Waits `ns` nanoseconds or until this thread has a message to read.
    pub(crate) fn wait_or_message(&self, ns: u64) {
        let due: i64 = -(i64::try_from(ns.div_ceil(100)).unwrap_or(i64::MAX));
        // SAFETY: valid handle; `due` outlives the call.
        unsafe {
            // If the timer cannot be set, the timeout still ends the wait.
            let ms = match SetWaitableTimer(self.handle, &due, 0, None, None, false) {
                Ok(()) => INFINITE,
                Err(_) => 1,
            };
            MsgWaitForMultipleObjectsEx(Some(&[self.handle]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    /// Waits `ns` nanoseconds or until `stop` is signaled.
    pub fn wait(&self, ns: u64, stop: &Event) -> Wait {
        if stop.is_set() {
            return Wait::Stopped;
        }
        if ns == 0 {
            return Wait::Reached;
        }
        // Relative due time in 100 ns units, negative by convention.
        let due: i64 = -(i64::try_from(ns.div_ceil(100)).unwrap_or(i64::MAX));
        // SAFETY: valid handles; `due` outlives the call.
        unsafe {
            if SetWaitableTimer(self.handle, &due, 0, None, None, false).is_err() {
                // Should never happen; degrade to a plain wait on the stop event.
                let ms = u32::try_from(ns / 1_000_000).unwrap_or(INFINITE - 1);
                return if WaitForSingleObject(stop.raw(), ms) == WAIT_OBJECT_0 {
                    Wait::Stopped
                } else {
                    Wait::Reached
                };
            }
            let r = WaitForMultipleObjects(&[stop.raw(), self.handle], false, INFINITE);
            if r == WAIT_OBJECT_0 { Wait::Stopped } else { Wait::Reached }
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        // SAFETY: we own the handle; balanced with timeBeginPeriod in `new`.
        unsafe {
            let _ = CloseHandle(self.handle);
            if !self.high_resolution {
                timeEndPeriod(1);
            }
        }
    }
}
