//! What the user configures, and the validated plan the engine executes.

use crate::units::{DurationError, DurationSpec, IntervalError, IntervalSpec, NS_PER_MS, NS_PER_S};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Mouse button to click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    /// Primary button.
    #[default]
    Left,
    /// Secondary button.
    Right,
    /// Wheel button.
    Middle,
}

impl MouseButton {
    /// All buttons in display order.
    pub const ALL: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Left",
            MouseButton::Right => "Right",
            MouseButton::Middle => "Middle",
        }
    }
}

/// Single or double click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickKind {
    /// One press and release per interval.
    #[default]
    Single,
    /// Two presses and releases per interval.
    Double,
}

impl ClickKind {
    /// All kinds in display order.
    pub const ALL: [ClickKind; 2] = [ClickKind::Single, ClickKind::Double];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            ClickKind::Single => "Single",
            ClickKind::Double => "Double",
        }
    }

    /// Button presses per action.
    pub const fn presses(self) -> u64 {
        match self {
            ClickKind::Single => 1,
            ClickKind::Double => 2,
        }
    }
}

/// When to stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepeatMode {
    /// Until the user stops it.
    #[default]
    UntilStopped,
    /// After a number of clicks.
    Count,
    /// After a length of time.
    Duration,
}

impl RepeatMode {
    /// All modes in display order.
    pub const ALL: [RepeatMode; 3] = [RepeatMode::UntilStopped, RepeatMode::Count, RepeatMode::Duration];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            RepeatMode::UntilStopped => "Until stopped",
            RepeatMode::Count => "Times",
            RepeatMode::Duration => "For a time",
        }
    }
}

/// Where to click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocationMode {
    /// Wherever the cursor is when each click happens.
    #[default]
    Cursor,
    /// A fixed point on the virtual desktop, in physical pixels.
    Fixed,
}

impl LocationMode {
    /// All modes in display order.
    pub const ALL: [LocationMode; 2] = [LocationMode::Cursor, LocationMode::Fixed];

    /// Display label.
    pub const fn label(self) -> &'static str {
        match self {
            LocationMode::Cursor => "Cursor position",
            LocationMode::Fixed => "Fixed point",
        }
    }
}

/// Repeat settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RepeatSettings {
    /// Active mode.
    pub mode: RepeatMode,
    /// Click count used by [`RepeatMode::Count`]. Kept when another mode is active.
    pub count: u64,
    /// Length used by [`RepeatMode::Duration`]. Kept when another mode is active.
    pub duration: DurationSpec,
}

impl Default for RepeatSettings {
    fn default() -> Self {
        RepeatSettings { mode: RepeatMode::UntilStopped, count: 100, duration: DurationSpec::default() }
    }
}

/// Location settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocationSettings {
    /// Active mode.
    pub mode: LocationMode,
    /// Fixed point X in physical virtual-desktop pixels.
    pub x: i32,
    /// Fixed point Y in physical virtual-desktop pixels.
    pub y: i32,
}

/// Largest click count accepted.
pub const MAX_COUNT: u64 = 1_000_000_000;
/// Longest start delay in seconds.
pub const MAX_START_DELAY_S: u32 = 600;
/// Longest press duration in milliseconds.
pub const MAX_HOLD_MS: u32 = 10_000;
/// Coordinates beyond this magnitude cannot be on any real display.
pub const MAX_COORD: i32 = 1_000_000;
/// Above this many button presses per second the UI shows a caution.
pub const CAUTION_PRESSES_PER_S: u64 = 50;
/// Above this many button presses per second the UI shows a strong warning.
pub const DANGER_PRESSES_PER_S: u64 = 250;

/// Everything one profile configures about clicking.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClickSettings {
    /// Time between clicks.
    pub interval: IntervalSpec,
    /// Button.
    pub button: MouseButton,
    /// Single or double.
    #[serde(rename = "clickType")]
    pub kind: ClickKind,
    /// Stop condition.
    pub repeat: RepeatSettings,
    /// Click position.
    pub location: LocationSettings,
    /// Countdown before the first click, in whole seconds.
    pub start_delay_seconds: u32,
    /// How long each press is held, in milliseconds. 0 sends press and release together.
    pub press_duration_ms: u32,
    /// Spin briefly before each click for sub-millisecond accuracy (uses more CPU).
    pub precise_timing: bool,
}

/// A field-level problem found while validating settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The interval is out of range.
    Interval(IntervalError),
    /// The repeat count is zero or too large.
    Count,
    /// The repeat duration is out of range.
    Duration(DurationError),
    /// The start delay is too long.
    StartDelay,
    /// The press duration is too long.
    PressDuration,
    /// The press duration does not fit inside the interval.
    PressLongerThanInterval,
    /// A coordinate is outside any plausible range.
    Coordinate,
    /// The fixed point is not on any connected display.
    PointOffScreen {
        /// X in physical pixels.
        x: i32,
        /// Y in physical pixels.
        y: i32,
    },
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Interval(e) => write!(f, "Interval: {e}"),
            Issue::Count => write!(f, "Times: enter a whole number from 1 to 1,000,000,000"),
            Issue::Duration(e) => write!(f, "Duration: {e}"),
            Issue::StartDelay => write!(f, "Start delay: at most {MAX_START_DELAY_S} seconds"),
            Issue::PressDuration => write!(f, "Press duration: at most {MAX_HOLD_MS} ms"),
            Issue::PressLongerThanInterval => {
                write!(f, "Press duration must be shorter than the click interval")
            }
            Issue::Coordinate => write!(f, "Fixed point: coordinates are out of range"),
            Issue::PointOffScreen { x, y } => {
                write!(f, "Fixed point ({x}, {y}) is not on any connected display")
            }
        }
    }
}

/// A non-blocking caution shown next to the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caution {
    /// Many presses per second; some apps may lag.
    HighRate {
        /// Presses per second, rounded.
        presses_per_s: u64,
    },
    /// Very many presses per second; the desktop may become hard to use.
    VeryHighRate {
        /// Presses per second, rounded.
        presses_per_s: u64,
    },
    /// Long presses may keep a double click from registering.
    SlowDoubleClick,
}

impl fmt::Display for Caution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Caution::HighRate { presses_per_s } => {
                write!(f, "{presses_per_s} presses per second. Some apps may lag at this rate.")
            }
            Caution::VeryHighRate { presses_per_s } => write!(
                f,
                "{presses_per_s} presses per second can make Windows hard to use. Keep the emergency stop key handy."
            ),
            Caution::SlowDoubleClick => {
                write!(f, "Long presses may stop double clicks from registering as double clicks.")
            }
        }
    }
}

/// A rectangle in physical virtual-desktop pixels (right and bottom exclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScreenRect {
    /// Left edge.
    pub left: i32,
    /// Top edge.
    pub top: i32,
    /// Right edge (exclusive).
    pub right: i32,
    /// Bottom edge (exclusive).
    pub bottom: i32,
}

impl ScreenRect {
    /// True when the point lies inside.
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    /// Width in pixels.
    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    /// Height in pixels.
    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Where the engine clicks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The cursor's position at click time.
    Cursor,
    /// A fixed point in physical virtual-desktop pixels.
    Point {
        /// X.
        x: i32,
        /// Y.
        y: i32,
    },
}

/// When a run ends on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StopCondition {
    /// Only when stopped.
    Never,
    /// After this many click actions.
    AfterCount(u64),
    /// When the next click would start at or after this many nanoseconds.
    AfterDuration(u64),
}

/// A fully validated, unit-free description of one automation run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClickPlan {
    /// Time between the starts of consecutive click actions.
    pub period_ns: u64,
    /// Button.
    pub button: MouseButton,
    /// Single or double.
    pub kind: ClickKind,
    /// How long each press is held (0 = press and release in one input batch).
    pub hold_ns: u64,
    /// Stop condition.
    pub stop: StopCondition,
    /// Click position.
    pub target: Target,
    /// Countdown before the first click.
    pub start_delay_ns: u64,
    /// Spin before each deadline instead of relying on the timer alone.
    pub precise_timing: bool,
}

impl ClickPlan {
    /// Button presses per second at this plan's rate, rounded.
    pub fn presses_per_second(&self) -> u64 {
        presses_per_second(self.period_ns, self.kind)
    }
}

/// Button presses per second for a period and click kind, rounded.
pub fn presses_per_second(period_ns: u64, kind: ClickKind) -> u64 {
    if period_ns == 0 {
        return 0;
    }
    (kind.presses() * NS_PER_S + period_ns / 2) / period_ns
}

/// Cautions that depend only on rate and press duration.
pub fn cautions_for(period_ns: u64, kind: ClickKind, hold_ms: u32) -> Vec<Caution> {
    let mut out = Vec::new();
    let pps = presses_per_second(period_ns, kind);
    if pps > DANGER_PRESSES_PER_S {
        out.push(Caution::VeryHighRate { presses_per_s: pps });
    } else if pps > CAUTION_PRESSES_PER_S {
        out.push(Caution::HighRate { presses_per_s: pps });
    }
    // Windows' default double-click time is 500 ms. A hold of more than a
    // third of it makes press-release-press exceed it.
    if kind == ClickKind::Double && hold_ms > 150 {
        out.push(Caution::SlowDoubleClick);
    }
    out
}

impl ClickSettings {
    /// Checks every field's own range. Cross-field rules that depend on the
    /// current displays are left to [`ClickSettings::plan`].
    pub fn range_issues(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if let Err(e) = self.interval.period_ns() {
            issues.push(Issue::Interval(e));
        }
        if self.repeat.count == 0 || self.repeat.count > MAX_COUNT {
            issues.push(Issue::Count);
        }
        if let Err(e) = self.repeat.duration.total_ns() {
            issues.push(Issue::Duration(e));
        }
        if self.start_delay_seconds > MAX_START_DELAY_S {
            issues.push(Issue::StartDelay);
        }
        if self.press_duration_ms > MAX_HOLD_MS {
            issues.push(Issue::PressDuration);
        }
        if self.location.x.unsigned_abs() > MAX_COORD as u32 || self.location.y.unsigned_abs() > MAX_COORD as u32 {
            issues.push(Issue::Coordinate);
        }
        issues
    }

    /// Validates everything needed to start and produces the engine plan.
    ///
    /// `displays` lists the connected monitors in physical virtual-desktop
    /// pixels; it is only consulted for a fixed click point.
    pub fn plan(&self, displays: &[ScreenRect]) -> Result<ClickPlan, Vec<Issue>> {
        let mut issues = self.range_issues();
        let period_ns = self.interval.period_ns().unwrap_or(0);
        let hold_ns = u64::from(self.press_duration_ms) * NS_PER_MS;
        if period_ns > 0 && hold_ns > 0 {
            // Single: press must end before the next one starts.
            // Double: press, gap and press (each `hold`) must fit.
            let needed = hold_ns * if self.kind == ClickKind::Double { 3 } else { 1 };
            if needed >= period_ns {
                issues.push(Issue::PressLongerThanInterval);
            }
        }
        let target = match self.location.mode {
            LocationMode::Cursor => Target::Cursor,
            LocationMode::Fixed => {
                let (x, y) = (self.location.x, self.location.y);
                if !displays.iter().any(|d| d.contains(x, y)) {
                    issues.push(Issue::PointOffScreen { x, y });
                }
                Target::Point { x, y }
            }
        };
        let stop = match self.repeat.mode {
            RepeatMode::UntilStopped => StopCondition::Never,
            RepeatMode::Count => StopCondition::AfterCount(self.repeat.count),
            RepeatMode::Duration => StopCondition::AfterDuration(self.repeat.duration.total_ns().unwrap_or(0)),
        };
        if !issues.is_empty() {
            // Only report the issues that matter for the active modes.
            issues.retain(|i| match i {
                Issue::Count => self.repeat.mode == RepeatMode::Count,
                Issue::Duration(_) => self.repeat.mode == RepeatMode::Duration,
                Issue::Coordinate | Issue::PointOffScreen { .. } => self.location.mode == LocationMode::Fixed,
                _ => true,
            });
            if !issues.is_empty() {
                return Err(issues);
            }
        }
        Ok(ClickPlan {
            period_ns,
            button: self.button,
            kind: self.kind,
            hold_ns,
            stop,
            target,
            start_delay_ns: u64::from(self.start_delay_seconds) * NS_PER_S,
            precise_timing: self.precise_timing,
        })
    }

    /// Cautions for the current settings.
    pub fn cautions(&self) -> Vec<Caution> {
        match self.interval.period_ns() {
            Ok(p) => cautions_for(p, self.kind, self.press_duration_ms),
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{DurationUnit, IntervalUnit, Milli};

    const SCREEN: ScreenRect = ScreenRect { left: 0, top: 0, right: 1920, bottom: 1080 };

    #[test]
    fn default_settings_produce_a_safe_plan() {
        let s = ClickSettings::default();
        let plan = s.plan(&[SCREEN]).unwrap();
        assert_eq!(plan.period_ns, 100 * NS_PER_MS);
        assert_eq!(plan.button, MouseButton::Left);
        assert_eq!(plan.kind, ClickKind::Single);
        assert_eq!(plan.stop, StopCondition::Never);
        assert_eq!(plan.target, Target::Cursor);
        assert_eq!(plan.start_delay_ns, 0);
        assert_eq!(plan.hold_ns, 0);
        assert!(s.cautions().is_empty());
    }

    #[test]
    fn fixed_point_must_be_on_a_display() {
        let mut s = ClickSettings {
            location: LocationSettings { mode: LocationMode::Fixed, x: 2000, y: 10 },
            ..ClickSettings::default()
        };
        assert_eq!(s.plan(&[SCREEN]), Err(vec![Issue::PointOffScreen { x: 2000, y: 10 }]));
        let second = ScreenRect { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let plan = s.plan(&[SCREEN, second]).unwrap();
        assert_eq!(plan.target, Target::Point { x: 2000, y: 10 });
        // Negative coordinates are valid on monitors left of the primary.
        let left = ScreenRect { left: -2560, top: -200, right: 0, bottom: 1240 };
        s.location.x = -5;
        s.location.y = -100;
        assert!(s.plan(&[SCREEN, left]).is_ok());
        // Edges are exclusive on the right/bottom.
        s.location.x = 1920;
        s.location.y = 0;
        assert!(s.plan(&[SCREEN]).is_err());
        s.location.x = 1919;
        s.location.y = 1079;
        assert!(s.plan(&[SCREEN]).is_ok());
    }

    #[test]
    fn inactive_modes_do_not_block_start() {
        let mut s = ClickSettings::default();
        s.repeat.count = 0; // invalid, but Count mode is not active
        s.location.x = 99_999_999; // invalid, but Fixed mode is not active
        assert!(s.plan(&[SCREEN]).is_ok());
        s.repeat.mode = RepeatMode::Count;
        assert_eq!(s.plan(&[SCREEN]), Err(vec![Issue::Count]));
    }

    #[test]
    fn stop_conditions() {
        let mut s = ClickSettings::default();
        s.repeat.mode = RepeatMode::Count;
        s.repeat.count = 25;
        assert_eq!(s.plan(&[SCREEN]).unwrap().stop, StopCondition::AfterCount(25));
        s.repeat.mode = RepeatMode::Duration;
        s.repeat.duration = DurationSpec::new(Milli::from_int(2), DurationUnit::Minutes);
        assert_eq!(s.plan(&[SCREEN]).unwrap().stop, StopCondition::AfterDuration(120 * NS_PER_S));
    }

    #[test]
    fn press_duration_must_fit_interval() {
        let mut s = ClickSettings { press_duration_ms: 99, ..ClickSettings::default() }; // 100 ms
        assert!(s.plan(&[SCREEN]).is_ok());
        s.press_duration_ms = 100;
        assert_eq!(s.plan(&[SCREEN]), Err(vec![Issue::PressLongerThanInterval]));
        s.kind = ClickKind::Double;
        s.press_duration_ms = 33;
        assert!(s.plan(&[SCREEN]).is_ok());
        s.press_duration_ms = 34;
        assert!(s.plan(&[SCREEN]).is_err());
        s.press_duration_ms = MAX_HOLD_MS + 1;
        assert!(s.plan(&[SCREEN]).unwrap_err().contains(&Issue::PressDuration));
    }

    #[test]
    fn rate_cautions() {
        let mut s = ClickSettings {
            interval: IntervalSpec::new(Milli::from_int(20), IntervalUnit::Milliseconds),
            ..ClickSettings::default()
        };
        assert!(s.cautions().is_empty()); // exactly 50/s
        s.interval = IntervalSpec::new(Milli::from_int(10), IntervalUnit::Milliseconds);
        assert_eq!(s.cautions(), vec![Caution::HighRate { presses_per_s: 100 }]);
        s.kind = ClickKind::Double;
        assert_eq!(s.cautions(), vec![Caution::HighRate { presses_per_s: 200 }]);
        s.interval = IntervalSpec::new(Milli::from_int(1), IntervalUnit::Milliseconds);
        assert_eq!(s.cautions(), vec![Caution::VeryHighRate { presses_per_s: 2000 }]);
        s.interval = IntervalSpec::new(Milli::from_int(1), IntervalUnit::Seconds);
        s.press_duration_ms = 200;
        assert_eq!(s.cautions(), vec![Caution::SlowDoubleClick]);
    }

    #[test]
    fn serde_uses_stable_names_and_defaults_missing_fields() {
        let s = ClickSettings::default();
        let json = serde_json::to_value(s).unwrap();
        assert_eq!(json["clickType"], "single");
        assert_eq!(json["repeat"]["mode"], "untilStopped");
        assert_eq!(json["location"]["mode"], "cursor");
        assert_eq!(json["pressDurationMs"], 0);
        let partial: ClickSettings = serde_json::from_str(r#"{"button":"right","futureField":true}"#).unwrap();
        assert_eq!(partial.button, MouseButton::Right);
        assert_eq!(partial.interval, IntervalSpec::default());
    }
}
