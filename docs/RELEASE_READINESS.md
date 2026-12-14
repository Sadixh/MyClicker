# Release readiness: MyClicker 0.1.0

Assessed 13 December 2026, against the original brief.

## Verdict

**Ready for a 0.1.0 pre-release (marked as such on GitHub) once the first CI run is green. Not yet ready to call stable.**

The engine, safety behaviour, interface and packaging work and meet every measured target, with margin. What holds back a stable label is what couldn't be tested on the development machine: more than one monitor, scaling other than 100%, the MSVC build that releases will use, the all-users install, and real sleep and lock. None of these is known to be broken; they simply haven't been seen working.

## Deliverables

| Deliverable | Status |
|---|---|
| Source: core, engine, app, test harness, build tool | Done. 5 crates, Rust 2024. |
| Working executable | Done: `dist\MyClicker-0.1.0-windows-x64.exe`, 1.34 MB, GNU build. |
| Portable build | Done: `dist\MyClicker-0.1.0-windows-x64-portable.zip`, with `SHA256SUMS.txt`. |
| Installer | `dist\MyClicker-0.1.0-windows-x64-setup.exe`, 2.6 MB, built with Inno Setup 6.7.4 and tested per user (install, upgrade while running, uninstall). |
| Automated tests | 122 passing, 2 ignored by design (keystroke injection; pass when run). |
| Benchmarks | Measured, with method and caveats: [BENCHMARKS.md](BENCHMARKS.md). |
| Documentation | README, LICENSE, CONTRIBUTING, SECURITY, CHANGELOG; architecture, building, benchmarks, testing, Windows APIs, this report. |
| Repository infrastructure | CI, release and audit workflows; Dependabot; issue and PR templates; `deny.toml`. **Not yet run** (no repository yet). |
| Screenshots | Real captures from the release build in `docs\screenshots`. |

## Targets

| Target | Measured | |
|---|---|---|
| Idle RAM < 15 MB | 13.8 MB private (window open); 3.0 MB hidden | Met, narrowly with the window open |
| Active RAM < 30 MB | 14.5 MB private at 100 clicks/s | Met |
| Idle CPU ≈ 0 | 0 ms of CPU time over 10 s | Met |
| Startup < 500 ms | 93 ms median to first frame | Met |
| Executable < 10 MB | 1.34 MB | Met |
| No network | No networking imports; packaging enforces it | Met |
| Stop latency < 20 ms | p99 2.1 ms (emergency key); 0.65 ms (`stop()` to idle) | Met |
| No busy-waiting by default | Default mode sleeps on a high-resolution timer; spinning only with "Precise timing" | Met |
| No idle rendering | Frames only on input, state change or animation | Met |

Working set (which includes shared system DLLs) is 37 MB with the window open. If a reviewer measures RAM by working set in Task Manager's default view, they'll see that number, not 13.8 MB. The benchmark report explains the difference.

## Verified

- **Clicking accuracy:** exact pixel placement, every button and click type, timing at 100 and 1,000 clicks per second in both modes, real `SendInput` into a test window (ClickLab).
- **Stopping:** stop latency over 30 random stops, no clicks after `stop()` returns, emergency key with real keystrokes, 200 start/stop cycles, no button left held in any run.
- **Interruptions:** lock, user switch, suspend, display change and shutdown messages all stop clicking within 1 ms. Re-checked on the final executable.
- **Long run:** 10 minutes, 60,008 clicks, 0.61 ms drift, flat memory (engine with a recording sink).
- **Interface:** both themes, the settings page, the profiles menu, the point picker (Enter picks the pointer's exact position, Esc cancels), close to the notification area, single instance, `--tray`, Start with Windows (registry value written and removed).
- **Accessibility:** UI Automation tree with every control named, live status announcements, keyboard-only start, Tab order, contrast of 4.5:1 or more for text in both themes.
- **Settings:** atomic writes, recovery from damaged and newer files, strict imports (unit tests); the import dialog opens with the hardened DLL search path.
- **Packaging:** icon, manifest and version embedded; PE checksum valid; two independent builds byte-identical; ASLR and DEP on; no networking imports.
- **Code quality:** `cargo fmt` clean; `cargo clippy -D warnings` clean on all targets.

## Not verified

| Area | Why | Risk |
|---|---|---|
| Multiple monitors; scaling above 100%; mixed scaling | Only one 1080p display at 100% was available. Coordinate maths is unit-tested. | Medium: the most likely place for a real bug. |
| MSVC build (what CI and releases produce) | No Visual Studio on the development machine. All measurements are from the GNU build. | Medium: new linker flags (`+crt-static`, CFG, `/Brepro`, `/DEPENDENTLOADFLAG`). Size and memory need re-checking on the first CI build. |
| Installer, all-users mode | Only the per-user install was tested. | Low to medium: needs an administrator prompt, which a script can't answer. |
| CI and release workflows | No repository yet. | Low to medium: the shortcut tests need an interactive desktop, which GitHub's Windows runners may not provide; if they fail there, run them in a separate job or mark them as needing a desktop. |
| Real sleep, lock and user switch | Only the Windows messages were simulated. | Low: the handlers are simple and were exercised directly. |
| Notification-area menu commands | Not exercised by the automated or scripted checks. | Low. |
| Windows 10 | Only Windows 11 was available. The pre-1803 timer fallback has never run. | Low to medium. |
| ARM64 | Never built. | Marked experimental in the release workflow. |
| Hardware renderer | Works, but uses about 40 MB more memory on the test GPU; quality on other GPUs unknown. | Low: opt-in only. |
| Cross-machine reproducibility | Only verified on one machine. | Low. |
| Dependency audit | `cargo deny` hasn't run yet (it runs in CI). All shipped crates are mainstream and MIT or Apache-2.0. | Low. |

## Known limitations

- **No clicking into elevated windows.** Windows blocks input from a normal process into apps running as administrator, UAC prompts and the lock screen. This is deliberate and documented.
- **Not code-signed.** SmartScreen will warn on first run. Checksums and a build-provenance attestation are provided instead.
- **Text fields have no undo and no IME composition window.** They take only numbers and profile names, so this mainly affects profile names typed through an IME.
- **English only.** Interface text isn't localised yet.
- **One click pattern at a time.** No recorded sequences or multiple points; deliberately out of scope for 0.1.0.
- **Efficient timing has up to about 1 ms of jitter.** Precise timing reduces it to tens of microseconds at a CPU cost. At 1,000 clicks per second in efficient mode a few deadlines can be skipped after stalls (5 in 2,000 in testing); the requested count is still delivered.
- **Fixed points are absolute.** If you rearrange displays, MyClicker stops rather than guessing where the point should go.

## Security and reliability summary

- Runs as the user (`asInvoker`), no network, no hooks, no process access, no admin rights. Full list: [WINDOWS_APIS.md](WINDOWS_APIS.md).
- Untrusted inputs (settings and imported files) are size-limited, parsed strictly and range-checked; imports are all-or-nothing.
- DLL planting from the download folder is blocked at runtime, and for static imports in MSVC builds.
- Diagnostics shorten profile folders to `%APPDATA%` and `%USERPROFILE%`, so pasting them into an issue doesn't reveal the Windows user name.
- Every exit path releases held buttons, including a panic on the engine thread. The emergency stop never depends on the UI thread.
- Settings writes are atomic; damaged files are kept aside, never deleted.

## Fixed during QA

Problems found while testing this release, all fixed:

- Hardware rendering cost about 40 MB of memory and broke the idle target; software rendering is now the default.
- Dark-theme hover colour had too little contrast with white text (3.9:1, now 5.3:1).
- Screen readers heard nothing when status changed (the live region didn't update its name), and headings and the status bar had no accessible name.
- Tab order put Settings before the profile button; the profile button ignored the screen reader's expand command; some groups were announced twice.
- The hold-versus-interval check didn't show its error on the right field.
- Diagnostics included the full settings path, which contains the Windows user name.
- DLLs could be loaded from the executable's folder.
- Release builds weren't byte-identical (link timestamp); packaging now fixes timestamps and line endings.
- ClickLab had three measurement bugs: skipped deadlines counted as failures and left out of drift, and its own growing sample list reported as memory growth.
- Shortcut integration tests collided when run in parallel.
- A silent upgrade failed while MyClicker was running, and MyClicker ignored Restart Manager's request to close. It now quits on that request, and the installer closes it instead of aborting.

## Before tagging v0.1.0

1. Push to a GitHub repository and turn on private vulnerability reporting (Settings, Security).
2. Replace `OWNER` in the links at the end of `CHANGELOG.md`.
3. Get CI green: fmt, clippy, tests, packaging and the Linux core job. If the shortcut tests can't register keys on the runner, move them to a job that has an interactive desktop rather than deleting them.
4. Download the CI artifact (MSVC build) and check: size, idle and active memory (`clicklab app`), and that it starts on a clean Windows 11 machine or VM without the Visual C++ runtime.
5. Tag a release candidate, let the release workflow build the draft, and repeat the installer checks on its output, including an all-users install.
6. Work through the manual checklist in [TESTING.md](TESTING.md#manual-checklist), especially multiple monitors and 150% scaling.
7. Fill in the release notes from `CHANGELOG.md`, state that builds are unsigned and ARM64 is experimental, and publish as a pre-release.
