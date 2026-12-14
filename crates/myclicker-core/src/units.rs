//! Exact decimal numbers and time units.
//!
//! User-entered values are stored as fixed-point thousandths ([`Milli`]) so that
//! "0.1" stays exactly 0.1 across parsing, conversion, saving and display.
//! Floating point never touches a value the user typed.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Nanoseconds per millisecond.
pub const NS_PER_MS: u64 = 1_000_000;
/// Nanoseconds per second.
pub const NS_PER_S: u64 = 1_000_000_000;

/// Shortest allowed click period: 1 ms (1000 clicks per second).
pub const MIN_PERIOD_NS: u64 = NS_PER_MS;
/// Longest allowed click period: 24 hours.
pub const MAX_PERIOD_NS: u64 = 24 * 3600 * NS_PER_S;
/// Longest allowed "repeat for" duration: 100 hours.
pub const MAX_RUN_DURATION_NS: u64 = 100 * 3600 * NS_PER_S;

/// Longest text accepted by number fields. Anything longer is a typo.
pub const MAX_NUMBER_LEN: usize = 15;

/// A non-negative decimal with exactly three fractional digits (value × 1000).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Milli(pub u64);

/// Largest representable [`Milli`] value accepted from input (one trillion).
pub const MAX_MILLI: u64 = 1_000_000_000_000_000;

/// Why a number could not be parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberError {
    /// Nothing was entered.
    Empty,
    /// The text is not a number.
    Invalid,
    /// A whole number was required.
    NotInteger,
    /// More than three digits after the decimal separator.
    TooManyDecimals,
    /// A comma followed by three digits could be a thousands separator.
    Ambiguous,
    /// The number is too large to be meaningful.
    TooLarge,
}

impl fmt::Display for NumberError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NumberError::Empty => "Enter a value",
            NumberError::Invalid => "Enter a number",
            NumberError::NotInteger => "Enter a whole number",
            NumberError::TooManyDecimals => "Use at most 3 decimal places",
            NumberError::Ambiguous => "Use . for decimals, without thousands separators",
            NumberError::TooLarge => "Value is too large",
        })
    }
}

impl std::error::Error for NumberError {}

impl Milli {
    /// Zero.
    pub const ZERO: Milli = Milli(0);

    /// Builds a value from a whole number.
    pub const fn from_int(v: u64) -> Milli {
        Milli(v.saturating_mul(1000))
    }

    /// Parses a non-negative decimal such as `12`, `0.5` or `1,25`.
    ///
    /// Both `.` and `,` are accepted as the decimal separator so the field works
    /// with any keyboard layout. A comma followed by exactly three digits after a
    /// non-zero integer part (`1,000`) is rejected as ambiguous: reading it as
    /// one would silently make an interval 1000 times faster than intended.
    pub fn parse(text: &str) -> Result<Milli, NumberError> {
        let s = text.trim();
        if s.is_empty() {
            return Err(NumberError::Empty);
        }
        if s.len() > MAX_NUMBER_LEN {
            return Err(NumberError::TooLarge);
        }
        let mut int_part = s;
        let mut frac_part = "";
        let mut sep = None;
        if let Some(pos) = s.find(['.', ',']) {
            sep = Some(s.as_bytes()[pos]);
            int_part = &s[..pos];
            frac_part = &s[pos + 1..];
        }
        let digits_only = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
        if !digits_only(int_part) || !digits_only(frac_part) {
            return Err(NumberError::Invalid);
        }
        if int_part.is_empty() && frac_part.is_empty() {
            return Err(NumberError::Invalid);
        }
        if sep == Some(b',') && frac_part.len() == 3 && !int_part.is_empty() && int_part.bytes().any(|b| b != b'0') {
            return Err(NumberError::Ambiguous);
        }
        if frac_part.len() > 3 {
            return Err(NumberError::TooManyDecimals);
        }
        let int_value: u64 =
            if int_part.is_empty() { 0 } else { int_part.parse().map_err(|_| NumberError::TooLarge)? };
        let mut frac_value: u64 = 0;
        for i in 0..3 {
            frac_value *= 10;
            if let Some(d) = frac_part.as_bytes().get(i) {
                frac_value += u64::from(d - b'0');
            }
        }
        let total = int_value.checked_mul(1000).and_then(|v| v.checked_add(frac_value)).ok_or(NumberError::TooLarge)?;
        if total > MAX_MILLI {
            return Err(NumberError::TooLarge);
        }
        Ok(Milli(total))
    }

    /// Parses a non-negative whole number (no decimal separator allowed).
    pub fn parse_integer(text: &str) -> Result<u64, NumberError> {
        let s = text.trim();
        if s.is_empty() {
            return Err(NumberError::Empty);
        }
        if s.len() > MAX_NUMBER_LEN {
            return Err(NumberError::TooLarge);
        }
        if s.bytes().any(|b| b == b'.' || b == b',') {
            return Err(NumberError::NotInteger);
        }
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(NumberError::Invalid);
        }
        s.parse().map_err(|_| NumberError::TooLarge)
    }

    /// Parses a whole number that may be negative (screen coordinates).
    pub fn parse_signed(text: &str) -> Result<i64, NumberError> {
        let s = text.trim();
        let (neg, rest) = match s.strip_prefix(['-', '\u{2212}']) {
            Some(r) => (true, r),
            None => (false, s),
        };
        let v = Milli::parse_integer(rest)?;
        let v = i64::try_from(v).map_err(|_| NumberError::TooLarge)?;
        Ok(if neg { -v } else { v })
    }

    /// Whole part, rounded toward zero.
    pub const fn whole(self) -> u64 {
        self.0 / 1000
    }

    /// True when there is no fractional part.
    pub const fn is_whole(self) -> bool {
        self.0.is_multiple_of(1000)
    }

    /// The value as a float, for display-only calculations.
    pub fn as_f64(self) -> f64 {
        self.0 as f64 / 1000.0
    }

    /// Converts from a float (used for JSON). Rounds to the nearest thousandth.
    pub fn from_f64(v: f64) -> Option<Milli> {
        if !v.is_finite() || v < 0.0 {
            return None;
        }
        let scaled = (v * 1000.0).round();
        if scaled > MAX_MILLI as f64 {
            return None;
        }
        Some(Milli(scaled as u64))
    }
}

impl fmt::Display for Milli {
    /// Formats with up to three decimals, trailing zeros removed: `12.5`, `100`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = self.0 / 1000;
        let frac = self.0 % 1000;
        if frac == 0 {
            return write!(f, "{whole}");
        }
        let mut frac_str = format!("{frac:03}");
        while frac_str.ends_with('0') {
            frac_str.pop();
        }
        write!(f, "{whole}.{frac_str}")
    }
}

impl Serialize for Milli {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.is_whole() { s.serialize_u64(self.whole()) } else { s.serialize_f64(self.as_f64()) }
    }
}

impl<'de> Deserialize<'de> for Milli {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = f64::deserialize(d)?;
        Milli::from_f64(v).ok_or_else(|| serde::de::Error::custom("expected a non-negative number"))
    }
}

/// Unit of the click interval field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IntervalUnit {
    /// Milliseconds between clicks.
    #[default]
    #[serde(rename = "ms")]
    Milliseconds,
    /// Seconds between clicks.
    #[serde(rename = "s")]
    Seconds,
    /// Minutes between clicks.
    #[serde(rename = "min")]
    Minutes,
    /// Hours between clicks.
    #[serde(rename = "h")]
    Hours,
    /// Clicks per second (a rate rather than a period).
    #[serde(rename = "cps")]
    ClicksPerSecond,
}

impl IntervalUnit {
    /// All units in display order.
    pub const ALL: [IntervalUnit; 5] = [
        IntervalUnit::Milliseconds,
        IntervalUnit::Seconds,
        IntervalUnit::Minutes,
        IntervalUnit::Hours,
        IntervalUnit::ClicksPerSecond,
    ];

    /// Short label used on segmented controls.
    pub const fn short_label(self) -> &'static str {
        match self {
            IntervalUnit::Milliseconds => "ms",
            IntervalUnit::Seconds => "s",
            IntervalUnit::Minutes => "min",
            IntervalUnit::Hours => "h",
            IntervalUnit::ClicksPerSecond => "CPS",
        }
    }

    /// Full name for screen readers.
    pub const fn long_label(self) -> &'static str {
        match self {
            IntervalUnit::Milliseconds => "milliseconds",
            IntervalUnit::Seconds => "seconds",
            IntervalUnit::Minutes => "minutes",
            IntervalUnit::Hours => "hours",
            IntervalUnit::ClicksPerSecond => "clicks per second",
        }
    }

    const fn ns_per_unit(self) -> Option<u64> {
        match self {
            IntervalUnit::Milliseconds => Some(NS_PER_MS),
            IntervalUnit::Seconds => Some(NS_PER_S),
            IntervalUnit::Minutes => Some(60 * NS_PER_S),
            IntervalUnit::Hours => Some(3600 * NS_PER_S),
            IntervalUnit::ClicksPerSecond => None,
        }
    }
}

/// The click interval exactly as the user entered it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IntervalSpec {
    /// The entered number.
    pub value: Milli,
    /// The unit it was entered in.
    pub unit: IntervalUnit,
}

impl Default for IntervalSpec {
    fn default() -> Self {
        IntervalSpec { value: Milli::from_int(100), unit: IntervalUnit::Milliseconds }
    }
}

/// Why an interval is unusable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntervalError {
    /// Zero interval or zero rate.
    Zero,
    /// Faster than one click per millisecond.
    TooFast,
    /// Slower than one click per day.
    TooSlow,
}

impl fmt::Display for IntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IntervalError::Zero => "Must be greater than zero",
            IntervalError::TooFast => "Fastest allowed is 1 ms (1000 clicks per second)",
            IntervalError::TooSlow => "Slowest allowed is once every 24 hours",
        })
    }
}

impl std::error::Error for IntervalError {}

impl IntervalSpec {
    /// Creates a spec.
    pub const fn new(value: Milli, unit: IntervalUnit) -> Self {
        IntervalSpec { value, unit }
    }

    /// The period between clicks in nanoseconds, validated against the allowed range.
    pub fn period_ns(&self) -> Result<u64, IntervalError> {
        if self.value.0 == 0 {
            return Err(IntervalError::Zero);
        }
        let ns: u128 = match self.unit.ns_per_unit() {
            // value.0 is in thousandths of the unit.
            Some(per) => u128::from(self.value.0) * u128::from(per) / 1000,
            // period = 1 / rate seconds = 1e9 * 1000 / value.0 ns, rounded.
            None => {
                let num = 1_000_000_000_000u128;
                let den = u128::from(self.value.0);
                (num + den / 2) / den
            }
        };
        if ns < u128::from(MIN_PERIOD_NS) {
            return Err(IntervalError::TooFast);
        }
        if ns > u128::from(MAX_PERIOD_NS) {
            return Err(IntervalError::TooSlow);
        }
        Ok(ns as u64)
    }

    /// Re-expresses the same speed in another unit, if it survives rounding to
    /// three decimals. Returns `None` when the conversion would lose the value
    /// (for example 1 ms expressed in hours).
    pub fn convert_to(&self, unit: IntervalUnit) -> Option<IntervalSpec> {
        if unit == self.unit {
            return Some(*self);
        }
        let ns = u128::from(self.period_ns().ok()?);
        let value = match unit.ns_per_unit() {
            Some(per) => {
                let per = u128::from(per);
                (ns * 1000 + per / 2) / per
            }
            None => (1_000_000_000_000u128 + ns / 2) / ns,
        };
        if value == 0 || value > u128::from(MAX_MILLI) {
            return None;
        }
        let candidate = IntervalSpec::new(Milli(value as u64), unit);
        // Reject conversions that drift by more than 1% (heavy rounding).
        let back = u128::from(candidate.period_ns().ok()?);
        let diff = back.abs_diff(ns);
        if diff * 100 > ns {
            return None;
        }
        Some(candidate)
    }
}

/// Unit of the "repeat for" duration field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DurationUnit {
    /// Seconds.
    #[default]
    #[serde(rename = "s")]
    Seconds,
    /// Minutes.
    #[serde(rename = "min")]
    Minutes,
    /// Hours.
    #[serde(rename = "h")]
    Hours,
}

impl DurationUnit {
    /// All units in display order.
    pub const ALL: [DurationUnit; 3] = [DurationUnit::Seconds, DurationUnit::Minutes, DurationUnit::Hours];

    /// Short label.
    pub const fn short_label(self) -> &'static str {
        match self {
            DurationUnit::Seconds => "s",
            DurationUnit::Minutes => "min",
            DurationUnit::Hours => "h",
        }
    }

    /// Full name for screen readers.
    pub const fn long_label(self) -> &'static str {
        match self {
            DurationUnit::Seconds => "seconds",
            DurationUnit::Minutes => "minutes",
            DurationUnit::Hours => "hours",
        }
    }

    const fn ns_per_unit(self) -> u64 {
        match self {
            DurationUnit::Seconds => NS_PER_S,
            DurationUnit::Minutes => 60 * NS_PER_S,
            DurationUnit::Hours => 3600 * NS_PER_S,
        }
    }
}

/// A run duration as entered by the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DurationSpec {
    /// The entered number.
    pub value: Milli,
    /// Its unit.
    pub unit: DurationUnit,
}

impl Default for DurationSpec {
    fn default() -> Self {
        DurationSpec { value: Milli::from_int(30), unit: DurationUnit::Seconds }
    }
}

/// Why a duration is unusable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurationError {
    /// Zero length.
    Zero,
    /// Longer than [`MAX_RUN_DURATION_NS`].
    TooLong,
}

impl fmt::Display for DurationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DurationError::Zero => "Must be greater than zero",
            DurationError::TooLong => "Longest allowed is 100 hours",
        })
    }
}

impl std::error::Error for DurationError {}

impl DurationSpec {
    /// Creates a spec.
    pub const fn new(value: Milli, unit: DurationUnit) -> Self {
        DurationSpec { value, unit }
    }

    /// Total length in nanoseconds.
    pub fn total_ns(&self) -> Result<u64, DurationError> {
        if self.value.0 == 0 {
            return Err(DurationError::Zero);
        }
        let ns = u128::from(self.value.0) * u128::from(self.unit.ns_per_unit()) / 1000;
        if ns == 0 {
            return Err(DurationError::Zero);
        }
        if ns > u128::from(MAX_RUN_DURATION_NS) {
            return Err(DurationError::TooLong);
        }
        Ok(ns as u64)
    }
}

/// Formats a nanosecond period compactly for hints, e.g. `250 ms`, `1.5 s`.
pub fn describe_period(ns: u64) -> String {
    // Rounds `ns` to `decimals` places of `unit` and returns it as a Milli.
    fn in_unit(ns: u64, unit: u64, decimals: u32) -> Milli {
        let scale = 10u128.pow(decimals);
        let unit = u128::from(unit);
        let scaled = (u128::from(ns) * scale + unit / 2) / unit;
        Milli((scaled * (1000 / scale)) as u64)
    }
    if ns < NS_PER_S {
        format!("{} ms", in_unit(ns, NS_PER_MS, 3))
    } else if ns < 60 * NS_PER_S {
        format!("{} s", in_unit(ns, NS_PER_S, 3))
    } else if ns < 3600 * NS_PER_S {
        format!("{} min", in_unit(ns, 60 * NS_PER_S, 1))
    } else {
        format!("{} h", in_unit(ns, 3600 * NS_PER_S, 1))
    }
}

/// Formats a click rate for hints, e.g. `10 clicks per second`, `1 click every 2 s`.
pub fn describe_rate(period_ns: u64) -> String {
    if period_ns == 0 {
        return String::new();
    }
    if period_ns <= NS_PER_S {
        // Rate with up to 2 decimals.
        let centi = (100u128 * u128::from(NS_PER_S) + u128::from(period_ns) / 2) / u128::from(period_ns);
        let whole = centi / 100;
        let frac = centi % 100;
        let rate = if frac == 0 {
            format!("{whole}")
        } else if frac.is_multiple_of(10) {
            format!("{whole}.{}", frac / 10)
        } else {
            format!("{whole}.{frac:02}")
        };
        let noun = if centi == 100 { "click" } else { "clicks" };
        format!("{rate} {noun} per second")
    } else {
        format!("1 click every {}", describe_period(period_ns))
    }
}

/// Formats an integer with thin thousands grouping: `12,345`.
pub fn group_thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats elapsed time as `m:ss` or `h:mm:ss`.
pub fn format_elapsed(ns: u64) -> String {
    let total_s = ns / NS_PER_S;
    let h = total_s / 3600;
    let m = (total_s / 60) % 60;
    let s = total_s % 60;
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_decimal_numbers() {
        assert_eq!(Milli::parse("100"), Ok(Milli(100_000)));
        assert_eq!(Milli::parse(" 0.5 "), Ok(Milli(500)));
        assert_eq!(Milli::parse("1,25"), Ok(Milli(1250)));
        assert_eq!(Milli::parse(".5"), Ok(Milli(500)));
        assert_eq!(Milli::parse("5."), Ok(Milli(5000)));
        assert_eq!(Milli::parse("0.001"), Ok(Milli(1)));
        assert_eq!(Milli::parse("0,125"), Ok(Milli(125)));
    }

    #[test]
    fn rejects_bad_numbers() {
        assert_eq!(Milli::parse(""), Err(NumberError::Empty));
        assert_eq!(Milli::parse("   "), Err(NumberError::Empty));
        assert_eq!(Milli::parse("abc"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("-1"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("1e3"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("1.2.3"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("."), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("0.0001"), Err(NumberError::TooManyDecimals));
        assert_eq!(Milli::parse("1,000"), Err(NumberError::Ambiguous));
        assert_eq!(Milli::parse("12,500"), Err(NumberError::Ambiguous));
        assert_eq!(Milli::parse("9999999999999999"), Err(NumberError::TooLarge));
        assert_eq!(Milli::parse("+5"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse("5 0"), Err(NumberError::Invalid));
    }

    #[test]
    fn parses_integers() {
        assert_eq!(Milli::parse_integer("42"), Ok(42));
        assert_eq!(Milli::parse_integer("4.2"), Err(NumberError::NotInteger));
        assert_eq!(Milli::parse_integer("x"), Err(NumberError::Invalid));
        assert_eq!(Milli::parse_signed("-1920"), Ok(-1920));
        assert_eq!(Milli::parse_signed("1080"), Ok(1080));
        assert_eq!(Milli::parse_signed("--1"), Err(NumberError::Invalid));
    }

    #[test]
    fn formats_round_trip() {
        for s in ["0", "1", "0.5", "12.25", "0.001", "100", "999.999"] {
            assert_eq!(Milli::parse(s).unwrap().to_string(), s);
        }
        assert_eq!(Milli(1500).to_string(), "1.5");
        assert_eq!(Milli(1050).to_string(), "1.05");
    }

    #[test]
    fn period_in_every_unit() {
        let p = |v: &str, u| IntervalSpec::new(Milli::parse(v).unwrap(), u).period_ns();
        assert_eq!(p("100", IntervalUnit::Milliseconds), Ok(100 * NS_PER_MS));
        assert_eq!(p("0.5", IntervalUnit::Seconds), Ok(500 * NS_PER_MS));
        assert_eq!(p("2", IntervalUnit::Minutes), Ok(120 * NS_PER_S));
        assert_eq!(p("1", IntervalUnit::Hours), Ok(3600 * NS_PER_S));
        assert_eq!(p("10", IntervalUnit::ClicksPerSecond), Ok(100 * NS_PER_MS));
        assert_eq!(p("3", IntervalUnit::ClicksPerSecond), Ok(333_333_333));
        assert_eq!(p("1000", IntervalUnit::ClicksPerSecond), Ok(NS_PER_MS));
        assert_eq!(p("1", IntervalUnit::Milliseconds), Ok(NS_PER_MS));
    }

    #[test]
    fn period_limits() {
        let p = |v: &str, u| IntervalSpec::new(Milli::parse(v).unwrap(), u).period_ns();
        assert_eq!(p("0", IntervalUnit::Milliseconds), Err(IntervalError::Zero));
        assert_eq!(p("0.999", IntervalUnit::Milliseconds), Err(IntervalError::TooFast));
        assert_eq!(p("1001", IntervalUnit::ClicksPerSecond), Err(IntervalError::TooFast));
        assert_eq!(p("24.001", IntervalUnit::Hours), Err(IntervalError::TooSlow));
        assert_eq!(p("24", IntervalUnit::Hours), Ok(MAX_PERIOD_NS));
        assert_eq!(p("0.001", IntervalUnit::ClicksPerSecond), Ok(1000 * NS_PER_S));
    }

    #[test]
    fn unit_conversion_preserves_speed() {
        let ms100 = IntervalSpec::new(Milli::from_int(100), IntervalUnit::Milliseconds);
        assert_eq!(ms100.convert_to(IntervalUnit::Seconds), Some(IntervalSpec::new(Milli(100), IntervalUnit::Seconds)));
        assert_eq!(
            ms100.convert_to(IntervalUnit::ClicksPerSecond),
            Some(IntervalSpec::new(Milli::from_int(10), IntervalUnit::ClicksPerSecond))
        );
        // 1 ms is not representable in hours with three decimals.
        let ms1 = IntervalSpec::new(Milli::from_int(1), IntervalUnit::Milliseconds);
        assert_eq!(ms1.convert_to(IntervalUnit::Hours), None);
        // 3 CPS -> 333.333 ms
        let cps3 = IntervalSpec::new(Milli::from_int(3), IntervalUnit::ClicksPerSecond);
        assert_eq!(
            cps3.convert_to(IntervalUnit::Milliseconds),
            Some(IntervalSpec::new(Milli(333_333), IntervalUnit::Milliseconds))
        );
    }

    #[test]
    fn durations() {
        let d = DurationSpec::new(Milli::from_int(30), DurationUnit::Seconds);
        assert_eq!(d.total_ns(), Ok(30 * NS_PER_S));
        let d = DurationSpec::new(Milli(1500), DurationUnit::Minutes);
        assert_eq!(d.total_ns(), Ok(90 * NS_PER_S));
        let d = DurationSpec::new(Milli::from_int(101), DurationUnit::Hours);
        assert_eq!(d.total_ns(), Err(DurationError::TooLong));
        let d = DurationSpec::new(Milli::ZERO, DurationUnit::Hours);
        assert_eq!(d.total_ns(), Err(DurationError::Zero));
    }

    #[test]
    fn describes_rates_and_periods() {
        assert_eq!(describe_rate(100 * NS_PER_MS), "10 clicks per second");
        assert_eq!(describe_rate(NS_PER_S), "1 click per second");
        assert_eq!(describe_rate(333_333_333), "3 clicks per second");
        assert_eq!(describe_rate(400 * NS_PER_MS), "2.5 clicks per second");
        assert_eq!(describe_rate(2 * NS_PER_S), "1 click every 2 s");
        assert_eq!(describe_rate(90 * NS_PER_S), "1 click every 1.5 min");
        assert_eq!(describe_period(250 * NS_PER_MS), "250 ms");
        assert_eq!(group_thousands(1234567), "1,234,567");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(format_elapsed(75 * NS_PER_S), "1:15");
        assert_eq!(format_elapsed(3725 * NS_PER_S), "1:02:05");
    }

    #[test]
    fn json_round_trip() {
        let spec = IntervalSpec::new(Milli(12_500), IntervalUnit::ClicksPerSecond);
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(json, r#"{"value":12.5,"unit":"cps"}"#);
        let back: IntervalSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back, spec);
        let whole = IntervalSpec::default();
        assert_eq!(serde_json::to_string(&whole).unwrap(), r#"{"value":100,"unit":"ms"}"#);
        assert!(serde_json::from_str::<IntervalSpec>(r#"{"value":-1,"unit":"ms"}"#).is_err());
        assert!(serde_json::from_str::<IntervalSpec>(r#"{"value":1,"unit":"weeks"}"#).is_err());
    }
}
