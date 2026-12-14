# Testing

MyClicker is tested at three levels: automated tests that run anywhere (`cargo test`), ClickLab runs that send real input to a local test window, and a manual checklist for what only a person at the machine can judge.

## Automated tests

`cargo test --workspace` runs 122 tests in a few seconds. None of them move the mouse.

| Crate | Tests | What they cover |
|---|---|---|
| `myclicker-core` | 59 | Decimal parsing and unit conversion; settings validation and the limits; the scheduler under a virtual clock (deadlines, drift, skipped stalls, stop at every phase, button release on every exit, modifier wait, failure handling); shortcut rules; profile operations; the settings file (repairs, size limit, atomic writes, invalid and newer files, strict import); statistics. |
| `myclicker-engine` | 4 unit, 13 engine, 4 shortcut | The real engine thread and timer with a recording sink: exact counts on schedule, duration runs, countdown cancel, stop latency, no clicks after `stop()` returns, emergency stop from another thread, button released when stopped mid-press, no overlapping runs, start/stop stress, precise mode. Shortcuts: register, conflict and unregister; failed changes keep the old shortcut; suspend and resume; 200 register cycles without leaks. |
| `myclicker` | 36 | Window state rules (validation, warnings, hints, conservative defaults); the UI toolkit (Tab order, Enter and arrow keys, click semantics, disabled and modal states, scrolling, accessibility actions, animations settling and switching off with reduced motion); the main and settings screens (every control named, starting by keyboard alone, settings locked while clicking); text editing; text contrast of at least 4.5:1 in the light and dark themes; path shortening in diagnostics. |
| `xtask` | 6 | ICO and PNG writers, the deterministic zip, the PE checksum and import reader, line-ending normalisation. |

The engine and shortcut tests use real Windows timers, threads and `RegisterHotKey`, so they need Windows. Shortcut tests register `Ctrl+Alt+Shift+F23` and `F24`, which nothing else uses, and run one at a time because shortcuts are system-wide.

### Tests that inject keystrokes

Two shortcut tests are ignored by default because they press keys through `SendInput`:

```powershell
cargo test -p myclicker-engine --test hotkeys -- --ignored
```

They check that the emergency shortcut stops the engine with no UI thread involved, and that the start/stop shortcut toggles a run. They type `Ctrl+Alt+Shift+F23` and `F24` only, and the engine uses a recording sink, so nothing is clicked.

## ClickLab

`crates/clicklab` measures MyClicker from outside, with real input arriving at a real window. It opens a small topmost window in the top-right corner of the main display that never takes focus. It records every button message it receives with a timestamp, the position and whether the event carries MyClicker's tag.

| Command | What it does | Moves the mouse |
|---|---|---|
| `clicklab target` | Opens the test window and prints each click; for trying things by hand. | No (you click) |
| `clicklab engine` | Coordinates and tagging, every button and click type, timing at 100 and 1,000 per second in both modes, stop latency, start/stop stress. | Yes, about 20 s |
| `clicklab app <exe>` | Executable size, startup (10 launches), idle memory and CPU (window open and hidden), clicking through the real app with its shortcuts, the emergency key. | Yes, about 10 s |
| `clicklab interrupt <exe>` | Lock, disconnect, suspend, display change and shutdown messages while clicking. | Yes, a few seconds |
| `clicklab soak --long <secs>` | The real engine for a long run with a recording sink; drift, memory and CPU over time. | No |
| `clicklab all <exe>` | `engine`, `app` and `interrupt` in one report. | Yes |

Before anything moves, ClickLab registers Esc as its own emergency stop and refuses to run if it can't. Pressing Esc aborts the run at once. Every run checks at the end that no mouse button is still down.

The app scenarios write their own settings in a temporary folder (`--settings-dir`) and use `Ctrl+Alt+Shift+F23` and `F24` as shortcuts, so your own settings are never touched.

Results go to `clicklab-report.md` and `.json` in the `--out` folder. [BENCHMARKS.md](BENCHMARKS.md) has the latest figures.

## Accessibility checks

`scripts\uia.ps1` reads and drives the window through UI Automation, the interface screen readers use:

```powershell
.\scripts\uia.ps1                                   # the whole control tree with names, roles and states
.\scripts\uia.ps1 -Action invoke -Name "Advanced"   # press, select, toggle or expand a control
```

The tree should have no unnamed controls, and the status bar's name should change when clicking starts and stops. That change is what screen readers announce.

`scripts\capture.ps1 -Out file.png` saves a screenshot of the window.

## Manual checklist

Run before each release, on the release build.

**Clicking**

- [ ] Each button and click type into a text editor or Paint, with the interval in ms, s and clicks per second.
- [ ] Repeat a set number of times and for a set time: it stops by itself, and the count is right.
- [ ] A fixed point picked with the mouse, then nudged with the arrow keys.
- [ ] Start delay: the countdown shows, and Esc cancels it with no click.
- [ ] Hold Ctrl while pressing F6: clicking waits until Ctrl is released.

**Stopping**

- [ ] F6 and Esc while the window is focused, minimised and hidden in the notification area.
- [ ] Lock with Win+L while clicking: stopped after unlocking, with a message.
- [ ] Sleep and wake while clicking: stopped.
- [ ] Close the window and quit from the notification-area menu while clicking: stops, and no button stays down.

**Displays**

- [ ] Two monitors with different scaling (for example 100% and 150%): fixed points on each land on the right pixel; the picker covers both; the window redraws sharply when dragged across.
- [ ] Change scaling while MyClicker is open.
- [ ] A fixed point on a monitor that is then disconnected: MyClicker stops and explains.

**Windows integration**

- [ ] Start with Windows on, then sign out and in: MyClicker is in the notification area and not clicking.
- [ ] Restart Explorer: the notification-area icon comes back.
- [ ] Start a second copy: the first one comes to the front.
- [ ] Installer: install per user, start, uninstall (with and without deleting settings). Repeat for all users.
- [ ] Portable zip from a fresh folder, with and without `myclicker.portable`.

**Accessibility and appearance**

- [ ] Narrator: every control is announced with a sensible name; "Clicking" and "Stopped" are announced without moving focus.
- [ ] Keyboard only: reach and operate everything; focus is always visible.
- [ ] High-contrast themes: everything readable, focus visible.
- [ ] Animation effects off (Settings, Accessibility, Visual effects): nothing animates.
- [ ] Light, dark and System themes, and switching the Windows theme while open.

## What isn't tested yet

See the [release readiness report](RELEASE_READINESS.md#not-verified). In short: multiple monitors and non-100% scaling, real sleep and lock, the all-users install, the MSVC and ARM64 builds, Windows 10, and the tray menu commands.
