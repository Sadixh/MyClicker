//! Embeds the icon, application manifest and version information into the
//! built executable with the documented `BeginUpdateResource` /
//! `UpdateResource` / `EndUpdateResource` API. This needs no resource compiler,
//! so it works the same with the MSVC and GNU toolchains.

use crate::imagefmt::parse_ico;
use std::path::Path;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::LibraryLoader::{BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW};
use windows::core::{HSTRING, PCWSTR};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const LANG_EN_US: u16 = 0x0409;

fn int_resource(id: u16) -> PCWSTR {
    PCWSTR(id as usize as *const u16)
}

fn update(h: HANDLE, kind: u16, id: u16, data: &[u8]) -> Result<(), String> {
    // SAFETY: valid update handle; data outlives the call (it is copied).
    unsafe {
        UpdateResourceW(
            h,
            int_resource(kind),
            int_resource(id),
            LANG_EN_US,
            Some(data.as_ptr() as *const core::ffi::c_void),
            data.len() as u32,
        )
    }
    .map_err(|e| format!("UpdateResource({kind}, {id}): {e}"))
}

/// Builds a VS_VERSIONINFO block.
fn version_info(version: &str) -> Vec<u8> {
    let parts: Vec<u16> =
        version.split('.').map(|p| p.parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(4).collect();
    let ms = (u32::from(parts[0]) << 16) | u32::from(parts[1]);
    let ls = (u32::from(parts[2]) << 16) | u32::from(parts[3]);

    fn wide(s: &str) -> Vec<u8> {
        s.encode_utf16().chain(std::iter::once(0)).flat_map(|c| c.to_le_bytes()).collect()
    }
    fn pad(v: &mut Vec<u8>) {
        while !v.len().is_multiple_of(4) {
            v.push(0);
        }
    }
    // Generic node: wLength, wValueLength, wType, szKey, padding, value, padding, children.
    fn node(key: &str, value: &[u8], value_len_units: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
        let mut v = vec![0u8; 6];
        v.extend_from_slice(&wide(key));
        pad(&mut v);
        v.extend_from_slice(value);
        for c in children {
            pad(&mut v);
            v.extend_from_slice(c);
        }
        let len = v.len() as u16;
        v[0..2].copy_from_slice(&len.to_le_bytes());
        v[2..4].copy_from_slice(&value_len_units.to_le_bytes());
        v[4..6].copy_from_slice(&u16::from(text).to_le_bytes());
        v
    }
    let string = |k: &str, val: &str| {
        let w = wide(val);
        node(k, &w, (w.len() / 2) as u16, true, &[])
    };
    let mut fixed = Vec::new();
    for v in [
        0xFEEF_04BDu32, // signature
        0x0001_0000,    // struct version
        ms,
        ls,
        ms,
        ls,
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&v.to_le_bytes());
    }
    let strings = [
        string("CompanyName", "MyClicker contributors"),
        string("FileDescription", "MyClicker"),
        string("FileVersion", version),
        string("InternalName", "MyClicker"),
        string("LegalCopyright", "MIT License. Copyright (c) MyClicker contributors"),
        string("OriginalFilename", "MyClicker.exe"),
        string("ProductName", "MyClicker"),
        string("ProductVersion", version),
    ];
    let table = node("040904b0", &[], 0, true, &strings);
    let sfi = node("StringFileInfo", &[], 0, true, &[table]);
    let translation = 0x04B0_0409u32.to_le_bytes();
    let var = node("Translation", &translation, 4, false, &[]);
    let vfi = node("VarFileInfo", &[], 0, true, &[var]);
    node("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[sfi, vfi])
}

/// Embeds resources into `exe` in place.
pub fn embed(exe: &Path, assets: &Path, version: &str) -> Result<(), String> {
    let ico = std::fs::read(assets.join("myclicker.ico")).map_err(|e| format!("icon: {e}"))?;
    let images = parse_ico(&ico).ok_or("invalid assets/myclicker.ico")?;
    let manifest = std::fs::read(assets.join("myclicker.manifest")).map_err(|e| format!("manifest: {e}"))?;
    // LF only, so the embedded bytes do not depend on git's line-ending settings.
    let manifest = crate::text_lf(&manifest);

    let path = HSTRING::from(exe.as_os_str());
    // SAFETY: valid path; handle is closed by EndUpdateResource below.
    let h = unsafe { BeginUpdateResourceW(&path, false) }.map_err(|e| format!("BeginUpdateResource: {e}"))?;
    let result = (|| {
        let mut group = Vec::new();
        group.extend_from_slice(&0u16.to_le_bytes());
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&(images.len() as u16).to_le_bytes());
        for (i, (size, data)) in images.iter().enumerate() {
            let id = (i + 1) as u16;
            update(h, RT_ICON, id, data)?;
            let dim = if *size >= 256 { 0 } else { *size as u8 };
            group.extend_from_slice(&[dim, dim, 0, 0]);
            group.extend_from_slice(&1u16.to_le_bytes());
            group.extend_from_slice(&32u16.to_le_bytes());
            group.extend_from_slice(&(data.len() as u32).to_le_bytes());
            group.extend_from_slice(&id.to_le_bytes());
        }
        update(h, RT_GROUP_ICON, 1, &group)?;
        update(h, RT_MANIFEST, 1, &manifest)?;
        update(h, RT_VERSION, 1, &version_info(version))?;
        Ok::<(), String>(())
    })();
    // SAFETY: commit only if every update succeeded; discard otherwise.
    unsafe { EndUpdateResourceW(h, result.is_err()) }.map_err(|e| format!("EndUpdateResource: {e}"))?;
    result
}
