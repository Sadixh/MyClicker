# Security

## Reporting a vulnerability

Please don't report security problems in public issues. Use GitHub's private vulnerability reporting instead: open the repository's **Security** tab and choose **Report a vulnerability**. Include the MyClicker version, your Windows build and the steps to reproduce.

We aim to acknowledge reports within a week and will keep you updated until a fix is released. Once it is, we're happy to credit you in the release notes unless you'd rather stay anonymous.

## Supported versions

Only the latest release gets security fixes.

## What MyClicker does and doesn't do

MyClicker is a local desktop app. It runs with your normal user rights, never asks for administrator access and makes no network connections; `cargo xtask dist` refuses to build a package whose executable imports a networking library. [docs/WINDOWS_APIS.md](docs/WINDOWS_APIS.md) lists every Windows API it uses and every file and registry value it touches.

It doesn't:

- install drivers, services or keyboard and mouse hooks;
- read, write or inject into other processes;
- hide its input: every event it sends is tagged (`dwExtraInfo = 0x4D59434C`, "MYCL") so other software can recognise it;
- try to evade anti-cheat systems, antivirus or other security tools.

Because it runs without elevation, Windows won't let it click into apps running as administrator, UAC prompts or the lock screen. That's by design.

## Threat model in brief

| Input | Risk | Mitigation |
|---|---|---|
| `settings.json` | A damaged or hostile file | 1 MB size limit; strict JSON parsing with typed fields; every value range-checked; invalid profiles reset; an unreadable file is set aside and defaults are used. |
| Imported profile files | A hostile file shared by someone else | Same limits as above, and an import is all-or-nothing: one invalid profile rejects the whole file. Imports can't change shortcuts or any other app setting. |
| Command line | Unexpected options | Unknown options are refused with a message. No option starts clicking. |
| DLLs next to the executable | A DLL planted in the folder MyClicker runs from (for example Downloads) | MyClicker calls `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` before loading anything at runtime. MSVC release builds are linked with `/DEPENDENTLOADFLAG:0x800`, so even the DLLs it imports at startup come only from System32. Locally built GNU binaries don't have that linker protection. |
| Clicking itself | Clicks that can't be stopped, or a button left held | Dedicated emergency-stop thread; buttons released on every exit path, including a crash; clicking stops on lock, sleep, user switch, display change (fixed point) and shutdown. |

Release builds enable ASLR (high-entropy), DEP and, for MSVC builds, Control Flow Guard and a static C runtime.

## Verifying downloads

Every release has a `SHA256SUMS.txt`, and the release workflow publishes a signed build-provenance attestation that ties each file to the tag and workflow that built it.

```powershell
Get-FileHash .\MyClicker-0.1.0-windows-x64-portable.zip -Algorithm SHA256
gh attestation verify .\MyClicker-0.1.0-windows-x64-portable.zip --repo <owner>/<repo>
```

Builds are designed to be reproducible; [docs/BUILDING.md](docs/BUILDING.md#reproducible-builds) explains how to rebuild a release and compare.

## Code signing

MyClicker's releases are **not code-signed** yet. Windows SmartScreen may warn that the publisher is unknown the first time you run it. The checksums and provenance attestation above are how to check that a download is genuine until signing is in place.

## Antivirus

Auto clickers send synthetic input, and some antivirus products flag that whatever the source. If yours flags MyClicker:

1. Check the file's SHA-256 against `SHA256SUMS.txt` on the release page.
2. Report the false positive to your antivirus vendor; most have a form for it.
3. Open an issue here with the product name and detection name, so others know.

Please don't turn off your antivirus to run MyClicker, and be wary of anyone who tells you to. If a copy doesn't match the published checksum, delete it.

## Dependencies

`deny.toml` allows only licences compatible with MIT, only crates.io as a source, and no networking crates. CI checks it against the RustSec advisory database on every dependency change and every week. Dependabot proposes updates weekly.
