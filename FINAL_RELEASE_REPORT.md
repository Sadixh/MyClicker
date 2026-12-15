# MyClicker 0.1.0: final release report

15 December 2026. Covers the audit, remediation, verification and publication of MyClicker 0.1.0 as a public **pre-release**. The audit itself is in [AUDIT_PRE_RELEASE.md](AUDIT_PRE_RELEASE.md); the readiness summary for users is in [docs/RELEASE_READINESS.md](docs/RELEASE_READINESS.md).

## Outcome

MyClicker 0.1.0 is published as a public **pre-release**:

- Repository: https://github.com/Sadixh/MyClicker (public since 15 December 2026)
- Release: https://github.com/Sadixh/MyClicker/releases/tag/v0.1.0

Every mandatory gate passed (see the matrix). Several areas remain untested and are listed openly in the release notes and in [RELEASE_READINESS.md](docs/RELEASE_READINESS.md#not-verified); they are why this is a pre-release and not a stable release.

## Release artifact

| | |
|---|---|
| Executable | `MyClicker-0.1.0-windows-x64.exe`, 1,622,016 bytes, SHA-256 `7f3962aa62e0bd3c8edad49f806d5a2cf854f8fae452e8f432d1c98e219b8843` |
| Built by | GitHub Actions, `windows-latest`, Rust 1.100.1, target `x86_64-pc-windows-msvc` |
| Source | Tag `v0.1.0`, commit `6374ff95e9945c7c7dfb26e519c5c7c92cb57a5a` |
| Other assets | portable zip, per-user installer (Inno Setup 6.7.4), `SHA256SUMS.txt` |

## What changed in this pass

Twenty-one findings (three P1, eight P2, ten P3, no P0). All P1 and P2 findings are fixed; P3 findings are fixed or documented. The table with each fix is in [AUDIT_PRE_RELEASE.md](AUDIT_PRE_RELEASE.md#remediation-status). In short:

- **Release integrity:** releases are MSVC builds from CI only; packaging verifies ASLR, DEP, CFG, `DependentLoadFlags` and the static CRT in the file itself and refuses anything less. Third-party licence notices are generated, checked in CI and shipped.
- **Behaviour:** the tray menu can no longer start clicking when it said "Stop"; unreadable or locked settings are never overwritten; a failed release during a long press is retried; the engine thread always reaches idle even after a panic in setup; fixed-point clicks stop if displays change before the UI notices; shortcut replies can't be mismatched; clipboard reads are bounded; the crash note honours `--settings-dir`; device loss repaints.
- **Distribution:** per-user installer only, Windows 10 1809 minimum; CI actions pinned to commit SHAs; Inno Setup pinned and hash-checked; attestation only when the repository is public; ARM64 dropped.
- **Test tooling:** ClickLab never touches a user's own MyClicker, has a non-injecting `measure` mode, and real-input tests run on a disposable hosted runner via a manual workflow.
- **Documentation:** every performance figure re-measured on the release build with sample sizes; claims about networking, attestation, Windows versions and stop latency corrected.

## Verification matrix

PASS: verified and passed. FAIL: verified and failed. PARTIAL: some of it verified. NOT TESTED: not done in this pass. NOT APPLICABLE: doesn't apply to this release.

### Build, code quality and supply chain

| Check | Result | Evidence |
|---|---|---|
| `cargo fmt --check` | PASS | Local and CI. |
| `cargo clippy --workspace --all-targets -D warnings` | PASS | Local (GNU) and CI (MSVC). |
| `cargo test --workspace` on Windows, MSVC | PASS | 129 passed, 2 ignored (CI). |
| Core tests on Linux | PASS | 62 passed (CI). |
| Ignored keystroke-injection tests | PASS | 2 passed on a hosted runner (ClickLab workflow). |
| `cargo deny check` (advisories, bans, licences, sources) | PASS | All four ok; one warning: two versions of `syn` (build-time only). |
| Third-party notices current | PASS | `cargo xtask notices --check` in CI. |
| CI actions pinned to commit SHAs | PASS | All workflows. |
| Installer compiler pinned and hash-checked | PASS | `installer/get-innosetup.ps1`, used by CI. |
| Reproducible executable and zip | PASS | Five runner builds of the executable and two of the zip, identical SHA-256. |
| Reproducible installer | NOT APPLICABLE | Inno Setup embeds the build time. |
| Dependency updates | PARTIAL | Four Dependabot PRs left open so the release is the verified binary; three pass CI, the `windows` crate update fails and needs code changes. |

### Executable properties (independent PE parser on the CI artifact)

| Check | Result |
|---|---|
| x64 PE32+, GUI subsystem | PASS |
| ASLR with high-entropy addresses, relocations present | PASS |
| DEP (NX compatible) | PASS |
| Control Flow Guard (GUARD_CF flag; instrumented, function table present) | PASS |
| `DependentLoadFlags = 0x800` (System32 only) | PASS |
| Static C runtime (no `vcruntime`/`ucrtbase`/`api-ms-win-crt-*` imports) | PASS |
| No networking imports; no delay-loaded DLLs | PASS |
| Manifest: `asInvoker`, `uiAccess=false`, PerMonitorV2, Windows 10/11 `supportedOS` | PASS |
| Version resource 0.1.0, icon group with 10 images | PASS |
| PE checksum valid, timestamps zero, no local paths (PDB name only) | PASS |
| Planted-DLL test: release build ignores `wtsapi32`/`dwmapi`/`d2d1` next to it | PASS |
| Planted-DLL test: GNU development build (never published) | FAIL as expected; documented, A1 |

### Behaviour

| Check | Result | Where |
|---|---|---|
| Coordinates, tagging, buttons, click types | PASS | Hosted runner, real input |
| Timing at 100 and 1,000 per second, both modes | PASS | Hosted runner |
| Stop latency (30 trials), no clicks after `stop()` | PASS | Hosted runner |
| 200 start/stop cycles, no button held | PASS | Hosted runner |
| Real app: shortcut start, clicking, emergency key | PASS | Hosted runner |
| Lock, user switch, suspend, display change, shutdown messages | PASS | Hosted runner (messages, not real events) |
| Real sleep, lock and user switch | NOT TESTED | Would disrupt the user's session |
| 10-minute soak (recording sink) | PASS | Development machine and hosted runner |
| Tray menu Start/Stop logic | PASS | Unit test |
| Tray menu by hand | NOT TESTED | |
| Settings: invalid, locked, unreadable, newer files | PASS | Unit tests |
| Multiple monitors, scaling above 100% | NOT TESTED | Hardware not available |
| Windows 10 | NOT TESTED | Not available |
| Real input on physical hardware with the release build | NOT TESTED | Only on the hosted VM (and earlier on a development build) |

### Performance (release build)

| Target | Result | Measured |
|---|---|---|
| Executable under 10 MB | PASS | 1.55 MB |
| Startup under 500 ms | PASS | median 80 ms, max 155 ms, n = 30 |
| Idle private memory under 15 MB | PASS (narrow) | median 14.7 MB, range 13.6 to 14.9, n = 10; working set 35.2 MB |
| Idle CPU about 0 | PASS | 0.000% in 20 launches |
| Active private memory under 30 MB | PASS | 13.6 MB (VM) |
| Stop latency under 20 ms | PASS | max 0.59 ms, n = 30 (VM) |

### Packaging and installation

| Check | Result |
|---|---|
| Checksums match after download | PASS |
| Executable in zip byte-identical to standalone | PASS |
| Zip intact (CRC), safe paths, LICENSE, notices and README with CRLF | PASS |
| Silent per-user install, no admin rights, correct files, shortcut, HKCU entry | PASS |
| Installed executable byte-identical to standalone | PASS |
| Upgrade while running (Restart Manager) | PASS |
| Silent uninstall removes program, shortcut, entry and Run value, keeps settings | PASS |
| Portable mode (`myclicker.portable`) | PASS |
| Interactive wizard and "delete settings?" prompt on the release installer | NOT TESTED |
| All-users install | NOT APPLICABLE (removed) |
| ARM64 | NOT APPLICABLE (not shipped) |

### Interface and accessibility

Release executable, isolated settings folder, driven through UI Automation only (no injected input), captured window-only with `PrintWindow`; every image inspected.

| Check | Result | Notes |
|---|---|---|
| UI Automation tree, main window and Settings | PASS | Every control has a name and role; toggles, radio groups, expanders and the disabled "Reset to Esc" expose their state; the status bar carries the run state; no unnamed controls. |
| Light and dark themes render correctly | PASS | New settings screenshots in both themes (the old ones showed the earlier About text). |
| Portable mode from the release zip | PASS | `myclicker.portable` next to the executable: settings read from that folder; `%APPDATA%\MyClicker` untouched. |
| Narrator end to end | NOT TESTED | Not run on the release build. |
| Keyboard-only operation | NOT TESTED | Not repeated on the release build; it would need injected keys on the user's desktop. |
| High-contrast themes and "animation effects off" | NOT TESTED | Switching them changes the user's session-wide settings. |
| Scaling above 100%, multiple monitors | NOT TESTED | Hardware not available. |

### Publication

| Check | Result | Evidence |
|---|---|---|
| Staging repository private until the gates passed | PASS | Created private; made public only after the gate review. |
| Release workflow from the tag | PASS | Version and notes check, tests, package with protection checks, installer, checksums, attestation, draft. |
| Draft assets verified before publishing | PASS | Downloaded to an empty folder: `SHA256SUMS.txt` matches; executable identical to the verified CI build; zip contents and PE properties re-checked. |
| Build-provenance attestations | PASS | `gh attestation verify` succeeds for the executable, zip and installer: `release.yml` at `refs/tags/v0.1.0`, commit `6374ff9`. |
| Release installer, silent install, upgrade while running, uninstall | PASS | Re-run on the exact published installer. |
| Published as a pre-release, not stable | PASS | GitHub shows "Pre-release". |
| Public page and anonymous downloads | PASS | Page renders; files downloaded without signing in match `SHA256SUMS.txt` and the verified draft. |
| Private vulnerability reporting, topics | PASS | Enabled; ten topics set. |
| Code signing | NOT APPLICABLE | Not signed; stated in README, SECURITY and the release notes. |

Published hashes (SHA-256):

```
7f3962aa62e0bd3c8edad49f806d5a2cf854f8fae452e8f432d1c98e219b8843  MyClicker-0.1.0-windows-x64.exe
e2723638d6b31879a071ee61db27fea73d295a2e437cff52514da7e5040b0ecb  MyClicker-0.1.0-windows-x64-portable.zip
5e007e4e8ba3e043b4f8babb1cc82eb232ea5ed39bafb97dbceb9f2614b4938c  MyClicker-0.1.0-windows-x64-setup.exe
```

## Publication security review

- Repository history: two commits before publication, both authored as `Sadixh <334321021+Sadixh@users.noreply.github.com>`.
- Tracked files scanned for credentials, tokens, private keys, e-mail addresses, user names and local paths: none found (only a fictional `C:\Users\Ada` in a unit test of path shortening).
- Screenshots: all eight are window-only captures of MyClicker with no metadata; each was inspected.
- Build artifacts: the only debug path in the executable is `MyClicker.pdb`; source paths are remapped.
- Not uploaded anywhere for scanning; no claim of malware-free status is made.

## Remaining risks and next steps

- Test on two monitors with different scaling and on Windows 10; these are the most likely places for a real bug.
- Run the real-input suite on physical hardware with the release build.
- Idle private memory is within 0.3 MB of its target.
- Review the four Dependabot major-version updates with a full test pass.
- Builds aren't code-signed; SmartScreen will warn.

## Verdict

GO FOR PUBLIC PRE-RELEASE

- Repository: https://github.com/Sadixh/MyClicker
- Release: https://github.com/Sadixh/MyClicker/releases/tag/v0.1.0
