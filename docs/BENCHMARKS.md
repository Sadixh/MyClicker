# Benchmarks

Every number here was measured, none estimated, on the **0.1.0 release executable**: the MSVC x64 build from CI (SHA-256 `7f3962aa62e0bd3c8edad49f806d5a2cf854f8fae452e8f432d1c98e219b8843`, 1,622,016 bytes). Two independent CI runs produced this same file. Each figure says how many samples it rests on; where there are few, only the median and the range or maximum are given, because a 99th percentile of 30 samples is just the maximum.

Two places were used:

| | Development machine | GitHub-hosted runner |
|---|---|---|
| Used for | Size, startup, idle memory and CPU, the long run. Nothing that sends input. | Everything that sends real mouse and keyboard input. |
| CPU | Intel Core i5-9300H, 4 cores, 8 threads | AMD EPYC 7763, 2 virtual CPUs (shared VM) |
| Windows | Windows 11 Pro for Workstations, build 26300 | Windows Server 2025 Datacenter, build 26100 |
| Display | 1920 × 1080 at 100% | 1024 × 768 at 100% (virtual) |
| Conditions | In normal use, other applications open | Disposable VM; timing is noisy |
| Date | 15 December 2026 | 14 December 2026 |

Real-input tests ran only on the hosted runner because they move the pointer and click: on a desktop someone is using they could click into other windows. See [TESTING.md](TESTING.md#clicklab).

**Sizes** use MB = 1,048,576 bytes, as Windows does. **Memory** is shown two ways. *Private bytes* is memory committed by MyClicker alone. *Working set* is the RAM the process is using right now, including pages of shared system DLLs (Direct2D, DirectWrite, UI Automation) that other programs use too; it's the figure Task Manager shows by default. Neither is "the" memory use; both are given.

## Application (development machine)

`clicklab measure MyClicker.exe --runs 30`. It starts MyClicker with temporary settings, sends no input and registers no shortcuts.

| Measurement | Target | Result |
|---|---|---|
| Executable size | under 10 MB | 1.55 MB (1,622,016 bytes) |
| Startup: process entry to first painted frame, 30 launches | under 500 ms | median 80.4 ms, p95 88.9 ms, max 154.6 ms |
| Startup: launch to process exit, outside view, 30 launches | | median 128.7 ms, p95 216.3 ms, max 230.0 ms |
| Idle with the window open, 10 launches, 10 s each | under 15 MB private, CPU about 0 | private: median 14.7 MB (13.6 to 14.9 MB); working set: median 35.2 MB (35.0 to 35.4 MB); CPU 0.000% in every launch |
| Idle hidden in the notification area (`--tray`), 10 launches | | private 3.1 MB; working set 18.6 MB; CPU 0.000% |
| Closing | | every launch exited cleanly with code 0 |

The idle private-memory target is met, but with little margin: the median is 14.7 MB against 15 MB. On the hosted runner the same file used 12.8 MB.

### Where startup time goes

One launch of the release executable with `--startup-probe`, milliseconds since process entry:

| Step | ms |
|---|---|
| COM initialised | 2.2 |
| Window created | 8.8 |
| Settings loaded | 9.0 |
| Direct2D and DirectWrite factories | 10.4 |
| Engine and shortcut threads started | 10.6 |
| Theme, displays, accessibility, session notifications | 20.4 |
| Notification icon added | 34.3 |
| First layout | 38.9 |
| First frame built | 63.1 |
| First frame rendered | 110.5 |

Rendering the first frame, which includes creating the Direct2D render target, is the largest step.

## Clicking and stopping (hosted runner, real input)

`clicklab all MyClicker.exe --runs 30` and the keystroke-injecting shortcut tests, run by the [ClickLab workflow](../.github/workflows/clicklab.yml). ClickLab sends real `SendInput` events to its own test window and timestamps what arrives. Timing on a shared 2-CPU virtual machine is worse than on a desktop; read these as a lower bound on quality.

### The app itself

| Measurement | Target | Result |
|---|---|---|
| Startup to first frame, 30 launches | under 500 ms | median 98.3 ms, p95 119.7 ms, max 183.0 ms |
| Idle, window open, 5 launches | under 15 MB private | private 12.8 MB (12.7 to 12.8); working set 34.0 MB; CPU 0.000% |
| Idle, hidden, 5 launches | | private 3.0 MB; working set 18.0 MB; CPU 0.000% |
| Clicking at 100 per second through the real app, 10 s | under 30 MB private | private 13.6 MB, working set 35.7 MB, CPU 4.2% of one core |
| Start shortcut to first click (1 sample) | | 37.9 ms (includes the wait for modifier keys to be released) |
| Gaps between presses, 100 per second, n = 999 | | deviation from 10 ms: median 0.18, p95 0.51, max 6.17 ms |
| Emergency key while clicking (1 trial) | clicking stops within 20 ms | no press arrived after the key; no button held |

### Engine timing

| Scenario | Delivered | Gap deviation from the period (median / p95 / max) | Drift | CPU, one core |
|---|---|---|---|---|
| 100/s, efficient | 500 of 500 | 0.18 / 0.45 / 1.00 ms | 0.39 ms over 5 s | 2.2% |
| 100/s, precise | 500 of 500 | 0.02 / 0.11 / 0.43 ms | 0.05 ms | 12.7% |
| 1,000/s, efficient | 2,000 of 2,000 | 0.25 / 0.50 / 1.53 ms | 0.30 ms over 2 s | 17.4% |
| 1,000/s, precise | 2,000 of 2,000 | 0.01 / 0.08 / 1.05 ms | 0.07 ms | 86.5% |

CPU is for the whole ClickLab process, which also runs the test window that receives every click. At 1,000 per second in efficient mode the engine skipped 5 deadlines after short stalls, as designed (a deadline missed by half a period is skipped rather than made up with a burst), and still delivered all 2,000 clicks.

Other checks in the same run, all passed: five points across the test window arrived at the exact pixel and tagged (20 messages); left, right and middle, single and double, every press released; 200 start/stop cycles in 0.7 s with every press released.

### Stopping

| Path | n | Median | p95 | Max |
|---|---|---|---|---|
| `stop()` to engine idle, random moments at 200 clicks/s | 30 | 0.258 ms | 0.513 ms | 0.590 ms |
| Stop request to buttons released (engine's own measure) | 30 | 0.021 ms | 0.269 ms | 0.284 ms |

No press arrived after `stop()` returned and no button was left held. The two shortcut tests that inject real keystrokes (`cargo test -p myclicker-engine --test hotkeys -- --ignored`) passed: the emergency shortcut stops the engine with no UI thread involved, and the start/stop shortcut toggles a run.

### Interruptions

`clicklab interrupt` starts MyClicker clicking at the test window, then sends each message Windows would send. All five stopped clicking: session locked, console disconnected (user switch), suspend, display change with a fixed point, and shutdown or sign-out requested. These are the messages, not the real events; a real lock and a real sleep were not performed.

## Long run

`clicklab soak --long 600`: the real engine thread, timer and scheduler for 10 minutes at 100 clicks per second, efficient timing, with a recording sink instead of `SendInput` (so no input is sent). ClickLab built by CI with the release settings.

On the development machine:

| Measurement | Result |
|---|---|
| Clicks | 60,008 scheduled, 60,008 delivered; 0 skipped, 0 failed |
| Engine lateness vs deadline, n = 60,008 | median 0.66 ms, p95 0.95 ms, p99 1.10 ms, max 2.38 ms |
| Gap deviation from the 10 ms period, n = 60,007 | median 0.17 ms, p95 0.58 ms, p99 0.70 ms, max 2.17 ms |
| Drift over 10 minutes | 0.78 ms |
| CPU (ClickLab process) | 0.12% of one core |
| Private memory | 1.21 MB at start, 1.30 MB after 5 s, 1.24 MB at the end |

Percentiles in the soak come from a log-bucket histogram (the upper edge of the bucket), as in the app's own statistics. Memory is ClickLab's, which runs the same engine code as MyClicker; it shows the engine doesn't grow over time.

On the hosted runner the same 10-minute run delivered all 59,812 clicks, but the shared VM stalled often enough that 200 deadlines were skipped and the worst lateness was 36.5 ms; drift was 0.35 ms and memory stayed flat (1.27 MB after 5 s, 1.24 MB at the end).

## Earlier development measurements

Before the audit, the app was measured with a GNU development build on the development machine, including real-input runs there. Those builds aren't released and aren't described further, with one exception that hasn't been repeated on the release build: **the renderer comparison.** With `--hardware` (Direct2D on the GPU, NVIDIA GTX 1650 driver), idle private memory was about 53 MB and first paint 305 ms, against 13 to 14 MB and 93 ms with the default software renderer. That memory cost is why software rendering is the default. Other GPUs will differ.

## Not measured

- Multiple monitors and scaling other than 100%. Coordinate conversion is unit-tested for four virtual-desktop layouts, including negative origins, but hasn't run on real multi-monitor hardware.
- Real-input timing on physical hardware with the release build (only on the hosted VM).
- Real sleep, lock and user switch (only the messages).
- Windows 10, ARM64, and runs longer than 10 minutes.
- The hardware renderer on the release build.

## 0.2.0 against 0.1.0, 1 January 2027

Both versions built from source on the development machine with the GNU toolchain, so sizes and startup differ from the published MSVC files. Runs alternated between the two builds, with ordinary desktop programs open. The executables were started from a hard disk.

| | 0.1.0 | 0.2.0 |
|---|---|---|
| Executable (GNU build) | 1,366,016 bytes | 1,379,840 bytes |
| Startup to first frame, medians of 2 × 4 launches | 115.3 and 84.8 ms | 85.5 and 87.6 ms |
| Idle, window open: private memory, medians | 14.6 and 14.5 MB | 13.9 and 13.9 MB |
| Idle, notification area: private memory | 3.0 MB | 3.0 MB |
| Idle CPU | 0.000% | 0.000% |
| Clicking at 100/s: CPU cycles per second, 6 pairs of 10 s | 89.7 to 91.1 million | 89.8 to 91.4 million |
| Clicking at 100/s: private memory | 14.3 to 15.8 MB | 14.6 to 15.6 MB |

**CPU percentages at 100 clicks per second are unreliable.** Windows counts process time in ticks of 15.6 ms, and these runs gave anything from 1.1% to 11.1% of one core for the same work. `clicklab active` therefore also counts CPU cycles, which agreed within 2% across all twelve runs: about 4% of one core at this processor's 2.4 GHz base clock.

Hold to click, new in 0.2.0, measured with real key presses (30 holds): from releasing the key to the engine stopped, median 1.15 ms, P99 2.18 ms. Emergency key to engine stopped (30 trials): median 1.48 ms, P99 1.96 ms.

A 10-minute soak of the 0.2.0 engine at 100 clicks per second, into a recording sink instead of real input, delivered 60,006 of 60,006 clicks. Lateness was 0.41 ms at the median and 1.10 ms at P99, drift 0.55 ms over the whole run, and private memory stayed between 1.20 and 1.30 MB.

### The release build of 0.2.0

The MSVC build from CI (1,639,936 bytes; 0.1.0 had 1,622,016), against the published 0.1.0 file (SHA-256 as at the top of this page). On the development machine, both started from a hard disk. Startup is from 60 alternating launches of each; memory and CPU from two alternating rounds of four launches:

| | 0.1.0 | 0.2.0 |
|---|---|---|
| Startup to first frame, median | 84.2 ms | 83.6 ms |
| Startup to first frame, p95 and max | 103.7 and 123.7 ms | 111.6 and 126.5 ms |
| Launches slower than 100 ms | 6 of 60 | 6 of 60 |
| Idle, window open: private memory, medians | 14.6 and 14.3 MB | 14.3 and 14.5 MB |
| Idle, notification area: private memory | 3.1 and 3.1 MB | 3.0 and 3.1 MB |
| Idle CPU | 0.000% | 0.000% |

During the memory rounds, the first launch of one 0.2.0 round took 619 ms, and the first of one 0.1.0 round 127 ms. Both followed a pause, so a file that had left the disk cache is the likely cause. It wasn't isolated.

With real input on GitHub's machine (this time a shared VM with 4 virtual CPUs, AMD EPYC 9V74, so not comparable with the 0.1.0 figures above), all ClickLab scenarios passed:

| Measurement | Result |
|---|---|
| Startup to first frame, 30 launches | median 54.5 ms, p95 64.3 ms, max 227.9 ms |
| Clicking at 100 per second through the app, 10 s | private memory 14.7 MB, 2.7% of one core |
| Gaps between presses, 100 per second, n = 999 | deviation from 10 ms: median 0.24, p95 0.46, max 14.5 ms |
| Emergency key while clicking (1 trial) | no press arrived after the key; no button held |
| `stop()` to engine idle, 30 trials | median 0.19 ms, max 0.34 ms |
| 1,000 per second, precise, 2,000 clicks | all delivered; gap deviation median 0.01, p95 0.05, max 0.50 ms |
| Holding and releasing the start/stop key, 30 times | stopped after every release, no click afterwards |
| Lock, user switch, suspend, display change, shutdown (messages only) | stopped each time |
| 10 minutes at 100 per second, recording sink | 60,005 of 60,005 clicks, drift 0.33 ms, no memory growth |
