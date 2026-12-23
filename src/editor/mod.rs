//! OpenPreamp's editor: the layout, controls and behaviour of 1.3.0's window
//! (`Source/OpenPreampPlugin/PluginEditor.cpp`), drawn with GoodLookin DRI: shaded plates, lit
//! knobs, lit keys and calibrated needle meters. The look follows the preamp model, from the same
//! table as 1.3.0 (`Designs/OpenPreampLooks.csv`).
//!
//! Where 1.3.0 opened a pop-up for a choice: the model and the pad are buttons that step through
//! their choices, the engine, oversampling and meter source are rows of keys, and the meter
//! settings (type, weighting, RMS +3, Legacy Peak/RMS) are a menu that opens over the two channel
//! panels and goes away again. Every control lives in the SDK's [`ControlSet`] (drag, wheel,
//! keyboard, typed values, the host's menu, screen readers); the rows and buttons take their
//! clicks here, because their keys are as wide as their words.

mod paint;
mod raster;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use openplugin::core::editor::{AccessAction, AccessNode, AccessRange, DamageRect, DamageTracker, Gesture, Key, Modifiers, ParamMenu, ParamMenuAction, SizeRange, TextEdit, Tooltip};
use openplugin::core::{Editor, EditorHost, EditorState, Frame};
use openplugin::dri::goodlookindri::color::Color;
use openplugin::dri::goodlookindri::design::{find_faceplate, Faceplate};
use openplugin::dri::goodlookindri::looks::LookTable;
use openplugin::dri::{Area, Control, ControlKind, ControlSet, DoubleClick};

use crate::dsp::meter;
use crate::params::{idx, COUNT, PARAMS, TYPE_OFF};

/// The window at its opening size, in points; every position below is in these units.
pub const W: f32 = 1000.0;
pub const H: f32 = 740.0;
/// The smallest size keeps the smallest text (10 points here) at 8 points.
const MIN_SIZE: (u32, u32) = (800, 592);
const MAX_SIZE: (u32, u32) = (1500, 1110);

pub const INPUT: usize = 0;
pub const OUTPUT: usize = 1;
const SILENT_DB: f32 = -99.0;

// ---- what the engine shows its editor ----------------------------------------------------------

/// Written by the audio thread and read by the editor, through atomics only.
pub struct Shared {
    /// Sample peak per bus and channel since the editor last took it, as `f32` bits.
    peak: [[AtomicU32; 2]; 2],
    /// The meter detector's level per bus and channel after the last block, dB, as `f32` bits.
    level: [[AtomicU32; 2]; 2],
    factor: AtomicU32,
    /// The session rate, Hz, as `f32` bits.
    rate: AtomicU32,
    channels: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        let silent = || AtomicU32::new(SILENT_DB.to_bits());
        Self { peak: Default::default(), level: [[silent(), silent()], [silent(), silent()]], factor: AtomicU32::new(1), rate: AtomicU32::new(48000f32.to_bits()), channels: AtomicU32::new(2) }
    }
}

impl Shared {
    /// One block of one bus ([`INPUT`] or [`OUTPUT`]). Audio thread: no lock, no allocation.
    pub fn note(&self, bus: usize, peak: [f32; 2], level_db: [f32; 2]) {
        let (Some(peaks), Some(levels)) = (self.peak.get(bus), self.level.get(bus)) else { return };
        for ch in 0..2 {
            // An infinite sample is a clip like any other; the bits of positive floats order as
            // the floats do, so the largest peak since the editor last looked is one `fetch_max`.
            let p = peak[ch].min(f32::MAX);
            if p > 0.0 && !peak[ch].is_nan() {
                peaks[ch].fetch_max(p.to_bits(), Ordering::Relaxed);
            }
            levels[ch].store(level_db[ch].to_bits(), Ordering::Relaxed);
        }
    }

    /// The oversampling factor in use, the session rate and the channel count. Audio thread.
    pub fn set_engine(&self, factor: usize, rate: f64, channels: usize) {
        self.factor.store(factor as u32, Ordering::Relaxed);
        self.rate.store((rate as f32).to_bits(), Ordering::Relaxed);
        self.channels.store(channels as u32, Ordering::Relaxed);
    }

    fn take_peak(&self, bus: usize, ch: usize) -> f32 {
        f32::from_bits(self.peak[bus][ch].swap(0, Ordering::Relaxed))
    }

    fn level(&self, bus: usize, ch: usize) -> f32 {
        f32::from_bits(self.level[bus][ch].load(Ordering::Relaxed))
    }
}

// ---- looks -------------------------------------------------------------------------------------

/// How one preamp model dresses the window.
pub struct Skin {
    /// The window's plate.
    pub window: &'static Faceplate,
    /// The plate of the panels on it.
    pub plate: &'static Faceplate,
    pub accent: Color,
    /// Knob style code.
    pub style: String,
}

/// One skin per `preampType` choice, from 1.3.0's look table.
fn skins() -> Vec<Skin> {
    let mut table = LookTable::default();
    table.from_csv(include_str!("../../Designs/OpenPreampLooks.csv"));
    let fallback = find_faceplate("Marine").or_else(|| openplugin::dri::goodlookindri::design::FACEPLATES.first());
    PARAMS[idx::TYPE]
        .choices
        .iter()
        .filter_map(|choice| {
            let look = table.find("preampType", choice);
            let window = look.and_then(|l| find_faceplate(&l.faceplate)).or(fallback)?;
            let plate = look.and_then(|l| find_faceplate(&l.plate)).unwrap_or(window);
            let accent = look.and_then(|l| Color::from_hex(&l.colour)).unwrap_or(Color(0xffa32323));
            let style = look.map(|l| l.style.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "A".into());
            Some(Skin { window, plate, accent, style })
        })
        .collect()
}

// ---- controls ----------------------------------------------------------------------------------

/// A knob: parameter, centre and radius.
pub const KNOBS: [(usize, f32, f32, f32); 7] = [
    (idx::INPUT, 146.0, 432.0, 50.0),
    (idx::OUTPUT, 362.0, 432.0, 50.0),
    (idx::INPUT_R, 638.0, 432.0, 50.0),
    (idx::OUTPUT_R, 854.0, 432.0, 50.0),
    (idx::HIGH_PASS, 94.0, 634.0, 28.0),
    (idx::LOW_PASS, 222.0, 634.0, 28.0),
    (idx::MONO_FREQ, 465.0, 634.0, 28.0),
];

/// A lit key that toggles a parameter: parameter, rectangle, legend. RMS +3 is in the meter menu.
pub const TOGGLES: [(usize, [f32; 4], &str); 7] = [
    (idx::MS, [313.0, 14.0, 110.0, 26.0], "MS MODE"),
    (idx::LINK, [433.0, 14.0, 80.0, 26.0], "L/R LINK"),
    (idx::GAIN_COMPENSATION, [523.0, 14.0, 164.0, 26.0], "GAIN COMPENSATION"),
    (idx::METER_AES, [424.0, 402.0, 84.0, 30.0], "RMS +3"),
    (idx::CUTS, [290.0, 620.0, 66.0, 28.0], "CUTS"),
    (idx::MONO, [530.0, 620.0, 54.0, 28.0], "ON"),
    (idx::BYPASS, [906.0, 549.0, 64.0, 22.0], "BYPASS"),
];

/// The meter menu: the meter type, the weighting, RMS +3 and the Legacy Peak/RMS choice. It
/// opens over the two channel panels from the key in either meter panel and goes away again.
pub const MENU: [f32; 4] = [16.0, 310.0, 968.0, 214.0];
/// The key in each meter panel that opens the menu. It shows the meter type.
pub const OPENERS: [[f32; 4]; 2] = [[262.0, 74.0, 110.0, 22.0], [754.0, 74.0, 110.0, 22.0]];
/// The key that closes the menu.
pub const DONE: [f32; 4] = [906.0, 320.0, 64.0, 24.0];
const OPENER_TIP: &str = "Meter type and settings. Click to open them over the channel panels; the arrow keys change the type.";

/// How the choices of a parameter are shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    /// A row of keys, one per choice.
    Row,
    /// One button that steps to the next choice on every click (Shift-click: the one before).
    Cycle,
    /// A row of keys in the meter menu, there only while the menu is open.
    Menu,
}

/// The choices of a parameter: each key is a legend, the value it sets and its share of the
/// width. Rows are in the parameter's own order, so the arrow keys move along them; a cycle
/// button steps in the order listed.
pub struct Bank {
    pub param: usize,
    pub rect: [f32; 4],
    pub keys: &'static [(&'static str, f32, f32)],
    pub tip: &'static str,
    pub show: Show,
}

const SOURCE_KEYS: &[(&str, f32, f32)] = &[("IN", 0.0, 1.0), ("OUT", 1.0, 1.2)];
const SOURCE_TIP: &str = "Meters read the input or the output. Both meters follow it.";

/// The engine button: whether the preamp runs and how, in one button. Its four states are the
/// ones the status line names; a click steps through them in this order.
pub const ENGINE_BUTTON: [f32; 4] = [856.0, 590.0, 114.0, 44.0];
pub const ENGINES: [&str; 4] = ["Off", "Standard", "Circuit", "HQ"];
const ENGINE_TIP: &str = "Engine: Off, Standard (the static model), Circuit (the reduced circuit model) or HQ (the full circuit solver). Click for the next, Shift-click for the one before.";

pub static BANKS: [Bank; 8] = [
    Bank { param: idx::METER_SOURCE, rect: [380.0, 74.0, 100.0, 22.0], keys: SOURCE_KEYS, tip: SOURCE_TIP, show: Show::Row },
    Bank { param: idx::METER_SOURCE, rect: [872.0, 74.0, 100.0, 22.0], keys: SOURCE_KEYS, tip: SOURCE_TIP, show: Show::Row },
    Bank {
        param: idx::METER_TYPE,
        rect: [110.0, 354.0, 860.0, 30.0],
        keys: &[("LEGACY", 0.0, 50.0), ("VU", 1.0, 34.0), ("RMS", 2.0, 36.0), ("K-12", 3.0, 38.0), ("K-14", 4.0, 38.0), ("K-20", 5.0, 38.0), ("DIN", 6.0, 36.0), ("NORDIC", 7.0, 50.0), ("BBC", 8.0, 36.0), ("EBU", 9.0, 36.0), ("PEAK", 10.0, 40.0)],
        tip: "Meter type: VU, RMS, K-12/14/20, DIN, Nordic, BBC, EBU or sample peak. Legacy follows the Peak/RMS keys below. Peak bars and clip lamps are never weighted.",
        show: Show::Menu,
    },
    Bank {
        param: idx::METER_WEIGHTING,
        rect: [110.0, 402.0, 300.0, 30.0],
        keys: &[("OFF", 0.0, 1.3), ("A", 1.0, 1.0), ("B", 2.0, 1.0), ("C", 3.0, 1.0), ("D", 4.0, 1.0), ("K", 5.0, 1.0)],
        tip: "Weighting of the RMS meters only: none, A, B, C, D or K. The audio is not filtered.",
        show: Show::Menu,
    },
    Bank { param: idx::METER_MODE, rect: [110.0, 450.0, 170.0, 30.0], keys: &[("PEAK", 0.0, 1.0), ("RMS", 1.0, 1.0)], tip: "The original Peak/RMS meter choice, used while the meter type is Legacy.", show: Show::Menu },
    Bank {
        param: idx::TYPE,
        rect: [642.0, 590.0, 106.0, 44.0],
        // 1.3.0's order: Off first, then the models.
        keys: &[("OFF", 3.0, 1.0), ("BRIT", 0.0, 1.0), ("N-TYPE", 1.0, 1.0), ("FSF", 2.0, 1.0), ("A-TYPE", 4.0, 1.0)],
        tip: "Preamp model, shared by both channels. Click for the next model, Shift-click for the one before.",
        show: Show::Cycle,
    },
    Bank {
        param: idx::PAD,
        rect: [756.0, 590.0, 92.0, 44.0],
        keys: &[("-20 dB", 0.0, 1.0), ("UNITY", 1.0, 1.0), ("+10 dB", 2.0, 1.0)],
        tip: "Input pad, shared: -20 dB, unity or +10 dB. Click for the next, Shift-click for the one before.",
        show: Show::Cycle,
    },
    Bank { param: idx::OVERSAMPLING, rect: [852.0, 652.0, 118.0, 24.0], keys: &[("1x", 1.0, 1.0), ("2x", 2.0, 1.0), ("4x", 3.0, 1.0)], tip: "Oversampling of the preamp: 1x, 2x or 4x. The reported latency is the same at every setting.", show: Show::Row },
];

impl Bank {
    /// The rectangle of each key, at scale `k`.
    pub fn key_rects(&self, k: f32) -> impl Iterator<Item = [f32; 4]> + '_ {
        const GAP: f32 = 3.0;
        let [x, y, w, h] = self.rect;
        let total: f32 = self.keys.iter().map(|key| key.2).sum();
        let unit = (w - GAP * (self.keys.len() - 1) as f32) / total;
        let mut at = x;
        self.keys.iter().map(move |key| {
            let r = [at * k, y * k, key.2 * unit * k, h * k];
            at += key.2 * unit + GAP;
            r
        })
    }
}

fn tooltip_for(param: usize) -> &'static str {
    match param {
        idx::INPUT => "Left / Mid input gain. Double-click for 0 dB.",
        idx::INPUT_R => "Right / Side input gain. Double-click for 0 dB.",
        idx::OUTPUT => "Left / Mid output trim. Double-click for 0 dB.",
        idx::OUTPUT_R => "Right / Side output trim. Double-click for 0 dB.",
        idx::HIGH_PASS => "High-pass cutoff of the input cuts, 12 dB per octave. Double-click for 20 Hz.",
        idx::LOW_PASS => "Low-pass cutoff of the input cuts, 12 dB per octave. Double-click for 20 kHz.",
        idx::MONO_FREQ => "Side high-pass cutoff, 20 to 500 Hz. Mid is unchanged. Double-click for 20 Hz.",
        idx::MS => "Off: left and right. On: Mid/Side is encoded before the preamps and decoded after the output trims. Link is off in M/S.",
        idx::LINK => "Both channels follow the left gains. The right settings return when unlinked. Not available in M/S.",
        idx::GAIN_COMPENSATION => "INPUT and OUTPUT move inversely in dB, so drive changes without a level change. Both values are saved and automate as usual.",
        idx::METER_AES => "Adds 3.01 dB to the RMS reading so a full-scale sine reads 0 dBFS. The K scales always read that way.",
        idx::CUTS => "The input cuts: a 12 dB per octave high-pass and low-pass at the session rate, shared by both channels.",
        idx::MONO => "Mono maker: a 6 dB per octave high-pass on Side only, before the preamp, to narrow the bass.",
        idx::BYPASS => "Bypasses the cuts and the preamp. Output trims and meters stay active.",
        _ => "",
    }
}

/// The channel gains: the meter menu covers them while it is open.
fn under_the_menu(param: usize) -> bool {
    matches!(param, idx::INPUT | idx::OUTPUT | idx::INPUT_R | idx::OUTPUT_R)
}

/// The controls on show at scale `k`, in the registry that handles their gestures: with the meter
/// menu open its keys take the place of the channel knobs it covers. The rows and buttons are
/// key banks to the registry (keyboard, wheel, screen reader); their clicks are taken here.
fn controls_for(host: EditorHost, k: f32, menu: bool) -> ControlSet {
    let mut set = ControlSet::new(host).with_double_click(DoubleClick::Reset);
    let bank = |[x, y, w, h]: [f32; 4], param: usize, tip: &str| Control::key_bank(Area::rect(x * k, y * k, w * k, h * k), param, &PARAMS[param], false).tooltip(tip);
    for (param, cx, cy, r) in KNOBS {
        if !(menu && under_the_menu(param)) {
            set.add(Control::knob(Area::circle(cx * k, cy * k, r * 1.1 * k), param, &PARAMS[param]).drag_range(200.0 * k).tooltip(tooltip_for(param)));
        }
    }
    for (param, [x, y, w, h], _) in TOGGLES {
        if menu || param != idx::METER_AES {
            set.add(Control::toggle(Area::rect(x * k, y * k, w * k, h * k), param, &PARAMS[param]).tooltip(tooltip_for(param)));
        }
    }
    for b in BANKS.iter().filter(|b| menu || b.show != Show::Menu) {
        set.add(bank(b.rect, b.param, b.tip));
    }
    // To the registry the engine button is the engine's choice; its clicks and keys are taken here.
    set.add(bank(ENGINE_BUTTON, idx::ENGINE, ENGINE_TIP));
    for opener in OPENERS {
        set.add(bank(opener, idx::METER_TYPE, OPENER_TIP));
    }
    set
}

// ---- values and the gain pairing ---------------------------------------------------------------

/// The parameter values the editor shows: what the host last reported or the editor last sent.
struct Values {
    v: [Cell<f32>; COUNT],
    /// Parameters the gesture sink changed since the editor last looked, as bits.
    dirty: Cell<u32>,
    /// The partner parameter whose gesture a gain knob opened (gain compensation).
    paired: Cell<Option<usize>>,
}

impl Values {
    fn get(&self, i: usize) -> f32 {
        self.v[i].get()
    }
    fn on(&self, i: usize) -> bool {
        self.get(i) > 0.5
    }
    fn set(&self, i: usize, value: f32) {
        if let Some(cell) = self.v.get(i) {
            cell.set(PARAMS[i].clamp(value));
            self.dirty.set(self.dirty.get() | 1 << i);
        }
    }
}

/// The gain that moves inversely with `param` while gain compensation is on.
fn partner(param: usize) -> Option<usize> {
    match param {
        idx::INPUT => Some(idx::OUTPUT),
        idx::OUTPUT => Some(idx::INPUT),
        idx::INPUT_R => Some(idx::OUTPUT_R),
        idx::OUTPUT_R => Some(idx::INPUT_R),
        _ => None,
    }
}

/// The host the controls talk to: every gesture goes on to the real host, the values are kept, and
/// with gain compensation on a gain's partner moves the other way inside the same gesture (1.3.0's
/// `pair`): the partner is clamped to its range and the moved gain gives back what did not fit.
fn paired_host(real: EditorHost, values: Rc<Values>) -> EditorHost {
    let (resize, menu) = (real.clone(), real.clone());
    EditorHost::new(move |gesture| match gesture {
        Gesture::Begin(i) => {
            real.begin(i as usize);
            if let Some(t) = partner(i as usize).filter(|_| values.on(idx::GAIN_COMPENSATION)) {
                real.begin(t);
                values.paired.set(Some(t));
            }
        }
        Gesture::Perform(i, mut value) => {
            let i = i as usize;
            if let Some(t) = values.paired.get().filter(|&t| partner(i) == Some(t)) {
                let (before, old) = (values.get(i), values.get(t));
                let next = PARAMS[t].clamp(old - (value - before));
                real.perform(t, next);
                values.set(t, next);
                value = PARAMS[i].clamp(before + old - next);
            }
            real.perform(i, value);
            values.set(i, value);
        }
        Gesture::End(i) => {
            if let Some(t) = values.paired.take() {
                real.end(t);
            }
            real.end(i as usize);
        }
        _ => {}
    })
    .with_resize(move |w, h| resize.request_resize(&size_range(), w, h))
    .with_context_menu(move |param, x, y| menu.context_menu(param as usize, x as f32, y as f32))
}

fn size_range() -> SizeRange {
    SizeRange::between(MIN_SIZE, MAX_SIZE).with_aspect(W as u32, H as u32)
}

// ---- what the settings mean for the window -----------------------------------------------------

/// Everything outside the knobs that decides what is drawn. A change repaints the window's parts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ui {
    pub model: usize,
    pub stereo: bool,
    pub ms: bool,
    pub linked: bool,
    pub bypass: bool,
    /// The preamp is processing: not bypassed and not Off.
    pub active: bool,
    /// The engine button's state, a position in [`ENGINES`]: Off is the model's Off, Standard is
    /// Modeled off, Circuit and HQ are Modeled on with that engine.
    pub engine: usize,
    /// The meter type is Legacy, so the Peak/RMS keys decide.
    pub legacy_meter: bool,
    pub source_input: bool,
    /// Detector mode (`dsp::meter`).
    pub mode: usize,
    pub weight: usize,
    pub aes: bool,
    pub comp: bool,
    pub cuts: bool,
    pub mono: bool,
    /// The meter menu is open.
    pub menu: bool,
    pub factor: usize,
    /// Rate the preamp runs at, in tenths of a kilohertz.
    pub rate: u32,
    /// The lit key of each bank.
    pub selected: [usize; BANKS.len()],
}

impl Ui {
    fn of(values: &Values, shared: Option<&Shared>, menu: bool) -> Self {
        let choice = |i: usize| values.get(i).round().max(0.0) as usize;
        let (factor, rate, channels) = shared.map_or((1, 48000.0, 2), |s| (s.factor.load(Ordering::Relaxed) as usize, f32::from_bits(s.rate.load(Ordering::Relaxed)), s.channels.load(Ordering::Relaxed)));
        let stereo = channels == 2;
        let ms = values.on(idx::MS) && stereo;
        let bypass = values.on(idx::BYPASS);
        let model = choice(idx::TYPE);
        let mut selected = [0; BANKS.len()];
        for (slot, bank) in selected.iter_mut().zip(&BANKS) {
            // Oversampling at Legacy lights the factor in use.
            let value = match (bank.param, choice(bank.param)) {
                (idx::OVERSAMPLING, 0) => factor.trailing_zeros() as usize + 1,
                (_, value) => value,
            };
            *slot = bank.keys.iter().position(|key| key.1 as usize == value).unwrap_or(usize::MAX);
        }
        Self {
            model,
            stereo,
            ms,
            linked: values.on(idx::LINK) && stereo && !ms,
            bypass,
            active: !bypass && model != TYPE_OFF,
            engine: match (model == TYPE_OFF, values.on(idx::CIRCUIT), choice(idx::ENGINE) == 1) {
                (true, ..) => 0,
                (_, false, _) => 1,
                (_, _, true) => 2,
                _ => 3,
            },
            legacy_meter: choice(idx::METER_TYPE) == 0,
            source_input: !values.on(idx::METER_SOURCE),
            mode: crate::meter_mode_for(choice(idx::METER_TYPE), choice(idx::METER_MODE)),
            weight: choice(idx::METER_WEIGHTING),
            aes: values.on(idx::METER_AES),
            comp: values.on(idx::GAIN_COMPENSATION),
            cuts: values.on(idx::CUTS),
            mono: values.on(idx::MONO),
            menu,
            factor,
            rate: (rate * factor as f32 / 100.0).round() as u32,
            selected,
        }
    }

    /// The control answers the mouse (1.3.0's `setEnabled`).
    pub fn enabled(&self, param: usize) -> bool {
        match param {
            idx::INPUT_R | idx::OUTPUT_R => self.stereo && !self.linked,
            idx::LINK => self.stereo && !self.ms,
            idx::MS | idx::MONO | idx::MONO_FREQ => self.stereo,
            idx::METER_MODE => self.legacy_meter,
            idx::METER_WEIGHTING => meter::is_rms(self.mode),
            idx::METER_AES => self.mode == meter::RMS,
            _ => true,
        }
    }

    /// The control is drawn at full strength (1.3.0's `setActive`): it acts on the sound now.
    pub fn lively(&self, param: usize) -> bool {
        self.enabled(param)
            && match param {
                idx::INPUT | idx::INPUT_R | idx::PAD | idx::TYPE => !self.bypass,
                idx::HIGH_PASS | idx::LOW_PASS => self.cuts && !self.bypass,
                idx::MONO_FREQ => self.mono && !self.bypass,
                idx::OVERSAMPLING => self.active,
                idx::ENGINE => !self.bypass,
                _ => true,
            }
    }

    pub fn engine_name(&self) -> &'static str {
        if self.bypass { ENGINES[0] } else { ENGINES[self.engine] }
    }

    /// The Standard and Circuit models run antialiased at every rate; the HQ netlists have none.
    pub fn adaa(&self) -> bool {
        self.active && self.engine_name() != "HQ"
    }
}

// ---- meters ------------------------------------------------------------------------------------

/// Reference level of a meter mode, dBFS (1.3.0's `reference`).
pub fn reference(mode: usize) -> f32 {
    match mode {
        meter::K12 => -12.0,
        4 => -14.0,
        meter::K20 => -20.0,
        _ => -18.0,
    }
}

/// The scale of a meter mode: (lowest, highest) mark relative to the reference, and whether the
/// scale is linear in dB (the others follow the VU law).
pub fn scale(mode: usize) -> (f32, f32, bool) {
    match mode {
        meter::K12..=meter::K20 => (-40.0, -reference(mode), true),
        meter::DIN => (-50.0, 5.0, true),
        meter::NORDIC => (-36.0, 6.0, true),
        m if m >= meter::BBC => (-12.0, 12.0, true),
        _ => (-20.0, 3.0, false),
    }
}

/// Where a level relative to the reference sits on the scale, 0 to 1.
pub fn scale_position(mode: usize, relative_db: f32) -> f32 {
    let (low, high, linear) = scale(mode);
    if linear {
        ((relative_db - low) / (high - low)).clamp(0.0, 1.0)
    } else {
        (10f32.powf(relative_db / 20.0) * 0.7079).clamp(0.0, 1.0)
    }
}

fn to_db(amplitude: f32) -> f32 {
    if amplitude > 1.0e-5 && amplitude.is_finite() { 20.0 * amplitude.log10() } else { SILENT_DB }
}

/// What a meter panel shows: the needle in 2000ths of the scale, then the lit segments of the two
/// bars, the hold segment, the readout and the clip lamp.
type Picture = (i32, [u32; 2], Option<i32>, bool);

/// One channel's meter panel: what it shows and the falling bars it keeps (1.3.0's `MeterPanel`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MeterView {
    /// The input and the output peak bars, dB, falling 24 dB a second.
    pub ladder: [f32; 2],
    /// Peak hold of the metered bus: 1.5 s, then 12 dB a second.
    pub hold: f32,
    hold_timer: f32,
    pub clip: bool,
    /// The detector's level on the metered bus, dBFS.
    pub level: f32,
    readout: Option<i32>,
    readout_timer: f32,
    readout_mode: usize,
}

impl Default for MeterView {
    fn default() -> Self {
        Self { ladder: [SILENT_DB; 2], hold: SILENT_DB, hold_timer: 0.0, clip: false, level: SILENT_DB, readout: None, readout_timer: 0.0, readout_mode: meter::PEAK }
    }
}

impl MeterView {
    fn step(&mut self, peaks: [f32; 2], level: f32, source: usize, mode: usize, dt: f32) {
        for (bar, peak) in self.ladder.iter_mut().zip(peaks) {
            let db = to_db(peak);
            *bar = if db >= *bar { db } else { db.max(*bar - 24.0 * dt) };
        }
        self.clip |= peaks[source] >= 0.999;
        let db = to_db(peaks[source]);
        if db >= self.hold {
            self.hold = db;
            self.hold_timer = 1.5;
        } else {
            self.hold_timer -= dt;
            if self.hold_timer <= 0.0 {
                self.hold = (self.hold - 12.0 * dt).max(SILENT_DB);
            }
        }
        self.level = if level.is_finite() { level } else { SILENT_DB };
        let next = (self.level > -90.0).then(|| self.level.round() as i32);
        let slow_readout = mode == meter::VU || mode >= meter::DIN;
        self.readout_timer = (self.readout_timer - dt).max(0.0);
        if !slow_readout || self.readout_mode != mode || (self.readout_timer == 0.0 && self.readout != next) {
            self.readout = next;
            self.readout_timer = 1.0 / 3.0;
            self.readout_mode = mode;
        }
    }

    /// The number in the readout: whole decibels, or `None` for silence.
    pub fn readout(&self) -> Option<i32> {
        self.readout
    }

    /// What the needle and the lamps show, coarse enough that an unchanged picture is not repainted.
    fn picture(&self, mode: usize, source_input: bool) -> Picture {
        let needle = (scale_position(mode, self.level - reference(mode)) * 2000.0).round() as i32;
        let bars = std::array::from_fn(|bar| paint::ladder_lights(self.ladder[bar], (source_input == (bar == 0)).then_some(self.hold)));
        (needle, bars, self.readout(), self.clip)
    }
}

/// Damage for the canvas, which replays the whole moving scene once per rectangle: rectangles that
/// lie close together (the two dials and their readouts) cost less as one.
fn merged(rects: &[DamageRect]) -> Vec<DamageRect> {
    let mut out = rects.to_vec();
    'again: loop {
        for i in 0..out.len() {
            for j in i + 1..out.len() {
                let both = out[i].union(&out[j]);
                if both.w * both.h <= 1.25 * (out[i].w * out[i].h + out[j].w * out[j].h) {
                    out[i] = both;
                    out.swap_remove(j);
                    continue 'again;
                }
            }
        }
        return out;
    }
}

/// The two meter panels: x, y, width, height.
pub const METER_PANELS: [[f32; 4]; 2] = [[16.0, 64.0, 476.0, 234.0], [508.0, 64.0, 476.0, 234.0]];
/// The clip lamp's centre in a meter panel.
pub const CLIP_LAMP: (f32, f32) = (454.0, 66.0);

// ---- the editor --------------------------------------------------------------------------------

pub struct OpenPreampEditor {
    host: EditorHost,
    values: Rc<Values>,
    controls: ControlSet,
    modifiers: Modifiers,
    keys_active: bool,
    /// The meter menu is open.
    menu: bool,
    /// The model the preamp last ran: what the engine button brings back from Off.
    last_model: usize,
    shared: Option<Arc<Shared>>,
    size: (u32, u32),
    canvas: raster::Canvas,
    damage: DamageTracker,
    skins: Vec<Skin>,
    meters: [MeterView; 2],
    ui: Ui,
    /// The state and the meter pictures of the last frame accounted for.
    seen: Option<(Ui, [Picture; 2])>,
}

/// [`openplugin::core::EditorFactory`] for every format.
pub fn make_editor(host: EditorHost) -> Option<Box<dyn Editor>> {
    Some(Box::new(OpenPreampEditor::new(host)))
}

impl OpenPreampEditor {
    pub fn new(host: EditorHost) -> Self {
        let values = Rc::new(Values { v: std::array::from_fn(|i| Cell::new(PARAMS[i].default)), dirty: Cell::new(0), paired: Cell::new(None) });
        let host = paired_host(host, values.clone());
        let ui = Ui::of(&values, None, false);
        let mut editor = Self {
            controls: controls_for(host.clone(), 1.0, false),
            host,
            values,
            modifiers: Modifiers::NONE,
            keys_active: true,
            menu: false,
            last_model: PARAMS[idx::TYPE].default as usize,
            shared: None,
            size: (W as u32, H as u32),
            canvas: raster::Canvas::new(W, H),
            damage: DamageTracker::new(),
            skins: skins(),
            meters: Default::default(),
            ui,
            seen: None,
        };
        editor.sync_controls(u32::MAX);
        editor
    }

    fn k(&self) -> f32 {
        self.size.0 as f32 / W
    }

    /// Gives the registry the values of the parameters in `bits`.
    fn sync_controls(&mut self, bits: u32) {
        for i in (0..COUNT).filter(|i| bits & 1 << i != 0) {
            self.controls.param_changed(i, self.values.get(i));
        }
    }

    /// After anything the user did: the registry learns what the gain pairing changed, and the
    /// rules for what answers next follow the new values without waiting for a frame.
    fn after_input(&mut self) {
        let dirty = self.values.dirty.replace(0);
        self.sync_controls(dirty);
        self.follow_values();
    }

    /// The rules and the remembered model follow the parameter values as they are now.
    fn follow_values(&mut self) {
        self.ui = Ui::of(&self.values, self.shared.as_deref(), self.menu);
        if self.ui.model != TYPE_OFF {
            self.last_model = self.ui.model;
        }
    }

    /// Steps the engine button: Off, Standard, Circuit, HQ and round again, or the other way.
    fn step_engine(&mut self, back: bool) {
        self.set_engine((self.ui.engine + if back { ENGINES.len() - 1 } else { 1 }) % ENGINES.len());
    }

    /// Puts the preamp in one of the engine button's states with ordinary parameter gestures, only
    /// for the parameters that have to move: Off is the model's Off; the others set Modeled and
    /// the engine, and bring the last model back if the preamp was off.
    fn set_engine(&mut self, state: usize) {
        let send = |param: usize, value: f32| {
            if self.values.get(param) != value {
                self.host.set(param, value);
            }
        };
        let on = |yes: bool| f32::from(u8::from(yes));
        if state == 0 {
            send(idx::TYPE, TYPE_OFF as f32);
        } else {
            send(idx::CIRCUIT, on(state > 1));
            if state > 1 {
                send(idx::ENGINE, on(state == 2));
            }
            if self.ui.model == TYPE_OFF {
                send(idx::TYPE, self.last_model as f32);
            }
        }
        self.after_input();
    }

    /// The registry's id of the engine button.
    fn engine_id(&self) -> Option<usize> {
        self.control_on(ENGINE_BUTTON)
    }

    /// The bank under a point and the key the click asks for: the key of a row, the next choice
    /// of a cycle button (the one before with Shift).
    fn bank_at(&self, x: f32, y: f32) -> Option<(&'static Bank, usize)> {
        let k = self.k();
        let inside = |[kx, ky, kw, kh]: [f32; 4]| x >= kx && x < kx + kw && y >= ky && y < ky + kh;
        BANKS.iter().enumerate().filter(|(_, bank)| self.menu || bank.show != Show::Menu).find_map(|(i, bank)| {
            if bank.show != Show::Cycle {
                return bank.key_rects(k).position(inside).map(|key| (bank, key));
            }
            let (n, now) = (bank.keys.len(), self.ui.selected[i].min(bank.keys.len() - 1));
            inside(bank.rect.map(|v| v * k)).then_some((bank, if self.modifiers.shift { (now + n - 1) % n } else { (now + 1) % n }))
        })
    }

    /// The registry's control on a rectangle of the layout (a bank or a menu key).
    fn control_on(&self, [x, y, ..]: [f32; 4]) -> Option<usize> {
        let k = self.k();
        self.controls.iter().position(|c| (c.area.bounds().0 - x * k).abs() < 0.5 && (c.area.bounds().1 - y * k).abs() < 0.5)
    }

    /// The focused control is one of the keys that open the meter menu.
    fn opener_focused(&self) -> bool {
        self.controls.focused().is_some_and(|id| OPENERS.iter().any(|r| self.control_on(*r) == Some(id)))
    }

    /// The registry for the current size and menu state. The values carry over without a gesture.
    fn rebuild_controls(&mut self, focus: Option<usize>) {
        self.controls = controls_for(self.host.clone(), self.k(), self.menu);
        self.controls.set_modifiers(self.modifiers);
        self.controls.set_focus(focus);
        self.sync_controls(u32::MAX);
    }

    /// Opens or closes the meter menu. The keyboard goes to the menu's first row, and back to the
    /// key that opens it.
    fn set_menu(&mut self, open: bool) {
        if self.menu != open {
            self.menu = open;
            self.rebuild_controls(None);
            let focus = self.control_on(if open { BANKS[2].rect } else { OPENERS[0] });
            self.controls.set_focus(focus);
            self.after_input();
        }
    }

    /// The parameter of the registry control under a point.
    fn control_at(&self, x: f32, y: f32) -> Option<usize> {
        self.controls.iter().rev().find(|c| c.area.contains(x, y)).map(|c| c.param)
    }

    fn focused_param(&self) -> Option<usize> {
        self.controls.focused().and_then(|id| self.controls.get(id)).map(|c| c.param)
    }

    /// The rectangle a control's drawing can change.
    fn reach(&self, c: &Control) -> DamageRect {
        let k = self.k();
        let cell = match KNOBS.iter().find(|knob| knob.0 == c.param) {
            Some(knob) => paint::knob_cell(k, knob),
            None => paint::key_cell(k, c.area.bounds()),
        };
        DamageRect::new(cell.x, cell.y, cell.w, cell.h)
    }

    /// The two layers as scenes, at the current settings and size (for the text audit).
    #[cfg(test)]
    fn scenes(&mut self) -> [openplugin::dri::goodlookindri::scene::Scene; 2] {
        self.collect_damage();
        let Some(skin) = self.skins.get(self.ui.model) else { return Default::default() };
        let view = paint::View { k: self.size.0 as f32 / W, skin, ui: &self.ui, meters: &self.meters, controls: &self.controls, keys_active: true };
        let mut dl = openplugin::dri::DrawList::new();
        paint::plates(&mut dl, &view);
        let plates = dl.scene().clone();
        dl.clear();
        paint::live(&mut dl, &view, None);
        [plates, dl.scene().clone()]
    }

    fn damage_changed_ui(&mut self, before: Ui, now: Ui) {
        let k = self.k();
        let rect = |[x, y, w, h]: [f32; 4]| DamageRect::new(x * k, y * k, w * k, h * k);
        let key = |r: [f32; 4]| {
            let cell = paint::key_cell(k, (r[0] * k, r[1] * k, r[2] * k, r[3] * k));
            DamageRect::new(cell.x, cell.y, cell.w, cell.h)
        };
        let knob = |i: usize| {
            let cell = paint::knob_cell(k, &KNOBS[i]);
            DamageRect::new(cell.x, cell.y, cell.w, cell.h)
        };
        let dial = |panel: [f32; 4]| {
            let cell = paint::dial_cell(k, panel);
            DamageRect::new(cell.x, cell.y, cell.w, cell.h)
        };
        let readout = |panel: [f32; 4]| {
            let cell = paint::readout_cell(k, panel);
            DamageRect::new(cell.x, cell.y, cell.w, cell.h)
        };
        let meter = (before.mode, before.weight, before.aes, before.legacy_meter) != (now.mode, now.weight, now.aes, now.legacy_meter);

        if meter || before.ms != now.ms || before.source_input != now.source_input {
            for [x, y, w, _] in METER_PANELS {
                self.damage.add(rect([x, y, w - 110.0, 40.0]));
            }
        }
        if meter {
            for (panel, opener) in METER_PANELS.into_iter().zip(OPENERS) {
                self.damage.add(key(opener));
                self.damage.add(dial(panel));
                self.damage.add(readout(panel));
            }
        } else if before.source_input != now.source_input {
            for panel in METER_PANELS {
                self.damage.add(readout(panel));
            }
        }
        if before.ms != now.ms && !before.menu && !now.menu {
            for [x, y, w, _] in paint::CHANNEL_PANELS {
                self.damage.add(rect([x, y, w, 30.0]));
            }
        }

        if before.menu != now.menu {
            let mut menu = rect(MENU);
            menu.x -= 4.0;
            menu.y -= 4.0;
            menu.w += 8.0;
            menu.h += 8.0;
            self.damage.add(menu);
            for opener in OPENERS {
                self.damage.add(key(opener));
            }
            for panel in paint::CHANNEL_PANELS {
                self.damage.add(rect(panel));
            }
            if before.menu {
                for i in 0..4 {
                    self.damage.add(knob(i));
                }
            }
        }

        if (before.comp != now.comp || before.linked != now.linked || before.stereo != now.stereo) && !before.menu && !now.menu {
            for ch in 0..2 {
                let (input, output) = (KNOBS[ch * 2], KNOBS[ch * 2 + 1]);
                let x0 = input.1 + input.3 * 1.5;
                let x1 = output.1 - output.3 * 1.5;
                self.damage.add(rect([x0 - 1.0, input.2 - 10.0, x1 - x0 + 2.0, 20.0]));
            }
        }

        for (i, &(param, ..)) in KNOBS.iter().enumerate() {
            if before.lively(param) != now.lively(param) && !(before.menu && now.menu && under_the_menu(param)) {
                self.damage.add(knob(i));
            }
        }
        for &(param, r, _) in &TOGGLES {
            if before.lively(param) != now.lively(param) && (before.menu || now.menu || param != idx::METER_AES) {
                self.damage.add(key(r));
            }
        }
        for (i, bank) in BANKS.iter().enumerate() {
            let shown = bank.show != Show::Menu || before.menu || now.menu;
            if shown && (before.selected[i] != now.selected[i] || before.lively(bank.param) != now.lively(bank.param)) {
                self.damage.add(key(bank.rect));
            }
        }
        if before.engine != now.engine || before.lively(idx::ENGINE) != now.lively(idx::ENGINE) {
            self.damage.add(key(ENGINE_BUTTON));
        }
        if before.engine_name() != now.engine_name() || before.adaa() != now.adaa() || before.factor != now.factor || before.rate != now.rate {
            self.damage.add(rect([642.0, 656.0, 186.0, 16.0]));
        }
    }

    fn collect_damage(&mut self) {
        for id in self.controls.take_changed() {
            if let Some(rect) = self.controls.get(id).map(|c| self.reach(c)) {
                self.damage.add(rect);
            }
        }
        let k = self.k();
        let ui = Ui::of(&self.values, self.shared.as_deref(), self.menu);
        let pictures = self.meters.map(|m| m.picture(ui.mode, ui.source_input));
        match self.seen {
            Some((seen, _)) if seen.model != ui.model => self.damage.add_all(),
            Some((before, seen)) => {
                self.damage_changed_ui(before, ui);
                for ((now, before), panel) in pictures.iter().zip(&seen).zip(METER_PANELS) {
                    let cells = [(now.0 != before.0, paint::dial_cell(k, panel)), ((now.1, now.2, now.3) != (before.1, before.2, before.3), paint::readout_cell(k, panel))];
                    for (_, cell) in cells.iter().filter(|c| c.0) {
                        self.damage.add(DamageRect::new(cell.x, cell.y, cell.w, cell.h));
                    }
                }
            }
            None => self.damage.add_all(),
        }
        self.ui = ui;
        self.seen = Some((ui, pictures));
    }
}

impl Editor for OpenPreampEditor {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn size_range(&self) -> SizeRange {
        size_range()
    }

    fn resize(&mut self, width: u32, height: u32) {
        let size = size_range().clamp(width, height);
        if size == self.size {
            return;
        }
        self.size = size;
        self.damage.add_all();
        self.canvas.resize(size.0 as f32, size.1 as f32);
        // New hit areas at the new size.
        self.rebuild_controls(self.controls.focused());
    }

    fn bind(&mut self, state: Option<EditorState>) {
        self.shared = state.and_then(|s| s.downcast::<Shared>().ok());
    }

    fn param_changed(&mut self, index: usize, plain: f32) {
        if let Some(cell) = self.values.v.get(index).filter(|_| plain.is_finite()) {
            cell.set(PARAMS[index].clamp(plain));
            self.controls.param_changed(index, plain);
            self.follow_values();
        }
    }

    fn tick(&mut self, dt: f32) {
        let source = if self.ui.source_input { INPUT } else { OUTPUT };
        for (ch, m) in self.meters.iter_mut().enumerate() {
            match &self.shared {
                Some(s) => m.step([s.take_peak(INPUT, ch), s.take_peak(OUTPUT, ch)], s.level(source, ch), source, self.ui.mode, dt),
                None => m.step([0.0; 2], SILENT_DB, source, self.ui.mode, dt),
            }
        }
    }

    fn damage(&mut self) -> Option<Vec<DamageRect>> {
        self.collect_damage();
        self.damage.pending().map(<[DamageRect]>::to_vec)
    }

    fn render(&mut self, scale: f32) -> Frame<'_> {
        self.collect_damage();
        let Self { canvas, damage, controls, skins, meters, ui, keys_active, size, .. } = self;
        let Some(skin) = skins.get(ui.model).or_else(|| skins.first()) else {
            return canvas.render(scale, ui.model as u64, |_| {}, |_, _| {}, None);
        };
        let view = paint::View { k: size.0 as f32 / W, skin, ui, meters, controls, keys_active: *keys_active };
        let rects = damage.pending().map(merged);
        let pending = rects.as_deref();
        // A full frame paints every control, so the damage that came before it must not cut any out.
        let frame = canvas.render(scale, ui.model as u64, |dl| paint::plates(dl, &view), |dl, full| paint::live(dl, &view, if full { None } else { pending }), pending);
        damage.clear();
        frame
    }

    fn modifiers_changed(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
        self.controls.set_modifiers(modifiers);
    }

    fn wants_keys(&self) -> bool {
        self.controls.wants_keys()
    }

    fn key_down(&mut self, key: Key, modifiers: Modifiers) -> bool {
        if (self.menu && key == Key::Escape) || (matches!(key, Key::Return | Key::Space) && self.opener_focused()) {
            self.set_menu(!self.menu);
            return true;
        }
        if self.controls.focused().is_some() && self.controls.focused() == self.engine_id() {
            match key {
                Key::Right | Key::Up | Key::Return | Key::Space => self.step_engine(false),
                Key::Left | Key::Down => self.step_engine(true),
                _ => return self.controls.key_down(key, modifiers),
            }
            return true;
        }
        // Tab and Escape move focus; anything else acts on the focused control, if it is enabled.
        let moves_focus = matches!(key, Key::Tab | Key::Escape);
        if !moves_focus && self.focused_param().is_some_and(|p| !self.ui.enabled(p)) {
            return false;
        }
        let used = self.controls.key_down(key, modifiers);
        self.after_input();
        used
    }

    fn key_up(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let used = self.controls.key_up(key, modifiers);
        self.after_input();
        used
    }

    fn focus_changed(&mut self, focused: bool) {
        self.keys_active = focused;
        if let Some(rect) = self.controls.focused().and_then(|id| self.controls.get(id)).map(|c| self.reach(c)) {
            self.damage.add(rect);
        }
        if !focused {
            self.controls.release_keys();
        }
    }

    fn mouse_down(&mut self, x: f32, y: f32, clicks: u32) {
        let k = self.k();
        for (m, [px, py, ..]) in self.meters.iter_mut().zip(METER_PANELS) {
            if (x - (px + CLIP_LAMP.0) * k).hypot(y - (py + CLIP_LAMP.1) * k) < 14.0 * k {
                m.clip = false;
                return;
            }
        }
        let inside = |[rx, ry, rw, rh]: [f32; 4]| x >= rx * k && x < (rx + rw) * k && y >= ry * k && y < (ry + rh) * k;
        if OPENERS.into_iter().any(inside) || (self.menu && inside(DONE)) {
            self.set_menu(!self.menu);
            return;
        }
        // A click away from the menu and the meters closes the menu, and still does what it was
        // aimed at.
        if self.menu && !inside(MENU) && !METER_PANELS.into_iter().any(inside) {
            self.set_menu(false);
        }
        if inside(ENGINE_BUTTON) {
            self.controls.set_focus(self.engine_id());
            self.step_engine(self.modifiers.shift);
            return;
        }
        if let Some((bank, key)) = self.bank_at(x, y) {
            if self.ui.enabled(bank.param) {
                self.controls.set_focus(self.control_on(bank.rect));
                self.host.set(bank.param, bank.keys[key].1);
                self.after_input();
            }
            return;
        }
        // Between two keys of a row nothing is pressed: the registry would split the row into
        // equal keys, one for every choice, and pick the wrong one.
        let on_a_bank = self.controls.iter().any(|c| matches!(c.kind, ControlKind::KeyBank { .. }) && c.area.contains(x, y));
        if on_a_bank || self.control_at(x, y).is_some_and(|p| !self.ui.enabled(p)) {
            return;
        }
        self.controls.mouse_down(x, y, clicks);
        self.after_input();
    }

    fn mouse_move(&mut self, x: f32, y: f32) {
        self.controls.mouse_move(x, y);
        self.after_input();
    }

    fn mouse_up(&mut self, x: f32, y: f32) {
        self.controls.mouse_up(x, y);
        self.after_input();
    }

    fn wheel(&mut self, x: f32, y: f32, dy: f32) {
        // The engine button is three parameters behind one face: the wheel would turn only one.
        if self.engine_id().and_then(|id| self.controls.get(id)).is_some_and(|c| c.area.contains(x, y)) {
            return;
        }
        match self.control_at(x, y) {
            Some(p) if self.ui.enabled(p) => self.controls.wheel(x, y, dy),
            Some(_) => {}
            // Off every control the wheel turns the focused knob, as 1.3.0 did with the selected one.
            None => {
                let knob = self.controls.focused().and_then(|id| self.controls.get(id)).filter(|c| c.kind == ControlKind::Knob && self.ui.enabled(c.param));
                if let Some((cx, cy)) = knob.map(|c| c.area.center()) {
                    self.controls.wheel(cx, cy, dy);
                }
            }
        }
        self.after_input();
    }

    fn right_mouse_down(&mut self, x: f32, y: f32) -> bool {
        self.controls.context_click(x, y)
    }

    fn take_param_menu(&mut self) -> Option<ParamMenu> {
        self.controls.take_param_menu()
    }

    fn param_menu_action(&mut self, param: u32, action: ParamMenuAction) -> Option<String> {
        let text = self.controls.param_menu_action(param, action);
        self.after_input();
        text
    }

    fn take_text_edit(&mut self) -> Option<TextEdit> {
        self.controls.take_text_edit()
    }

    fn text_edit_commit(&mut self, text: &str) -> bool {
        let done = self.controls.text_edit_commit(text);
        self.after_input();
        done
    }

    fn text_edit_cancel(&mut self) {
        self.controls.text_edit_cancel();
    }

    fn tooltips(&self) -> Vec<Tooltip> {
        let k = self.k();
        let mut tips = self.controls.tooltips();
        tips.extend(METER_PANELS.iter().map(|[x, y, ..]| Tooltip { rect: DamageRect::new((x + 12.0) * k, (y + 44.0) * k, 336.0 * k, 180.0 * k), text: "Level of the metered bus. Click the CLIP lamp to reset it.".into() }));
        tips
    }

    fn accessibility_nodes(&self) -> Vec<AccessNode> {
        let mut nodes = self.controls.accessibility_nodes();
        // The engine button reads as what it shows, not as the one parameter the registry knows.
        if let Some(node) = self.engine_id().and_then(|id| nodes.get_mut(id)) {
            node.label = "Engine".into();
            node.value = ENGINES[self.ui.engine].into();
        }
        nodes
    }

    fn accessibility_action(&mut self, node: usize, action: AccessAction) -> bool {
        if self.controls.get(node).is_some_and(|c| !self.ui.enabled(c.param)) {
            return false;
        }
        // Pressing the key that shows the meter type opens the meter menu, as a click does.
        if action == AccessAction::Press && OPENERS.iter().any(|r| self.control_on(*r) == Some(node)) {
            self.set_menu(!self.menu);
            return true;
        }
        if self.engine_id() == Some(node) {
            self.step_engine(action == AccessAction::Decrement);
            return true;
        }
        let done = self.controls.accessibility_action(node, action);
        self.after_input();
        done
    }

    fn accessibility_range(&self, node: usize) -> Option<AccessRange> {
        if self.engine_id() == Some(node) {
            return Some(AccessRange { min: 0.0, max: (ENGINES.len() - 1) as f64, value: self.ui.engine as f64, step: 1.0 });
        }
        self.controls.accessibility_range(node)
    }

    fn accessibility_set_value(&mut self, node: usize, value: f64) -> bool {
        if self.controls.get(node).is_some_and(|c| !self.ui.enabled(c.param)) {
            return false;
        }
        if self.engine_id() == Some(node) && value.is_finite() {
            self.set_engine(value.round().clamp(0.0, (ENGINES.len() - 1) as f64) as usize);
            return true;
        }
        let done = self.controls.accessibility_set_value(node, value);
        self.after_input();
        done
    }

    fn accessibility_focus(&mut self, node: usize) -> bool {
        self.controls.accessibility_focus(node)
    }
}

#[cfg(test)]
mod tests;
