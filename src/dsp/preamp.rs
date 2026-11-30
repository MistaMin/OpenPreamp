//! The preamp: light static models with optional ADAA (Standard) or the full netlist simulations
//! (Circuit HQ), for Brit, N-Type, FSF and A-Type, plus a clean Off. The reduced Circuit engine lives
//! in `reduced` and is driven by the plugin.
//!
//! OpenPreamp runs this stage at unity drive (its input and output trims run at the session rate,
//! outside oversampling) and runs the netlists at the oversampled rate itself, without decimation.

use super::adaa::{self, Mode, Residual};
use super::biquad::{self, Biquad};
use super::circuits::{AType, Brit, Circuit, Fsf, NType};
use super::solver::Solver;
use super::reduced::Curve;
use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreampType {
    Off,
    Brit,
    NType,
    Fsf,
    AType,
}

const MAX_CH: usize = 2;
/// Rate the netlists are solved and calibrated at; `restore_dc_at` moves them to the running rate.
const CIRCUIT_RATE: f64 = 96000.0;
/// Line EMF at 0 dBFS (0 dBFS at 0 dB drive just reaches the stage's clip point).
const N_FULL_SCALE: f64 = 2.0;
const BRIT_FULL_SCALE: f64 = 1.7;
const FSF_FULL_SCALE: f64 = 0.8;
const A_FULL_SCALE: f64 = 0.6;

pub struct Preamp {
    sr: f64,
    kind: PreampType,
    bypassed: bool,
    circuit_on: bool,
    adaa_on: bool,
    configured: Option<(PreampType, bool)>,
    n_adaa: [[Residual; 4]; MAX_CH],
    b_adaa: [[Residual; 3]; MAX_CH],
    f_adaa: [[Residual; 2]; MAX_CH],
    a_adaa: [Residual; MAX_CH],
    hp: [Biquad; MAX_CH],
    lp: [Biquad; MAX_CH],
    n_dc1: [f64; MAX_CH],
    n_dc2: [f64; MAX_CH],
    dc_a: f64,
    n_circ: [NType; MAX_CH],
    b_circ: [Brit; MAX_CH],
    f_circ: [Fsf; MAX_CH],
    a_circ: [AType; MAX_CH],
    n_ok: bool,
    b_ok: bool,
    f_ok: bool,
    a_ok: bool,
    /// The circuit's 0 dB gain is set since the last configure or recovery.
    gain_set: [bool; MAX_CH],
    brit: [[f64; 3]; MAX_CH],
    brit_a: [f64; 3],
}

impl Default for Preamp {
    fn default() -> Self {
        Self {
            sr: 44100.0,
            kind: PreampType::NType,
            bypassed: false,
            circuit_on: false,
            adaa_on: false,
            configured: None,
            n_adaa: Default::default(),
            b_adaa: Default::default(),
            f_adaa: Default::default(),
            a_adaa: Default::default(),
            hp: Default::default(),
            lp: Default::default(),
            n_dc1: [0.0; MAX_CH],
            n_dc2: [0.0; MAX_CH],
            dc_a: 0.0,
            n_circ: Default::default(),
            b_circ: Default::default(),
            f_circ: Default::default(),
            a_circ: Default::default(),
            n_ok: false,
            b_ok: false,
            f_ok: false,
            a_ok: false,
            gain_set: [false; MAX_CH],
            brit: [[0.0; 3]; MAX_CH],
            brit_a: [0.0; 3],
        }
    }
}

impl Preamp {
    /// Copies in the solved netlists (allocates; off the audio thread).
    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = sample_rate;
        self.update_env_coeffs(sample_rate);
        self.configured = None;
        let n = netlists();
        (self.n_circ, self.b_circ, self.f_circ, self.a_circ) = (n.n.clone(), n.b.clone(), n.f.clone(), n.a.clone());
        [self.n_ok, self.b_ok, self.f_ok, self.a_ok] = n.ok;
        adaa::rail_table();
        n_loops();
        leg_table();
    }

    pub fn set_type(&mut self, t: PreampType) {
        self.kind = t;
    }
    pub fn set_bypassed(&mut self, b: bool) {
        self.bypassed = b;
    }
    pub fn set_circuit_enabled(&mut self, on: bool) {
        self.circuit_on = on;
    }
    /// Anti-aliasing of the Standard (static) models.
    pub fn set_adaa_enabled(&mut self, on: bool) {
        self.adaa_on = on;
    }

    /// Clears every history and returns the circuits to their zero-input operating point, keeping the
    /// configured rate and model (no netlist rebuild).
    pub fn reset(&mut self) {
        self.reset_adaa();
        self.n_dc1 = [0.0; MAX_CH];
        self.n_dc2 = [0.0; MAX_CH];
        self.brit = [[0.0; 3]; MAX_CH];
        self.gain_set = [false; MAX_CH];
        self.hp.iter_mut().chain(self.lp.iter_mut()).for_each(Biquad::reset);
        if self.n_ok {
            self.n_circ.iter_mut().for_each(Circuit::reset);
        }
        if self.b_ok {
            self.b_circ.iter_mut().for_each(Circuit::reset);
        }
        if self.f_ok {
            self.f_circ.iter_mut().for_each(Circuit::reset);
        }
        if self.a_ok {
            self.a_circ.iter_mut().for_each(Circuit::reset);
        }
    }

    /// The circuit poles follow the rate, so a reconfigure is forced only when it really changes.
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        if (sample_rate - self.sr).abs() < 1e-6 {
            return;
        }
        self.sr = sample_rate;
        self.update_env_coeffs(sample_rate);
        self.configured = None;
    }

    fn update_env_coeffs(&mut self, sr: f64) {
        self.dc_a = 1.0 - (-2.0 * PI * 1.5 / sr).exp();
    }

    /// One channel (0 or 1) of `data` at the running rate.
    pub fn process(&mut self, data: &mut [f32], ch: usize) {
        if self.bypassed || ch >= MAX_CH {
            return;
        }
        let (t, on) = (self.kind, self.circuit_on);
        self.ensure_config(t, on);
        self.process_channel(data, ch, t, on);
    }

    /// The HQ netlists of a stereo pair, both channels at once. False when the setting is not an HQ
    /// netlist; nothing is processed then.
    pub fn process_hq_pair(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        if self.bypassed || !self.circuit_on {
            return false;
        }
        let t = self.kind;
        self.ensure_config(t, true);
        let set = &mut self.gain_set;
        match t {
            PreampType::NType if self.n_ok => process_circuit_pair(&mut self.n_circ, set, l, r),
            PreampType::Brit if self.b_ok => process_circuit_pair(&mut self.b_circ, set, l, r),
            PreampType::Fsf if self.f_ok => process_circuit_pair(&mut self.f_circ, set, l, r),
            PreampType::AType if self.a_ok => process_circuit_pair(&mut self.a_circ, set, l, r),
            _ => return false,
        }
        true
    }

    fn process_channel(&mut self, data: &mut [f32], ch: usize, t: PreampType, circuit: bool) {
        if circuit {
            let last = &mut self.gain_set[ch];
            match t {
                PreampType::NType if self.n_ok => return process_circuit(&mut self.n_circ[ch], last, data),
                PreampType::Brit if self.b_ok => return process_circuit(&mut self.b_circ[ch], last, data),
                PreampType::Fsf if self.f_ok => return process_circuit(&mut self.f_circ[ch], last, data),
                PreampType::AType if self.a_ok => return process_circuit(&mut self.a_circ[ch], last, data),
                _ => {}
            }
        }
        match t {
            PreampType::Off => {}
            PreampType::Fsf => {
                // Transformer-coupled input + output curves, both of unity small-signal slope.
                const IN_W1: f64 = 0.62;
                const IN_K1: f64 = 1.15;
                const IN_W2: f64 = 0.38;
                const IN_K2: f64 = 2.2;
                const IN_NORM: f64 = IN_W1 * IN_K1 + IN_W2 * IN_K2;
                const IN_ASYM: f64 = 0.06;
                const OUT_DRIVE: f64 = 1.35;
                const OUT_ASYM: f64 = 0.08;
                let mode = self.adaa_mode();
                let st = &mut self.f_adaa[ch];
                let (hp, lp) = (&mut self.hp[ch], &mut self.lp[ch]);
                let mut t = [0.0f64; 64];
                for run in data.chunks_mut(64) {
                    let t = &mut t[..run.len()];
                    for (x, inp) in run.iter().zip(t.iter_mut()) {
                        let s = *x as f64;
                        let ((t1, l1), (t2, l2)) = (adaa::tanh_log_cosh(IN_K1 * s), adaa::tanh_log_cosh(IN_K2 * s));
                        *inp = st[0].step(
                            s,
                            (IN_W1 * t1 + IN_W2 * t2) / IN_NORM + IN_ASYM * s * s,
                            (IN_W1 * l1 / IN_K1 + IN_W2 * l2 / IN_K2) / IN_NORM + IN_ASYM * s * s * s / 3.0,
                            1.0,
                            mode,
                        );
                    }
                    for (x, &inp) in run.iter_mut().zip(t.iter()) {
                        let (t3, l3) = adaa::tanh_log_cosh(OUT_DRIVE * inp);
                        let y = st[1].step(
                            inp,
                            t3 / OUT_DRIVE + OUT_ASYM * inp * inp.abs(),
                            l3 / (OUT_DRIVE * OUT_DRIVE) + OUT_ASYM * inp * inp * inp.abs() / 3.0,
                            1.0,
                            mode,
                        );
                        *x = if circuit { lp.process(hp.process(y as f32)) } else { y as f32 };
                    }
                }
            }
            PreampType::AType => {
                let mode = self.adaa_mode();
                for x in data.iter_mut() {
                    let v = *x as f64;
                    let (t, l) = adaa::tanh_log_cosh(1.4 * v);
                    *x = self.a_adaa[ch].step(
                        v,
                        t / 1.4 + 0.03 * v * v.abs(),
                        l / (1.4 * 1.4) + 0.01 * v * v * v.abs(),
                        1.0,
                        mode,
                    ) as f32;
                }
            }
            PreampType::NType => self.process_n(data, ch),
            PreampType::Brit => self.process_brit(data, ch, circuit),
        }
    }

    /// Brit static model: balanced degenerated-transistor input stage + op-amp stages, at 0 dB
    /// drive (the whole open-loop gain in the first stage, unity in the second).
    fn process_brit(&mut self, data: &mut [f32], ch: usize, circuit: bool) {
        const OPEN_GAIN: f64 = BRIT_KAPPA + 1.0;
        const SWING: f64 = 1.0;
        const V_SCALE: f64 = OPEN_GAIN / SWING;
        const LEG_MISMATCH: f64 = 0.0015;
        const RAIL_CLIP: f64 = 1.2;
        let kappa = BRIT_KAPPA;
        let legs = leg_table();
        let mode = self.adaa_mode();
        let st = &mut self.b_adaa[ch];
        let (b, brit_a) = (&mut self.brit[ch], self.brit_a);
        let mut t = [0.0f64; 64];
        for run in data.chunks_mut(64) {
            let t = &mut t[..run.len()];
            for (x, o) in run.iter().zip(t.iter_mut()) {
                let v = *x as f64 * V_SCALE;
                let leg_a = legs.leg(v);
                let leg_b = legs.leg(-v);
                *o = st[0].step(
                    v,
                    0.5 * SWING * ((1.0 + LEG_MISMATCH) * leg_a - leg_b - LEG_MISMATCH),
                    0.5 * SWING * ((1.0 + LEG_MISMATCH) * adaa::leg_f(leg_a, kappa) + adaa::leg_f(leg_b, kappa) - LEG_MISMATCH * v),
                    0.5 * SWING * (2.0 + LEG_MISMATCH) / (1.0 + kappa),
                    mode,
                );
            }
            for o in t.iter_mut() {
                let mut o1 = st[1].step(*o, rail_limit(*o, RAIL_CLIP), adaa::rail_limit_f(*o, RAIL_CLIP), 1.0, mode);
                if circuit {
                    b[0] += brit_a[0] * (o1 - b[0]);
                    o1 -= b[0];
                }
                *o = o1;
            }
            for (x, &o1) in run.iter_mut().zip(t.iter()) {
                let mut o2 = st[2].step(o1, rail_limit(o1, RAIL_CLIP), adaa::rail_limit_f(o1, RAIL_CLIP), 1.0, mode);
                if circuit {
                    b[1] += brit_a[1] * (o2 - b[1]);
                    o2 -= b[1];
                    b[2] += brit_a[2] * (o2 - b[2]);
                    o2 -= b[2];
                }
                *x = o2 as f32;
            }
        }
    }

    /// N-Type static model at 0 dB drive (the netlist simulation is `process_circuit`). Run stage by
    /// stage over short runs of samples: the stages share no state, so each sample sees the same
    /// arithmetic as before, and the core gets many independent samples of one short stage at once.
    fn process_n(&mut self, data: &mut [f32], ch: usize) {
        const RUN: usize = 64;
        let mode = self.adaa_mode();
        let [gain_loop, drive_loop] = n_loops();
        let dc_a = self.dc_a;
        let st = &mut self.n_adaa[ch];
        let (dc1, dc2) = (&mut self.n_dc1[ch], &mut self.n_dc2[ch]);
        let mut t = [0.0f64; RUN];
        for run in data.chunks_mut(RUN) {
            let t = &mut t[..run.len()];
            for (x, y) in run.iter().zip(t.iter_mut()) {
                let v0 = *x as f64;
                let v = st[0].step(v0, core_saturate(v0, 2.0), adaa::core_saturate_f(v0, 2.0), 1.0, mode);
                *y = gain_loop.process(v);
            }
            for y in t.iter_mut() {
                let mut y1 = st[1].step(*y, asym_limit(*y, 1.5, 1.1), adaa::asym_limit_f(*y, 1.5, 1.1), 1.0, mode);
                *dc1 += dc_a * (y1 - *dc1);
                y1 -= *dc1;
                *y = drive_loop.process(y1);
            }
            for (x, y) in run.iter_mut().zip(t.iter()) {
                let mut y2 = st[2].step(*y, asym_limit(*y, 1.6, 1.3), adaa::asym_limit_f(*y, 1.6, 1.3), 1.0, mode);
                *dc2 += dc_a * (y2 - *dc2);
                y2 -= *dc2;
                *x = st[3].step(y2, core_saturate(y2, 2.5), adaa::core_saturate_f(y2, 2.5), 1.0, mode) as f32;
            }
        }
    }

    fn config_circuits<C: Circuit>(circuits: &mut [C; MAX_CH], gain_set: &mut [bool; MAX_CH], sr: f64, ok: bool, full_scale: f64) {
        for (c, set) in circuits.iter_mut().zip(gain_set.iter_mut()) {
            if ok {
                c.restore_dc_at(sr);
                c.set_full_scale_volts(full_scale);
            }
            *set = false;
        }
    }

    fn reset_adaa(&mut self) {
        for ch in 0..MAX_CH {
            self.n_adaa[ch].iter_mut().for_each(Residual::reset);
            self.b_adaa[ch].iter_mut().for_each(Residual::reset);
            self.f_adaa[ch].iter_mut().for_each(Residual::reset);
            self.a_adaa[ch].reset();
        }
    }

    fn adaa_mode(&self) -> Mode {
        if self.adaa_on {
            Mode::On
        } else {
            Mode::Off
        }
    }

    fn ensure_config(&mut self, t: PreampType, on: bool) {
        if self.configured == Some((t, on)) {
            return;
        }
        self.configured = Some((t, on));
        self.reset_adaa();
        let sr = self.sr;
        match t {
            PreampType::NType => {
                self.n_dc1 = [0.0; MAX_CH];
                self.n_dc2 = [0.0; MAX_CH];
                if on {
                    Self::config_circuits(&mut self.n_circ, &mut self.gain_set, sr, self.n_ok, N_FULL_SCALE);
                }
            }
            PreampType::AType => {
                if on {
                    Self::config_circuits(&mut self.a_circ, &mut self.gain_set, sr, self.a_ok, A_FULL_SCALE);
                }
            }
            PreampType::Brit => {
                // Coupling/servo high-pass poles: 2.2 uF into 100 k, 470 k into 2 x 470 nF, 100 uF into 10 k.
                let coef = |f: f64| 1.0 - (-2.0 * PI * f / sr).exp();
                self.brit_a = [coef(0.72), coef(0.36), coef(0.16)];
                self.brit = [[0.0; 3]; MAX_CH];
                if on {
                    Self::config_circuits(&mut self.b_circ, &mut self.gain_set, sr, self.b_ok, BRIT_FULL_SCALE);
                }
            }
            PreampType::Off => {}
            PreampType::Fsf => {
                // The transformer band limits of the static fallback, with 1.3.0's Q (not 1/sqrt(2)).
                #[allow(clippy::approx_constant)]
                let q = 0.7071;
                let hp = biquad::high_pass(sr, 15.0, q);
                let lp = biquad::low_pass(sr, biquad::safe_freq(sr, 24000.0), q);
                for ch in 0..MAX_CH {
                    self.hp[ch].c = hp;
                    self.hp[ch].reset();
                    self.lp[ch].c = lp;
                    self.lp[ch].reset();
                }
                if on {
                    Self::config_circuits(&mut self.f_circ, &mut self.gain_set, sr, self.f_ok, FSF_FULL_SCALE);
                }
            }
        }
    }
}

/// The four netlists, solved and calibrated at the fixed internal rate. That takes about a second and
/// gives the same result every time, so it is done once per process and copied into each instance.
struct Netlists {
    n: [NType; MAX_CH],
    b: [Brit; MAX_CH],
    f: [Fsf; MAX_CH],
    a: [AType; MAX_CH],
    ok: [bool; 4],
}

fn netlists() -> &'static Netlists {
    static NETLISTS: std::sync::OnceLock<Netlists> = std::sync::OnceLock::new();
    NETLISTS.get_or_init(|| {
        let mut x = Netlists { n: Default::default(), b: Default::default(), f: Default::default(), a: Default::default(), ok: [false; 4] };
        x.ok[0] = x.n[0].prepare(CIRCUIT_RATE) & x.n[1].prepare(CIRCUIT_RATE);
        x.ok[1] = x.b[0].prepare(CIRCUIT_RATE) & x.b[1].prepare(CIRCUIT_RATE);
        let (first, rest) = x.f.split_at_mut(1);
        x.ok[2] = first[0].prepare(CIRCUIT_RATE) && rest[0].prepare_like(&first[0], CIRCUIT_RATE);
        x.ok[3] = x.a[0].prepare(CIRCUIT_RATE) & x.a[1].prepare(CIRCUIT_RATE);
        x
    })
}

/// Both channels of a stereo pair through their netlists, the two solvers stepped together
/// (`Solver::step_pair`). Each channel gets what `process_circuit` gives it alone.
fn process_circuit_pair<C: Circuit>(circuits: &mut [C; MAX_CH], gain_set: &mut [bool; MAX_CH], l: &mut [f32], r: &mut [f32]) {
    let [a, b] = circuits;
    for (xl, xr) in l.iter_mut().zip(r.iter_mut()) {
        if !gain_set[0] {
            a.set_gain(1.0);
            gain_set[0] = true;
        }
        if !gain_set[1] {
            b.set_gain(1.0);
            gain_set[1] = true;
        }
        a.set_input(*xl as f64);
        b.set_input(*xr as f64);
        Solver::step_pair(a.solver(), b.solver());
        *xl = circuit_output(a, &mut gain_set[0]);
        *xr = circuit_output(b, &mut gain_set[1]);
    }
}

/// The circuit's output sample; a circuit that left the finite range goes back to its operating point.
fn circuit_output<C: Circuit>(c: &mut C, gain_set: &mut bool) -> f32 {
    let y = c.output();
    if y.is_finite() {
        y as f32
    } else {
        c.restore_dc();
        *gain_set = false;
        0.0
    }
}

/// Full netlist simulation at the running rate, at OpenPreamp's fixed 0 dB circuit gain.
fn process_circuit<C: Circuit>(c: &mut C, gain_set: &mut bool, data: &mut [f32]) {
    for x in data.iter_mut() {
        if !*gain_set {
            c.set_gain(1.0);
            *gain_set = true;
        }
        let y = c.process(*x as f64);
        *x = if y.is_finite() {
            y as f32
        } else {
            c.restore_dc();
            *gain_set = false;
            0.0
        };
    }
}

/// One N-Type transistor gain stage inside its feedback loop: y = h(x - beta y), with
/// h(v) = a0 (I(v v_s) - 1) / v_s and I the leg current. At the fixed 0 dB drive that is a fixed curve
/// of x, so it is tabulated once (the per-sample Newton solve cost about 60 `exp` a sample).
struct Loop {
    beta: f64,
    a0: f64,
    kappa: f64,
    table: Curve,
}

const N_V_S: f64 = 20.0;

impl Loop {
    fn new(a0: f64, kappa: f64) -> Self {
        // Unity closed-loop gain at 0 dB drive.
        let beta = 1.0 - 1.0 / (a0 / (1.0 + kappa));
        Self { beta, a0, kappa, table: Curve::build(16.0, |x| loop_root(x, beta, a0, kappa)) }
    }

    #[inline]
    fn process(&self, x: f64) -> f64 {
        if x.abs() < self.table.limit {
            self.table.lookup(x)
        } else {
            loop_root(x, self.beta, self.a0, self.kappa)
        }
    }
}

/// The loop's root, by bisection: y - h(x - beta y) rises with y, and h >= -a0 / v_s puts the root
/// above -16 V. Clamped to the stage's +-8 V swing, as the Newton solve was. Bounded work.
fn loop_root(x: f64, beta: f64, a0: f64, kappa: f64) -> f64 {
    let (mut lo, mut hi) = (-16.0f64, 16.0f64);
    for _ in 0..64 {
        let y = 0.5 * (lo + hi);
        let h = a0 * (solve_leg((x - beta * y) * N_V_S, kappa) - 1.0) / N_V_S;
        if y < h {
            lo = y;
        } else {
            hi = y;
        }
    }
    (0.5 * (lo + hi)).clamp(-8.0, 8.0)
}

/// The input stage (a0 300, kappa 0.5) and the driver (a0 60, kappa 2), built once per process;
/// `prepare` builds them so the audio thread never does.
fn n_loops() -> &'static [Loop; 2] {
    static LOOPS: std::sync::OnceLock<[Loop; 2]> = std::sync::OnceLock::new();
    LOOPS.get_or_init(|| [Loop::new(300.0, 0.5), Loop::new(60.0, 2.0)])
}

/// Transformer core: unity small-signal slope, saturating smoothly.
#[inline]
fn core_saturate(v: f64, sat: f64) -> f64 {
    let r = v / sat;
    v / (1.0 + r * r).sqrt()
}

#[inline]
fn asym_limit(v: f64, pos: f64, neg: f64) -> f64 {
    rail_limit(v, if v >= 0.0 { pos } else { neg })
}

/// Brit's input legs (kappa 19) as a table: `solve_leg` costs seven `exp` and the model needs two
/// legs a sample. Cubic Hermite on a uniform grid (the slope is known exactly: I / (1 + kappa I)),
/// within 1e-10 of the solve; the solve itself beyond the grid (inputs above +6 dBFS).
struct LegTable {
    value: Box<[f64]>,
    slope: Box<[f64]>,
}

const BRIT_KAPPA: f64 = 19.0;
const LEG_MAX: f64 = 40.0;
const LEG_PER_VOLT: f64 = 128.0;

impl LegTable {
    fn new() -> Self {
        let n = (2.0 * LEG_MAX * LEG_PER_VOLT) as usize + 1;
        let value: Box<[f64]> = (0..n).map(|i| solve_leg(i as f64 / LEG_PER_VOLT - LEG_MAX, BRIT_KAPPA)).collect();
        let slope = value.iter().map(|i| i / (1.0 + BRIT_KAPPA * i) / LEG_PER_VOLT).collect();
        Self { value, slope }
    }

    #[inline]
    fn leg(&self, v: f64) -> f64 {
        let u = (v + LEG_MAX) * LEG_PER_VOLT;
        // Negated so NaN takes the solve too.
        if !(u >= 0.0 && u < (self.value.len() - 1) as f64) {
            return solve_leg(v, BRIT_KAPPA);
        }
        let i = u as usize;
        let s = u - i as f64;
        let (s2, s3) = (s * s, s * s * s);
        match (self.value.get(i..i + 2), self.slope.get(i..i + 2)) {
            (Some(y), Some(d)) => (2.0 * s3 - 3.0 * s2 + 1.0) * y[0] + (s3 - 2.0 * s2 + s) * d[0] + (3.0 * s2 - 2.0 * s3) * y[1] + (s3 - s2) * d[1],
            _ => solve_leg(v, BRIT_KAPPA),
        }
    }
}

/// Built once per process; `prepare` builds it so the audio thread never does.
fn leg_table() -> &'static LegTable {
    static TABLE: std::sync::OnceLock<LegTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(LegTable::new)
}

/// One transistor leg: solves w + kappa (e^w - 1) = v and returns e^w (relative collector current).
#[inline]
fn solve_leg(v: f64, kappa: f64) -> f64 {
    let mut w = if v >= 0.0 { if kappa > 1e-9 { v.min((v / kappa).ln_1p()) } else { v } } else { 0.0 };
    for _ in 0..6 {
        if w > 20.0 {
            w = 20.0;
        }
        let e = w.exp();
        w -= (w + kappa * (e - 1.0) - v) / (1.0 + kappa * e);
    }
    w.min(20.0).exp()
}

/// Op-amp output limit: unity slope below the rails, hard knee at them.
#[inline]
fn rail_limit(v: f64, rail: f64) -> f64 {
    let t = v.abs() / rail;
    let t2 = t * t;
    let t4 = t2 * t2;
    v / (1.0 + t4 * t4).sqrt().sqrt().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_leg_table_follows_the_solve() {
        let t = leg_table();
        let mut worst = 0.0f64;
        for i in 0..=2_000_000 {
            let v = -45.0 + 90.0 * i as f64 / 2_000_000.0;
            worst = worst.max((t.leg(v) - solve_leg(v, BRIT_KAPPA)).abs());
        }
        assert!(worst < 1e-10, "{worst:e}");
        assert_eq!(t.leg(f64::NAN).is_nan(), solve_leg(f64::NAN, BRIT_KAPPA).is_nan());
    }
}
