# Building MyClicker

## Requirements

- Windows 10 (version 1809 or later) or Windows 11, x64. Development and testing so far used Windows 11 only.
- [rustup](https://rustup.rs). The compiler version is pinned in `rust-toolchain.toml` (currently 1.100.1, with clippy and rustfmt), and rustup installs it automatically the first time you run `cargo` in the repository.
- A linker for one of the two Windows targets:
  - **MSVC** (`x86_64-pc-windows-msvc`, the default for rustup on Windows, and what CI and releases use): Visual Studio Build Tools with the "Desktop development with C++" workload.
  - **GNU** (`x86_64-pc-windows-gnu`): a MinGW-w64 toolchain, or `rust-lld` plus `llvm-dlltool` as described [below](#building-with-the-gnu-target-and-no-mingw).

The core crate has no Windows dependency, so its tests also run on Linux and macOS: `cargo test -p myclicker-core`.

## Everyday commands

```powershell
cargo run --release                     # build and start MyClicker
cargo test --workspace                  # all automated tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

The shortcut integration tests that inject real keystrokes are ignored by default; see [TESTING.md](TESTING.md).

## Packaging

```powershell
cargo xtask dist --target x86_64-pc-windows-msvc
```

Release packages need the MSVC target: only it gets Control Flow Guard, a static C runtime and `/DEPENDENTLOADFLAG` (see [release build settings](#release-build-settings)). On a GNU toolchain, `cargo xtask dist --dev` packages a development build instead; its files are named `MyClicker-<version>-dev-…` so they can't pass for a release, and they must not be published.

This builds the release executable with `--locked`, then:

1. copies it to `dist\MyClicker-<version>-windows-x64.exe`;
2. embeds the icon, the application manifest (`assets\myclicker.manifest`) and version information;
3. fixes the timestamps in the PE header and resource directory and recomputes the header checksum, so the bytes don't depend on when you built;
4. refuses to continue if the executable imports a networking DLL, or (for a release) lacks ASLR with high-entropy addresses, DEP, Control Flow Guard, `DependentLoadFlags = 0x800` or a static C runtime;
5. writes `dist\MyClicker-<version>-windows-x64-portable.zip` with the executable, `LICENSE.txt`, `THIRD_PARTY_NOTICES.txt` and `README.txt`, using fixed file dates;
6. writes `dist\SHA256SUMS.txt` for every executable and zip in `dist\`. Start from an empty `dist\` folder: files left from an earlier build would be listed too.

`cargo xtask notices` regenerates `THIRD_PARTY_NOTICES.txt` from `Cargo.lock` after a dependency change; CI runs `cargo xtask notices --check`.

`cargo xtask icon` regenerates `assets\*.ico`, `logo.svg` and `logo.png` from the vector logo in `myclicker-core`. It's only needed when the logo changes.

## Installer

The installer is built with [Inno Setup](https://jrsoftware.org/isinfo.php) 6.7.4 from `installer\myclicker.iss`, after `cargo xtask dist`:

```powershell
iscc /DAppVersion=0.1.0 /DArch=x64 installer\myclicker.iss
cargo xtask sums
```

CI installs exactly that version with `installer\get-innosetup.ps1`, which downloads it from the official GitHub release and checks its SHA-256 before running it. Inno Setup 7 exists but hasn't been tried with this script.

`cargo xtask sums` rewrites `SHA256SUMS.txt` so it includes the installer.

The installer:

- installs per user only, with no administrator prompt (an all-users mode isn't offered: the app's settings and Start with Windows entry are per user, and an all-users uninstaller couldn't clean them up for every account);
- requires Windows 10 version 1809 or later;
- adds a Start menu shortcut, and a desktop shortcut only if you tick it;
- closes a running MyClicker through Windows Restart Manager before replacing it, so upgrades work even while it runs, silently included;
- installs `LICENSE.txt` and `THIRD_PARTY_NOTICES.txt` next to the program;
- on uninstall, removes the Start with Windows entry if there is one, and asks whether to delete your settings (they're kept unless you say yes; a silent uninstall always keeps them).

What has been tested is listed in [TESTING.md](TESTING.md#installer).

## Reproducible builds

Two builds of the same commit, with the same toolchain and target, should produce byte-identical files. What makes that work:

- `Cargo.lock` is committed and every packaging build uses `--locked`; the compiler version is pinned.
- `cargo xtask dist` passes `--remap-path-prefix` for the source folder and the Cargo home, so local paths don't end up in the binary.
- PE timestamps are set to `SOURCE_DATE_EPOCH` (0 if unset), and the PE checksum is recomputed. MSVC links also use `/Brepro`.
- The zip writer uses fixed dates and a fixed file order.
- Text files that get packaged (the manifest, the licence) are normalised to fixed line endings, so git's line-ending settings don't matter.

**Verified so far:** five builds on separate GitHub-hosted runners (CI, ClickLab and release runs), from the same `MyClicker` sources with the MSVC target, produced byte-identical executables (see [TESTING.md](TESTING.md#reproducibility)); and, earlier, an incremental and a clean GNU build on one machine. **Not verified:** a rebuild outside GitHub's runners, and the installer. Inno Setup records the build time in the installer, so the installer isn't expected to be reproducible.

To check a release yourself: check out the tag, run `cargo xtask dist` with the same target as the release (MSVC x64), and compare the executable's line in `dist\SHA256SUMS.txt` with the one on the release page (the installer line will differ).

## Release build settings

From `Cargo.toml` and `.cargo/config.toml`:

| Setting | Why |
|---|---|
| `lto = "fat"`, `codegen-units = 1`, `opt-level = 3` | Smallest, fastest binary; build time doesn't matter for releases. |
| `strip = true`, `debug = false` | No symbols or local paths in the shipped file. |
| `panic = "unwind"` | A panic on the engine thread must run the code that releases held mouse buttons. |
| `+crt-static` (MSVC) | No Visual C++ runtime DLLs needed on the user's machine. |
| `-C control-flow-guard` (MSVC) | Control Flow Guard for MyClicker's own code. The GNU linker has no CFG support. |
| `/DEPENDENTLOADFLAG:0x800` (MSVC) | The DLLs MyClicker imports load only from System32, never from the folder it runs in. At startup MyClicker also calls `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` for anything loaded later. |
| `/Brepro` (MSVC) | Deterministic linker output. |

`cargo xtask dist` checks the result in the PE file itself, and an xtask test checks a test binary built with the same flags, so CI fails if a flag stops taking effect.

Every build has ASLR (including high-entropy addresses) and DEP enabled; those are the linker defaults.

## Building with the GNU target and no MinGW

Useful for development on a machine without Visual Studio. GNU builds lack Control Flow Guard and `/DEPENDENTLOADFLAG`, so they're for local use only. The Rust GNU toolchain ships `rust-lld`; you also need `llvm-dlltool.exe` from an LLVM release.

```powershell
rustup target add x86_64-pc-windows-gnu
$bin = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-gnu\bin"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C dlltool=C:\path\to\llvm-dlltool.exe -C linker=$bin\rust-lld.exe -C linker-flavor=ld.lld"
cargo build --release --target x86_64-pc-windows-gnu
```

If the GNU toolchain is your default (`rustup default stable-x86_64-pc-windows-gnu`), you can leave out `--target`.

## ARM64

`cargo xtask dist --target aarch64-pc-windows-msvc` builds an ARM64 package, given the ARM64 build tools in Visual Studio and `rustup target add aarch64-pc-windows-msvc`. Nothing in MyClicker is x64-specific: the `windows` crate, AccessKit and Direct2D all support ARM64.

ARM64 isn't part of the 0.1.0 release: it has never been built or run, and the release workflow builds x64 only.

## Code signing

Releases aren't signed yet (see [SECURITY.md](../SECURITY.md)). When a certificate is available, signing belongs inside `cargo xtask dist`, after the resources are embedded and before the zip is written, so the standalone executable and the one in the zip are the same signed file. That step isn't implemented yet. The installer is signed after `iscc`, then `cargo xtask sums` refreshes the checksums.

A signature changes the file, so a signed executable won't match a local unsigned build byte for byte. How to compare the two would need to be worked out and documented when signing is added.
