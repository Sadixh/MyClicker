//! Makes a PE file reproducible: the only bytes that change between two
//! builds of the same source are link and resource timestamps, so they are
//! set to a fixed value and the header checksum is recomputed.

use std::fs;
use std::path::Path;

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn put_u32(b: &mut [u8], o: usize, v: u32) -> Option<()> {
    b.get_mut(o..o + 4)?.copy_from_slice(&v.to_le_bytes());
    Some(())
}

struct Section {
    va: u32,
    vsize: u32,
    raw: u32,
    raw_size: u32,
}

struct Layout {
    pe: usize,
    checksum_at: usize,
    data_dirs: usize,
    n_dirs: u32,
    sections: Vec<Section>,
}

fn layout(b: &[u8]) -> Option<Layout> {
    let pe = u32_at(b, 0x3C)? as usize;
    if b.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let n_sections = u16_at(b, pe + 6)? as usize;
    let opt_size = u16_at(b, pe + 20)? as usize;
    let opt = pe + 24;
    let magic = u16_at(b, opt)?;
    let (data_dirs, n_dirs_at) = match magic {
        0x20B => (opt + 112, opt + 108), // PE32+
        0x10B => (opt + 96, opt + 92),   // PE32
        _ => return None,
    };
    let n_dirs = u32_at(b, n_dirs_at)?;
    let sec = opt + opt_size;
    let mut sections = Vec::with_capacity(n_sections);
    for i in 0..n_sections {
        let s = sec + 40 * i;
        sections.push(Section {
            vsize: u32_at(b, s + 8)?,
            va: u32_at(b, s + 12)?,
            raw_size: u32_at(b, s + 16)?,
            raw: u32_at(b, s + 20)?,
        });
    }
    Some(Layout { pe, checksum_at: opt + 64, data_dirs, n_dirs, sections })
}

impl Layout {
    fn offset(&self, rva: u32) -> Option<usize> {
        self.sections.iter().find_map(|s| {
            let len = s.vsize.max(s.raw_size);
            (rva >= s.va && rva < s.va + len).then(|| (s.raw + (rva - s.va)) as usize)
        })
    }

    fn dir(&self, b: &[u8], index: u32) -> Option<(u32, u32)> {
        if index >= self.n_dirs {
            return None;
        }
        let o = self.data_dirs + 8 * index as usize;
        let (rva, size) = (u32_at(b, o)?, u32_at(b, o + 4)?);
        (rva != 0 && size != 0).then_some((rva, size))
    }
}

/// The standard PE checksum (as computed by `CheckSumMappedFile`).
fn checksum(b: &[u8], checksum_at: usize) -> u32 {
    let mut sum: u64 = 0;
    let mut i = 0;
    while i < b.len() {
        if i == checksum_at {
            i += 4;
            continue;
        }
        let lo = b[i];
        let hi = b.get(i + 1).copied().unwrap_or(0);
        sum += u64::from(u16::from_le_bytes([lo, hi]));
        sum = (sum & 0xFFFF) + (sum >> 16);
        i += 2;
    }
    sum = (sum & 0xFFFF) + (sum >> 16);
    (sum as u32 & 0xFFFF) + b.len() as u32
}

/// Sets every timestamp to `stamp` in the resource directory tree.
fn fix_resource_dir(b: &mut [u8], base: usize, at: usize, depth: u32) -> Option<()> {
    if depth > 3 {
        return Some(());
    }
    put_u32(b, at + 4, 0)?; // TimeDateStamp: resource tools write the current time
    let named = u16_at(b, at + 12)? as usize;
    let ids = u16_at(b, at + 14)? as usize;
    for i in 0..named + ids {
        let e = at + 16 + 8 * i;
        let target = u32_at(b, e + 4)?;
        if target & 0x8000_0000 != 0 {
            fix_resource_dir(b, base, base + (target & 0x7FFF_FFFF) as usize, depth + 1)?;
        }
    }
    Some(())
}

/// Rewrites `path` with fixed timestamps and a correct checksum.
pub fn make_reproducible(path: &Path, stamp: u32) -> Result<(), String> {
    let mut b = fs::read(path).map_err(|e| e.to_string())?;
    let l = layout(&b).ok_or("not a PE file")?;
    put_u32(&mut b, l.pe + 8, stamp).ok_or("bad header")?;
    // Debug directory entries (MSVC links add some) carry a timestamp each.
    if let Some((rva, size)) = l.dir(&b, 6)
        && let Some(o) = l.offset(rva)
    {
        for k in 0..(size as usize / 28) {
            put_u32(&mut b, o + 28 * k + 4, stamp).ok_or("bad debug directory")?;
        }
    }
    if let Some((rva, _)) = l.dir(&b, 2)
        && let Some(o) = l.offset(rva)
    {
        fix_resource_dir(&mut b, o, o, 0).ok_or("bad resource directory")?;
    }
    let sum = checksum(&b, l.checksum_at);
    put_u32(&mut b, l.checksum_at, sum).ok_or("bad header")?;
    fs::write(path, &b).map_err(|e| e.to_string())
}

/// Names of the DLLs in the import table (and delay-import table), in order.
pub fn imports(path: &Path) -> Result<Vec<String>, String> {
    let b = fs::read(path).map_err(|e| e.to_string())?;
    let l = layout(&b).ok_or("not a PE file")?;
    let mut names = Vec::new();
    let mut read_name = |rva: u32| -> Option<()> {
        let o = l.offset(rva)?;
        let end = o + b.get(o..)?.iter().position(|&c| c == 0)?;
        names.push(String::from_utf8_lossy(&b[o..end]).into_owned());
        Some(())
    };
    // Import descriptors are 20 bytes, name RVA at +12; delay-load
    // descriptors are 32 bytes, name RVA at +4. Both end with a zero entry.
    for (dir, size, name_at) in [(1u32, 20usize, 12usize), (13, 32, 4)] {
        let Some((rva, _)) = l.dir(&b, dir) else { continue };
        let Some(mut o) = l.offset(rva) else { continue };
        while let Some(name) = u32_at(&b, o + name_at) {
            if name == 0 {
                break;
            }
            read_name(name).ok_or("bad import table")?;
            o += size;
        }
    }
    Ok(names)
}

/// DLLs that would give MyClicker network access. `dist` refuses to package
/// an executable that imports any of them.
pub const NETWORK_DLLS: &[&str] = &[
    "ws2_32.dll",
    "wsock32.dll",
    "winhttp.dll",
    "wininet.dll",
    "urlmon.dll",
    "iphlpapi.dll",
    "dnsapi.dll",
    "webio.dll",
    "mswsock.dll",
];

/// `LOAD_LIBRARY_SEARCH_SYSTEM32`: static imports load only from System32.
pub const DEPENDENT_LOAD_SYSTEM32: u16 = 0x0800;

/// Checks the protections a release executable must have and returns what is
/// missing (empty when all are present). PE32+ (x64 and ARM64) only.
///
/// * ASLR with high-entropy addresses, DEP and Control Flow Guard flags;
/// * relocations (needed for ASLR to actually move the image);
/// * `DependentLoadFlags = LOAD_LIBRARY_SEARCH_SYSTEM32`, so a DLL planted
///   next to the executable is never loaded in place of a system one;
/// * a statically linked C runtime (no VC++ redistributable needed).
pub fn hardening_problems(path: &Path) -> Result<Vec<String>, String> {
    let b = fs::read(path).map_err(|e| e.to_string())?;
    let l = layout(&b).ok_or("not a PE file")?;
    let opt = l.pe + 24;
    if u16_at(&b, opt) != Some(0x20B) {
        return Err("not a 64-bit (PE32+) executable".into());
    }
    let mut problems = Vec::new();
    let dll_chars = u16_at(&b, opt + 70).ok_or("truncated header")?;
    for (bit, name) in [
        (0x0020, "high-entropy ASLR (HIGH_ENTROPY_VA)"),
        (0x0040, "ASLR (DYNAMIC_BASE)"),
        (0x0100, "DEP (NX_COMPAT)"),
        (0x4000, "Control Flow Guard (GUARD_CF)"),
    ] {
        if dll_chars & bit == 0 {
            problems.push(format!("missing {name}"));
        }
    }
    if l.dir(&b, 5).is_none() {
        problems.push("no relocations, so ASLR can't move the image".into());
    }
    // IMAGE_LOAD_CONFIG_DIRECTORY64: DependentLoadFlags is the WORD at 0x4E,
    // GuardFlags the DWORD at 0x90.
    match l.dir(&b, 10).and_then(|(rva, _)| l.offset(rva)) {
        None => problems.push("no load configuration (no Control Flow Guard, no DependentLoadFlags)".into()),
        Some(lc) => {
            let size = u32_at(&b, lc).ok_or("truncated load configuration")? as usize;
            let flags = if size >= 0x50 { u16_at(&b, lc + 0x4E) } else { None };
            if flags != Some(DEPENDENT_LOAD_SYSTEM32) {
                problems.push(format!(
                    "DependentLoadFlags is {}, not 0x0800 (System32 only)",
                    flags.map_or("absent".to_string(), |f| format!("{f:#06x}"))
                ));
            }
            let guard = if size >= 0x94 { u32_at(&b, lc + 0x90) } else { None };
            const IMAGE_GUARD_CF_INSTRUMENTED: u32 = 0x100;
            if guard.is_none_or(|g| g & IMAGE_GUARD_CF_INSTRUMENTED == 0) {
                problems.push("code is not instrumented for Control Flow Guard".into());
            }
        }
    }
    let imports = imports(path)?;
    let dynamic_crt: Vec<&String> = imports
        .iter()
        .filter(|d| {
            let d = d.to_ascii_lowercase();
            d.starts_with("vcruntime")
                || d.starts_with("msvcp")
                || d == "ucrtbase.dll"
                || d.starts_with("api-ms-win-crt-")
        })
        .collect();
    if !dynamic_crt.is_empty() {
        problems.push(format!("C runtime linked dynamically: {dynamic_crt:?}"));
    }
    Ok(problems)
}

/// `SOURCE_DATE_EPOCH` if set (the reproducible-builds convention), else 0.
pub fn source_date_epoch() -> u32 {
    std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::checksum;

    #[cfg(windows)]
    #[test]
    fn reads_the_import_table_of_a_real_executable() {
        let exe = std::env::current_exe().unwrap();
        let dlls = super::imports(&exe).unwrap();
        assert!(dlls.iter().any(|d| d.eq_ignore_ascii_case("kernel32.dll")), "{dlls:?}");
    }

    /// Test binaries get the same target flags as the app, so in an MSVC
    /// build this one must pass the release check (verifies the offsets
    /// against real linker output).
    #[cfg(all(windows, target_env = "msvc", target_pointer_width = "64"))]
    #[test]
    fn msvc_build_has_release_protections() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(super::hardening_problems(&exe).unwrap(), Vec::<String>::new());
    }

    /// GNU builds lack the load configuration; the check must say so.
    #[cfg(all(windows, target_env = "gnu", target_pointer_width = "64"))]
    #[test]
    fn gnu_build_is_reported_as_unprotected() {
        let exe = std::env::current_exe().unwrap();
        let problems = super::hardening_problems(&exe).unwrap();
        assert!(problems.iter().any(|p| p.contains("load configuration")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("Control Flow Guard")), "{problems:?}");
    }

    #[test]
    fn checksum_skips_its_own_field_and_adds_length() {
        let mut b = vec![0u8; 8];
        b[0] = 1;
        b[2] = 0xFF; // bytes 2..6 are the checksum field and are skipped
        b[5] = 0xFF;
        b[6] = 2;
        assert_eq!(checksum(&b, 2), 1 + 2 + 8);
    }
}
