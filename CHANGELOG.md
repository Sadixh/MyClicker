# Changelog

All notable changes to MyClicker are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - not yet released

The first version.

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

### Distribution

- Portable zip and an Inno Setup installer script; SHA-256 checksums; reproducible packaging.
- `cargo xtask dist` refuses to package an executable that imports a networking library.

[Unreleased]: https://github.com/Sadixh/MyClicker/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Sadixh/MyClicker/releases/tag/v0.1.0
