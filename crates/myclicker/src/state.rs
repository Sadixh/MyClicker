//! Everything the window shows, and the rules for editing it. No Windows
//! calls here, so the editing and validation rules are unit tested.

use myclicker_core::hotkey::{Hotkey, HotkeyRole};
use myclicker_core::model::{
    Caution, ClickPlan, ClickSettings, Issue, LocationMode, MAX_COORD, MAX_COUNT, MAX_HOLD_MS, MAX_START_DELAY_S,
    RepeatMode, ScreenRect,
};
use myclicker_core::profiles::ProfileSet;
use myclicker_core::store::Settings;
use myclicker_core::units::{
    DurationUnit, IntervalSpec, IntervalUnit, Milli, NS_PER_MS, describe_period, describe_rate, group_thousands,
};
use std::time::Instant;

/// Editable text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldKey {
    Interval,
    Count,
    Duration,
    X,
    Y,
    Delay,
    Hold,
}

impl FieldKey {
    fn index(self) -> usize {
        self as usize
    }
}

/// Text currently in each field, plus parse errors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    pub text: [String; 7],
    pub parse_error: [Option<String>; 7],
}

impl Fields {
    pub fn from_click(c: &ClickSettings) -> Fields {
        let mut f = Fields::default();
        f.text[FieldKey::Interval.index()] = c.interval.value.to_string();
        f.text[FieldKey::Count.index()] = c.repeat.count.to_string();
        f.text[FieldKey::Duration.index()] = c.repeat.duration.value.to_string();
        f.text[FieldKey::X.index()] = c.location.x.to_string();
        f.text[FieldKey::Y.index()] = c.location.y.to_string();
        f.text[FieldKey::Delay.index()] = c.start_delay_seconds.to_string();
        f.text[FieldKey::Hold.index()] = c.press_duration_ms.to_string();
        f
    }

    pub fn get(&self, k: FieldKey) -> &str {
        &self.text[k.index()]
    }

    pub fn get_mut(&mut self, k: FieldKey) -> &mut String {
        &mut self.text[k.index()]
    }
}

/// Which page fills the window body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
}

/// The profiles popover and its inline modes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Menu {
    List,
    Rename { text: String, error: Option<String> },
    ConfirmDelete,
    ConfirmReset,
}

/// What the engine is doing, as shown in the status card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunView {
    Idle,
    Starting,
    Countdown { remaining_ms: u64 },
    WaitingForModifiers,
    Running { clicks: u64, elapsed_ns: u64 },
}

impl RunView {
    pub fn is_active(self) -> bool {
        !matches!(self, RunView::Idle)
    }
}

/// How the last run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Finished,
    Stopped,
    Emergency,
    Cancelled,
    Locked,
    Sleep,
    DisplaysChanged,
    ModifiersHeld,
    InputBlocked,
    Failed(String),
}

impl Outcome {
    pub fn title(&self) -> &'static str {
        match self {
            Outcome::Finished => "Finished",
            Outcome::Stopped => "Stopped",
            Outcome::Emergency => "Emergency stop",
            Outcome::Cancelled => "Cancelled",
            Outcome::Locked => "Stopped: session locked",
            Outcome::Sleep => "Stopped: going to sleep",
            Outcome::DisplaysChanged => "Stopped: displays changed",
            Outcome::ModifiersHeld => "Didn't start",
            Outcome::InputBlocked => "Stopped: clicks blocked",
            Outcome::Failed(_) => "Stopped after an error",
        }
    }

    /// Extra explanation where the title is not enough.
    pub fn detail(&self) -> Option<String> {
        match self {
            Outcome::ModifiersHeld => {
                Some("Ctrl, Alt, Shift or Win stayed pressed. Release them and start again.".into())
            }
            Outcome::InputBlocked => Some(
                "Windows refused the clicks. This happens while the lock screen, a User Account Control prompt or another secure screen is showing."
                    .into(),
            ),
            Outcome::DisplaysChanged => Some("Check the fixed point, then start again.".into()),
            Outcome::Failed(e) => Some(e.clone()),
            _ => None,
        }
    }

    pub fn is_problem(&self) -> bool {
        matches!(self, Outcome::ModifiersHeld | Outcome::InputBlocked | Outcome::Failed(_) | Outcome::DisplaysChanged)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRun {
    pub outcome: Outcome,
    pub clicks: u64,
    pub elapsed_ns: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: Instant,
}

/// A connected display, for the fixed-point hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayInfo {
    pub number: usize,
    pub bounds: ScreenRect,
    pub scale_percent: u32,
    pub primary: bool,
}

/// Severity of a hint line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HintKind {
    Normal,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub kind: HintKind,
}

impl Hint {
    fn normal(t: impl Into<String>) -> Hint {
        Hint { text: t.into(), kind: HintKind::Normal }
    }
    fn warning(t: impl Into<String>) -> Hint {
        Hint { text: t.into(), kind: HintKind::Warning }
    }
    fn error(t: impl Into<String>) -> Hint {
        Hint { text: t.into(), kind: HintKind::Error }
    }
}

/// A message about a shortcut (in use, invalid, warning).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutMsg {
    pub text: String,
    pub error: bool,
}

/// Window state.
pub struct State {
    pub settings: Settings,
    pub fields: Fields,
    pub page: Page,
    pub menu: Option<Menu>,
    pub capture: Option<HotkeyRole>,
    pub shortcut_msg: [Option<ShortcutMsg>; 2],
    /// The "Reset settings" button was pressed and waits for an answer.
    pub confirm_reset: bool,
    /// Whether the start/stop shortcut is currently registered.
    pub start_stop_registered: bool,
    pub run: RunView,
    /// The run lasts only while the shortcut is held.
    pub hold_run: bool,
    pub last: Option<LastRun>,
    pub toast: Option<Toast>,
    pub autostart: bool,
    pub portable: bool,
    /// Settings folder chosen on the command line.
    pub custom_settings_dir: bool,
    pub settings_path: String,
    pub displays: Vec<DisplayInfo>,
    /// Some while picking a point; holds the live pointer position.
    pub picking: Option<Option<(i32, i32)>>,
    pub version: &'static str,
}

pub fn role_index(r: HotkeyRole) -> usize {
    match r {
        HotkeyRole::StartStop => 0,
        HotkeyRole::EmergencyStop => 1,
    }
}

impl State {
    pub fn new(settings: Settings) -> State {
        let fields = Fields::from_click(&settings.profiles.active().click);
        State {
            settings,
            fields,
            page: Page::Main,
            menu: None,
            capture: None,
            shortcut_msg: [None, None],
            confirm_reset: false,
            start_stop_registered: false,
            run: RunView::Idle,
            hold_run: false,
            last: None,
            toast: None,
            autostart: false,
            portable: false,
            custom_settings_dir: false,
            settings_path: String::new(),
            displays: Vec::new(),
            picking: None,
            version: env!("CARGO_PKG_VERSION"),
        }
    }

    /// The registered shortcut that clicks while held, if hold mode is on.
    pub fn hold_key(&self) -> Option<Hotkey> {
        self.settings.hotkeys.hold_key().filter(|_| self.start_stop_registered)
    }

    pub fn click(&self) -> &ClickSettings {
        &self.settings.profiles.active().click
    }

    pub fn click_mut(&mut self) -> &mut ClickSettings {
        self.settings.profiles.active_click_mut()
    }

    pub fn profiles(&self) -> &ProfileSet {
        &self.settings.profiles
    }

    /// Reloads field text after the active profile changed.
    pub fn reload_fields(&mut self) {
        self.fields = Fields::from_click(self.click());
    }

    pub fn display_rects(&self) -> Vec<ScreenRect> {
        self.displays.iter().map(|d| d.bounds).collect()
    }

    /// Parses `key`'s text into the settings. Returns whether the settings changed.
    pub fn apply_field(&mut self, key: FieldKey) -> bool {
        let text = self.fields.get(key).to_string();
        let before = *self.click();
        let result: Result<(), String> = (|| {
            let c = self.click_mut();
            match key {
                FieldKey::Interval => c.interval.value = Milli::parse(&text).map_err(|e| e.to_string())?,
                FieldKey::Count => {
                    c.repeat.count = Milli::parse_integer(&text).map_err(|e| e.to_string())?;
                }
                FieldKey::Duration => c.repeat.duration.value = Milli::parse(&text).map_err(|e| e.to_string())?,
                FieldKey::X | FieldKey::Y => {
                    let v = Milli::parse_signed(&text).map_err(|e| e.to_string())?;
                    let v = i32::try_from(v).map_err(|_| "Value is too large".to_string())?;
                    if key == FieldKey::X {
                        c.location.x = v;
                    } else {
                        c.location.y = v;
                    }
                }
                FieldKey::Delay => {
                    let v = Milli::parse_integer(&text).map_err(|e| e.to_string())?;
                    c.start_delay_seconds = u32::try_from(v).unwrap_or(u32::MAX);
                }
                FieldKey::Hold => {
                    let v = Milli::parse_integer(&text).map_err(|e| e.to_string())?;
                    c.press_duration_ms = u32::try_from(v).unwrap_or(u32::MAX);
                }
            }
            Ok(())
        })();
        self.fields.parse_error[key.index()] = result.err();
        *self.click() != before
    }

    /// Steps a field by `dir` (±1) whole units, as arrow keys do.
    pub fn step_field(&mut self, key: FieldKey, dir: i32) -> bool {
        let text = self.fields.get(key).to_string();
        let new_text = match key {
            FieldKey::Interval | FieldKey::Duration => {
                let Ok(v) = Milli::parse(&text) else { return false };
                let one = 1000u64;
                let nv = if dir > 0 {
                    v.0.saturating_add(one)
                } else if v.0 > one {
                    v.0 - one
                } else {
                    v.0
                };
                Milli(nv).to_string()
            }
            FieldKey::Count | FieldKey::Delay | FieldKey::Hold => {
                let Ok(v) = Milli::parse_integer(&text) else { return false };
                let min = if key == FieldKey::Count { 1 } else { 0 };
                let nv = if dir > 0 { v.saturating_add(1) } else { v.saturating_sub(1).max(min) };
                nv.to_string()
            }
            FieldKey::X | FieldKey::Y => {
                let Ok(v) = Milli::parse_signed(&text) else { return false };
                (v + i64::from(dir.signum())).clamp(-i64::from(MAX_COORD), i64::from(MAX_COORD)).to_string()
            }
        };
        if new_text == text {
            return false;
        }
        *self.fields.get_mut(key) = new_text;
        self.apply_field(key);
        true
    }

    /// Changes the interval unit, converting the value when that keeps the rate.
    pub fn set_interval_unit(&mut self, unit: IntervalUnit) -> bool {
        let iv = self.click().interval;
        if iv.unit == unit {
            return false;
        }
        let converted =
            if self.fields.parse_error[FieldKey::Interval.index()].is_none() { iv.convert_to(unit) } else { None };
        match converted {
            Some(spec) => {
                self.click_mut().interval = spec;
                *self.fields.get_mut(FieldKey::Interval) = spec.value.to_string();
            }
            None => self.click_mut().interval.unit = unit,
        }
        true
    }

    pub fn set_duration_unit(&mut self, unit: DurationUnit) -> bool {
        if self.click().repeat.duration.unit == unit {
            return false;
        }
        self.click_mut().repeat.duration.unit = unit;
        true
    }

    fn active_fields(&self) -> Vec<FieldKey> {
        let c = self.click();
        let mut v = vec![FieldKey::Interval, FieldKey::Delay, FieldKey::Hold];
        match c.repeat.mode {
            RepeatMode::Count => v.push(FieldKey::Count),
            RepeatMode::Duration => v.push(FieldKey::Duration),
            RepeatMode::UntilStopped => {}
        }
        if c.location.mode == LocationMode::Fixed {
            v.push(FieldKey::X);
            v.push(FieldKey::Y);
        }
        v
    }

    /// The message to show under a field, if any.
    pub fn field_error(&self, key: FieldKey) -> Option<String> {
        if let Some(e) = &self.fields.parse_error[key.index()] {
            return Some(e.clone());
        }
        // `plan` adds cross-field checks (hold time vs interval) to the range checks.
        let issues = self.click().plan(&self.display_rects()).err().unwrap_or_default();
        issues.iter().find_map(|i| {
            let k = match i {
                Issue::Interval(_) => FieldKey::Interval,
                Issue::Count => FieldKey::Count,
                Issue::Duration(_) => FieldKey::Duration,
                Issue::StartDelay => FieldKey::Delay,
                Issue::PressDuration | Issue::PressLongerThanInterval => FieldKey::Hold,
                Issue::Coordinate => FieldKey::X,
                Issue::PointOffScreen { .. } => return None,
            };
            (k == key).then(|| issue_text(i))
        })
    }

    /// Builds the run plan, or says what to fix first.
    pub fn plan(&self) -> Result<ClickPlan, String> {
        for k in self.active_fields() {
            if let Some(e) = self.field_error(k) {
                return Err(e);
            }
        }
        self.click()
            .plan(&self.display_rects())
            .map_err(|issues| issues.first().map(issue_text).unwrap_or_else(|| "Check the settings".to_string()))
    }

    pub fn can_start(&self) -> bool {
        self.plan().is_ok() && self.picking.is_none() && self.capture.is_none()
    }

    /// The line under the interval field.
    pub fn interval_hint(&self) -> Hint {
        if let Some(e) = self.field_error(FieldKey::Interval) {
            return Hint::error(e);
        }
        let c = self.click();
        let Ok(period) = c.interval.period_ns() else { return Hint::normal("") };
        let cautions = c.cautions();
        let rate = describe_rate(period);
        if let Some(caution) =
            cautions.iter().find(|c| matches!(c, Caution::VeryHighRate { .. } | Caution::HighRate { .. }))
        {
            return Hint::warning(caution.to_string());
        }
        if c.interval.unit == IntervalUnit::ClicksPerSecond {
            Hint::normal(format!("One click every {}", describe_period(period)))
        } else {
            Hint::normal(capitalize(&rate))
        }
    }

    /// The line under the repeat row.
    pub fn repeat_hint(&self) -> Hint {
        let c = self.click();
        let period = c.interval.period_ns().ok();
        match c.repeat.mode {
            RepeatMode::UntilStopped => Hint::normal(""),
            RepeatMode::Count => {
                if let Some(e) = self.field_error(FieldKey::Count) {
                    return Hint::error(e);
                }
                match period {
                    Some(p) if c.repeat.count > 0 => {
                        let total = u128::from(p) * u128::from(c.repeat.count.saturating_sub(1));
                        let total = u64::try_from(total).unwrap_or(u64::MAX);
                        if total == 0 {
                            Hint::normal("One click, then stops")
                        } else {
                            Hint::normal(format!("Takes about {}", describe_period(total)))
                        }
                    }
                    _ => Hint::normal(""),
                }
            }
            RepeatMode::Duration => {
                if let Some(e) = self.field_error(FieldKey::Duration) {
                    return Hint::error(e);
                }
                match (period, c.repeat.duration.total_ns()) {
                    (Some(p), Ok(d)) => {
                        let n = d.div_ceil(p);
                        Hint::normal(format!("About {} clicks", group_thousands(n)))
                    }
                    _ => Hint::normal(""),
                }
            }
        }
    }

    /// The line under the location row.
    pub fn location_hint(&self) -> Hint {
        let c = self.click();
        if c.location.mode != LocationMode::Fixed {
            return Hint::normal("");
        }
        if let Some(Some((x, y))) = self.picking {
            return Hint::normal(format!("Pointer at {x}, {y}. Click to pick, Esc to cancel"));
        }
        if self.picking.is_some() {
            return Hint::normal("Click anywhere to pick a point. Esc cancels");
        }
        for k in [FieldKey::X, FieldKey::Y] {
            if let Some(e) = self.field_error(k) {
                return Hint::error(e);
            }
        }
        let (x, y) = (c.location.x, c.location.y);
        match self.displays.iter().find(|d| d.bounds.contains(x, y)) {
            Some(d) => Hint::normal(format!(
                "Display {}{} · {} × {} · {}%",
                d.number,
                if d.primary { " (main)" } else { "" },
                d.bounds.width(),
                d.bounds.height(),
                d.scale_percent
            )),
            None if self.displays.is_empty() => Hint::normal(""),
            None => Hint::error(format!("({x}, {y}) is not on any connected display")),
        }
    }

    /// The line under the advanced fields.
    pub fn advanced_hint(&self) -> Hint {
        for k in [FieldKey::Delay, FieldKey::Hold] {
            if let Some(e) = self.field_error(k) {
                return Hint::error(e);
            }
        }
        if self.click().cautions().contains(&Caution::SlowDoubleClick) {
            return Hint::warning(Caution::SlowDoubleClick.to_string());
        }
        Hint::normal("")
    }

    /// One-line summary for the collapsed Advanced row.
    pub fn advanced_summary(&self) -> String {
        let c = self.click();
        let mut parts = Vec::new();
        parts.push(if c.start_delay_seconds == 0 {
            "No delay".to_string()
        } else {
            format!("{} s delay", c.start_delay_seconds)
        });
        if c.press_duration_ms > 0 {
            parts.push(format!("{} ms press", c.press_duration_ms));
        }
        if c.precise_timing {
            parts.push("Precise".into());
        }
        parts.join(" · ")
    }

    pub fn show_toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        let secs = if kind == ToastKind::Error { 6 } else { 4 };
        self.toast =
            Some(Toast { text: text.into(), kind, until: Instant::now() + std::time::Duration::from_secs(secs) });
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Field-level wording for an issue (the field already names the setting).
pub fn issue_text(i: &Issue) -> String {
    match i {
        Issue::Interval(e) => e.to_string(),
        Issue::Count => format!("Enter a whole number from 1 to {}", group_thousands(MAX_COUNT)),
        Issue::Duration(e) => e.to_string(),
        Issue::StartDelay => format!("Start delay can be at most {MAX_START_DELAY_S} s"),
        Issue::PressDuration => format!("Press duration can be at most {} ms", group_thousands(u64::from(MAX_HOLD_MS))),
        Issue::PressLongerThanInterval => "Press duration must be shorter than the interval".into(),
        Issue::Coordinate => "Coordinates are out of range".into(),
        Issue::PointOffScreen { x, y } => format!("({x}, {y}) is not on any connected display"),
    }
}

/// Interval in ms for quick checks in tests.
#[allow(dead_code)]
fn interval_ms(spec: IntervalSpec) -> Option<u64> {
    spec.period_ns().ok().map(|n| n / NS_PER_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut s = State::new(Settings::default());
        s.displays = vec![DisplayInfo {
            number: 1,
            bounds: ScreenRect { left: 0, top: 0, right: 1920, bottom: 1080 },
            scale_percent: 100,
            primary: true,
        }];
        s
    }

    fn type_into(s: &mut State, k: FieldKey, text: &str) {
        *s.fields.get_mut(k) = text.to_string();
        s.apply_field(k);
    }

    #[test]
    fn defaults_are_startable_and_conservative() {
        let s = state();
        let plan = s.plan().expect("default settings start");
        assert_eq!(plan.period_ns, 100 * NS_PER_MS);
        assert_eq!(s.interval_hint(), Hint::normal("10 clicks per second"));
        assert_eq!(s.click().repeat.mode, RepeatMode::UntilStopped);
    }

    #[test]
    fn parse_errors_block_start_and_keep_last_good_value() {
        let mut s = state();
        type_into(&mut s, FieldKey::Interval, "");
        assert_eq!(s.interval_hint().kind, HintKind::Error);
        assert!(s.plan().is_err());
        assert_eq!(interval_ms(s.click().interval), Some(100), "last valid value kept");
        type_into(&mut s, FieldKey::Interval, "250");
        assert!(s.plan().is_ok());
        assert_eq!(interval_ms(s.click().interval), Some(250));
    }

    #[test]
    fn range_errors_map_to_fields() {
        let mut s = state();
        type_into(&mut s, FieldKey::Interval, "0");
        assert_eq!(s.field_error(FieldKey::Interval).as_deref(), Some("Must be greater than zero"));
        type_into(&mut s, FieldKey::Interval, "10");
        type_into(&mut s, FieldKey::Hold, "20");
        assert!(s.field_error(FieldKey::Hold).is_some());
        assert!(s.plan().is_err());
    }

    #[test]
    fn errors_in_hidden_fields_do_not_block() {
        let mut s = state();
        type_into(&mut s, FieldKey::Count, "abc");
        assert!(s.plan().is_ok(), "count is not used until stopped");
        s.click_mut().repeat.mode = RepeatMode::Count;
        assert!(s.plan().is_err());
        assert_eq!(s.repeat_hint().kind, HintKind::Error);
    }

    #[test]
    fn unit_switch_converts_when_exact() {
        let mut s = state();
        assert!(s.set_interval_unit(IntervalUnit::ClicksPerSecond));
        assert_eq!(s.fields.get(FieldKey::Interval), "10");
        assert!(s.set_interval_unit(IntervalUnit::Seconds));
        assert_eq!(s.fields.get(FieldKey::Interval), "0.1");
        assert_eq!(interval_ms(s.click().interval), Some(100));
        assert!(!s.set_interval_unit(IntervalUnit::Seconds));
    }

    #[test]
    fn steps_respect_minimums() {
        let mut s = state();
        type_into(&mut s, FieldKey::Interval, "1");
        assert!(!s.step_field(FieldKey::Interval, -1));
        assert!(s.step_field(FieldKey::Interval, 1));
        assert_eq!(s.fields.get(FieldKey::Interval), "2");
        type_into(&mut s, FieldKey::Count, "1");
        assert!(!s.step_field(FieldKey::Count, -1));
        type_into(&mut s, FieldKey::X, "0");
        assert!(s.step_field(FieldKey::X, -1));
        assert_eq!(s.click().location.x, -1);
    }

    #[test]
    fn fixed_point_hints() {
        let mut s = state();
        s.click_mut().location.mode = LocationMode::Fixed;
        type_into(&mut s, FieldKey::X, "100");
        type_into(&mut s, FieldKey::Y, "200");
        assert_eq!(s.location_hint().text, "Display 1 (main) · 1920 × 1080 · 100%");
        type_into(&mut s, FieldKey::X, "5000");
        assert_eq!(s.location_hint().kind, HintKind::Error);
        assert!(s.plan().is_err());
        s.picking = Some(Some((5, 6)));
        assert!(s.location_hint().text.starts_with("Pointer at 5, 6"));
        assert!(!s.can_start());
    }

    #[test]
    fn repeat_hints_estimate() {
        let mut s = state();
        s.click_mut().repeat.mode = RepeatMode::Count;
        type_into(&mut s, FieldKey::Count, "11");
        assert_eq!(s.repeat_hint().text, "Takes about 1 s");
        s.click_mut().repeat.mode = RepeatMode::Duration;
        type_into(&mut s, FieldKey::Duration, "30");
        assert_eq!(s.repeat_hint().text, "About 300 clicks");
    }

    #[test]
    fn high_rates_warn() {
        let mut s = state();
        type_into(&mut s, FieldKey::Interval, "5");
        assert_eq!(s.interval_hint().kind, HintKind::Warning);
        type_into(&mut s, FieldKey::Interval, "2");
        assert!(s.interval_hint().text.contains("emergency stop"));
    }

    #[test]
    fn outcome_texts() {
        assert_eq!(Outcome::Emergency.title(), "Emergency stop");
        assert!(Outcome::InputBlocked.detail().unwrap().contains("secure screen"));
        assert!(Outcome::ModifiersHeld.is_problem());
        assert!(!Outcome::Finished.is_problem());
    }
}
