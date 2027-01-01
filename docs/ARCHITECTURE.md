# Architecture

MyClicker is a Rust application that talks to Win32 directly. It draws its own interface with Direct2D and DirectWrite and exposes it to screen readers through UI Automation (via AccessKit). The clicking engine runs on its own thread and knows nothing about the window.

This document records why it's built that way, how the pieces fit, and what the choices cost.

## The decision

### Requirements that shaped it

- Idle memory under 15 MB, active under 30 MB, startup under 500 ms, an executable under 10 MB.
- No continuous rendering and no busy-waiting by default.
- Stop latency under 20 ms, even if the UI is busy.
- A distinctive design (not stock Windows controls) that is still fully accessible: keyboard, focus, screen readers, high contrast, DPI.
- No Electron, Chromium or WebView.

### Options considered

| Option | For | Against |
|---|---|---|
| **Rust + raw Win32 + Direct2D (chosen)** | Smallest runtime footprint: only system DLLs. Full control of the message loop, so the window does nothing when idle. Direct2D and DirectWrite give ClearType-quality text and work in a software mode. Rust's memory safety covers the code that parses files. | We write our own widgets, layout and accessibility tree. More code than using a toolkit. |
| Rust + egui (eframe) | Mature, fast to build with, AccessKit support built in, repaints only on input. | Renders through a GPU context (OpenGL or wgpu). On the test machine, creating a hardware Direct3D device alone added about 40 MB of private memory (see [Rendering](#rendering)), which would break the idle target. Its own text renderer doesn't match Windows text rendering. |
| Rust + a lighter toolkit (Slint, native-windows-gui) | Slint has a software renderer and a declarative UI language. native-windows-gui wraps real Win32 controls, which bring accessibility for free. | Slint's licence (GPL or Slint's own royalty-free licence) adds terms on top of MyClicker's MIT licence for anyone who redistributes it. Stock Win32 controls can't reach the intended design without owner-drawing nearly everything, and owner-drawn controls lose much of the free accessibility. |
| C++ + Win32 | The same runtime profile as the chosen option, and the most direct access to every API. | No memory safety for the settings parser and import code. Dependency management and reproducible builds are harder. The brief preferred Rust. |

Alternatives were judged on documented properties and on the renderer measurements below; we did not build and measure a prototype of each.

### What we gave up

- **Own widgets.** About 1,700 lines for the immediate-mode toolkit (`ui.rs`) and another 1,200 for the view. Every widget had to be made keyboard-operable and given an accessibility node by hand.
- **Text editing.** Fields are single-line, with caret, selection and clipboard support but no undo and no IME composition window. Fields only take numbers and profile names, so the gap mostly affects profile names typed through an IME.
- **Windows only.** The engine, input and UI all use Win32. `myclicker-core` is portable and tested on any OS, but there's no other front end.

## Workspace

```text
crates/
  myclicker-core     Pure logic, no OS calls. Units, settings model, scheduler,
                     shortcut rules, profiles, settings file, statistics, logo.
  myclicker-engine   Windows backend: engine thread, timer, SendInput,
                     global shortcuts, displays, a recording sink for tests.
  myclicker          The app: window, UI toolkit, view, renderer, tray icon,
                     point picker, Windows integration.
  clicklab           Test target window and benchmark runner (not shipped).
xtask                Icons, packaging, resource embedding, checksums.
```

Dependencies point one way: `myclicker` uses `myclicker-engine`, which uses `myclicker-core`. Core has no `unsafe` code and no Windows dependency, so the scheduler and every validation rule run in ordinary unit tests with a virtual clock.

Shipped third-party crates: `windows` (Microsoft's bindings), `accesskit` and `accesskit_windows`, `serde` and `serde_json`, plus their dependencies. The full list with licences is in [WINDOWS_APIS.md](WINDOWS_APIS.md#dependencies).

## Threads

```mermaid
flowchart LR
    subgraph UI thread
        W[Window procedure] --> S[State]
        S --> V[View: UI frame]
        V --> R[Direct2D renderer]
        V --> A[AccessKit tree]
    end
    subgraph Engine thread
        E[Scheduler] --> T[High-resolution timer]
        E --> I[SendInput]
    end
    subgraph Shortcut thread
        H[RegisterHotKey loop]
    end
    S -- start/stop --> E
    E -- phase changes --> W
    H -- emergency stop --> E
    H -- shortcut pressed --> W
```

- **UI thread.** The Win32 message loop. It builds a frame only in response to input, a state change or a running animation, so an idle window costs nothing.
- **Engine thread.** One per run, at `THREAD_PRIORITY_HIGHEST`. It owns the timer and sends input. It reports progress through atomics and posts a message to the window only when the phase changes.
- **Shortcut thread.** Registers the global shortcuts and waits for them. When the emergency stop fires, this thread stops the engine itself and only then tells the window. Stopping never depends on the UI thread.

Direct2D's software renderer and UI Automation start a few worker threads of their own; the process has about 15 threads in total when idle.

## The engine

`myclicker-core::model` turns what the user typed into a validated `ClickPlan`: period, button, click type, press duration, stop condition, target and timing mode. Everything that can be wrong is caught there, and the engine only accepts a plan.

The scheduler in `myclicker-core::runner` then follows a few rules.

- **Absolute deadlines.** Click *n* is due at `start + n × period`. A late wake-up delays one click but never shifts the ones after it, so there's no drift.
- **No bursts.** If the thread falls half a period or more behind (a system stall, or the machine sleeping), the missed deadlines are counted as skipped and the schedule carries on from the next one. Clicks are never replayed.
- **Modifiers first.** Before the first click the engine waits for Ctrl, Alt, Shift and Win to be released. The user may still be holding the start shortcut, and a click sent then would become Ctrl+click.
- **Always release.** Every exit path releases any held button before it returns. Input that fails three times in a row (for example on the secure desktop) ends the run.

### Timing

Waits use a waitable timer created with `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, available since Windows 10 version 1803. It wakes within a fraction of a millisecond and, unlike `timeBeginPeriod(1)`, doesn't raise the timer resolution for the whole system. Older systems would fall back to a normal timer plus `timeBeginPeriod(1)`, held only while a run is active; that path exists for robustness only, since the installer requires Windows 10 1809 or later and it hasn't been tested.

Every wait also waits on a stop event. A stop request sets a flag and signals the event, so the engine wakes at once instead of finishing the current interval.

*Precise timing* is opt-in. The engine sleeps until 1.5 ms before the deadline and then spins. On the release build (hosted runner, 100 clicks per second) median lateness drops from 0.31 ms to 0.01 ms, at the cost of CPU: 12.7% of one core against 2.2% for the test process. [BENCHMARKS.md](BENCHMARKS.md#engine-timing) has the details.

### Input

A click is one `SendInput` call: press and release, twice for a double click, preceded by an absolute move for a fixed point. Windows inserts a batch without interleaving other input, so the user's own mouse movement can't split a click.

Fixed points are stored in physical virtual-desktop pixels. They are converted to the 0–65535 range that `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` expects, using the current virtual-desktop bounds, so they land on the same pixel on any monitor at any scale. The ClickLab tests check this at the pixel level.

Every event carries `dwExtraInfo = 0x4D59434C` ("MYCL"). The tag doesn't hide anything: it lets MyClicker's own test target, and any other software that wants to, recognise MyClicker's input.

Buttons that are down are tracked in a process-wide mask. A panic hook releases them, so even a crash on the engine thread can't leave a button held.

## Shortcuts

Global shortcuts use `RegisterHotKey`. MyClicker installs no keyboard hook and never sees any other keystrokes.

- The start/stop shortcut (F6 by default) is registered all the time.
- The emergency stop (Esc by default) is registered only while a run is active. Esc stays available to every other app the rest of the time. If it can't be registered, the run doesn't start.
- `myclicker-core::hotkey` rejects combinations that Windows reserves (the Win key, Alt+Tab, Alt+F4, Ctrl+Esc and others), F12 (reserved for debuggers), plain typing keys, common shortcuts such as Ctrl+C, lock keys, and the same key for both roles. Each rejection has a message that says why.
- If another app already owns a shortcut, Settings shows which one failed and why, and a notice appears in the main window.
- **Hold to click** (off by default) clicks while the start/stop key is down. `RegisterHotKey` reports only the press, so the shortcut thread then waits on a high-resolution timer and checks that one key every millisecond until it's up. It polls at no other time. The thread stops the engine itself, as it does for the emergency stop. The emergency stop, a changed shortcut and leaving the mode all end the hold, and a release that arrives before the run has started cancels it. Only F1 to F11 and F13 to F24 without modifiers can be held: a held Ctrl would turn every click into Ctrl+click.

## Settings

Settings are one JSON file with a schema version, kept in `%APPDATA%\MyClicker` (or next to the executable in portable mode).

- **Writes are atomic.** Write to `settings.json.tmp`, flush, then rename over the old file. A crash mid-write can't leave a half-written file. Changes are saved 700 ms after the last edit.
- **Reads are defensive.** Files over 1 MB are refused. Values out of range reset that profile to defaults. Invalid shortcuts fall back to the defaults. Each repair is reported to the user. A file that won't parse is renamed `settings.invalid-<time>.json`, not deleted, and MyClicker starts with defaults.
- **Newer files are kept.** A file written by a newer version is copied to `settings.newer-<time>.json` before this version saves over it.
- **Unreadable files are left alone.** If the file can't be read (locked, permissions), or can't be renamed or copied aside, MyClicker starts with what it could load, says so, and saves nothing for that session.
- **Imports are strict.** An imported file must be a MyClicker export (or settings file) and every profile in it must be valid, or nothing is imported.

## The interface

`ui.rs` is a small immediate-mode toolkit. Each frame, the view (`view.rs`) calls widget functions with explicit rectangles. A widget handles the current event, adds draw commands to a display list and adds a node to the accessibility tree. `gfx.rs` renders the display list with Direct2D.

Layout is in device-independent pixels. The window is per-monitor DPI aware (v2) and re-renders at the new scale when it moves to another monitor.

Win32 calls that can send messages back into the window (dialogs, menus, `SetWindowPos`) are queued and run after the frame, so the window procedure never re-enters while the state is borrowed.

Animations last 100 to 180 ms (hover 120 ms, toggles 140 ms, disclosure and toasts 160 ms). They're skipped entirely when Windows animation effects are turned off.

### Accessibility

AccessKit publishes the tree to UI Automation. Every control has a role, a name and its state, and the status panel is a live region, so screen readers announce "Clicking" and "Stopped" without the user moving focus. Focus rings show for keyboard use. Tab order follows the visual order. The theme switches to the system colours in high-contrast mode, and no state is shown by colour alone.

### Rendering

Direct2D can render with the GPU or in software (WARP). We measured both on the development machine (NVIDIA GeForce GTX 1650, 1080p display) with a development build; the release build with software rendering uses 14.7 MB and reaches its first frame in 80 ms ([BENCHMARKS.md](BENCHMARKS.md)):

| Renderer | Private memory, idle | Startup to first frame |
|---|---|---|
| Hardware | 52.8 MB | 305 ms |
| Software (default) | 13.8 MB | 93 ms |

Most of the hardware figure is the graphics driver: `nvwgf2umx.dll` and its compiler load into the process as soon as a Direct3D device exists. MyClicker's window is small and redraws only on change, so software rendering costs nothing visible, and it is the default. `--hardware` (or `MYCLICKER_RENDERER=hardware`) switches to the GPU.

## Windows integration

- **Notification area.** The icon gains a green dot while clicking. Its menu offers Open, Start or Stop, and Quit. If Explorer restarts, the icon is added again.
- **Single instance.** A named mutex in the session namespace. A second launch asks the first to show its window and exits.
- **Session and power.** A lock, a user switch, suspend, a display change while a fixed point is set, and a shutdown or sign-out request all stop the run.
- **Start with Windows.** Off by default. When turned on it writes one value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` that starts MyClicker hidden with `--tray`. It never starts clicking.

## Diagnostics

- **Copy diagnostics** (Settings) copies the version, Windows build, displays, renderer, shortcut state, startup time and timing statistics from the last run. Profile folders appear as `%APPDATA%` or `%USERPROFILE%`, so the text can be pasted into a public issue without revealing the Windows user name.
- **crash.txt.** A panic writes the message and location next to the settings file. Nothing is sent anywhere.
- **--startup-probe <file>** writes the time to first frame and named startup marks as JSON. ClickLab uses it for the startup benchmark.
