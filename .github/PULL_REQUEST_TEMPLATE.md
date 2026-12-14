## What and why

<!-- What does this change, and what problem does it solve? Link the issue if there is one. -->

## How it was tested

<!-- Commands you ran, and anything you checked by hand. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`

## If this changes the interface

- [ ] Screenshots in the light and dark themes
- [ ] Works with the keyboard alone (Tab order, focus ring, Enter and Space)
- [ ] Checked with Narrator or another screen reader: names, roles and announcements
- [ ] Checked at 150% scaling or above
- [ ] Animations stay within 100 to 180 ms and switch off when Windows animation effects are off

## If this touches clicking, timing, shortcuts or input

- [ ] Ran the relevant ClickLab scenarios (`clicklab engine`, `app` or `interrupt`) and pasted the summary
- [ ] No button can be left held on any exit path
- [ ] The emergency stop still works while the window is busy or hidden

## Principles

- [ ] No network access, telemetry or new data collection
- [ ] No new dependency, or the reason for it is explained above
