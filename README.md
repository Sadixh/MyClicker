<p align="center">
  <img src="assets/logo.png" alt="" width="88">
</p>

<h1 align="center">MyClicker</h1>

<p align="center">
  A small, precise auto clicker for Windows.<br>
  No ads, accounts or telemetry, and no networking code.
</p>

> **Pre-release.** It has been tested on Windows 11 with one display at 100% scaling; see [what hasn't been tested](docs/RELEASE_READINESS.md#not-verified) before relying on it.

<p align="center">
  <img src="docs/screenshots/main-light.png" alt="MyClicker main window in the light theme, ready to click every 100 ms" width="270">
  <img src="docs/screenshots/running-dark.png" alt="MyClicker in the dark theme while clicking, with the Stop button and click count" width="270">
  <img src="docs/screenshots/settings-dark.png" alt="MyClicker settings in the dark theme: theme, shortcuts, window and data options" width="270">
</p>

MyClicker presses a mouse button for you at a steady interval. You choose how often, which button, how many times and where. It stops the moment you press Esc.

It's a single 1.6 MB executable with no runtime to install. With the window open it uses about 15 MB of private memory (35 MB working set) and no CPU; hidden in the notification area, about 3 MB. [BENCHMARKS.md](docs/BENCHMARKS.md) has every measurement, how it was taken and how many samples it rests on.

**Requirements:** Windows 10 version 1809 or later, or Windows 11, on x64. Only Windows 11 has been tested so far.

## Features

- Left, right or middle button, single or double clicks.
- An interval in milliseconds, seconds, minutes or hours, or a rate in clicks per second. The range runs from 1 ms (1,000 clicks per second) to 24 hours.
- Repeat until stopped, a set number of times (up to one billion), or for a set time (up to 100 hours).
- Click wherever the pointer is, or at a fixed point. Pick the point by clicking anywhere on screen; the arrow keys nudge it by a pixel, or 10 with Shift. Fixed points are stored in physical pixels, so they land in the right place on every monitor whatever its scaling.
- Optional start delay (up to 10 minutes), press duration (up to 10 seconds) and precise timing for sub-millisecond accuracy.
- *Hold to click*: clicks for as long as you hold the shortcut and stops when you let go. Off by default.
- Global shortcuts that work while the window is minimised or hidden: F6 starts and stops, Esc stops at once. Both can be changed. Shortcuts that Windows reserves, that would break typing, or that clash with copy and paste are refused with a reason.
- Profiles you can create, rename, duplicate, delete, reset, import and export. Changes save automatically.
- Light, dark and system themes. MyClicker follows Windows high-contrast mode and turns animations off when Windows animation effects are off.
- Full keyboard control and screen-reader support through UI Automation.
- A notification-area icon that gains a green dot while clicking. Close to the notification area and Start with Windows are both optional and off by default.

## Safety

An auto clicker that misbehaves can do real damage, so MyClicker is careful by default.

- It never starts on its own. Starting with Windows opens it in the notification area and nothing more.
- The emergency stop is always active while clicking and can't be removed, only changed. MyClicker refuses to start if it can't register that key. Stopping happens on a separate thread, so a busy window can't delay it; in testing, a stop request took the engine idle in under 0.6 ms (30 trials), and no click arrived after the emergency key.
- No button is ever left held. Every exit path releases buttons, including a crash on the clicking thread.
- Clicking stops when you lock the PC, switch user, the system goes to sleep, the display layout changes while a fixed point is set, or Windows shuts down.
- It waits until Ctrl, Alt, Shift and Win are released before the first click, so a shortcut can't turn into Ctrl+click.
- Only one run at a time, and only one copy of MyClicker. Opening it again brings the existing window forward.
- The window title, the status panel, the Stop button and the notification icon all change while clicking. None of them relies on colour alone.
- Above 50 button presses per second MyClicker shows a caution, and above 250 a stronger warning.

**What it can't do.** Windows doesn't let a normal program click into windows running as administrator, User Account Control prompts or the lock screen. On the lock screen or a UAC prompt, MyClicker notices and stops. Clicks aimed at an administrator window are dropped by Windows without telling MyClicker, so its counter keeps going while nothing happens there.

## Privacy

MyClicker contains no networking code: it uses no networking libraries, and its import table, which you can check with any PE viewer, has no networking DLLs. It has no accounts, analytics, crash uploads or update checks. (The Import and Export dialogs are the standard Windows file dialogs, which load your installed shell extensions while open; those are outside MyClicker's control.) Settings stay in `%APPDATA%\MyClicker\settings.json`. If MyClicker ever crashes it writes `crash.txt` in the same folder, and that file goes nowhere unless you send it. "Copy diagnostics" in Settings puts a plain-text summary on your clipboard only when you ask for it.

## Download and verify

Download the portable zip or the installer from the Releases page, along with `SHA256SUMS.txt`. Then check the hash in PowerShell:

```powershell
Get-FileHash .\MyClicker-<version>-windows-x64-portable.zip -Algorithm SHA256
```

The result must match the line for that file in `SHA256SUMS.txt`. Builds are reproducible: three separate CI builds of 0.1.0 produced the identical executable. [BUILDING.md](docs/BUILDING.md) explains how to rebuild and compare, and [SECURITY.md](SECURITY.md#verifying-downloads) how to check a build attestation where a release has one.

**Code signing.** Releases are not code-signed. Windows SmartScreen may warn that the publisher is unknown when you first run MyClicker. Check the hash before deciding whether to run it; if you'd rather not run an unsigned file, build it from source. If your antivirus flags MyClicker, please don't disable the antivirus: check the hash, report the false positive to the vendor, and open an issue here so others know.

## Using MyClicker

1. Set the interval, button and repeat mode.
2. Choose a location: the pointer, or a fixed point you pick on screen.
3. Press Start or F6. Press F6 again to stop, or Esc to stop from anywhere.

**Portable mode.** Put an empty file named `myclicker.portable` next to `MyClicker.exe` and settings are kept in that folder instead of your user profile.

**Command line.**

| Option | Effect |
|---|---|
| `--tray` | Start hidden in the notification area (used by Start with Windows). |
| `--settings-dir <folder>` | Read and write settings in another folder. |
| `--hardware` | Draw with the GPU instead of the default software renderer. See [ARCHITECTURE.md](docs/ARCHITECTURE.md#rendering) for why software is the default. |

## Performance

The release executable, measured on an Intel Core i5-9300H with Windows 11 and one 1080p display at 100%, except the rows marked VM, which come from a GitHub-hosted runner (2 virtual CPUs) because they send real input. Details and caveats: [BENCHMARKS.md](docs/BENCHMARKS.md).

| | Target | Measured |
|---|---|---|
| Executable size | under 10 MB | 1.55 MB |
| Startup to first frame, 30 launches | under 500 ms | median 80 ms, max 155 ms |
| Idle, window open, 10 launches | under 15 MB private | 14.7 MB private (median), 35.2 MB working set |
| Idle, hidden in the notification area | | 3.1 MB private, 18.6 MB working set |
| Idle CPU | about 0 | 0.000% in every launch |
| Clicking at 100 per second (VM) | under 30 MB private | 13.6 MB private, 4.2% of one core |
| Stop request to engine idle, 30 trials (VM) | under 20 ms | median 0.26 ms, max 0.59 ms |
| Interval accuracy at 100 per second, 499 gaps (VM) | | median deviation 0.18 ms (0.02 ms with precise timing), max 1.0 ms |

## Building

You need Rust (the version is pinned in `rust-toolchain.toml`). On Windows:

```powershell
cargo build --release
cargo test --workspace
cargo xtask dist --target x86_64-pc-windows-msvc
```

`cargo xtask dist` builds the release executable, embeds the icon, manifest and version information, checks its security settings, and writes the executable, portable zip and checksums to `dist\`. Release packages need the MSVC toolchain. [BUILDING.md](docs/BUILDING.md) covers toolchains, the installer and reproducible builds.

## Documentation

- [User guide](docs/USER_GUIDE.md): every setting, keyboard shortcuts, troubleshooting and going back to an older version.
- [Architecture](docs/ARCHITECTURE.md): why Rust and Win32, how the engine, shortcuts and UI fit together.
- [Building](docs/BUILDING.md): toolchains, packaging, the installer and reproducibility.
- [Benchmarks](docs/BENCHMARKS.md): every measurement, its method and its caveats.
- [Testing](docs/TESTING.md): automated suites, the ClickLab harness and the manual checklist.
- [Windows APIs and permissions](docs/WINDOWS_APIS.md): every API, file and registry value MyClicker touches.
- [Release readiness](docs/RELEASE_READINESS.md): what's verified in 0.1.0, what isn't, and known limitations.
- [Review of 0.2.0](docs/REVIEW_0.2.0.md): what changed, what's still untested, scores and verdict.
- [Supervised beta test](docs/BETA_TEST.md): tasks, a manual checklist and a [feedback form](docs/BETA_FEEDBACK.md).

## Responsible use

MyClicker sends ordinary, clearly tagged mouse input through the documented `SendInput` API. It doesn't hide from other software, bypass anti-cheat systems or evade security tools, and it never will. Many games and online services forbid automation; check their rules before you use it there.

## Contributing and security

Contributions are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md). To report a security issue, follow [SECURITY.md](SECURITY.md) rather than opening a public issue.

## Licence

MyClicker is released under the [MIT License](LICENSE).
