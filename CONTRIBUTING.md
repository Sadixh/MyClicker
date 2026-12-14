# Contributing to MyClicker

Thanks for helping. Bug reports, fixes, accessibility improvements and measurements on hardware we don't have (multiple monitors, high DPI, ARM64, Windows 10) are especially welcome.

## What fits

MyClicker's promise is "Everything you need. Nothing you don't." Before starting on a feature, open an issue to talk it through; a small, focused change is much easier to accept than a large one.

Some things are out of scope for good:

- network access of any kind, including update checks, telemetry and crash uploads;
- accounts, ads or anything that collects data;
- features meant to hide automation from other software: anti-cheat bypass, randomised "human-like" input to evade detection, stealth modes, driver-level input;
- anything that needs administrator rights to run.

## Getting started

[docs/BUILDING.md](docs/BUILDING.md) covers the toolchain. Then:

```powershell
cargo run --release
cargo test --workspace
```

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the crates fit together. In short: logic that doesn't need Windows goes in `myclicker-core`, where it can be unit-tested with a virtual clock; Windows code that clicks, waits or listens goes in `myclicker-engine`; the window and everything visible is in `myclicker`.

## Before you open a pull request

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same commands and rejects warnings.

Changes to clicking, timing, shortcuts or input also need a ClickLab run (see [docs/TESTING.md](docs/TESTING.md)). Paste the summary into the pull request. ClickLab moves the real mouse for up to about 20 seconds; Esc stops it.

Changes to the interface need:

- screenshots in the light and dark themes;
- a keyboard-only pass: every control reachable with Tab, focus always visible, Enter and Space working;
- a check with Narrator (Win+Ctrl+Enter) or another screen reader: every control has a sensible name and role, and status changes are announced;
- a look at 150% scaling or above;
- animations between 100 and 180 ms that switch off when Windows animation effects are off.

## Code guidelines

- Every `unsafe` block has a `// SAFETY:` comment saying why it's sound.
- The engine must not depend on the window. Stopping must never wait for the UI thread.
- Every way out of a run must release held buttons. If you add one, add a test.
- Validate in `myclicker-core`. The engine accepts only a validated `ClickPlan`.
- Settings changes must stay readable by older and newer versions where possible; bump the schema version and add a repair rule when not.
- New dependencies need a reason. Each one adds to the binary, the audit surface and the licence list (`deny.toml`).
- Interface text is plain and specific: say what happened and what to do next. No exclamation marks in errors.

## Commits and pull requests

Keep each pull request to one change. Write commit messages that say what changed and why. Update `CHANGELOG.md` under "Unreleased" for anything a user would notice.

## Licence

By contributing you agree that your contribution is released under the project's [MIT License](LICENSE).
