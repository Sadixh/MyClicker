# Security

## Reporting a vulnerability

Please don't report security problems in public issues. Use GitHub's private vulnerability reporting instead: open the repository's **Security** tab and choose **Report a vulnerability**. Include the MyClicker version, your Windows build and the steps to reproduce.

We aim to acknowledge reports within a week and will keep you updated until a fix is released. Once it is, we're happy to credit you in the release notes unless you'd rather stay anonymous.

## Supported versions

Only the latest release gets security fixes.

## What MyClicker does and doesn't do

MyClicker is a local desktop app. It runs with your normal user rights and never asks for administrator access. It contains no networking code: no networking crates (`deny.toml` bans them) and no networking DLLs in its import table (`cargo xtask dist` refuses to package an executable that imports one). One caveat: the Import and Export dialogs are the standard Windows file dialogs, which load the shell extensions you have installed (a cloud-storage provider, for example) into the process while they're open; what those extensions do is up to them. [docs/WINDOWS_APIS.md](docs/WINDOWS_APIS.md) lists every Windows API MyClicker uses and every file and registry value it touches.

It doesn't:

- install drivers, services or keyboard and mouse hooks;
- read, write or inject into other processes;
- hide its input: every event it sends is tagged (`dwExtraInfo = 0x4D59434C`, "MYCL") so other software can recognise it;
- try to evade anti-cheat systems, antivirus or other security tools.

Because it runs without elevation, Windows won't let it click into apps running as administrator, UAC prompts or the lock screen. That's by design. Input to a secure screen (lock screen, UAC prompt) is refused outright and MyClicker stops with a message. Input to an elevated window is discarded silently: Windows still reports it as sent, so MyClicker can't tell. A successful `SendInput` means Windows accepted the input, not that the target received it.

## Threat model in brief

| Input | Risk | Mitigation |
|---|---|---|
| `settings.json` | A damaged or hostile file | 1 MB size limit; strict JSON parsing with typed fields; every value range-checked; invalid profiles reset. A file with invalid contents is renamed aside (`settings.invalid-<time>.json`) and defaults are used. A file that can't be read, or can't be set aside, is left exactly as it is and nothing is saved for the rest of that session. |
| Imported profile files | A hostile file shared by someone else | Same limits as above, and an import is all-or-nothing: one invalid profile rejects the whole file. Imports can't change shortcuts or any other app setting. |
| Command line | Unexpected options | Unknown options are refused with a message. No option starts clicking. |
| DLLs next to the executable | A DLL planted in the folder MyClicker runs from (for example Downloads) | Release builds (MSVC) are linked with `/DEPENDENTLOADFLAG:0x800`, so the DLLs MyClicker imports at startup come only from System32; `cargo xtask dist` refuses to package a release executable without it. MyClicker also calls `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` for anything loaded later. Tested: with fake `wtsapi32.dll`, `dwmapi.dll` and `d2d1.dll` next to the 0.1.0 release executable, it ignored them and started normally. GNU builds lack the linker protection and did load a planted DLL in the same test, which is why they are never published. |
| Clicking itself | Clicks that can't be stopped, or a button left held | Dedicated emergency-stop thread; buttons released on every exit path, including a crash; clicking stops on lock, sleep, user switch, display change (fixed point) and shutdown. |

Release builds have ASLR (high-entropy), DEP, Control Flow Guard and a statically linked C runtime. Packaging checks all of these in the built file and fails if one is missing.

## Verifying downloads

Every release has a `SHA256SUMS.txt`. Check a download against it:

```powershell
Get-FileHash .\MyClicker-0.1.0-windows-x64-portable.zip -Algorithm SHA256
```

When the release workflow runs in the public repository it also creates a signed build-provenance attestation tying each file to the tag and workflow run that built it. The release notes say whether a release has one. If it does, the [GitHub CLI](https://cli.github.com) can check it:

```powershell
gh attestation verify .\MyClicker-0.1.0-windows-x64-portable.zip --repo Sadixh/MyClicker
```

An attestation shows where and how a file was built. It doesn't show that the code is free of bugs or malicious behaviour.

Builds are designed to be reproducible; [docs/BUILDING.md](docs/BUILDING.md#reproducible-builds) explains how to rebuild a release and compare.

## Code signing

MyClicker's releases are **not code-signed**. Windows SmartScreen may warn that the publisher is unknown the first time you run it. The checksums (and the attestation, where there is one) are how to check that a download is genuine. If you'd rather not run an unsigned file, build MyClicker from source ([docs/BUILDING.md](docs/BUILDING.md)).

## Antivirus

Auto clickers send synthetic input, and some antivirus products flag that whatever the source. If yours flags MyClicker:

1. Check the file's SHA-256 against `SHA256SUMS.txt` on the release page.
2. Report the false positive to your antivirus vendor; most have a form for it.
3. Open an issue here with the product name and detection name, so others know.

Please don't turn off your antivirus to run MyClicker, and be wary of anyone who tells you to. If a copy doesn't match the published checksum, delete it.

## Dependencies

`deny.toml` allows only licences compatible with MIT, only crates.io as a source, and no networking crates. CI checks it against the RustSec advisory database on every dependency change and every week. Dependabot proposes updates weekly.
