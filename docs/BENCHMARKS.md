# Benchmarks

Every number here was measured on release builds with the ClickLab harness in `crates/clicklab`. None are estimates. Where a measurement has a weakness, it's listed next to the number.

## Test machine

| | |
|---|---|
| CPU | Intel Core i5-9300H, 4 cores, 8 threads |
| GPU | NVIDIA GeForce GTX 1650 (the only GPU Windows reports) |
| Windows | Windows 11 Pro for Workstations, build 26300 |
| Display | One 1920 × 1080 display at 100% scaling |
| Build | Rust 1.100.1, `x86_64-pc-windows-gnu`, release profile (fat LTO, one codegen unit, stripped) |
| Date | December 2026 |

The machine was in normal use, not isolated: other applications were open, and some runs overlapped with compiling (noted below).

## How to run them

ClickLab opens a small topmost test window in the top-right corner of the main display and measures what actually arrives there. The engine and app scenarios send real mouse input: they move the pointer and click inside that window, for up to about 20 seconds at a time. Don't use the mouse while they run. Press Esc at any time to stop them.

```powershell
cargo build --release -p myclicker -p clicklab
# Engine: real SendInput into the test window
.\target\release\clicklab.exe engine --out bench
# App: launches MyClicker.exe and measures it from outside
.\target\release\clicklab.exe app .\target\release\MyClicker.exe --out bench\app
# Lock, sleep, display and shutdown messages while clicking
.\target\release\clicklab.exe interrupt .\target\release\MyClicker.exe --out bench\interrupt
# 10 minutes of the real engine with a recording sink (no mouse input)
.\target\release\clicklab.exe soak --long 600 --out bench\soak
```

Each run writes `clicklab-report.md` for people and `clicklab-report.json` for tools.

**Sizes** use MB = 1,048,576 bytes, as Windows does.

**Memory** is reported as private bytes (memory committed by the process alone). Working set is listed too, but it includes shared system DLLs such as Direct2D and DirectWrite that other processes are already using, so it overstates what MyClicker adds.

**Percentiles** for gaps and stop times are exact (sorted samples). Engine lateness comes from the engine's own fixed-size histogram (10 µs buckets below 1 ms, 100 µs to 10 ms), so its percentiles are bucket upper edges: "0.010 ms" means "at most 10 µs".

## Application

`clicklab app` against `MyClicker.exe`, software renderer (the default).

| Measurement | Target | Result |
|---|---|---|
| Executable size | < 10 MB | 1.29 MB without resources (1,357,824 bytes); 1.34 MB as shipped with icon, manifest and version (1,401,856 bytes) |
| Startup: process entry to first painted frame (10 launches) | < 500 ms | median 92.7 ms, p95 113.6 ms, max 113.6 ms |
| Startup: launch to process exit, outside view (10 launches) | | median 154 ms, p95 209 ms |
| Idle, window open, 10 s | < 15 MB, CPU ≈ 0 | private 13.8 MB, working set 37.4 MB, CPU 0.000% |
| Idle, hidden in the notification area (`--tray`), 10 s | | private 3.0 MB, working set 19.8 MB, CPU 0.000% |
| Clicking at 100 per second, 10 s | < 30 MB | private 14.5 MB, working set 38.9 MB, CPU 3.44% of one core (0.43% of the whole CPU) |
| Start shortcut to first click | | 19.5 ms (one sample; includes the wait for modifier keys to be released) |
| Click gaps at the window, 100 per second (n = 999) | | deviation from 10 ms: median 0.274, p95 0.693, p99 0.966, max 1.625 ms |
| Emergency key to the last click | < 20 ms | 1 click arrived 0.77 ms after the key, then none; no button held |
| Exit | | clean, exit code 0, settings saved |

A packaged executable with resources, from shortly before the final build, was spot-checked separately: 13.6 MB private and 0 ms of CPU time over 10 seconds idle, 89 ms to first paint.

### Where startup time goes

From `--startup-probe`, one launch, milliseconds since process entry:

| Mark | ms |
|---|---|
| COM initialised | 2.1 |
| Window created | 4.2 |
| Settings loaded | 4.3 |
| Direct2D and DirectWrite factories | 6.3 |
| Engine and shortcut threads started | 6.5 |
| Theme, displays, accessibility, session notifications | 18.4 |
| Notification icon added | 25.3 |
| First layout | 27.2 |
| First frame built | 45.8 |
| First frame rendered | 76.2 |

Rendering the first frame is the largest single step, about 30 ms, and includes creating the Direct2D render target.

### Renderer comparison

The same build, idle with the window open, measured with each Direct2D mode:

| Renderer | Private memory | First paint | Loaded driver DLLs |
|---|---|---|---|
| Hardware (`--hardware`) | 52.8 MB idle, 53.3 MB clicking | 305 ms | `nvwgf2umx.dll`, `nvgpucomp64.dll` |
| Software (default) | 13.1 to 13.8 MB | 93 ms | `D3D10Warp.dll` |

The hardware run also had one 33 ms gap between clicks at 100 per second, against a 1.6 ms worst case with the software renderer. One run of each isn't enough to blame the renderer for that, so treat it as an observation. The memory difference is consistent and is why software is the default. This was measured with an NVIDIA driver only; other GPUs will differ.

## Engine timing

`clicklab engine`: the engine thread with real `SendInput` into the test window. Gap deviation is measured from the timestamps of the button messages the window receives.

| Scenario | Clicks | Lateness vs deadline (p50 / p99) | Gap deviation (p50 / p95 / p99 / max) | Drift | CPU, one core |
|---|---|---|---|---|---|
| 100/s, efficient | 500 of 500 | 0.71 / 1.20 ms | 0.254 / 0.776 / 0.941 / 1.144 ms | 0.86 ms over 5 s | 3.1% |
| 100/s, precise | 500 of 500 | 0.010 / 0.010 ms | 0.019 / 0.095 / 0.174 / 0.534 ms | 0.002 ms | 16.7% |
| 1,000/s, efficient | 2,000 of 2,000 | 0.70 / 1.10 ms | 0.075 / 0.709 / 0.776 / 1.269 ms | 0.38 ms over 2 s | 18.2% |
| 1,000/s, precise | 2,000 of 2,000 | 0.010 / 0.010 ms | 0.018 / 0.065 / 0.143 / 0.361 ms | 0.18 ms | 90.2% |

CPU is for the whole ClickLab process, which includes the test window handling every click. MyClicker's own figure at 100 per second (3.44%, above) is in line.

At 1,000 per second in efficient mode the engine skipped 5 deadlines after short stalls, as designed: a deadline missed by half a period is skipped instead of being made up with a burst. The run still delivered all 2,000 clicks. The report from that run marked it FAIL because the check then required zero skips, and computed drift as 5.38 ms by leaving the 5 skipped periods out of the ideal span. Both were harness mistakes, since fixed; the drift above (0.38 ms) is the same measurement with the skipped periods counted. The engine scenarios were not re-run after the fix, to avoid taking over the mouse again.

Other engine checks from the same run, all passed:

- **Coordinates.** Five points across the test window: all 20 button messages arrived at the exact pixel, all tagged.
- **Buttons.** Left, right and middle, single and double: every press matched by a release.
- **Start/stop stress.** 200 start/stop cycles in 0.8 s, 346 presses, every one released, none held at the end.

## Stopping

| Path | n | Median | p95 | p99 | Max |
|---|---|---|---|---|---|
| `stop()` call to engine idle, at random moments, 200 clicks/s | 30 | 0.256 ms | 0.636 ms | 0.646 ms | 0.646 ms |
| Stop request to buttons released (engine's own measure) | 30 | 0.018 ms | 0.331 ms | 0.332 ms | 0.332 ms |
| Emergency key (injected keystroke) to engine stopped | 20 | 1.682 ms | 1.849 ms | 2.068 ms | |

No press arrived after `stop()` returned, and no button was left held in any run.

The emergency-key figures come from the shortcut integration tests (`cargo test -p myclicker-engine --test hotkeys -- --ignored`), which inject real keystrokes. They were run on a **debug** build; a release build should be faster, but hasn't been measured this way. The release app measurement above (0.77 ms to the last click) agrees.

## Interruptions

`clicklab interrupt` starts MyClicker clicking at the test window, then sends each message Windows would send. All passed:

| Event | Result |
|---|---|
| Session locked (`WTS_SESSION_LOCK`) | stopped |
| Console disconnected, as on a user switch (`WTS_CONSOLE_DISCONNECT`) | stopped |
| Suspend (`PBT_APMSUSPEND`) | stopped |
| Display settings changed, with a fixed point | stopped |
| Shutdown or sign-out requested (`WM_QUERYENDSESSION`) | stopped; last click 0.67 ms after the message |

These are the messages, not the real events. A real lock and a real sleep were not performed; see the [release readiness report](RELEASE_READINESS.md).

## Long run

`clicklab soak --long 600`: the real engine thread, timer and scheduler for 10 minutes at 100 clicks per second, efficient timing, with a recording sink instead of `SendInput` so it doesn't move the mouse.

| | Result |
|---|---|
| Clicks | 60,008 scheduled, 60,008 delivered, 0 skipped, 0 failed |
| Lateness vs deadline | median 0.56, p95 0.97, p99 1.10, max 2.26 ms |
| Gap deviation | median 0.21, p95 0.66, p99 0.84, max 1.77 ms (histogram bucket edges) |
| Drift over 10 minutes | 0.61 ms |
| CPU | 0.12% of one core |
| Private memory | 1.34 MB after 5 s, 1.29 MB at the end |
| Buttons held at the end | none |

The machine was also compiling for part of this run, which probably explains the 2.26 ms maximum. An earlier 10-minute run reported memory growing by about 1 MB; that was ClickLab storing every gap in a growing list, not the engine. The harness now uses a fixed-size histogram, and the run above shows flat memory.

## Not measured

- Multiple monitors and scaling other than 100%. Only one display was available. Coordinate conversion is covered by unit tests, but not by a real multi-monitor run.
- The MSVC build that CI produces. All numbers are from the GNU target; size and memory should be similar, but the first CI build needs checking.
- ARM64.
- Real sleep, lock and user switch (only the messages were simulated).
- Hours-long runs, and runs at 1,000 per second for longer than 2 seconds.
- Other hardware, and Windows 10.
