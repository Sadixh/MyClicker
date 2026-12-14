//! The MyClicker mark as vector data.
//!
//! One definition feeds the in-app header (drawn with Direct2D), the icon
//! generator (`cargo xtask icon`) and the SVG in the repository, so the mark is
//! identical everywhere and crisp at every size and DPI.
//!
//! Coordinates are in a 530 × 530 view box. The mark is two tilted cards (a
//! translucent lavender card behind a deep navy-to-indigo card), a white cursor
//! and three short "click" rays.

/// RGBA color, straight (not premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

/// A point in view-box units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
}

const fn pt(x: f32, y: f32) -> Pt {
    // Source artwork coordinates are offset by (360, 270).
    Pt { x: x - 360.0, y: y - 270.0 }
}

/// Path segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    /// Start a new figure.
    Move(Pt),
    /// Straight line.
    Line(Pt),
    /// Quadratic Bézier with one control point.
    Quad(Pt, Pt),
    /// Close the figure.
    Close,
}

/// Fill paint.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// One color.
    Solid(Rgba),
    /// Linear gradient between two points with (offset, color) stops.
    Linear {
        /// Start point (offset 0).
        from: Pt,
        /// End point (offset 1).
        to: Pt,
        /// Stops, offsets ascending in 0..=1.
        stops: Vec<(f32, Rgba)>,
    },
}

/// A filled shape (nonzero fill rule).
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// Outline.
    pub path: Vec<Seg>,
    /// Fill.
    pub paint: Paint,
}

/// View box size (square).
pub const VIEWBOX: f32 = 530.0;

/// How much detail to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Everything (32 px and larger).
    Full,
    /// No rays or tail highlight; for 16–24 px icons.
    Small,
}

/// Brand colors.
pub mod colors {
    use super::Rgba;
    /// Deep navy from the wordmark ("Clicker").
    pub const NAVY: Rgba = Rgba(0x0B, 0x10, 0x35, 0xFF);
    /// Indigo from the wordmark ("My").
    pub const INDIGO: Rgba = Rgba(0x3F, 0x22, 0xE6, 0xFF);
    /// Back card, top.
    pub const LAVENDER: Rgba = Rgba(0xAE, 0xB5, 0xF3, 0xFF);
    /// Back card, bottom.
    pub const LAVENDER_LIGHT: Rgba = Rgba(0xDD, 0xDF, 0xFA, 0xFF);
    /// Front card, top-left.
    pub const CARD_DARK: Rgba = Rgba(0x0A, 0x0F, 0x4A, 0xFF);
    /// Front card, middle.
    pub const CARD_MID: Rgba = Rgba(0x1C, 0x1D, 0x8E, 0xFF);
    /// Front card, bottom-right glow.
    pub const CARD_GLOW: Rgba = Rgba(0x4F, 0x3C, 0xFF, 0xFF);
    /// Cursor and rays.
    pub const WHITE: Rgba = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
}

/// Outline of a polygon whose corners are rounded with quadratic curves.
/// The radius is clamped to half of each adjacent edge.
pub fn rounded_polygon(points: &[Pt], radius: f32) -> Vec<Seg> {
    let n = points.len();
    let mut out = Vec::with_capacity(n * 2 + 2);
    if n < 3 {
        return out;
    }
    let toward = |a: Pt, b: Pt, d: f32| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let d = d.min(len / 2.0);
        Pt { x: a.x + dx / len * d, y: a.y + dy / len * d }
    };
    for i in 0..n {
        let prev = points[(i + n - 1) % n];
        let cur = points[i];
        let next = points[(i + 1) % n];
        let enter = toward(cur, prev, radius);
        let exit = toward(cur, next, radius);
        if i == 0 {
            out.push(Seg::Move(enter));
        } else {
            out.push(Seg::Line(enter));
        }
        out.push(Seg::Quad(cur, exit));
    }
    out.push(Seg::Close);
    out
}

/// A stroke from `a` to `b` with round caps, as a filled outline.
pub fn capsule(a: Pt, b: Pt, width: f32) -> Vec<Seg> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = (dx * dx + dy * dy).sqrt().max(1e-6);
    let (nx, ny) = (-dy / len * width / 2.0, dx / len * width / 2.0);
    let (ex, ey) = (dx / len * width / 2.0, dy / len * width / 2.0);
    // A rectangle extended by half the width at both ends, fully rounded.
    let corners = [
        Pt { x: a.x - ex + nx, y: a.y - ey + ny },
        Pt { x: b.x + ex + nx, y: b.y + ey + ny },
        Pt { x: b.x + ex - nx, y: b.y + ey - ny },
        Pt { x: a.x - ex - nx, y: a.y - ey - ny },
    ];
    rounded_polygon(&corners, width / 2.0)
}

/// The mark's shapes, back to front.
pub fn mark(detail: Detail) -> Vec<Shape> {
    use colors::*;
    let mut shapes = Vec::with_capacity(8);

    // Back card.
    shapes.push(Shape {
        path: rounded_polygon(&[pt(372.0, 452.0), pt(748.0, 292.0), pt(748.0, 560.0), pt(372.0, 705.0)], 46.0),
        paint: Paint::Linear {
            from: pt(748.0, 292.0),
            to: pt(400.0, 705.0),
            stops: vec![(0.0, LAVENDER), (1.0, LAVENDER_LIGHT)],
        },
    });

    // Front card.
    shapes.push(Shape {
        path: rounded_polygon(&[pt(447.0, 522.0), pt(875.0, 357.0), pt(875.0, 662.0), pt(447.0, 778.0)], 48.0),
        paint: Paint::Linear {
            from: pt(470.0, 470.0),
            to: pt(880.0, 680.0),
            stops: vec![(0.0, CARD_DARK), (0.55, CARD_MID), (1.0, CARD_GLOW)],
        },
    });

    if detail == Detail::Full {
        // Cursor tail: a lighter band running from the cursor to the card edge.
        shapes.push(Shape {
            path: rounded_polygon(&[pt(616.0, 628.0), pt(664.0, 686.0), pt(612.0, 772.0), pt(566.0, 778.0)], 12.0),
            paint: Paint::Linear {
                from: pt(585.0, 778.0),
                to: pt(642.0, 650.0),
                stops: vec![(0.0, Rgba(0x74, 0x8C, 0xFF, 0xFF)), (1.0, Rgba(0x3A, 0x3C, 0xD8, 0x00))],
            },
        });
    }

    // Cursor.
    shapes.push(Shape {
        path: rounded_polygon(
            &[pt(717.0, 537.0), pt(553.0, 590.0), pt(620.0, 622.0), pt(666.0, 688.0)],
            if detail == Detail::Full { 9.0 } else { 6.0 },
        ),
        paint: Paint::Solid(WHITE),
    });

    if detail == Detail::Full {
        for (a, b) in [
            (pt(716.0, 452.0), pt(711.0, 500.0)),
            (pt(742.0, 517.0), pt(777.0, 481.0)),
            (pt(752.0, 545.0), pt(806.0, 543.0)),
        ] {
            shapes.push(Shape { path: capsule(a, b, 11.0), paint: Paint::Solid(WHITE) });
        }
    }
    shapes
}

/// Renders the mark as a standalone SVG document.
pub fn to_svg(detail: Detail) -> String {
    let hex = |c: Rgba| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
    let mut defs = String::new();
    let mut body = String::new();
    for (i, shape) in mark(detail).iter().enumerate() {
        let mut d = String::new();
        for seg in &shape.path {
            match seg {
                Seg::Move(p) => d.push_str(&format!("M{:.1} {:.1}", p.x, p.y)),
                Seg::Line(p) => d.push_str(&format!("L{:.1} {:.1}", p.x, p.y)),
                Seg::Quad(c, p) => d.push_str(&format!("Q{:.1} {:.1} {:.1} {:.1}", c.x, c.y, p.x, p.y)),
                Seg::Close => d.push('Z'),
            }
        }
        let fill = match &shape.paint {
            Paint::Solid(c) => hex(*c),
            Paint::Linear { from, to, stops } => {
                defs.push_str(&format!(
                    "<linearGradient id=\"g{i}\" gradientUnits=\"userSpaceOnUse\" x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\">",
                    from.x, from.y, to.x, to.y
                ));
                for (o, c) in stops {
                    defs.push_str(&format!(
                        "<stop offset=\"{o}\" stop-color=\"{}\" stop-opacity=\"{:.3}\"/>",
                        hex(*c),
                        f32::from(c.3) / 255.0
                    ));
                }
                defs.push_str("</linearGradient>");
                format!("url(#g{i})")
            }
        };
        body.push_str(&format!("<path d=\"{d}\" fill=\"{fill}\"/>"));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {v} {v}\" width=\"{v}\" height=\"{v}\"><defs>{defs}</defs>{body}</svg>\n",
        v = VIEWBOX
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_fits_viewbox() {
        for detail in [Detail::Full, Detail::Small] {
            for shape in mark(detail) {
                for seg in shape.path {
                    let pts: Vec<Pt> = match seg {
                        Seg::Move(p) | Seg::Line(p) => vec![p],
                        Seg::Quad(c, p) => vec![c, p],
                        Seg::Close => vec![],
                    };
                    for p in pts {
                        assert!((0.0..=VIEWBOX).contains(&p.x) && (0.0..=VIEWBOX).contains(&p.y), "{p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn rounded_polygon_closes() {
        let path = rounded_polygon(&[pt(360.0, 270.0), pt(400.0, 270.0), pt(400.0, 310.0)], 5.0);
        assert!(matches!(path.first(), Some(Seg::Move(_))));
        assert!(matches!(path.last(), Some(Seg::Close)));
        assert_eq!(path.len(), 3 * 2 + 1);
    }

    #[test]
    fn svg_is_well_formed_enough() {
        let svg = to_svg(Detail::Full);
        assert!(svg.starts_with("<svg"));
        assert_eq!(svg.matches("<path").count(), mark(Detail::Full).len());
    }
}
