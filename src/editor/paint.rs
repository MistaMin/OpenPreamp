//! What the editor draws. [`plates`] is everything that stays put for a look: the window plate,
//! the panels, the printed legends, the meter housings. It is rasterised once per look and size.
//! [`live`] is what moves or lights up, drawn on top and only where the frame is damaged.
//!
//! All positions come from the 1000 x 740 layout in the parent module, times `View::k`.

use openplugin::core::editor::DamageRect;
use openplugin::dri::goodlookindri::color::Color;
use openplugin::dri::goodlookindri::draw::{self, KnobMode};
use openplugin::dri::goodlookindri::hardware::{self, Legend, ScaleRing, ScrewHead};
use openplugin::dri::goodlookindri::light::LightRig;
use openplugin::dri::goodlookindri::meters::{self, LampBezel};
use openplugin::dri::goodlookindri::scene::{Blend, Cmd, Paint, Point, Rect, Scene, Shape, Stops};
use openplugin::dri::goodlookindri::switches::{self, PushStyle};
use openplugin::dri::{knob_angle, text, ControlSet, DrawList};

use super::{reference, scale, scale_position, Bank, MeterView, Show, Skin, Ui, BANKS, CLIP_LAMP, DONE, ENGINES, ENGINE_BUTTON, H, KNOBS, MENU, METER_PANELS, OPENERS, TOGGLES, W};
use crate::dsp::meter;
use crate::params::{idx, PARAMS};

const WHITE: Color = Color(0xffffffff);
const BLACK: Color = Color(0xff000000);
/// Print on the meter faces.
const FACE_INK: Color = Color(0xff1d1914);
const FACE_RED: Color = Color(0xffd0261c);
const CLIP_RED: Color = Color(0xffe5382a);

pub const CHANNEL_PANELS: [[f32; 4]; 2] = [[16.0, 310.0, 476.0, 214.0], [508.0, 310.0, 476.0, 214.0]];
const CUTS_PANEL: [f32; 4] = [16.0, 538.0, 356.0, 166.0];
const MONO_PANEL: [f32; 4] = [402.0, 538.0, 196.0, 166.0];
const PREAMP_PANEL: [f32; 4] = [628.0, 538.0, 356.0, 166.0];
/// Where the status line starts in the preamp panel, beside the oversampling keys.
const STATUS: (f32, f32) = (644.0, 664.0);

/// Everything a frame is drawn from.
pub struct View<'a> {
    /// Window width over the layout's 1000.
    pub k: f32,
    pub skin: &'a Skin,
    pub ui: &'a Ui,
    pub meters: &'a [MeterView; 2],
    pub controls: &'a ControlSet,
    /// The window has the keyboard, so the focus ring shows.
    pub keys_active: bool,
}

impl View<'_> {
    fn rect(&self, [x, y, w, h]: [f32; 4]) -> Rect {
        Rect::new(x * self.k, y * self.k, w * self.k, h * self.k)
    }

    fn at(&self, x: f32, y: f32) -> Point {
        Point::new(x * self.k, y * self.k)
    }

    /// The mean colour of the panels: what the knobs reflect and what dims a control that is off.
    fn panel(&self) -> Color {
        Color(self.skin.plate.panel_top).mix(Color(self.skin.plate.panel_bottom), 0.5)
    }

    fn window(&self) -> Color {
        Color(self.skin.window.bg_top).mix(Color(self.skin.window.bg_bottom), 0.5)
    }

    /// The colour of everything lit: the accent at full brightness, so a dark accent still reads
    /// as a lamp.
    fn lamp(&self) -> Color {
        let (h, s, _) = self.skin.accent.to_hsv();
        Color::from_hsv(h, s.min(0.82), 1.0)
    }
}

fn white(a: f32) -> Color {
    WHITE.with_alpha(a)
}

fn black(a: f32) -> Color {
    BLACK.with_alpha(a)
}

/// Gradient angle that starts on the side the studio light is on.
fn light_angle(rig: &LightRig) -> f32 {
    let d = rig.screen_dir();
    (-d.y).atan2(-d.x)
}

/// A printed legend at `x`, `y` (the text's vertical middle): left of, centred on or right of `x`.
fn print(s: &mut Scene, ink: Color, x: f32, y: f32, label: &str, size: f32, align: i8) {
    let x = if align > 0 { x - text::width(label, size) } else { x };
    hardware::legend_text(s, Legend::Silk(ink), Point::new(x, y), label, size, align == 0);
}

// ---- cells: the rectangle each moving part can change ------------------------------------------

/// A knob with its value window. A lit knob's picture, shadow included, reaches about 1.55 radii
/// up and to the left, 1.95 to the right and 2.6 down, and a few pixels more on a small knob (a
/// test holds every look to this cell).
pub fn knob_cell(k: f32, &(_, cx, cy, r): &(usize, f32, f32, f32)) -> Rect {
    let (left, right, down) = ((r * 1.6 + 6.0).max(62.0), (r * 2.0 + 6.0).max(62.0), (r * 2.65 + 6.0).max(r + 38.0));
    Rect::new((cx - left) * k, (cy - r * 1.6 - 6.0) * k, (left + right) * k, (r * 1.6 + 6.0 + down) * k)
}

/// A key and the light around it: the halo ends 7 points out and the focus ring 6. The glow
/// does not shrink with the window. Kept tight, so the keys above the dials stay out of the
/// meters' frames.
pub fn key_cell(_k: f32, (x, y, w, h): (f32, f32, f32, f32)) -> Rect {
    Rect::new(x, y, w, h).expanded(9.0)
}

fn bank_cell(k: f32, bank: &Bank) -> Rect {
    let [x, y, w, h] = bank.rect;
    key_cell(k, (x * k, y * k, w * k, h * k))
}

/// The dial of a meter panel, bezel included.
pub fn dial_cell(k: f32, [x, y, ..]: [f32; 4]) -> Rect {
    Rect::new((x + 12.0) * k, (y + 42.0) * k, 338.0 * k, 184.0 * k)
}

/// The readout, clip lamp and peak bars of a meter panel.
pub fn readout_cell(k: f32, [x, y, w, _]: [f32; 4]) -> Rect {
    Rect::new((x + 352.0) * k, (y + 44.0) * k, (w - 354.0) * k, 186.0 * k)
}

// ---- words and numbers -------------------------------------------------------------------------

/// A knob's value as 1.3.0 printed it: a signed tenth of a decibel, or hertz and kilohertz.
pub fn value_text(param: usize, value: f32) -> String {
    match param {
        idx::HIGH_PASS | idx::LOW_PASS | idx::MONO_FREQ if value >= 1000.0 => format!("{:.1} kHz", value / 1000.0),
        idx::HIGH_PASS | idx::LOW_PASS | idx::MONO_FREQ => format!("{value:.0} Hz"),
        _ if value > 0.01 => format!("+{value:.1} dB"),
        _ => format!("{:.1} dB", if value > -0.05 { 0.0 } else { value }),
    }
}

/// The end of a knob's range, for the print beside its value window.
fn end_text(param: usize, value: f32) -> String {
    match param {
        idx::HIGH_PASS | idx::LOW_PASS | idx::MONO_FREQ if value >= 1000.0 => format!("{:.0}k", value / 1000.0),
        idx::HIGH_PASS | idx::LOW_PASS | idx::MONO_FREQ => format!("{value:.0}"),
        _ => format!("{value:+.0}"),
    }
}

fn knob_label(param: usize) -> &'static str {
    match param {
        idx::INPUT | idx::INPUT_R => "INPUT",
        idx::OUTPUT | idx::OUTPUT_R => "OUTPUT",
        idx::HIGH_PASS => "HIGH-PASS",
        idx::LOW_PASS => "LOW-PASS",
        _ => "SIDE HP",
    }
}

/// What a meter mode is called on its dial and in the panel's heading.
pub fn mode_name(ui: &Ui) -> String {
    let name = ["PEAK", "RMS", "VU", "K-12", "K-14", "K-20", "DIN", "NORDIC", "BBC", "EBU"].get(ui.mode).copied().unwrap_or("VU");
    let weight = ["", " A", " B", " C", " D", " K"].get(ui.weight).copied().unwrap_or("");
    match ui.mode {
        meter::RMS if ui.aes => format!("{name}{weight} +3"),
        m if meter::is_rms(m) => format!("{name}{weight}"),
        _ => name.into(),
    }
}

/// What the dial's reference mark means in dBFS.
pub fn reference_text(mode: usize) -> String {
    let level = reference(mode);
    match mode {
        meter::VU => format!("0 VU = {level:.0} dBFS"),
        meter::NORDIC => format!("+6 = {level:.0} dBFS"),
        m if m >= meter::BBC => format!("PPM 4 = {level:.0} dBFS"),
        _ => format!("0 = {level:.0} dBFS"),
    }
}

/// The numbered marks of a meter scale: the level relative to the reference, and the number.
pub fn marks(mode: usize) -> Vec<(f32, i32)> {
    let (low, high, linear) = scale(mode);
    if !linear {
        return [-20, -10, -7, -5, -3, -2, -1, 0, 1, 2, 3].map(|t: i32| (t as f32, t.abs())).to_vec();
    }
    let step = match mode {
        meter::NORDIC => 6,
        m if m >= meter::BBC => 4,
        _ => 10,
    };
    let number = |t: i32| match mode {
        meter::NORDIC => t + 6,
        m if m >= meter::BBC => 4 + t / 4,
        _ => t,
    };
    (0..).map(|i| low as i32 + i * step).take_while(|t| *t as f32 <= high).map(|t| (t as f32, number(t))).collect()
}

/// The marks between the numbers.
fn minor_marks(mode: usize) -> Vec<f32> {
    if !scale(mode).2 {
        return vec![-15.0, -6.0, -4.0, -2.5, -1.5, -0.5, 0.5, 1.5, 2.5];
    }
    marks(mode).windows(2).map(|pair| (pair[0].0 + pair[1].0) * 0.5).collect()
}

// ---- the dial ----------------------------------------------------------------------------------

/// The bezel of a meter's dial and the window in it, with their corner radii.
fn dial_window(v: &View, [x, y, ..]: [f32; 4]) -> (Rect, Rect, f32, f32) {
    let outer = v.rect([x + 12.0, y + 42.0, 338.0, 184.0]);
    let rad = (outer.h * 0.035).clamp(2.5, 6.0);
    let b = (outer.h * 0.055).clamp(4.0, 10.0);
    (outer, outer.reduced(b, b), rad, (rad - b * 0.5).max(1.5))
}

/// The scale's arc about a pivot under the window, and the cover over the movement.
struct Dial {
    pivot: Point,
    radius: f32,
    span: f32,
    cover: f32,
}

impl Dial {
    fn of(f: Rect) -> Self {
        let (half, sag) = (f.w * 0.40, f.h * 0.22);
        let mut radius = (half * half + sag * sag) / (2.0 * sag);
        let mut span = (half / radius).min(1.0).asin();
        if span > 0.72 {
            span = 0.72;
            radius = half / span.sin();
        }
        let pivot = Point::new(f.center().x, f.y + f.h * 0.36 + radius);
        Self { pivot, radius, span, cover: pivot.y - f.bottom() + f.h * 0.13 }
    }

    /// The angle of a scale position 0 to 1, from straight up.
    fn angle(&self, position: f32) -> f32 {
        -self.span + 2.0 * self.span * position
    }

    fn at(&self, angle: f32, dist: f32) -> Point {
        Point::new(self.pivot.x + angle.sin() * dist, self.pivot.y - angle.cos() * dist)
    }
}

/// The meter's housing: a black bezel, the backlit paper, the cover over the movement and the
/// glass. The scale and the needle are drawn on top by [`dial`].
fn dial_housing(s: &mut Scene, v: &View, panel: [f32; 4]) {
    let rig = LightRig::studio();
    let la = light_angle(&rig);
    let (r, f, rad, fr) = dial_window(v, panel);
    let b = f.x - r.x;
    s.shadow(Shape::Round(r, rad).translated(rig.shadow_offset(3.0)), rig.shadow_sigma(3.0), black(0.6));
    s.fill_round_linear(r, rad, Stops::new(&[(0.0, Color(0xff5c5f62)), (0.3, Color(0xff1d1e20)), (1.0, Color(0xff020202))]), la);
    s.fill_round_linear(r.reduced(1.1, 1.1), rad - 1.1, Stops::new(&[(0.0, Color(0xff27282b)), (0.5, Color(0xff131415)), (1.0, Color(0xff0a0a0b))]), la);
    // The chamfer down to the window catches the light on its far wall.
    let e = b * 0.45;
    s.fill_round_linear(f.expanded(e), fr + e, Stops::new(&[(0.0, Color(0xff010101)), (0.55, Color(0xff0b0b0c)), (1.0, Color(0xff3a3c3f))]), la);
    s.fill_round(f.expanded(0.7), fr + 0.7, BLACK, BLACK, true);

    let shape = Shape::Round(f, fr);
    let (w, h, cx) = (f.w, f.h, f.center().x);
    s.clip_round(f, fr);
    // Paper lit from behind: a warm hotspot fading toward the corners.
    let hot = Point::new(cx, f.y + h * 0.56);
    let paper = Stops::new(&[(0.0, Color(0xfffff6dc)), (0.42, Color(0xfff8e2ac)), (0.78, Color(0xffe2b470)), (1.0, Color(0xffa8692e))]);
    s.fill_shape(shape, Paint::Radial { stops: paper, center: hot, rx: w * 0.66, ry: h * 0.98, focus: Point::new(cx, f.y + h * 0.48) }, 0.0, Blend::Over);
    s.glow_ellipse(Rect::new(hot.x - w * 0.31, hot.y - h * 0.39, w * 0.62, h * 0.78), Color(0xffffd8a0).with_alpha(0.20), h * 0.36, Blend::Add);
    // The cover over the movement pokes into the window; the needle comes out from under it.
    let d = Dial::of(f);
    let cover = Scene::ellipse_at(d.pivot, d.cover);
    s.shadow(Shape::Ellipse(cover).translated(rig.shadow_offset(3.5)), rig.shadow_sigma(3.5), black(0.55));
    let dome = Stops::new(&[(0.0, Color(0xff3a3c3f)), (0.1, Color(0xff26272a)), (0.5, Color(0xff141516)), (1.0, Color(0xff0a0a0b))]);
    s.fill_ellipse_radial(cover, dome, Point::new(d.pivot.x - d.cover * 0.18, d.pivot.y - d.cover * 0.9));
    // The bezel's shadow on the paper, then the glass: a diagonal streak and a fainter sheen.
    s.inner_shadow(shape, rig.shadow_offset(5.0), rig.shadow_sigma(5.0), black(0.85));
    s.inner_shadow(shape, rig.shadow_offset(11.0), rig.shadow_sigma(11.0), black(0.35));
    let streak = Stops::new(&[(0.0, white(0.0)), (0.16, white(0.0)), (0.25, white(0.13)), (0.33, white(0.04)), (0.42, white(0.0)), (1.0, white(0.0))]);
    s.fill_shape(shape, Paint::Linear { stops: streak, angle: 0.62 }, 0.0, Blend::Screen);
    let sheen = Stops::new(&[(0.0, white(0.0)), (0.58, white(0.0)), (0.66, white(0.06)), (0.74, white(0.0)), (1.0, white(0.0))]);
    s.fill_shape(shape, Paint::Linear { stops: sheen, angle: 0.62 }, 0.0, Blend::Screen);
    s.pop_clip();
    s.line(Point::new(f.x + fr + 1.0, f.y + 0.6), Point::new(f.right() - fr - 1.0, f.y + 0.6), white(0.30), 0.6);
    s.line(Point::new(f.x + 0.6, f.y + fr + 1.0), Point::new(f.x + 0.6, f.bottom() - fr - 1.0), white(0.12), 0.6);
}

/// The calibrated scale of the meter mode and the needle at `m`'s level (1.3.0's
/// `drawMeasurement`: VU law for Peak, RMS and VU, linear decibels for the K and PPM scales).
fn dial(s: &mut Scene, v: &View, panel: [f32; 4], m: &MeterView) {
    let (_, f, _, fr) = dial_window(v, panel);
    let d = Dial::of(f);
    let (mode, h) = (v.ui.mode, f.h);
    let line = (h * 0.008).max(0.8);
    let zero = scale_position(mode, 0.0);
    s.clip_round(f, fr);
    // The arc in short pieces: one long arc would cost its whole bounding box on every frame.
    const PIECES: usize = 14;
    for i in 0..PIECES {
        let (t0, t1) = (i as f32 / PIECES as f32, (i + 1) as f32 / PIECES as f32);
        s.line(d.at(d.angle(zero * t0), d.radius), d.at(d.angle(zero * t1), d.radius), FACE_INK, line);
        // The red zone thickens toward full scale.
        let thick = line + h * 0.05 * t1.powf(0.8);
        let (a0, a1) = (d.angle(zero + (1.0 - zero) * t0), d.angle(zero + (1.0 - zero) * t1));
        let mid = d.radius + line * 0.5 - thick * 0.5;
        s.line(d.at(a0, mid), d.at(a1, mid), FACE_RED, thick);
    }
    let (major, minor, numeral) = (h * 0.075, h * 0.042, (h * 0.095).max(10.0 * v.k));
    for db in minor_marks(mode) {
        let a = d.angle(scale_position(mode, db));
        s.line(d.at(a, d.radius), d.at(a, d.radius + minor), if db > 0.0 { FACE_RED } else { FACE_INK }, line * 0.9);
    }
    for (db, number) in marks(mode) {
        let a = d.angle(scale_position(mode, db));
        let ink = if db > 0.0 { FACE_RED } else { FACE_INK };
        s.line(d.at(a, d.radius - line), d.at(a, d.radius + major), ink, line * 1.35);
        s.text(d.at(a, d.radius + major + numeral * 0.72), number.to_string(), ink, numeral, true);
    }
    s.text(Point::new(f.right() - f.w * 0.13, f.bottom() - h * 0.21), mode_name(v.ui), FACE_INK, (h * 0.115).max(10.0 * v.k), true);
    s.text(Point::new(f.x + f.w * 0.17, f.bottom() - h * 0.15), reference_text(mode), FACE_INK.with_alpha(0.8), 10.0 * v.k, true);

    // The needle, tapered, over a shadow that drifts further from it toward the tip.
    let rig = LightRig::studio();
    let a = d.angle(scale_position(mode, m.level - reference(mode)));
    let (along, across) = (Point::new(a.sin(), -a.cos()), Point::new(a.cos(), a.sin()));
    let (base, tip) = (d.pivot.add(along.mul(d.cover)), d.pivot.add(along.mul(d.radius + major + h * 0.02)));
    let (wide, thin) = ((h * 0.018).max(1.3), (h * 0.0045).max(0.45));
    let needle = |b: Point, t: Point, kb: f32, kt: f32| vec![b.add(across.mul(wide * kb)), t.add(across.mul(thin * kt)), t.sub(across.mul(thin * kt)), b.sub(across.mul(wide * kb))];
    let (o0, o1) = (rig.shadow_offset(2.0), rig.shadow_offset(h * 0.07));
    s.fill_poly(needle(base.add(o0.mul(1.2)), tip.add(o1.mul(1.3)), 1.5, 3.0), black(0.06), black(0.06));
    s.fill_poly(needle(base.add(o0), tip.add(o1), 0.7, 1.3), black(0.18), black(0.18));
    s.fill_poly(needle(base, tip, 0.5, 0.5), Color(0xff15130f), Color(0xff15130f));
    s.pop_clip();
}

// ---- small parts -------------------------------------------------------------------------------

/// A recessed dark window for a value.
fn display(s: &mut Scene, r: Rect, radius: f32) {
    let lip = Stops::new(&[(0.0, black(0.80)), (0.5, black(0.32)), (1.0, white(0.20))]);
    s.fill_round_linear(r.expanded(1.1), radius + 1.1, lip, light_angle(&LightRig::studio()));
    s.fill_round(r, radius, Color(0xff0e0c0a), Color(0xff050404), true);
}

/// A knob's value window: under the knob, between the prints of its range.
fn value_window(k: f32, &(_, cx, cy, r): &(usize, f32, f32, f32)) -> Rect {
    let (w, h) = if r > 30.0 { (74.0, 21.0) } else { (60.0, 19.0) };
    Rect::new((cx - w * 0.5) * k, (cy + r + 24.0 - h * 0.5) * k, w * k, h * k)
}

/// A panel's heading: a lit bar in the accent and the title.
fn heading(s: &mut Scene, v: &View, [x, y, ..]: [f32; 4], title: &str) {
    let bar = v.rect([x + 13.0, y + 11.0, 3.0, 14.0]);
    s.glow_round(bar.expanded(2.0), 3.0, v.lamp().with_alpha(0.35), 3.0, Blend::Add);
    s.fill_round(bar, 1.5 * v.k, v.lamp(), v.skin.accent, true);
    print(s, Color(v.skin.plate.text), (x + 23.0) * v.k, (y + 18.0) * v.k, title, 12.0 * v.k, -1);
}

/// The frame a row of keys sits in.
fn bank_frame(s: &mut Scene, r: Rect) {
    let rig = LightRig::studio();
    s.shadow(Shape::Round(r.expanded(3.5), 4.5).translated(rig.shadow_offset(1.5)), rig.shadow_sigma(1.5), black(0.5));
    s.fill_round_linear(r.expanded(3.5), 4.5, Stops::new(&[(0.0, Color(0xff4b4f54)), (0.3, Color(0xff1c1e21)), (1.0, Color(0xff060707))]), light_angle(&rig));
    s.fill_round(r.expanded(2.2), 3.5, Color(0xff050606), Color(0xff050606), true);
}

const LED_COUNT: usize = 18;

fn led_top(i: usize) -> f32 {
    -48.0 + 48.0 * (i + 1) as f32 / LED_COUNT as f32
}

/// A bit per lit LED, shared by painting and repaint detection.
pub(super) fn ladder_lights(level: f32, hold: Option<f32>) -> u32 {
    let held = hold.filter(|db| *db > -48.0).map(|db| ((db + 48.0) / 48.0 * LED_COUNT as f32).ceil().clamp(1.0, LED_COUNT as f32) as usize - 1);
    let active = (0..LED_COUNT).take_while(|&i| level >= led_top(i) - 48.0 / LED_COUNT as f32 * 0.5).count();
    ((1 << active) - 1) | held.map_or(0, |i| 1 << i)
}

/// Draw the lit LEDs over the dark bar cached with the faceplate.
fn ladder(s: &mut Scene, r: Rect, level: f32, hold: Option<f32>, lit: bool) {
    let gap = (r.h / LED_COUNT as f32 * 0.2).clamp(1.0, 3.0);
    let len = (r.h - gap * (LED_COUNT - 1) as f32) / LED_COUNT as f32;
    if !lit {
        s.fill_round(r.expanded(1.0), 2.0, Color(0xff040505), Color(0xff040505), true);
    }
    let lights = ladder_lights(level, hold);
    for i in 0..LED_COUNT {
        let led = Rect::new(r.x, r.bottom() - (i + 1) as f32 * len - i as f32 * gap, r.w, len);
        let colour = meters::ladder_colour(led_top(i));
        let on = lights & (1 << i) != 0;
        let brightness = if on { 1.0 } else { 0.0 };
        if on == lit {
            meters::draw_led(s, led, colour, brightness);
        }
        if on && lit {
            meters::draw_led_bloom(s, led, colour, brightness);
        }
    }
}

/// The seven-segment readout of a meter panel.
fn readout([x, y, ..]: [f32; 4]) -> [f32; 4] {
    [x + 358.0, y + 50.0, 76.0, 32.0]
}

/// The input (0) or output (1) peak bar of a meter panel.
fn peak_bar([x, y, ..]: [f32; 4], bar: usize) -> [f32; 4] {
    [x + 368.0 + 32.0 * bar as f32, y + 112.0, 14.0, 98.0]
}

/// The face of a flat key: the cap less its travel, lower when it is down.
fn key_face(r: Rect, down: bool) -> Point {
    Point::new(r.x + r.w * 0.5, r.y + (r.h - 1.6) * 0.5 + if down { 1.2 } else { 0.0 })
}

/// A flat key with a legend, lit from inside or dark. The toolkit's own glow shades the plate 30
/// points around a lit key, which would put its whole row in every meter frame next to it: a
/// halo that ends at 7 instead.
fn key(s: &mut Scene, v: &View, r: Rect, label: &str, lit: bool) {
    if lit {
        s.glow_round(r.expanded(7.0), 9.0, v.lamp().with_alpha(0.14), 8.0, Blend::Over);
        s.glow_round(r.expanded(7.0), 9.0, v.lamp().with_alpha(0.30), 8.0, Blend::Add);
    }
    switches::draw_push(s, r, "", PushStyle::Flat, v.lamp(), lit, lit, false);
    s.text(key_face(r, lit), label, if lit { Color(0xff0a0c0e) } else { Color(0xffb8bfc2) }, 10.0 * v.k, true);
}

/// A button that steps through choices: its name, the choice it is on, and a row of `n` pips with
/// the one for that choice lit.
fn cycle_button(s: &mut Scene, v: &View, rect: [f32; 4], name: &str, choice: &str, n: usize, selected: usize) {
    let (k, r) = (v.k, v.rect(rect));
    switches::draw_push(s, r, "", PushStyle::Flat, v.lamp(), false, false, false);
    s.text(Point::new(r.x + 9.0 * k, r.y + 10.5 * k), name, Color(0xff8d949a), 10.0 * k, false);
    s.text(Point::new(r.center().x, r.y + 26.5 * k), choice, v.lamp(), 14.0 * k, true);
    for i in 0..n {
        let c = Point::new(r.right() - (9.0 + 7.0 * (n - 1 - i) as f32) * k, r.y + 10.5 * k);
        s.fill_ellipse_solid(Scene::ellipse_at(c, 1.7 * k), if i == selected { v.lamp() } else { Color(0xff3b4046) });
    }
    if v.keys_active && focused_on(v, r) {
        focus_ring(s, v, r.expanded(4.5), 5.5);
    }
}

/// The meter menu's plate over the two channel panels, with its prints and the key that closes it.
fn menu_plate(s: &mut Scene, v: &View) {
    let (k, r) = (v.k, v.rect(MENU));
    let plate = v.skin.plate;
    let (ink, mid) = (Color(plate.text), Color(plate.text).mix(Color(plate.text_mid), 0.45));
    s.fill_round(r.expanded(1.5), 7.5 * k, black(0.7), black(0.7), true);
    s.fill_round_linear(r, 6.0 * k, Stops::new(&[(0.0, Color(plate.panel_top).brighter(0.05)), (1.0, Color(plate.panel_bottom))]), std::f32::consts::FRAC_PI_2);
    s.stroke_round(r.reduced(1.0, 1.0), 5.0 * k, white(0.10), 1.0);
    heading(s, v, MENU, "METER");
    let rule = v.rect([MENU[0] + 14.0, MENU[1] + 36.0, MENU[2] - 28.0, 1.0]);
    s.fill_round(rule, 0.5, v.lamp().with_alpha(0.45), v.lamp().with_alpha(0.45), true);
    for bank in BANKS.iter().filter(|b| b.show == Show::Menu) {
        let label = match bank.param {
            idx::METER_TYPE => "TYPE",
            idx::METER_WEIGHTING => "WEIGHT",
            _ => "LEGACY",
        };
        let y = (bank.rect[1] + bank.rect[3] * 0.5) * k;
        s.text(Point::new((bank.rect[0] - 10.0) * k - text::width(label, 10.0 * k), y), label, ink, 10.0 * k, false);
        bank_frame(s, v.rect(bank.rect));
    }
    let note = |s: &mut Scene, x: f32, y: f32, words: &str| s.text(v.at(x, y), words, mid, 10.0 * k, false);
    note(s, 524.0, 417.0, "WEIGHTING AND +3 ACT ON THE RMS METERS. THE AUDIO IS NOT FILTERED.");
    note(s, 296.0, 465.0, "PEAK OR RMS, WHILE THE TYPE IS LEGACY.");
    note(s, MENU[0] + 23.0, 506.0, "PEAK BARS AND CLIP LAMPS ARE NEVER WEIGHTED.");
    let done = v.rect(DONE);
    meters::draw_lit_key(s, done, "", true, v.lamp(), false);
    s.text(done.reduced(0.6, 0.6).center(), "DONE", v.lamp().darker(0.78), 10.0 * k, true);
}

/// A soft wash of the panel colour over a control that does nothing at the moment.
fn dim(s: &mut Scene, r: Rect, colour: Color) {
    s.fill_shape(Shape::Round(r, 8.0), Paint::Solid(colour.with_alpha(0.62)), 5.0, Blend::Over);
}

/// The registry's control on `r` has the keyboard.
fn focused_on(v: &View, r: Rect) -> bool {
    v.controls.iter().any(|c| c.focused() && (c.area.bounds().0 - r.x).abs() < 0.5 && (c.area.bounds().1 - r.y).abs() < 0.5)
}

fn focus_ring(s: &mut Scene, v: &View, r: Rect, radius: f32) {
    s.stroke_round(r, radius, v.lamp().with_alpha(0.9), 1.4);
}

// ---- the two layers ----------------------------------------------------------------------------

/// The window plate, the panels and every fixed legend.
pub fn plates(dl: &mut DrawList, v: &View) {
    let (k, win, plate) = (v.k, v.skin.window, v.skin.plate);
    let rig = LightRig::studio();
    let mut s = Scene::new();
    hardware::draw_panel(&mut s, Rect::new(0.0, 0.0, W * k, H * k), Color(win.bg_top), Color(win.bg_bottom), win.finish);
    for (x, y) in [(13.0, 13.0), (W - 13.0, 13.0), (13.0, H - 13.0), (W - 13.0, H - 13.0)] {
        hardware::draw_screw_head(&mut s, v.at(x, y), 4.5 * k, ScrewHead::Cross);
    }
    // The secondary ink of a plate is faint on the pale ones: print in a mix of the two.
    let (ink, mid) = (Color(win.text), Color(win.text).mix(Color(win.text_mid), 0.45));
    let bar = v.rect([27.0, 15.0, 3.0, 24.0]);
    s.glow_round(bar.expanded(2.5), 3.5, v.lamp().with_alpha(0.4), 4.0, Blend::Add);
    s.fill_round(bar, 1.5 * k, v.lamp(), v.skin.accent, true);
    hardware::legend_text_on(&mut s, Legend::Engraved(ink), v.window(), v.at(39.0, 27.0), "OpenPreamp", 25.0 * k, false);
    print(&mut s, mid, (W - 28.0) * k, 27.0 * k, concat!(env!("CARGO_PKG_VERSION"), "  /  OPENGRID"), 10.0 * k, 1);
    hardware::legend_line(&mut s, Legend::Engraved(v.window().darker(0.35)), v.at(16.0, 52.5), v.at(W - 16.0, 52.5), 1.0);
    print(&mut s, mid, 28.0 * k, 722.0 * k, "L/R OR M/S  /  SESSION-RATE CUTS & MONO MAKER", 10.0 * k, -1);
    print(&mut s, mid, (W - 28.0) * k, 722.0 * k, "CLICK CLIP TO RESET  /  DOUBLE-CLICK A KNOB FOR ITS DEFAULT", 10.0 * k, 1);

    for panel in METER_PANELS.iter().chain(&CHANNEL_PANELS).chain([&CUTS_PANEL, &MONO_PANEL, &PREAMP_PANEL]) {
        hardware::draw_panel_with(&mut s, v.rect(*panel), 6.0 * k, Color(plate.panel_top), Color(plate.panel_bottom), plate.finish, &rig);
    }
    let (ink, mid) = (Color(plate.text), Color(plate.text).mix(Color(plate.text_mid), 0.45));
    heading(&mut s, v, CUTS_PANEL, "INPUT CUTS");
    heading(&mut s, v, MONO_PANEL, "MONO MAKER");
    heading(&mut s, v, PREAMP_PANEL, "PREAMP");
    print(&mut s, mid, 844.0 * k, 664.0 * k, "OS", 10.0 * k, 1);
    // The menu's rows get their frames when the menu is drawn.
    for rect in BANKS.iter().filter(|b| b.show != Show::Menu).map(|b| b.rect).chain(OPENERS).chain([ENGINE_BUTTON]) {
        bank_frame(&mut s, v.rect(rect));
    }
    for panel in METER_PANELS {
        let [x, y, ..] = panel;
        dial_housing(&mut s, v, panel);
        print(&mut s, mid, (x + 396.0) * k, (y + 94.0) * k, "dBFS", 10.0 * k, 0);
        print(&mut s, mid, (x + CLIP_LAMP.0) * k, (y + CLIP_LAMP.1 + 18.0) * k, "CLIP", 10.0 * k, 0);
        // Two upright peak bars with their scale beside them.
        for (bar, name) in ["IN", "OUT"].into_iter().enumerate() {
            let [bx, by, bw, bh] = peak_bar(panel, bar);
            print(&mut s, mid, (bx + bw * 0.5) * k, (by + bh + 9.0) * k, name, 10.0 * k, 0);
            if bar == 1 {
                for db in [0, -12, -24, -36, -48] {
                    print(&mut s, mid, (bx + bw + 8.0) * k, (by + 2.7 - db as f32 / 48.0 * (bh - 5.4)) * k, &db.to_string(), 10.0 * k, -1);
                }
            }
        }
        // The readout's window with its unlit segments, and the dark peak bars: only what is lit
        // is drawn again each frame.
        meters::draw_seven_segment(&mut s, v.rect(readout(panel)), "   ", v.lamp(), true);
        for bar in 0..2 {
            ladder(&mut s, v.rect(peak_bar(panel, bar)), f32::MIN, None, false);
        }
    }
    let dark = hardware::use_dark_marks("auto", v.panel());
    let ring_ink = Legend::Silk(if dark { ink } else { mid });
    for knob in &KNOBS {
        let &(param, cx, cy, r) = knob;
        let big = r > 30.0;
        let ring = ScaleRing { legend: ring_ink, font_size: 10.0 * k, tick: r * 0.13 * k, ..ScaleRing::new(v.at(cx, cy), r * 1.24 * k, 11, usize::from(big), &[]) };
        hardware::draw_scale_ring_with(&mut s, &ring);
        print(&mut s, ink, cx * k, (cy - r * 1.24 - r * 0.13 - 13.0) * k, knob_label(param), 11.0 * k, 0);
        let window = value_window(k, knob);
        display(&mut s, window, 3.0);
        let (y, reach) = (window.center().y, window.w * 0.5 + 6.0 * k);
        print(&mut s, mid, window.center().x - reach, y, &end_text(param, PARAMS[param].min), 10.0 * k, 1);
        print(&mut s, mid, window.center().x + reach, y, &end_text(param, PARAMS[param].max), 10.0 * k, -1);
    }
    dl.append(s);
}

/// The knobs, keys, needles, lamps and the words that follow the settings, where `damage` asks.
pub fn live(dl: &mut DrawList, v: &View, damage: Option<&[DamageRect]>) {
    let (k, ui) = (v.k, v.ui);
    let hit = |r: Rect| damage.is_none_or(|rects| rects.iter().any(|d| d.touches(&DamageRect::new(r.x, r.y, r.w, r.h))));
    let (lamp, panel) = (v.lamp(), v.panel());
    let ink = Color(v.skin.plate.text);
    let mid = ink.mix(Color(v.skin.plate.text_mid), 0.45);
    let mut s = Scene::new();

    // Meters: the heading follows M/S and the source, the dial follows the meter type.
    for (ch, panel_rect) in METER_PANELS.into_iter().enumerate() {
        let [x, y, w, _] = panel_rect;
        let m = &v.meters[ch];
        if hit(v.rect([x, y, w - 110.0, 40.0])) {
            let title = match (ui.ms, ch) {
                (false, 0) => "LEFT LEVEL",
                (false, _) => "RIGHT LEVEL",
                (true, 0) => "MID LEVEL",
                (true, _) => "SIDE LEVEL",
            };
            heading(&mut s, v, panel_rect, title);
            let from = if ui.source_input { "INPUT" } else { "OUTPUT" };
            s.text(v.at(x + 23.0, y + 33.0), format!("{from}  /  {}", mode_name(ui)), mid, 10.0 * k, false);
        }
        // The key that opens the meter menu shows the meter type; it is lit while the menu is open.
        let opener = v.rect(OPENERS[ch]);
        if hit(key_cell(k, (opener.x, opener.y, opener.w, opener.h))) {
            key(&mut s, v, opener, &mode_name(ui), ui.menu);
            let (tip, ink) = (key_face(opener, ui.menu), if ui.menu { Color(0xff0a0c0e) } else { Color(0xffb8bfc2) });
            let (ax, dy) = (opener.right() - 11.0 * k, if ui.menu { -2.0 * k } else { 2.0 * k });
            s.fill_poly(vec![Point::new(ax - 3.5 * k, tip.y - dy), Point::new(ax + 3.5 * k, tip.y - dy), Point::new(ax, tip.y + dy)], ink, ink);
            if v.keys_active && focused_on(v, opener) {
                focus_ring(&mut s, v, opener.expanded(4.5), 5.5);
            }
        }
        if hit(dial_cell(k, panel_rect)) {
            dial(&mut s, v, panel_rect, m);
        }
        if hit(readout_cell(k, panel_rect)) {
            let number = m.readout().map_or(" --".into(), |n| format!("{n:>3}"));
            meters::draw_seven_segment(&mut s, v.rect(readout(panel_rect)), &number, lamp, false);
            meters::draw_jewel(&mut s, v.at(x + CLIP_LAMP.0, y + CLIP_LAMP.1), 5.5 * k, CLIP_RED, if m.clip { 1.0 } else { 0.0 }, LampBezel::Black);
            for bar in 0..2 {
                ladder(&mut s, v.rect(peak_bar(panel_rect, bar)), m.ladder[bar], (ui.source_input == (bar == 0)).then_some(m.hold), true);
            }
        }
    }

    // The meter menu covers the channel panels while it is open.
    if ui.menu && hit(v.rect(MENU).expanded(4.0)) {
        menu_plate(&mut s, v);
    }
    // Channels: the heading follows M/S; a mark joins the gains that move together.
    for (ch, panel_rect) in CHANNEL_PANELS.into_iter().enumerate().filter(|_| !ui.menu) {
        let [x, y, w, _] = panel_rect;
        if hit(v.rect([x, y, w, 30.0])) {
            let title = match (ui.ms, ch) {
                (false, 0) => "LEFT",
                (false, _) => "RIGHT",
                (true, 0) => "MID",
                (true, _) => "SIDE",
            };
            heading(&mut s, v, panel_rect, title);
        }
        let (input, output) = (KNOBS[ch * 2], KNOBS[ch * 2 + 1]);
        let joined = ui.comp && (ch == 0 || (ui.stereo && !ui.linked));
        let (x0, x1, cy) = (input.1 + input.3 * 1.5, output.1 - output.3 * 1.5, input.2);
        if joined && hit(v.rect([x0, cy - 10.0, x1 - x0, 20.0])) {
            let cx = (x0 + x1) * 0.5;
            s.line(v.at(x0, cy), v.at(cx - 20.0, cy), lamp.with_alpha(0.8), 1.2);
            s.line(v.at(cx + 20.0, cy), v.at(x1, cy), lamp.with_alpha(0.8), 1.2);
            s.text(v.at(cx, cy), "COMP", lamp, 10.0 * k, true);
        }
    }

    draw::set_knob_floor(panel);
    let dark = hardware::use_dark_marks("auto", panel);
    for knob in &KNOBS {
        let &(param, cx, cy, r) = knob;
        let cell = knob_cell(k, knob);
        let Some(c) = v.controls.for_param(param).filter(|_| hit(cell)) else { continue };
        // A knob that does nothing at the moment is a ghost of itself.
        let strength = if ui.lively(param) { 1.0 } else { 0.32 };
        let from = s.cmds.len();
        draw::knob_named_mode(&mut s, &v.skin.style, v.at(cx, cy), r * k, knob_angle(c.normalized()), v.skin.accent, dark, KnobMode::Lit);
        for cmd in &mut s.cmds[from..] {
            if let Cmd::Image { opacity, .. } = cmd {
                *opacity *= strength;
            }
        }
        s.text(value_window(k, knob).center(), value_text(param, c.value()), lamp.with_alpha(strength.max(0.5)), 11.0 * k, true);
        if c.focused() && v.keys_active {
            s.stroke_ellipse(Scene::ellipse_at(v.at(cx, cy), r * 1.12 * k), lamp.with_alpha(0.9), 1.4);
        }
    }

    for (param, rect, label) in TOGGLES {
        let r = v.rect(rect);
        let Some(c) = v.controls.for_param(param).filter(|_| hit(key_cell(k, (r.x, r.y, r.w, r.h)))) else { continue };
        let (on, down) = (c.is_on(), c.pressed());
        meters::draw_lit_key(&mut s, r, "", on, lamp, down);
        let face = r.reduced(0.6, 0.6).translated(0.0, if down { 0.8 } else { 0.0 });
        s.text(face.center(), label, if on { lamp.darker(0.78) } else { Color(0xffe2e6e3).with_alpha(0.85) }, 10.0 * k, true);
        if c.focused() && v.keys_active {
            focus_ring(&mut s, v, r.expanded(3.0), 4.5);
        }
        if !ui.lively(param) {
            // The header keys sit on the window plate, the others on a panel.
            dim(&mut s, r.expanded(4.0), if rect[1] < 60.0 { v.window() } else { panel });
        }
    }

    for (i, bank) in BANKS.iter().enumerate() {
        if (bank.show == Show::Menu && !ui.menu) || !hit(bank_cell(k, bank)) {
            continue;
        }
        if bank.show == Show::Cycle {
            let name = if bank.param == idx::TYPE { "MODEL" } else { "PAD" };
            cycle_button(&mut s, v, bank.rect, name, bank.keys.get(ui.selected[i]).map_or("", |key| key.0), bank.keys.len(), ui.selected[i]);
        } else {
            // Unlit keys first, so the lit key's light lies over its neighbours.
            for lit in [false, true] {
                for (j, ([x, y, w, h], name)) in bank.key_rects(k).zip(bank.keys).enumerate() {
                    if (j == ui.selected[i]) == lit {
                        key(&mut s, v, Rect::new(x, y, w, h), name.0, lit);
                    }
                }
            }
        }
        if bank.show != Show::Cycle && v.keys_active && focused_on(v, v.rect(bank.rect)) {
            focus_ring(&mut s, v, v.rect(bank.rect).expanded(4.5), 5.5);
        }
        if !ui.lively(bank.param) {
            dim(&mut s, v.rect(bank.rect).expanded(4.0), panel);
        }
    }

    // The engine button: Off, Standard, Circuit or HQ, in place of 1.3.0's Modeled and engine keys.
    let engine = v.rect(ENGINE_BUTTON);
    if hit(key_cell(k, (engine.x, engine.y, engine.w, engine.h))) {
        cycle_button(&mut s, v, ENGINE_BUTTON, "ENGINE", &ENGINES[ui.engine].to_uppercase(), ENGINES.len(), ui.engine);
        if !ui.lively(idx::ENGINE) {
            dim(&mut s, engine.expanded(4.0), panel);
        }
    }

    let status = v.rect([STATUS.0 - 2.0, STATUS.1 - 8.0, 186.0, 16.0]);
    if hit(status) {
        let adaa = if ui.adaa() { " ADAA" } else { "" };
        let line = format!("{} {}x{adaa}  /  {:.1} kHz", ui.engine_name().to_uppercase(), ui.factor, ui.rate as f32 / 10.0);
        s.text(v.at(STATUS.0, STATUS.1), line, ink.mix(mid, 0.5), 10.0 * k, false);
    }
    dl.append(s);
}
