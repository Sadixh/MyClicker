//! Global shortcut model: parsing, display names and safety rules.
//!
//! Key codes are Windows virtual-key codes. They are plain numbers here so the
//! rules can be tested on any platform.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Modifier keys held with a shortcut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(u8);

impl Mods {
    /// No modifiers.
    pub const NONE: Mods = Mods(0);
    /// Ctrl.
    pub const CTRL: Mods = Mods(1);
    /// Alt.
    pub const ALT: Mods = Mods(2);
    /// Shift.
    pub const SHIFT: Mods = Mods(4);
    /// Windows logo key.
    pub const WIN: Mods = Mods(8);

    /// True when every modifier in `other` is held.
    pub const fn contains(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    /// Union.
    pub const fn with(self, other: Mods) -> Mods {
        Mods(self.0 | other.0)
    }

    /// True when no modifier is held.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Raw bits (Ctrl=1, Alt=2, Shift=4, Win=8).
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// From raw bits; unknown bits are dropped.
    pub const fn from_bits(bits: u8) -> Mods {
        Mods(bits & 0x0F)
    }
}

/// Windows virtual-key codes used by the rules below.
pub mod vk {
    #![allow(missing_docs)]
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const CLEAR: u16 = 0x0C;
    pub const RETURN: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const PAUSE: u16 = 0x13;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const SNAPSHOT: u16 = 0x2C;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;
    pub const KEY_0: u16 = 0x30;
    pub const KEY_9: u16 = 0x39;
    pub const KEY_A: u16 = 0x41;
    pub const KEY_Z: u16 = 0x5A;
    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    pub const APPS: u16 = 0x5D;
    pub const NUMPAD0: u16 = 0x60;
    pub const NUMPAD9: u16 = 0x69;
    pub const MULTIPLY: u16 = 0x6A;
    pub const ADD: u16 = 0x6B;
    pub const SUBTRACT: u16 = 0x6D;
    pub const DECIMAL: u16 = 0x6E;
    pub const DIVIDE: u16 = 0x6F;
    pub const F1: u16 = 0x70;
    pub const F5: u16 = 0x74;
    pub const F11: u16 = 0x7A;
    pub const F12: u16 = 0x7B;
    pub const F24: u16 = 0x87;
    pub const NUMLOCK: u16 = 0x90;
    pub const SCROLL: u16 = 0x91;
    pub const LSHIFT: u16 = 0xA0;
    pub const RMENU: u16 = 0xA5;
    pub const OEM_1: u16 = 0xBA;
    pub const OEM_PLUS: u16 = 0xBB;
    pub const OEM_COMMA: u16 = 0xBC;
    pub const OEM_MINUS: u16 = 0xBD;
    pub const OEM_PERIOD: u16 = 0xBE;
    pub const OEM_2: u16 = 0xBF;
    pub const OEM_3: u16 = 0xC0;
    pub const OEM_4: u16 = 0xDB;
    pub const OEM_5: u16 = 0xDC;
    pub const OEM_6: u16 = 0xDD;
    pub const OEM_7: u16 = 0xDE;
}

/// Stable config name and display label for every supported key.
fn key_names(code: u16) -> Option<(&'static str, &'static str)> {
    use vk::*;
    const F_NAMES: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16", "F17",
        "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V",
        "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    const NUM_NAMES: [&str; 10] = ["Num0", "Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9"];
    const NUM_LABELS: [&str; 10] =
        ["Num 0", "Num 1", "Num 2", "Num 3", "Num 4", "Num 5", "Num 6", "Num 7", "Num 8", "Num 9"];
    Some(match code {
        F1..=F24 => {
            let n = F_NAMES[usize::from(code - F1)];
            (n, n)
        }
        KEY_A..=KEY_Z => {
            let n = LETTERS[usize::from(code - KEY_A)];
            (n, n)
        }
        KEY_0..=KEY_9 => {
            let n = DIGITS[usize::from(code - KEY_0)];
            (n, n)
        }
        NUMPAD0..=NUMPAD9 => {
            let i = usize::from(code - NUMPAD0);
            (NUM_NAMES[i], NUM_LABELS[i])
        }
        BACK => ("Backspace", "Backspace"),
        TAB => ("Tab", "Tab"),
        RETURN => ("Enter", "Enter"),
        PAUSE => ("Pause", "Pause"),
        CAPITAL => ("CapsLock", "Caps Lock"),
        ESCAPE => ("Esc", "Esc"),
        SPACE => ("Space", "Space"),
        PRIOR => ("PageUp", "Page Up"),
        NEXT => ("PageDown", "Page Down"),
        END => ("End", "End"),
        HOME => ("Home", "Home"),
        LEFT => ("Left", "Left"),
        UP => ("Up", "Up"),
        RIGHT => ("Right", "Right"),
        DOWN => ("Down", "Down"),
        SNAPSHOT => ("PrintScreen", "Print Screen"),
        INSERT => ("Insert", "Insert"),
        DELETE => ("Delete", "Delete"),
        APPS => ("Menu", "Menu"),
        MULTIPLY => ("NumMultiply", "Num *"),
        ADD => ("NumAdd", "Num +"),
        SUBTRACT => ("NumSubtract", "Num -"),
        DECIMAL => ("NumDecimal", "Num ."),
        DIVIDE => ("NumDivide", "Num /"),
        NUMLOCK => ("NumLock", "Num Lock"),
        SCROLL => ("ScrollLock", "Scroll Lock"),
        OEM_1 => ("Semicolon", ";"),
        OEM_PLUS => ("Equals", "="),
        OEM_COMMA => ("Comma", ","),
        OEM_MINUS => ("Minus", "-"),
        OEM_PERIOD => ("Period", "."),
        OEM_2 => ("Slash", "/"),
        OEM_3 => ("Backquote", "`"),
        OEM_4 => ("LeftBracket", "["),
        OEM_5 => ("Backslash", "\\"),
        OEM_6 => ("RightBracket", "]"),
        OEM_7 => ("Quote", "'"),
        _ => return None,
    })
}

/// True for codes that are modifier keys themselves.
pub const fn is_modifier_key(code: u16) -> bool {
    matches!(code, vk::SHIFT | vk::CONTROL | vk::MENU | vk::LWIN | vk::RWIN | vk::LSHIFT..=vk::RMENU)
}

/// True for keys that type text or move a text caret. Registering one of
/// these globally without Ctrl or Alt would break typing in every app.
const fn is_typing_key(code: u16) -> bool {
    use vk::*;
    matches!(
        code,
        BACK | TAB | RETURN | SPACE | PRIOR | NEXT | END | HOME | LEFT | UP | RIGHT | DOWN
            | INSERT | DELETE | CLEAR | APPS
            | KEY_0..=KEY_9
            | KEY_A..=KEY_Z
            | NUMPAD0..=NUMPAD9
            | MULTIPLY | ADD | SUBTRACT | DECIMAL | DIVIDE
            | OEM_1..=OEM_3
            | OEM_4..=OEM_7
    )
}

/// A global keyboard shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    /// Held modifiers.
    pub mods: Mods,
    /// Windows virtual-key code of the main key.
    pub key: u16,
}

/// What a shortcut is used for; the rules differ slightly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyRole {
    /// Starts and stops automation. Registered whenever MyClicker runs.
    StartStop,
    /// Stops automation immediately. Registered only while automation is active.
    EmergencyStop,
}

impl HotkeyRole {
    /// Display name.
    pub const fn label(self) -> &'static str {
        match self {
            HotkeyRole::StartStop => "Start/stop",
            HotkeyRole::EmergencyStop => "Emergency stop",
        }
    }
}

/// Why a shortcut cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyError {
    /// The key cannot be used as a shortcut.
    UnsupportedKey,
    /// Only modifiers were pressed.
    ModifierOnly,
    /// Shortcuts with the Windows key are reserved by Windows.
    WindowsKey,
    /// F12 is reserved for debuggers.
    F12Reserved,
    /// A combination Windows itself uses.
    SystemReserved(String),
    /// A plain typing key that would break typing everywhere.
    BlocksTyping(String),
    /// A combination nearly every app uses (copy, paste, ...).
    CommonShortcut(String),
    /// A lock key; holding it as a shortcut toggles keyboard state.
    LockKey,
    /// Already assigned to the other role.
    Duplicate(HotkeyRole),
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HotkeyError::UnsupportedKey => write!(f, "This key can't be used as a shortcut."),
            HotkeyError::ModifierOnly => write!(f, "Add a key to the modifier."),
            HotkeyError::WindowsKey => {
                write!(f, "Shortcuts with the Windows key are reserved by Windows.")
            }
            HotkeyError::F12Reserved => write!(f, "F12 is reserved by Windows for debuggers."),
            HotkeyError::SystemReserved(s) => write!(f, "{s} is reserved by Windows."),
            HotkeyError::BlocksTyping(s) => write!(f, "{s} alone would block typing in every app. Add Ctrl or Alt."),
            HotkeyError::CommonShortcut(s) => {
                write!(f, "{s} is used by almost every app. Choose another shortcut.")
            }
            HotkeyError::LockKey => write!(f, "Lock keys can't be used as shortcuts."),
            HotkeyError::Duplicate(role) => {
                write!(f, "Already used for {}.", role.label().to_lowercase())
            }
        }
    }
}

impl std::error::Error for HotkeyError {}

/// A shortcut that works but may get in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyWarning {
    /// F1, F5 or F11 alone are used by many apps.
    CommonFunctionKey,
    /// Print Screen opens the screenshot tool.
    PrintScreen,
}

impl fmt::Display for HotkeyWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HotkeyWarning::CommonFunctionKey => "Many apps use this key; MyClicker will take it over while running.",
            HotkeyWarning::PrintScreen => "Print Screen will no longer open the screenshot tool.",
        })
    }
}

/// Why a shortcut string could not be parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseHotkeyError(pub String);

impl fmt::Display for ParseHotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid shortcut \"{}\"", self.0)
    }
}

impl std::error::Error for ParseHotkeyError {}

impl Hotkey {
    /// Creates a shortcut.
    pub const fn new(mods: Mods, key: u16) -> Hotkey {
        Hotkey { mods, key }
    }

    /// Default start/stop shortcut: F6.
    pub const DEFAULT_START_STOP: Hotkey = Hotkey::new(Mods::NONE, vk::F1 + 5);
    /// Default emergency stop: Esc (registered only while automation runs).
    pub const DEFAULT_EMERGENCY: Hotkey = Hotkey::new(Mods::NONE, vk::ESCAPE);

    /// Display label of the main key, if supported.
    pub fn key_label(&self) -> Option<&'static str> {
        key_names(self.key).map(|(_, label)| label)
    }

    /// Individual parts for keycap rendering, e.g. `["Ctrl", "Shift", "F6"]`.
    pub fn parts(&self) -> Vec<&'static str> {
        let mut parts = Vec::with_capacity(4);
        if self.mods.contains(Mods::CTRL) {
            parts.push("Ctrl");
        }
        if self.mods.contains(Mods::ALT) {
            parts.push("Alt");
        }
        if self.mods.contains(Mods::SHIFT) {
            parts.push("Shift");
        }
        if self.mods.contains(Mods::WIN) {
            parts.push("Win");
        }
        parts.push(self.key_label().unwrap_or("?"));
        parts
    }

    /// Checks the shortcut against the safety rules for `role`.
    ///
    /// `other` is the shortcut currently assigned to the other role.
    pub fn validate(&self, role: HotkeyRole, other: Option<Hotkey>) -> Result<Vec<HotkeyWarning>, HotkeyError> {
        if is_modifier_key(self.key) {
            return Err(HotkeyError::ModifierOnly);
        }
        if key_names(self.key).is_none() {
            return Err(HotkeyError::UnsupportedKey);
        }
        if self.mods.contains(Mods::WIN) {
            return Err(HotkeyError::WindowsKey);
        }
        if self.key == vk::F12 {
            return Err(HotkeyError::F12Reserved);
        }
        if matches!(self.key, vk::CAPITAL | vk::NUMLOCK) {
            return Err(HotkeyError::LockKey);
        }
        let ctrl = self.mods.contains(Mods::CTRL);
        let alt = self.mods.contains(Mods::ALT);
        let shift = self.mods.contains(Mods::SHIFT);
        let name = self.to_string();
        let reserved = match self.key {
            vk::TAB => alt,
            vk::ESCAPE => (ctrl && !alt) || (alt && !ctrl) || (ctrl && shift),
            vk::SPACE => alt && !ctrl,
            vk::DELETE => ctrl && alt,
            k if k == vk::F1 + 3 => alt && !ctrl && !shift, // Alt+F4
            _ => false,
        };
        if reserved {
            return Err(HotkeyError::SystemReserved(name));
        }
        if self.key == vk::ESCAPE && self.mods.is_empty() && role == HotkeyRole::StartStop {
            // Esc is only safe to take over while automation is running.
            return Err(HotkeyError::BlocksTyping(name));
        }
        if !ctrl && !alt && is_typing_key(self.key) {
            return Err(HotkeyError::BlocksTyping(name));
        }
        if ctrl && !alt && (self.key == vk::TAB || !shift && b"ACVXZYS".iter().any(|&c| self.key == u16::from(c))) {
            return Err(HotkeyError::CommonShortcut(name));
        }
        if let Some(other) = other
            && other == *self
        {
            let other_role = match role {
                HotkeyRole::StartStop => HotkeyRole::EmergencyStop,
                HotkeyRole::EmergencyStop => HotkeyRole::StartStop,
            };
            return Err(HotkeyError::Duplicate(other_role));
        }
        let mut warnings = Vec::new();
        if self.mods.is_empty() && matches!(self.key, vk::F1 | vk::F5 | vk::F11) {
            warnings.push(HotkeyWarning::CommonFunctionKey);
        }
        if self.key == vk::SNAPSHOT {
            warnings.push(HotkeyWarning::PrintScreen);
        }
        Ok(warnings)
    }

    /// Whether clicking can run for as long as this shortcut is held down.
    ///
    /// Only function keys on their own qualify. A held Ctrl, Alt or Shift
    /// would turn every click into a modified click, and Pause reports its
    /// release immediately.
    pub fn can_hold(&self) -> bool {
        self.mods.is_empty() && matches!(self.key, vk::F1..=vk::F24)
    }

    /// Parses `Ctrl+Shift+F6`-style text (case-insensitive, `+` separated).
    pub fn parse(text: &str) -> Result<Hotkey, ParseHotkeyError> {
        let err = || ParseHotkeyError(text.to_string());
        if text.len() > 64 {
            return Err(err());
        }
        let mut mods = Mods::NONE;
        let mut key = None;
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        // "Ctrl++" style is not supported; "Equals" names the + key.
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let lower = part.to_ascii_lowercase();
            let m = match lower.as_str() {
                "ctrl" | "control" => Some(Mods::CTRL),
                "alt" => Some(Mods::ALT),
                "shift" => Some(Mods::SHIFT),
                "win" | "windows" | "super" => Some(Mods::WIN),
                _ => None,
            };
            match (m, last) {
                (Some(m), false) => {
                    if mods.contains(m) {
                        return Err(err());
                    }
                    mods = mods.with(m);
                }
                (_, true) => {
                    key =
                        (1u16..=0xFE).find(|&code| key_names(code).is_some_and(|(n, _)| n.eq_ignore_ascii_case(part)));
                }
                (None, false) => return Err(err()),
            }
        }
        key.map(|key| Hotkey { mods, key }).ok_or_else(err)
    }

    /// Stable text form used in the settings file.
    pub fn config_string(&self) -> String {
        let mut s = String::new();
        if self.mods.contains(Mods::CTRL) {
            s.push_str("Ctrl+");
        }
        if self.mods.contains(Mods::ALT) {
            s.push_str("Alt+");
        }
        if self.mods.contains(Mods::SHIFT) {
            s.push_str("Shift+");
        }
        if self.mods.contains(Mods::WIN) {
            s.push_str("Win+");
        }
        s.push_str(key_names(self.key).map_or("?", |(n, _)| n));
        s
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.parts().join("+"))
    }
}

impl Serialize for Hotkey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.config_string())
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Hotkey::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(s: &str) -> Hotkey {
        Hotkey::parse(s).unwrap()
    }

    #[test]
    fn parse_and_format_round_trip() {
        for s in ["F6", "Ctrl+Shift+F6", "Ctrl+Alt+S", "Esc", "Alt+Num5", "Ctrl+Semicolon", "F24"] {
            assert_eq!(hk(s).config_string(), s);
        }
        assert_eq!(hk("ctrl + shift + f6"), hk("Ctrl+Shift+F6"));
        assert_eq!(hk("Shift+Ctrl+F6"), hk("Ctrl+Shift+F6"));
        assert_eq!(hk("Ctrl+Shift+F6").to_string(), "Ctrl+Shift+F6");
        assert_eq!(hk("Ctrl+Semicolon").to_string(), "Ctrl+;");
        assert_eq!(hk("PageUp").to_string(), "Page Up");
    }

    #[test]
    fn parse_rejects_garbage() {
        for s in ["", "Ctrl+", "Ctrl+Ctrl+A", "Hyper+A", "F25", "Ctrl+A+B", "x".repeat(100).as_str()] {
            assert!(Hotkey::parse(s).is_err(), "{s} should not parse");
        }
    }

    #[test]
    fn defaults_are_valid() {
        let ss = Hotkey::DEFAULT_START_STOP;
        let es = Hotkey::DEFAULT_EMERGENCY;
        assert_eq!(ss.to_string(), "F6");
        assert_eq!(es.to_string(), "Esc");
        assert_eq!(ss.validate(HotkeyRole::StartStop, Some(es)), Ok(vec![]));
        assert_eq!(es.validate(HotkeyRole::EmergencyStop, Some(ss)), Ok(vec![]));
    }

    #[test]
    fn safety_rules() {
        use HotkeyRole::*;
        let check = |s: &str, role| hk(s).validate(role, None);
        assert_eq!(check("Win+F6", StartStop), Err(HotkeyError::WindowsKey));
        assert_eq!(check("F12", StartStop), Err(HotkeyError::F12Reserved));
        assert_eq!(check("Ctrl+F12", StartStop), Err(HotkeyError::F12Reserved));
        assert!(matches!(check("Alt+F4", StartStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("Alt+Tab", StartStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("Ctrl+Esc", StartStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("Ctrl+Shift+Esc", EmergencyStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("Ctrl+Alt+Delete", StartStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("Alt+Space", StartStop), Err(HotkeyError::SystemReserved(_))));
        assert!(matches!(check("A", StartStop), Err(HotkeyError::BlocksTyping(_))));
        assert!(matches!(check("Shift+A", StartStop), Err(HotkeyError::BlocksTyping(_))));
        assert!(matches!(check("Space", StartStop), Err(HotkeyError::BlocksTyping(_))));
        assert!(matches!(check("Num5", StartStop), Err(HotkeyError::BlocksTyping(_))));
        assert!(matches!(check("Esc", StartStop), Err(HotkeyError::BlocksTyping(_))));
        assert!(matches!(check("Ctrl+C", StartStop), Err(HotkeyError::CommonShortcut(_))));
        assert!(matches!(check("Ctrl+V", EmergencyStop), Err(HotkeyError::CommonShortcut(_))));
        assert_eq!(check("CapsLock", StartStop), Err(HotkeyError::LockKey));
        assert_eq!(Hotkey::new(Mods::CTRL, vk::CONTROL).validate(StartStop, None), Err(HotkeyError::ModifierOnly));
        assert_eq!(Hotkey::new(Mods::NONE, 0x01).validate(StartStop, None), Err(HotkeyError::UnsupportedKey));
        // Allowed
        assert_eq!(check("Esc", EmergencyStop), Ok(vec![]));
        assert_eq!(check("Ctrl+Shift+S", StartStop), Ok(vec![]));
        assert_eq!(check("Ctrl+Alt+A", StartStop), Ok(vec![]));
        assert_eq!(check("Pause", StartStop), Ok(vec![]));
        assert_eq!(check("ScrollLock", StartStop), Ok(vec![]));
        assert!(check("Alt+Esc", EmergencyStop).is_err());
        assert_eq!(check("F5", StartStop), Ok(vec![HotkeyWarning::CommonFunctionKey]));
        assert_eq!(check("PrintScreen", StartStop), Ok(vec![HotkeyWarning::PrintScreen]));
    }

    #[test]
    fn conflicts_between_roles() {
        let f6 = hk("F6");
        assert_eq!(
            f6.validate(HotkeyRole::EmergencyStop, Some(f6)),
            Err(HotkeyError::Duplicate(HotkeyRole::StartStop))
        );
        assert_eq!(
            f6.validate(HotkeyRole::StartStop, Some(f6)),
            Err(HotkeyError::Duplicate(HotkeyRole::EmergencyStop))
        );
    }

    #[test]
    fn only_plain_function_keys_can_be_held() {
        for s in ["F6", "F1", "F13", "F24"] {
            assert!(hk(s).can_hold(), "{s}");
        }
        for s in ["Ctrl+F6", "Shift+F6", "Alt+F6", "Pause", "ScrollLock", "PrintScreen", "Ctrl+Alt+S", "Esc"] {
            assert!(!hk(s).can_hold(), "{s}");
        }
    }

    #[test]
    fn serde_uses_text() {
        let json = serde_json::to_string(&hk("Ctrl+Alt+F9")).unwrap();
        assert_eq!(json, "\"Ctrl+Alt+F9\"");
        let back: Hotkey = serde_json::from_str(&json).unwrap();
        assert_eq!(back, hk("Ctrl+Alt+F9"));
        assert!(serde_json::from_str::<Hotkey>("\"Ctrl+Nope\"").is_err());
    }
}
