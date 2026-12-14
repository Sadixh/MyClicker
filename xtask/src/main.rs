//! `cargo xtask <command>`
//!
//! * `icon`: regenerate `assets/*.ico`, `assets/logo.svg`, `assets/logo.png`
//!   from the vector logo in `myclicker-core`.
//! * `dist`: build the release executable, embed icon/manifest/version
//!   resources, fix timestamps for reproducibility, and write the
//!   executable, portable zip and SHA-256 checksums to `dist/`.
//! * `sums`: rewrite `dist/SHA256SUMS.txt` (run after building the installer).
//! * `notices [--check]`: regenerate (or verify) `THIRD_PARTY_NOTICES.txt`.
//! * `checksums <files...>`: print SHA-256 lines for arbitrary files.

mod imagefmt;
mod notices;
mod pe;
mod raster;
#[cfg(windows)]
mod resources;
mod zip;

use myclicker_core::logo::{self, Detail, Paint, Pt, Rgba, Shape};
use raster::{Image, Transform};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("icon") => icon(),
        Some("dist") => dist(&args[1..]),
        Some("sums") => sums(),
        Some("notices") => notices::run(&args[1..]),
        Some("checksums") => {
            for f in &args[1..] {
                match sha256_file(Path::new(f)) {
                    Ok(h) => println!("{h}  {}", Path::new(f).file_name().unwrap().to_string_lossy()),
                    Err(e) => eprintln!("{f}: {e}"),
                }
            }
            Ok(())
        }
        _ => {
            eprintln!(
                "usage: cargo xtask <icon|dist [--target <triple>] [--dev]|sums|notices [--check]|checksums <files...>>"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

type Result<T> = std::result::Result<T, String>;

// ---- icons -----------------------------------------------------------------

/// Status dot for the "running" tray icon (green with a white ring).
fn status_dot() -> Vec<Shape> {
    let circle = |cx: f32, cy: f32, r: f32| {
        logo::rounded_polygon(
            &[
                Pt { x: cx - r, y: cy - r },
                Pt { x: cx + r, y: cy - r },
                Pt { x: cx + r, y: cy + r },
                Pt { x: cx - r, y: cy + r },
            ],
            r,
        )
    };
    vec![
        Shape { path: circle(405.0, 405.0, 125.0), paint: Paint::Solid(Rgba(0xFF, 0xFF, 0xFF, 0xFF)) },
        Shape { path: circle(405.0, 405.0, 92.0), paint: Paint::Solid(Rgba(0x16, 0xB3, 0x6E, 0xFF)) },
    ]
}

pub fn render_mark(size: u32, active: bool) -> Vec<u8> {
    let detail = if size <= 24 { Detail::Small } else { Detail::Full };
    let mut shapes = logo::mark(detail);
    if active {
        shapes.extend(status_dot());
    }
    // A hair of padding so antialiased edges are not clipped.
    let pad = (size as f32 * 0.02).max(0.5);
    let scale = (size as f32 - 2.0 * pad) / logo::VIEWBOX;
    let mut img = Image::new(size as usize, size as usize);
    raster::paint(&mut img, &shapes, Transform { scale, dx: pad, dy: pad });
    img.to_rgba8()
}

fn icon() -> Result<()> {
    let assets = root().join("assets");
    fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    for (name, active) in [("myclicker.ico", false), ("myclicker-active.ico", true)] {
        let images: Vec<imagefmt::IconImage> = sizes
            .iter()
            .map(|&s| imagefmt::IconImage { size: s, png: imagefmt::png(s, s, &render_mark(s, active)) })
            .collect();
        let data = imagefmt::ico(&images);
        fs::write(assets.join(name), &data).map_err(|e| e.to_string())?;
        println!("wrote assets/{name} ({} bytes)", data.len());
    }
    fs::write(assets.join("logo.svg"), logo::to_svg(Detail::Full)).map_err(|e| e.to_string())?;
    let png = imagefmt::png(512, 512, &render_mark(512, false));
    fs::write(assets.join("logo.png"), &png).map_err(|e| e.to_string())?;
    println!("wrote assets/logo.svg, assets/logo.png");
    Ok(())
}

// ---- dist ------------------------------------------------------------------

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let data = fs::read(path)?;
    let digest = Sha256::digest(&data);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Text with every line ending as LF.
pub(crate) fn text_lf(b: &[u8]) -> Vec<u8> {
    b.iter().copied().filter(|&c| c != b'\r').collect()
}

/// Text with every line ending as CRLF.
fn text_crlf(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + b.len() / 40);
    for c in text_lf(b) {
        if c == b'\n' {
            out.push(b'\r');
        }
        out.push(c);
    }
    out
}

fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

fn dist(args: &[String]) -> Result<()> {
    let mut target: Option<String> = None;
    let mut dev = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" => {
                target = args.get(i + 1).cloned();
                i += 2;
            }
            "--dev" => {
                dev = true;
                i += 1;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    // Only MSVC builds get Control Flow Guard, a static C runtime and
    // DependentLoadFlags (.cargo/config.toml). Anything else is a local
    // development package and is named so it can't pass for a release.
    let msvc = target.as_deref().map_or(cfg!(target_env = "msvc"), |t| t.ends_with("-msvc"));
    if !msvc && !dev {
        return Err("release packages need the MSVC target (x86_64-pc-windows-msvc). \
                    Pass --dev to package a development build named -dev."
            .into());
    }
    let root = root();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut cmd = Command::new(&cargo);
    cmd.current_dir(&root).args(["build", "--release", "--locked", "-p", "myclicker"]);
    // Reproducibility: keep machine-specific paths (registry, checkout) out of
    // the binary. A `cfg` entry is joined with any target flags the toolchain
    // setup uses, instead of replacing them as RUSTFLAGS would.
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".cargo")));
    let mut remaps = vec![format!("'--remap-path-prefix={}=/build'", root.display())];
    if let Some(h) = cargo_home {
        remaps.push(format!("'--remap-path-prefix={}=/cargo'", h.display()));
    }
    cmd.arg("--config").arg(format!("target.'cfg(windows)'.rustflags=[{}]", remaps.join(",")));
    if let Some(t) = &target {
        cmd.args(["--target", t]);
    }
    let status = cmd.status().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("cargo build failed".into());
    }
    let target_dir = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("target"));
    let built = match &target {
        Some(t) => target_dir.join(t).join("release").join("MyClicker.exe"),
        None => target_dir.join("release").join("MyClicker.exe"),
    };
    let arch = match target.as_deref() {
        Some(t) if t.starts_with("aarch64") => "arm64",
        _ => "x64",
    };
    let ver = version();
    let out_dir = root.join("dist");
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    // File names carry "-dev" for development packages; the version resource
    // keeps the plain version number.
    let label = if dev { format!("{ver}-dev") } else { ver.clone() };
    let exe = out_dir.join(format!("MyClicker-{label}-windows-{arch}.exe"));
    fs::copy(&built, &exe).map_err(|e| format!("copy {}: {e}", built.display()))?;

    #[cfg(windows)]
    resources::embed(&exe, &root.join("assets"), &ver)?;
    #[cfg(not(windows))]
    eprintln!("warning: resources are only embedded when packaging on Windows");
    // Fixed timestamps: two builds of the same commit give the same bytes.
    pe::make_reproducible(&exe, pe::source_date_epoch())?;
    // MyClicker must never gain network access, even through a dependency.
    let imports = pe::imports(&exe)?;
    let network: Vec<&String> =
        imports.iter().filter(|d| pe::NETWORK_DLLS.iter().any(|n| d.eq_ignore_ascii_case(n))).collect();
    if !network.is_empty() {
        return Err(format!("the executable imports networking libraries: {network:?}"));
    }
    println!("imports: {}", imports.join(", "));
    let problems = pe::hardening_problems(&exe)?;
    if problems.is_empty() {
        println!("protections: ASLR (high entropy), DEP, CFG, DependentLoadFlags=System32, static CRT");
    } else if dev {
        eprintln!("warning: development build, not for publishing: {}", problems.join("; "));
    } else {
        let _ = fs::remove_file(&exe);
        return Err(format!("the executable lacks release protections: {}", problems.join("; ")));
    }

    let zip_name = format!("MyClicker-{label}-windows-{arch}-portable.zip");
    let zip_path = out_dir.join(&zip_name);
    let readme = format!(
        "MyClicker {ver} (portable, {arch})\r\n\r\n\
         Run MyClicker.exe. No installation or administrator rights are needed.\r\n\
         Settings are stored in %APPDATA%\\MyClicker. To keep settings next to the\r\n\
         executable instead, create an empty file named myclicker.portable here.\r\n\r\n\
         Verify this download against SHA256SUMS.txt from the release page.\r\n\
         MyClicker contains no networking code and collects no data.\r\n"
    );
    // CRLF in the zip's text files (for Notepad), whatever the checkout uses.
    let license = text_crlf(&fs::read(root.join("LICENSE")).map_err(|e| format!("LICENSE: {e}"))?);
    let notices = text_crlf(
        &fs::read(root.join("THIRD_PARTY_NOTICES.txt")).map_err(|e| format!("THIRD_PARTY_NOTICES.txt: {e}"))?,
    );
    let exe_bytes = fs::read(&exe).map_err(|e| e.to_string())?;
    let entries = vec![
        zip::Entry { name: "MyClicker.exe".into(), data: exe_bytes },
        zip::Entry { name: "LICENSE.txt".into(), data: license },
        zip::Entry { name: "THIRD_PARTY_NOTICES.txt".into(), data: notices },
        zip::Entry { name: "README.txt".into(), data: readme.into_bytes() },
    ];
    fs::write(&zip_path, zip::write(&entries)).map_err(|e| e.to_string())?;
    println!(
        "dist/{} ({} bytes)",
        exe.file_name().unwrap().to_string_lossy(),
        fs::metadata(&exe).map_err(|e| e.to_string())?.len()
    );
    println!("dist/{zip_name}");
    sums()
}

/// Writes `dist/SHA256SUMS.txt` for every release file in `dist/`
/// (executables, portable zips and installers), sorted by name.
fn sums() -> Result<()> {
    let out_dir = root().join("dist");
    let mut files: Vec<PathBuf> = fs::read_dir(&out_dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
            n.starts_with("MyClicker-") && (n.ends_with(".exe") || n.ends_with(".zip"))
        })
        .collect();
    files.sort();
    let mut text = String::new();
    for f in &files {
        let name = f.file_name().unwrap().to_string_lossy();
        text.push_str(&format!("{}  {name}\n", sha256_file(f).map_err(|e| e.to_string())?));
    }
    fs::write(out_dir.join("SHA256SUMS.txt"), &text).map_err(|e| e.to_string())?;
    print!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn line_endings_are_normalized() {
        assert_eq!(super::text_lf(b"a\r\nb\n"), b"a\nb\n");
        assert_eq!(super::text_crlf(b"a\r\nb\n"), b"a\r\nb\r\n");
    }
}
