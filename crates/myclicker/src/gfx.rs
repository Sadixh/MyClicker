//! Direct2D + DirectWrite renderer for the display list.
//!
//! Drawing happens only when Windows asks for a paint or the UI changes; there
//! is no render loop. Text layouts are cached between frames and evicted when
//! a frame no longer uses them.

use crate::draw::{Align, Cmd, DrawList, TextStyle};
use crate::geom::Rect;
use crate::textedit::{char_index_of_utf16, utf16_offset};
use crate::theme::Color;
use myclicker_core::logo::{self, Detail, Paint, Seg};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HWND};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FILL_MODE_WINDING, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1CreateFactory, ID2D1Brush, ID2D1Factory,
    ID2D1HwndRenderTarget, ID2D1PathGeometry, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_HIT_TEST_METRICS, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{BOOL, HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// How a text format lays out text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Line(Align),
    /// No trimming, leading (for measuring and caret positions).
    Plain,
    Wrap,
    Icon,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LayoutKey {
    text: String,
    style: TextStyle,
    kind: Kind,
    w: u32,
    h: u32,
}

struct Target {
    rt: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    logo_brushes: [Vec<ID2D1Brush>; 2],
}

struct LogoShapes {
    geometry: Vec<ID2D1PathGeometry>,
    paints: Vec<Paint>,
}

pub struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    family: HSTRING,
    icon_family: HSTRING,
    formats: RefCell<HashMap<(TextStyle, Kind), IDWriteTextFormat>>,
    layouts: RefCell<HashMap<LayoutKey, (IDWriteTextLayout, bool)>>,
    line_heights: RefCell<HashMap<TextStyle, f32>>,
    ellipsis: RefCell<Option<IDWriteInlineObject>>,
    round: ID2D1StrokeStyle,
    logo: [LogoShapes; 2],
    target: Option<Target>,
    hwnd: HWND,
    pub software: bool,
    dpi: f32,
}

fn color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

fn rgba(c: logo::Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(c.0) / 255.0,
        g: f32::from(c.1) / 255.0,
        b: f32::from(c.2) / 255.0,
        a: f32::from(c.3) / 255.0,
    }
}

fn rectf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

impl Gfx {
    pub fn new(hwnd: HWND, software: bool) -> Result<Gfx> {
        // SAFETY: plain factory creation.
        let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        // SAFETY: plain factory creation.
        let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let has = |name: &str| -> bool {
            let mut coll = None;
            // SAFETY: out-pointer to a local.
            if unsafe { dw.GetSystemFontCollection(&mut coll, false) }.is_err() {
                return false;
            }
            let Some(coll) = coll else { return false };
            let mut index = 0u32;
            let mut exists = BOOL(0);
            // SAFETY: valid strings and out-pointers.
            unsafe { coll.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists) }.is_ok() && exists.as_bool()
        };
        let family = if has("Segoe UI Variable Text") { "Segoe UI Variable Text" } else { "Segoe UI" };
        let icon_family = if has("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            dashOffset: 0.0,
        };
        // SAFETY: valid properties.
        let round = unsafe { d2d.CreateStrokeStyle(&props, None)? };
        let logo = [Self::logo_shapes(&d2d, Detail::Full)?, Self::logo_shapes(&d2d, Detail::Small)?];
        Ok(Gfx {
            d2d,
            dw,
            family: HSTRING::from(family),
            icon_family: HSTRING::from(icon_family),
            formats: RefCell::new(HashMap::new()),
            layouts: RefCell::new(HashMap::new()),
            line_heights: RefCell::new(HashMap::new()),
            ellipsis: RefCell::new(None),
            round,
            logo,
            target: None,
            hwnd,
            software,
            dpi: 96.0,
        })
    }

    pub fn font_family(&self) -> String {
        self.family.to_string()
    }

    fn logo_shapes(d2d: &ID2D1Factory, detail: Detail) -> Result<LogoShapes> {
        let shapes = logo::mark(detail);
        let mut geometry = Vec::new();
        let mut paints = Vec::new();
        for shape in shapes {
            // SAFETY: standard path-geometry construction; the sink is closed.
            unsafe {
                let g = d2d.CreatePathGeometry()?;
                let sink = g.Open()?;
                sink.SetFillMode(D2D1_FILL_MODE_WINDING);
                let mut open = false;
                for seg in &shape.path {
                    match *seg {
                        Seg::Move(p) => {
                            if open {
                                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            }
                            sink.BeginFigure(v2(p.x, p.y), D2D1_FIGURE_BEGIN_FILLED);
                            open = true;
                        }
                        Seg::Line(p) => sink.AddLine(v2(p.x, p.y)),
                        Seg::Quad(c, p) => sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                            point1: v2(c.x, c.y),
                            point2: v2(p.x, p.y),
                        }),
                        Seg::Close => {
                            if open {
                                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                                open = false;
                            }
                        }
                    }
                }
                if open {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                }
                sink.Close()?;
                geometry.push(g);
            }
            paints.push(shape.paint);
        }
        Ok(LogoShapes { geometry, paints })
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi = dpi as f32;
        if let Some(t) = &self.target {
            // SAFETY: valid render target.
            unsafe { t.rt.SetDpi(self.dpi, self.dpi) };
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if let Some(t) = &self.target {
            // SAFETY: valid render target; failure is handled at the next draw.
            if unsafe { t.rt.Resize(&D2D_SIZE_U { width, height }) }.is_err() {
                self.target = None;
            }
        }
    }

    /// Releases the render target (and its video memory) while hidden.
    pub fn release_target(&mut self) {
        self.target = None;
    }

    fn create_target(&mut self, width: u32, height: u32) -> Result<()> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: if self.software { D2D1_RENDER_TARGET_TYPE_SOFTWARE } else { D2D1_RENDER_TARGET_TYPE_DEFAULT },
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: self.dpi,
            dpiY: self.dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: self.hwnd,
            pixelSize: D2D_SIZE_U { width, height },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: valid properties for our own window.
        let rt = unsafe { self.d2d.CreateHwndRenderTarget(&props, &hprops)? };
        // SAFETY: valid render target.
        let brush = unsafe { rt.CreateSolidColorBrush(&color(Color::hex(0)), None)? };
        let mut logo_brushes: [Vec<ID2D1Brush>; 2] = [Vec::new(), Vec::new()];
        for (i, set) in self.logo.iter().enumerate() {
            for p in &set.paints {
                // SAFETY: brush creation on a valid target.
                let b: ID2D1Brush = unsafe {
                    match p {
                        Paint::Solid(c) => rt.CreateSolidColorBrush(&rgba(*c), None)?.into(),
                        Paint::Linear { from, to, stops } => {
                            let stops: Vec<D2D1_GRADIENT_STOP> = stops
                                .iter()
                                .map(|(o, c)| D2D1_GRADIENT_STOP { position: *o, color: rgba(*c) })
                                .collect();
                            let coll =
                                rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                            let lp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: v2(from.x, from.y),
                                endPoint: v2(to.x, to.y),
                            };
                            rt.CreateLinearGradientBrush(&lp, None, &coll)?.into()
                        }
                    }
                };
                logo_brushes[i].push(b);
            }
        }
        self.target = Some(Target { rt, brush, logo_brushes });
        Ok(())
    }

    fn format(&self, style: TextStyle, kind: Kind) -> Result<IDWriteTextFormat> {
        if let Some(f) = self.formats.borrow().get(&(style, kind)) {
            return Ok(f.clone());
        }
        let family = if kind == Kind::Icon { &self.icon_family } else { &self.family };
        let weight = if kind == Kind::Icon { 400 } else { i32::from(style.weight) };
        // SAFETY: valid strings; plain DirectWrite object creation.
        let f = unsafe {
            let f = self.dw.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size(),
                &HSTRING::from("en-us"),
            )?;
            match kind {
                Kind::Line(align) => {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    f.SetTextAlignment(match align {
                        Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                        Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                        Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    })?;
                    let sign = {
                        let mut e = self.ellipsis.borrow_mut();
                        if e.is_none() {
                            *e = Some(self.dw.CreateEllipsisTrimmingSign(&f)?);
                        }
                        e.clone()
                    };
                    let trimming = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    f.SetTrimming(&trimming, sign.as_ref())?;
                }
                Kind::Plain => {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                }
                Kind::Wrap => {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
                }
                Kind::Icon => {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                }
            }
            f
        };
        self.formats.borrow_mut().insert((style, kind), f.clone());
        Ok(f)
    }

    fn layout(&self, text: &str, style: TextStyle, kind: Kind, w: f32, h: f32) -> Option<IDWriteTextLayout> {
        let key = LayoutKey { text: text.to_string(), style, kind, w: w.max(0.0).to_bits(), h: h.max(0.0).to_bits() };
        if let Some(entry) = self.layouts.borrow_mut().get_mut(&key) {
            entry.1 = true;
            return Some(entry.0.clone());
        }
        let format = self.format(style, kind).ok()?;
        // SAFETY: valid format; the text is copied by DirectWrite.
        let l = unsafe { self.dw.CreateTextLayout(&wide(text), &format, w.max(0.0), h.max(0.0)) }.ok()?;
        let mut cache = self.layouts.borrow_mut();
        if cache.len() > 2000 {
            cache.clear();
        }
        cache.insert(key, (l.clone(), true));
        Some(l)
    }

    /// Drops cached layouts not used since the previous call.
    pub fn evict(&self) {
        self.layouts.borrow_mut().retain(|_, v| {
            let keep = v.1;
            v.1 = false;
            keep
        });
    }

    fn metrics(l: &IDWriteTextLayout) -> DWRITE_TEXT_METRICS {
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: out-pointer to a local.
        let _ = unsafe { l.GetMetrics(&mut m) };
        m
    }

    pub fn text_width(&self, text: &str, style: TextStyle) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        self.layout(text, style, Kind::Plain, 10_000.0, 1_000.0)
            .map_or(0.0, |l| Self::metrics(&l).widthIncludingTrailingWhitespace)
    }

    pub fn line_height(&self, style: TextStyle) -> f32 {
        if let Some(h) = self.line_heights.borrow().get(&style) {
            return *h;
        }
        let h = self
            .layout("Ag", style, Kind::Plain, 1000.0, 1000.0)
            .map_or(style.size() * 1.33, |l| Self::metrics(&l).height);
        self.line_heights.borrow_mut().insert(style, h);
        h
    }

    pub fn paragraph_height(&self, text: &str, style: TextStyle, width: f32) -> f32 {
        self.layout(text, style, Kind::Wrap, width, 10_000.0).map_or(0.0, |l| Self::metrics(&l).height)
    }

    pub fn caret_x(&self, text: &str, style: TextStyle, index: usize) -> f32 {
        if text.is_empty() || index == 0 {
            return 0.0;
        }
        let Some(l) = self.layout(text, style, Kind::Plain, 10_000.0, 1_000.0) else { return 0.0 };
        let pos = utf16_offset(text, index) as u32;
        let (mut x, mut y) = (0.0f32, 0.0f32);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: out-pointers to locals.
        let _ = unsafe { l.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m) };
        x
    }

    pub fn hit_index(&self, text: &str, style: TextStyle, x: f32) -> usize {
        if text.is_empty() {
            return 0;
        }
        let Some(l) = self.layout(text, style, Kind::Plain, 10_000.0, 1_000.0) else { return 0 };
        let mut trailing = BOOL(0);
        let mut inside = BOOL(0);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        // SAFETY: out-pointers to locals.
        if unsafe { l.HitTestPoint(x, 1.0, &mut trailing, &mut inside, &mut m) }.is_err() {
            return 0;
        }
        let pos = m.textPosition as usize + if trailing.as_bool() { m.length as usize } else { 0 };
        char_index_of_utf16(text, pos)
    }

    /// Draws a frame. Returns `Ok(true)` if the device was lost and the frame
    /// must be drawn again on a new target.
    pub fn render(&mut self, list: &DrawList, width: u32, height: u32, clear: Color) -> Result<bool> {
        if width == 0 || height == 0 {
            return Ok(false);
        }
        if self.target.is_none() {
            self.create_target(width, height)?;
        }
        let Some(t) = self.target.as_ref() else { return Ok(false) };
        let rt = t.rt.clone();
        let brush = t.brush.clone();
        // SAFETY: drawing on a valid target between BeginDraw/EndDraw.
        let result = unsafe {
            rt.BeginDraw();
            rt.SetTransform(&Matrix3x2::identity());
            rt.Clear(Some(&color(clear)));
            let mut clips = 0usize;
            for cmd in &list.cmds {
                self.draw_cmd(&rt, &brush, cmd, &mut clips);
            }
            while clips > 0 {
                rt.PopAxisAlignedClip();
                clips -= 1;
            }
            rt.EndDraw(None, None)
        };
        match result {
            Err(e) if e.code() == D2DERR_RECREATE_TARGET => {
                self.target = None;
                Ok(true)
            }
            other => other.map(|()| false),
        }
    }

    unsafe fn draw_cmd(&self, rt: &ID2D1HwndRenderTarget, brush: &ID2D1SolidColorBrush, cmd: &Cmd, clips: &mut usize) {
        // SAFETY (whole function): called between BeginDraw and EndDraw on a valid target.
        unsafe {
            match cmd {
                Cmd::Fill { rect, radius, color: c } => {
                    brush.SetColor(&color(*c));
                    if *radius <= 0.0 {
                        rt.FillRectangle(&rectf(*rect), brush);
                    } else {
                        let rr = D2D1_ROUNDED_RECT { rect: rectf(*rect), radiusX: *radius, radiusY: *radius };
                        rt.FillRoundedRectangle(&rr, brush);
                    }
                }
                Cmd::Stroke { rect, radius, color: c, width } => {
                    brush.SetColor(&color(*c));
                    let rr =
                        D2D1_ROUNDED_RECT { rect: rectf(*rect), radiusX: radius.max(0.0), radiusY: radius.max(0.0) };
                    rt.DrawRoundedRectangle(&rr, brush, *width, None);
                }
                Cmd::Line { a, b, color: c, width } => {
                    brush.SetColor(&color(*c));
                    rt.DrawLine(v2(a.x, a.y), v2(b.x, b.y), brush, *width, &self.round);
                }
                Cmd::Circle { center, radius, color: c, stroke } => {
                    brush.SetColor(&color(*c));
                    let e = D2D1_ELLIPSE { point: v2(center.x, center.y), radiusX: *radius, radiusY: *radius };
                    match stroke {
                        Some(w) => rt.DrawEllipse(&e, brush, *w, None),
                        None => rt.FillEllipse(&e, brush),
                    }
                }
                Cmd::Text { rect, text, style, color: c, align } => {
                    if let Some(l) = self.layout(text, *style, Kind::Line(*align), rect.w, rect.h) {
                        brush.SetColor(&color(*c));
                        rt.DrawTextLayout(v2(rect.x, rect.y), &l, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    }
                }
                Cmd::Paragraph { rect, text, style, color: c } => {
                    if let Some(l) = self.layout(text, *style, Kind::Wrap, rect.w, 10_000.0) {
                        brush.SetColor(&color(*c));
                        rt.DrawTextLayout(v2(rect.x, rect.y), &l, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    }
                }
                Cmd::Icon { center, icon, size, color: c, rotate } => {
                    let style = TextStyle::new(*size, 400);
                    let mut buf = [0u16; 2];
                    let s = icon.glyph().encode_utf16(&mut buf);
                    let text = String::from_utf16_lossy(s);
                    let box_ = size * 2.0;
                    if let Some(l) = self.layout(&text, style, Kind::Icon, box_, box_) {
                        brush.SetColor(&color(*c));
                        if *rotate != 0.0 {
                            rt.SetTransform(&Matrix3x2::rotation_around(*rotate, v2(center.x, center.y)));
                        }
                        rt.DrawTextLayout(
                            v2(center.x - box_ / 2.0, center.y - box_ / 2.0),
                            &l,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                        if *rotate != 0.0 {
                            rt.SetTransform(&Matrix3x2::identity());
                        }
                    }
                }
                Cmd::Logo { rect, opacity } => {
                    let Some(t) = &self.target else { return };
                    let px = rect.w * self.dpi / 96.0;
                    let set = if px >= 30.0 { 0 } else { 1 };
                    let s = rect.w.min(rect.h) / logo::VIEWBOX;
                    let m = Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: rect.x, M32: rect.y };
                    rt.SetTransform(&m);
                    for (g, b) in self.logo[set].geometry.iter().zip(&t.logo_brushes[set]) {
                        b.SetOpacity(*opacity);
                        rt.FillGeometry(g, b, None);
                    }
                    rt.SetTransform(&Matrix3x2::identity());
                }
                Cmd::Shadow { rect, radius, color: c } => {
                    for i in 1..=3 {
                        let d = i as f32 * 1.5;
                        brush.SetColor(&color(c.alpha(0.45 / i as f32)));
                        let r = rect.inset(-d);
                        let rr = D2D1_ROUNDED_RECT { rect: rectf(r), radiusX: radius + d, radiusY: radius + d };
                        rt.FillRoundedRectangle(&rr, brush);
                    }
                }
                Cmd::PushClip(r) => {
                    rt.PushAxisAlignedClip(&rectf(*r), D2D1_ANTIALIAS_MODE_ALIASED);
                    *clips += 1;
                }
                Cmd::PopClip => {
                    if *clips > 0 {
                        rt.PopAxisAlignedClip();
                        *clips -= 1;
                    }
                }
            }
        }
    }
}
