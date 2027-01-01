//! The settings file and profile import/export.
//!
//! Everything read from disk is treated as untrusted: size-limited, parsed by
//! `serde_json` into typed structures, then range-checked. The app's own
//! settings file is repaired where possible; imported files are all-or-nothing.

use crate::hotkey::{Hotkey, HotkeyRole};
use crate::profiles::{MAX_PROFILES, Profile, ProfileSet, clean_name};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Current settings schema version.
pub const SCHEMA: u32 = 1;
/// Largest settings or import file accepted.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// File-kind marker written to exported profile files.
pub const EXPORT_KIND: &str = "myclicker-profiles";

/// Theme choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// Follow Windows' app mode.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl ThemePreference {
    /// All choices in display order.
    pub const ALL: [ThemePreference; 3] = [ThemePreference::System, ThemePreference::Light, ThemePreference::Dark];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            ThemePreference::System => "System",
            ThemePreference::Light => "Light",
            ThemePreference::Dark => "Dark",
        }
    }
}

/// Global shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeySettings {
    /// Start/stop toggle; `None` when the user cleared it.
    pub start_stop: Option<Hotkey>,
    /// Emergency stop; always set.
    pub emergency_stop: Hotkey,
    /// Click only while the start/stop shortcut is held down, instead of
    /// starting and stopping with one press each.
    pub hold: bool,
}

impl HotkeySettings {
    /// The key to hold, if hold-to-click is on and the shortcut allows it.
    pub fn hold_key(&self) -> Option<Hotkey> {
        self.start_stop.filter(|h| self.hold && h.can_hold())
    }
}

impl Default for HotkeySettings {
    fn default() -> Self {
        HotkeySettings {
            start_stop: Some(Hotkey::DEFAULT_START_STOP),
            emergency_stop: Hotkey::DEFAULT_EMERGENCY,
            hold: false,
        }
    }
}

/// Window and shell behaviour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowSettings {
    /// Closing the window keeps MyClicker running in the notification area.
    pub close_to_tray: bool,
    /// Keep the window above other windows.
    pub always_on_top: bool,
    /// The Advanced section is expanded.
    pub advanced_open: bool,
    /// Last window position (physical pixels), restored if still on a display.
    pub x: Option<i32>,
    /// See `x`.
    pub y: Option<i32>,
}

/// Everything MyClicker remembers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// Profiles and the active one.
    pub profiles: ProfileSet,
    /// Shortcuts.
    pub hotkeys: HotkeySettings,
    /// Theme.
    pub theme: ThemePreference,
    /// Window behaviour.
    pub window: WindowSettings,
}

// ---- wire format -----------------------------------------------------------

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSettings {
    schema: u32,
    #[serde(default)]
    active_profile: String,
    #[serde(default)]
    profiles: Vec<Profile>,
    #[serde(default)]
    hotkeys: WireHotkeys,
    #[serde(default)]
    appearance: WireAppearance,
    #[serde(default)]
    window: WindowSettings,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct WireHotkeys {
    /// Kept as text so one bad shortcut does not discard the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_stop: Option<String>,
    #[serde(default)]
    start_stop_cleared: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    emergency_stop: Option<String>,
    #[serde(default)]
    hold: bool,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct WireAppearance {
    #[serde(default)]
    theme: ThemePreference,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireExport {
    schema: u32,
    kind: String,
    profiles: Vec<Profile>,
}

/// A problem with the settings file that was fixed while loading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Repair {
    /// Profile names or the profile list had to be fixed.
    Profiles,
    /// A profile had out-of-range values and was reset to defaults.
    ProfileReset(String),
    /// A shortcut was invalid and was reset to its default.
    Hotkey(HotkeyRole),
    /// The file was written by a newer MyClicker.
    NewerSchema(u32),
}

impl fmt::Display for Repair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Repair::Profiles => write!(f, "Some profile names were fixed"),
            Repair::ProfileReset(n) => write!(f, "Profile \"{n}\" had invalid values and was reset"),
            Repair::Hotkey(r) => write!(f, "The {} shortcut was invalid and was reset", r.label().to_lowercase()),
            Repair::NewerSchema(v) => write!(f, "Settings came from a newer MyClicker (format {v})"),
        }
    }
}

/// Why a settings or import file could not be used.
#[derive(Debug)]
pub enum FileError {
    /// Reading or writing failed.
    Io(io::Error),
    /// Larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// Not valid JSON for this format.
    Format(String),
    /// Parsed, but not a MyClicker profile file.
    WrongKind,
    /// The file has no profiles.
    NoProfiles,
    /// More profiles than can be kept.
    TooManyProfiles,
    /// A profile has an invalid name or values.
    InvalidProfile {
        /// The profile's name as written in the file.
        name: String,
        /// What is wrong.
        reason: String,
    },
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "{e}"),
            FileError::TooLarge => write!(f, "The file is larger than 1 MB"),
            FileError::Format(e) => write!(f, "The file is not valid: {e}"),
            FileError::WrongKind => write!(f, "This is not a MyClicker profile file"),
            FileError::NoProfiles => write!(f, "The file contains no profiles"),
            FileError::TooManyProfiles => write!(f, "The file contains more than {MAX_PROFILES} profiles"),
            FileError::InvalidProfile { name, reason } => write!(f, "Profile \"{name}\": {reason}"),
        }
    }
}

impl std::error::Error for FileError {}

impl From<io::Error> for FileError {
    fn from(e: io::Error) -> Self {
        FileError::Io(e)
    }
}

impl Settings {
    /// Serializes to pretty JSON.
    pub fn to_json(&self) -> String {
        let wire = WireSettings {
            schema: SCHEMA,
            active_profile: self.profiles.active().name.clone(),
            profiles: self.profiles.all().to_vec(),
            hotkeys: WireHotkeys {
                start_stop: self.hotkeys.start_stop.map(|h| h.config_string()),
                start_stop_cleared: self.hotkeys.start_stop.is_none(),
                emergency_stop: Some(self.hotkeys.emergency_stop.config_string()),
                hold: self.hotkeys.hold,
            },
            appearance: WireAppearance { theme: self.theme },
            window: self.window,
        };
        // Serializing plain data structures cannot fail.
        serde_json::to_string_pretty(&wire).unwrap_or_default()
    }

    /// Parses the app's own settings file, repairing what it can.
    pub fn from_json(text: &str) -> Result<(Settings, Vec<Repair>), FileError> {
        if text.len() as u64 > MAX_FILE_BYTES {
            return Err(FileError::TooLarge);
        }
        let wire: WireSettings = serde_json::from_str(text).map_err(|e| FileError::Format(e.to_string()))?;
        let mut repairs = Vec::new();
        if wire.schema > SCHEMA {
            repairs.push(Repair::NewerSchema(wire.schema));
        }
        let mut profiles = wire.profiles;
        for p in &mut profiles {
            if !p.click.range_issues().is_empty() {
                repairs.push(Repair::ProfileReset(p.name.clone()));
                p.click = Default::default();
            }
        }
        let (profiles, fixed) = ProfileSet::from_loaded(profiles, &wire.active_profile);
        if fixed {
            repairs.push(Repair::Profiles);
        }

        let defaults = HotkeySettings::default();
        let parse = |s: &Option<String>| s.as_deref().map(Hotkey::parse);
        let emergency = match parse(&wire.hotkeys.emergency_stop) {
            None => defaults.emergency_stop,
            Some(Ok(h)) if h.validate(HotkeyRole::EmergencyStop, None).is_ok() => h,
            Some(_) => {
                repairs.push(Repair::Hotkey(HotkeyRole::EmergencyStop));
                defaults.emergency_stop
            }
        };
        let start_stop = if wire.hotkeys.start_stop_cleared {
            None
        } else {
            match parse(&wire.hotkeys.start_stop) {
                None => defaults.start_stop,
                Some(Ok(h)) if h.validate(HotkeyRole::StartStop, Some(emergency)).is_ok() => Some(h),
                Some(_) => {
                    repairs.push(Repair::Hotkey(HotkeyRole::StartStop));
                    // Fall back to the default unless it collides with the emergency key.
                    defaults.start_stop.filter(|d| *d != emergency)
                }
            }
        };
        Ok((
            Settings {
                profiles,
                hotkeys: HotkeySettings {
                    start_stop,
                    emergency_stop: emergency,
                    // Meaningless with a shortcut that cannot be held.
                    hold: wire.hotkeys.hold && start_stop.is_some_and(|h| h.can_hold()),
                },
                theme: wire.appearance.theme,
                window: wire.window,
            },
            repairs,
        ))
    }
}

/// Serializes profiles for export.
pub fn export_profiles(profiles: &[Profile]) -> String {
    let wire = WireExport { schema: SCHEMA, kind: EXPORT_KIND.to_string(), profiles: profiles.to_vec() };
    serde_json::to_string_pretty(&wire).unwrap_or_default()
}

/// Parses an exported profile file (or a full settings file) strictly.
///
/// Every profile must be valid; nothing is imported otherwise.
pub fn import_profiles(text: &str) -> Result<Vec<Profile>, FileError> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(FileError::TooLarge);
    }
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| FileError::Format(e.to_string()))?;
    let obj = value.as_object().ok_or(FileError::WrongKind)?;
    let kind_ok = match obj.get("kind") {
        Some(k) => k.as_str() == Some(EXPORT_KIND),
        // A full settings file is accepted too: it has a schema and profiles.
        None => obj.contains_key("schema") && obj.contains_key("profiles"),
    };
    if !kind_ok {
        return Err(FileError::WrongKind);
    }
    let raw = obj.get("profiles").and_then(|p| p.as_array()).ok_or(FileError::WrongKind)?;
    if raw.is_empty() {
        return Err(FileError::NoProfiles);
    }
    if raw.len() > MAX_PROFILES {
        return Err(FileError::TooManyProfiles);
    }
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let shown_name =
            item.get("name").and_then(|n| n.as_str()).unwrap_or("(unnamed)").chars().take(60).collect::<String>();
        let p: Profile = serde_json::from_value(item.clone())
            .map_err(|e| FileError::InvalidProfile { name: shown_name.clone(), reason: e.to_string() })?;
        clean_name(&p.name)
            .map_err(|e| FileError::InvalidProfile { name: shown_name.clone(), reason: e.to_string() })?;
        if let Some(issue) = p.click.range_issues().into_iter().next() {
            return Err(FileError::InvalidProfile { name: shown_name, reason: issue.to_string() });
        }
        out.push(p);
    }
    Ok(out)
}

/// Reads a file with a size limit.
pub fn read_limited(path: &Path) -> Result<String, FileError> {
    let meta = fs::metadata(path)?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(FileError::TooLarge);
    }
    let bytes = fs::read(path)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(FileError::TooLarge);
    }
    // Tolerate a UTF-8 byte order mark written by some editors.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    String::from_utf8(bytes.to_vec()).map_err(|_| FileError::Format("not UTF-8 text".into()))
}

/// Writes a file so that a crash or power loss leaves either the old or the
/// new contents, never a mix: write a temporary file, flush it to disk, then
/// rename it over the target.
pub fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Result of loading the settings file.
#[derive(Debug)]
pub enum LoadOutcome {
    /// No file yet (first run).
    FirstRun(Settings),
    /// Loaded, possibly with repairs.
    Loaded(Settings, Vec<Repair>),
    /// The file's contents were unusable. It was moved to `backup` and
    /// defaults are used; saving over the original name is safe.
    Reset {
        /// Defaults.
        settings: Settings,
        /// Where the unusable file now is.
        backup: PathBuf,
        /// What was wrong.
        error: String,
    },
    /// The file exists but couldn't be read, or couldn't be kept safe before
    /// this version would overwrite it (for example another program has it
    /// open). `settings` are usable for this session, but the caller must not
    /// save over the file: doing so could destroy the user's real settings.
    Protected {
        /// Defaults, or the loaded settings when only keeping a copy failed.
        settings: Settings,
        /// Repairs made while loading, if the file could be read.
        repairs: Vec<Repair>,
        /// Why saving is disabled.
        error: String,
    },
}

/// Loads `path`, falling back to defaults safely.
///
/// Only a file whose *contents* are invalid is replaced: it is first renamed
/// aside. A file that can't be read (sharing violation, access denied) or
/// can't be renamed or copied aside yields [`LoadOutcome::Protected`], so a
/// temporary problem never turns into lost settings.
///
/// `stamp` makes backup names unique (e.g. a Unix timestamp).
pub fn load(path: &Path, stamp: u64) -> LoadOutcome {
    match fs::metadata(path) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return LoadOutcome::FirstRun(Settings::default()),
        Err(e) => return protected(Settings::default(), Vec::new(), e.to_string()),
    }
    let result = read_limited(path).and_then(|text| Settings::from_json(&text));
    match result {
        Ok((settings, repairs)) => {
            if repairs.iter().any(|r| matches!(r, Repair::NewerSchema(_))) {
                // Keep the newer file intact before this version overwrites it.
                let backup = path.with_extension(format!("newer-{stamp}.json"));
                if let Err(e) = fs::copy(path, &backup) {
                    return protected(settings, repairs, format!("a copy of the newer settings couldn't be kept: {e}"));
                }
            }
            LoadOutcome::Loaded(settings, repairs)
        }
        // Reading failed: the contents are unknown, so leave the file alone.
        Err(e @ FileError::Io(_)) => protected(Settings::default(), Vec::new(), e.to_string()),
        Err(e) => {
            let backup = path.with_extension(format!("invalid-{stamp}.json"));
            match fs::rename(path, &backup) {
                Ok(()) => LoadOutcome::Reset { settings: Settings::default(), backup, error: e.to_string() },
                Err(re) => protected(Settings::default(), Vec::new(), format!("{e}; it couldn't be moved aside: {re}")),
            }
        }
    }
}

fn protected(settings: Settings, repairs: Vec<Repair>, error: String) -> LoadOutcome {
    LoadOutcome::Protected { settings, repairs, error }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{LocationMode, MouseButton};
    use crate::units::{IntervalSpec, IntervalUnit, Milli};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "myclicker-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample() -> Settings {
        let mut s = Settings::default();
        s.profiles.create(Some("Fast")).unwrap();
        let c = s.profiles.active_click_mut();
        c.interval = IntervalSpec::new(Milli(12_500), IntervalUnit::ClicksPerSecond);
        c.button = MouseButton::Right;
        c.location.mode = LocationMode::Fixed;
        c.location.x = -1280;
        c.location.y = 400;
        s.hotkeys.start_stop = Some(Hotkey::parse("Ctrl+Alt+F8").unwrap());
        s.theme = ThemePreference::Dark;
        s.window.always_on_top = true;
        s.window.x = Some(-100);
        s
    }

    #[test]
    fn settings_round_trip() {
        let s = sample();
        let json = s.to_json();
        let (back, repairs) = Settings::from_json(&json).unwrap();
        assert!(repairs.is_empty(), "{repairs:?}");
        assert_eq!(back, s);
        assert!(json.contains("\"schema\": 1"));
        assert!(json.contains("\"startStop\": \"Ctrl+Alt+F8\""));
    }

    /// A settings file saved by MyClicker 0.1.0 (one profile renamed).
    #[test]
    fn settings_of_0_1_0_carry_over() {
        let (s, repairs) =
            Settings::from_json(include_str!("../../../installer/testdata/settings-0.1.0.json")).unwrap();
        assert!(repairs.is_empty(), "{repairs:?}");
        assert_eq!(s.profiles.active().name, "Kept profile");
        assert!(s.window.always_on_top && !s.hotkeys.hold);
    }

    #[test]
    fn hold_mode_is_remembered_where_it_makes_sense() {
        // Files written before hold mode existed.
        let old = Settings::default().to_json().replace("\"hold\": false", "\"unknown\": 1");
        assert!(!old.contains("hold\""));
        assert!(!Settings::from_json(&old).unwrap().0.hotkeys.hold);

        let mut s = Settings::default();
        s.hotkeys.hold = true;
        let (back, repairs) = Settings::from_json(&s.to_json()).unwrap();
        assert_eq!((&back, repairs.len()), (&s, 0));
        assert_eq!(back.hotkeys.hold_key(), s.hotkeys.start_stop);

        // A shortcut that cannot be held, or none.
        for key in [Some(Hotkey::parse("Ctrl+Alt+S").unwrap()), None] {
            s.hotkeys.start_stop = key;
            assert_eq!(s.hotkeys.hold_key(), None);
            let (back, _) = Settings::from_json(&s.to_json()).unwrap();
            assert_eq!((back.hotkeys.start_stop, back.hotkeys.hold), (key, false));
        }
    }

    #[test]
    fn cleared_start_stop_survives() {
        let mut s = Settings::default();
        s.hotkeys.start_stop = None;
        let (back, _) = Settings::from_json(&s.to_json()).unwrap();
        assert_eq!(back.hotkeys.start_stop, None);
    }

    #[test]
    fn repairs_bad_values_instead_of_discarding() {
        let text = r#"{
            "schema": 1,
            "activeProfile": "B",
            "profiles": [
                {"name": "A", "interval": {"value": 0, "unit": "ms"}},
                {"name": "B", "button": "middle"}
            ],
            "hotkeys": {"startStop": "Ctrl+C", "emergencyStop": "Banana"}
        }"#;
        let (s, repairs) = Settings::from_json(text).unwrap();
        assert!(repairs.contains(&Repair::ProfileReset("A".into())));
        assert!(repairs.contains(&Repair::Hotkey(HotkeyRole::StartStop)));
        assert!(repairs.contains(&Repair::Hotkey(HotkeyRole::EmergencyStop)));
        assert_eq!(s.profiles.active().name, "B");
        assert_eq!(s.profiles.active().click.button, MouseButton::Middle);
        assert_eq!(s.profiles.all()[0].click.interval, IntervalSpec::default());
        assert_eq!(s.hotkeys, HotkeySettings::default());
    }

    #[test]
    fn rejects_non_settings() {
        assert!(matches!(Settings::from_json("not json"), Err(FileError::Format(_))));
        assert!(matches!(Settings::from_json("[]"), Err(FileError::Format(_))));
        assert!(matches!(Settings::from_json("{}"), Err(FileError::Format(_)))); // schema required
        let huge = " ".repeat(MAX_FILE_BYTES as usize + 1);
        assert!(matches!(Settings::from_json(&huge), Err(FileError::TooLarge)));
    }

    #[test]
    fn newer_schema_is_flagged() {
        let (_, repairs) = Settings::from_json(r#"{"schema": 7, "profiles": [{"name":"X"}]}"#).unwrap();
        assert!(repairs.contains(&Repair::NewerSchema(7)));
    }

    #[test]
    fn export_import_round_trip() {
        let s = sample();
        let text = export_profiles(s.profiles.all());
        let back = import_profiles(&text).unwrap();
        assert_eq!(back, s.profiles.all());
        // Full settings files import too.
        assert_eq!(import_profiles(&s.to_json()).unwrap(), s.profiles.all());
    }

    #[test]
    fn import_is_strict() {
        let bad = |t: &str| import_profiles(t).unwrap_err();
        assert!(matches!(bad("{"), FileError::Format(_)));
        assert!(matches!(bad("[]"), FileError::WrongKind));
        assert!(matches!(bad(r#"{"kind":"other","profiles":[]}"#), FileError::WrongKind));
        assert!(matches!(bad(r#"{"kind":"myclicker-profiles","profiles":[]}"#), FileError::NoProfiles));
        assert!(matches!(
            bad(r#"{"kind":"myclicker-profiles","profiles":[{"name":"X","interval":{"value":0,"unit":"ms"}}]}"#),
            FileError::InvalidProfile { .. }
        ));
        assert!(matches!(
            bad(r#"{"kind":"myclicker-profiles","profiles":[{"name":"  "}]}"#),
            FileError::InvalidProfile { .. }
        ));
        assert!(matches!(
            bad(r#"{"kind":"myclicker-profiles","profiles":[{"name":"X","button":"thumb"}]}"#),
            FileError::InvalidProfile { .. }
        ));
        let many: Vec<String> = (0..=MAX_PROFILES).map(|i| format!(r#"{{"name":"P{i}"}}"#)).collect();
        let text = format!(r#"{{"kind":"myclicker-profiles","profiles":[{}]}}"#, many.join(","));
        assert!(matches!(bad(&text), FileError::TooManyProfiles));
    }

    #[test]
    fn load_missing_corrupt_and_valid_files() {
        let dir = temp_dir("load");
        let path = dir.join("settings.json");
        assert!(matches!(load(&path, 1), LoadOutcome::FirstRun(_)));

        fs::write(&path, "{ definitely not json").unwrap();
        match load(&path, 42) {
            LoadOutcome::Reset { backup: b, .. } => {
                assert!(b.exists());
                assert!(!path.exists());
                assert!(b.to_string_lossy().contains("invalid-42"));
            }
            other => panic!("unexpected {other:?}"),
        }

        let s = sample();
        write_atomic(&path, &s.to_json()).unwrap();
        match load(&path, 43) {
            LoadOutcome::Loaded(loaded, repairs) => {
                assert_eq!(loaded, s);
                assert!(repairs.is_empty());
            }
            other => panic!("unexpected {other:?}"),
        }
        // BOM tolerated.
        let mut with_bom = b"\xEF\xBB\xBF".to_vec();
        with_bom.extend_from_slice(s.to_json().as_bytes());
        fs::write(&path, with_bom).unwrap();
        assert!(matches!(load(&path, 44), LoadOutcome::Loaded(..)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_temp() {
        let dir = temp_dir("atomic");
        let path = dir.join("nested").join("settings.json");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        assert!(!path.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unreadable_settings_are_protected_not_replaced() {
        // A folder where the file should be: reading fails with an I/O error.
        let dir = temp_dir("unreadable");
        let path = dir.join("settings.json");
        fs::create_dir_all(&path).unwrap();
        match load(&path, 7) {
            LoadOutcome::Protected { settings, repairs, .. } => {
                assert_eq!(settings, Settings::default());
                assert!(repairs.is_empty());
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(path.is_dir(), "an unreadable entry must not be moved");
        assert!(!dir.join("settings.invalid-7.json").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn newer_settings_are_protected_when_no_copy_can_be_kept() {
        let dir = temp_dir("newer");
        let path = dir.join("settings.json");
        let text = sample().to_json().replacen("\"schema\": 1", "\"schema\": 9", 1);
        assert!(text.contains("\"schema\": 9"));
        fs::write(&path, &text).unwrap();
        // Something already occupies the copy's name, so the copy fails.
        fs::create_dir_all(dir.join("settings.newer-5.json")).unwrap();
        match load(&path, 5) {
            LoadOutcome::Protected { settings, repairs, .. } => {
                assert_eq!(settings.profiles.all().len(), sample().profiles.all().len());
                assert!(repairs.contains(&Repair::NewerSchema(9)));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        // With the name free, the copy is kept and loading proceeds normally.
        match load(&path, 6) {
            LoadOutcome::Loaded(_, repairs) => assert!(repairs.contains(&Repair::NewerSchema(9))),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(fs::read_to_string(dir.join("settings.newer-6.json")).unwrap(), text);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn locked_settings_are_protected_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = temp_dir("locked");
        let path = dir.join("settings.json");

        // Another program holds the file open with no sharing: reading fails.
        let s = sample();
        fs::write(&path, s.to_json()).unwrap();
        {
            let _lock = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            assert!(matches!(load(&path, 8), LoadOutcome::Protected { .. }));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), s.to_json());

        // Invalid contents, but the file can't be renamed (no delete sharing):
        // it must stay where it is rather than be overwritten later.
        fs::write(&path, "{ not json").unwrap();
        {
            const FILE_SHARE_READ: u32 = 1;
            let _lock = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).unwrap();
            assert!(matches!(load(&path, 9), LoadOutcome::Protected { .. }));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ not json");
        assert!(!dir.join("settings.invalid-9.json").exists());
        let _ = fs::remove_dir_all(dir);
    }
}
