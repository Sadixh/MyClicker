//! Mouse input through `SendInput`.
//!
//! A click (press + release, or two of each for a double click) is sent as one
//! `SendInput` batch. Windows inserts a batch into the input stream without
//! interleaving other input, so a click can never be split by the user's own
//! mouse movement. For a fixed point the batch starts with an absolute move.
//!
//! Buttons pressed and not yet released are tracked in a process-wide mask so
//! a panic hook can release them even if the automation thread dies.

use myclicker_core::model::{MouseButton, Target};
use myclicker_core::runner::{InputFailure, InputOp};
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Win32::Foundation::GetLastError;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Value placed in `dwExtraInfo` of every injected event ("MYCL").
/// Test windows use it to confirm a click came from MyClicker.
pub const EXTRA_INFO_TAG: usize = 0x4D59_434C;

/// The virtual desktop in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualScreen {
    /// Left edge (may be negative).
    pub left: i32,
    /// Top edge (may be negative).
    pub top: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

/// Reads the virtual desktop bounds. Physical pixels when the calling thread
/// is per-monitor DPI aware (the engine thread always is).
pub fn virtual_screen() -> VirtualScreen {
    // SAFETY: GetSystemMetrics has no preconditions.
    unsafe {
        VirtualScreen {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        }
    }
}

/// Maps a physical pixel to `SendInput`'s normalized 0..=65535 virtual-desktop
/// coordinates.
///
/// Windows maps a normalized value `n` back to pixel `n × size / 65536`
/// (rounded down). Choosing `n = ceil(p × 65536 / size)` makes that land
/// exactly on pixel `p`; the result is verified on real hardware by
/// `clicklab bench coords`.
pub fn normalize(x: i32, y: i32, vs: VirtualScreen) -> (i32, i32) {
    fn axis(p: i32, origin: i32, size: i32) -> i32 {
        let rel = i64::from(p - origin).clamp(0, i64::from(size - 1));
        let size = i64::from(size.max(1));
        ((rel * 65536 + size - 1) / size).min(65535) as i32
    }
    (axis(x, vs.left, vs.width), axis(y, vs.top, vs.height))
}

/// One mouse event, platform-neutral enough to test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    /// `MOUSEEVENTF_*` flags.
    pub flags: u32,
    /// Normalized X for absolute moves, otherwise 0.
    pub dx: i32,
    /// Normalized Y for absolute moves, otherwise 0.
    pub dy: i32,
}

fn button_flags(b: MouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match b {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

const fn button_bit(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
    }
}

/// Builds the event batch for one operation (at most five events).
pub fn batch_for(op: &InputOp, vs: VirtualScreen) -> Vec<MouseEvent> {
    let mut out = Vec::with_capacity(5);
    let push_move = |target: &Target, out: &mut Vec<MouseEvent>| {
        if let Target::Point { x, y } = *target {
            let (dx, dy) = normalize(x, y, vs);
            out.push(MouseEvent {
                flags: (MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK).0,
                dx,
                dy,
            });
        }
    };
    match op {
        InputOp::Click { button, target, double } => {
            push_move(target, &mut out);
            let (down, up) = button_flags(*button);
            for _ in 0..if *double { 2 } else { 1 } {
                out.push(MouseEvent { flags: down.0, dx: 0, dy: 0 });
                out.push(MouseEvent { flags: up.0, dx: 0, dy: 0 });
            }
        }
        InputOp::Press { button, target } => {
            push_move(target, &mut out);
            out.push(MouseEvent { flags: button_flags(*button).0.0, dx: 0, dy: 0 });
        }
        InputOp::Release { button } => {
            out.push(MouseEvent { flags: button_flags(*button).1.0, dx: 0, dy: 0 });
        }
    }
    out
}

/// Where input goes. The real sink is [`SendInputSink`]; tests use a recorder.
pub trait InputSink: Send {
    /// Delivers one operation.
    fn deliver(&mut self, op: &InputOp, vs: VirtualScreen) -> Result<(), InputFailure>;
    /// True while Ctrl, Alt, Shift or Win is held.
    fn modifiers_held(&mut self) -> bool;
    /// Releases every button this sink pressed and has not released.
    fn release_all(&mut self);
}

/// Buttons currently held by MyClicker (bit mask), process-wide.
static HELD: AtomicU8 = AtomicU8::new(0);

fn send_raw(events: &[MouseEvent]) -> Result<(), InputFailure> {
    let inputs: Vec<INPUT> = events
        .iter()
        .map(|e| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: e.dx,
                    dy: e.dy,
                    mouseData: 0,
                    dwFlags: MOUSE_EVENT_FLAGS(e.flags),
                    time: 0,
                    dwExtraInfo: EXTRA_INFO_TAG,
                },
            },
        })
        .collect();
    // SAFETY: `inputs` is a valid slice of INPUT structures.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else if sent == 0 {
        // SAFETY: reads thread-local error state.
        Err(InputFailure::Rejected(unsafe { GetLastError() }.0))
    } else {
        Err(InputFailure::Partial)
    }
}

/// Releases every button recorded as held. Safe to call from a panic hook.
pub fn release_all_held() {
    let held = HELD.swap(0, Ordering::SeqCst);
    for b in MouseButton::ALL {
        if held & button_bit(b) != 0 {
            let _ = send_raw(&[MouseEvent { flags: button_flags(b).1.0, dx: 0, dy: 0 }]);
        }
    }
}

/// True when MyClicker believes it is holding a button down.
pub fn any_button_held() -> bool {
    HELD.load(Ordering::SeqCst) != 0
}

/// The real input sink.
#[derive(Debug, Default)]
pub struct SendInputSink;

impl InputSink for SendInputSink {
    fn deliver(&mut self, op: &InputOp, vs: VirtualScreen) -> Result<(), InputFailure> {
        let events = batch_for(op, vs);
        match op {
            InputOp::Press { button, .. } => {
                // Mark first: if the press lands but the call reports failure,
                // the release is still attempted.
                HELD.fetch_or(button_bit(*button), Ordering::SeqCst);
                send_raw(&events)
            }
            InputOp::Release { button } => {
                let r = send_raw(&events);
                if r.is_ok() {
                    HELD.fetch_and(!button_bit(*button), Ordering::SeqCst);
                }
                r
            }
            InputOp::Click { button, .. } => {
                let r = send_raw(&events);
                if matches!(r, Err(InputFailure::Partial)) {
                    // Part of the batch went through; a press may be pending.
                    let _ = send_raw(&[MouseEvent { flags: button_flags(*button).1.0, dx: 0, dy: 0 }]);
                }
                r
            }
        }
    }

    fn modifiers_held(&mut self) -> bool {
        modifiers_down()
    }

    fn release_all(&mut self) {
        release_all_held();
    }
}

/// True while Ctrl, Alt, Shift or either Windows key is physically held.
pub fn modifiers_down() -> bool {
    let down = |vk: VIRTUAL_KEY| {
        // SAFETY: GetAsyncKeyState has no preconditions.
        (unsafe { GetAsyncKeyState(i32::from(vk.0)) } as u16 & 0x8000) != 0
    };
    [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VS: VirtualScreen = VirtualScreen { left: 0, top: 0, width: 1920, height: 1080 };

    /// Inverse of Windows' mapping, as documented by the normalization comment.
    fn back(n: i32, origin: i32, size: i32) -> i32 {
        origin + ((i64::from(n) * i64::from(size)) / 65536) as i32
    }

    #[test]
    fn normalization_round_trips_every_pixel() {
        for vs in [
            VS,
            VirtualScreen { left: -2560, top: -360, width: 4480, height: 1440 },
            VirtualScreen { left: 0, top: 0, width: 7680, height: 4320 },
            VirtualScreen { left: -1366, top: 0, width: 3286, height: 1080 },
        ] {
            for x in vs.left..vs.left + vs.width {
                let (nx, _) = normalize(x, vs.top, vs);
                assert!((0..=65535).contains(&nx));
                assert_eq!(back(nx, vs.left, vs.width), x, "x={x} vs={vs:?}");
            }
            for y in vs.top..vs.top + vs.height {
                let (_, ny) = normalize(vs.left, y, vs);
                assert_eq!(back(ny, vs.top, vs.height), y, "y={y}");
            }
        }
    }

    #[test]
    fn normalization_clamps_out_of_range() {
        assert_eq!(normalize(-50, -50, VS), (0, 0));
        let (nx, ny) = normalize(5000, 5000, VS);
        assert_eq!((back(nx, 0, 1920), back(ny, 0, 1080)), (1919, 1079));
    }

    #[test]
    fn batches() {
        let click = InputOp::Click { button: MouseButton::Right, target: Target::Cursor, double: false };
        let b = batch_for(&click, VS);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].flags, MOUSEEVENTF_RIGHTDOWN.0);
        assert_eq!(b[1].flags, MOUSEEVENTF_RIGHTUP.0);

        let dbl = InputOp::Click { button: MouseButton::Left, target: Target::Point { x: 960, y: 540 }, double: true };
        let b = batch_for(&dbl, VS);
        assert_eq!(b.len(), 5);
        assert_eq!(b[0].flags, (MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK).0);
        assert_eq!(b[0].dx, 32768);
        assert_eq!(b[0].dy, 32768);
        let downs = b.iter().filter(|e| e.flags == MOUSEEVENTF_LEFTDOWN.0).count();
        let ups = b.iter().filter(|e| e.flags == MOUSEEVENTF_LEFTUP.0).count();
        assert_eq!((downs, ups), (2, 2));

        let press = InputOp::Press { button: MouseButton::Middle, target: Target::Cursor };
        assert_eq!(batch_for(&press, VS), vec![MouseEvent { flags: MOUSEEVENTF_MIDDLEDOWN.0, dx: 0, dy: 0 }]);
        let rel = InputOp::Release { button: MouseButton::Middle };
        assert_eq!(batch_for(&rel, VS), vec![MouseEvent { flags: MOUSEEVENTF_MIDDLEUP.0, dx: 0, dy: 0 }]);
    }
}
