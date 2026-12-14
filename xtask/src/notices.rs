//! `cargo xtask notices`: writes `THIRD_PARTY_NOTICES.txt` with the licence
//! texts of every crate compiled into `MyClicker.exe` (and, listed apart, the
//! code generators used only while building). `--check` fails instead of
//! writing if the file is out of date, so CI catches a dependency change
//! that wasn't followed by a refresh.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

/// The release target; dependency resolution is filtered to it.
const TARGET: &str = "x86_64-pc-windows-msvc";

const MIT_BODY: &str = "\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.";

struct Crate {
    name: String,
    version: String,
    /// The licence MyClicker uses it under (one choice for dual licences).
    licence: String,
    repository: String,
    build_only: bool,
    /// Licence texts: (title, text).
    texts: Vec<(String, String)>,
}

fn normalize(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_string()
}

/// For "A OR B" licences, use MIT where offered; otherwise the expression as is.
fn elected(expr: &str) -> String {
    let e = expr.replace(['(', ')'], "");
    if let Some((choice, rest)) = e.split_once(" AND ") {
        let choice = if choice.split(" OR ").any(|l| l.trim() == "MIT") { "MIT" } else { choice.trim() };
        return format!("{choice} AND {}", rest.trim());
    }
    if e.split(" OR ").any(|l| l.trim() == "MIT") { "MIT".into() } else { e.trim().to_string() }
}

fn licence_files(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let up = name.to_ascii_uppercase();
            if ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"].iter().any(|p| up.starts_with(p))
                && let Ok(text) = fs::read_to_string(e.path())
            {
                out.insert(up, normalize(&text));
            }
        }
    }
    out
}

/// Picks the texts that the elected licence requires.
fn texts_for(c: &Value, licence: &str, files: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let mut texts = Vec::new();
    let find = |keys: &[&str]| files.iter().find(|(k, _)| keys.iter().any(|w| k.contains(w))).map(|(_, v)| v.clone());
    for part in licence.split(" AND ") {
        let part = part.trim();
        let text = match part {
            "MIT" => find(&["MIT"]).or_else(|| files.get("LICENSE").cloned()).unwrap_or_else(|| {
                let authors: Vec<String> = c["authors"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a.as_str())
                    .map(|a| a.split(" <").next().unwrap_or(a).trim().to_string())
                    .collect();
                format!(
                    "(The crate package includes no licence file; this is the standard MIT text with the\n\
                     authors named in its metadata.)\n\nCopyright (c) {}\n\n{MIT_BODY}",
                    authors.join(", ")
                )
            }),
            "Unicode-3.0" => find(&["UNICODE"]).unwrap_or_default(),
            _ => find(&[]).or_else(|| files.get("LICENSE").cloned()).unwrap_or_default(),
        };
        texts.push((part.to_string(), text));
    }
    texts
}

fn collect() -> Result<Vec<Crate>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .current_dir(super::root())
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let m: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let packages: BTreeMap<&str, &Value> =
        m["packages"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
    let nodes: BTreeMap<&str, &Value> =
        m["resolve"]["nodes"].as_array().into_iter().flatten().filter_map(|n| Some((n["id"].as_str()?, n))).collect();
    let root = packages.values().find(|p| p["name"] == "myclicker").ok_or("package myclicker not found")?;
    let is_proc_macro = |p: &Value| {
        p["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == "proc-macro")))
    };

    // Walk normal dependencies. Anything reached only through a proc-macro
    // crate runs at build time and isn't part of the executable.
    let mut shipped = BTreeSet::new();
    let mut build = BTreeSet::new();
    let mut stack = vec![(root["id"].as_str().unwrap_or_default(), false)];
    while let Some((id, via_macro)) = stack.pop() {
        let set = if via_macro { &mut build } else { &mut shipped };
        if !set.insert(id) {
            continue;
        }
        let Some(node) = nodes.get(id) else { continue };
        for d in node["deps"].as_array().into_iter().flatten() {
            let normal = d["dep_kinds"].as_array().into_iter().flatten().any(|k| k["kind"].is_null());
            if normal && let Some(pkg) = d["pkg"].as_str() {
                let macro_dep = packages.get(pkg).is_some_and(|p| is_proc_macro(p));
                stack.push((pkg, via_macro || macro_dep));
            }
        }
    }
    let mut crates = Vec::new();
    for (id, p) in &packages {
        if p["source"].is_null() {
            continue; // workspace crates: MyClicker's own licence
        }
        let (in_exe, in_build) = (shipped.contains(id), build.contains(id));
        if !in_exe && !in_build {
            continue;
        }
        let dir = Path::new(p["manifest_path"].as_str().unwrap_or_default()).parent().unwrap_or(Path::new("."));
        let licence = elected(p["license"].as_str().unwrap_or("unknown"));
        let files = licence_files(dir);
        let texts = texts_for(p, &licence, &files);
        if texts.iter().any(|(_, t)| t.is_empty()) {
            return Err(format!("no licence text found for {} {} ({licence})", p["name"], p["version"]));
        }
        crates.push(Crate {
            name: p["name"].as_str().unwrap_or_default().into(),
            version: p["version"].as_str().unwrap_or_default().into(),
            licence,
            repository: p["repository"].as_str().unwrap_or_default().into(),
            build_only: !in_exe,
            texts,
        });
    }
    crates.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(crates)
}

fn render(crates: &[Crate]) -> String {
    let rule = "-".repeat(78);
    let mut s = String::new();
    s.push_str("THIRD-PARTY SOFTWARE NOTICES FOR MYCLICKER\n\n");
    s.push_str(
        "MyClicker is released under the MIT License (LICENSE.txt). It is built from the\n\
         open-source components below. Where a component offers a choice of licences,\n\
         MyClicker uses it under the one shown. Generated by `cargo xtask notices` from\n\
         Cargo.lock for the x86_64-pc-windows-msvc target.\n\n",
    );
    for (title, build_only) in [
        ("Compiled into MyClicker.exe", false),
        ("Used only while building (code generators, not part of MyClicker.exe)", true),
    ] {
        s.push_str(&format!("{title}:\n\n"));
        for c in crates.iter().filter(|c| c.build_only == build_only) {
            s.push_str(&format!("  {} {} ({})  {}\n", c.name, c.version, c.licence, c.repository));
        }
        s.push('\n');
    }
    s.push_str(
        "Also compiled into MyClicker.exe:\n\n\
         \x20 The Rust standard library, used under the MIT License (it is offered under\n\
         \x20 MIT or Apache-2.0). Copyright (c) The Rust Project Developers. Its full\n\
         \x20 copyright notices are at https://github.com/rust-lang/rust/blob/master/COPYRIGHT\n\n\
         \x20 The Microsoft Visual C++ runtime, linked statically in release builds, as\n\
         \x20 permitted by the Visual Studio licence terms for distributable code.\n\n",
    );
    s.push_str(&format!("{rule}\nLICENCE TEXTS\n{rule}\n"));
    // Identical texts are printed once, with every component that uses them.
    let mut groups: Vec<(String, String, Vec<String>)> = Vec::new();
    for c in crates {
        for (title, text) in &c.texts {
            let who = format!("{} {}", c.name, c.version);
            match groups.iter_mut().find(|(t, x, _)| t == title && x == text) {
                Some(g) => g.2.push(who),
                None => groups.push((title.clone(), text.clone(), vec![who])),
            }
        }
    }
    for (title, text, who) in groups {
        s.push_str(&format!("\n{title}: {}\n\n{text}\n\n{rule}\n", who.join(", ")));
    }
    s
}

pub fn run(args: &[String]) -> Result<(), String> {
    let check = args.iter().any(|a| a == "--check");
    let text = render(&collect()?);
    let path = super::root().join("THIRD_PARTY_NOTICES.txt");
    if check {
        let current = fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        if current != text {
            return Err("THIRD_PARTY_NOTICES.txt is out of date; run `cargo xtask notices`".into());
        }
        println!("THIRD_PARTY_NOTICES.txt is up to date");
        return Ok(());
    }
    fs::write(&path, &text).map_err(|e| e.to_string())?;
    println!("wrote {} ({} bytes)", path.display(), text.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::elected;

    #[test]
    fn elects_mit_from_dual_licences() {
        assert_eq!(elected("MIT OR Apache-2.0"), "MIT");
        assert_eq!(elected("Apache-2.0 OR MIT"), "MIT");
        assert_eq!(elected("Unlicense OR MIT"), "MIT");
        assert_eq!(elected("(MIT OR Apache-2.0) AND Unicode-3.0"), "MIT AND Unicode-3.0");
        assert_eq!(elected("Zlib"), "Zlib");
    }
}
