//! OpenPreamp on OpenPluginSDK, with the identity, parameters and state of 1.3.0 so its sessions open
//! in this version.
//!
//! Signal path, as in 1.3.0: M/S encode (when on) -> input meters -> mono maker (Side high pass) ->
//! input cuts -> input trim and pad -> oversampled preamp (Standard, Circuit or HQ) -> latency padding
//! -> output trim -> output meters -> M/S decode. Everything but the preamp runs at the session rate.
//! The reported latency is always the 4x path's, so it never changes with the settings.

pub mod dsp;
pub mod editor;
pub mod params;
pub mod state;

use dsp::cuts::{Cuts, MonoMaker};
use dsp::meter::{self, Meter};
use dsp::multirate::Multirate;
use dsp::preamp::{Preamp, PreampType};
use dsp::reduced::{Bank, Kernel};
use openplugin::core::{AaxIds, AuIds, EditorState, Vst3Ids};
use openplugin::prelude::*;
use params::{idx, COUNT, PARAMS, TYPE_A, TYPE_OFF};
use std::sync::{Arc, Mutex, PoisonError, Weak};

pub static INFO: PluginInfo =
    PluginInfo::new("com.opengrid.openpreamp", "OpenPreamp", "OpenGrid", "1.4.0", Category::Harmonic, &PARAMS).with_url("https://github.com/MistaMin/OpenPreamp").with_editor(true);

static LAYOUTS: [IoConfig; 2] = [IoConfig::STEREO, IoConfig { input: SpeakerLayout::Mono, output: SpeakerLayout::Mono, sidechain: None }];

const INV_ROOT_TWO: f32 = std::f32::consts::FRAC_1_SQRT_2;
const PAD_DB: [f32; 3] = [-20.0, 0.0, 10.0];

/// A linear 10 ms gain ramp (JUCE's `SmoothedValue`, as 1.3.0 used it).
#[derive(Clone, Copy)]
struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    countdown: u32,
    steps: u32,
}

impl Default for Ramp {
    fn default() -> Self {
        Self { current: 1.0, target: 1.0, step: 0.0, countdown: 0, steps: 0 }
    }
}

impl Ramp {
    fn prepare(&mut self, rate: f64) {
        self.steps = (0.01 * rate).floor() as u32;
        self.settle();
    }
    fn settle(&mut self) {
        self.current = self.target;
        self.countdown = 0;
    }
    fn set_target(&mut self, v: f32) {
        if v == self.target {
            return;
        }
        self.target = v;
        if self.steps == 0 {
            return self.settle();
        }
        self.countdown = self.steps;
        self.step = (self.target - self.current) / self.countdown as f32;
    }
    #[inline]
    fn next(&mut self) -> f32 {
        if self.countdown == 0 {
            return self.target;
        }
        self.countdown -= 1;
        self.current = if self.countdown == 0 { self.target } else { self.current + self.step };
        self.current
    }
}

/// An integer delay per channel that pads each path to the fixed 4x latency.
struct Padding {
    buf: [Vec<f32>; 2],
    pos: usize,
    delay: usize,
}

impl Padding {
    fn new(max_delay: usize) -> Self {
        Self { buf: [vec![0.0; max_delay + 1], vec![0.0; max_delay + 1]], pos: 0, delay: 0 }
    }
    fn reset(&mut self) {
        self.buf.iter_mut().for_each(|b| b.fill(0.0));
    }
    /// Delays sample `i` of the block (call for every channel at each `i`, then `advance`).
    #[inline]
    fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let b = &mut self.buf[ch];
        let n = b.len();
        b[self.pos] = x;
        b[(self.pos + n - self.delay.min(n - 1)) % n]
    }
    #[inline]
    fn advance(&mut self) {
        self.pos = (self.pos + 1) % self.buf[0].len();
    }
}

/// What the session-rate settings resolve to, each block.
struct Prepared {
    rate: f64,
    max_block: usize,
    multirate: Multirate,
    padding: Padding,
    fixed_latency: usize,
    bank: Arc<Bank>,
}

/// The Circuit engine's tables for one session rate, shared by every instance at that rate (54 ms
/// and about 2.4 MB to build). Main thread only; freed when the last instance drops it.
fn shared_bank(rate: f64) -> Arc<Bank> {
    static BANKS: Mutex<Vec<(u64, Weak<Bank>)>> = Mutex::new(Vec::new());
    let mut banks = BANKS.lock().unwrap_or_else(PoisonError::into_inner);
    banks.retain(|(_, b)| b.strong_count() > 0);
    if let Some(bank) = banks.iter().find(|(r, _)| *r == rate.to_bits()).and_then(|(_, b)| b.upgrade()) {
        return bank;
    }
    let bank = Arc::new(Bank::new(rate));
    banks.push((rate.to_bits(), Arc::downgrade(&bank)));
    bank
}

pub struct OpenPreamp {
    p: [f32; COUNT],
    legacy_rate_defaults: bool,
    attrs: Vec<(String, String)>,
    channels: usize,
    prepared: Option<Prepared>,
    preamp: Preamp,
    kernels: [Kernel; 2],
    /// The reduced engine's model and factor, while it runs.
    reduced: Option<(usize, usize)>,
    cuts: Cuts,
    mono: MonoMaker,
    in_gain: [Ramp; 2],
    out_gain: [Ramp; 2],
    in_meter: Meter,
    out_meter: Meter,
    /// What the editor reads: meter peaks and levels, the running factor and rate.
    shared: Arc<editor::Shared>,
    ms: bool,
    cuts_on: bool,
    mono_on: bool,
    bypassed: bool,
}

impl Default for OpenPreamp {
    fn default() -> Self {
        Self {
            p: params::defaults(),
            legacy_rate_defaults: false,
            attrs: Vec::new(),
            channels: 2,
            prepared: None,
            preamp: Preamp::default(),
            kernels: Default::default(),
            reduced: None,
            cuts: Cuts::default(),
            mono: MonoMaker::default(),
            in_gain: Default::default(),
            out_gain: Default::default(),
            in_meter: Meter::default(),
            out_meter: Meter::default(),
            shared: Arc::default(),
            ms: false,
            cuts_on: true,
            mono_on: false,
            bypassed: false,
        }
    }
}

/// The detector mode (`dsp::meter`) of a `meterType` choice; Legacy follows `meterMode`.
pub fn meter_mode_for(meter_type: usize, legacy_mode: usize) -> usize {
    match meter_type {
        0 => legacy_mode,
        1 => meter::VU,
        2 => meter::RMS,
        10 => meter::PEAK,
        t => t,
    }
}

/// The sample peak of up to two channels (a missing channel is silent).
fn peaks(io: &[&mut [f32]], frames: usize) -> [f32; 2] {
    let mut peak = [0.0f32; 2];
    for (p, data) in peak.iter_mut().zip(io) {
        *p = data.iter().take(frames).fold(0.0, |m, x| m.max(x.abs()));
    }
    peak
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db * 0.05)
}

impl OpenPreamp {
    fn on(&self, i: usize) -> bool {
        self.p[i] > 0.5
    }

    fn choice(&self, i: usize) -> usize {
        self.p[i] as usize
    }

    /// The oversampling factor the settings select (1.3.0's rules, including the Legacy defaults).
    fn factor(&self) -> usize {
        let t = self.choice(idx::TYPE);
        let active = !self.on(idx::BYPASS) && t != TYPE_OFF;
        if !active {
            return 1;
        }
        let circuit = self.on(idx::CIRCUIT);
        let reduced = circuit && self.choice(idx::ENGINE) == 1;
        match self.choice(idx::OVERSAMPLING) {
            0 if !circuit => 1,
            0 if self.on(idx::HQ) => 4,
            0 if reduced && !self.legacy_rate_defaults => 1,
            0 => 2,
            s => 1 << (s - 1),
        }
    }

    /// 1.3.0's meter mode: Legacy follows Peak/RMS; the rest map onto the detector list.
    fn meter_mode(&self) -> usize {
        meter_mode_for(self.choice(idx::METER_TYPE), self.choice(idx::METER_MODE))
    }

    /// Applies the parameters to the engine, once per block (no allocation; a model or rate change
    /// re-solves the circuit's pivot order, bounded work).
    fn update(&mut self) {
        let t = self.choice(idx::TYPE);
        let bypassed = self.on(idx::BYPASS);
        let active = !bypassed && t != TYPE_OFF;
        let circuit = active && self.on(idx::CIRCUIT);
        let reduced = circuit && self.choice(idx::ENGINE) == 1;
        let factor = self.factor();
        // ADAA at every rate for the Standard and Circuit models; the HQ netlists have none.
        let antialias = active && (!circuit || reduced);
        let stereo = self.channels == 2;
        if let Some(pr) = self.prepared.as_mut() {
            self.shared.set_engine(factor, pr.rate, self.channels);
            pr.multirate.set(factor);
            pr.padding.delay = pr.fixed_latency.saturating_sub(pr.multirate.latency_for(factor));
            let model = if t == TYPE_A { 3 } else { t.min(2) };
            if reduced && self.reduced != Some((model, factor)) {
                for k in &mut self.kernels {
                    k.configure(model, factor, antialias);
                }
            }
            self.reduced = reduced.then_some((model, factor));
            self.preamp.set_sample_rate(pr.rate * factor as f64);
        }
        self.preamp.set_adaa_enabled(antialias);
        self.preamp.set_type(match t {
            0 => PreampType::Brit,
            1 => PreampType::NType,
            2 => PreampType::Fsf,
            TYPE_OFF => PreampType::Off,
            _ => PreampType::AType,
        });
        self.preamp.set_bypassed(bypassed);
        self.preamp.set_circuit_enabled(circuit && !reduced);
        self.bypassed = bypassed;
        self.ms = self.on(idx::MS) && stereo;
        let linked = self.on(idx::LINK) && !self.ms;
        let mono = self.on(idx::MONO) && !bypassed && stereo;
        if mono != self.mono_on {
            self.mono.reset();
        }
        self.mono_on = mono;
        self.mono.set_frequency(self.p[idx::MONO_FREQ] as f64);
        let cuts = self.on(idx::CUTS) && !bypassed;
        if cuts != self.cuts_on {
            self.cuts.reset();
        }
        self.cuts_on = cuts;
        self.cuts.set_frequencies(self.p[idx::HIGH_PASS] as f64, self.p[idx::LOW_PASS] as f64);
        let pad = PAD_DB[self.choice(idx::PAD).min(2)];
        let (input_r, output_r) = if linked { (idx::INPUT, idx::OUTPUT) } else { (idx::INPUT_R, idx::OUTPUT_R) };
        self.in_gain[0].set_target(db_to_gain(self.p[idx::INPUT] + pad));
        self.in_gain[1].set_target(db_to_gain(self.p[input_r] + pad));
        self.out_gain[0].set_target(db_to_gain(self.p[idx::OUTPUT]));
        self.out_gain[1].set_target(db_to_gain(self.p[output_r]));
        let (mode, weight, aes) = (self.meter_mode(), self.choice(idx::METER_WEIGHTING), self.on(idx::METER_AES));
        self.in_meter.configure(mode, weight, aes);
        self.out_meter.configure(mode, weight, aes);
    }

    /// One chunk of at most `max_block` frames.
    fn process_chunk(&mut self, io: &mut [&mut [f32]], frames: usize) {
        let channels = io.len().min(self.channels);
        let Some(pr) = self.prepared.as_mut() else { return };
        // A host may hand fewer slices than the layout it prepared: the stereo tools need two.
        let (ms, mono) = (self.ms && channels == 2, self.mono_on && channels == 2);
        let io = &mut io[..channels];
        // Orthonormal M/S: energy preserving, with an exact inverse after downsampling.
        if ms {
            let (l, r) = io.split_at_mut(1);
            for (l, r) in l[0][..frames].iter_mut().zip(&mut r[0][..frames]) {
                (*l, *r) = ((*l + *r) * INV_ROOT_TWO, (*l - *r) * INV_ROOT_TWO);
            }
        }
        self.in_meter.push(&io[..channels], frames);
        self.shared.note(editor::INPUT, peaks(io, frames), [self.in_meter.level_db(0), self.in_meter.level_db(1)]);
        for i in 0..frames {
            // In L/R the mono maker encodes and decodes around its Side filter; in M/S the Side is
            // already there. All of it precedes oversampling.
            if mono {
                let (l, r) = io.split_at_mut(1);
                let (l, r) = (&mut l[0][i], &mut r[0][i]);
                if ms {
                    *r = self.mono.process(*r);
                } else {
                    let mid = (*l + *r) * INV_ROOT_TWO;
                    let side = self.mono.process((*l - *r) * INV_ROOT_TWO);
                    (*l, *r) = ((mid + side) * INV_ROOT_TWO, (mid - side) * INV_ROOT_TWO);
                }
            }
            self.cuts.tick();
            for (ch, data) in io[..channels].iter_mut().enumerate() {
                let gain = self.in_gain[ch].next();
                if !self.bypassed {
                    let x = if self.cuts_on { self.cuts.process(ch, data[i]) } else { data[i] };
                    data[i] = x * gain;
                }
            }
        }
        let (preamp, kernels, bank, reduced) = (&mut self.preamp, &mut self.kernels, &pr.bank, self.reduced.is_some());
        pr.multirate.process(io, frames, |up| {
            if let ([l, r], true) = (&mut *up, reduced) {
                let (ka, kb) = kernels.split_at_mut(1);
                Kernel::process_block_pair(&mut ka[0], &mut kb[0], bank, l, r);
                return;
            }
            // A stereo pair on an HQ netlist steps its two circuit solvers together.
            if let ([l, r], false) = (&mut *up, reduced) {
                if preamp.process_hq_pair(l, r) {
                    return;
                }
            }
            for (ch, data) in up.iter_mut().enumerate() {
                if reduced {
                    kernels[ch].process_block(bank, data);
                } else {
                    preamp.process(data, ch);
                }
            }
        });
        for i in 0..frames {
            for (ch, data) in io[..channels].iter_mut().enumerate() {
                data[i] = pr.padding.tick(ch, data[i]) * self.out_gain[ch].next();
            }
            pr.padding.advance();
        }
        // M/S meters observe their own encoded streams; the host always receives L/R.
        self.out_meter.push(&io[..channels], frames);
        self.shared.note(editor::OUTPUT, peaks(io, frames), [self.out_meter.level_db(0), self.out_meter.level_db(1)]);
        if ms {
            let (m, s) = io.split_at_mut(1);
            for (m, s) in m[0][..frames].iter_mut().zip(&mut s[0][..frames]) {
                (*m, *s) = ((*m + *s) * INV_ROOT_TWO, (*m - *s) * INV_ROOT_TWO);
            }
        }
    }
}

impl Plugin for OpenPreamp {
    fn info(&self) -> &'static PluginInfo {
        &INFO
    }

    fn supported_layouts(&self) -> &'static [IoConfig] {
        &LAYOUTS
    }

    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize) {
        let rate = sample_rate as f64;
        let max_block = max_block.max(1);
        self.channels = channels.clamp(1, 2);
        let multirate = Multirate::new(rate, max_block);
        let fixed_latency = multirate.latency_for(4);
        let bank = shared_bank(rate);
        self.prepared = Some(Prepared { rate, max_block, multirate, padding: Padding::new(fixed_latency), fixed_latency, bank });
        self.reduced = None;
        self.preamp.prepare(rate);
        self.cuts.prepare(rate);
        self.mono.prepare(rate, self.p[idx::MONO_FREQ] as f64);
        self.mono_on = false;
        self.in_meter.prepare(rate);
        self.out_meter.prepare(rate);
        self.in_gain.iter_mut().chain(&mut self.out_gain).for_each(|g| g.prepare(rate));
        self.update();
        self.in_gain.iter_mut().chain(&mut self.out_gain).for_each(Ramp::settle);
    }

    fn reset(&mut self) {
        // Hosts may reset between offline renders without another prepare: clear every history,
        // keep what was prepared.
        self.update();
        if let Some(pr) = self.prepared.as_mut() {
            pr.multirate.reset();
            pr.padding.reset();
            self.cuts.prepare(pr.rate);
            self.mono.prepare(pr.rate, self.p[idx::MONO_FREQ] as f64);
        }
        self.preamp.reset();
        self.kernels.iter_mut().for_each(Kernel::reset);
        self.in_gain.iter_mut().chain(&mut self.out_gain).for_each(Ramp::settle);
        self.in_meter.reset();
        self.out_meter.reset();
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        match params::index_of(id) {
            Some(i) => self.set_param_index(i, value),
            None => false,
        }
    }

    fn set_param_index(&mut self, index: usize, value: f32) -> bool {
        let Some(info) = PARAMS.get(index) else { return false };
        self.p[index] = info.clamp(value);
        true
    }

    fn param(&self, id: &str) -> Option<f32> {
        params::index_of(id).map(|i| self.p[i])
    }

    fn latency(&self) -> usize {
        self.prepared.as_ref().map_or(0, |pr| pr.fixed_latency)
    }

    /// The time to fall 90 dB: the preamp's coupling and servo poles (measured on HybridEQ's port of
    /// the same circuits: under 2.2 s for the HQ netlists, under 0.12 s for the Standard and Circuit
    /// models) plus 2 x 10.4 time constants of the 20 Hz-and-up cuts and mono maker.
    fn tail(&self) -> Tail {
        let Some(pr) = self.prepared.as_ref() else { return Tail::None };
        if self.on(idx::BYPASS) {
            return Tail::None;
        }
        let t = self.choice(idx::TYPE);
        let preamp = match (t != TYPE_OFF, self.on(idx::CIRCUIT) && self.choice(idx::ENGINE) == 0) {
            (false, _) => 0.0,
            (true, true) => 3.0,
            (true, false) => 0.25,
        };
        let pole = |on: bool, tau: f64| if on { 2.0 * 10.4 * tau } else { 0.0 };
        let cuts = pole(self.on(idx::CUTS), std::f64::consts::FRAC_1_SQRT_2 / (std::f64::consts::PI * self.p[idx::HIGH_PASS] as f64));
        let mono = pole(self.on(idx::MONO), 1.0 / (2.0 * std::f64::consts::PI * self.p[idx::MONO_FREQ] as f64));
        Tail::from_samples(((preamp + cuts.max(mono)) * pr.rate).ceil() as usize)
    }

    fn process(&mut self, io: &mut [&mut [f32]], frames: usize) {
        let channels = io.len().min(2);
        let Some(max_block) = self.prepared.as_ref().map(|pr| pr.max_block) else { return };
        if channels == 0 || frames == 0 {
            return;
        }
        // Trust boundary: nothing non-finite reaches a filter or circuit state.
        for data in io[..channels].iter_mut() {
            for x in &mut data[..frames] {
                if !x.is_finite() {
                    *x = 0.0;
                }
            }
        }
        self.update();
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(max_block);
            let (a, b) = io.split_at_mut(1);
            match channels {
                2 => self.process_chunk(&mut [&mut a[0][start..start + n], &mut b[0][start..start + n]], n),
                _ => self.process_chunk(&mut [&mut a[0][start..start + n]], n),
            }
            start += n;
        }
        // Filter state decays below the f32 range on silence; nothing under -600 dBFS reaches the host.
        for data in io[..channels].iter_mut() {
            for x in &mut data[..frames] {
                if x.abs() < 1e-30 {
                    *x = 0.0;
                }
            }
        }
    }

    fn meters(&self) -> MeterFrame {
        let mut m = MeterFrame::SILENT;
        m.input_db = [self.in_meter.level_db(0), self.in_meter.level_db(1)];
        m.output_db = [self.out_meter.level_db(0), self.out_meter.level_db(1)];
        m
    }

    fn editor_state(&self) -> Option<EditorState> {
        Some(self.shared.clone())
    }

    fn note_ports(&self) -> NotePorts {
        NotePorts { input: false, output: false }
    }

    fn save_state(&mut self) -> Option<Vec<u8>> {
        Some(state::encode(&state::State { values: self.p, legacy_rate_defaults: self.legacy_rate_defaults, attrs: self.attrs.clone() }))
    }

    fn load_state(&mut self, data: &[u8]) -> bool {
        let Some(s) = state::decode(data) else { return false };
        self.p = s.values;
        self.legacy_rate_defaults = s.legacy_rate_defaults;
        self.attrs = s.attrs;
        true
    }

    // ---- identity of 1.3.0 ----
    fn vst3_ids(&self) -> Option<Vst3Ids> {
        // JUCE's class ids: ABCDEF01 9182FAEB / 1234ABCD, then the manufacturer ('OPre') and plugin ('OpPr') codes.
        Vst3Ids::from_hex("ABCDEF019182FAEB4F5072654F705072", "ABCDEF011234ABCD4F5072654F705072")
    }

    fn au_ids(&self) -> Option<AuIds> {
        Some(AuIds { subtype: *b"OpPr", manufacturer: *b"OPre" })
    }

    fn aax_ids(&self) -> Option<AaxIds> {
        // 1.3.0's AAX plug-in types: 'jcaa' plus the mono (1) or stereo (2) layout in and out.
        Some(AaxIds { manufacturer: *b"OPre", product: *b"OpPr", mono: *b"jcbb", stereo: *b"jccc" })
    }

    fn lv2_uri(&self) -> Option<&'static str> {
        Some("https://github.com/MistaMin/OpenPreamp")
    }
}

openplugin::targets::export_clap!(OpenPreamp, editor = editor::make_editor);
openplugin::targets::export_lv2!(OpenPreamp, editor = editor::make_editor);
openplugin::targets::export_shell!(OpenPreamp, editor = editor::make_editor);

#[cfg(test)]
mod tests {
    use super::*;

    fn with(sets: &[(&str, f32)], legacy_rate_defaults: bool) -> OpenPreamp {
        let mut p = OpenPreamp::default();
        for (id, v) in sets {
            assert!(p.set_param(id, *v), "{id}");
        }
        p.legacy_rate_defaults = legacy_rate_defaults;
        p
    }

    /// Parameter settings, whether the session predates the rate choice, and the expected factor.
    type RateRow<'a> = (&'a [(&'a str, f32)], bool, usize);

    /// 1.3.0's rate rules, including the Legacy choice that older sessions open with.
    #[test]
    fn oversampling_follows_1_3_0() {
        let legacy = ("preampOversampling", 0.0);
        let rows: &[RateRow] = &[
            (&[legacy, ("preampCircuit", 0.0)], false, 1),           // Standard
            (&[legacy], false, 2),                                   // HQ
            (&[legacy, ("hqMode", 1.0)], false, 4),                  // HQ with the Legacy 4x switch
            (&[legacy, ("circuitEngine", 1.0)], false, 1),           // Circuit, new session
            (&[legacy, ("circuitEngine", 1.0)], true, 2),            // Circuit, session from before the rate choice
            (&[("preampOversampling", 1.0)], false, 1),              // explicit choices
            (&[("preampOversampling", 2.0), ("circuitEngine", 1.0)], true, 2),
            (&[("preampOversampling", 3.0), ("preampCircuit", 0.0)], false, 4),
            (&[("preampOversampling", 3.0), ("preampType", 3.0)], false, 1), // Off
            (&[("preampOversampling", 3.0), ("preampBypass", 1.0)], false, 1),
        ];
        for (i, (sets, legacy, factor)) in rows.iter().enumerate() {
            assert_eq!(with(sets, *legacy).factor(), *factor, "row {i}");
        }
    }

    #[test]
    fn meter_types_map_onto_the_detectors() {
        let mode = |t: f32, legacy_mode: f32| with(&[("meterType", t), ("meterMode", legacy_mode)], false).meter_mode();
        assert_eq!(mode(0.0, 0.0), meter::PEAK, "Legacy follows Peak/RMS");
        assert_eq!(mode(0.0, 1.0), meter::RMS);
        assert_eq!(mode(1.0, 0.0), meter::VU);
        assert_eq!(mode(2.0, 0.0), meter::RMS);
        assert_eq!(mode(3.0, 0.0), meter::K12);
        assert_eq!(mode(8.0, 0.0), meter::BBC);
        assert_eq!(mode(10.0, 0.0), meter::PEAK);
    }

    #[test]
    fn instances_at_one_rate_share_the_circuit_bank() {
        let mut p: [OpenPreamp; 3] = Default::default();
        p[0].prepare(48000.0, 64, 2);
        p[1].prepare(48000.0, 64, 2);
        p[2].prepare(44100.0, 64, 2);
        let bank = |p: &OpenPreamp| Arc::clone(&p.prepared.as_ref().expect("prepared").bank);
        assert!(Arc::ptr_eq(&bank(&p[0]), &bank(&p[1])));
        assert!(!Arc::ptr_eq(&bank(&p[0]), &bank(&p[2])));
    }
}
