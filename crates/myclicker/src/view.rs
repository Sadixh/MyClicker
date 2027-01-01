//! The window's content: header, status, settings, footer, the profiles
//! menu and the settings page.

use crate::draw::{Align, BODY, BODY_STRONG, CAPTION, DISPLAY, Icon, LABEL, TITLE, WORDMARK};
use crate::geom::{Point, Rect};
use crate::state::{FieldKey, Hint, HintKind, Menu, Page, RunView, State, ToastKind, role_index};
use crate::textedit::Filter;
use crate::ui::{Btn, Field, Kind, Ui, UiAction, id, sub};
use accesskit::{Action, HasPopup, Node, Role};
use myclicker_core::hotkey::{Hotkey, HotkeyRole, vk};
use myclicker_core::model::{ClickKind, LocationMode, MouseButton, RepeatMode};
use myclicker_core::profiles::MAX_NAME_CHARS;
use myclicker_core::store::ThemePreference;
use myclicker_core::units::{DurationUnit, IntervalUnit, describe_rate, format_elapsed, group_thousands};

pub const WIDTH: f32 = 400.0;
pub const HEADER_H: f32 = 56.0;
pub const FOOTER_H: f32 = 84.0;
const PAD: f32 = 20.0;
const INNER_W: f32 = WIDTH - 2.0 * PAD;
const ROW_H: f32 = 36.0;
const SECTION_GAP: f32 = 14.0;
const LABEL_H: f32 = 22.0;
const HINT_H: f32 = 22.0;

/// Side effects the app performs after the frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Start,
    Stop,
    /// Settings changed; save soon.
    Changed,
    ThemeChanged,
    TopmostChanged,
    Autostart(bool),
    BeginCapture(HotkeyRole),
    CancelCapture,
    SetHotkey(HotkeyRole, Option<Hotkey>),
    SetHold(bool),
    /// Everything except the profiles back to defaults.
    ResetSettings,
    PickPoint,
    CancelPick,
    Import,
    Export,
    OpenSettingsFolder,
    CopyDiagnostics,
}

/// What a frame produced besides drawing.
pub struct ViewOut {
    pub effects: Vec<Effect>,
    /// Height the body wants (for sizing the window).
    pub body_height: f32,
}

/// Explanation shown in the slot a field would use, so switching modes
/// keeps every control below in place.
fn info_row(ui: &mut Ui<'_>, nid: u64, rect: Rect, text: &str) {
    let t = ui.theme;
    ui.draw.fill(rect, 8.0, t.surface);
    ui.draw.icon(Point::new(rect.x + 18.0, rect.center().y), Icon::Info, 14.0, t.text_secondary);
    ui.label(nid, Rect::new(rect.x + 34.0, rect.y, rect.w - 42.0, rect.h), text, BODY, t.text_secondary);
}

fn hint_line(ui: &mut Ui<'_>, nid: u64, rect: Rect, h: &Hint) {
    if h.text.is_empty() {
        return;
    }
    let t = ui.theme;
    let (color, icon) = match h.kind {
        HintKind::Normal => (t.text_secondary, None),
        HintKind::Warning => (t.warning_text, Some(Icon::Warning)),
        HintKind::Error => (t.danger_text, Some(Icon::Warning)),
    };
    let mut x = rect.x;
    if let Some(i) = icon {
        ui.draw.icon(Point::new(x + 6.0, rect.center().y), i, 12.0, color);
        x += 18.0;
    }
    ui.draw.text(Rect::new(x, rect.y, rect.right() - x, rect.h), h.text.as_str(), CAPTION, color, Align::Start);
    let mut n = Node::new(if h.kind == HintKind::Error { Role::Alert } else { Role::Label });
    let spoken = match h.kind {
        HintKind::Normal => h.text.clone(),
        HintKind::Warning => format!("Warning: {}", h.text),
        HintKind::Error => format!("Error: {}", h.text),
    };
    n.set_value(spoken);
    ui.a11y_add(nid, rect, n);
}

fn section_label(ui: &mut Ui<'_>, rect: Rect, text: &str) {
    let c = ui.theme.text_secondary;
    ui.draw.text(rect, text, LABEL, c, Align::Start);
}

/// A field bound to `State.fields`, applying edits immediately.
#[allow(clippy::too_many_arguments)]
fn field(
    ui: &mut Ui<'_>,
    s: &mut State,
    fx: &mut Vec<Effect>,
    key: FieldKey,
    rect: Rect,
    label: &str,
    suffix: Option<&str>,
    enabled: bool,
) {
    let fid = id(match key {
        FieldKey::Interval => "f.interval",
        FieldKey::Count => "f.count",
        FieldKey::Duration => "f.duration",
        FieldKey::X => "f.x",
        FieldKey::Y => "f.y",
        FieldKey::Delay => "f.delay",
        FieldKey::Hold => "f.hold",
    });
    let filter = match key {
        FieldKey::Interval | FieldKey::Duration => Filter::Decimal,
        FieldKey::X | FieldKey::Y => Filter::Signed,
        _ => Filter::Integer,
    };
    let error = s.field_error(key);
    let mut f = Field::number(label).filter(filter).error(error.as_deref()).enabled(enabled);
    if let Some(sfx) = suffix {
        f = f.suffix(sfx);
    }
    let mut text = std::mem::take(s.fields.get_mut(key));
    let r = ui.text_field(fid, rect, &mut text, &f);
    *s.fields.get_mut(key) = text;
    let mut changed = false;
    if r.changed {
        changed |= s.apply_field(key);
    }
    if r.step != 0 {
        changed |= s.step_field(key, r.step);
        ui.request_repaint();
    }
    if changed {
        fx.push(Effect::Changed);
    }
    if r.submitted && s.can_start() && !s.run.is_active() && s.page == Page::Main {
        fx.push(Effect::Start);
    }
}

fn header(ui: &mut Ui<'_>, s: &mut State, fx: &mut Vec<Effect>) {
    let t = ui.theme;
    let bar = Rect::new(0.0, 0.0, WIDTH, HEADER_H);
    ui.draw.fill(bar, 0.0, t.bg);
    if s.page == Page::Settings {
        if ui.icon_button(id("h.back"), Rect::new(PAD - 6.0, 12.0, 32.0, 32.0), Icon::Back, "Back", true) {
            s.page = Page::Main;
            s.confirm_reset = false;
            if s.capture.is_some() {
                fx.push(Effect::CancelCapture);
            }
        }
        let title = Rect::new(PAD + 34.0, 0.0, 200.0, HEADER_H);
        ui.draw.text(title, "Settings", TITLE, t.text, Align::Start);
        let mut n = Node::new(Role::Heading);
        n.set_label("Settings");
        n.set_level(1);
        ui.a11y_add(id("h.title"), title, n);
        return;
    }
    // Logo and wordmark.
    ui.draw.logo(Rect::new(PAD - 2.0, 14.0, 28.0, 28.0));
    let my_w = ui.host.text_width("My", WORDMARK);
    let wx = PAD + 32.0;
    ui.draw.text(Rect::new(wx, 0.0, my_w + 2.0, HEADER_H), "My", WORDMARK, t.wordmark_my, Align::Start);
    ui.draw.text(Rect::new(wx + my_w, 0.0, 120.0, HEADER_H), "Clicker", WORDMARK, t.text, Align::Start);
    // Profile button.
    let name = s.profiles().active().name.clone();
    let tw = ui.host.text_width(&name, BODY).min(150.0);
    let pw = tw + 42.0;
    let pr = Rect::new(WIDTH - PAD - 32.0 - 4.0 - pw, 12.0, pw, 32.0);
    let pid = id("h.profile");
    let open = s.menu.is_some();
    let r = ui.interact(pid, pr, true, !s.run.is_active(), true);
    let hover = ui.anim(sub(pid, 0x40), if r.hovered || open { 1.0 } else { 0.0 }, 120.0);
    ui.draw.fill(pr, 8.0, t.surface.mix(t.surface_hover, hover));
    ui.draw.stroke(pr.inset(0.5), 7.5, if t.high_contrast_mode() { t.text } else { t.border }, 1.0);
    let fg = if s.run.is_active() { t.text_disabled } else { t.text };
    ui.draw.text(Rect::new(pr.x + 12.0, pr.y, tw + 2.0, pr.h), name.as_str(), BODY, fg, Align::Start);
    ui.draw.icon(Point::new(pr.right() - 16.0, pr.center().y), Icon::ChevronDown, 10.0, t.text_secondary);
    ui.maybe_focus_ring(pid, pr, 8.0);
    let mut n = Node::new(Role::Button);
    n.set_label(format!("Profile: {name}"));
    n.set_has_popup(HasPopup::Menu);
    n.set_expanded(open);
    n.add_action(Action::Click);
    n.add_action(Action::Focus);
    if s.run.is_active() {
        n.set_disabled();
    }
    ui.a11y_add(pid, pr, n);
    let by_action = matches!((&r.action, open), (Some(UiAction::Expand), false) | (Some(UiAction::Collapse), true));
    if (r.clicked || by_action) && !s.run.is_active() {
        s.menu = if open { None } else { Some(Menu::List) };
    }
    // Settings button.
    if ui.icon_button(
        id("h.settings"),
        Rect::new(WIDTH - PAD - 32.0 + 4.0, 12.0, 32.0, 32.0),
        Icon::Settings,
        "Settings",
        true,
    ) {
        s.page = Page::Settings;
        s.menu = None;
    }
}

fn status_card(ui: &mut Ui<'_>, s: &State, rect: Rect) {
    let t = ui.theme;
    let active = matches!(
        s.run,
        RunView::Running { .. } | RunView::Countdown { .. } | RunView::WaitingForModifiers | RunView::Starting
    );
    let k = ui.anim(id("status.active"), if active { 1.0 } else { 0.0 }, 180.0);
    let bg = t.surface.mix(t.accent_soft, k);
    ui.draw.fill(rect, 12.0, bg);
    let border = if t.high_contrast_mode() { t.text } else { t.border.mix(t.accent, k) };
    ui.draw.stroke(rect.inset(0.5), 11.5, border, 1.0 + k);
    let c = s.click();
    let period = c.interval.period_ns().ok();
    let shortcut = s.settings.hotkeys.start_stop.filter(|_| s.start_stop_registered).map(|h| h.to_string());
    let stop_key = s.settings.hotkeys.emergency_stop.to_string();
    let (state_text, dot, big, detail, right): (String, Option<bool>, String, String, String) = match s.run {
        RunView::Idle => {
            let summary = format!("{} · {}", c.button.label(), c.kind.label());
            match &s.last {
                Some(last) => {
                    let big = format!(
                        "{} {}",
                        group_thousands(last.clicks),
                        if last.clicks == 1 { "click" } else { "clicks" }
                    );
                    let detail = last.outcome.detail().unwrap_or_else(|| {
                        if last.elapsed_ns > 0 {
                            format!("In {}", format_elapsed(last.elapsed_ns))
                        } else {
                            String::new()
                        }
                    });
                    (last.outcome.title().to_string(), None, big, detail, summary)
                }
                None => {
                    let big = period.map(describe_rate).unwrap_or_else(|| "Check the interval".into());
                    let detail = match c.repeat.mode {
                        RepeatMode::UntilStopped => "Until stopped".to_string(),
                        RepeatMode::Count => format!("{} times", group_thousands(c.repeat.count)),
                        RepeatMode::Duration => {
                            format!("For {} {}", c.repeat.duration.value, c.repeat.duration.unit.long_label())
                        }
                    };
                    let where_ = match c.location.mode {
                        LocationMode::Cursor => "at the pointer".to_string(),
                        LocationMode::Fixed => format!("at {}, {}", c.location.x, c.location.y),
                    };
                    ("Ready".into(), None, big, format!("{detail}, {where_}"), summary)
                }
            }
        }
        RunView::Starting => ("Starting".into(), Some(true), "…".into(), String::new(), String::new()),
        RunView::Countdown { remaining_ms } => {
            let secs = remaining_ms.div_ceil(1000);
            (
                "Starting soon".into(),
                Some(true),
                format!("Starts in {secs} s"),
                format!("Press {stop_key} to cancel"),
                String::new(),
            )
        }
        RunView::WaitingForModifiers => (
            "Waiting".into(),
            Some(true),
            "Release modifier keys".into(),
            "Clicking starts when Ctrl, Alt, Shift and Win are up".into(),
            String::new(),
        ),
        RunView::Running { clicks, elapsed_ns } => (
            "Clicking".into(),
            Some(true),
            format!("{} {}", group_thousands(clicks), if clicks == 1 { "click" } else { "clicks" }),
            match &shortcut {
                Some(k) if s.hold_run => format!("Release {k} to stop · {stop_key} stops instantly"),
                Some(k) => format!("{stop_key} stops instantly · {k} to stop"),
                None => format!("{stop_key} stops instantly"),
            },
            format_elapsed(elapsed_ns),
        ),
    };
    let x = rect.x + 16.0;
    let w = rect.w - 32.0;
    // State line with an indicator that does not rely on color alone:
    // a filled dot plus the word "Clicking" when active, an outlined dot when idle.
    let dot_c = Point::new(x + 5.0, rect.y + 22.0);
    match dot {
        Some(_) => {
            ui.draw.circle(dot_c, 5.0, if t.high_contrast_mode() { t.text } else { t.accent }, None);
        }
        None => {
            let problem = s.last.as_ref().is_some_and(|l| l.outcome.is_problem());
            let col = if problem { t.danger_text } else { t.text_secondary };
            ui.draw.circle(dot_c, 4.0, col, Some(1.5));
        }
    }
    let state_color = if dot.is_some() { t.accent_text } else { t.text };
    let state_rect = Rect::new(x + 16.0, rect.y + 12.0, w * 0.6, 20.0);
    ui.draw.text(
        state_rect,
        state_text.as_str(),
        BODY_STRONG,
        if t.high_contrast_mode() { t.text } else { state_color },
        Align::Start,
    );
    ui.draw.text(
        Rect::new(x + w * 0.4, rect.y + 12.0, w * 0.6, 20.0),
        right.as_str(),
        CAPTION,
        t.text_secondary,
        Align::End,
    );
    let big_rect = Rect::new(x, rect.y + 34.0, w, 34.0);
    ui.draw.text(big_rect, big.as_str(), DISPLAY, t.text, Align::Start);
    let detail_rect = Rect::new(x, rect.y + 68.0, w, 18.0);
    let detail_color = if s.last.as_ref().is_some_and(|l| l.outcome.is_problem()) && !active {
        t.danger_text
    } else {
        t.text_secondary
    };
    ui.draw.text(detail_rect, detail.as_str(), CAPTION, detail_color, Align::Start);
    // Accessibility: a live region for the state (announced on change) and a
    // separate, non-live node for the fast-changing counter.
    let spoken_state = if detail.is_empty() || matches!(s.run, RunView::Running { .. }) {
        state_text.clone()
    } else {
        format!("{state_text}. {detail}")
    };
    ui.live_status(id("status.state"), state_rect, &spoken_state);
    let mut n = Node::new(Role::Label);
    n.set_value(big.clone());
    ui.a11y_add(id("status.big"), big_rect, n);
}

fn main_body(ui: &mut Ui<'_>, s: &mut State, fx: &mut Vec<Effect>, top: f32) -> f32 {
    let mut y = top + 4.0;
    let locked = s.run.is_active();
    status_card(ui, s, Rect::new(PAD, y, INNER_W, 94.0));
    y += 94.0 + SECTION_GAP + 4.0;

    // Interval.
    let sec = Rect::new(PAD, y, INNER_W, LABEL_H + ROW_H + HINT_H);
    ui.group(id("g.interval"), sec, "Click interval");
    section_label(ui, Rect::new(PAD, y, INNER_W, 18.0), "Click interval");
    y += LABEL_H;
    let row = Rect::new(PAD, y, INNER_W, ROW_H);
    let (fr, ur) = row.split_left(124.0, 8.0);
    field(ui, s, fx, FieldKey::Interval, fr, "Click interval", None, !locked);
    let unit = s.click().interval.unit;
    let units = IntervalUnit::ALL;
    let labels: Vec<&str> = units.iter().map(|u| u.short_label()).collect();
    let names: Vec<&str> = units.iter().map(|u| u.long_label()).collect();
    let sel = units.iter().position(|u| *u == unit).unwrap_or(0);
    if let Some(i) = ui.segmented(id("s.unit"), ur, &labels, &names, sel, "Interval unit", !locked)
        && s.set_interval_unit(units[i])
    {
        fx.push(Effect::Changed);
    }
    y += ROW_H;
    let h = s.interval_hint();
    hint_line(ui, id("hint.interval"), Rect::new(PAD + 2.0, y, INNER_W, HINT_H), &h);
    y += HINT_H + SECTION_GAP - 4.0;
    ui.a11y_end();

    // Button and click type.
    let cols = Rect::new(PAD, y, INNER_W, LABEL_H + ROW_H);
    let (lc, rc) = cols.split_left(206.0, 10.0);
    section_label(ui, Rect::new(lc.x, y, lc.w, 18.0), "Mouse button");
    let buttons = MouseButton::ALL;
    let bl: Vec<&str> = buttons.iter().map(|b| b.label()).collect();
    let bsel = buttons.iter().position(|b| *b == s.click().button).unwrap_or(0);
    if let Some(i) =
        ui.segmented(id("s.button"), Rect::new(lc.x, y + LABEL_H, lc.w, ROW_H), &bl, &bl, bsel, "Mouse button", !locked)
    {
        s.click_mut().button = buttons[i];
        fx.push(Effect::Changed);
    }
    section_label(ui, Rect::new(rc.x, y, rc.w, 18.0), "Click type");
    let kinds = ClickKind::ALL;
    let kl: Vec<&str> = kinds.iter().map(|k| k.label()).collect();
    let ksel = kinds.iter().position(|k| *k == s.click().kind).unwrap_or(0);
    if let Some(i) =
        ui.segmented(id("s.kind"), Rect::new(rc.x, y + LABEL_H, rc.w, ROW_H), &kl, &kl, ksel, "Click type", !locked)
    {
        s.click_mut().kind = kinds[i];
        fx.push(Effect::Changed);
    }
    y += LABEL_H + ROW_H + SECTION_GAP + 6.0;

    // Repeat.
    let sec = Rect::new(PAD, y, INNER_W, LABEL_H + 2.0 * ROW_H + 8.0 + HINT_H);
    ui.group(id("g.repeat"), sec, "Repeat");
    section_label(ui, Rect::new(PAD, y, INNER_W, 18.0), "Repeat");
    y += LABEL_H;
    let modes = RepeatMode::ALL;
    let ml: Vec<&str> = modes.iter().map(|m| m.label()).collect();
    let msel = modes.iter().position(|m| *m == s.click().repeat.mode).unwrap_or(0);
    if let Some(i) =
        ui.segmented(id("s.repeat"), Rect::new(PAD, y, INNER_W, ROW_H), &ml, &ml, msel, "Repeat mode", !locked)
    {
        s.click_mut().repeat.mode = modes[i];
        fx.push(Effect::Changed);
    }
    y += ROW_H + 8.0;
    let row = Rect::new(PAD, y, INNER_W, ROW_H);
    match s.click().repeat.mode {
        RepeatMode::UntilStopped => {
            let txt = match s.settings.hotkeys.start_stop.filter(|_| s.start_stop_registered) {
                Some(k) if s.settings.hotkeys.hold => format!("Clicks for as long as you hold {k}."),
                Some(k) => format!("Clicks until you press Stop, {k} or {}.", s.settings.hotkeys.emergency_stop),
                None => format!("Clicks until you press Stop or {}.", s.settings.hotkeys.emergency_stop),
            };
            info_row(ui, id("repeat.info"), row, &txt);
        }
        RepeatMode::Count => {
            let (fr, rest) = row.split_left(150.0, 10.0);
            field(ui, s, fx, FieldKey::Count, fr, "Number of clicks", Some("times"), !locked);
            let _ = rest;
        }
        RepeatMode::Duration => {
            let (fr, ur) = row.split_left(124.0, 8.0);
            field(ui, s, fx, FieldKey::Duration, fr, "Duration", None, !locked);
            let du = DurationUnit::ALL;
            let dl: Vec<&str> = du.iter().map(|u| u.short_label()).collect();
            let dn: Vec<&str> = du.iter().map(|u| u.long_label()).collect();
            let dsel = du.iter().position(|u| *u == s.click().repeat.duration.unit).unwrap_or(0);
            if let Some(i) =
                ui.segmented(id("s.dunit"), ur.with_w(ur.w.min(150.0)), &dl, &dn, dsel, "Duration unit", !locked)
                && s.set_duration_unit(du[i])
            {
                fx.push(Effect::Changed);
            }
        }
    }
    y += ROW_H;
    let h = s.repeat_hint();
    hint_line(ui, id("hint.repeat"), Rect::new(PAD + 2.0, y, INNER_W, HINT_H), &h);
    y += HINT_H + SECTION_GAP - 4.0;
    ui.a11y_end();

    // Location.
    let sec = Rect::new(PAD, y, INNER_W, LABEL_H + 2.0 * ROW_H + 8.0 + HINT_H);
    ui.group(id("g.location"), sec, "Click location");
    section_label(ui, Rect::new(PAD, y, INNER_W, 18.0), "Click location");
    y += LABEL_H;
    let lm = LocationMode::ALL;
    let ll: Vec<&str> = lm.iter().map(|m| m.label()).collect();
    let lsel = lm.iter().position(|m| *m == s.click().location.mode).unwrap_or(0);
    if let Some(i) =
        ui.segmented(id("s.location"), Rect::new(PAD, y, INNER_W, ROW_H), &ll, &ll, lsel, "Location mode", !locked)
    {
        s.click_mut().location.mode = lm[i];
        fx.push(Effect::Changed);
    }
    y += ROW_H + 8.0;
    let row = Rect::new(PAD, y, INNER_W, ROW_H);
    match s.click().location.mode {
        LocationMode::Cursor => {
            info_row(ui, id("location.info"), row, "Clicks wherever the pointer is.");
        }
        LocationMode::Fixed => {
            let (xr, rest) = row.split_left(104.0, 8.0);
            let (yr, br) = rest.split_left(104.0, 8.0);
            field(ui, s, fx, FieldKey::X, xr, "X coordinate", Some("X"), !locked && s.picking.is_none());
            field(ui, s, fx, FieldKey::Y, yr, "Y coordinate", Some("Y"), !locked && s.picking.is_none());
            if s.picking.is_some() {
                if ui.button(id("b.pick"), br, &Btn::new("Cancel", Kind::Secondary)) {
                    fx.push(Effect::CancelPick);
                }
            } else if ui.button(
                id("b.pick"),
                br,
                &Btn::new("Pick", Kind::Secondary)
                    .enabled(!locked)
                    .description(Some("Click a point anywhere on screen to use it")),
            ) {
                fx.push(Effect::PickPoint);
            }
        }
    }
    y += ROW_H;
    let h = s.location_hint();
    hint_line(ui, id("hint.location"), Rect::new(PAD + 2.0, y, INNER_W, HINT_H), &h);
    y += HINT_H + SECTION_GAP - 6.0;
    ui.a11y_end();

    // Advanced.
    let open = s.settings.window.advanced_open;
    let summary = s.advanced_summary();
    if ui.disclosure(id("d.advanced"), Rect::new(PAD - 8.0, y, INNER_W + 16.0, ROW_H), "Advanced", &summary, open) {
        s.settings.window.advanced_open = !open;
        fx.push(Effect::Changed);
    }
    y += ROW_H + 6.0;
    if s.settings.window.advanced_open {
        let fade = ui.anim(id("advanced.fade"), 1.0, 160.0);
        ui.draw.push_opacity(fade);
        let sec = Rect::new(PAD, y, INNER_W, 160.0);
        ui.group(id("g.advanced"), sec, "Advanced");
        let (lc, rc) = Rect::new(PAD, y, INNER_W, LABEL_H + ROW_H).split_left((INNER_W - 10.0) / 2.0, 10.0);
        section_label(ui, Rect::new(lc.x, y, lc.w, 18.0), "Start delay");
        section_label(ui, Rect::new(rc.x, y, rc.w, 18.0), "Press duration");
        field(
            ui,
            s,
            fx,
            FieldKey::Delay,
            Rect::new(lc.x, y + LABEL_H, lc.w, ROW_H),
            "Start delay in seconds",
            Some("s"),
            !locked,
        );
        field(
            ui,
            s,
            fx,
            FieldKey::Hold,
            Rect::new(rc.x, y + LABEL_H, rc.w, ROW_H),
            "Press duration in milliseconds",
            Some("ms"),
            !locked,
        );
        y += LABEL_H + ROW_H;
        let h = s.advanced_hint();
        hint_line(ui, id("hint.advanced"), Rect::new(PAD + 2.0, y, INNER_W, HINT_H), &h);
        y += HINT_H + 4.0;
        let precise = s.click().precise_timing;
        if ui.switch(
            id("sw.precise"),
            Rect::new(PAD, y, INNER_W, 48.0),
            "Precise timing",
            Some("Sub-millisecond accuracy. Uses a little more CPU while clicking."),
            precise,
            !locked,
        ) {
            s.click_mut().precise_timing = !precise;
            fx.push(Effect::Changed);
        }
        y += 48.0 + 8.0;
        ui.a11y_end();
        ui.draw.pop_opacity();
    } else {
        // Reset so the next open fades in again.
        let _ = ui.anim(id("advanced.fade"), 0.0, 0.0);
    }
    y + 4.0
}

fn shortcut_row(ui: &mut Ui<'_>, s: &mut State, fx: &mut Vec<Effect>, role: HotkeyRole, y: f32) -> f32 {
    let t = ui.theme;
    let idx = role_index(role);
    let key = match role {
        HotkeyRole::StartStop => s.settings.hotkeys.start_stop,
        HotkeyRole::EmergencyStop => Some(s.settings.hotkeys.emergency_stop),
    };
    let row = Rect::new(PAD, y, INNER_W, ROW_H);
    let base = id(match role {
        HotkeyRole::StartStop => "hk.start",
        HotkeyRole::EmergencyStop => "hk.emergency",
    });
    ui.group(base, row.with_h(ROW_H + HINT_H), role.label());
    ui.draw.text(Rect::new(PAD, y, 130.0, ROW_H), role.label(), BODY, t.text, Align::Start);
    let capturing = s.capture == Some(role);
    // Right-aligned buttons.
    let (rest, b2) = row.split_right(ROW_H, 6.0);
    let (rest, b1) = rest.split_right(84.0, 6.0);
    let chip_area = Rect::new(PAD + 130.0, y, rest.right() - PAD - 130.0, ROW_H);
    if capturing {
        let pr = chip_area;
        ui.draw.fill(pr, 8.0, t.accent_soft);
        ui.draw.stroke(pr.inset(0.5), 7.5, t.accent, 1.5);
        let hint = if role == HotkeyRole::EmergencyStop { "Press keys…" } else { "Press keys… (Esc cancels)" };
        ui.draw.text(pr.inset_xy(10.0, 0.0), hint, CAPTION, t.accent_text, Align::Start);
        let mut n = Node::new(Role::Status);
        n.set_value(format!("Recording a shortcut for {}. Press the keys now.", role.label().to_lowercase()));
        ui.a11y_add(sub(base, 9), pr, n);
        if ui.button(sub(base, 1), b1, &Btn::new("Cancel", Kind::Secondary)) {
            fx.push(Effect::CancelCapture);
        }
    } else {
        match key {
            Some(k) => {
                let parts = k.parts();
                let label = k.to_string();
                let w = ui.keycaps_width(&parts);
                ui.keycaps(chip_area.right() - w, chip_area.center().y, &parts, t.text, t.border_strong, t.surface);
                let mut n = Node::new(Role::Label);
                n.set_value(format!("Current shortcut: {label}"));
                ui.a11y_add(sub(base, 9), chip_area, n);
            }
            None => {
                ui.draw.text(chip_area, "None", BODY, t.text_secondary, Align::End);
                let mut n = Node::new(Role::Label);
                n.set_value("No shortcut");
                ui.a11y_add(sub(base, 9), chip_area, n);
            }
        }
        let enabled = s.capture.is_none() && !s.run.is_active();
        if ui.button(
            sub(base, 1),
            b1,
            &Btn::new("Change", Kind::Secondary).enabled(enabled).description(Some(role.label())),
        ) {
            fx.push(Effect::BeginCapture(role));
        }
    }
    let (icon, label, target) = match role {
        HotkeyRole::StartStop => (Icon::Close, "Remove shortcut", None),
        HotkeyRole::EmergencyStop => (Icon::Reset, "Reset to Esc", Some(Hotkey::DEFAULT_EMERGENCY)),
    };
    let differs = match role {
        HotkeyRole::StartStop => key.is_some(),
        HotkeyRole::EmergencyStop => key != Some(Hotkey::DEFAULT_EMERGENCY),
    };
    if ui.icon_button(sub(base, 2), b2, icon, label, differs && !capturing && !s.run.is_active()) {
        fx.push(Effect::SetHotkey(role, target));
    }
    let mut y = y + ROW_H;
    if let Some(m) = &s.shortcut_msg[idx] {
        let h = Hint { text: m.text.clone(), kind: if m.error { HintKind::Error } else { HintKind::Warning } };
        hint_line(ui, sub(base, 3), Rect::new(PAD + 2.0, y, INNER_W, HINT_H), &h);
        y += HINT_H;
    }
    ui.a11y_end();
    y + 8.0
}

fn settings_body(ui: &mut Ui<'_>, s: &mut State, fx: &mut Vec<Effect>, top: f32) -> f32 {
    let t = ui.theme;
    let mut y = top + 4.0;
    let heading = |ui: &mut Ui<'_>, y: &mut f32, text: &str, nid: u64| {
        let r = Rect::new(PAD, *y, INNER_W, 20.0);
        let c = ui.theme.text_secondary;
        ui.draw.text(r, text, LABEL, c, Align::Start);
        let mut n = Node::new(Role::Heading);
        n.set_label(text);
        n.set_level(2);
        ui.a11y_add(nid, r, n);
        *y += 26.0;
    };

    heading(ui, &mut y, "Appearance", id("st.h.appearance"));
    let themes = ThemePreference::ALL;
    let tl: Vec<&str> = themes.iter().map(|t| t.label()).collect();
    let tsel = themes.iter().position(|x| *x == s.settings.theme).unwrap_or(0);
    if let Some(i) = ui.segmented(id("st.theme"), Rect::new(PAD, y, INNER_W, ROW_H), &tl, &tl, tsel, "Theme", true) {
        s.settings.theme = themes[i];
        fx.push(Effect::ThemeChanged);
        fx.push(Effect::Changed);
    }
    y += ROW_H + 22.0;

    heading(ui, &mut y, "Shortcuts", id("st.h.shortcuts"));
    y = shortcut_row(ui, s, fx, HotkeyRole::StartStop, y);
    let hold = s.settings.hotkeys.hold;
    let can_hold = s.settings.hotkeys.start_stop.is_some_and(|k| k.can_hold());
    if ui.switch(
        id("st.hold"),
        Rect::new(PAD, y, INNER_W, 48.0),
        "Hold to click",
        Some(if can_hold {
            "Clicks only while you hold the start/stop shortcut."
        } else {
            "Needs a function key on its own, such as F6, for start/stop."
        }),
        hold,
        can_hold && s.capture.is_none() && !s.run.is_active(),
    ) {
        fx.push(Effect::SetHold(!hold));
    }
    y += 48.0 + 10.0;
    y = shortcut_row(ui, s, fx, HotkeyRole::EmergencyStop, y);
    let note = "Shortcuts work while MyClicker is minimized. The emergency stop is active only while clicking and always wins.";
    y += ui.paragraph(Some(id("st.hk.note")), Rect::new(PAD, y, INNER_W, 40.0), note, CAPTION, t.text_secondary);
    y += 22.0;

    heading(ui, &mut y, "Window", id("st.h.window"));
    let w = s.settings.window;
    if ui.switch(id("st.top"), Rect::new(PAD, y, INNER_W, 32.0), "Keep on top", None, w.always_on_top, true) {
        s.settings.window.always_on_top = !w.always_on_top;
        fx.push(Effect::TopmostChanged);
        fx.push(Effect::Changed);
    }
    y += 32.0 + 8.0;
    if ui.switch(
        id("st.tray"),
        Rect::new(PAD, y, INNER_W, 48.0),
        "Close to notification area",
        Some("Closing the window keeps MyClicker running next to the clock."),
        w.close_to_tray,
        true,
    ) {
        s.settings.window.close_to_tray = !w.close_to_tray;
        fx.push(Effect::Changed);
    }
    y += 48.0 + 8.0;
    if ui.switch(
        id("st.autostart"),
        Rect::new(PAD, y, INNER_W, 48.0),
        "Start with Windows",
        Some("Opens in the notification area when you sign in. Never starts clicking."),
        s.autostart,
        true,
    ) {
        fx.push(Effect::Autostart(!s.autostart));
    }
    y += 48.0 + 22.0;

    heading(ui, &mut y, "Data", id("st.h.data"));
    let where_ = if s.custom_settings_dir {
        "Settings are stored in the folder given with --settings-dir."
    } else if s.portable {
        "Portable mode: settings are stored next to MyClicker.exe."
    } else {
        "Settings are stored in your user profile."
    };
    y += ui.paragraph(Some(id("st.data.where")), Rect::new(PAD, y, INNER_W, 20.0), where_, CAPTION, t.text_secondary);
    let path_rect = Rect::new(PAD, y, INNER_W, 20.0);
    ui.label(id("st.data.path"), path_rect, &s.settings_path, CAPTION, t.text_secondary);
    y += 26.0;
    let (b1, b2) = Rect::new(PAD, y, INNER_W, ROW_H).split_left((INNER_W - 8.0) / 2.0, 8.0);
    if ui.button(id("st.open"), b1, &Btn::new("Open folder", Kind::Secondary).icon(Icon::Folder).style(BODY)) {
        fx.push(Effect::OpenSettingsFolder);
    }
    if ui.button(id("st.diag"), b2, &Btn::new("Copy diagnostics", Kind::Secondary).icon(Icon::Copy).style(BODY)) {
        fx.push(Effect::CopyDiagnostics);
    }
    y += ROW_H + 8.0;
    let idle = !s.run.is_active() && s.capture.is_none();
    if s.confirm_reset && idle {
        y += ui.paragraph(
            Some(id("st.reset.text")),
            Rect::new(PAD, y + 2.0, INNER_W, 40.0),
            "Reset theme, shortcuts and window options? Your profiles stay as they are.",
            BODY,
            t.text,
        ) + 8.0;
        let (b1, b2) = Rect::new(PAD, y, INNER_W, ROW_H).split_left((INNER_W - 8.0) / 2.0, 8.0);
        if ui.button(id("st.reset.yes"), b1, &Btn::new("Reset", Kind::Primary)) {
            s.confirm_reset = false;
            fx.push(Effect::ResetSettings);
        }
        if ui.button(id("st.reset.no"), b2, &Btn::new("Cancel", Kind::Secondary)) {
            s.confirm_reset = false;
        }
    } else {
        let r = Rect::new(PAD, y, INNER_W, ROW_H);
        let b = Btn::new("Reset settings", Kind::Secondary).icon(Icon::Reset).style(BODY).enabled(idle);
        if ui.button(id("st.reset"), r, &b) {
            s.confirm_reset = true;
            ui.mem.set_focus(Some(id("st.reset.no")), ui.mem.focus_visible);
        }
    }
    y += ROW_H + 22.0;

    heading(ui, &mut y, "Help", id("st.h.help"));
    let start = s.settings.hotkeys.start_stop.map_or("Start".to_string(), |k| k.to_string());
    let stop = s.settings.hotkeys.emergency_stop;
    let how = if s.hold_key().is_some() {
        format!("Set the interval, point at the target and hold {start}. Release it to stop.")
    } else {
        format!("Set the interval, point at the target and press {start}. Press it again to stop.")
    };
    for (i, text) in [
        how,
        format!("{stop} always stops at once, whatever is on screen."),
        "To click one spot while you move the mouse, set the location to Fixed point.".to_string(),
        "No clicks in a program that runs as administrator? Windows blocks them on purpose.".to_string(),
    ]
    .iter()
    .enumerate()
    {
        let nid = sub(id("st.help"), i as u64);
        y += ui.paragraph(Some(nid), Rect::new(PAD, y, INNER_W, 40.0), text, CAPTION, t.text_secondary) + 5.0;
    }
    y += 17.0;

    heading(ui, &mut y, "About", id("st.h.about"));
    let about = format!("MyClicker {} · MIT License", s.version);
    ui.label(id("st.about.version"), Rect::new(PAD, y, INNER_W, 20.0), &about, BODY, t.text);
    y += 22.0;
    y += ui.paragraph(
        Some(id("st.about.privacy")),
        Rect::new(PAD, y, INNER_W, 40.0),
        "No ads, accounts or telemetry. MyClicker contains no networking code.",
        CAPTION,
        t.text_secondary,
    );
    y += 4.0;
    let tagline = Rect::new(PAD, y, INNER_W, 20.0);
    ui.draw.text(tagline, "Everything you need. Nothing you don't.", CAPTION, t.accent_text, Align::Start);
    y + 30.0
}

fn footer(ui: &mut Ui<'_>, s: &State, fx: &mut Vec<Effect>, top: f32) {
    let t = ui.theme;
    let bar = Rect::new(0.0, top, WIDTH, FOOTER_H);
    ui.draw.fill(bar, 0.0, t.bg);
    ui.draw.line(Point::new(0.0, top + 0.5), Point::new(WIDTH, top + 0.5), t.border, 1.0);
    let br = Rect::new(PAD, top + 14.0, INNER_W, 44.0);
    let key = s.settings.hotkeys.start_stop.filter(|_| s.start_stop_registered);
    let parts: Vec<&str> = key.map(|k| k.parts()).unwrap_or_default();
    let active = s.run.is_active();
    let plan = s.plan();
    let caption = if active {
        if ui.button(id("b.startstop"), br, &Btn::new("Stop", Kind::Danger).icon(Icon::Stop).keys(&parts)) {
            fx.push(Effect::Stop);
        }
        format!("{} stops instantly from anywhere", s.settings.hotkeys.emergency_stop)
    } else {
        let enabled = s.can_start();
        let desc = plan.as_ref().err().cloned();
        if ui.button(
            id("b.startstop"),
            br,
            &Btn::new("Start", Kind::Primary)
                .icon(Icon::Play)
                .keys(&parts)
                .enabled(enabled)
                .description(desc.as_deref()),
        ) {
            fx.push(Effect::Start);
        }
        match (&plan, s.picking.is_some(), s.capture.is_some()) {
            (_, true, _) => "Finish picking a point first".into(),
            (_, _, true) => "Finish recording the shortcut first".into(),
            (Err(_), _, _) => "Fix the highlighted setting to start".into(),
            (Ok(_), _, _) if key.is_none() => {
                format!("{} stops instantly while clicking", s.settings.hotkeys.emergency_stop)
            }
            (Ok(_), _, _) if let Some(k) = s.hold_key() => format!("Hold {k} to click from anywhere"),
            (Ok(_), _, _) => {
                format!("{} starts and stops from anywhere", key.map(|k| k.to_string()).unwrap_or_default())
            }
        }
    };
    let cr = Rect::new(PAD, top + 62.0, INNER_W, 16.0);
    let cc = if plan.is_err() && !active { t.danger_text } else { t.text_secondary };
    ui.draw.text(cr, caption.as_str(), CAPTION, cc, Align::Center);
    let mut n = Node::new(Role::Label);
    n.set_value(caption);
    ui.a11y_add(id("footer.caption"), cr, n);
}

fn toast(ui: &mut Ui<'_>, s: &mut State, bottom: f32) {
    let Some(tst) = s.toast.clone() else { return };
    let t = ui.theme;
    let w = INNER_W;
    let h = 44.0;
    let r = Rect::new(PAD, bottom - h - 10.0, w, h);
    let k = ui.anim(id("toast.in"), 1.0, 160.0);
    ui.draw.push_opacity(k);
    let r = r.offset(0.0, (1.0 - k) * 8.0);
    ui.draw.shadow(r.offset(0.0, 2.0), 10.0, t.shadow);
    ui.draw.fill(r, 10.0, t.raised);
    let edge = match tst.kind {
        ToastKind::Error => t.danger_text,
        ToastKind::Success => t.success,
        ToastKind::Info => t.border_strong,
    };
    ui.draw.stroke(r.inset(0.5), 9.5, if t.high_contrast_mode() { t.text } else { edge }, 1.0);
    let icon = match tst.kind {
        ToastKind::Error => Icon::Warning,
        ToastKind::Success => Icon::Check,
        ToastKind::Info => Icon::Info,
    };
    ui.draw.icon(Point::new(r.x + 20.0, r.center().y), icon, 14.0, edge);
    let tr = Rect::new(r.x + 38.0, r.y, r.w - 38.0 - 40.0, r.h);
    ui.draw.text(tr, tst.text.as_str(), BODY, t.text, Align::Start);
    ui.draw.pop_opacity();
    let mut n = Node::new(if tst.kind == ToastKind::Error { Role::Alert } else { Role::Status });
    n.set_label(tst.text.clone());
    n.set_live(if tst.kind == ToastKind::Error { accesskit::Live::Assertive } else { accesskit::Live::Polite });
    ui.a11y_add(id("toast"), r, n);
    if ui.icon_button(
        id("toast.close"),
        Rect::new(r.right() - 38.0, r.y + 6.0, 32.0, 32.0),
        Icon::Close,
        "Dismiss",
        true,
    ) {
        s.toast = None;
    }
}

fn profiles_menu(ui: &mut Ui<'_>, s: &mut State, fx: &mut Vec<Effect>) {
    let Some(menu) = s.menu.clone() else { return };
    let t = ui.theme;
    let w = 280.0;
    let x = WIDTH - PAD - w;
    let top = HEADER_H - 6.0;
    let item_h = 34.0;
    let n_profiles = s.profiles().len();
    let visible = n_profiles.min(7) as f32;
    let list_h = visible * item_h;
    let actions_h = match &menu {
        Menu::ConfirmDelete | Menu::ConfirmReset => 112.0,
        _ => 7.0 * item_h + 16.0,
    };
    let h = 12.0 + 26.0 + list_h + 8.0 + actions_h + 8.0;
    let panel = Rect::new(x, top, w, h);
    ui.draw.shadow(panel.offset(0.0, 6.0), 14.0, t.shadow);
    ui.draw.shadow(panel.offset(0.0, 2.0), 12.0, t.shadow);
    ui.draw.fill(panel, 12.0, t.raised);
    ui.draw.stroke(panel.inset(0.5), 11.5, if t.high_contrast_mode() { t.text } else { t.border }, 1.0);
    let mut node = Node::new(Role::Dialog);
    node.set_label("Profiles");
    ui.a11y_begin(id("menu"), panel, node);
    let ix = x + 6.0;
    let iw = w - 12.0;
    let mut y = top + 12.0;
    ui.draw.text(Rect::new(x + 16.0, y, iw, 18.0), "Profiles", LABEL, t.text_secondary, Align::Start);
    y += 26.0;

    // Profile list (scrolls when long).
    let viewport = Rect::new(x + 1.0, y, w - 2.0, list_h);
    let mut ly = ui.begin_scroll(id("menu.list"), viewport);
    let active = s.profiles().active_index();
    let names: Vec<String> = s.profiles().all().iter().map(|p| p.name.clone()).collect();
    for (i, name) in names.iter().enumerate() {
        let r = Rect::new(ix, ly, iw, item_h);
        let iid = sub(id("menu.item"), i as u64);
        match &menu {
            Menu::Rename { text, error } if i == active => {
                let mut txt = text.clone();
                let f = Field::text("Profile name", MAX_NAME_CHARS).error(error.as_deref());
                let fr = r.inset_xy(2.0, 2.0);
                let resp = ui.text_field(iid, fr, &mut txt, &f);
                let mut new_menu = Menu::Rename { text: txt.clone(), error: error.clone() };
                if resp.changed {
                    new_menu = Menu::Rename { text: txt.clone(), error: None };
                }
                if resp.submitted {
                    match s.settings.profiles.rename(active, &txt) {
                        Ok(()) => {
                            fx.push(Effect::Changed);
                            new_menu = Menu::List;
                        }
                        Err(e) => new_menu = Menu::Rename { text: txt.clone(), error: Some(e.to_string()) },
                    }
                } else if resp.cancelled {
                    new_menu = Menu::List;
                }
                s.menu = Some(new_menu);
            }
            _ => {
                if ui.menu_item(iid, r, None, name, Some(i == active), false, true) && i != active {
                    if s.settings.profiles.select(i).is_ok() {
                        s.reload_fields();
                        s.last = None;
                        fx.push(Effect::Changed);
                    }
                    s.menu = None;
                }
            }
        }
        ly += item_h;
    }
    ui.end_scroll(ly);
    y += list_h + 4.0;
    ui.draw.line(Point::new(x + 12.0, y + 0.5), Point::new(x + w - 12.0, y + 0.5), t.border, 1.0);
    y += 6.0;
    let active_name = s.profiles().active().name.clone();
    match &menu {
        Menu::ConfirmDelete | Menu::ConfirmReset => {
            let deleting = matches!(menu, Menu::ConfirmDelete);
            let msg = if deleting {
                format!("Delete \"{active_name}\"? This can't be undone.")
            } else {
                format!("Reset \"{active_name}\" to default settings?")
            };
            y += ui.paragraph(
                Some(id("menu.confirm.text")),
                Rect::new(x + 16.0, y + 4.0, w - 32.0, 40.0),
                &msg,
                BODY,
                t.text,
            ) + 14.0;
            let (b1, b2) = Rect::new(x + 12.0, y, w - 24.0, ROW_H).split_left((w - 24.0 - 8.0) / 2.0, 8.0);
            let kind = if deleting { Kind::Danger } else { Kind::Primary };
            if ui.button(id("menu.confirm.yes"), b1, &Btn::new(if deleting { "Delete" } else { "Reset" }, kind)) {
                let r = if deleting {
                    s.settings.profiles.delete(active).map(|_| ())
                } else {
                    s.settings.profiles.reset(active)
                };
                match r {
                    Ok(()) => {
                        s.reload_fields();
                        s.last = None;
                        fx.push(Effect::Changed);
                        s.show_toast(
                            if deleting {
                                format!("Deleted \"{active_name}\"")
                            } else {
                                format!("Reset \"{active_name}\"")
                            },
                            ToastKind::Success,
                        );
                    }
                    Err(e) => s.show_toast(e.to_string(), ToastKind::Error),
                }
                s.menu = Some(Menu::List);
            }
            if ui.button(id("menu.confirm.no"), b2, &Btn::new("Cancel", Kind::Secondary)) {
                s.menu = Some(Menu::List);
            }
        }
        _ => {
            let renaming = matches!(menu, Menu::Rename { .. });
            let item = |ui: &mut Ui<'_>,
                        y: &mut f32,
                        key: &str,
                        icon: Icon,
                        label: &str,
                        danger: bool,
                        enabled: bool|
             -> bool {
                let r = Rect::new(ix, *y, iw, item_h);
                *y += item_h;
                ui.menu_item(id(key), r, Some(icon), label, None, danger, enabled && !renaming)
            };
            if item(
                ui,
                &mut y,
                "menu.new",
                Icon::Add,
                "New profile",
                false,
                n_profiles < myclicker_core::profiles::MAX_PROFILES,
            ) {
                match s.settings.profiles.create(None) {
                    Ok(i) => {
                        let _ = s.settings.profiles.select(i);
                        s.reload_fields();
                        s.last = None;
                        fx.push(Effect::Changed);
                        let name = s.profiles().active().name.clone();
                        s.menu = Some(Menu::Rename { text: name, error: None });
                        ui.mem.set_focus(Some(sub(id("menu.item"), i as u64)), true);
                    }
                    Err(e) => s.show_toast(e.to_string(), ToastKind::Error),
                }
            }
            if item(
                ui,
                &mut y,
                "menu.dup",
                Icon::Copy,
                "Duplicate",
                false,
                n_profiles < myclicker_core::profiles::MAX_PROFILES,
            ) {
                match s.settings.profiles.duplicate(active) {
                    Ok(i) => {
                        let _ = s.settings.profiles.select(i);
                        s.reload_fields();
                        fx.push(Effect::Changed);
                    }
                    Err(e) => s.show_toast(e.to_string(), ToastKind::Error),
                }
            }
            if item(ui, &mut y, "menu.rename", Icon::Rename, "Rename", false, true) {
                s.menu = Some(Menu::Rename { text: active_name.clone(), error: None });
                ui.mem.set_focus(Some(sub(id("menu.item"), active as u64)), true);
            }
            if item(ui, &mut y, "menu.delete", Icon::Delete, "Delete", true, n_profiles > 1) {
                s.menu = Some(Menu::ConfirmDelete);
            }
            y += 4.0;
            ui.draw.line(Point::new(x + 12.0, y + 0.5), Point::new(x + w - 12.0, y + 0.5), t.border, 1.0);
            y += 4.0;
            if item(ui, &mut y, "menu.import", Icon::Import, "Import…", false, true) {
                fx.push(Effect::Import);
                s.menu = None;
            }
            if item(ui, &mut y, "menu.export", Icon::Export, "Export…", false, true) {
                fx.push(Effect::Export);
                s.menu = None;
            }
            if item(ui, &mut y, "menu.reset", Icon::Reset, "Reset to defaults", false, true) {
                s.menu = Some(Menu::ConfirmReset);
            }
        }
    }
    ui.a11y_end();
}

/// Builds one frame. `height` is the window's client height in DIPs.
pub fn build(ui: &mut Ui<'_>, s: &mut State, height: f32) -> ViewOut {
    let mut fx = Vec::new();
    let t = ui.theme;
    ui.draw.fill(Rect::new(0.0, 0.0, WIDTH, height), 0.0, t.bg);
    let menu_open = s.menu.is_some();
    // Header, body, footer in tab order; the menu is drawn last, on top.
    // The header's profile button stays usable while the menu is open (it closes it).
    header(ui, s, &mut fx);
    ui.set_input_enabled(!menu_open);
    let body_top = HEADER_H;
    let footer_top = (height - FOOTER_H).max(body_top);
    let viewport = Rect::new(0.0, body_top, WIDTH, footer_top - body_top);
    let scroll_id = if s.page == Page::Main { id("body.main") } else { id("body.settings") };
    let top = ui.begin_scroll(scroll_id, viewport);
    let bottom = match s.page {
        Page::Main => main_body(ui, s, &mut fx, top),
        Page::Settings => settings_body(ui, s, &mut fx, top),
    };
    ui.end_scroll(bottom);
    let body_height = bottom - top;
    footer(ui, s, &mut fx, footer_top);
    ui.set_input_enabled(true);
    toast(ui, s, footer_top);
    if menu_open {
        profiles_menu(ui, s, &mut fx);
    }
    // Keyboard shortcuts inside the window.
    if ui.take_key(vk::ESCAPE, false) {
        if s.menu.is_some() {
            s.menu = None;
        } else if s.picking.is_some() {
            fx.push(Effect::CancelPick);
        } else if s.confirm_reset {
            s.confirm_reset = false;
        } else if s.page == Page::Settings && s.capture.is_none() {
            s.page = Page::Main;
        }
        ui.request_repaint();
    }
    ViewOut { effects: fx, body_height }
}

/// Window client height wanted for the current content.
pub fn wanted_height(body_height: f32) -> f32 {
    HEADER_H + body_height + FOOTER_H
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::RunView;
    use crate::theme::Theme;
    use crate::ui::testing::FakeHost;
    use crate::ui::{Event, KeyMods, Memory, Output};
    use myclicker_core::store::Settings;
    use myclicker_core::units::NS_PER_S;

    fn frame(mem: &mut Memory, s: &mut State, ev: Event) -> (Output, ViewOut) {
        let theme = Theme::light();
        let mut ui = Ui::new(mem, &theme, &FakeHost, &ev, 1.25, Rect::new(0.0, 0.0, WIDTH, 760.0), "MyClicker");
        let v = build(&mut ui, s, 760.0);
        (ui.finish(), v)
    }

    fn state() -> State {
        let mut s = State::new(Settings::default());
        s.start_stop_registered = true;
        s
    }

    fn find<'a>(out: &'a Output, label: &str) -> Option<&'a Node> {
        out.nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some(label) || n.value() == Some(label))
    }

    #[test]
    fn main_screen_has_named_controls() {
        let mut mem = Memory::default();
        let mut s = state();
        let (out, v) = frame(&mut mem, &mut s, Event::None);
        assert!(v.effects.is_empty());
        for label in [
            "Click interval",
            "Interval unit",
            "Mouse button",
            "Click type",
            "Repeat",
            "Click location",
            "Advanced",
            "Start",
            "Settings",
            "Profile: Default",
        ] {
            assert!(find(&out, label).is_some(), "missing accessible control {label}");
        }
        let start = find(&out, "Start").unwrap();
        assert_eq!(start.role(), Role::Button);
        assert_eq!(start.keyboard_shortcut(), Some("F6"));
        assert!(out.draw.texts().contains(&"Ready"));
        assert!(v.body_height > 400.0 && v.body_height < 700.0, "body height {}", v.body_height);
    }

    #[test]
    fn keyboard_only_start() {
        let mut mem = Memory::default();
        let mut s = state();
        // Tab until the Start button has focus, then press Enter.
        let start = id("b.startstop");
        for _ in 0..40 {
            if mem.focus == Some(start) {
                break;
            }
            frame(&mut mem, &mut s, Event::Key { vk: vk::TAB, mods: KeyMods::default() });
        }
        assert_eq!(mem.focus, Some(start));
        let (_, v) = frame(&mut mem, &mut s, Event::Key { vk: vk::RETURN, mods: KeyMods::default() });
        assert_eq!(v.effects, vec![Effect::Start]);
    }

    #[test]
    fn running_shows_stop_and_locks_settings() {
        let mut mem = Memory::default();
        let mut s = state();
        s.run = RunView::Running { clicks: 1234, elapsed_ns: 5 * NS_PER_S };
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        assert!(out.draw.texts().contains(&"1,234 clicks"));
        let stop = find(&out, "Stop").expect("stop button");
        assert!(!stop.is_disabled());
        let interval = find(&out, "Click interval").unwrap();
        let _ = interval;
        let (_, v) =
            frame(&mut mem, &mut s, Event::Action { target: id("b.startstop"), action: crate::ui::UiAction::Click });
        assert_eq!(v.effects, vec![Effect::Stop]);
    }

    #[test]
    fn invalid_interval_disables_start_with_reason() {
        let mut mem = Memory::default();
        let mut s = state();
        *s.fields.get_mut(FieldKey::Interval) = String::new();
        s.apply_field(FieldKey::Interval);
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        let start = find(&out, "Start").unwrap();
        assert!(start.is_disabled());
        assert!(start.description().is_some());
        assert!(out.draw.texts().contains(&"Fix the highlighted setting to start"));
    }

    #[test]
    fn profile_menu_create_and_rename() {
        let mut mem = Memory::default();
        let mut s = state();
        let (_, _) =
            frame(&mut mem, &mut s, Event::Action { target: id("h.profile"), action: crate::ui::UiAction::Click });
        assert_eq!(s.menu, Some(Menu::List));
        let (_, v) =
            frame(&mut mem, &mut s, Event::Action { target: id("menu.new"), action: crate::ui::UiAction::Click });
        assert!(v.effects.contains(&Effect::Changed));
        assert_eq!(s.profiles().len(), 2);
        assert!(matches!(s.menu, Some(Menu::Rename { .. })));
        // The rename field takes focus; type a name and press Enter.
        frame(&mut mem, &mut s, Event::None);
        frame(&mut mem, &mut s, Event::Key { vk: vk::KEY_A, mods: KeyMods { ctrl: true, ..Default::default() } });
        for c in "Fast".chars() {
            frame(&mut mem, &mut s, Event::Char(c));
        }
        frame(&mut mem, &mut s, Event::Key { vk: vk::RETURN, mods: KeyMods::default() });
        assert_eq!(s.profiles().active().name, "Fast");
        assert_eq!(s.menu, Some(Menu::List));
        // Escape closes the menu.
        frame(&mut mem, &mut s, Event::Key { vk: vk::ESCAPE, mods: KeyMods::default() });
        assert_eq!(s.menu, None);
    }

    fn act(mem: &mut Memory, s: &mut State, target: u64) -> Vec<Effect> {
        frame(mem, s, Event::Action { target, action: crate::ui::UiAction::Click }).1.effects
    }

    #[test]
    fn hold_mode_is_offered_and_explained() {
        let mut mem = Memory::default();
        let mut s = state();
        s.page = Page::Settings;
        assert_eq!(act(&mut mem, &mut s, id("st.hold")), vec![Effect::SetHold(true)]);
        // Not with a shortcut that cannot be held.
        s.settings.hotkeys.start_stop = Some(Hotkey::parse("Ctrl+Alt+S").unwrap());
        assert_eq!(act(&mut mem, &mut s, id("st.hold")), vec![]);
        s.settings.hotkeys = Default::default();
        s.settings.hotkeys.hold = true;
        s.page = Page::Main;
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        for text in ["Hold F6 to click from anywhere", "Clicks for as long as you hold F6."] {
            assert!(out.draw.texts().contains(&text), "{text}");
        }
        s.run = RunView::Running { clicks: 1, elapsed_ns: NS_PER_S };
        s.hold_run = true;
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        assert!(out.draw.texts().contains(&"Release F6 to stop · Esc stops instantly"));
        // Without the shortcut there is nothing to hold.
        s.run = RunView::Idle;
        s.start_stop_registered = false;
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        assert!(!out.draw.texts().iter().any(|t| t.starts_with("Hold F6")));
    }

    #[test]
    fn reset_settings_asks_first() {
        let mut mem = Memory::default();
        let mut s = state();
        s.page = Page::Settings;
        assert_eq!(act(&mut mem, &mut s, id("st.reset")), vec![]);
        assert!(s.confirm_reset);
        assert_eq!(act(&mut mem, &mut s, id("st.reset.no")), vec![]);
        assert!(!s.confirm_reset);
        act(&mut mem, &mut s, id("st.reset"));
        frame(&mut mem, &mut s, Event::Key { vk: vk::ESCAPE, mods: KeyMods::default() });
        assert!(!s.confirm_reset && s.page == Page::Settings, "Esc answers no and stays on the page");
        act(&mut mem, &mut s, id("st.reset"));
        assert_eq!(act(&mut mem, &mut s, id("st.reset.yes")), vec![Effect::ResetSettings]);
        assert!(!s.confirm_reset);
    }

    #[test]
    fn settings_page_round_trip() {
        let mut mem = Memory::default();
        let mut s = state();
        frame(&mut mem, &mut s, Event::Action { target: id("h.settings"), action: crate::ui::UiAction::Click });
        assert_eq!(s.page, Page::Settings);
        let (out, _) = frame(&mut mem, &mut s, Event::None);
        assert!(find(&out, "Theme").is_some());
        assert!(find(&out, "Keep on top").is_some());
        let (_, v) = frame(
            &mut mem,
            &mut s,
            Event::Action { target: sub(id("st.theme"), 2), action: crate::ui::UiAction::Click },
        );
        assert!(v.effects.contains(&Effect::ThemeChanged));
        assert_eq!(s.settings.theme, ThemePreference::Dark);
        frame(&mut mem, &mut s, Event::Key { vk: vk::ESCAPE, mods: KeyMods::default() });
        assert_eq!(s.page, Page::Main);
    }
}
