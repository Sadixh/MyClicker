# Testing

MyClicker is tested at three levels: automated tests that run anywhere (`cargo test`), ClickLab runs that send real input to a local test window, and a manual checklist for what only a person at the machine can judge.

## Automated tests

`cargo test --workspace` runs 137 tests in a few seconds, plus 3 ignored ones that inject keystrokes (below). None of them move the mouse. CI runs them on Windows with the MSVC release target, and the 65 platform-independent core tests on Linux.

| Crate | Tests | What they cover |
|---|---|---|
| `myclicker-core` | 66 | Decimal parsing and unit conversion; settings validation and the limits; the scheduler under a virtual clock (deadlines, drift, skipped stalls, stop at every phase, button release on every exit including a failed release, modifier wait, failure handling); shortcut rules; profile operations; the settings file (repairs, size limit, atomic writes, invalid and newer files, files that can't be read, locked or set aside are never overwritten, strict import); statistics. |
| `myclicker-engine` | 6 unit, 13 engine, 4 shortcut | The real engine thread and timer with a recording sink: exact counts on schedule, duration runs, countdown cancel, stop latency, no clicks after `stop()` returns, emergency stop from another thread, button released when stopped mid-press, no overlapping runs, start/stop stress, precise mode. Shortcuts: register, conflict and unregister; failed changes keep the old shortcut; suspend and resume; 200 register cycles without leaks. Hold to click with a pretend key: 40 holds stop in time, and 200 quick taps leave no run behind. |
| `myclicker` | 40 | Notification-area menu (Stop never starts a run, Start never stops one); window state rules (validation, warnings, hints, conservative defaults); the UI toolkit (Tab order, Enter and arrow keys, click semantics, disabled and modal states, scrolling, accessibility actions, animations settling and switching off with reduced motion); the main and settings screens (every control named, starting by keyboard alone, settings locked while clicking); text editing; text contrast of at least 4.5:1 in the light and dark themes; path shortening in diagnostics. |
| `xtask` | 8 | ICO and PNG writers, the deterministic zip, the PE checksum and import reader, the release-protection check (an MSVC test binary must pass it; a GNU one must fail it), licence selection for the notices, line-ending normalisation. |

The engine and shortcut tests use real Windows timers, threads and `RegisterHotKey`, so they need Windows. Shortcut tests register `Ctrl+Alt+Shift+F23` and `F24`, which nothing else uses, and run one at a time because shortcuts are system-wide.

### Tests that inject keystrokes

Three shortcut tests are ignored by default because they press keys through `SendInput`:

```powershell
cargo test -p myclicker-engine --test hotkeys -- --ignored
```

They check that the emergency shortcut stops the engine with no UI thread involved, that the start/stop shortcut toggles a run, and that holding it clicks until it's released (30 holds). They type `Ctrl+Alt+Shift+F23` and `F24` only, and the engine uses a recording sink, so nothing is clicked. Even so, run them only on a machine set aside for testing: injected keystrokes go to whatever has focus. The [ClickLab workflow](../.github/workflows/clicklab.yml) runs them on a disposable GitHub-hosted runner; for 0.1.0 both passed there.

## ClickLab

`crates/clicklab` measures MyClicker from outside, with real input arriving at a real window. It opens a small topmost window in the top-right corner of the main display that never takes focus. It records every button message it receives with a timestamp, the position and whether the event carries MyClicker's tag.

| Command | What it does | Moves the mouse |
|---|---|---|
| `clicklab target` | Opens the test window and prints each click; for trying things by hand. | No (you click) |
| `clicklab measure <exe>` | Executable size, startup (`--runs` launches, default 10) and idle memory and CPU, window open and hidden. Sends no input and registers no shortcuts. | No |
| `clicklab engine` | Coordinates and tagging, every button and click type, timing at 100 and 1,000 per second in both modes, stop latency, start/stop stress. | Yes, about 20 s |
| `clicklab app <exe>` | Everything in `measure`, plus clicking through the real app with its shortcuts and the emergency key. | Yes, about 10 s |
| `clicklab active <exe>` | Only the clicking section of `app`, `--runs` times (default 1). For comparing two builds by turns. | Yes, about 15 s per run |
| `clicklab interrupt <exe>` | Lock, disconnect, suspend, display change and shutdown messages while clicking. | Yes, a few seconds |
| `clicklab soak --long <secs>` | The real engine for a long run with a recording sink; drift, memory and CPU over time. | No |
| `clicklab all <exe>` | `engine`, `app` and `interrupt` in one report. | Yes |

Before anything moves, ClickLab registers Esc as its own emergency stop and refuses to run if it can't. Pressing Esc aborts the run at once. Every run checks at the end that no mouse button is still down.

The app scenarios write their own settings in a temporary folder (`--settings-dir`) and use `Ctrl+Alt+Shift+F23` and `F24` as shortcuts, so your own settings are never touched. They refuse to run while any MyClicker window is open, so ClickLab can never measure, message or close your own copy.

**Where to run the modes that move the mouse.** They click only inside ClickLab's window and check first that it's on top, but they take over the pointer and keyboard focus while they run. Use a machine or VM set aside for testing. For releases they run in the [ClickLab workflow](../.github/workflows/clicklab.yml) (`gh workflow run clicklab.yml`) on a disposable GitHub-hosted runner, which also runs a 10-minute soak and uploads the reports.

Startup is timed with MyClicker's benchmarking option `--startup-probe <file>`: MyClicker writes its startup timings to the file after the first frame and exits. A probe run skips the one-copy-per-session check (so it can be timed repeatedly) and never saves settings.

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

Run before each release, on the release build. For a session with real testers, [BETA_TEST.md](BETA_TEST.md) has the order of work and the most important of these checks.

**Clicking**

- [ ] Each button and click type into a text editor or Paint, with the interval in ms, s and clicks per second.
- [ ] Repeat a set number of times and for a set time: it stops by itself, and the count is right.
- [ ] A fixed point picked with the mouse, then nudged with the arrow keys.
- [ ] Start delay: the countdown shows, and Esc cancels it with no click.
- [ ] Hold Ctrl while pressing F6: clicking waits until Ctrl is released.
- [ ] *Hold to click* on: clicking lasts as long as F6 is held, in a normal window and with an administrator window in front (there it may stop early, but must never run on after the release).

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
- [ ] Installer: install, start, uninstall interactively (with and without deleting settings).
- [ ] Portable zip from a fresh folder, with and without `myclicker.portable` (with the marker: verified for 0.1.0 by script).

**Accessibility and appearance**

- [ ] Narrator: every control is announced with a sensible name; "Clicking" and "Stopped" are announced without moving focus.
- [ ] Keyboard only: reach and operate everything; focus is always visible.
- [ ] High-contrast themes: everything readable, focus visible.
- [ ] Animation effects off (Settings, Accessibility, Visual effects): nothing animates.
- [ ] Light, dark and System themes, and switching the Windows theme while open.

## Installer

Tested on the 0.1.0 release installer (Inno Setup 6.7.4), per user, silently, on Windows 11:

- Install: no administrator rights used ("Administrative install mode: No"); program, `LICENSE.txt`, `THIRD_PARTY_NOTICES.txt` and uninstaller in `%LOCALAPPDATA%\Programs\MyClicker`; installed executable byte-identical to the standalone one; Start menu shortcut; uninstall entry in HKCU with name, version, publisher and icon; nothing in HKLM.
- Upgrade while MyClicker was running hidden in the notification area: Restart Manager closed it (exit code 0) and the files were replaced.
- Silent uninstall: program, shortcut, uninstall entry and a Start with Windows value removed; the settings folder kept.

Since 0.2.0, CI repeats these checks on the installer it has just built, including an upgrade over the published 0.1.0 while it runs ([installer/smoke-test.ps1](../installer/smoke-test.ps1)).

Not re-tested on the release installer: the interactive wizard pages, and the uninstaller's "delete settings?" question (both were exercised on an earlier development build of the same script).

## Reproducibility

Five builds of 0.1.0 on different GitHub-hosted runners (three CI runs, the ClickLab run and the release run) produced the identical executable, SHA-256 `7f3962aa62e0bd3c8edad49f806d5a2cf854f8fae452e8f432d1c98e219b8843`. The portable zip from the release run is also byte-identical to the one from an earlier CI run. The installer embeds its build time, so it differs between builds.

For 0.2.0, the CI run and the ClickLab run of 1 January 2027 also produced identical executables, SHA-256 `dc0618217a73fa0527993f31762faa7f674dc2a9303b462d6f3a8ea283aa36a4`.

## What isn't tested yet

See the [release readiness report](RELEASE_READINESS.md#not-verified). In short: multiple monitors and non-100% scaling, real sleep and lock (only the messages), Windows 10, real-input runs on physical hardware with the release build, the interactive installer wizard, and the notification-area menu by hand.
