//! MyClicker's Windows automation backend.
//!
//! * [`engine`]: the automation thread and its stop/observe API.
//! * [`timer`]: high-resolution interruptible waits.
//! * [`input`]: `SendInput` delivery and held-button tracking.
//! * [`hotkeys`]: global shortcuts on a dedicated thread.
//! * [`display`]: monitors, DPI awareness and the cursor.
//! * [`recording`]: an input sink that records instead of clicking (tests, benchmarks).
//!
//! Windows APIs used are listed in `docs/WINDOWS_APIS.md`.

#![cfg(windows)]
#![warn(missing_docs)]

pub mod display;
pub mod engine;
pub mod hotkeys;
pub mod input;
pub mod recording;
pub mod timer;

pub use engine::{Engine, EngineEvent, EngineHandle, Phase, SessionEnd, SessionReport, StopReason};

/// Installs a panic hook that releases any mouse button MyClicker is holding,
/// then runs the previous hook. Call once at startup.
///
/// The automation thread already releases buttons when it unwinds; this covers
/// panics on other threads and panics that abort.
pub fn install_release_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        input::release_all_held();
        previous(info);
    }));
}
