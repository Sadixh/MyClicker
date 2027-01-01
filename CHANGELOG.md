# Changelog

All notable changes to MyClicker are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [0.2.0] - not yet released

### Added

- *Hold to click*: clicks while the start/stop key is held and stops on release. Off by default, and only for a function key on its own.
- Icon buttons show their name when the pointer or keyboard focus rests on them.
- *Reset settings* in Settings, with a confirmation. Profiles are kept.
- A short Help section in Settings, and a [user guide](docs/USER_GUIDE.md).
- CI installs, upgrades from 0.1.0, starts and uninstalls every package it builds.
- A plan and forms for [supervised beta tests](docs/BETA_TEST.md).
- `clicklab active`, which repeats only the clicking measurement so two builds can be compared.

## [0.1.0] - 2026-12-15

The first version, published as a pre-release. Tested on Windows 11 only.

### Clicking

- Left, right or middle button; single or double clicks.
- Interval in milliseconds, seconds, minutes or hours, or a rate in clicks per second (1 ms to 24 hours).
- Repeat until stopped, a set number of times, or for a set time.
- Click at the pointer or at a fixed point, picked on screen with mouse or keyboard. Correct across monitors with different scaling.
- Optional start delay, press duration and precise (sub-millisecond) timing.
- Clicking waits for modifier keys to be released, so a shortcut can't turn into Ctrl+click.

### Safety

- Emergency stop (Esc by default), handled on its own thread and registered only while clicking.
- Start/stop shortcut (F6 by default), with checks for reserved, conflicting and typing keys.
- Buttons are released on every exit path, including a crash.
- Clicking stops on lock, user switch, sleep, display changes with a fixed point, and shutdown.
- Cautions above 50 and warnings above 250 button presses per second.

### App

- Profiles: create, rename, duplicate, delete, reset, import and export.
- Light, dark and system themes; high-contrast support; respects the Windows animation setting.
- Keyboard navigation and screen-reader support through UI Automation.
- Notification-area icon, close to the notification area, and Start with Windows (all optional, off by default).
- Portable mode with a `myclicker.portable` marker file.
- "Copy diagnostics" for bug reports, with profile folders shortened to `%APPDATA%`.

- Settings that can't be read, or can't be set aside safely, are never overwritten; MyClicker says so and doesn't save for that session.

### Distribution

- x64 only, built with MSVC: ASLR, DEP, Control Flow Guard, static C runtime, and imported DLLs loaded from System32 only. `cargo xtask dist` checks these in the built file and refuses to package an executable that lacks one or imports a networking library.
- Portable zip, per-user installer (no administrator prompt; Windows 10 1809 or later), SHA-256 checksums, third-party licence notices. Reproducible: separate CI builds give the identical executable.
- Not code-signed.

[Unreleased]: https://github.com/Sadixh/MyClicker/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Sadixh/MyClicker/releases/tag/v0.1.0
