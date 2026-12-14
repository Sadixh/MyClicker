//! A display list: what the UI wants drawn, independent of Direct2D, so the
//! layout and widget code can be tested without a window.

use crate::geom::{Point, Rect};
use crate::theme::Color;

/// Font size and weight. Sizes are in DIPs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextStyle {
    /// Size × 10 (so the style can be hashed).
    pub size10: u16,
    pub weight: u16,
}

impl TextStyle {
    pub const fn new(size: f32, weight: u16) -> TextStyle {
        TextStyle { size10: (size * 10.0) as u16, weight }
    }

    pub fn size(self) -> f32 {
        f32::from(self.size10) / 10.0
    }
}

pub const CAPTION: TextStyle = TextStyle::new(12.0, 400);
pub const LABEL: TextStyle = TextStyle::new(12.0, 600);
pub const BODY: TextStyle = TextStyle::new(13.5, 400);
pub const BODY_STRONG: TextStyle = TextStyle::new(13.5, 600);
pub const TITLE: TextStyle = TextStyle::new(15.0, 600);
pub const WORDMARK: TextStyle = TextStyle::new(16.0, 700);
pub const DISPLAY: TextStyle = TextStyle::new(24.0, 600);

/// Icon glyphs from the Windows icon font (Segoe Fluent Icons on Windows 11,
/// Segoe MDL2 Assets on Windows 10; both ship with Windows).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Settings,
    ChevronDown,
    ChevronRight,
    Add,
    Copy,
    Rename,
    Delete,
    Import,
    Export,
    Back,
    Warning,
    Info,
    Check,
    Close,
    Reset,
    Folder,
    Play,
    Stop,
}

impl Icon {
    pub const fn glyph(self) -> char {
        match self {
            Icon::Settings => '\u{E713}',
            Icon::ChevronDown => '\u{E70D}',
            Icon::ChevronRight => '\u{E76C}',
            Icon::Add => '\u{E710}',
            Icon::Copy => '\u{E8C8}',
            Icon::Rename => '\u{E8AC}',
            Icon::Delete => '\u{E74D}',
            Icon::Import => '\u{E8B5}',
            Icon::Export => '\u{EDE1}',
            Icon::Back => '\u{E72B}',
            Icon::Warning => '\u{E7BA}',
            Icon::Info => '\u{E946}',
            Icon::Check => '\u{E73E}',
            Icon::Close => '\u{E711}',
            Icon::Reset => '\u{E72C}',
            Icon::Folder => '\u{E838}',
            Icon::Play => '\u{E768}',
            Icon::Stop => '\u{E71A}',
        }
    }
}

/// Horizontal text alignment inside a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Fill {
        rect: Rect,
        radius: f32,
        color: Color,
    },
    Stroke {
        rect: Rect,
        radius: f32,
        color: Color,
        width: f32,
    },
    Line {
        a: Point,
        b: Point,
        color: Color,
        width: f32,
    },
    Circle {
        center: Point,
        radius: f32,
        color: Color,
        stroke: Option<f32>,
    },
    /// Single line, vertically centered in `rect`, ellipsized if too wide.
    Text {
        rect: Rect,
        text: String,
        style: TextStyle,
        color: Color,
        align: Align,
    },
    /// Wrapped paragraph starting at the top of `rect`.
    Paragraph {
        rect: Rect,
        text: String,
        style: TextStyle,
        color: Color,
    },
    Icon {
        center: Point,
        icon: Icon,
        size: f32,
        color: Color,
        rotate: f32,
    },
    Logo {
        rect: Rect,
        opacity: f32,
    },
    Shadow {
        rect: Rect,
        radius: f32,
        color: Color,
    },
    PushClip(Rect),
    PopClip,
}

/// Commands in paint order, with an opacity stack applied as they are added.
#[derive(Default, Debug)]
pub struct DrawList {
    pub cmds: Vec<Cmd>,
    opacity: Vec<f32>,
}

impl DrawList {
    fn alpha(&self) -> f32 {
        self.opacity.iter().product()
    }

    pub fn push_opacity(&mut self, a: f32) {
        self.opacity.push(a.clamp(0.0, 1.0));
    }

    pub fn pop_opacity(&mut self) {
        self.opacity.pop();
    }

    pub fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        let color = color.alpha(self.alpha());
        if color.a > 0.0 {
            self.cmds.push(Cmd::Fill { rect, radius, color });
        }
    }

    pub fn stroke(&mut self, rect: Rect, radius: f32, color: Color, width: f32) {
        let color = color.alpha(self.alpha());
        if color.a > 0.0 {
            self.cmds.push(Cmd::Stroke { rect, radius, color, width });
        }
    }

    pub fn line(&mut self, a: Point, b: Point, color: Color, width: f32) {
        let color = color.alpha(self.alpha());
        self.cmds.push(Cmd::Line { a, b, color, width });
    }

    pub fn circle(&mut self, center: Point, radius: f32, color: Color, stroke: Option<f32>) {
        let color = color.alpha(self.alpha());
        self.cmds.push(Cmd::Circle { center, radius, color, stroke });
    }

    pub fn text(&mut self, rect: Rect, text: impl Into<String>, style: TextStyle, color: Color, align: Align) {
        let color = color.alpha(self.alpha());
        self.cmds.push(Cmd::Text { rect, text: text.into(), style, color, align });
    }

    pub fn paragraph(&mut self, rect: Rect, text: impl Into<String>, style: TextStyle, color: Color) {
        let color = color.alpha(self.alpha());
        self.cmds.push(Cmd::Paragraph { rect, text: text.into(), style, color });
    }

    pub fn icon(&mut self, center: Point, icon: Icon, size: f32, color: Color) {
        self.icon_rotated(center, icon, size, color, 0.0);
    }

    pub fn icon_rotated(&mut self, center: Point, icon: Icon, size: f32, color: Color, rotate: f32) {
        let color = color.alpha(self.alpha());
        self.cmds.push(Cmd::Icon { center, icon, size, color, rotate });
    }

    pub fn logo(&mut self, rect: Rect) {
        let opacity = self.alpha();
        self.cmds.push(Cmd::Logo { rect, opacity });
    }

    pub fn shadow(&mut self, rect: Rect, radius: f32, color: Color) {
        let color = color.alpha(self.alpha());
        if color.a > 0.0 {
            self.cmds.push(Cmd::Shadow { rect, radius, color });
        }
    }

    pub fn push_clip(&mut self, rect: Rect) {
        self.cmds.push(Cmd::PushClip(rect));
    }

    pub fn pop_clip(&mut self) {
        self.cmds.push(Cmd::PopClip);
    }

    /// All text in the list (used by tests).
    #[cfg(test)]
    pub fn texts(&self) -> Vec<&str> {
        self.cmds
            .iter()
            .filter_map(|c| match c {
                Cmd::Text { text, .. } | Cmd::Paragraph { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}
