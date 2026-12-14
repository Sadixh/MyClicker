//! An input sink that records operations instead of sending them.
//!
//! Lets the real engine (thread, timer, stop logic) be tested and benchmarked
//! without moving the user's mouse.

use crate::input::{InputSink, VirtualScreen};
use myclicker_core::runner::{InputFailure, InputOp};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// One recorded operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// When it was delivered.
    pub at: Instant,
    /// What was delivered.
    pub op: InputOp,
}

/// Shared log of recorded operations.
#[derive(Clone, Debug, Default)]
pub struct Recording {
    log: Arc<Mutex<Vec<Recorded>>>,
    held: Arc<Mutex<u8>>,
    modifiers: Arc<std::sync::atomic::AtomicBool>,
}

impl Recording {
    /// New empty recording.
    pub fn new() -> Recording {
        Recording::default()
    }

    /// A sink that appends to this recording.
    pub fn sink(&self) -> Box<dyn InputSink> {
        Box::new(RecordingSink { rec: self.clone() })
    }

    /// Everything recorded so far.
    pub fn ops(&self) -> Vec<Recorded> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Clears the log.
    pub fn clear(&self) {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// True if a press was recorded without a matching release.
    pub fn button_held(&self) -> bool {
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) != 0
    }

    /// Simulates the user holding a modifier key.
    pub fn set_modifiers_held(&self, held: bool) {
        self.modifiers.store(held, std::sync::atomic::Ordering::SeqCst);
    }
}

struct RecordingSink {
    rec: Recording,
}

fn bit(op: &InputOp) -> u8 {
    use myclicker_core::model::MouseButton::*;
    let b = match op {
        InputOp::Press { button, .. } | InputOp::Release { button } | InputOp::Click { button, .. } => button,
    };
    match b {
        Left => 1,
        Right => 2,
        Middle => 4,
    }
}

impl InputSink for RecordingSink {
    fn deliver(&mut self, op: &InputOp, _vs: VirtualScreen) -> Result<(), InputFailure> {
        {
            let mut held = self.rec.held.lock().unwrap_or_else(|e| e.into_inner());
            match op {
                InputOp::Press { .. } => *held |= bit(op),
                InputOp::Release { .. } => *held &= !bit(op),
                InputOp::Click { .. } => {}
            }
        }
        self.rec.log.lock().unwrap_or_else(|e| e.into_inner()).push(Recorded { at: Instant::now(), op: *op });
        Ok(())
    }

    fn modifiers_held(&mut self) -> bool {
        self.rec.modifiers.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn release_all(&mut self) {
        let mut held = self.rec.held.lock().unwrap_or_else(|e| e.into_inner());
        *held = 0;
    }
}
