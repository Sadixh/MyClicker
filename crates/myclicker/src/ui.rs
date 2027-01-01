//! A small immediate-mode UI toolkit.
//!
//! Each frame the view code calls widget functions with explicit rectangles.
//! A widget handles the current input event, emits draw commands and an
//! accessibility node, and returns what happened. Frames run only in response
//! to input, state changes or a running animation, so an idle window does no
//! work at all.

use crate::draw::{Align, BODY, BODY_STRONG, CAPTION, DrawList, Icon, TextStyle};
use crate::geom::{Point, Rect};
use crate::textedit::{Filter, TextEdit};
use crate::theme::{Color, Theme};
use accesskit::{Action, Invalid, Live, Node, NodeId, Role, Toggled};
use myclicker_core::hotkey::vk;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub type Id = u64;

/// The accessibility root (the window).
pub const ROOT_ID: Id = 1;

/// Stable widget id from a name.
pub const fn id(name: &str) -> Id {
    let b = name.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < b.len() {
        h ^= b[i] as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    h | (1 << 62)
}

/// Child id (list items, segments).
pub const fn sub(parent: Id, i: u64) -> Id {
    let mut h = parent ^ i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    h | (1 << 62)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyMods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// An action requested by assistive technology.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    Click,
    Focus,
    SetValue(String),
    Increment,
    Decrement,
    Expand,
    Collapse,
}

/// The input that triggered this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Just redraw.
    None,
    MouseMove,
    MouseDown(Point),
    MouseUp(Point),
    /// `delta` in DIPs; positive scrolls content up (towards the top).
    Wheel {
        pos: Point,
        delta: f32,
    },
    Key {
        vk: u16,
        mods: KeyMods,
    },
    Char(char),
    Action {
        target: Id,
        action: UiAction,
    },
}

/// Mouse cursor to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
}

/// What the toolkit needs from the platform.
pub trait Host {
    fn text_width(&self, text: &str, style: TextStyle) -> f32;
    fn line_height(&self, style: TextStyle) -> f32;
    fn paragraph_height(&self, text: &str, style: TextStyle, width: f32) -> f32;
    /// X offset of the caret before char `index`.
    fn caret_x(&self, text: &str, style: TextStyle, index: usize) -> f32;
    /// Char index nearest to `x`.
    fn hit_index(&self, text: &str, style: TextStyle, x: f32) -> usize;
    fn clipboard_get(&self) -> Option<String>;
}

#[derive(Clone, Copy, Debug)]
struct Anim {
    from: f32,
    to: f32,
    start: Instant,
    dur_ms: f32,
}

/// How long the pointer (or keyboard focus) rests on an icon button before
/// its name appears.
const TIP_DELAY: Duration = Duration::from_millis(500);

/// The icon button a tooltip belongs to.
#[derive(Clone, Copy, Debug)]
struct Tip {
    id: Id,
    since: Instant,
    /// Clicked or a key was pressed: hidden until the pointer leaves.
    dismissed: bool,
}

/// State kept between frames.
#[derive(Debug)]
pub struct Memory {
    tip: Option<Tip>,
    pub focus: Option<Id>,
    /// Show focus rings (keyboard navigation in progress).
    pub focus_visible: bool,
    /// Widget under a pressed mouse button.
    pub active: Option<Id>,
    pub mouse: Option<Point>,
    pub edit: Option<(Id, TextEdit)>,
    pub caret_visible: bool,
    pub reduced_motion: bool,
    pub scroll: HashMap<Id, f32>,
    scroll_content: HashMap<Id, f32>,
    anims: HashMap<Id, Anim>,
    want_scroll_to_focus: bool,
}

impl Default for Memory {
    fn default() -> Self {
        Memory {
            tip: None,
            focus: None,
            focus_visible: false,
            active: None,
            mouse: None,
            edit: None,
            caret_visible: true,
            reduced_motion: false,
            scroll: HashMap::new(),
            scroll_content: HashMap::new(),
            anims: HashMap::new(),
            want_scroll_to_focus: false,
        }
    }
}

impl Memory {
    pub fn set_focus(&mut self, id: Option<Id>, visible: bool) {
        if self.focus != id {
            self.focus = id;
            self.edit = None;
        }
        self.focus_visible = visible;
        if visible {
            self.want_scroll_to_focus = true;
        }
    }
}

/// Result of [`Ui::finish`].
pub struct Output {
    pub draw: DrawList,
    pub nodes: Vec<(NodeId, Node)>,
    pub a11y_focus: NodeId,
    pub repaint: bool,
    pub animating: bool,
    pub cursor: Cursor,
    pub hot: Option<Id>,
    /// Draw again after this long: a tooltip is due.
    pub tip_due: Option<Duration>,
    /// A click that no widget took (closes popovers, clears focus).
    pub background_click: bool,
    pub clipboard_set: Option<String>,
    /// The caret moved or text changed (restart caret blinking).
    pub caret_activity: bool,
    /// A text field has keyboard focus.
    pub editing: bool,
}

/// What happened to an interactive widget this frame.
#[derive(Clone, Debug, Default)]
pub struct Resp {
    pub hovered: bool,
    pub pressed: bool,
    pub clicked: bool,
    pub focused: bool,
    pub action: Option<UiAction>,
}

struct ScrollFrame {
    id: Id,
    viewport: Rect,
    focus_start: usize,
}

struct A11y {
    nodes: Vec<(NodeId, Node)>,
    stack: Vec<(usize, Vec<NodeId>)>,
}

impl A11y {
    fn new(label: &str) -> A11y {
        let mut root = Node::new(Role::Window);
        root.set_label(label);
        A11y { nodes: vec![(NodeId(ROOT_ID), root)], stack: vec![(0, Vec::new())] }
    }

    fn add(&mut self, id: Id, node: Node) {
        debug_assert!(!self.nodes.iter().any(|(n, _)| n.0 == id), "duplicate accessibility id {id:#x}");
        if let Some(top) = self.stack.last_mut() {
            top.1.push(NodeId(id));
        }
        self.nodes.push((NodeId(id), node));
    }

    fn begin(&mut self, id: Id, node: Node) {
        self.add(id, node);
        self.stack.push((self.nodes.len() - 1, Vec::new()));
    }

    fn end(&mut self) {
        if self.stack.len() > 1 {
            let (idx, children) = self.stack.pop().unwrap_or_default();
            self.nodes[idx].1.set_children(children);
        }
    }

    fn finish(mut self) -> Vec<(NodeId, Node)> {
        while self.stack.len() > 1 {
            self.end();
        }
        if let Some((idx, children)) = self.stack.pop() {
            self.nodes[idx].1.set_children(children);
        }
        self.nodes
    }
}

/// Button appearance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Secondary,
    Danger,
}

/// A button's content.
pub struct Btn<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub kind: Kind,
    pub enabled: bool,
    /// Keycaps drawn at the right edge (e.g. the start/stop shortcut).
    pub keys: &'a [&'a str],
    /// Accessible description.
    pub description: Option<&'a str>,
    pub style: TextStyle,
}

impl<'a> Btn<'a> {
    pub fn new(label: &'a str, kind: Kind) -> Btn<'a> {
        Btn { label, icon: None, kind, enabled: true, keys: &[], description: None, style: BODY_STRONG }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn keys(mut self, keys: &'a [&'a str]) -> Self {
        self.keys = keys;
        self
    }

    pub fn description(mut self, d: Option<&'a str>) -> Self {
        self.description = d;
        self
    }

    pub fn style(mut self, s: TextStyle) -> Self {
        self.style = s;
        self
    }
}

/// Text field options.
pub struct Field<'a> {
    pub label: &'a str,
    pub filter: Filter,
    pub max_chars: usize,
    pub error: Option<&'a str>,
    pub suffix: Option<&'a str>,
    pub placeholder: &'a str,
    /// Up/Down arrows and screen-reader increment/decrement step the value.
    pub spin: bool,
    pub enabled: bool,
}

impl<'a> Field<'a> {
    pub fn number(label: &'a str) -> Field<'a> {
        Field {
            label,
            filter: Filter::Decimal,
            max_chars: myclicker_core::units::MAX_NUMBER_LEN,
            error: None,
            suffix: None,
            placeholder: "",
            spin: true,
            enabled: true,
        }
    }

    pub fn text(label: &'a str, max_chars: usize) -> Field<'a> {
        Field {
            label,
            filter: Filter::Text,
            max_chars,
            error: None,
            suffix: None,
            placeholder: "",
            spin: false,
            enabled: true,
        }
    }

    pub fn filter(mut self, f: Filter) -> Self {
        self.filter = f;
        self
    }

    pub fn error(mut self, e: Option<&'a str>) -> Self {
        self.error = e;
        self
    }

    pub fn suffix(mut self, s: &'a str) -> Self {
        self.suffix = Some(s);
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
}

/// What a text field reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldResp {
    pub changed: bool,
    pub submitted: bool,
    pub cancelled: bool,
    pub focus_gained: bool,
    /// +1 / -1 from arrow keys or assistive technology.
    pub step: i32,
}

pub const RADIUS: f32 = 8.0;
const FIELD_PAD: f32 = 10.0;

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// One frame of UI.
pub struct Ui<'a> {
    pub mem: &'a mut Memory,
    pub theme: &'a Theme,
    pub host: &'a dyn Host,
    pub event: &'a Event,
    pub now: Instant,
    /// Physical pixels per DIP.
    pub scale: f32,
    pub draw: DrawList,
    consumed: bool,
    input_enabled: bool,
    clip: Rect,
    clip_stack: Vec<Rect>,
    focus_order: Vec<Id>,
    focus_rects: Vec<(Id, Rect)>,
    scroll_stack: Vec<ScrollFrame>,
    hot: Option<Id>,
    repaint: bool,
    animating: bool,
    cursor: Cursor,
    a11y: A11y,
    a11y_focus: Option<Id>,
    clipboard_set: Option<String>,
    caret_activity: bool,
    editing: bool,
    focus_at_start: Option<Id>,
    window: Rect,
    /// Icon button under the pointer or with visible focus, and its name.
    tip: Option<(Id, Rect, String)>,
}

impl<'a> Ui<'a> {
    pub fn new(
        mem: &'a mut Memory,
        theme: &'a Theme,
        host: &'a dyn Host,
        event: &'a Event,
        scale: f32,
        window: Rect,
        title: &str,
    ) -> Ui<'a> {
        if let Event::MouseDown(p) | Event::MouseUp(p) = event {
            mem.mouse = Some(*p);
        }
        if let Event::Wheel { pos, .. } = event {
            mem.mouse = Some(*pos);
        }
        let focus_at_start = mem.focus;
        Ui {
            mem,
            theme,
            host,
            event,
            now: Instant::now(),
            scale,
            draw: DrawList::default(),
            consumed: false,
            input_enabled: true,
            clip: window,
            clip_stack: Vec::new(),
            focus_order: Vec::new(),
            focus_rects: Vec::new(),
            scroll_stack: Vec::new(),
            hot: None,
            repaint: false,
            animating: false,
            cursor: Cursor::Arrow,
            a11y: A11y::new(title),
            a11y_focus: None,
            clipboard_set: None,
            caret_activity: false,
            editing: false,
            focus_at_start,
            window,
            tip: None,
        }
    }

    // ---- infrastructure -----------------------------------------------------

    /// Asks for another frame (state changed during this one).
    pub fn request_repaint(&mut self) {
        self.repaint = true;
    }

    /// While disabled, widgets ignore input (used under a modal layer).
    pub fn set_input_enabled(&mut self, on: bool) {
        self.input_enabled = on;
    }

    /// Takes the current key event if it matches and nobody handled it yet.
    pub fn take_key(&mut self, key: u16, ctrl: bool) -> bool {
        if let Event::Key { vk, mods } = self.event
            && !self.consumed
            && *vk == key
            && mods.ctrl == ctrl
            && !mods.alt
        {
            self.consumed = true;
            return true;
        }
        false
    }

    pub fn push_clip(&mut self, r: Rect) {
        self.clip_stack.push(self.clip);
        self.clip = self.clip.intersect(&r);
        self.draw.push_clip(r);
    }

    pub fn pop_clip(&mut self) {
        if let Some(c) = self.clip_stack.pop() {
            self.clip = c;
        }
        self.draw.pop_clip();
    }

    /// Animated value approaching `target` over `dur_ms` (instant with reduced motion).
    pub fn anim(&mut self, id: Id, target: f32, dur_ms: f32) -> f32 {
        let now = self.now;
        let reduced = self.mem.reduced_motion;
        let a = self.mem.anims.entry(id).or_insert(Anim { from: target, to: target, start: now, dur_ms });
        if reduced {
            *a = Anim { from: target, to: target, start: now, dur_ms };
            return target;
        }
        let t_of = |a: &Anim| -> f32 {
            if a.dur_ms <= 0.0 { 1.0 } else { now.saturating_duration_since(a.start).as_secs_f32() * 1000.0 / a.dur_ms }
        };
        if (a.to - target).abs() > f32::EPSILON {
            let current = a.from + (a.to - a.from) * ease_out(t_of(a));
            *a = Anim { from: current, to: target, start: now, dur_ms };
        }
        let t = t_of(a);
        if t >= 1.0 || (a.to - a.from).abs() <= f32::EPSILON {
            return a.to;
        }
        self.animating = true;
        a.from + (a.to - a.from) * ease_out(t)
    }

    fn bounds(&self, r: Rect) -> accesskit::Rect {
        let s = f64::from(self.scale);
        accesskit::Rect {
            x0: f64::from(r.x) * s,
            y0: f64::from(r.y) * s,
            x1: f64::from(r.right()) * s,
            y1: f64::from(r.bottom()) * s,
        }
    }

    pub fn a11y_add(&mut self, id: Id, rect: Rect, mut node: Node) {
        node.set_bounds(self.bounds(rect));
        self.a11y.add(id, node);
    }

    pub fn a11y_begin(&mut self, id: Id, rect: Rect, mut node: Node) {
        node.set_bounds(self.bounds(rect));
        self.a11y.begin(id, node);
    }

    pub fn a11y_end(&mut self) {
        self.a11y.end();
    }

    /// A named group of widgets for screen readers.
    pub fn group(&mut self, id: Id, rect: Rect, label: &str) {
        let mut n = Node::new(Role::Group);
        n.set_label(label);
        self.a11y_begin(id, rect, n);
    }

    fn mouse_in(&self, r: Rect) -> bool {
        self.input_enabled && self.mem.mouse.is_some_and(|p| r.contains(p) && self.clip.contains(p))
    }

    fn register_focus(&mut self, id: Id, rect: Rect) {
        if self.input_enabled {
            self.focus_order.push(id);
            self.focus_rects.push((id, rect));
        }
    }

    /// Core hit-testing and activation for one widget.
    pub fn interact(&mut self, id: Id, rect: Rect, focusable: bool, enabled: bool, activate_keys: bool) -> Resp {
        let mut r = Resp::default();
        if focusable && enabled {
            self.register_focus(id, rect);
        }
        r.focused = self.mem.focus == Some(id);
        if !enabled {
            return r;
        }
        let inside = self.mouse_in(rect);
        if inside && (self.mem.active.is_none() || self.mem.active == Some(id)) {
            r.hovered = true;
            self.hot = Some(id);
        }
        match self.event {
            Event::MouseDown(p)
                if !self.consumed && self.input_enabled && rect.contains(*p) && self.clip.contains(*p) =>
            {
                self.consumed = true;
                self.mem.active = Some(id);
                if focusable {
                    self.mem.set_focus(Some(id), false);
                } else {
                    self.mem.focus_visible = false;
                }
                r.pressed = true;
                self.repaint = true;
            }
            Event::MouseUp(p) if self.mem.active == Some(id) => {
                if self.input_enabled && rect.contains(*p) && self.clip.contains(*p) {
                    r.clicked = true;
                }
                self.repaint = true;
            }
            Event::Key { vk: key, mods }
                if activate_keys
                    && !self.consumed
                    && self.mem.focus == Some(id)
                    && (*key == vk::RETURN || *key == vk::SPACE)
                    && !mods.ctrl
                    && !mods.alt =>
            {
                self.consumed = true;
                r.clicked = true;
            }
            Event::Action { target, action } if *target == id => {
                self.consumed = true;
                match action {
                    UiAction::Click => r.clicked = true,
                    UiAction::Focus => {
                        if focusable {
                            self.mem.set_focus(Some(id), true);
                        }
                    }
                    other => r.action = Some(other.clone()),
                }
                self.repaint = true;
            }
            _ => {}
        }
        r.pressed |= self.mem.active == Some(id) && inside;
        r.focused = self.mem.focus == Some(id);
        if r.clicked {
            self.repaint = true;
        }
        r
    }

    fn focus_ring(&mut self, rect: Rect, radius: f32) {
        let c = self.theme.focus;
        self.draw.stroke(rect.inset(-2.0), radius + 2.0, c, 2.0);
    }

    /// Draws a keyboard focus ring if `id` has visible focus.
    pub fn maybe_focus_ring(&mut self, id: Id, rect: Rect, radius: f32) {
        if self.mem.focus == Some(id) && self.mem.focus_visible {
            self.focus_ring(rect, radius);
        }
    }

    // ---- scrolling ------------------------------------------------------------

    /// Starts a vertically scrolling region; returns the content's top y.
    pub fn begin_scroll(&mut self, id: Id, viewport: Rect) -> f32 {
        let content_h = self.mem.scroll_content.get(&id).copied().unwrap_or(viewport.h);
        let max = (content_h - viewport.h).max(0.0);
        let mut off = self.mem.scroll.get(&id).copied().unwrap_or(0.0).clamp(0.0, max);
        if let Event::Wheel { pos, delta } = self.event
            && !self.consumed
            && self.input_enabled
            && viewport.contains(*pos)
            && max > 0.0
        {
            off = (off - delta).clamp(0.0, max);
            self.consumed = true;
            self.repaint = true;
        }
        self.mem.scroll.insert(id, off);
        self.scroll_stack.push(ScrollFrame { id, viewport, focus_start: self.focus_rects.len() });
        self.push_clip(viewport);
        viewport.y - off
    }

    /// Ends the region; `content_bottom` is the y after the last widget.
    pub fn end_scroll(&mut self, content_bottom: f32) {
        let Some(f) = self.scroll_stack.pop() else { return };
        let mut off = self.mem.scroll.get(&f.id).copied().unwrap_or(0.0);
        let content_h = content_bottom - (f.viewport.y - off);
        if (self.mem.scroll_content.get(&f.id).copied().unwrap_or(-1.0) - content_h).abs() > 0.5 {
            self.repaint = true;
        }
        self.mem.scroll_content.insert(f.id, content_h);
        let max = (content_h - f.viewport.h).max(0.0);
        if self.mem.want_scroll_to_focus
            && let Some(focus) = self.mem.focus
            && let Some((_, r)) = self.focus_rects[f.focus_start..].iter().find(|(i, _)| *i == focus)
        {
            let margin = 12.0;
            if r.y < f.viewport.y + margin {
                off -= f.viewport.y + margin - r.y;
            } else if r.bottom() > f.viewport.bottom() - margin {
                off += r.bottom() - (f.viewport.bottom() - margin);
            }
            off = off.clamp(0.0, max);
            if (off - self.mem.scroll.get(&f.id).copied().unwrap_or(0.0)).abs() > 0.1 {
                self.mem.scroll.insert(f.id, off);
                self.repaint = true;
            }
        }
        self.pop_clip();
        if max > 0.5 {
            // A thin position indicator; scrolling is by wheel, touchpad or keyboard focus.
            let track_h = f.viewport.h - 8.0;
            let thumb_h = (track_h * f.viewport.h / content_h).max(24.0);
            let y = f.viewport.y + 4.0 + (track_h - thumb_h) * (off / max);
            let bar = Rect::new(f.viewport.right() - 6.0, y, 3.0, thumb_h);
            self.draw.fill(bar, 1.5, self.theme.text_secondary.alpha(0.45));
        }
    }

    // ---- static content -----------------------------------------------------------

    /// Text with an accessible node (for content that is not otherwise named).
    pub fn label(&mut self, id: Id, rect: Rect, text: &str, style: TextStyle, color: Color) {
        self.draw.text(rect, text, style, color, Align::Start);
        let mut n = Node::new(Role::Label);
        n.set_value(text);
        self.a11y_add(id, rect, n);
    }

    /// Wrapped text; returns its height.
    pub fn paragraph(&mut self, id: Option<Id>, rect: Rect, text: &str, style: TextStyle, color: Color) -> f32 {
        let h = self.host.paragraph_height(text, style, rect.w);
        let r = rect.with_h(h);
        self.draw.paragraph(r, text, style, color);
        if let Some(id) = id {
            let mut n = Node::new(Role::Label);
            n.set_value(text);
            self.a11y_add(id, r, n);
        }
        h
    }

    /// A live status line that screen readers announce when it changes.
    pub fn live_status(&mut self, id: Id, rect: Rect, text: &str) {
        // The text is the name: UIA live-region events fire on name changes.
        let mut n = Node::new(Role::Status);
        n.set_label(text);
        n.set_live(Live::Polite);
        self.a11y_add(id, rect, n);
    }

    /// Keycap-style shortcut parts. Returns the total width.
    pub fn keycaps(&mut self, x: f32, cy: f32, parts: &[&str], fg: Color, border: Color, bg: Color) -> f32 {
        let mut cx = x;
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                cx += 4.0;
            }
            let w = self.host.text_width(p, CAPTION).max(10.0) + 12.0;
            let r = Rect::new(cx, cy - 11.0, w, 22.0);
            self.draw.fill(r, 5.0, bg);
            self.draw.stroke(r.inset(0.5), 4.5, border, 1.0);
            self.draw.text(r, *p, CAPTION, fg, Align::Center);
            cx += w;
        }
        cx - x
    }

    pub fn keycaps_width(&self, parts: &[&str]) -> f32 {
        let mut w = 0.0;
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                w += 4.0;
            }
            w += self.host.text_width(p, CAPTION).max(10.0) + 12.0;
        }
        w
    }

    // ---- buttons ----------------------------------------------------------------

    pub fn button(&mut self, id: Id, rect: Rect, b: &Btn<'_>) -> bool {
        let r = self.interact(id, rect, true, b.enabled, true);
        let t = self.theme;
        let hover = self.anim(sub(id, 0x40), if r.hovered { 1.0 } else { 0.0 }, 120.0);
        let (bg, fg, border) = match b.kind {
            Kind::Primary => {
                (if r.pressed { t.accent_pressed } else { t.accent.mix(t.accent_hover, hover) }, t.on_accent, None)
            }
            Kind::Danger => {
                (if r.pressed { t.danger_hover } else { t.danger.mix(t.danger_hover, hover) }, t.on_danger, None)
            }
            Kind::Secondary => (
                if r.pressed { t.surface_pressed } else { t.surface.mix(t.surface_hover, hover) },
                t.text,
                Some(t.border),
            ),
        };
        let (bg, fg) = if b.enabled { (bg, fg) } else { (t.track, t.text_disabled) };
        let radius = if rect.h >= 40.0 { 10.0 } else { RADIUS };
        self.draw.fill(rect, radius, bg);
        if t.high_contrast_mode() || border.is_some() {
            let c = if t.high_contrast_mode() {
                if b.enabled { t.text } else { t.text_disabled }
            } else {
                border.unwrap_or(t.border)
            };
            self.draw.stroke(rect.inset(0.5), radius - 0.5, c, 1.0);
        }
        // Content: [icon] label, centered; keycaps at the right edge.
        let keys_w = if b.keys.is_empty() { 0.0 } else { self.keycaps_width(b.keys) };
        let label_w = self.host.text_width(b.label, b.style);
        let icon_w = if b.icon.is_some() { 16.0 + if b.label.is_empty() { 0.0 } else { 8.0 } } else { 0.0 };
        let content_w = icon_w + label_w;
        let mut x = rect.center().x - content_w / 2.0;
        if keys_w > 0.0 {
            x = x.min(rect.right() - keys_w - 14.0 - content_w);
        }
        if let Some(icon) = b.icon {
            self.draw.icon(Point::new(x + 8.0, rect.center().y), icon, 14.0, fg);
            x += icon_w;
        }
        if !b.label.is_empty() {
            self.draw.text(Rect::new(x, rect.y, label_w + 2.0, rect.h), b.label, b.style, fg, Align::Start);
        }
        if keys_w > 0.0 {
            let kfg = fg;
            let kb = fg.alpha(0.45);
            let kbg = Color::TRANSPARENT;
            self.keycaps(rect.right() - keys_w - 10.0, rect.center().y, b.keys, kfg, kb, kbg);
        }
        self.maybe_focus_ring(id, rect, radius);
        let mut n = Node::new(Role::Button);
        n.set_label(b.label);
        if let Some(d) = b.description {
            n.set_description(d);
        }
        if !b.keys.is_empty() {
            n.set_keyboard_shortcut(b.keys.join("+"));
        }
        if b.enabled {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        } else {
            n.set_disabled();
        }
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        r.clicked && b.enabled
    }

    /// Square icon-only button with an accessible label.
    pub fn icon_button(&mut self, id: Id, rect: Rect, icon: Icon, label: &str, enabled: bool) -> bool {
        let r = self.interact(id, rect, true, enabled, true);
        let t = self.theme;
        let hover = self.anim(sub(id, 0x40), if r.hovered { 1.0 } else { 0.0 }, 120.0);
        let bg = if r.pressed { t.surface_pressed } else { t.surface_hover.alpha(hover) };
        self.draw.fill(rect, RADIUS, bg);
        if t.high_contrast_mode() && r.hovered {
            self.draw.stroke(rect.inset(0.5), RADIUS, t.text, 1.0);
        }
        let fg = if enabled { t.text } else { t.text_disabled };
        self.draw.icon(rect.center(), icon, 16.0, fg);
        self.maybe_focus_ring(id, rect, RADIUS);
        // The pointer wins if it rests on another button than the focus.
        if r.hovered || (self.tip.is_none() && r.focused && self.mem.focus_visible) {
            self.tip = Some((id, rect, label.to_string()));
        }
        let mut n = Node::new(Role::Button);
        n.set_label(label);
        if enabled {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        } else {
            n.set_disabled();
        }
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        r.clicked && enabled
    }

    /// A row-style button (menus, lists). `selected` shows a check mark.
    #[allow(clippy::too_many_arguments)]
    pub fn menu_item(
        &mut self,
        id: Id,
        rect: Rect,
        icon: Option<Icon>,
        label: &str,
        selected: Option<bool>,
        danger: bool,
        enabled: bool,
    ) -> bool {
        let r = self.interact(id, rect, true, enabled, true);
        let t = self.theme;
        let hover =
            self.anim(sub(id, 0x40), if r.hovered || (r.focused && self.mem.focus_visible) { 1.0 } else { 0.0 }, 100.0);
        let bg = if r.pressed { t.surface_pressed } else { t.surface_hover.alpha(hover) };
        self.draw.fill(rect, 6.0, bg);
        if t.high_contrast_mode() && (r.hovered || r.focused) {
            self.draw.stroke(rect.inset(0.5), 6.0, t.text, 1.0);
        }
        let fg = if !enabled {
            t.text_disabled
        } else if danger {
            t.danger_text
        } else {
            t.text
        };
        let mut x = rect.x + 10.0;
        if let Some(i) = icon {
            self.draw.icon(Point::new(x + 7.0, rect.center().y), i, 14.0, fg);
            x += 24.0;
        }
        let right_pad = if selected.is_some() { 30.0 } else { 10.0 };
        let style = if selected == Some(true) { BODY_STRONG } else { BODY };
        self.draw.text(Rect::new(x, rect.y, rect.right() - x - right_pad, rect.h), label, style, fg, Align::Start);
        if selected == Some(true) {
            self.draw.icon(Point::new(rect.right() - 16.0, rect.center().y), Icon::Check, 14.0, t.accent_text);
        }
        if self.mem.focus == Some(id) && self.mem.focus_visible {
            self.draw.stroke(rect.inset(1.0), 6.0, t.focus, 2.0);
        }
        let mut n = Node::new(if selected.is_some() { Role::RadioButton } else { Role::MenuItem });
        n.set_label(label);
        if let Some(s) = selected {
            n.set_toggled(if s { Toggled::True } else { Toggled::False });
        }
        if enabled {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        } else {
            n.set_disabled();
        }
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        r.clicked && enabled
    }

    /// "▸ Label ........ summary" disclosure row. Returns true when toggled.
    pub fn disclosure(&mut self, id: Id, rect: Rect, label: &str, summary: &str, open: bool) -> bool {
        let r = self.interact(id, rect, true, true, true);
        let t = self.theme;
        let hover = self.anim(sub(id, 0x40), if r.hovered { 1.0 } else { 0.0 }, 120.0);
        self.draw.fill(rect, RADIUS, t.surface_hover.alpha(hover * 0.8));
        let rot = self.anim(sub(id, 0x41), if open { 90.0 } else { 0.0 }, 160.0);
        self.draw.icon_rotated(
            Point::new(rect.x + 14.0, rect.center().y),
            Icon::ChevronRight,
            12.0,
            t.text_secondary,
            rot,
        );
        let lw = self.host.text_width(label, BODY_STRONG);
        self.draw.text(Rect::new(rect.x + 30.0, rect.y, lw + 4.0, rect.h), label, BODY_STRONG, t.text, Align::Start);
        let sx = rect.x + 30.0 + lw + 12.0;
        self.draw.text(
            Rect::new(sx, rect.y, rect.right() - sx - 10.0, rect.h),
            summary,
            CAPTION,
            t.text_secondary,
            Align::End,
        );
        self.maybe_focus_ring(id, rect, RADIUS);
        let mut n = Node::new(Role::Button);
        n.set_label(label);
        if !summary.is_empty() {
            n.set_description(summary);
        }
        n.set_expanded(open);
        n.add_action(Action::Click);
        n.add_action(Action::Focus);
        n.add_action(if open { Action::Collapse } else { Action::Expand });
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        let by_action = matches!((&r.action, open), (Some(UiAction::Expand), false) | (Some(UiAction::Collapse), true));
        r.clicked || by_action
    }

    // ---- choice controls ------------------------------------------------------

    /// Segmented control (a radio group). Returns the newly selected index.
    #[allow(clippy::too_many_arguments)]
    pub fn segmented(
        &mut self,
        id: Id,
        rect: Rect,
        labels: &[&str],
        names: &[&str],
        selected: usize,
        group: &str,
        enabled: bool,
    ) -> Option<usize> {
        let n = labels.len().max(1);
        let sel = selected.min(n - 1);
        let r = self.interact(id, rect, true, enabled, false);
        let t = self.theme;
        let pad = 3.0;
        let inner = rect.inset(pad);
        let cols = inner.columns(n, 2.0);
        let mut new_sel = None;
        // Mouse: select the segment under a completed click.
        if enabled {
            if let Event::MouseUp(p) = self.event
                && r.clicked
                && let Some(i) = cols.iter().position(|c| c.inset_xy(-1.0, -pad).contains(*p))
                && i != sel
            {
                new_sel = Some(i);
            }
            if r.focused
                && !self.consumed
                && let Event::Key { vk: key, mods } = self.event
                && !mods.ctrl
                && !mods.alt
            {
                let target = match *key {
                    vk::LEFT | vk::UP => Some(sel.saturating_sub(1)),
                    vk::RIGHT | vk::DOWN => Some((sel + 1).min(n - 1)),
                    vk::HOME => Some(0),
                    vk::END => Some(n - 1),
                    _ => None,
                };
                if let Some(i) = target {
                    self.consumed = true;
                    self.mem.focus_visible = true;
                    if i != sel {
                        new_sel = Some(i);
                    }
                }
            }
            // Assistive technology selects a segment directly.
            if let Event::Action { target, action } = self.event {
                for i in 0..n {
                    if *target == sub(id, i as u64) {
                        self.consumed = true;
                        match action {
                            UiAction::Click => {
                                if i != sel {
                                    new_sel = Some(i);
                                }
                            }
                            UiAction::Focus => self.mem.set_focus(Some(id), true),
                            _ => {}
                        }
                    }
                }
            }
        }
        if new_sel.is_some() {
            self.repaint = true;
        }
        let shown = new_sel.unwrap_or(sel);
        // Track and sliding thumb.
        self.draw.fill(rect, RADIUS, t.track);
        if t.high_contrast_mode() {
            self.draw.stroke(rect.inset(0.5), RADIUS, t.text, 1.0);
        }
        let pos = self.anim(sub(id, 0x42), shown as f32, 160.0);
        let cw = cols[0].w;
        let thumb = Rect::new(inner.x + pos * (cw + 2.0), inner.y, cw, inner.h);
        if !t.high_contrast_mode() && !t.is_dark() {
            self.draw.shadow(thumb.offset(0.0, 1.0), RADIUS - 2.0, t.shadow);
        }
        self.draw.fill(thumb, RADIUS - 2.0, if enabled { t.thumb } else { t.surface_pressed });
        if !t.high_contrast_mode() {
            self.draw.stroke(thumb.inset(0.5), RADIUS - 2.5, t.border.alpha(if t.is_dark() { 0.0 } else { 0.9 }), 1.0);
        }
        let mut group_node = Node::new(Role::RadioGroup);
        group_node.set_label(group);
        self.a11y_begin(id, rect, group_node);
        for (i, c) in cols.iter().enumerate() {
            let is_sel = i == shown;
            let hovered = enabled && self.mouse_in(*c);
            let fg = if !enabled {
                t.text_disabled
            } else if is_sel {
                if t.high_contrast_mode() { t.on_accent } else { t.text }
            } else if hovered {
                t.text
            } else {
                t.text_secondary
            };
            let style = if is_sel { BODY_STRONG } else { BODY };
            self.draw.text(*c, labels[i], style, fg, Align::Center);
            let mut item = Node::new(Role::RadioButton);
            item.set_label(names.get(i).copied().unwrap_or(labels[i]));
            item.set_toggled(if is_sel { Toggled::True } else { Toggled::False });
            item.set_position_in_set(i + 1);
            item.set_size_of_set(n);
            if enabled {
                item.add_action(Action::Click);
                item.add_action(Action::Focus);
            } else {
                item.set_disabled();
            }
            self.a11y_add(sub(id, i as u64), *c, item);
        }
        self.a11y_end();
        self.maybe_focus_ring(id, rect, RADIUS);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(sub(id, shown as u64));
        }
        new_sel
    }

    /// A labelled on/off switch filling `rect` (the whole row is clickable).
    pub fn switch(
        &mut self,
        id: Id,
        rect: Rect,
        label: &str,
        description: Option<&str>,
        on: bool,
        enabled: bool,
    ) -> bool {
        let r = self.interact(id, rect, true, enabled, true);
        let t = self.theme;
        let toggled = r.clicked;
        let value = if toggled { !on } else { on };
        let hover = self.anim(sub(id, 0x40), if r.hovered { 1.0 } else { 0.0 }, 120.0);
        let k = self.anim(sub(id, 0x43), if value { 1.0 } else { 0.0 }, 140.0);
        let track = Rect::new(rect.right() - 40.0, rect.center().y - 10.0, 40.0, 20.0);
        let text_w = track.x - rect.x - 12.0;
        let fg = if enabled { t.text } else { t.text_disabled };
        if let Some(d) = description {
            self.draw.text(Rect::new(rect.x, rect.y + 2.0, text_w, 20.0), label, BODY, fg, Align::Start);
            self.draw.paragraph(Rect::new(rect.x, rect.y + 22.0, text_w, rect.h - 22.0), d, CAPTION, t.text_secondary);
        } else {
            self.draw.text(Rect::new(rect.x, rect.y, text_w, rect.h), label, BODY, fg, Align::Start);
        }
        let off_bg = t.surface.mix(t.surface_hover, hover);
        let bg = if enabled { off_bg.mix(t.accent, k) } else { t.track };
        self.draw.fill(track, 10.0, bg);
        let border = if t.high_contrast_mode() { t.text } else { t.border_strong };
        if k < 1.0 || t.high_contrast_mode() {
            self.draw.stroke(
                track.inset(0.5),
                9.5,
                border.alpha(if t.high_contrast_mode() { 1.0 } else { 1.0 - k }),
                1.0,
            );
        }
        let knob_x = track.x + 10.0 + k * 20.0;
        let knob_c = if value { t.on_accent } else { t.text_secondary };
        self.draw.circle(
            Point::new(knob_x, track.center().y),
            if r.pressed { 7.0 } else { 6.0 },
            if enabled { knob_c } else { t.text_disabled },
            None,
        );
        self.maybe_focus_ring(id, rect, RADIUS);
        let mut n = Node::new(Role::Switch);
        n.set_label(label);
        if let Some(d) = description {
            n.set_description(d);
        }
        n.set_toggled(if value { Toggled::True } else { Toggled::False });
        if enabled {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        } else {
            n.set_disabled();
        }
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        toggled && enabled
    }

    // ---- text fields ------------------------------------------------------------

    pub fn text_field(&mut self, id: Id, rect: Rect, text: &mut String, f: &Field<'_>) -> FieldResp {
        let mut out = FieldResp::default();
        let was_focused = self.mem.focus == Some(id);
        let r = self.interact(id, rect, true, f.enabled, false);
        let t = self.theme;
        let style = BODY;
        let suffix_w = f.suffix.map_or(0.0, |s| self.host.text_width(s, CAPTION) + 8.0);
        let inner = Rect::new(rect.x + FIELD_PAD, rect.y, (rect.w - 2.0 * FIELD_PAD - suffix_w).max(8.0), rect.h);
        if r.hovered {
            self.cursor = Cursor::Text;
        }
        if r.focused && !was_focused {
            out.focus_gained = true;
        }
        let mut edit = match self.mem.edit {
            Some((eid, e)) if eid == id => e,
            _ => TextEdit::select_all_of(text),
        };
        edit.clamp(text);
        let scroll_x = |host: &dyn Host, text: &str, e: &TextEdit| -> f32 {
            let cx = host.caret_x(text, style, e.cursor);
            (cx - inner.w + 2.0).max(0.0)
        };
        if r.focused && f.enabled {
            self.editing = true;
            let sx = scroll_x(self.host, text, &edit);
            match self.event {
                Event::MouseDown(p) if r.pressed => {
                    let idx = self.host.hit_index(text, style, p.x - inner.x + sx);
                    edit.place(text, idx, false);
                    self.caret_activity = true;
                }
                Event::MouseMove if self.mem.active == Some(id) => {
                    if let Some(p) = self.mem.mouse {
                        let idx = self.host.hit_index(text, style, p.x - inner.x + sx);
                        let before = edit;
                        edit.place(text, idx, true);
                        if edit != before {
                            self.repaint = true;
                            self.caret_activity = true;
                        }
                    }
                }
                Event::Char(c) if !self.consumed => {
                    let mut buf = [0u8; 4];
                    if edit.insert(text, c.encode_utf8(&mut buf), f.filter, f.max_chars) {
                        out.changed = true;
                    }
                    self.consumed = true;
                    self.caret_activity = true;
                }
                Event::Key { vk: key, mods } if !self.consumed => {
                    let (shift, ctrl) = (mods.shift, mods.ctrl);
                    let mut handled = true;
                    match *key {
                        vk::LEFT => edit.left(text, shift, ctrl),
                        vk::RIGHT => edit.right(text, shift, ctrl),
                        vk::HOME => edit.home(shift),
                        vk::END => edit.end(text, shift),
                        vk::BACK => out.changed |= edit.backspace(text, ctrl),
                        vk::DELETE => out.changed |= edit.delete(text, ctrl),
                        vk::RETURN => out.submitted = true,
                        vk::ESCAPE => out.cancelled = true,
                        vk::UP if f.spin => out.step = 1,
                        vk::DOWN if f.spin => out.step = -1,
                        k if ctrl && k == vk::KEY_A => edit.select_all(text),
                        k if ctrl && k == vk::KEY_A + 2 => {
                            // Ctrl+C
                            if edit.has_selection() {
                                self.clipboard_set = Some(edit.selected(text).to_string());
                            }
                        }
                        k if ctrl && k == vk::KEY_A + 23 => {
                            // Ctrl+X
                            if let Some(s) = edit.cut(text) {
                                self.clipboard_set = Some(s);
                                out.changed = true;
                            }
                        }
                        k if ctrl && k == vk::KEY_A + 21 => {
                            // Ctrl+V: first line only.
                            if let Some(s) = self.host.clipboard_get() {
                                let line = s.lines().next().unwrap_or("").trim().to_string();
                                out.changed |= edit.insert(text, &line, f.filter, f.max_chars);
                            }
                        }
                        _ => handled = false,
                    }
                    if handled {
                        self.consumed = true;
                        self.caret_activity = true;
                        self.repaint = true;
                    }
                }
                _ => {}
            }
        }
        if let Some(action) = &r.action {
            match action {
                UiAction::SetValue(v) => {
                    let v: String = v.chars().filter(|&c| f.filter.accepts(c)).take(f.max_chars).collect();
                    if *text != v {
                        *text = v;
                        out.changed = true;
                    }
                    edit = TextEdit::at_end(text);
                }
                UiAction::Increment if f.spin => out.step = 1,
                UiAction::Decrement if f.spin => out.step = -1,
                _ => {}
            }
        }
        if out.changed {
            self.repaint = true;
        }
        if r.focused {
            self.mem.edit = Some((id, edit));
        }
        // Drawing.
        let focused = r.focused && f.enabled;
        let hover = self.anim(sub(id, 0x40), if r.hovered { 1.0 } else { 0.0 }, 120.0);
        self.draw.fill(rect, RADIUS, if f.enabled { t.field } else { t.track });
        let border = if f.error.is_some() {
            t.danger_text
        } else if focused {
            t.accent
        } else {
            t.border.mix(t.border_strong, 0.55 + 0.45 * hover)
        };
        self.draw.stroke(rect.inset(0.5), RADIUS - 0.5, border, if focused || f.error.is_some() { 1.5 } else { 1.0 });
        if focused {
            self.draw.stroke(
                rect.inset(-1.5),
                RADIUS + 1.5,
                t.focus.alpha(if t.high_contrast_mode() { 1.0 } else { 0.35 }),
                2.0,
            );
        }
        self.push_clip(inner.inset_xy(-1.0, 2.0));
        let sx = if focused { scroll_x(self.host, text, &edit) } else { 0.0 };
        let lh = self.host.line_height(style);
        if focused && edit.has_selection() {
            let (a, b) = edit.range();
            let x0 = self.host.caret_x(text, style, a) - sx;
            let x1 = self.host.caret_x(text, style, b) - sx;
            let sel = Rect::new(inner.x + x0, rect.center().y - lh / 2.0, x1 - x0, lh);
            self.draw.fill(sel, 2.0, t.accent.alpha(if t.high_contrast_mode() { 1.0 } else { 0.28 }));
        }
        let text_rect = Rect::new(inner.x - sx, rect.y, inner.w + sx + 200.0, rect.h);
        if text.is_empty() && !f.placeholder.is_empty() {
            self.draw.text(text_rect, f.placeholder, style, t.text_disabled, Align::Start);
        } else {
            let fg = if f.enabled { t.text } else { t.text_disabled };
            self.draw.text(text_rect, text.as_str(), style, fg, Align::Start);
        }
        if focused && self.mem.caret_visible {
            let cx = inner.x + self.host.caret_x(text, style, edit.cursor) - sx;
            let cy = rect.center().y;
            self.draw.line(Point::new(cx, cy - lh / 2.0), Point::new(cx, cy + lh / 2.0), t.text, 1.0);
        }
        self.pop_clip();
        if let Some(s) = f.suffix {
            let sr = Rect::new(rect.right() - FIELD_PAD - suffix_w + 8.0, rect.y, suffix_w, rect.h);
            self.draw.text(sr, s, CAPTION, t.text_secondary, Align::Start);
        }
        let mut n = Node::new(if f.spin { Role::SpinButton } else { Role::TextInput });
        n.set_label(f.label);
        n.set_value(text.as_str());
        if let Some(e) = f.error {
            n.set_invalid(Invalid::True);
            n.set_description(e);
        }
        if f.enabled {
            n.add_action(Action::Focus);
            n.add_action(Action::SetValue);
            if f.spin {
                n.add_action(Action::Increment);
                n.add_action(Action::Decrement);
            }
        } else {
            n.set_disabled();
        }
        self.a11y_add(id, rect, n);
        if r.focused && self.input_enabled {
            self.a11y_focus = Some(id);
        }
        out
    }

    // ---- frame end -----------------------------------------------------------------

    /// Draws the name of an icon button once the pointer has rested on it.
    /// Returns when to look again if it is not time yet. Screen readers get
    /// the same text as the button's name.
    fn tooltip(&mut self) -> Option<Duration> {
        let Some((id, rect, text)) = self.tip.take() else {
            self.mem.tip = None;
            return None;
        };
        let fresh = Tip { id, since: self.now, dismissed: false };
        let mut tip = self.mem.tip.filter(|t| t.id == id).unwrap_or(fresh);
        tip.dismissed |= matches!(self.event, Event::MouseDown(_) | Event::Key { .. } | Event::Wheel { .. });
        self.mem.tip = Some(tip);
        if tip.dismissed {
            return None;
        }
        let left = TIP_DELAY.saturating_sub(self.now.saturating_duration_since(tip.since));
        if !left.is_zero() {
            return Some(left);
        }
        let t = self.theme;
        let (w, h) = (self.host.text_width(&text, CAPTION).ceil() + 18.0, 26.0);
        let x = (rect.center().x - w / 2.0).clamp(4.0, (self.window.right() - w - 4.0).max(4.0));
        let below = rect.bottom() + 6.0;
        let y = if below + h <= self.window.bottom() - 4.0 { below } else { rect.y - 6.0 - h };
        let r = Rect::new(x, y, w, h);
        self.draw.shadow(r.offset(0.0, 2.0), 6.0, t.shadow);
        self.draw.fill(r, 6.0, t.raised);
        self.draw.stroke(r.inset(0.5), 5.5, if t.high_contrast_mode() { t.text } else { t.border_strong }, 1.0);
        self.draw.text(r, text, CAPTION, t.text, Align::Center);
        None
    }

    pub fn finish(mut self) -> Output {
        let tip_due = self.tooltip();
        let mut background_click = false;
        match self.event {
            Event::MouseDown(_) if !self.consumed => {
                background_click = true;
                if self.mem.focus.is_some() {
                    self.mem.set_focus(None, false);
                    self.repaint = true;
                }
            }
            Event::MouseUp(_) => {
                if self.mem.active.take().is_some() {
                    self.repaint = true;
                }
            }
            Event::Key { vk: key, mods } if !self.consumed && *key == vk::TAB && !mods.ctrl && !mods.alt => {
                let order = &self.focus_order;
                if !order.is_empty() {
                    let cur = self.mem.focus.and_then(|f| order.iter().position(|&i| i == f));
                    let next = match (cur, mods.shift) {
                        (None, false) => 0,
                        (None, true) => order.len() - 1,
                        (Some(i), false) => (i + 1) % order.len(),
                        (Some(i), true) => (i + order.len() - 1) % order.len(),
                    };
                    let target = order[next];
                    self.mem.set_focus(Some(target), true);
                    self.repaint = true;
                }
            }
            _ => {}
        }
        // Focus on a widget that no longer exists is dropped (unless focus was
        // moved this frame to a widget that appears in the next one).
        if let Some(f) = self.mem.focus
            && !self.focus_order.contains(&f)
            && self.mem.focus == self.focus_at_start
        {
            self.mem.set_focus(None, false);
            self.repaint = true;
        }
        if !self.repaint && matches!(self.event, Event::None) {
            self.mem.want_scroll_to_focus = false;
        }
        let a11y_focus = NodeId(self.a11y_focus.unwrap_or(ROOT_ID));
        Output {
            tip_due,
            draw: self.draw,
            nodes: self.a11y.finish(),
            a11y_focus,
            repaint: self.repaint,
            animating: self.animating,
            cursor: self.cursor,
            hot: self.hot,
            background_click,
            clipboard_set: self.clipboard_set,
            caret_activity: self.caret_activity,
            editing: self.editing,
        }
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Fixed-width text metrics for tests.
    pub struct FakeHost;

    impl Host for FakeHost {
        fn text_width(&self, text: &str, style: TextStyle) -> f32 {
            text.chars().count() as f32 * style.size() * 0.5
        }
        fn line_height(&self, style: TextStyle) -> f32 {
            style.size() * 1.33
        }
        fn paragraph_height(&self, text: &str, style: TextStyle, width: f32) -> f32 {
            let w = self.text_width(text, style);
            (w / width.max(1.0)).ceil().max(1.0) * self.line_height(style)
        }
        fn caret_x(&self, text: &str, style: TextStyle, index: usize) -> f32 {
            index.min(text.chars().count()) as f32 * style.size() * 0.5
        }
        fn hit_index(&self, text: &str, style: TextStyle, x: f32) -> usize {
            ((x / (style.size() * 0.5)).round().max(0.0) as usize).min(text.chars().count())
        }
        fn clipboard_get(&self) -> Option<String> {
            Some("42".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakeHost;
    use super::*;

    const WIN: Rect = Rect::new(0.0, 0.0, 400.0, 600.0);

    #[test]
    fn tooltips_name_icon_buttons_after_a_pause() {
        let mut mem = Memory::default();
        // Bottom right corner: the tooltip has to go above and stay inside.
        let r = Rect::new(364.0, 564.0, 32.0, 32.0);
        let show = |mem: &mut Memory, ev: Event| {
            let out = frame(mem, ev, |ui| {
                ui.icon_button(id("x"), r, Icon::Close, "Remove shortcut", true);
            });
            (out.draw.texts().contains(&"Remove shortcut"), out.tip_due)
        };
        let rested = |mem: &mut Memory| mem.tip.as_mut().unwrap().since -= TIP_DELAY;
        assert_eq!(show(&mut mem, Event::None), (false, None));
        mem.mouse = Some(r.center());
        let (shown, due) = show(&mut mem, Event::MouseMove);
        assert!(!shown && due.is_some_and(|d| d <= TIP_DELAY && !d.is_zero()));
        rested(&mut mem);
        assert_eq!(show(&mut mem, Event::None), (true, None));
        // A click hides it until the pointer comes back.
        assert_eq!(show(&mut mem, Event::MouseDown(r.center())), (false, None));
        show(&mut mem, Event::MouseUp(r.center()));
        assert_eq!(show(&mut mem, Event::None), (false, None));
        mem.mouse = None;
        mem.set_focus(None, false);
        show(&mut mem, Event::None);
        assert!(mem.tip.is_none());
        // Keyboard focus shows it too; focus from a mouse click does not.
        mem.set_focus(Some(id("x")), true);
        assert!(show(&mut mem, Event::None).1.is_some());
        rested(&mut mem);
        assert_eq!(show(&mut mem, Event::None), (true, None));
        mem.set_focus(Some(id("x")), false);
        assert_eq!(show(&mut mem, Event::None), (false, None));
    }

    fn frame(mem: &mut Memory, ev: Event, f: impl FnOnce(&mut Ui<'_>)) -> Output {
        let theme = Theme::light();
        let mut ui = Ui::new(mem, &theme, &FakeHost, &ev, 1.0, WIN, "Test");
        f(&mut ui);
        ui.finish()
    }

    fn key(k: u16) -> Event {
        Event::Key { vk: k, mods: KeyMods::default() }
    }

    #[test]
    fn ids_are_stable_and_distinct() {
        assert_eq!(id("a"), id("a"));
        assert_ne!(id("a"), id("b"));
        assert_ne!(sub(id("a"), 0), sub(id("a"), 1));
        assert_ne!(id("a"), ROOT_ID);
    }

    #[test]
    fn click_requires_press_and_release_inside() {
        let mut mem = Memory::default();
        let r = Rect::new(10.0, 10.0, 100.0, 30.0);
        let b = Btn::new("Go", Kind::Primary);
        let inside = Point::new(20.0, 20.0);
        frame(&mut mem, Event::MouseDown(inside), |ui| assert!(!ui.button(id("go"), r, &b)));
        let mut clicked = false;
        frame(&mut mem, Event::MouseUp(inside), |ui| clicked = ui.button(id("go"), r, &b));
        assert!(clicked);
        // Release outside cancels.
        frame(&mut mem, Event::MouseDown(inside), |ui| {
            ui.button(id("go"), r, &b);
        });
        frame(&mut mem, Event::MouseUp(Point::new(300.0, 300.0)), |ui| clicked = ui.button(id("go"), r, &b));
        assert!(!clicked);
        assert_eq!(mem.active, None);
    }

    #[test]
    fn disabled_button_ignores_everything() {
        let mut mem = Memory::default();
        let r = Rect::new(10.0, 10.0, 100.0, 30.0);
        let b = Btn::new("Go", Kind::Primary).enabled(false);
        let p = Point::new(20.0, 20.0);
        let mut clicked = false;
        frame(&mut mem, Event::MouseDown(p), |ui| clicked |= ui.button(id("go"), r, &b));
        frame(&mut mem, Event::MouseUp(p), |ui| clicked |= ui.button(id("go"), r, &b));
        frame(&mut mem, Event::Action { target: id("go"), action: UiAction::Click }, |ui| {
            clicked |= ui.button(id("go"), r, &b)
        });
        assert!(!clicked);
    }

    #[test]
    fn tab_cycles_focus_and_enter_activates() {
        let mut mem = Memory::default();
        let build = |ui: &mut Ui<'_>, hits: &mut Vec<u8>| {
            if ui.button(id("a"), Rect::new(0.0, 0.0, 50.0, 30.0), &Btn::new("A", Kind::Secondary)) {
                hits.push(1);
            }
            if ui.button(id("b"), Rect::new(60.0, 0.0, 50.0, 30.0), &Btn::new("B", Kind::Secondary)) {
                hits.push(2);
            }
        };
        let mut hits = Vec::new();
        frame(&mut mem, key(vk::TAB), |ui| build(ui, &mut hits));
        assert_eq!(mem.focus, Some(id("a")));
        assert!(mem.focus_visible);
        frame(&mut mem, key(vk::TAB), |ui| build(ui, &mut hits));
        assert_eq!(mem.focus, Some(id("b")));
        frame(&mut mem, key(vk::TAB), |ui| build(ui, &mut hits));
        assert_eq!(mem.focus, Some(id("a")));
        frame(&mut mem, Event::Key { vk: vk::TAB, mods: KeyMods { shift: true, ..Default::default() } }, |ui| {
            build(ui, &mut hits)
        });
        assert_eq!(mem.focus, Some(id("b")));
        frame(&mut mem, key(vk::RETURN), |ui| build(ui, &mut hits));
        frame(&mut mem, key(vk::SPACE), |ui| build(ui, &mut hits));
        assert_eq!(hits, vec![2, 2]);
    }

    #[test]
    fn segmented_arrow_keys_and_accessibility_actions() {
        let mut mem = Memory::default();
        let r = Rect::new(0.0, 0.0, 300.0, 36.0);
        let seg = id("seg");
        let mut sel = 0usize;
        let run = |mem: &mut Memory, ev: Event, sel: &mut usize| {
            frame(mem, ev, |ui| {
                if let Some(i) =
                    ui.segmented(seg, r, &["A", "B", "C"], &["Alpha", "Beta", "Gamma"], *sel, "Letters", true)
                {
                    *sel = i;
                }
            })
        };
        run(&mut mem, key(vk::TAB), &mut sel);
        assert_eq!(mem.focus, Some(seg));
        run(&mut mem, key(vk::RIGHT), &mut sel);
        assert_eq!(sel, 1);
        run(&mut mem, key(vk::END), &mut sel);
        assert_eq!(sel, 2);
        run(&mut mem, key(vk::RIGHT), &mut sel);
        assert_eq!(sel, 2, "no wrap");
        run(&mut mem, Event::Action { target: sub(seg, 0), action: UiAction::Click }, &mut sel);
        assert_eq!(sel, 0);
        // Mouse click on the middle segment.
        run(&mut mem, Event::MouseDown(Point::new(150.0, 18.0)), &mut sel);
        run(&mut mem, Event::MouseUp(Point::new(150.0, 18.0)), &mut sel);
        assert_eq!(sel, 1);
        // Tree: a radio group with three radio buttons, the selected one toggled.
        let out = run(&mut mem, Event::None, &mut sel);
        let group = out.nodes.iter().find(|(n, _)| n.0 == seg).unwrap();
        assert_eq!(group.1.role(), Role::RadioGroup);
        assert_eq!(group.1.children().len(), 3);
        let b = out.nodes.iter().find(|(n, _)| n.0 == sub(seg, 1)).unwrap();
        assert_eq!(b.1.toggled(), Some(Toggled::True));
        assert_eq!(b.1.label(), Some("Beta"));
    }

    #[test]
    fn text_field_typing_paste_and_steps() {
        let mut mem = Memory::default();
        let r = Rect::new(0.0, 0.0, 120.0, 36.0);
        let fid = id("field");
        let mut text = "10".to_string();
        let mut last = FieldResp::default();
        let run = |mem: &mut Memory, ev: Event, text: &mut String, last: &mut FieldResp| {
            frame(mem, ev, |ui| *last = ui.text_field(fid, r, text, &Field::number("Interval")))
        };
        run(&mut mem, key(vk::TAB), &mut text, &mut last);
        assert_eq!(mem.focus, Some(fid));
        // Focus by keyboard selects everything, so typing replaces.
        run(&mut mem, Event::Char('2'), &mut text, &mut last);
        assert_eq!(text, "2");
        assert!(last.changed);
        run(&mut mem, Event::Char('x'), &mut text, &mut last);
        assert_eq!(text, "2", "letters are filtered out");
        run(&mut mem, Event::Char('5'), &mut text, &mut last);
        assert_eq!(text, "25");
        run(&mut mem, key(vk::BACK), &mut text, &mut last);
        assert_eq!(text, "2");
        run(
            &mut mem,
            Event::Key { vk: vk::KEY_A, mods: KeyMods { ctrl: true, ..Default::default() } },
            &mut text,
            &mut last,
        );
        run(
            &mut mem,
            Event::Key { vk: vk::KEY_A + 21, mods: KeyMods { ctrl: true, ..Default::default() } },
            &mut text,
            &mut last,
        );
        assert_eq!(text, "42");
        run(&mut mem, key(vk::UP), &mut text, &mut last);
        assert_eq!(last.step, 1);
        run(&mut mem, key(vk::RETURN), &mut text, &mut last);
        assert!(last.submitted);
        run(&mut mem, Event::Action { target: fid, action: UiAction::SetValue("7.5".into()) }, &mut text, &mut last);
        assert_eq!(text, "7.5");
        assert!(last.changed);
    }

    #[test]
    fn background_click_clears_focus() {
        let mut mem = Memory::default();
        mem.set_focus(Some(id("x")), false);
        let out = frame(&mut mem, Event::MouseDown(Point::new(390.0, 590.0)), |ui| {
            ui.button(id("x"), Rect::new(0.0, 0.0, 10.0, 10.0), &Btn::new("X", Kind::Secondary));
        });
        assert!(out.background_click);
        assert_eq!(mem.focus, None);
    }

    #[test]
    fn modal_layer_blocks_input_below() {
        let mut mem = Memory::default();
        let r = Rect::new(0.0, 0.0, 100.0, 40.0);
        let p = Point::new(10.0, 10.0);
        let mut clicked = (false, false);
        for ev in [Event::MouseDown(p), Event::MouseUp(p)] {
            frame(&mut mem, ev, |ui| {
                ui.set_input_enabled(false);
                clicked.0 |= ui.button(id("below"), r, &Btn::new("Below", Kind::Secondary));
                ui.set_input_enabled(true);
                clicked.1 |= ui.button(id("above"), r, &Btn::new("Above", Kind::Secondary));
            });
        }
        assert_eq!(clicked, (false, true));
    }

    #[test]
    fn animations_settle_and_respect_reduced_motion() {
        let mut mem = Memory::default();
        let out = frame(&mut mem, Event::None, |ui| {
            assert_eq!(ui.anim(id("a"), 1.0, 150.0), 1.0, "first value is the target");
        });
        assert!(!out.animating);
        let out = frame(&mut mem, Event::None, |ui| {
            let v = ui.anim(id("a"), 0.0, 150.0);
            assert!(v > 0.9);
        });
        assert!(out.animating);
        mem.reduced_motion = true;
        let out = frame(&mut mem, Event::None, |ui| {
            assert_eq!(ui.anim(id("a"), 1.0, 150.0), 1.0);
        });
        assert!(!out.animating);
    }

    #[test]
    fn scroll_region_wheel_and_clamp() {
        let mut mem = Memory::default();
        let vp = Rect::new(0.0, 0.0, 400.0, 100.0);
        let sid = id("scroll");
        // First frame learns the content height (300).
        frame(&mut mem, Event::None, |ui| {
            let top = ui.begin_scroll(sid, vp);
            ui.end_scroll(top + 300.0);
        });
        frame(&mut mem, Event::Wheel { pos: Point::new(10.0, 10.0), delta: -500.0 }, |ui| {
            let top = ui.begin_scroll(sid, vp);
            ui.end_scroll(top + 300.0);
        });
        assert_eq!(mem.scroll[&sid], 200.0);
    }
}
