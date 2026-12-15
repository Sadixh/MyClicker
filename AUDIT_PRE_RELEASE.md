# MyClicker 0.1.0: pre-release audit

Independent audit of the repository as found on 14 December 2026, before any remediation in this pass. Status of each finding after remediation is tracked in [FINAL_RELEASE_REPORT.md](FINAL_RELEASE_REPORT.md).

Severity: **P0** critical, **P1** high, **P2** medium, **P3** low. "Confirmed" means shown by code reading plus a reproduction or test; "code-confirmed" means the defect follows directly from the code but was not reproduced at runtime; "suspected" means a risk that could not be confirmed either way.

## Baseline

| Check | Result |
|---|---|
| Repository | Not a git repository. No history, no remote. `dist/` holds GNU development artifacts from 13 and 14 December. |
| Toolchain | Rust 1.100.1 as pinned in `rust-toolchain.toml`, `x86_64-pc-windows-gnu` host with `rust-lld`. No MSVC toolchain or Windows SDK on the machine, and the system drive has about 0.3 GB free, so the production MSVC target cannot be built locally. |
| `cargo fmt --all -- --check` | Clean. |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Clean. |
| `cargo test --workspace --locked` | 122 passed, 2 ignored (keystroke injection), 0 failed. Counts match the documentation: core 59, engine 4 + 13 + 4, app 36, xtask 6. |
| Dependencies | 42 crates, all from crates.io (`Cargo.lock`). `cargo deny` has never been run. |
| CI | Workflows exist but have never run (no repository). |

## Summary

No P0 defects were found. Three P1 findings block release: the production MSVC build has never been produced or tested (and the only artifacts that exist are GNU builds without the DLL-loading protection), the tray menu can start clicking when the user asked it to stop, and the performance and security documentation describes measurements and guarantees that don't match what was actually measured. The remaining findings are P2 and P3 and are fixable without architectural change.

The architecture is sound and appropriately small: a pure, well-tested core; an engine whose stop path never touches the UI thread; a UI that renders only on demand. Unsafe code is confined to FFI and every block carries a safety comment.

## Findings

### P1

#### A1. The production build has never existed; the existing artifacts lack DLL-planting protection

- **Component:** release engineering, security. `.cargo/config.toml:13-14`, `crates/myclicker/src/main.rs:124-129`, `dist/`.
- **Evidence:** every measurement, the screenshots and the files in `dist/` come from `x86_64-pc-windows-gnu` builds. The MSVC flags (`+crt-static`, `-C control-flow-guard`, `/Brepro`, `/DEPENDENTLOADFLAG:0x800`) have never been passed to a linker. `docs/RELEASE_READINESS.md` says so itself. In a GNU build, statically imported DLLs that aren't on the KnownDLLs list are searched for in the executable's folder before System32. `SetDefaultDllDirectories` in `main` runs only after the loader has resolved static imports.
- **Reproduction (confirmed):** a GNU release build has no load-configuration directory at all, so no Control Flow Guard and no `DependentLoadFlags`; it statically imports seven DLLs that aren't KnownDLLs (`bcryptprimitives`, `d2d1`, `dwrite`, `dwmapi`, `winmm`, `wtsapi32`, `uiautomationcore`). A renamed copy of the harmless `System32\version.dll` was placed next to the executable as `wtsapi32.dll` and the program started with critical-error dialogs suppressed: it exited with `0xC0000139` (entry point not found) before running any of its own code, for both a fresh build and `dist/MyClicker-0.1.0-windows-x64.exe`. The loader used the planted file.
- **Root cause:** no MSVC toolchain on the development machine, and no CI run yet.
- **Impact:** a GNU executable run from a folder another party can write to (for example Downloads) can load a planted DLL. Nothing about the MSVC binary's size, memory, security flags or behaviour is known.
- **Remediation:** build the release only with the MSVC target in CI, inspect the PE (CFG, DependentLoadFlags, ASLR, DEP, manifest, imports), run a planted-DLL test against both builds, and re-measure on the MSVC artifact. Never publish the GNU artifacts.
- **Blocks release:** yes.

#### A2. "Stop clicking" in the notification-area menu can start clicking

- **Component:** app, tray. `crates/myclicker/src/app.rs:1695-1701`.
- **Evidence (code-confirmed):** the menu label is chosen from the engine state when the menu opens, but the command re-reads the state when chosen: `if app.engine.is_active() { stop } else { start }`. If a counted or timed run ends while the menu is open, choosing "Stop clicking" starts a new run.
- **Impact:** clicking starts against the user's explicit intent. The emergency stop still works.
- **Remediation:** carry the action shown in the menu (stop or start) into the command and only perform that action; "Stop" on an idle engine does nothing.
- **Blocks release:** yes (unintended automation).

#### A3. Published performance and security claims don't match the evidence

- **Component:** documentation. `README.md:9,24,84-95`, `SECURITY.md:52-59`, `docs/BENCHMARKS.md`, `docs/RELEASE_READINESS.md`.
- **Evidence:**
  - Performance tables present GNU development-build numbers as the product's numbers.
  - "Emergency key to clicking stopped (p99 of 20) 2.1 ms": a 99th percentile of 20 samples is the maximum, and those samples came from a **debug** build of the integration test, not the app. The app-level measurement is a single observation.
  - The 13.8 MB idle figure is shown without the 37 MB working set next to it.
  - "It never connects to the internet" and "makes no network connections" are absolute. The executable imports no networking DLLs, but the Import and Export dialogs are the Windows common file dialogs, which load the user's shell extensions (cloud-storage providers, for example) into the process. Import tables can't prove the absence of network activity.
  - `SECURITY.md` says releases carry a build-provenance attestation. None has been generated; attestations aren't available for private repositories on a free plan, which is how the staging repository starts.
  - "Windows 10 and 11": Windows 10 has never been tested.
- **Impact:** users and reviewers are told things that weren't measured.
- **Remediation:** re-measure on the MSVC release, report medians with sample sizes and maxima, show private and working-set memory together, scope the privacy claim to what MyClicker's own code does, claim only tested Windows versions, and describe attestations only once one exists.
- **Blocks release:** yes.

### P2

#### A4. Unreadable settings can be overwritten, with a message claiming a backup

- **Component:** core store, app. `crates/myclicker-core/src/store.rs:388-408`, `crates/myclicker/src/app.rs:300-306`.
- **Evidence (code-confirmed):** `load` treats every failure of `read_limited` the same way, including I/O errors such as a sharing violation (antivirus or a backup tool holding the file), access denied, or a directory with that name. It tries to rename the file aside; if the rename also fails, `backup` is `None`, defaults are used, and the next save (moving the window is enough) replaces `settings.json` with defaults. The app shows "A backup was kept" in both cases. The same happens if copying a newer-format file aside fails.
- **Impact:** silent loss of the user's profiles under uncommon but real conditions, and a false reassurance.
- **Remediation:** only set a file aside when its *content* is invalid; on an I/O error, or when it can't be set aside, keep using defaults but don't save over the file for the rest of the session, and say so. Name the backup only when one exists. Add tests.
- **Blocks release:** no, but fixed in this pass.

#### A5. A failed release during a long press isn't retried

- **Component:** core runner. `crates/myclicker-core/src/runner.rs:223-238`.
- **Evidence (code-confirmed):** `held` is cleared *before* the release is sent. If that `SendInput` fails (for example while the desktop switches to a secure desktop) and the run then ends, `release_held` has nothing to retry. The engine's final `release_all` also skips it, because `HELD` is only cleared after a *successful* release, so it would retry; but a recording or other sink has no such backstop.
- **Impact:** with the real sink the process-wide mask still retries at the end of the run; the scheduler-level guarantee "every exit path releases" is weaker than documented.
- **Remediation:** clear `held` only after a successful release, so `release_held` retries. Add a test.
- **Blocks release:** no.

#### A6. "Clicks blocked" message names the wrong cause

- **Component:** app state. `crates/myclicker/src/state.rs:131-134`; `README.md`, `SECURITY.md`.
- **Evidence:** `SendInput` reports failure when input goes to a secure desktop (UAC prompt, lock screen). When the foreground window belongs to an elevated process, UIPI discards the input but `SendInput` still reports success, so MyClicker can't detect it. The message blames elevated windows.
- **Impact:** misleading diagnosis; also, documentation implies MyClicker detects every blocked click.
- **Remediation:** correct the message; document that a successful `SendInput` means Windows accepted the input, not that the target received it.
- **Blocks release:** no.

#### A7. Supported Windows versions are wider than what is tested or loadable

- **Component:** installer, docs. `installer/myclicker.iss:44`, `README.md:8`.
- **Evidence:** the executable statically imports APIs that exist only from Windows 10 1607 (`GetDpiForWindow`, `AdjustWindowRectExForDpi`, `GetSystemMetricsForDpi`), and the high-resolution timer needs 1803. The installer allows any Windows 10 (`MinVersion=10.0`). Only Windows 11 build 26300 has been used.
- **Remediation:** raise `MinVersion` to 10.0.17763 (1809, the oldest Windows 10 still in long-term servicing), state that only Windows 11 has been tested, and list Windows 10 as expected but untested.
- **Blocks release:** no, if documented.

#### A8. The all-users installer path is untested and affects other accounts

- **Component:** installer. `installer/myclicker.iss:35-36, 77-98`.
- **Evidence:** the wizard offers an all-users install. In that mode `{userappdata}` and `HKCU` refer to the account that elevated, not to each user: other users' Start with Windows entries survive uninstall (pointing at a removed file), and the "delete settings" prompt targets the elevating account's folder. Never run.
- **Remediation:** offer per-user installation only in 0.1.0.
- **Blocks release:** yes, unless removed (an untested privileged path).

#### A9. ClickLab can act on a user's running MyClicker

- **Component:** clicklab. `crates/clicklab/src/app_bench.rs:110-113, 129-143`.
- **Evidence:** the app scenarios find "the" MyClicker window by class name and post `WM_CLOSE` and simulated lock and power messages to it. If the user already has MyClicker open, the launched copy exits at once (single instance) and the harness measures and closes the user's copy instead.
- **Remediation:** refuse to run app scenarios while any MyClicker window exists; add a non-injecting `clicklab idle` mode for startup and memory so they can be measured without taking over the mouse.
- **Blocks release:** no (harness only), fixed in this pass.

#### A10. CI and release workflows: supply chain and private-repository gaps

- **Component:** `.github/workflows/*.yml`.
- **Evidence:** third-party actions are referenced by mutable tags (`@v5`, `@v4`, `@v2`); the release job installs Inno Setup from Chocolatey without a version pin; provenance attestation fails on a private repository without GitHub Enterprise, which would stop the draft release; ARM64 is built in the release matrix although it has never run; the release notes are a placeholder. The shortcut tests register global hotkeys, which may not work on a hosted runner (unverified).
- **Remediation:** pin actions to commit SHAs (Dependabot keeps them current), pin and verify Inno Setup, make attestation conditional on a public repository, drop ARM64 from 0.1.0, take release notes from a file in the repository.
- **Blocks release:** yes until CI has actually run green.

#### A11. Documentation and benchmark statistics

- **Component:** `docs/BENCHMARKS.md`, `docs/TESTING.md`.
- **Evidence:** besides A3: "p99" from 30 stop samples; the long run is a recording-sink run of the engine inside ClickLab, not of `MyClicker.exe`; hardware-renderer comparison is one run.
- **Remediation:** report sample sizes with every percentile, label recording-sink runs as such, and re-run what can be run.
- **Blocks release:** covered by A3.

### P3

| ID | Component | Location | Finding (code-confirmed unless noted) | Remediation |
|---|---|---|---|---|
| A12 | engine | `engine.rs:487-492` | The sink factory, DPI and virtual-screen calls run outside `catch_unwind`; a panic there would leave the phase non-idle forever (engine wedged, emergency key registered). Practically unreachable today. | A drop guard that always signals completion and reports Idle. |
| A13 | engine | `engine.rs:491` | The virtual-desktop bounds are read once per run; a fixed-point run relies on the UI thread's `WM_DISPLAYCHANGE` to stop when displays change. | Engine-side check before each fixed-point click: if the bounds changed, stop with "displays changed" instead of clicking. |
| A14 | engine hotkeys | `hotkeys.rs:234-241` | After a timed-out request, or a failed `PostThreadMessageW`, a late reply is read as the answer to the next request. | Tag requests with a sequence number and discard stale replies. |
| A15 | app | `main.rs:99` | The crash hook writes `crash.txt` to the default settings folder even when `--settings-dir` is given, so a crashing test run could write into the real `%APPDATA%\MyClicker`. | Record the settings folder actually in use and write there. |
| A16 | app | `platform.rs:225-247` | Clipboard read scans up to 4,096 UTF-16 units without checking the block's size (out-of-bounds read if another process places unterminated text); `clipboard_set` leaks the block if `SetClipboardData` fails. | Bound the scan by `GlobalSize`; free on failure. |
| A17 | app | `gfx.rs:450` | After `D2DERR_RECREATE_TARGET` nothing requests a repaint, so the window can stay blank until the next input. | Report the loss and invalidate. |
| A18 | app | `app.rs:1528-1545` (suspected) | Messages that arrive while the app state is borrowed are passed to `DefWindowProc`; for lifecycle messages that would lose a stop. No re-entrant path for them was found. | Keep the deferral discipline; no change. |
| A19 | xtask | `main.rs:238-258` | `sums` hashes every `MyClicker-*` file in `dist/`, including stale ones from earlier versions. | Document; CI starts from a clean `dist/`. |
| A20 | docs | `README.md`, `SECURITY.md` | Release-verification instructions suggest stripping a future signature to compare hashes (`signtool remove`), which isn't guaranteed to restore the unsigned bytes. | Remove the claim. |
| A21 | app | `main.rs:144` | `--startup-probe` (a benchmarking option) bypasses the single-instance check; not listed in the usage text. | Document as a benchmarking option. |

## Verified as sound

- **Scheduler:** absolute deadlines, skip-not-burst after stalls, exact counts, duration semantics, stop before the first click, cancellation during countdown and modifier wait, failure counting. 13 unit tests with a virtual clock.
- **Stop path:** a stop sets an atomic flag and a manual-reset event that every wait includes; `send` refuses new presses once stopped; the shortcut thread stops the engine itself before telling the UI.
- **Input tagging and coordinates:** `dwExtraInfo = "MYCL"`; normalisation to 0..65535 round-trips every pixel for four virtual-desktop layouts including negative origins (unit test). The app ignores its own injected mouse messages, so clicking at the pointer can't press MyClicker's buttons.
- **Overlapping runs:** refused (`StartError::AlreadyActive`); the emergency key must register before a run starts.
- **Untrusted files:** 1 MB limit, typed parsing, range checks; imports are all-or-nothing and can't change shortcuts.
- **Hotkeys:** `RegisterHotKey` only, no hooks; reserved, typing and common shortcuts refused with reasons.
- **Privacy:** no telemetry, update checks or networking crates; registry access limited to the `Run` value and read-only theme and version values.
- **Unsafe code:** every block has a `// SAFETY:` comment; `myclicker-core` forbids `unsafe`.

## Not yet verifiable

Needs the MSVC artifact from CI, an interactive test desktop or hardware that isn't available here: MSVC binary properties and behaviour, the planted-DLL test on MSVC, multiple monitors and DPI scaling other than 100%, real sleep, lock and user switch, Windows 10, Narrator, the installer's interactive dialogs, all-users installation.

## Remediation status

Status after this pass. Evidence for each is in [FINAL_RELEASE_REPORT.md](FINAL_RELEASE_REPORT.md).

| ID | Severity | Status | What changed |
|---|---|---|---|
| A1 | P1 | Fixed | Releases come only from the MSVC build in CI. `cargo xtask dist` refuses a release executable without ASLR (high entropy), DEP, CFG, `DependentLoadFlags = 0x800` or a static CRT; GNU packages must be requested with `--dev` and are named `-dev`. The release executable ignored planted DLLs in the same test the GNU build failed. Measurements redone on the release build. |
| A2 | P1 | Fixed | The menu carries separate Start and Stop commands; `tray::action_for` only performs the action that was shown. Unit test. |
| A3 | P1 | Fixed | README, SECURITY, BENCHMARKS, WINDOWS_APIS, RELEASE_READINESS and the About text rewritten from the release measurements; sample sizes stated; privacy claim scoped to "no networking code"; attestation described as conditional; Windows 11 named as the only tested version. |
| A4 | P2 | Fixed | New `LoadOutcome::Protected`: I/O errors and failed set-aside or copy leave the file untouched and disable saving for the session, with an accurate message; the backup name is shown only when it exists. Three tests (folder in place of the file, locked file, newer file whose copy fails). |
| A5 | P2 | Fixed | `held` is cleared only after a successful release. Test. |
| A6 | P2 | Fixed | Message now names secure screens; docs explain the silent UIPI drop. |
| A7 | P2 | Fixed | Installer `MinVersion=10.0.17763`; docs say Windows 11 is the only tested version. |
| A8 | P2 | Fixed | All-users mode removed from the installer. |
| A9 | P2 | Fixed | ClickLab refuses to start MyClicker while any MyClicker window exists and only messages windows of its own child process; new `measure` mode sends no input. Real-input scenarios moved to a hosted-runner workflow. |
| A10 | P2 | Fixed | Actions pinned to commit SHAs (latest releases), Inno Setup 6.7.4 pinned by SHA-256, attestation only when the repository is public, ARM64 dropped, release notes from `docs/releases/<tag>.md`, pre-release flag for 0.x tags. Shortcut tests confirmed working on hosted runners. |
| A11 | P2 | Fixed | Covered by A3. |
| A12 | P3 | Fixed | Engine setup runs under `catch_unwind`; the final release is guarded too, so the thread always reports and goes idle. |
| A13 | P3 | Fixed | Before each fixed-point press the engine compares the virtual-desktop bounds with those at the start and stops with "displays changed" if they differ. |
| A14 | P3 | Fixed | Requests and replies carry a sequence number; stale replies are discarded. |
| A15 | P3 | Fixed | The crash note goes to the settings folder in use, resolved once at startup. |
| A16 | P3 | Fixed | Clipboard reads are bounded by `GlobalSize`; the block is freed if the clipboard doesn't take it. |
| A17 | P3 | Fixed | Device loss triggers a repaint, bounded by the existing repaint limit. |
| A18 | P3 | No change | No lifecycle message was found that can arrive while the state is borrowed. |
| A19 | P3 | Documented | BUILDING.md says to start from an empty `dist\`; CI always does. |
| A20 | P3 | Fixed | The `signtool remove` advice was removed. |
| A21 | P3 | Documented | `--startup-probe` is described as a benchmarking option in TESTING.md and ClickLab. |

New during remediation: third-party licence notices (`THIRD_PARTY_NOTICES.txt`, generated and checked in CI, shipped in the zip and installer).
