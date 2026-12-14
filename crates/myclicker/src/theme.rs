//! Colors for the light, dark and high-contrast themes.
//!
//! Text colors are chosen for at least 4.5:1 contrast against the surfaces
//! they sit on. In Windows high-contrast mode every color comes from the
//! user's system colors instead.

/// Straight-alpha RGBA, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn hex(rgb: u32) -> Color {
        Color {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub fn alpha(self, a: f32) -> Color {
        Color { a: self.a * a, ..self }
    }

    /// Linear interpolation from `self` (t = 0) to `other` (t = 1).
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        Color {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// From a Win32 COLORREF (0x00BBGGRR).
    pub fn from_colorref(c: u32) -> Color {
        Color::hex(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
    }

    /// As a Win32 COLORREF.
    pub fn to_colorref(self) -> u32 {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        c(self.r) | (c(self.g) << 8) | (c(self.b) << 16)
    }

    fn channel(v: f32) -> f32 {
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    }

    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        0.2126 * Self::channel(self.r) + 0.7152 * Self::channel(self.g) + 0.0722 * Self::channel(self.b)
    }

    /// WCAG contrast ratio.
    #[cfg(test)]
    pub fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
}

/// Which palette is in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    HighContrast,
}

/// Every color the UI uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub mode: Mode,
    pub bg: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_pressed: Color,
    pub raised: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_disabled: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    pub on_accent: Color,
    pub accent_text: Color,
    pub accent_soft: Color,
    pub focus: Color,
    pub danger: Color,
    pub danger_hover: Color,
    pub on_danger: Color,
    pub danger_text: Color,
    pub warning_text: Color,
    pub warning_soft: Color,
    pub success: Color,
    pub field: Color,
    pub track: Color,
    pub thumb: Color,
    pub shadow: Color,
    pub scrim: Color,
    pub wordmark_my: Color,
}

impl Theme {
    pub fn light() -> Theme {
        Theme {
            mode: Mode::Light,
            bg: Color::hex(0xF5F5FA),
            surface: Color::hex(0xFFFFFF),
            surface_hover: Color::hex(0xEFEFF6),
            surface_pressed: Color::hex(0xE5E5EF),
            raised: Color::hex(0xFFFFFF),
            border: Color::hex(0xE0E0EA),
            border_strong: Color::hex(0x8B8FA8),
            text: Color::hex(0x0C1033),
            text_secondary: Color::hex(0x585D7A),
            text_disabled: Color::hex(0x9A9DB2),
            accent: Color::hex(0x4330E8),
            accent_hover: Color::hex(0x3A27D8),
            accent_pressed: Color::hex(0x301EC2),
            on_accent: Color::hex(0xFFFFFF),
            accent_text: Color::hex(0x3F22E6),
            accent_soft: Color::hex(0xECEAFE),
            focus: Color::hex(0x4330E8),
            danger: Color::hex(0xC62A3D),
            danger_hover: Color::hex(0xB02435),
            on_danger: Color::hex(0xFFFFFF),
            danger_text: Color::hex(0xB3261E),
            warning_text: Color::hex(0x8A5300),
            warning_soft: Color::hex(0xFFF3DD),
            success: Color::hex(0x0E7A48),
            field: Color::hex(0xFFFFFF),
            track: Color::hex(0xE9E9F1),
            thumb: Color::hex(0xFFFFFF),
            shadow: Color::hex(0x0C1033).alpha(0.10),
            scrim: Color::hex(0x0C1033).alpha(0.18),
            wordmark_my: Color::hex(0x3F22E6),
        }
    }

    pub fn dark() -> Theme {
        Theme {
            mode: Mode::Dark,
            bg: Color::hex(0x0E0F1A),
            surface: Color::hex(0x171827),
            surface_hover: Color::hex(0x1F2134),
            surface_pressed: Color::hex(0x272A40),
            raised: Color::hex(0x1C1E30),
            border: Color::hex(0x2A2C43),
            border_strong: Color::hex(0x7A7E9E),
            text: Color::hex(0xECECF8),
            text_secondary: Color::hex(0xA4A7C3),
            text_disabled: Color::hex(0x5E6182),
            accent: Color::hex(0x6A5CFF),
            accent_hover: Color::hex(0x5F50F5),
            accent_pressed: Color::hex(0x5446E6),
            on_accent: Color::hex(0xFFFFFF),
            accent_text: Color::hex(0xA39AFF),
            accent_soft: Color::hex(0x24224C),
            focus: Color::hex(0xA39AFF),
            danger: Color::hex(0xD5344A),
            danger_hover: Color::hex(0xE0435A),
            on_danger: Color::hex(0xFFFFFF),
            danger_text: Color::hex(0xFF8A96),
            warning_text: Color::hex(0xF2B657),
            warning_soft: Color::hex(0x2E2615),
            success: Color::hex(0x4CC38A),
            field: Color::hex(0x121320),
            track: Color::hex(0x1F2134),
            thumb: Color::hex(0x31344F),
            shadow: Color::hex(0x000000).alpha(0.45),
            scrim: Color::hex(0x000000).alpha(0.40),
            wordmark_my: Color::hex(0xA39AFF),
        }
    }

    /// Built from the user's high-contrast system colors.
    pub fn high_contrast(sys: &SystemColors) -> Theme {
        let s = sys;
        Theme {
            mode: Mode::HighContrast,
            bg: s.window,
            surface: s.window,
            surface_hover: s.window,
            surface_pressed: s.window,
            raised: s.window,
            border: s.window_text,
            border_strong: s.window_text,
            text: s.window_text,
            text_secondary: s.window_text,
            text_disabled: s.gray_text,
            accent: s.highlight,
            accent_hover: s.highlight,
            accent_pressed: s.highlight,
            on_accent: s.highlight_text,
            accent_text: s.hotlight,
            accent_soft: s.window,
            focus: s.window_text,
            danger: s.highlight,
            danger_hover: s.highlight,
            on_danger: s.highlight_text,
            danger_text: s.window_text,
            warning_text: s.window_text,
            warning_soft: s.window,
            success: s.window_text,
            field: s.window,
            track: s.window,
            thumb: s.highlight,
            shadow: Color::TRANSPARENT,
            scrim: Color::TRANSPARENT,
            wordmark_my: s.window_text,
        }
    }

    pub fn is_dark(&self) -> bool {
        match self.mode {
            Mode::Dark => true,
            Mode::Light => false,
            Mode::HighContrast => self.bg.luminance() < 0.3,
        }
    }

    pub fn high_contrast_mode(&self) -> bool {
        self.mode == Mode::HighContrast
    }
}

/// The subset of Win32 system colors used in high-contrast mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemColors {
    pub window: Color,
    pub window_text: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub gray_text: Color,
    pub hotlight: Color,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(t: &Theme) {
        let min = 4.5;
        for (name, fg, bg) in [
            ("text/bg", t.text, t.bg),
            ("text/surface", t.text, t.surface),
            ("secondary/bg", t.text_secondary, t.bg),
            ("secondary/surface", t.text_secondary, t.surface),
            ("on_accent/accent", t.on_accent, t.accent),
            ("on_accent/accent_hover", t.on_accent, t.accent_hover),
            ("on_danger/danger", t.on_danger, t.danger),
            ("accent_text/bg", t.accent_text, t.bg),
            ("accent_text/surface", t.accent_text, t.surface),
            ("danger_text/surface", t.danger_text, t.surface),
            ("warning_text/surface", t.warning_text, t.surface),
            ("text/accent_soft", t.text, t.accent_soft),
            ("text/raised", t.text, t.raised),
        ] {
            let c = fg.contrast(bg);
            assert!(c >= min, "{:?} {name}: contrast {c:.2} < {min}", t.mode);
        }
        // Non-text UI parts (field borders, focus ring) need 3:1.
        for (name, fg, bg) in [("border_strong/surface", t.border_strong, t.surface), ("focus/bg", t.focus, t.bg)] {
            let c = fg.contrast(bg);
            assert!(c >= 3.0, "{:?} {name}: contrast {c:.2} < 3", t.mode);
        }
    }

    #[test]
    fn palettes_meet_contrast_minimums() {
        check(&Theme::light());
        check(&Theme::dark());
    }

    #[test]
    fn colorref_round_trip() {
        let c = Color::hex(0x123456);
        assert_eq!(c.to_colorref(), 0x563412);
        assert_eq!(Color::from_colorref(0x563412), c);
    }
}
