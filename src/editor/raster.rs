//! Local software rasterizer for the editor's GoodLookin DRI [`Scene`]s.
//!
//! Bit-identical to `goodlookindri_shell`'s `Framebuffer::replay` (same f32 operation order,
//! coverage, blending and text rules), with horizontal-band parallelism, conservative clip and
//! command bounding-box culling, a rectangle fast path for clips and shapes, scanline bounds for
//! filled polygons, and a cached plates layer for damaged live frames.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use openplugin::core::editor::{DamageRect, Frame};
use openplugin::dri::goodlookindri::color::Color;
use openplugin::dri::goodlookindri::scene::{Blend, Cmd, FontId, Image, Paint, Point, Rect, Scene, Shape, Stops};
use openplugin::dri::goodlookindri::{draw, hardware};
use openplugin::dri::text;
use openplugin::dri::DrawList;

/// The most pixels a frame may have (256 MB of framebuffer, the same limit as `SceneCanvas`).
const MAX_PIXELS: f32 = 64.0 * 1024.0 * 1024.0;
const BACKGROUND: u32 = 0x0010_1214;
const MAX_PIXEL_RECTS: usize = 6;
const FULL_SHARE: f64 = 0.6;
/// Regions smaller than this stay on the calling thread; spawning costs more than it saves.
const PARALLEL_MIN_AREA: u64 = 120_000;

/// GoodLookin DRI's knob/draw state is process-wide, so painting and rasterising are serialised.
static PAINT: Mutex<()> = Mutex::new(());

#[cfg(test)]
thread_local! {
    /// Test seam: how many more threads this thread may start before spawning is refused.
    static SPAWN_BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RectI {
    x0: i64,
    x1: i64,
    y0: i64,
    y1: i64,
}

impl RectI {
    fn new(x0: i64, x1: i64, y0: i64, y1: i64) -> Self {
        Self { x0, x1, y0, y1 }
    }
    fn is_empty(self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }
    fn intersect(self, o: Self) -> Self {
        Self { x0: self.x0.max(o.x0), x1: self.x1.min(o.x1), y0: self.y0.max(o.y0), y1: self.y1.min(o.y1) }
    }
    fn contains_rect(self, o: Self) -> bool {
        self.x0 <= o.x0 && o.x1 <= self.x1 && self.y0 <= o.y0 && o.y1 <= self.y1
    }
}

// ---- the SDK's distance functions and pixel blenders, unchanged --------------------------------

#[derive(Clone, Copy)]
struct Clip {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
}

#[inline]
fn sd_round(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let r = r.min(hx).min(hy).max(0.0);
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let (ox, oy) = (qx.max(0.0), qy.max(0.0));
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn sd_ellipse(px: f32, py: f32, cx: f32, cy: f32, a: f32, b: f32) -> f32 {
    let (a, b) = (a.max(1e-3), b.max(1e-3));
    let (dx, dy) = ((px - cx) / a, (py - cy) / b);
    ((dx * dx + dy * dy).sqrt() - 1.0) * a.min(b)
}

#[inline]
fn seg_dist(px: f32, py: f32, a: Point, b: Point) -> f32 {
    let (vx, vy) = (b.x - a.x, b.y - a.y);
    let (wx, wy) = (px - a.x, py - a.y);
    let l2 = vx * vx + vy * vy;
    let t = if l2 > 0.0 { ((wx * vx + wy * vy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (wx - vx * t, wy - vy * t);
    (dx * dx + dy * dy).sqrt()
}

#[inline]
fn poly_dist(pts: &[Point], closed: bool, px: f32, py: f32) -> f32 {
    let n = pts.len();
    let mut d = f32::MAX;
    let last = if closed { n } else { n.saturating_sub(1) };
    for i in 0..last {
        d = d.min(seg_dist(px, py, pts[i], pts[(i + 1) % n]));
    }
    d
}

#[inline]
fn poly_signed(pts: &[Point], px: f32, py: f32) -> f32 {
    let n = pts.len();
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > py) != (b.y > py) && px < (b.x - a.x) * (py - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    let d = poly_dist(pts, true, px, py);
    if inside { -d } else { d }
}

#[inline]
fn erfc(x: f32) -> f32 {
    let z = x.abs();
    let p = 1.0 + z * (0.278393 + z * (0.230389 + z * (0.000972 + z * 0.078108)));
    let p2 = p * p;
    let r = 1.0 / (p2 * p2);
    if x >= 0.0 { r } else { 2.0 - r }
}

#[inline]
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Product of the coverage of every active clip at a point.
#[inline]
fn clip_coverage(clips: &[Clip], px: f32, py: f32) -> f32 {
    let mut cov = 1.0;
    for c in clips {
        cov *= (0.5 - sd_round(px, py, c.cx, c.cy, c.hx, c.hy, c.r)).clamp(0.0, 1.0);
        if cov <= 0.0 {
            break;
        }
    }
    cov
}

#[inline]
fn blend(dst: &mut u32, col: Color, cov: f32) {
    let a = col.alpha_f() * cov;
    if a <= 0.0 {
        return;
    }
    let mix = |s: u8, d: u32| (d as f32 + (s as f32 - d as f32) * a).round() as u32;
    let (dr, dg, db) = ((*dst >> 16) & 255, (*dst >> 8) & 255, *dst & 255);
    *dst = (mix(col.r(), dr) << 16) | (mix(col.g(), dg) << 8) | mix(col.b(), db);
}

#[inline]
fn compose(dst: &mut u32, col: Color, cov: f32, mode: Blend) {
    let a = col.alpha_f() * cov;
    let ch = |s: u8, d: u32| -> u32 {
        let (s, d) = (s as f32, d as f32);
        let v = match mode {
            Blend::Add => d + s * a,
            _ => d + (255.0 - d) * s / 255.0 * a,
        };
        v.round().min(255.0) as u32
    };
    match mode {
        Blend::Over => blend(dst, col, cov),
        _ => {
            if a <= 0.0 {
                return;
            }
            let (dr, dg, db) = ((*dst >> 16) & 255, (*dst >> 8) & 255, *dst & 255);
            *dst = (ch(col.r(), dr) << 16) | (ch(col.g(), dg) << 8) | ch(col.b(), db);
        }
    }
}

/// Below this alpha a darken changes no channel after rounding.
const DARKEN_MIN: f32 = 0.45 / 255.0;

#[inline]
fn darken(dst: &mut u32, col: Color, cov: f32) {
    let a = col.alpha_f() * cov;
    if a <= DARKEN_MIN {
        return;
    }
    let ch = |s: u8, d: u32| (d as f32 * (1.0 - a * (1.0 - s as f32 / 255.0))).round() as u32;
    let (dr, dg, db) = ((*dst >> 16) & 255, (*dst >> 8) & 255, *dst & 255);
    *dst = (ch(col.r(), dr) << 16) | (ch(col.g(), dg) << 8) | ch(col.b(), db);
}

#[inline]
fn unpack(p: u32) -> [f32; 4] {
    [(p >> 24) as f32, ((p >> 16) & 255) as f32, ((p >> 8) & 255) as f32, (p & 255) as f32]
}

#[inline]
fn bilinear(img: &Image, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (img.w as i64, img.h as i64);
    let (fu, fv) = (u.floor(), v.floor());
    let (tx, ty) = (u - fu, v - fv);
    let at = |x: i64, y: i64| unpack(img.px[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize]);
    let (x, y) = (fu as i64, fv as i64);
    let (p00, p10, p01, p11) = (at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1));
    let mut o = [0.0; 4];
    for i in 0..4 {
        let top = p00[i] + (p10[i] - p00[i]) * tx;
        let bot = p01[i] + (p11[i] - p01[i]) * tx;
        o[i] = top + (bot - top) * ty;
    }
    o
}

#[inline]
fn over_pre(dst: &mut u32, p: [f32; 4], k: f32) {
    let inv = 1.0 - p[0] / 255.0 * k;
    let ch = |s: f32, d: u32| (s * k + d as f32 * inv).round().clamp(0.0, 255.0) as u32;
    let (dr, dg, db) = ((*dst >> 16) & 255, (*dst >> 8) & 255, *dst & 255);
    *dst = (ch(p[1], dr) << 16) | (ch(p[2], dg) << 8) | ch(p[3], db);
}

#[inline]
fn luma(r: u8, g: u8, b: u8) -> u32 {
    2 * r as u32 + 5 * g as u32 + b as u32
}

// ---- fills and shaders -------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Fill {
    Solid(Color),
    Grad { top: Color, bottom: Color, vertical: bool, bx: f32, by: f32, inv_v: f32, inv_d: f32 },
}

impl Fill {
    fn grad(top: Color, bottom: Color, vertical: bool, bx: f32, by: f32, bw: f32, bh: f32) -> Fill {
        if top == bottom {
            return Fill::Solid(top);
        }
        Fill::Grad { top, bottom, vertical, bx, by, inv_v: 1.0 / bh.max(1e-3), inv_d: 1.0 / (bw + bh).max(1e-3) }
    }
    #[inline(always)]
    fn at(&self, x: f32, y: f32) -> Color {
        match self {
            Fill::Solid(c) => *c,
            Fill::Grad { top, bottom, vertical, bx, by, inv_v, inv_d } => {
                let t = if *vertical { (y - *by) * *inv_v } else { ((x - *bx) + (y - *by)) * *inv_d };
                mix_color(*top, *bottom, t)
            }
        }
    }
}

#[inline(always)]
fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u32;
    let alpha = if a.a() == 255 && b.a() == 255 && !t.is_nan() { 255 } else { ch(a.a(), b.a()) };
    Color::rgba(ch(a.r(), b.r()), ch(a.g(), b.g()), ch(a.b(), b.b()), alpha)
}

#[derive(Clone, Copy)]
struct StopsPrep {
    len: usize,
    pos: [f32; 6],
    col: [Color; 6],
    t_max: Option<f32>,
    t_min: Option<f32>,
    transparent: bool,
}

impl StopsPrep {
    fn new(stops: &Stops) -> Self {
        let len = stops.len().min(6);
        let mut pos = [0.0; 6];
        let mut col = [Color(0); 6];
        for i in 0..len {
            let (p, c) = stops.get(i);
            pos[i] = p;
            col[i] = c;
        }
        let mut first = 0;
        while first < len && col[first].a() == 0 {
            first += 1;
        }
        let mut last = len;
        while last > 0 && col[last - 1].a() == 0 {
            last -= 1;
        }
        let transparent = first == len;
        let t_max = if first > 0 { Some(pos[first - 1]) } else { None };
        let t_min = if !transparent && last < len { Some(pos[last]) } else { None };
        Self { len, pos, col, t_max, t_min, transparent }
    }

    #[inline(always)]
    fn eval(&self, t: f32) -> Color {
        if t.is_nan() || t <= self.pos[0] {
            return self.col[0];
        }
        let mut i = 1;
        while i < self.len {
            if t <= self.pos[i] {
                let span = self.pos[i] - self.pos[i - 1];
                return mix_color(self.col[i - 1], self.col[i], if span > 0.0 { (t - self.pos[i - 1]) / span } else { 1.0 });
            }
            i += 1;
        }
        self.col[self.len - 1]
    }

    #[inline(always)]
    fn hidden(&self, t: f32) -> bool {
        match (self.t_max, self.t_min) {
            (Some(a), Some(b)) => t <= a || t >= b,
            (Some(a), None) => t <= a,
            (None, Some(b)) => t >= b,
            (None, None) => false,
        }
    }
}

#[derive(Clone, Copy)]
enum Shader {
    Solid(Color),
    Linear { stops: StopsPrep, ox: f32, oy: f32, dx: f32, dy: f32 },
    Radial { stops: StopsPrep, fx: f32, fy: f32, irx: f32, iry: f32, ex: f32, ey: f32, a: f32 },
    Conic { stops: StopsPrep, cx: f32, cy: f32, start: f32 },
}

impl Shader {
    fn new(paint: &Paint, sh: &Sdf, s: f32) -> Shader {
        match *paint {
            Paint::Solid(c) => Shader::Solid(c),
            Paint::Linear { stops, angle } => {
                let (c, n) = (angle.cos(), angle.sin());
                let he = (c.abs() * sh.hx + n.abs() * sh.hy).max(1e-3);
                Shader::Linear { stops: StopsPrep::new(&stops), ox: sh.cx - c * he, oy: sh.cy - n * he, dx: c / (2.0 * he), dy: n / (2.0 * he) }
            }
            Paint::Radial { stops, center, rx, ry, focus } => {
                let (irx, iry) = (1.0 / (rx * s).max(1e-3), 1.0 / (ry * s).max(1e-3));
                let (mut ex, mut ey) = ((center.x - focus.x) * s * irx, (center.y - focus.y) * s * iry);
                let l = (ex * ex + ey * ey).sqrt();
                if l > 0.98 {
                    ex *= 0.98 / l;
                    ey *= 0.98 / l;
                }
                let (fx, fy) = (center.x * s - ex / irx, center.y * s - ey / iry);
                Shader::Radial { stops: StopsPrep::new(&stops), fx, fy, irx, iry, ex, ey, a: ex * ex + ey * ey - 1.0 }
            }
            Paint::Conic { stops, center, start } => Shader::Conic { stops: StopsPrep::new(&stops), cx: center.x * s, cy: center.y * s, start },
        }
    }
}

#[derive(Clone, Copy)]
enum PaintKind {
    Fill(Fill),
    Shader(Shader),
}

/// A [`Shape`] in device pixels.
#[derive(Clone, Copy)]
struct Sdf {
    ellipse: bool,
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
}

impl Sdf {
    fn new(shape: Shape, s: f32) -> Sdf {
        let (rect, ellipse, r) = match shape {
            Shape::Ellipse(r) => (r, true, 0.0),
            Shape::Round(r, k) => (r, false, k),
        };
        Sdf { ellipse, cx: (rect.x + rect.w * 0.5) * s, cy: (rect.y + rect.h * 0.5) * s, hx: rect.w * 0.5 * s, hy: rect.h * 0.5 * s, r: r * s }
    }
    #[inline(always)]
    fn dist(&self, px: f32, py: f32) -> f32 {
        if self.ellipse {
            sd_ellipse(px, py, self.cx, self.cy, self.hx, self.hy)
        } else {
            sd_round(px, py, self.cx, self.cy, self.hx, self.hy, self.r)
        }
    }
    fn bb(&self, pad: f32) -> [f32; 4] {
        [self.cx - self.hx - pad, self.cy - self.hy - pad, self.cx + self.hx + pad, self.cy + self.hy + pad]
    }
}

fn bounds(pts: &[Point]) -> [f32; 4] {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in pts {
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    }
    b
}

// ---- per-row rounded/ellipse bounds ------------------------------------------------------------

fn outer_pixels(l: f64, u: f64) -> (i64, i64) {
    let x0 = (l - 0.5).floor() as i64;
    let x1 = (u - 0.5).ceil() as i64 + 1;
    (x0, x1)
}

fn inner_pixels(l: f64, u: f64) -> Option<(i64, i64)> {
    if l.is_nan() || u.is_nan() || l > u {
        return None;
    }
    let x0 = (l - 0.5).ceil() as i64;
    let x1 = (u - 0.5).floor() as i64 + 1;
    (x0 < x1).then_some((x0, x1))
}

#[derive(Clone, Copy)]
struct RowRound {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    r: f32,
}

impl RowRound {
    #[inline(always)]
    fn axes(&self, py: f64) -> Option<(f64, f64)> {
        let (cx, cy, hx, hy, r) = (self.cx as f64, self.cy as f64, self.hx as f64, self.hy as f64, self.r as f64);
        if !(hx > 0.0 && hy > 0.0) {
            return None;
        }
        let dy = (py - cy).abs();
        if dy.is_nan() || dy > hy {
            return None;
        }
        let xh = if dy <= hy - r || r <= 0.0 {
            hx
        } else {
            let u = dy - (hy - r);
            let rem = r * r - u * u;
            if rem.is_nan() || rem < 0.0 {
                return None;
            }
            (hx - r) + rem.sqrt()
        };
        Some((cx - xh, cx + xh))
    }
    #[inline(always)]
    fn inner_pixels(&self, py: f64) -> Option<(i64, i64)> {
        let (l, u) = self.axes(py)?;
        inner_pixels(l, u)
    }
}

#[derive(Clone, Copy)]
struct RowEllipse {
    cx: f32,
    cy: f32,
    a: f32,
    b: f32,
    q: f32,
}

impl RowEllipse {
    #[inline(always)]
    fn axes(&self, py: f64) -> Option<(f64, f64)> {
        let (cx, cy, a, b, q) = (self.cx as f64, self.cy as f64, self.a as f64, self.b as f64, self.q as f64);
        if !(a > 0.0 && b > 0.0 && q > 0.0) {
            return None;
        }
        let dy = (py - cy) / b;
        let rem = q * q - dy * dy;
        if rem.is_nan() || rem <= 0.0 {
            return None;
        }
        let xh = a * rem.sqrt();
        Some((cx - xh, cx + xh))
    }
}

#[derive(Clone, Copy)]
enum RowCull {
    Round(RowRound),
    Ellipse(RowEllipse),
}

impl RowCull {
    #[inline(always)]
    fn axes(&self, py: f64) -> Option<(f64, f64)> {
        match self {
            RowCull::Round(r) => r.axes(py),
            RowCull::Ellipse(e) => e.axes(py),
        }
    }
    #[inline(always)]
    fn outer_pixels(&self, py: f64) -> Option<(i64, i64)> {
        let (l, u) = self.axes(py)?;
        Some(outer_pixels(l, u))
    }
    #[inline(always)]
    fn inner_pixels(&self, py: f64) -> Option<(i64, i64)> {
        let (l, u) = self.axes(py)?;
        inner_pixels(l, u)
    }
}

fn round_grow(sdf: &Sdf, grow: f32) -> Option<RowCull> {
    let (hx, hy) = (sdf.hx + grow, sdf.hy + grow);
    if !(hx > 0.0 && hy > 0.0 && hx.is_finite() && hy.is_finite() && sdf.cx.is_finite() && sdf.cy.is_finite()) {
        return None;
    }
    let rr = sdf.r.min(sdf.hx).min(sdf.hy).max(0.0);
    let r = (rr + grow).max(0.0).min(hx).min(hy);
    Some(RowCull::Round(RowRound { cx: sdf.cx, cy: sdf.cy, hx, hy, r }))
}

fn round_shrink(sdf: &Sdf, shrink: f32) -> Option<RowCull> {
    let (hx, hy) = (sdf.hx - shrink, sdf.hy - shrink);
    if !(hx > 0.0 && hy > 0.0) {
        return None;
    }
    let rr = sdf.r.min(sdf.hx).min(sdf.hy).max(0.0);
    let r = (rr - shrink).max(0.0).min(hx).min(hy);
    Some(RowCull::Round(RowRound { cx: sdf.cx, cy: sdf.cy, hx, hy, r }))
}

fn ellipse_cull(sdf: &Sdf, q: f32) -> Option<RowCull> {
    if !(q > 0.0 && q.is_finite()) || !(sdf.cx.is_finite() && sdf.cy.is_finite()) {
        return None;
    }
    let a = sdf.hx.max(1e-3);
    let b = sdf.hy.max(1e-3);
    Some(RowCull::Ellipse(RowEllipse { cx: sdf.cx, cy: sdf.cy, a, b, q }))
}

fn stroke_culls(sdf: &Sdf, hw: f32) -> (Option<RowCull>, Option<RowCull>) {
    if sdf.ellipse {
        let a = sdf.hx.max(1e-3);
        let b = sdf.hy.max(1e-3);
        let minab = a.min(b);
        let outer = ellipse_cull(sdf, 1.0 + (hw + 0.5 + 0.05) / minab);
        let qh = 1.0 - (hw + 0.5 + 0.01) / minab;
        let hole = if qh > 0.0 { ellipse_cull(sdf, qh) } else { None };
        (outer, hole)
    } else {
        (round_grow(sdf, hw + 0.5 + 0.05), round_shrink(sdf, hw + 0.5 + 0.01))
    }
}

/// Device-pixel distance beyond which a shadow's darkening rounds to no change.
fn shadow_cutoff(alpha: f32, k: f32) -> Option<f32> {
    if alpha.is_nan() || alpha <= DARKEN_MIN || !k.is_finite() || k <= 0.0 {
        return None;
    }
    let mut z = 0.0f32;
    while z < 24.0 {
        z += 0.05;
        if 0.5 * erfc(z) * alpha <= DARKEN_MIN {
            return Some((z + 0.05) / k);
        }
    }
    Some(24.0 / k)
}

fn mode_tag(mode: Option<Blend>) -> u8 {
    match mode {
        Some(Blend::Add) => 1,
        Some(Blend::Screen) => 2,
        _ => 0,
    }
}

fn fill_transparent(paint: &PaintKind) -> bool {
    match paint {
        PaintKind::Fill(Fill::Solid(c)) => c.a() == 0,
        PaintKind::Fill(Fill::Grad { top, bottom, .. }) => top.a() == 0 && bottom.a() == 0,
        PaintKind::Shader(Shader::Solid(c)) => c.a() == 0,
        PaintKind::Shader(Shader::Linear { stops, .. } | Shader::Radial { stops, .. } | Shader::Conic { stops, .. }) => stops.transparent,
    }
}

// ---- clip states -------------------------------------------------------------------------------

#[derive(Clone)]
struct ClipState {
    clips: Vec<Clip>,
    /// Integer pixel bounds where any clip coverage can be positive (`None`: unbounded/unknown).
    outer: Option<RectI>,
    /// Integer pixel bounds where every clip's coverage is exactly 1.0 (conservative box).
    inner: Option<RectI>,
    /// Per-clip inset shapes (coverage exactly 1.0); `None` when a clip has no safe interior.
    inner_shapes: Option<Vec<RowRound>>,
}

fn pixel_rect_centered(lx: f32, ux: f32, ly: f32, uy: f32) -> RectI {
    let x0 = (lx - 0.5).ceil() as i64;
    let x1 = (ux - 0.5).floor() as i64 + 1;
    let y0 = (ly - 0.5).ceil() as i64;
    let y1 = (uy - 0.5).floor() as i64 + 1;
    RectI::new(x0, x1, y0, y1)
}

fn clip_bounds(c: &Clip) -> Option<(RectI, Option<RectI>, Option<RowRound>)> {
    let Clip { cx, cy, hx, hy, r } = *c;
    if !(cx.is_finite() && cy.is_finite() && hx.is_finite() && hy.is_finite() && r.is_finite()) {
        return None;
    }
    if hx < 0.0 || hy < 0.0 || cx.abs() > 1e8 || cy.abs() > 1e8 || hx > 1e8 || hy > 1e8 {
        return None;
    }
    // Coverage is zero once |px - cx| >= hx + 0.5 or |py - cy| >= hy + 0.5; stay generous.
    let x0 = (cx - hx - 2.0).floor() as i64;
    let x1 = (cx + hx + 2.0).ceil() as i64;
    let y0 = (cy - hy - 2.0).floor() as i64;
    let y1 = (cy + hy + 2.0).ceil() as i64;
    let rr = r.min(hx).min(hy).max(0.0);
    let ix = (hx - rr).min(hx - 0.5) - 0.01;
    let iy = (hy - rr).min(hy - 0.5) - 0.01;
    let inner = if ix > 0.0 && iy > 0.0 {
        let r = pixel_rect_centered(cx - ix, cx + ix, cy - iy, cy + iy);
        (!r.is_empty()).then_some(r)
    } else {
        None
    };
    // Full clip coverage (sd_round <= -0.5) is the rounded rect eroded by 0.5 (+ epsilon).
    let d = 0.5 + 0.01;
    let (ihx, ihy) = (hx - d, hy - d);
    let shape = if ihx > 0.0 && ihy > 0.0 {
        Some(RowRound { cx, cy, hx: ihx, hy: ihy, r: (rr - d).max(0.0).min(ihx).min(ihy) })
    } else {
        None
    };
    Some((RectI::new(x0, x1, y0, y1), inner, shape))
}

fn clip_state_from(clips: Vec<Clip>) -> ClipState {
    if clips.is_empty() {
        return ClipState { clips, outer: None, inner: None, inner_shapes: Some(Vec::new()) };
    }
    let mut outer: Option<RectI> = None;
    let mut inner: Option<RectI> = None;
    let mut inner_ok = true;
    let mut shapes = Vec::with_capacity(clips.len());
    let mut shapes_ok = true;
    let mut complex = false;
    for c in &clips {
        let Some((o, i, sh)) = clip_bounds(c) else {
            complex = true;
            break;
        };
        outer = Some(match outer {
            None => o,
            Some(prev) => prev.intersect(o),
        });
        match i {
            Some(r) => {
                inner = Some(match inner {
                    None => r,
                    Some(prev) => prev.intersect(r),
                });
            }
            None => inner_ok = false,
        }
        match sh {
            Some(s) => shapes.push(s),
            None => shapes_ok = false,
        }
    }
    if complex {
        return ClipState { clips, outer: None, inner: None, inner_shapes: None };
    }
    let inner = if inner_ok { inner.filter(|r| !r.is_empty()) } else { None };
    let inner_shapes = if shapes_ok { Some(shapes) } else { None };
    ClipState { clips, outer, inner, inner_shapes }
}

#[inline(always)]
fn clip_row<const CLIPPED: bool>(cs: &ClipState, py: f32) -> (i64, i64) {
    if !CLIPPED {
        return (i64::MIN, i64::MAX);
    }
    let Some(shapes) = &cs.inner_shapes else {
        return (0, 0);
    };
    let py = py as f64;
    let mut lo = i64::MIN;
    let mut hi = i64::MAX;
    for s in shapes {
        let Some((a, b)) = s.inner_pixels(py) else {
            return (0, 0);
        };
        lo = lo.max(a);
        hi = hi.min(b);
        if lo >= hi {
            return (0, 0);
        }
    }
    (lo, hi)
}

#[inline(always)]
fn clip_pixel<const CLIPPED: bool>(cs: &ClipState, x: i64, cix0: i64, cix1: i64, px: f32, py: f32) -> f32 {
    if !CLIPPED {
        return 1.0;
    }
    if x >= cix0 && x < cix1 {
        return 1.0;
    }
    clip_coverage(&cs.clips, px, py)
}

// ---- prepared scene commands -------------------------------------------------------------------

#[derive(Clone, Copy)]
struct FillOp {
    paint: PaintKind,
    /// 0: source-over blend (legacy and Over); 1: Add; 2: Screen.
    mode: u8,
    sdf: Sdf,
    feather: f32,
    outer: Option<RowCull>,
    full: Option<RowCull>,
}

struct StrokeSdfOp {
    sdf: Sdf,
    hw: f32,
    color: Color,
    outer: Option<RowCull>,
    hole: Option<RowCull>,
}

struct LineOp {
    a: Point,
    b: Point,
    hw: f32,
    color: Color,
}

struct StrokePolyOp {
    pts: Vec<Point>,
    closed: bool,
    hw: f32,
    color: Color,
}

struct FillPolyOp {
    pts: Vec<Point>,
    fill: Fill,
}

struct ShadowOp {
    sdf: Sdf,
    k: f32,
    color: Color,
    outer: Option<RowCull>,
}

struct InnerShadowOp {
    sh: Sdf,
    moved: Sdf,
    k: f32,
    color: Color,
    outer: Option<RowCull>,
    full: Option<RowCull>,
}

struct ImageOp {
    img: Arc<Image>,
    opacity: f32,
    kind: ImageKind,
}

enum ImageKind {
    Whole { ox: i64, oy: i64, iw: usize },
    Scaled { x: f32, y: f32, cx: f32, cy: f32, hx: f32, hy: f32, su: f32, sv: f32 },
}

struct GlyphPos {
    glyph: Arc<text::Glyph>,
    ox: i64,
    oy: i64,
}

struct TextOp {
    glyphs: Vec<GlyphPos>,
    color: Color,
    col_luma: u32,
}

struct Op {
    clip: u32,
    bbox: RectI,
    kind: OpKind,
}

enum OpKind {
    Fill(FillOp),
    StrokeSdf(StrokeSdfOp),
    Line(LineOp),
    FillPoly(FillPolyOp),
    StrokePoly(StrokePolyOp),
    Text(TextOp),
    Shadow(ShadowOp),
    InnerShadow(InnerShadowOp),
    Image(ImageOp),
}

struct ScenePrep {
    ops: Vec<Op>,
    clips: Vec<ClipState>,
}

type GlyphKey = (u16, char, u32);
type GlyphMap = HashMap<GlyphKey, Arc<text::Glyph>>;

fn glyph_for(cache: &mut GlyphMap, font: FontId, c: char, px: f32) -> Arc<text::Glyph> {
    let key = (font.0, c, (px * 16.0).round() as u32);
    if let Some(g) = cache.get(&key) {
        return g.clone();
    }
    let (m, coverage) = text::face_of(font).rasterize(c, px);
    let g = Arc::new(text::Glyph { width: m.width, height: m.height, left: m.xmin, top: m.ymin + m.height as i32, coverage });
    cache.insert(key, g.clone());
    g
}

/// Pen positions for `Cmd::Text`, identical to `goodlookindri_shell::text`'s layout.
fn pen_positions(font: FontId, text: &str, px: f32) -> (Vec<(char, f32)>, f32) {
    let face = text::face_of(font);
    let mut pen = 0.0;
    let mut prev: Option<char> = None;
    let mut out = Vec::with_capacity(text.chars().count());
    for c in text.chars() {
        if let Some(p) = prev {
            pen += face.horizontal_kern(p, c, px).unwrap_or(0.0);
        }
        out.push((c, pen));
        pen += face.metrics(c, px).advance_width;
        prev = Some(c);
    }
    (out, pen)
}

struct Builder<'a> {
    ops: Vec<Op>,
    clips: Vec<ClipState>,
    stack: Vec<usize>,
    cur_clips: Vec<Clip>,
    font: FontId,
    scale: f32,
    width: usize,
    height: usize,
    glyphs: &'a mut GlyphMap,
}

impl Builder<'_> {
    fn clip_idx(&self) -> u32 {
        *self.stack.last().unwrap() as u32
    }

    fn clip_state(&self) -> &ClipState {
        &self.clips[self.clip_idx() as usize]
    }

    fn finish(&self, bb: [f32; 4]) -> Option<(u32, RectI)> {
        let x0 = (bb[0].floor() as i64).saturating_sub(1).max(0);
        let y0 = (bb[1].floor() as i64).saturating_sub(1).max(0);
        let x1 = (bb[2].ceil() as i64).saturating_add(1).max(0).min(self.width as i64);
        let y1 = (bb[3].ceil() as i64).saturating_add(1).max(0).min(self.height as i64);
        let mut r = RectI::new(x0, x1, y0, y1);
        if r.is_empty() {
            return None;
        }
        let idx = self.clip_idx();
        let cs = self.clip_state();
        if let Some(outer) = cs.outer {
            r = r.intersect(outer);
            if r.is_empty() {
                return None;
            }
        }
        Some((idx, r))
    }

    fn finish_pixels(&self, r: RectI) -> Option<(u32, RectI)> {
        if r.is_empty() {
            return None;
        }
        let idx = self.clip_idx();
        let cs = self.clip_state();
        let r = match cs.outer {
            Some(outer) => r.intersect(outer),
            None => r,
        };
        let view = RectI::new(0, self.width as i64, 0, self.height as i64);
        let r = r.intersect(view);
        (!r.is_empty()).then_some((idx, r))
    }

    fn emit(&mut self, kind: OpKind, clip: u32, bbox: RectI) {
        self.ops.push(Op { clip, bbox, kind });
    }

    fn push_fill(&mut self, paint: PaintKind, mode: Option<Blend>, sdf: Sdf, feather: f32, bb: [f32; 4]) {
        if fill_transparent(&paint) {
            return;
        }
        let Some((clip, bbox)) = self.finish(bb) else { return };
        let t_out = if feather > 1.0 { 0.0 } else { 0.5 };
        let t_in = if feather > 1.0 { feather } else { 0.5 };
        let (outer, full) = if sdf.ellipse {
            let a = sdf.hx.max(1e-3);
            let b = sdf.hy.max(1e-3);
            let minab = a.min(b);
            let outer = ellipse_cull(&sdf, 1.0 + (t_out + 0.05) / minab);
            let qi = 1.0 - (t_in + 0.01) / minab;
            let full = if qi > 0.0 { ellipse_cull(&sdf, qi) } else { None };
            (outer, full)
        } else {
            (round_grow(&sdf, t_out + 0.05), round_shrink(&sdf, t_in + 0.01))
        };
        let op = FillOp { paint, mode: mode_tag(mode), sdf, feather, outer, full };
        self.emit(OpKind::Fill(op), clip, bbox);
    }

    fn push_clip(&mut self, rect: Rect, radius: f32) {
        let s = self.scale;
        let c = Clip {
            cx: (rect.x + rect.w * 0.5) * s,
            cy: (rect.y + rect.h * 0.5) * s,
            hx: rect.w * 0.5 * s,
            hy: rect.h * 0.5 * s,
            r: radius * s,
        };
        self.cur_clips.push(c);
        let st = clip_state_from(self.cur_clips.clone());
        self.clips.push(st);
        let idx = self.clips.len() - 1;
        self.stack.push(idx);
    }

    fn pop_clip(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
            self.cur_clips.pop();
        }
    }

    fn push(&mut self, cmd: &Cmd) {
        let s = self.scale;
        match cmd {
            Cmd::FillEllipse { rect, top, bottom, diagonal } => {
                let (x, y, w, h) = (rect.x * s, rect.y * s, rect.w * s, rect.h * s);
                let fill = Fill::grad(*top, *bottom, !*diagonal, x, y, w, h);
                let sdf = Sdf { ellipse: true, cx: x + w * 0.5, cy: y + h * 0.5, hx: w * 0.5, hy: h * 0.5, r: 0.0 };
                self.push_fill(PaintKind::Fill(fill), None, sdf, 0.0, [x, y, x + w, y + h]);
            }
            Cmd::StrokeEllipse { rect, color, width } => {
                let (x, y, w, h) = (rect.x * s, rect.y * s, rect.w * s, rect.h * s);
                let hw = (width * s).max(1.0) * 0.5;
                let sdf = Sdf { ellipse: true, cx: x + w * 0.5, cy: y + h * 0.5, hx: w * 0.5, hy: h * 0.5, r: 0.0 };
                if let Some((clip, bbox)) = self.finish([x - hw, y - hw, x + w + hw, y + h + hw]) {
                    let (outer, hole) = stroke_culls(&sdf, hw);
                    self.emit(OpKind::StrokeSdf(StrokeSdfOp { sdf, hw, color: *color, outer, hole }), clip, bbox);
                }
            }
            Cmd::FillRoundRect { rect, radius, top, bottom, vertical } => {
                let (x, y, w, h) = (rect.x * s, rect.y * s, rect.w * s, rect.h * s);
                let fill = Fill::grad(*top, *bottom, *vertical, x, y, w, h);
                let sdf = Sdf { ellipse: false, cx: x + w * 0.5, cy: y + h * 0.5, hx: w * 0.5, hy: h * 0.5, r: radius * s };
                self.push_fill(PaintKind::Fill(fill), None, sdf, 0.0, [x, y, x + w, y + h]);
            }
            Cmd::FillRect { rect, top, bottom, vertical } => {
                let (x, y, w, h) = (rect.x * s, rect.y * s, rect.w * s, rect.h * s);
                let fill = Fill::grad(*top, *bottom, *vertical, x, y, w, h);
                let sdf = Sdf { ellipse: false, cx: x + w * 0.5, cy: y + h * 0.5, hx: w * 0.5, hy: h * 0.5, r: 0.0 };
                self.push_fill(PaintKind::Fill(fill), None, sdf, 0.0, [x, y, x + w, y + h]);
            }
            Cmd::StrokeRoundRect { rect, radius, color, width } => {
                let (x, y, w, h) = (rect.x * s, rect.y * s, rect.w * s, rect.h * s);
                let hw = (width * s).max(1.0) * 0.5;
                let sdf = Sdf { ellipse: false, cx: x + w * 0.5, cy: y + h * 0.5, hx: w * 0.5, hy: h * 0.5, r: radius * s };
                if let Some((clip, bbox)) = self.finish([x - hw, y - hw, x + w + hw, y + h + hw]) {
                    let (outer, hole) = stroke_culls(&sdf, hw);
                    self.emit(OpKind::StrokeSdf(StrokeSdfOp { sdf, hw, color: *color, outer, hole }), clip, bbox);
                }
            }
            Cmd::Line { a, b, color, width } => {
                let (a, b) = (a.mul(s), b.mul(s));
                let hw = (width * s).max(1.0) * 0.5;
                let bb = bounds(&[a, b]);
                if let Some((clip, bbox)) = self.finish([bb[0] - hw, bb[1] - hw, bb[2] + hw, bb[3] + hw]) {
                    self.emit(OpKind::Line(LineOp { a, b, hw, color: *color }), clip, bbox);
                }
            }
            Cmd::FillPoly { pts, top, bottom, diagonal } => {
                if pts.len() < 3 {
                    return;
                }
                let pts: Vec<Point> = pts.iter().map(|p| p.mul(s)).collect();
                let bb = bounds(&pts);
                let fill = Fill::grad(*top, *bottom, !*diagonal, bb[0], bb[1], bb[2] - bb[0], bb[3] - bb[1]);
                if let Some((clip, bbox)) = self.finish(bb) {
                    self.emit(OpKind::FillPoly(FillPolyOp { pts, fill }), clip, bbox);
                }
            }
            Cmd::StrokePoly { pts, color, width, closed } => {
                if pts.len() < 2 {
                    return;
                }
                let pts: Vec<Point> = pts.iter().map(|p| p.mul(s)).collect();
                let hw = (width * s).max(1.0) * 0.5;
                let bb = bounds(&pts);
                if let Some((clip, bbox)) = self.finish([bb[0] - hw, bb[1] - hw, bb[2] + hw, bb[3] + hw]) {
                    self.emit(OpKind::StrokePoly(StrokePolyOp { pts, closed: *closed, hw, color: *color }), clip, bbox);
                }
            }
            Cmd::StrokeArc { center, radius, from, to, color, width } => {
                let (c, r) = (center.mul(s), radius * s);
                let steps = (((to - from).abs() * r / 2.0).ceil() as usize).clamp(4, 512);
                let pts: Vec<Point> = (0..=steps)
                    .map(|i| {
                        let a = from + (to - from) * i as f32 / steps as f32;
                        Point::new(c.x + r * a.cos(), c.y + r * a.sin())
                    })
                    .collect();
                let hw = (width * s).max(1.0) * 0.5;
                let bb = bounds(&pts);
                if let Some((clip, bbox)) = self.finish([bb[0] - hw, bb[1] - hw, bb[2] + hw, bb[3] + hw]) {
                    self.emit(OpKind::StrokePoly(StrokePolyOp { pts, closed: false, hw, color: *color }), clip, bbox);
                }
            }
            Cmd::Text { at, text: body, color, size, center } => {
                let px = text::quantise(size * s);
                let (pens, total) = pen_positions(self.font, body, px);
                let x0 = if *center { at.x * s - total * 0.5 } else { at.x * s };
                let baseline = at.y * s + px * text::MIDDLE;
                let mut glyphs = Vec::with_capacity(pens.len());
                let mut bx0 = i64::MAX;
                let mut by0 = i64::MAX;
                let mut bx1 = i64::MIN;
                let mut by1 = i64::MIN;
                for (ch, pen) in pens {
                    let g = glyph_for(self.glyphs, self.font, ch, px);
                    let ox = (x0 + pen).round() as i64 + g.left as i64;
                    let oy = (baseline - g.top as f32).round() as i64;
                    if g.width > 0 && g.height > 0 {
                        bx0 = bx0.min(ox);
                        by0 = by0.min(oy);
                        bx1 = bx1.max(ox + g.width as i64);
                        by1 = by1.max(oy + g.height as i64);
                        glyphs.push(GlyphPos { glyph: g, ox, oy });
                    }
                }
                if glyphs.is_empty() {
                    return;
                }
                let view = RectI::new(0, self.width as i64, 0, self.height as i64);
                let mut r = RectI::new(bx0, bx1, by0, by1).intersect(view);
                if let Some(outer) = self.clip_state().outer {
                    r = r.intersect(outer);
                }
                if r.is_empty() {
                    return;
                }
                let idx = self.clip_idx();
                let col_luma = luma(color.r(), color.g(), color.b());
                self.emit(OpKind::Text(TextOp { glyphs, color: *color, col_luma }), idx, r);
            }
            Cmd::ClipRound { rect, radius } => self.push_clip(*rect, *radius),
            Cmd::PopClip => self.pop_clip(),
            Cmd::Font(f) => self.font = *f,
            Cmd::Fill { shape, paint, feather, blend } => {
                let sh = Sdf::new(*shape, s);
                let shader = Shader::new(paint, &sh, s);
                let (f, mode) = (feather * s, *blend);
                self.push_fill(PaintKind::Shader(shader), Some(mode), sh, f, sh.bb(0.0));
            }
            Cmd::Shadow { shape, sigma, color } => {
                let sh = Sdf::new(*shape, s);
                let sg = (sigma * s).max(0.3);
                let k = std::f32::consts::FRAC_1_SQRT_2 / sg;
                let Some(d_cut) = shadow_cutoff(color.alpha_f(), k) else { return };
                if let Some((clip, bbox)) = self.finish(sh.bb(sg * 3.5)) {
                    let outer = if sh.ellipse {
                        let a = sh.hx.max(1e-3);
                        let b = sh.hy.max(1e-3);
                        ellipse_cull(&sh, 1.0 + (d_cut + 0.05) / a.min(b))
                    } else {
                        round_grow(&sh, d_cut + 0.05)
                    };
                    self.emit(OpKind::Shadow(ShadowOp { sdf: sh, k, color: *color, outer }), clip, bbox);
                }
            }
            Cmd::InnerShadow { shape, offset, sigma, color } => {
                if color.alpha_f() <= DARKEN_MIN {
                    return;
                }
                let sh = Sdf::new(*shape, s);
                let moved = Sdf::new(shape.translated(*offset), s);
                let k = std::f32::consts::FRAC_1_SQRT_2 / (sigma * s).max(0.3);
                if let Some((clip, bbox)) = self.finish(sh.bb(0.0)) {
                    let (outer, full) = if sh.ellipse {
                        let a = sh.hx.max(1e-3);
                        let b = sh.hy.max(1e-3);
                        let minab = a.min(b);
                        let outer = ellipse_cull(&sh, 1.0 + 0.55 / minab);
                        let qi = 1.0 - 0.51 / minab;
                        let full = if qi > 0.0 { ellipse_cull(&sh, qi) } else { None };
                        (outer, full)
                    } else {
                        (round_grow(&sh, 0.55), round_shrink(&sh, 0.51))
                    };
                    self.emit(OpKind::InnerShadow(InnerShadowOp { sh, moved, k, color: *color, outer, full }), clip, bbox);
                }
            }
            Cmd::Image { img, dest, opacity } => self.push_image(img, *dest, *opacity),
            _ => {}
        }
    }

    fn push_image(&mut self, img: &Arc<Image>, dest: Rect, opacity: f32) {
        let s = self.scale;
        let op = opacity.clamp(0.0, 1.0);
        let (x, y, w, h) = (dest.x * s, dest.y * s, dest.w * s, dest.h * s);
        let (iw, ih) = (img.w as usize, img.h as usize);
        if op.is_nan() || op <= 0.0 || iw == 0 || ih == 0 || w.is_nan() || h.is_nan() || w <= 0.0 || h <= 0.0 {
            return;
        }
        let whole = |v: f32| (v - v.round()).abs() < 1e-3;
        if whole(x) && whole(y) && (w - iw as f32).abs() < 1e-3 && (h - ih as f32).abs() < 1e-3 {
            let (ox, oy) = (x.round() as i64, y.round() as i64);
            let rect = RectI::new(ox, ox + iw as i64, oy, oy + ih as i64);
            let Some((clip, bbox)) = self.finish_pixels(rect) else { return };
            self.emit(OpKind::Image(ImageOp { img: img.clone(), opacity: op, kind: ImageKind::Whole { ox, oy, iw } }), clip, bbox);
            return;
        }
        let (su, sv) = (iw as f32 / w, ih as f32 / h);
        let (cx, cy, hx, hy) = (x + w * 0.5, y + h * 0.5, w * 0.5, h * 0.5);
        let Some((clip, bbox)) = self.finish([x, y, x + w, y + h]) else { return };
        self.emit(OpKind::Image(ImageOp { img: img.clone(), opacity: op, kind: ImageKind::Scaled { x, y, cx, cy, hx, hy, su, sv } }), clip, bbox);
    }

    fn finish_scene(self) -> ScenePrep {
        ScenePrep { ops: self.ops, clips: self.clips }
    }
}

fn prepare(scene: &Scene, scale: f32, width: usize, height: usize, glyphs: &mut GlyphMap) -> ScenePrep {
    let root = clip_state_from(Vec::new());
    let mut b = Builder {
        ops: Vec::with_capacity(scene.cmds.len()),
        clips: vec![root],
        stack: vec![0],
        cur_clips: Vec::new(),
        font: FontId::DEFAULT,
        scale,
        width,
        height,
        glyphs,
    };
    for cmd in &scene.cmds {
        b.push(cmd);
    }
    b.finish_scene()
}

// ---- drawing prepared commands -----------------------------------------------------------------

#[inline(always)]
fn apply_fill<const MODE: u8>(dst: &mut u32, col: Option<Color>, cov: f32) {
    let Some(col) = col else { return };
    if col.a() == 0 {
        return;
    }
    if MODE == 0 {
        if cov == 1.0 && col.a() == 255 {
            *dst = col.0 & 0x00ff_ffff;
            return;
        }
        blend(dst, col, cov);
    } else if MODE == 1 {
        compose(dst, col, cov, Blend::Add);
    } else {
        compose(dst, col, cov, Blend::Screen);
    }
}

fn fill_pixels<const CLIPPED: bool, const MODE: u8, F: Fn(f32, f32) -> Option<Color>>(
    op: &FillOp,
    cs: &ClipState,
    pixels: &mut [u32],
    width: usize,
    band_y0: i64,
    eb: RectI,
    paint: F,
) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let pyf = py as f64;
        let (ox0, ox1) = match &op.outer {
            Some(outer) => {
                let Some((l, h)) = outer.outer_pixels(pyf) else { continue };
                let a = eb.x0.max(l);
                let b = eb.x1.min(h);
                if a >= b {
                    continue;
                }
                (a, b)
            }
            None => (eb.x0, eb.x1),
        };
        let (fx0, fx1) = match &op.full {
            Some(full) => full.inner_pixels(pyf).unwrap_or((0, 0)),
            None => (0, 0),
        };
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        let (fa, fb) = if CLIPPED {
            (fx0.max(cix0).max(ox0), fx1.min(cix1).min(ox1))
        } else {
            (fx0.max(ox0), fx1.min(ox1))
        };
        if fa < fb {
            let spans = [(ox0, fa), (fb, ox1)];
            for (plo, phi) in spans {
                for x in plo..phi {
                    let px = x as f32 + 0.5;
                    let cc = if CLIPPED {
                        if x >= cix0 && x < cix1 {
                            1.0
                        } else {
                            let c = clip_coverage(&cs.clips, px, py);
                            if c.is_nan() || c <= 0.0 {
                                continue;
                            }
                            c
                        }
                    } else {
                        1.0
                    };
                    let cov = if x >= fx0 && x < fx1 {
                        if CLIPPED { cc } else { 1.0 }
                    } else {
                        let d = op.sdf.dist(px, py);
                        let c0 = if op.feather > 1.0 { smooth(-d / op.feather) } else { (0.5 - d).clamp(0.0, 1.0) };
                        if c0.is_nan() || c0 <= 0.0 {
                            continue;
                        }
                        if CLIPPED {
                            let c = c0 * cc;
                            if c.is_nan() || c <= 0.0 {
                                continue;
                            }
                            c
                        } else {
                            c0
                        }
                    };
                    apply_fill::<MODE>(&mut row[x as usize], paint(px, py), cov);
                }
            }
            for x in fa..fb {
                let px = x as f32 + 0.5;
                apply_fill::<MODE>(&mut row[x as usize], paint(px, py), 1.0);
            }
        } else {
            for x in ox0..ox1 {
                let px = x as f32 + 0.5;
                let cc = if CLIPPED {
                    if x >= cix0 && x < cix1 {
                        1.0
                    } else {
                        let c = clip_coverage(&cs.clips, px, py);
                        if c.is_nan() || c <= 0.0 {
                            continue;
                        }
                        c
                    }
                } else {
                    1.0
                };
                let cov = if x >= fx0 && x < fx1 {
                    if CLIPPED { cc } else { 1.0 }
                } else {
                    let d = op.sdf.dist(px, py);
                    let c0 = if op.feather > 1.0 { smooth(-d / op.feather) } else { (0.5 - d).clamp(0.0, 1.0) };
                    if c0.is_nan() || c0 <= 0.0 {
                        continue;
                    }
                    if CLIPPED {
                        let c = c0 * cc;
                        if c.is_nan() || c <= 0.0 {
                            continue;
                        }
                        c
                    } else {
                        c0
                    }
                };
                apply_fill::<MODE>(&mut row[x as usize], paint(px, py), cov);
            }
        }
    }
}

fn draw_fill_mode<const CLIPPED: bool, const MODE: u8>(op: &FillOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    match &op.paint {
        PaintKind::Fill(Fill::Solid(c)) => {
            let c = *c;
            fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |_, _| Some(c));
        }
        PaintKind::Fill(Fill::Grad { top, bottom, vertical, bx, by, inv_v, inv_d }) => {
            let (top, bottom, vertical, bx, by, inv_v, inv_d) = (*top, *bottom, *vertical, *bx, *by, *inv_v, *inv_d);
            fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |x, y| {
                let t = if vertical { (y - by) * inv_v } else { ((x - bx) + (y - by)) * inv_d };
                Some(mix_color(top, bottom, t))
            });
        }
        PaintKind::Shader(Shader::Solid(c)) => {
            let c = *c;
            fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |_, _| Some(c));
        }
        PaintKind::Shader(Shader::Linear { stops, ox, oy, dx, dy }) => {
            let (stops, ox, oy, dx, dy) = (*stops, *ox, *oy, *dx, *dy);
            fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |px, py| {
                let t = (px - ox) * dx + (py - oy) * dy;
                if stops.hidden(t) {
                    return None;
                }
                Some(stops.eval(t))
            });
        }
        PaintKind::Shader(Shader::Radial { stops, fx, fy, irx, iry, ex, ey, a }) => {
            let (stops, fx, fy, irx, iry, ex, ey, a) = (*stops, *fx, *fy, *irx, *iry, *ex, *ey, *a);
            if ex == 0.0 && ey == 0.0 && (stops.t_max.is_some() || stops.t_min.is_some()) {
                let (t_max, t_min) = (stops.t_max, stops.t_min);
                fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |px, py| {
                    let (qx, qy) = ((px - fx) * irx, (py - fy) * iry);
                    let r2 = (qx as f64) * (qx as f64) + (qy as f64) * (qy as f64);
                    if let Some(m) = t_max {
                        let mm = (m as f64) * (m as f64);
                        if m > 0.0 && r2 <= mm - mm.max(1.0) * 1e-4 {
                            return None;
                        }
                    }
                    if let Some(n) = t_min {
                        let nn = (n as f64) * (n as f64);
                        if n > 0.0 && r2 >= nn + nn.max(1.0) * 1e-4 {
                            return None;
                        }
                    }
                    let t = (qx * qx + qy * qy).sqrt();
                    if stops.hidden(t) {
                        return None;
                    }
                    Some(stops.eval(t))
                });
            } else {
                fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |px, py| {
                    let (qx, qy) = ((px - fx) * irx, (py - fy) * iry);
                    let de = qx * ex + qy * ey;
                    let t = (de - (de * de - a * (qx * qx + qy * qy)).max(0.0).sqrt()) / a;
                    if stops.hidden(t) {
                        return None;
                    }
                    Some(stops.eval(t))
                });
            }
        }
        PaintKind::Shader(Shader::Conic { stops, cx, cy, start }) => {
            let (stops, cx, cy, start) = (*stops, *cx, *cy, *start);
            fill_pixels::<CLIPPED, MODE, _>(op, cs, pixels, width, band_y0, eb, move |px, py| {
                let t = ((py - cy).atan2(px - cx) - start).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                if stops.hidden(t) {
                    return None;
                }
                Some(stops.eval(t))
            });
        }
    }
}

fn draw_fill<const CLIPPED: bool>(op: &FillOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    match op.mode {
        0 => draw_fill_mode::<CLIPPED, 0>(op, cs, pixels, width, band_y0, eb),
        1 => draw_fill_mode::<CLIPPED, 1>(op, cs, pixels, width, band_y0, eb),
        _ => draw_fill_mode::<CLIPPED, 2>(op, cs, pixels, width, band_y0, eb),
    }
}

fn draw_stroke_sdf<const CLIPPED: bool>(op: &StrokeSdfOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let pyf = py as f64;
        let (ox0, ox1) = match &op.outer {
            Some(outer) => {
                let Some((l, h)) = outer.outer_pixels(pyf) else { continue };
                let a = eb.x0.max(l);
                let b = eb.x1.min(h);
                if a >= b {
                    continue;
                }
                (a, b)
            }
            None => (eb.x0, eb.x1),
        };
        let intervals = match op.hole.as_ref().and_then(|h| h.inner_pixels(pyf)) {
            Some((hl, hr)) if hl < hr => [(ox0, hl.clamp(ox0, ox1)), (hr.clamp(ox0, ox1), ox1)],
            _ => [(ox0, ox1), (0, 0)],
        };
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for (a, b) in intervals {
            for x in a..b {
                let px = x as f32 + 0.5;
                let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
                if CLIPPED && (cc.is_nan() || cc <= 0.0) {
                    continue;
                }
                let dist = op.sdf.dist(px, py).abs() - op.hw;
                let cov = (0.5 - dist).clamp(0.0, 1.0) * cc;
                if cov <= 0.0 {
                    continue;
                }
                blend(&mut row[x as usize], op.color, cov);
            }
        }
    }
}

fn draw_line<const CLIPPED: bool>(op: &LineOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for x in eb.x0..eb.x1 {
            let px = x as f32 + 0.5;
            let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
            if CLIPPED && (cc.is_nan() || cc <= 0.0) {
                continue;
            }
            let dist = seg_dist(px, py, op.a, op.b) - op.hw;
            let cov = (0.5 - dist).clamp(0.0, 1.0) * cc;
            if cov <= 0.0 {
                continue;
            }
            blend(&mut row[x as usize], op.color, cov);
        }
    }
}

fn poly_row_span(pts: &[Point], py: f32) -> (f64, f64) {
    let lo = py as f64 - 0.51;
    let hi = py as f64 + 0.51;
    let mut minx = f64::INFINITY;
    let mut maxx = f64::NEG_INFINITY;
    let mut add = |x: f64| {
        if x < minx {
            minx = x;
        }
        if x > maxx {
            maxx = x;
        }
    };
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        if (ay < lo && by < lo) || (ay > hi && by > hi) {
            continue;
        }
        if (lo..=hi).contains(&ay) {
            add(ax);
        }
        if (lo..=hi).contains(&by) {
            add(bx);
        }
        let dy = by - ay;
        if dy != 0.0 {
            for line in [lo, hi] {
                let t = (line - ay) / dy;
                if t > 0.0 && t < 1.0 {
                    add(ax + (bx - ax) * t);
                }
            }
        }
    }
    (minx, maxx)
}

fn draw_fill_poly<const CLIPPED: bool>(op: &FillPolyOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let (minx, maxx) = poly_row_span(&op.pts, py);
        let (ox0, ox1) = if minx <= maxx {
            let xlo = (minx - 1.0).floor() as i64;
            let xhi = (maxx + 1.0).ceil() as i64 + 1;
            (eb.x0.max(xlo), eb.x1.min(xhi))
        } else {
            (eb.x0, eb.x1)
        };
        if ox0 >= ox1 {
            continue;
        }
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for x in ox0..ox1 {
            let px = x as f32 + 0.5;
            let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
            if CLIPPED && (cc.is_nan() || cc <= 0.0) {
                continue;
            }
            let dist = poly_signed(&op.pts, px, py);
            let cov = (0.5 - dist).clamp(0.0, 1.0) * cc;
            if cov <= 0.0 {
                continue;
            }
            blend(&mut row[x as usize], op.fill.at(px, py), cov);
        }
    }
}

fn draw_stroke_poly<const CLIPPED: bool>(op: &StrokePolyOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for x in eb.x0..eb.x1 {
            let px = x as f32 + 0.5;
            let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
            if CLIPPED && (cc.is_nan() || cc <= 0.0) {
                continue;
            }
            let dist = poly_dist(&op.pts, op.closed, px, py) - op.hw;
            let cov = (0.5 - dist).clamp(0.0, 1.0) * cc;
            if cov <= 0.0 {
                continue;
            }
            blend(&mut row[x as usize], op.color, cov);
        }
    }
}

fn draw_text<const CLIPPED: bool>(op: &TextOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for gp in &op.glyphs {
        let g = &gp.glyph;
        let gx0 = gp.ox.max(eb.x0);
        let gy0 = gp.oy.max(eb.y0);
        let gx1 = (gp.ox + g.width as i64).min(eb.x1);
        let gy1 = (gp.oy + g.height as i64).min(eb.y1);
        if gx0 >= gx1 || gy0 >= gy1 {
            continue;
        }
        for y in gy0..gy1 {
            let grow = (y - gp.oy) as usize;
            let cov_row = &g.coverage[grow * g.width..(grow + 1) * g.width];
            let row_start = ((y - band_y0) as usize) * width;
            let row = &mut pixels[row_start..row_start + width];
            let py = y as f32 + 0.5;
            let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
            for x in gx0..gx1 {
                let cov = cov_row[(x - gp.ox) as usize] as f32 / 255.0;
                if cov <= 0.0 {
                    continue;
                }
                let dst = &mut row[x as usize];
                let lift = op.col_luma > luma((*dst >> 16) as u8, (*dst >> 8) as u8, *dst as u8);
                let cov = if lift { cov.powf(1.0 / 1.45) } else { cov };
                let px = x as f32 + 0.5;
                let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
                if CLIPPED && (cc.is_nan() || cc <= 0.0) {
                    continue;
                }
                let cov = if CLIPPED { cov * cc } else { cov };
                blend(dst, op.color, cov);
            }
        }
    }
}

fn draw_shadow<const CLIPPED: bool>(op: &ShadowOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let pyf = py as f64;
        let (ox0, ox1) = match &op.outer {
            Some(outer) => {
                let Some((l, h)) = outer.outer_pixels(pyf) else { continue };
                let a = eb.x0.max(l);
                let b = eb.x1.min(h);
                if a >= b {
                    continue;
                }
                (a, b)
            }
            None => (eb.x0, eb.x1),
        };
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for x in ox0..ox1 {
            let px = x as f32 + 0.5;
            let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
            if cc.is_nan() || cc <= 0.0 {
                continue;
            }
            let cov = 0.5 * erfc(op.sdf.dist(px, py) * op.k) * cc;
            darken(&mut row[x as usize], op.color, cov);
        }
    }
}

fn draw_inner_shadow<const CLIPPED: bool>(op: &InnerShadowOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    for y in eb.y0..eb.y1 {
        let py = y as f32 + 0.5;
        let pyf = py as f64;
        let (ox0, ox1) = match &op.outer {
            Some(outer) => {
                let Some((l, h)) = outer.outer_pixels(pyf) else { continue };
                let a = eb.x0.max(l);
                let b = eb.x1.min(h);
                if a >= b {
                    continue;
                }
                (a, b)
            }
            None => (eb.x0, eb.x1),
        };
        let (fx0, fx1) = match &op.full {
            Some(full) => full.inner_pixels(pyf).unwrap_or((0, 0)),
            None => (0, 0),
        };
        let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
        let row_start = ((y - band_y0) as usize) * width;
        let row = &mut pixels[row_start..row_start + width];
        for x in ox0..ox1 {
            let px = x as f32 + 0.5;
            let cc = clip_pixel::<CLIPPED>(cs, x, cix0, cix1, px, py);
            if cc.is_nan() || cc <= 0.0 {
                continue;
            }
            let mask = if x >= fx0 && x < fx1 {
                if CLIPPED { cc } else { 1.0 }
            } else {
                let m = (0.5 - op.sh.dist(px, py)).clamp(0.0, 1.0) * cc;
                if m.is_nan() || m <= 0.0 {
                    continue;
                }
                m
            };
            darken(&mut row[x as usize], op.color, mask * 0.5 * erfc(-op.moved.dist(px, py) * op.k));
        }
    }
}

fn draw_image<const CLIPPED: bool>(op: &ImageOp, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    match &op.kind {
        ImageKind::Whole { ox, oy, iw, .. } => {
            let img = &op.img;
            for y in eb.y0..eb.y1 {
                let j = (y - *oy) as usize;
                let src = &img.px[j * *iw..(j + 1) * *iw];
                let row_start = ((y - band_y0) as usize) * width;
                let row = &mut pixels[row_start..row_start + width];
                let py = y as f32 + 0.5;
                let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
                for x in eb.x0..eb.x1 {
                    let px = x as f32 + 0.5;
                    let k = if CLIPPED {
                        let cc = clip_pixel::<true>(cs, x, cix0, cix1, px, py);
                        op.opacity * cc
                    } else {
                        op.opacity
                    };
                    if k.is_nan() || k <= 0.0 {
                        continue;
                    }
                    let texel = src[(x - *ox) as usize];
                    over_pre(&mut row[x as usize], unpack(texel), k);
                }
            }
        }
        ImageKind::Scaled { x, y, cx, cy, hx, hy, su, sv } => {
            let img = &op.img;
            for yi in eb.y0..eb.y1 {
                let py = yi as f32 + 0.5;
                let row_start = ((yi - band_y0) as usize) * width;
                let row = &mut pixels[row_start..row_start + width];
                let (cix0, cix1) = clip_row::<CLIPPED>(cs, py);
                for xi in eb.x0..eb.x1 {
                    let px = xi as f32 + 0.5;
                    let cc = clip_pixel::<CLIPPED>(cs, xi, cix0, cix1, px, py);
                    if cc.is_nan() || cc <= 0.0 {
                        continue;
                    }
                    let k = (0.5 - sd_round(px, py, *cx, *cy, *hx, *hy, 0.0)).clamp(0.0, 1.0) * cc * op.opacity;
                    if k > 0.0 {
                        over_pre(&mut row[xi as usize], bilinear(img, (px - *x) * *su - 0.5, (py - *y) * *sv - 0.5), k);
                    }
                }
            }
        }
    }
}

#[inline(always)]
fn replay_op<const CLIPPED: bool>(op: &Op, cs: &ClipState, pixels: &mut [u32], width: usize, band_y0: i64, eb: RectI) {
    match &op.kind {
        OpKind::Fill(k) => draw_fill::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::StrokeSdf(k) => draw_stroke_sdf::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::Line(k) => draw_line::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::FillPoly(k) => draw_fill_poly::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::StrokePoly(k) => draw_stroke_poly::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::Text(k) => draw_text::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::Shadow(k) => draw_shadow::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::InnerShadow(k) => draw_inner_shadow::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
        OpKind::Image(k) => draw_image::<CLIPPED>(k, cs, pixels, width, band_y0, eb),
    }
}

fn replay_band(pixels: &mut [u32], width: usize, band_y0: i64, prep: &ScenePrep, scissor: RectI) {
    let band_y1 = band_y0 + (pixels.len() / width) as i64;
    let band = RectI::new(scissor.x0, scissor.x1, band_y0, band_y1);
    for op in &prep.ops {
        let eb = op.bbox.intersect(band);
        if eb.is_empty() {
            continue;
        }
        let cs = &prep.clips[op.clip as usize];
        let fast = cs.clips.is_empty() || cs.inner.is_some_and(|inner| inner.contains_rect(eb));
        if fast {
            replay_op::<false>(op, cs, pixels, width, band_y0, eb);
        } else {
            replay_op::<true>(op, cs, pixels, width, band_y0, eb);
        }
    }
}

fn replay_region(pixels: &mut [u32], width: usize, prep: &ScenePrep, scissor: RectI, parallel: bool) {
    let y0 = scissor.y0 as usize;
    let y1 = scissor.y1 as usize;
    let rows = y1 - y0;
    if rows == 0 || scissor.x0 >= scissor.x1 {
        return;
    }
    let region = &mut pixels[y0 * width..y1 * width];
    let area = rows as u64 * (scissor.x1 - scissor.x0) as u64;
    let threads = if parallel && area >= PARALLEL_MIN_AREA {
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(rows)
    } else {
        1
    };
    if threads <= 1 {
        replay_band(region, width, y0 as i64, prep, scissor);
        return;
    }
    // Fine horizontal bands in one shared queue, so every band is drawn by whichever thread is free,
    // even when the OS refuses to start some of them; the calling thread works the queue too.
    let rows_per = rows.div_ceil(threads * 4).max(1);
    let chunks = rows.div_ceil(rows_per);
    let workers = threads.min(chunks);
    let queue = Mutex::new(region.chunks_mut(rows_per * width).enumerate().map(|(i, chunk)| (chunk, (y0 + i * rows_per) as i64)).collect::<Vec<_>>());
    let drain = || loop {
        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let Some((chunk, band_y)) = next else { break };
        replay_band(chunk, width, band_y, prep, scissor);
    };
    let drain = &drain;
    std::thread::scope(|s| {
        for _ in 1..workers {
            spawn_band(s, drain);
        }
        drain();
    });
}

/// Starts a band worker. A refused thread is harmless: its bands stay in the queue for the others.
fn spawn_band<'scope, 'env>(s: &'scope std::thread::Scope<'scope, 'env>, work: impl FnOnce() + Send + 'scope) {
    #[cfg(test)]
    if SPAWN_BUDGET.with(|left| left.replace(left.get().saturating_sub(1))) == 0 {
        return;
    }
    let _ = std::thread::Builder::new().spawn_scoped(s, work);
}

// ---- canvas ------------------------------------------------------------------------------------

/// A pixel rect in device pixels, `x0..x1` by `y0..y1`.
type PixelRect = (usize, usize, usize, usize);

/// The most pixels a frame may have: the same cap as `SceneCanvas`.
fn capped_scale(scale: f32, width: f32, height: f32) -> f32 {
    let scale = if scale.is_finite() { scale.clamp(0.25, 4.0) } else { 2.0 };
    scale.min((MAX_PIXELS / (width * height).max(1.0)).sqrt())
}

/// `damage` in device pixels: rounded outwards, cut to the frame, merged where they touch.
/// `None` when a full repaint is the better choice (the same policy as `SceneCanvas`).
fn pixel_rects(damage: &[DamageRect], scale: f32, width: usize, height: usize) -> Option<Vec<PixelRect>> {
    let mut out: Vec<PixelRect> = Vec::new();
    for d in damage {
        if !d.is_finite() {
            return None;
        }
        let x0 = (d.x * scale).floor().clamp(0.0, width as f32) as usize;
        let y0 = (d.y * scale).floor().clamp(0.0, height as f32) as usize;
        let x1 = ((d.x + d.w) * scale).ceil().clamp(0.0, width as f32) as usize;
        let y1 = ((d.y + d.h) * scale).ceil().clamp(0.0, height as f32) as usize;
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let mut r = (x0, y0, x1, y1);
        while let Some(i) = out.iter().position(|o| r.0 <= o.2 && o.0 <= r.2 && r.1 <= o.3 && o.1 <= r.3) {
            let o = out.swap_remove(i);
            r = (r.0.min(o.0), r.1.min(o.1), r.2.max(o.2), r.3.max(o.3));
        }
        out.push(r);
    }
    let area: usize = out.iter().map(|r| (r.2 - r.0) * (r.3 - r.1)).sum();
    if out.len() > MAX_PIXEL_RECTS || area as f64 > FULL_SHARE * (width * height) as f64 {
        return None;
    }
    out.sort_unstable();
    Some(out)
}

/// A reusable editor surface: keeps the plates layer, the last frame's scene and the glyph cache.
pub struct Canvas {
    width: f32,
    height: f32,
    pixel_w: usize,
    pixel_h: usize,
    pixels: Vec<u32>,
    layer: Vec<u32>,
    layer_for: Option<(u64, usize, usize, u32)>,
    layered: bool,
    list: DrawList,
    glyphs: GlyphMap,
}

impl Canvas {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width: width.max(1.0),
            height: height.max(1.0),
            pixel_w: 1,
            pixel_h: 1,
            pixels: vec![0; 1],
            layer: Vec::new(),
            layer_for: None,
            layered: false,
            list: DrawList::new(),
            glyphs: HashMap::new(),
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        let (width, height) = (width.max(1.0), height.max(1.0));
        if (width, height) != (self.width, self.height) {
            self.width = width;
            self.height = height;
            self.layer_for = None;
        }
    }

    fn begin(&mut self, scale: f32) -> (f32, usize, usize) {
        let scale = capped_scale(scale, self.width, self.height);
        draw::set_knob_scale(scale);
        hardware::set_device_scale(scale);
        let w = (self.width * scale).round().max(1.0) as usize;
        let h = (self.height * scale).round().max(1.0) as usize;
        if self.pixel_w != w || self.pixel_h != h {
            self.pixel_w = w;
            self.pixel_h = h;
            self.pixels = vec![0; w * h];
        }
        (scale, w, h)
    }

    /// The scene of the last painted live layer (for tests).
    #[doc(hidden)]
    #[allow(dead_code)]
    pub fn last_scene(&self) -> &Scene {
        self.list.scene()
    }

    /// Paint and rasterise a frame with the same layering and damage rules as `SceneCanvas`.
    pub fn render(
        &mut self,
        scale: f32,
        key: u64,
        paint_plates: impl FnOnce(&mut DrawList),
        paint_live: impl FnOnce(&mut DrawList, bool),
        damage: Option<&[DamageRect]>,
    ) -> Frame<'_> {
        let _paint = PAINT.lock().unwrap_or_else(|e| e.into_inner());
        let (scale, w, h) = self.begin(scale);
        let wanted = (key, w, h, scale.to_bits());
        let layer_ready = self.layer_for == Some(wanted);
        let partial = match damage {
            Some(rects) if layer_ready && self.layered => pixel_rects(rects, scale, w, h),
            _ => None,
        };
        if let Some(rects) = &partial {
            if rects.is_empty() {
                return Frame::new(&self.pixels, w, h);
            }
        } else if !layer_ready {
            self.layered = false;
            self.pixels.fill(BACKGROUND);
            self.list.clear();
            paint_plates(&mut self.list);
            let prep = prepare(self.list.scene(), scale, w, h, &mut self.glyphs);
            replay_region(&mut self.pixels, w, &prep, RectI::new(0, w as i64, 0, h as i64), true);
            self.layer.clear();
            self.layer.extend_from_slice(&self.pixels);
            self.layer_for = Some(wanted);
        } else {
            self.pixels.copy_from_slice(&self.layer);
        }
        self.list.clear();
        paint_live(&mut self.list, partial.is_none());
        let prep = prepare(self.list.scene(), scale, w, h, &mut self.glyphs);
        match &partial {
            None => {
                replay_region(&mut self.pixels, w, &prep, RectI::new(0, w as i64, 0, h as i64), true);
            }
            Some(rects) => {
                for &(x0, y0, x1, y1) in rects {
                    for y in y0..y1 {
                        let row = y * w;
                        self.pixels[row + x0..row + x1].copy_from_slice(&self.layer[row + x0..row + x1]);
                    }
                    let scissor = RectI::new(x0 as i64, x1 as i64, y0 as i64, y1 as i64);
                    replay_region(&mut self.pixels, w, &prep, scissor, true);
                }
            }
        }
        self.layered = true;
        Frame::new(&self.pixels, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sdk_frame(canvas: &mut openplugin::dri::SceneCanvas, scale: f32, paint: impl FnOnce(&mut DrawList)) -> Vec<u32> {
        // `SceneCanvas` uses the SDK's own paint lock; serialise it with this module's lock so
        // parallel tests cannot change the process-wide knob scale mid-frame.
        let _guard = PAINT.lock().unwrap_or_else(|e| e.into_inner());
        canvas.frame(scale, paint).pixels.to_vec()
    }

    fn compare(scene: Scene, width: f32, height: f32, scale: f32) {
        let mut expected = openplugin::dri::SceneCanvas::new(width, height);
        let want = sdk_frame(&mut expected, scale, |dl| dl.append(scene.clone()));
        let mut got = Canvas::new(width, height);
        let have = got.render(scale, 1, |_| {}, |dl, _| dl.append(scene), None).pixels.to_vec();
        assert_eq!(have.len(), want.len(), "frame size");
        if have != want {
            let first = have.iter().zip(&want).position(|(a, b)| a != b).unwrap();
            let p = expected.size().0 as usize;
            let _ = p;
            panic!("pixels differ at index {first}: got {:06x} want {:06x}", have[first], want[first]);
        }
    }

    #[test]
    fn matches_the_sdk_rasterizer_for_representative_scenes() {
        use openplugin::dri::goodlookindri::scene::Paint;
        let mut s = Scene::new();
        s.fill_rect(Rect::new(2.0, 3.0, 40.0, 25.0), Color(0xff335577), Color(0xff112233), true);
        s.fill_round(Rect::new(12.0, 20.0, 50.0, 30.0), 6.0, Color(0xaaffcc44), Color(0x44112233), true);
        s.fill_ellipse(Rect::new(70.0, 10.0, 36.0, 28.0), Color(0xffaa0000), Color(0xff0000aa));
        s.stroke_round(Rect::new(15.0, 50.0, 70.0, 34.0), 8.0, Color(0x80ffffff), 2.0);
        s.stroke_ellipse(Rect::new(60.0, 54.0, 30.0, 22.0), Color(0x60ff00ff), 1.5);
        s.clip_round(Rect::new(20.0, 20.0, 90.0, 60.0), 10.0);
        s.fill_round_linear(Rect::new(20.0, 20.0, 90.0, 60.0), 10.0, Stops::new(&[(0.0, Color(0xffffffff)), (0.4, Color(0xff3366cc)), (1.0, Color(0x00000000))]), 0.7);
        s.shadow_round(Rect::new(28.0, 30.0, 40.0, 26.0), 5.0, 3.0, Color(0x99000000));
        s.inner_shadow(Shape::Round(Rect::new(28.0, 30.0, 40.0, 26.0), 5.0), Point::new(2.0, 3.0), 3.0, Color(0x80000000));
        s.fill_poly(vec![Point::new(40.0, 40.0), Point::new(106.0, 48.0), Point::new(95.0, 72.0), Point::new(35.0, 68.0)], Color(0xff0aff0a), Color(0xff00aa33));
        s.line(Point::new(30.0, 35.0), Point::new(95.0, 70.0), Color(0xccff8800), 3.0);
        s.stroke_arc(Point::new(55.0, 55.0), 32.0, 0.4, 2.3, Color(0xff88ccff), 2.0);
        s.stroke_poly(vec![Point::new(25.0, 25.0), Point::new(70.0, 28.0), Point::new(100.0, 60.0)], Color(0xaaee22ee), 2.5, false);
        s.text(Point::new(30.0, 42.0), "OpenPreamp 12 dB", Color(0xffffffcc), 13.0, false);
        let noise: Vec<u32> = (0..16 * 12).map(|i| 0x80000000 | (((i * 37) % 256) << 16) | (((i * 11) % 256) << 8) | ((i * 5) % 256)).collect();
        let img = Arc::new(Image::new(16, 12, noise));
        s.image(&img, Rect::new(32.0, 38.0, 16.0, 12.0), 0.7);
        s.image(&img, Rect::new(80.0, 40.0, 32.0, 24.0), 0.5);
        s.pop_clip();
        s.fill_shape(Shape::Round(Rect::new(4.0, 80.0, 40.0, 22.0), 6.0), Paint::Solid(Color(0x6611ff11)), 4.0, Blend::Add);
        s.fill_shape(Shape::Ellipse(Rect::new(50.0, 76.0, 42.0, 26.0)), Paint::Solid(Color(0x881100ff)), 5.0, Blend::Screen);
        compare(s, 130.0, 112.0, 1.0);
    }

    #[test]
    fn damaged_live_frames_match_full_frames() {
        let make = |knob: u8| {
            let mut s = Scene::new();
            s.fill_rect(Rect::new(0.0, 0.0, 60.0, 40.0), Color(0xff223344), Color(0xff112233), true);
            s.fill_ellipse(Rect::new(8.0 + knob as f32, 8.0, 20.0, 20.0), Color(0xffaa2200), Color(0xff2200aa));
            s.text(Point::new(32.0, 20.0), format!("v{knob}"), Color(0xffffffff), 10.0, false);
            s
        };
        let plate = || {
            let mut s = Scene::new();
            s.fill_rect(Rect::new(0.0, 0.0, 60.0, 40.0), Color(0xff010203), Color(0xff010203), true);
            s
        };
        let mut canvas = Canvas::new(60.0, 40.0);
        let mut want_full = openplugin::dri::SceneCanvas::new(60.0, 40.0);
        for step in 0..5u8 {
            let live = make(step);
            let full = sdk_frame(&mut want_full, 2.0, |dl| {
                dl.append(plate());
                dl.append(live.clone());
            });
            let damage = if step == 0 { None } else { Some(vec![DamageRect::new(4.0, 4.0, 44.0, 26.0)]) };
            let got = canvas
                .render(2.0, 7, |dl| dl.append(plate()), |dl, _| dl.append(live), damage.as_deref())
                .pixels
                .to_vec();
            assert_eq!(got, full, "step {step}");
        }
    }

    #[test]
    fn refused_threads_leave_every_band_drawn() {
        let (w, h) = (400usize, 400usize);
        let mut s = Scene::new();
        s.fill_rect(Rect::new(0.0, 0.0, 400.0, 400.0), Color(0xff223344), Color(0xff112233), true);
        for i in 0..12 {
            let f = i as f32;
            s.fill_ellipse(Rect::new(10.0 + f * 28.0, 10.0 + f * 25.0, 60.0, 50.0), Color(0xffaa2200), Color(0xff2200aa));
            s.line(Point::new(0.0, f * 33.0), Point::new(400.0, 400.0 - f * 33.0), Color(0xccff8800), 3.0);
        }
        let prep = prepare(&s, 1.0, w, h, &mut HashMap::new());
        let whole = RectI::new(0, w as i64, 0, h as i64);
        let mut want = vec![BACKGROUND; w * h];
        replay_region(&mut want, w, &prep, whole, false);
        for budget in [0, 1, usize::MAX] {
            SPAWN_BUDGET.with(|left| left.set(budget));
            let mut got = vec![BACKGROUND; w * h];
            replay_region(&mut got, w, &prep, whole, true);
            assert!(got == want, "{budget} threads allowed: pixels differ from the single-threaded frame");
        }
        SPAWN_BUDGET.with(|left| left.set(usize::MAX));
    }
}
