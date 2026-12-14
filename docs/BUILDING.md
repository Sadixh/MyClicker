# Building MyClicker

## Requirements

- Windows 10 or 11, x64.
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
cargo xtask dist
```

This builds the release executable with `--locked`, then:

1. copies it to `dist\MyClicker-<version>-windows-x64.exe`;
2. embeds the icon, the application manifest (`assets\myclicker.manifest`) and version information;
3. fixes the timestamps in the PE header and resource directory and recomputes the header checksum, so the bytes don't depend on when you built;
4. writes `dist\MyClicker-<version>-windows-x64-portable.zip` with the executable, `LICENSE.txt` and `README.txt`, using fixed file dates;
5. writes `dist\SHA256SUMS.txt` for every executable and zip in `dist\`.

For ARM64, add `--target aarch64-pc-windows-msvc` (see [ARM64](#arm64)).

`cargo xtask icon` regenerates `assets\*.ico`, `logo.svg` and `logo.png` from the vector logo in `myclicker-core`. It's only needed when the logo changes.

## Installer

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php) from `installer\myclicker.iss`, after `cargo xtask dist`:

```powershell
iscc /DAppVersion=0.1.0 /DArch=x64 installer\myclicker.iss
cargo xtask sums
```

`cargo xtask sums` rewrites `SHA256SUMS.txt` so it includes the installer.

The installer:

- installs per user by default (no administrator prompt), or for all users if you choose that in the wizard;
- adds a Start menu shortcut, and a desktop shortcut only if you tick it;
- closes a running MyClicker through Windows Restart Manager before replacing it, so upgrades work even while it runs, silently included;
- on uninstall, removes the Start with Windows entry if there is one, and asks whether to delete your settings (they're kept unless you say yes).

Tested with Inno Setup 6.7.4 (per-user install only): silent install, Start with Windows from the installed copy, a silent upgrade while MyClicker was running in the notification area, an interactive uninstall that removed the program, settings, startup entry and shortcut, and a silent uninstall that kept the settings. The all-users install hasn't been tried.

## Reproducible builds

Two builds of the same commit, with the same toolchain and target, should produce byte-identical files. What makes that work:

- `Cargo.lock` is committed and every packaging build uses `--locked`; the compiler version is pinned.
- `cargo xtask dist` passes `--remap-path-prefix` for the source folder and the Cargo home, so local paths don't end up in the binary.
- PE timestamps are set to `SOURCE_DATE_EPOCH` (0 if unset), and the PE checksum is recomputed. MSVC links also use `/Brepro`.
- The zip writer uses fixed dates and a fixed file order.
- Text files that get packaged (the manifest, the licence) are normalised to fixed line endings, so git's line-ending settings don't matter.

**Verified so far:** on one machine, an incremental build and a clean build in a separate target folder (GNU target) produced identical executables and zips. **Not yet verified:** builds on different machines, MSVC builds, and the installer. Inno Setup records the build time in the installer, so the installer isn't expected to be reproducible.

To check a release yourself: check out the tag, run `cargo xtask dist` with the same target as the release (MSVC x64), and compare `dist\SHA256SUMS.txt` with the one on the release page.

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

The MSVC-only flags haven't been tried on a local MSVC build yet; CI is their first test.

Every build has ASLR (including high-entropy addresses) and DEP enabled; those are the linker defaults.

## Building with the GNU target and no MinGW

The numbers in [BENCHMARKS.md](BENCHMARKS.md) come from this setup, used on a machine without Visual Studio. The Rust GNU toolchain ships `rust-lld`; you also need `llvm-dlltool.exe` from an LLVM release.

```powershell
rustup target add x86_64-pc-windows-gnu
$bin = "$(rustc --print sysroot)\lib\rustlib\x86_64-pc-windows-gnu\bin"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C dlltool=C:\path\to\llvm-dlltool.exe -C linker=$bin\rust-lld.exe -C linker-flavor=ld.lld"
cargo build --release --target x86_64-pc-windows-gnu
```

If the GNU toolchain is your default (`rustup default stable-x86_64-pc-windows-gnu`), you can leave out `--target`.

## ARM64

`cargo xtask dist --target aarch64-pc-windows-msvc` builds an ARM64 package, given the ARM64 build tools in Visual Studio and `rustup target add aarch64-pc-windows-msvc`. Nothing in MyClicker is x64-specific: the `windows` crate, AccessKit and Direct2D all support ARM64.

ARM64 builds are experimental. They have never been built or run, so the release workflow marks the job as allowed to fail and the release notes must say ARM64 is untested.

## Code signing

Releases aren't signed yet (see [SECURITY.md](../SECURITY.md)). When a certificate is available, signing belongs inside `cargo xtask dist`, after the resources are embedded and before the zip is written, so the standalone executable and the one in the zip are the same signed file. That step isn't implemented yet. The installer is signed after `iscc`, then `cargo xtask sums` refreshes the checksums.

A signature adds bytes to the file, so a signed executable won't match a local unsigned build. Strip the signature (for example with `signtool remove /s`) before comparing hashes.
