//! A small, deterministic vector rasterizer for the logo.
//!
//! Scanline coverage with 16 sub-scanlines per pixel and exact horizontal
//! span coverage, nonzero fill rule, linear gradients, premultiplied "over"
//! compositing. Output is identical on every machine, so generated icons are
//! reproducible.

use myclicker_core::logo::{Paint, Pt, Rgba, Seg, Shape};

const SUBSAMPLES: usize = 16;

/// Premultiplied RGBA image, f32 per channel.
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub px: Vec<[f32; 4]>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Image {
        Image { width, height, px: vec![[0.0; 4]; width * height] }
    }

    /// Straight-alpha RGBA8 bytes.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for p in &self.px {
            let a = p[3].clamp(0.0, 1.0);
            let un = |c: f32| if a > 0.0 { (c / a).clamp(0.0, 1.0) } else { 0.0 };
            out.push((un(p[0]) * 255.0).round() as u8);
            out.push((un(p[1]) * 255.0).round() as u8);
            out.push((un(p[2]) * 255.0).round() as u8);
            out.push((a * 255.0).round() as u8);
        }
        out
    }
}

/// Maps view-box coordinates to pixels.
#[derive(Clone, Copy)]
pub struct Transform {
    pub scale: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Transform {
    fn apply(&self, p: Pt) -> (f32, f32) {
        (p.x * self.scale + self.dx, p.y * self.scale + self.dy)
    }
}

/// Edge with direction for the nonzero rule.
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dir: i32,
}

fn flatten(path: &[Seg], t: Transform) -> Vec<Edge> {
    let mut edges = Vec::new();
    let mut start = (0.0, 0.0);
    let mut cur = (0.0, 0.0);
    let push = |a: (f32, f32), b: (f32, f32), edges: &mut Vec<Edge>| {
        if (a.1 - b.1).abs() < 1e-6 {
            return;
        }
        if a.1 < b.1 {
            edges.push(Edge { x0: a.0, y0: a.1, x1: b.0, y1: b.1, dir: 1 });
        } else {
            edges.push(Edge { x0: b.0, y0: b.1, x1: a.0, y1: a.1, dir: -1 });
        }
    };
    for seg in path {
        match *seg {
            Seg::Move(p) => {
                if cur != start {
                    push(cur, start, &mut edges);
                }
                start = t.apply(p);
                cur = start;
            }
            Seg::Line(p) => {
                let p = t.apply(p);
                push(cur, p, &mut edges);
                cur = p;
            }
            Seg::Quad(c, p) => {
                let c = t.apply(c);
                let p = t.apply(p);
                const STEPS: usize = 16;
                let mut prev = cur;
                for i in 1..=STEPS {
                    let s = i as f32 / STEPS as f32;
                    let u = 1.0 - s;
                    let q = (
                        u * u * cur.0 + 2.0 * u * s * c.0 + s * s * p.0,
                        u * u * cur.1 + 2.0 * u * s * c.1 + s * s * p.1,
                    );
                    push(prev, q, &mut edges);
                    prev = q;
                }
                cur = p;
            }
            Seg::Close => {
                push(cur, start, &mut edges);
                cur = start;
            }
        }
    }
    if cur != start {
        push(cur, start, &mut edges);
    }
    edges
}

fn coverage(edges: &[Edge], w: usize, h: usize) -> Vec<f32> {
    let mut cov = vec![0.0f32; w * h];
    let mut xs: Vec<(f32, i32)> = Vec::new();
    for row in 0..h {
        for k in 0..SUBSAMPLES {
            let y = row as f32 + (k as f32 + 0.5) / SUBSAMPLES as f32;
            xs.clear();
            for e in edges {
                if y >= e.y0 && y < e.y1 {
                    let t = (y - e.y0) / (e.y1 - e.y0);
                    xs.push((e.x0 + t * (e.x1 - e.x0), e.dir));
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for i in 0..xs.len() {
                let before = winding;
                winding += xs[i].1;
                if before == 0 && winding != 0 {
                    // span starts at xs[i]; find where winding returns to 0
                    let x0 = xs[i].0;
                    let mut wv = winding;
                    let mut j = i + 1;
                    while j < xs.len() {
                        wv += xs[j].1;
                        if wv == 0 {
                            break;
                        }
                        j += 1;
                    }
                    let x1 = if j < xs.len() { xs[j].0 } else { w as f32 };
                    add_span(&mut cov[row * w..(row + 1) * w], x0, x1, 1.0 / SUBSAMPLES as f32);
                }
            }
        }
    }
    cov
}

fn add_span(row: &mut [f32], x0: f32, x1: f32, weight: f32) {
    let w = row.len() as f32;
    let x0 = x0.clamp(0.0, w);
    let x1 = x1.clamp(0.0, w);
    if x1 <= x0 {
        return;
    }
    let first = x0.floor() as usize;
    let last = (x1.ceil() as usize).min(row.len());
    for (px, cell) in row.iter_mut().enumerate().take(last).skip(first) {
        let l = (px as f32).max(x0);
        let r = (px as f32 + 1.0).min(x1);
        if r > l {
            *cell += (r - l) * weight;
        }
    }
}

fn color_at(paint: &Paint, x: f32, y: f32, t: Transform) -> [f32; 4] {
    let c = |c: Rgba| [f32::from(c.0) / 255.0, f32::from(c.1) / 255.0, f32::from(c.2) / 255.0, f32::from(c.3) / 255.0];
    match paint {
        Paint::Solid(col) => c(*col),
        Paint::Linear { from, to, stops } => {
            let (fx, fy) = t.apply(*from);
            let (tx, ty) = t.apply(*to);
            let (dx, dy) = (tx - fx, ty - fy);
            let len2 = (dx * dx + dy * dy).max(1e-6);
            let s = (((x - fx) * dx + (y - fy) * dy) / len2).clamp(0.0, 1.0);
            let mut prev = stops[0];
            if s <= prev.0 {
                return c(prev.1);
            }
            for &stop in &stops[1..] {
                if s <= stop.0 {
                    let k = (s - prev.0) / (stop.0 - prev.0).max(1e-6);
                    let a = c(prev.1);
                    let b = c(stop.1);
                    return [
                        a[0] + (b[0] - a[0]) * k,
                        a[1] + (b[1] - a[1]) * k,
                        a[2] + (b[2] - a[2]) * k,
                        a[3] + (b[3] - a[3]) * k,
                    ];
                }
                prev = stop;
            }
            c(prev.1)
        }
    }
}

/// Paints shapes over an image.
pub fn paint(img: &mut Image, shapes: &[Shape], t: Transform) {
    for shape in shapes {
        let edges = flatten(&shape.path, t);
        let cov = coverage(&edges, img.width, img.height);
        for (i, &c) in cov.iter().enumerate() {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.0 {
                continue;
            }
            let x = (i % img.width) as f32 + 0.5;
            let y = (i / img.width) as f32 + 0.5;
            let col = color_at(&shape.paint, x, y, t);
            let a = col[3] * c;
            let src = [col[0] * a, col[1] * a, col[2] * a, a];
            let dst = &mut img.px[i];
            for ch in 0..4 {
                dst[ch] = src[ch] + dst[ch] * (1.0 - a);
            }
        }
    }
}
