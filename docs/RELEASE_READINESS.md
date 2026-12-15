# Release readiness: MyClicker 0.1.0

Assessed 15 December 2026 on the release build: MSVC x64, executable SHA-256 `7f3962aa62e0bd3c8edad49f806d5a2cf854f8fae452e8f432d1c98e219b8843`. The pre-release audit and its findings are in [AUDIT_PRE_RELEASE.md](../AUDIT_PRE_RELEASE.md); the full verification matrix is in [FINAL_RELEASE_REPORT.md](../FINAL_RELEASE_REPORT.md).

## Verdict

**Ready for a public pre-release, not for a stable label.** Everything that could be tested on the release build passed. What keeps it a pre-release is what couldn't be tested: more than one monitor, scaling above 100%, Windows 10, real sleep and lock, and real-input runs on physical hardware (they ran on a hosted VM).

## Targets

| Target | Measured on the release build | |
|---|---|---|
| Executable under 10 MB | 1.55 MB | Met |
| Startup under 500 ms | median 80 ms, max 155 ms (30 launches) | Met |
| Idle RAM under 15 MB | 14.7 MB private, median of 10 launches (range 13.6 to 14.9); 35.2 MB working set | Met, narrowly |
| Idle CPU about 0 | 0.000% in all 20 idle launches | Met |
| Active RAM under 30 MB | 13.6 MB private at 100 clicks/s (VM) | Met |
| Stop latency under 20 ms | stop request to idle: median 0.26 ms, max 0.59 ms (30 trials, VM); no click after the emergency key | Met |
| No networking code | no networking crates or imports; packaging enforces it | Met |
| No busy-waiting by default | efficient mode sleeps on a high-resolution timer; spinning only with precise timing | Met |
| No idle rendering | frames only on input, state change or animation | Met (0 CPU idle) |

Task Manager's default Memory column shows something close to the working set (about 35 MB with the window open), not private bytes. [BENCHMARKS.md](BENCHMARKS.md) explains the difference.

## Verified on the release build

- **Build and security properties** (independent PE parser and `cargo xtask dist`'s own check): ASLR with high-entropy addresses, DEP, Control Flow Guard (instrumented, function table present), `DependentLoadFlags = 0x800`, statically linked C runtime, no delay loads, valid PE checksum, zero timestamps, `asInvoker` manifest with per-monitor DPI awareness, version information and icons. Imports only Windows system DLLs, none for networking.
- **DLL planting:** with fake `wtsapi32.dll`, `dwmapi.dll` and `d2d1.dll` next to it, the release executable ignored them and started normally. A GNU development build in the same test loaded the planted DLL, which is why those builds are never published.
- **Reproducibility:** three CI builds on separate runners produced the identical executable.
- **Automated tests:** 129 passed and 2 ignored on Windows (MSVC), 62 core tests on Linux; `cargo fmt`, `cargo clippy -D warnings` and `cargo deny` clean.
- **Real input** (hosted runner): exact pixel placement and tagging, every button and click type, timing at 100 and 1,000 per second in both modes, stop latency, 200 start/stop cycles, clicking through the real app with its shortcuts, the emergency key, the two keystroke-injecting shortcut tests, and stopping on the lock, user-switch, suspend, display-change and shutdown messages. No button was ever left held.
- **Interface:** the UI Automation tree of the main window and Settings (every control named, with its role and state), and both themes, checked on the release build without injected input.
- **Long run:** 10 minutes at 100 per second with a recording sink, on the development machine and on the runner.
- **Packages:** checksums verified after download; the executable in the zip and the installed one are byte-identical to the standalone file; zip entries intact, text files with Windows line endings, licence and third-party notices included. Portable mode keeps settings in the executable's folder and leaves `%APPDATA%` alone.
- **Installer** (silent, per user): no administrator rights; correct files, shortcut and uninstall entry; upgrade while running (closed by Restart Manager); uninstall removes the program, shortcut, entry and Start with Windows value and keeps settings.

## Not verified

| Area | Why | Risk |
|---|---|---|
| Multiple monitors; scaling above 100%; mixed scaling | Only one 1080p display at 100% was available. Coordinate conversion is unit-tested for four layouts. | Medium: the most likely place for a real bug. |
| Real-input runs on physical hardware with the release build | They take over the mouse, so they ran on a disposable VM, not the development desktop. The same tests passed earlier on the development machine with a development build. | Low. |
| Windows 10 | Only Windows 11 and Windows Server 2025 (runner) were available. | Low to medium. |
| Real sleep, lock, user switch and a real UAC prompt while clicking | Only the Windows messages were simulated; the stop after repeated `SendInput` failures is unit-tested. | Low: the handlers are simple. |
| Interactive installer wizard and the uninstaller's "delete settings?" question | Not re-run on the release installer; exercised on an earlier development build of the same script. | Low. |
| Notification-area menu by hand | The new Start/Stop logic is unit-tested; the menu wasn't clicked on the release build. | Low. |
| Narrator end to end | The UI Automation tree was checked with a script; a screen reader wasn't used on the release build. | Low to medium. |
| Hardware renderer on the release build | Opt-in only. | Low. |
| ARM64 | Not built. | Not shipped. |

## Known limitations

- **No clicking into elevated windows.** Windows blocks input from a normal process into administrator windows, UAC prompts and the lock screen. On a secure screen `SendInput` fails and MyClicker stops; input to an elevated window is dropped silently and MyClicker can't tell.
- **Not code-signed.** SmartScreen may warn on first run. Checksums, reproducible builds and (for releases built in the public repository) a build-provenance attestation are provided instead.
- **Text fields have no undo and no IME composition window.**
- **English only.**
- **One click pattern at a time.** No recorded sequences or multiple points; out of scope.
- **Efficient timing has up to about 1 ms of jitter**, and at 1,000 per second a few deadlines can be skipped after stalls (the requested count is still delivered). Precise timing is tighter at a CPU cost.
- **Fixed points are absolute.** If the display layout changes, MyClicker stops rather than guessing.
- **Idle memory is close to its target** (14.7 MB of 15 MB private).

## Security and reliability summary

- Runs as the user (`asInvoker`); no networking code, no hooks, no process access, no admin rights. Full list: [WINDOWS_APIS.md](WINDOWS_APIS.md).
- Untrusted inputs (settings and imported files) are size-limited, parsed strictly and range-checked; imports are all-or-nothing.
- Settings writes are atomic. A file with invalid contents is renamed aside; one that can't be read or set aside is never overwritten.
- Every exit path releases held buttons, including a panic on the engine thread and a release that fails once. The emergency stop never depends on the UI thread.
- Diagnostics shorten profile folders to `%APPDATA%` and `%USERPROFILE%`, so pasting them into an issue doesn't reveal the Windows user name.
- CI actions are pinned to commit SHAs; the installer compiler is pinned and hash-checked; dependencies are checked with `cargo deny`.

## Before the next release

1. Test on two monitors with different scaling, and on Windows 10.
2. Run the ClickLab workflow, and if possible `clicklab all` on a physical test machine.
3. Work through the manual checklist in [TESTING.md](TESTING.md#manual-checklist).
4. Review the open Dependabot updates (major versions of `windows`, AccessKit, `sha2` and `miniz_oxide`) with the full test pass.
