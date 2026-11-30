//! The reduced "Circuit" engine: a fixed topology (nonlinear transformer -> bounded stage -> coupling
//! -> bounded stage -> nonlinear transformer -> fitted linear response) whose implicit maps are built
//! when prepared, so the audio path has no Newton solve. Coefficients come from
//! `tools/fit_reduced_physical.py` (offline circuit captures).
// The fitted coefficients and constants exactly as the fit and 1.3.0's C++ wrote them.
#![allow(clippy::excessive_precision, clippy::approx_constant)]

use super::adaa::{CurveAdaa, IntegratedCurve};
use std::f64::consts::PI;

struct Model {
    p: [f64; 16],
    weights: [f64; 10],
}

#[rustfmt::skip]
const MODELS: [Model; 4] = [
    Model{p:[3.4635620060464252, -4.8283137373023015, 0.10749537422501478, 2.2199327312632549, 1.1397880378873568, -0.029999999999999995, 1.1909050925211386, 1.7211884396124519, -0.017126380861760354, 0.10000000006635328, -2.3025850929940455, 0.0, -6.9077552689821369, 0.80000000000000004, 1.5, -3.912023005428146], weights:[-0.051027014700247141, 1.0147285960960135, 0.04071772676604607, -0.0059189324142149774, 0.0024807350872779132, -0.0020380267175612505, 0.0043601357573329084, -0.017739953837939821, 0.084253147706033066, -0.31347742342023738]},
    Model{p:[9.2962668098380448, -2.5257286443082561, 1.6936183079101188, 3.5103374495383433, 1.0000000000000002, -0.10261805476027283, 1.3157129886567915, 1.0000000000000002, 0.11389376635083946, 2.5952738000312099, -3.8164150872894944, -0.48093753649140608, 7.8186794213314679, 0.68742639828395058, 2.0131208456335976, -2.3025850929940459], weights:[-1.8843530577138612, 1.2927099998502976, -0.40943183105429837, 0.0027759455253449764, -0.010824865052649636, 0.023944680997115157, -0.089464355446908464, 0.47042890169751689, 2.5367318143239634, -2.7109996031392112]},
    Model{p:[1.9614899944826065, -4.953569656149865, 1.8561247328110924, 1.0696904621666117, 7.9999999999874962, 0.0036411182125808822, 7.9997518321322403, 1.6059162184053761, -0.029999999999962529, 0.20391573737158439, -4.4171902703519503, 0.049999999999999378, -6.9077552689821369, 0.80000000000000004, 1.5, -3.912023005428146], weights:[1.3627500197009728, -0.35611127079856253, -0.0069700486636494145, 0.0010904593692582162, 0.0019987915469679572, -0.0052338951191835568, 0.023123884508892554, -0.44461342716640428, -0.27037431958792046, -0.047303148536259297]},
    Model{p:[9.2501948715265812, -4.4755449796119198, 3.1945180386784315, 1.5875287426440445, 7.9918439699616304, -0.001676205733051292, 1.6035332212564208, 7.999890999403342, 0.016908987970914814, 0.10000000000124405, -5.2983172994097094, -0.049999980609684198, -6.9077552689821369, 0.80000000000000004, 1.5, -3.912023005428146], weights:[0.27975041596629024, 0.64799912308206076, 0.070625193653605672, 0.0019381303978547751, 0.00014124292583202525, -0.0010931062654800352, 0.0041586752169487625, -0.019728494692957451, 0.098263306261785532, -0.37213236771910446]},
];

const RESPONSE_POLES: [f64; 10] = [0.3, 2.0, 15.0, 60.0, 250.0, 1000.0, 4000.0, 12000.0, 30000.0, 80000.0];

#[derive(Clone, Copy)]
struct Spec {
    input_hz: f64,
    input_flux: f64,
    input_ratio: f64,
    coupling_hz: f64,
    coupling_charge_hz: f64,
    coupling_threshold: f64,
    coupling_gate: f64,
    coupling_release: f64,
    rail1: f64,
    order1: f64,
    bias1: f64,
    rail2: f64,
    order2: f64,
    bias2: f64,
    output_hz: f64,
    output_flux: f64,
    output_ratio: f64,
    output_bias: f64,
    input_core: bool,
    output_core: bool,
    weights: [f64; 10],
    pre_share: [f64; 2],
}

impl Spec {
    fn for_model(model: usize) -> Self {
        let m = &MODELS[model];
        let p = &m.p;
        let mut s = Spec {
            input_hz: p[0],
            input_flux: p[1].exp(),
            input_ratio: 0.05,
            coupling_hz: p[2],
            coupling_charge_hz: 0.0,
            coupling_threshold: 1.0,
            coupling_gate: 1.5,
            coupling_release: 0.02,
            rail1: p[3],
            order1: p[4],
            bias1: p[5],
            rail2: p[6],
            order2: p[7],
            bias2: p[8],
            output_hz: p[9],
            output_flux: p[10].exp(),
            output_ratio: if model == 1 { 0.075 } else { 0.1 },
            output_bias: p[11],
            input_core: model != 0,
            output_core: model != 0,
            weights: m.weights,
            pre_share: PRE_SHARE[model],
        };
        if model == 1 {
            s.coupling_charge_hz = p[12].exp();
            s.coupling_threshold = p[13];
            s.coupling_gate = p[14];
            s.coupling_release = p[15].exp();
        }
        s
    }
}

const CURVE: usize = 2049;

/// Warped table with Catmull-Rom interpolation.
pub(super) struct Curve {
    values: Box<[f64; CURVE]>,
    pub(super) limit: f64,
    warped_limit: f64,
    scale: f64,
}

impl Curve {
    pub(super) fn build(extent: f64, f: impl Fn(f64) -> f64) -> Self {
        let warped_limit = extent / (1.0 + extent);
        let scale = (CURVE - 1) as f64 / (2.0 * warped_limit);
        let mut values = Box::new([0.0; CURVE]);
        for (i, v) in values.iter_mut().enumerate() {
            let u = -warped_limit + i as f64 / scale;
            *v = f(u / (1.0 - u.abs()));
        }
        Self { values, limit: extent, warped_limit, scale }
    }

    #[inline]
    pub(super) fn lookup(&self, x: f64) -> f64 {
        let u = x / (1.0 + x.abs());
        let position = ((u + self.warped_limit) * self.scale).clamp(0.0, (CURVE - 1) as f64);
        let i = (position as usize).min(CURVE - 2);
        let t = position - i as f64;
        let v = &self.values;
        if i == 0 || i >= CURVE - 2 {
            return v[i] + t * (v[i + 1] - v[i]);
        }
        let (a, b, c, d) = (v[i - 1], v[i], v[i + 1], v[i + 2]);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }
}

struct Clip {
    curve: Curve,
    integrated: IntegratedCurve,
    rail: f64,
    order: f64,
    bias: f64,
    offset: f64,
    slope: f64,
}

impl Clip {
    fn exact_with(rail: f64, order: f64, bias: f64, offset: f64, slope: f64, x: f64) -> f64 {
        let v = x + rail * bias;
        let t = (v / rail).abs();
        let clip = if t > 1e6 { rail.copysign(v) } else { v / (1.0 + t.powf(2.0 * order)).powf(1.0 / (2.0 * order)) };
        (clip - offset) / slope
    }

    fn new(rail: f64, order: f64, bias: f64) -> Self {
        let offset = rail * bias / (1.0 + bias.abs().powf(2.0 * order)).powf(1.0 / (2.0 * order));
        let slope = (1.0 + bias.abs().powf(2.0 * order)).powf(-1.0 - 1.0 / (2.0 * order));
        let f = |x: f64| Self::exact_with(rail, order, bias, offset, slope, x);
        let curve = Curve::build(64.0, f);
        let integrated = IntegratedCurve::new(64.0, f);
        Self { curve, integrated, rail, order, bias, offset, slope }
    }

    #[inline]
    fn process(&self, x: f64) -> f64 {
        if x.abs() < self.curve.limit {
            self.curve.lookup(x)
        } else {
            Self::exact_with(self.rail, self.order, self.bias, self.offset, self.slope, x)
        }
    }
}

#[derive(Default)]
struct Transformer {
    inverse: Option<Curve>,
    a: f64,
    b: f64,
    positive: f64,
    negative: f64,
    tail_slope: f64,
}

impl Transformer {
    fn new(rate: f64, hz: f64, flux: f64, ratio: f64, dc_bias: f64) -> Self {
        let a = PI * hz / rate;
        let b = 0.5 / (rate * flux);
        let r = ratio;
        let origin = dc_bias.tanh();
        let slope = r + (1.0 - r) * (1.0 - origin * origin);
        let tail_slope = r / slope + a;
        let positive = (1.0 - r) * (1.0 - origin) / slope;
        let negative = (1.0 - r) * (-1.0 - origin) / slope;
        let phi = |q: f64| (r * q + (1.0 - r) * ((q + dc_bias).tanh() - origin)) / slope;
        let inverse = Curve::build(8.0, |w| {
            if w == 0.0 {
                return 0.0;
            }
            let mut lo = (w - positive.max(negative)) / tail_slope - 1.0;
            let mut hi = (w - positive.min(negative)) / tail_slope + 1.0;
            for _ in 0..55 {
                let mid = 0.5 * (lo + hi);
                if phi(mid) + a * mid < w {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            0.5 * (lo + hi)
        });
        Self { inverse: Some(inverse), a, b, positive, negative, tail_slope }
    }

    #[inline]
    fn process(&self, input: f64, state: &mut f64) -> f64 {
        let Some(inv) = self.inverse.as_ref() else { return input };
        let w = *state + self.b * input;
        let q = if w.abs() < inv.limit { inv.lookup(w) } else { (w - if w > 0.0 { self.positive } else { self.negative }) / self.tail_slope };
        let output = input - (self.a / self.b) * q;
        *state += 2.0 * self.b * output;
        output
    }
}

/// Everything one model needs at one rate. Built in `prepare`; immutable afterwards.
pub struct Coefficients {
    spec: Spec,
    first: Clip,
    second: Clip,
    input: Transformer,
    output: Transformer,
    input_g: f64,
    coupling_g: f64,
    output_g: f64,
    coupling_a: f64,
    coupling_d: f64,
    envelope_release: f64,
    response_g: [f64; 10],
    emphasis: [Emphasis; 2],
}

impl Coefficients {
    /// `rate` is the session rate times `factor`.
    fn new(rate: f64, factor: usize, spec: Spec) -> Self {
        let g = |hz: f64| {
            let t = PI * hz / rate;
            t / (1.0 + t)
        };
        let mut response_g = [0.0; 10];
        for (r, p) in response_g.iter_mut().zip(RESPONSE_POLES) {
            *r = g(p);
        }
        Self {
            first: Clip::new(spec.rail1, spec.order1, spec.bias1),
            second: Clip::new(spec.rail2, spec.order2, spec.bias2),
            input: if spec.input_core { Transformer::new(rate, spec.input_hz, spec.input_flux, spec.input_ratio, 0.0) } else { Transformer::default() },
            output: if spec.output_core { Transformer::new(rate, spec.output_hz, spec.output_flux, spec.output_ratio, spec.output_bias) } else { Transformer::default() },
            input_g: g(spec.input_hz),
            coupling_g: g(spec.coupling_hz),
            output_g: g(spec.output_hz),
            coupling_a: PI * spec.coupling_hz / rate,
            coupling_d: PI * spec.coupling_charge_hz / rate,
            envelope_release: (-1.0 / (rate * spec.coupling_release)).exp(),
            response_g,
            emphasis: if factor > 1 { let p = EMPHASIS_POLE[usize::from(factor > 2)]; spec.pre_share.map(|share| Emphasis::new(p, share)) } else { Default::default() },
            spec,
        }
    }
}

/// The four models (Brit, N-Type, FSF, A-Type) at the session rate times 1, 2 and 4, each with its ADAA
/// tables and top-end filters (ADAA runs at every rate; the method is chosen per model and rate).
pub struct Bank {
    coefficients: Vec<Coefficients>,
}

impl Bank {
    pub fn new(session_rate: f64) -> Self {
        let mut coefficients = Vec::with_capacity(12);
        for rate_index in 0..3 {
            for model in 0..4 {
                coefficients.push(Coefficients::new(session_rate * (1 << rate_index) as f64, 1 << rate_index, Spec::for_model(model)));
            }
        }
        Self { coefficients }
    }

    /// `model` is 0 Brit, 1 N-Type, 2 FSF, 3 A-Type; `factor` the oversampling factor.
    pub fn get(&self, model: usize, factor: usize) -> &Coefficients {
        let rate_index = match factor {
            4.. => 2,
            2 | 3 => 1,
            _ => 0,
        };
        &self.coefficients[rate_index * 4 + model.min(3)]
    }
}

/// Pole of the top-end restoring filters at 2x and at 4x. Closer to 1 is flatter in the audio band
/// (0.9 and 0.8 leave -0.014 dB at 20 kHz over both stages) but rings longer at the oversampled Nyquist.
const EMPHASIS_POLE: [f64; 2] = [0.9, 0.8];

/// Per model and stage: the share of the top-end correction applied before the clip; the rest comes
/// after it. Measured choices (qa/2026-11-26-rust-port, ADAA section):
/// - Brit, N-Type, A-Type: all of it before the first clip and after the second, so nothing boosted
///   sits between the clips (a boost there drives the second clip harder and it aliases more).
/// - FSF: its second stage stays linear, so the first clip gets the split that keeps a hot top end
///   at its level without ADAA: two thirds before (the input is read as straight lines between
///   samples), one third after (the mean over one sample).
const PRE_SHARE: [[f64; 2]; 4] = [[1.0, 0.0], [1.0, 0.0], [2.0 / 3.0, 0.0], [1.0, 0.0]];

/// Plain ADAA averages two samples of a clean signal: cos(w/2), -2.0 dB at 20 kHz at 2x for each
/// stage. Two one-pole filters around the clip undo it: together (1 + p) / (1 + p z^-1), which also
/// takes back the half sample of delay. Unlike the residual split, a hot top end cannot pass
/// around the clipper.
#[derive(Clone, Copy, Default)]
struct Emphasis {
    /// Pole of the filter before the clip; the filter after it cancels this pole with a zero.
    q: f64,
    p: f64,
    gain: f64,
}

impl Emphasis {
    fn new(p: f64, share: f64) -> Self {
        // A one-pole boost has |H|^2 = 1 / (1 - k c), c = 1 - cos w, k = 2 q / (1 + q)^2; the share
        // divides k, so both filters keep the shape of the whole correction.
        let k = share * 2.0 * p / ((1.0 + p) * (1.0 + p));
        let q = if k > 1e-9 { (1.0 - k - (1.0 - 2.0 * k).sqrt()) / k } else { 0.0 };
        Self { q, p, gain: (1.0 + p) / (1.0 + q) }
    }
}

/// ADAA state of one clip stage.
#[derive(Default, Clone, Copy)]
struct Stage {
    adaa: CurveAdaa,
    pre: f64,
    post_x: f64,
    post_y: f64,
}

/// One bounded stage. At 1x, 1.3.0's ADAA (so 1x nulls against it). Oversampled: the plain mean of
/// the whole curve between top-end filters set per model and rate (see [`Emphasis`]).
#[inline(always)]
fn clip(stage: &Clip, e: &Emphasis, x: f64, adaa: bool, factor: usize, s: &mut Stage) -> f64 {
    match (adaa, factor) {
        (false, _) => stage.process(x),
        (true, 1) => s.adaa.process(x, &stage.integrated),
        _ => {
            s.pre = (1.0 + e.q) * x - e.q * s.pre;
            let mean = s.adaa.mean(s.pre, &stage.integrated);
            s.post_y = e.gain * (mean + e.q * s.post_x) - e.p * s.post_y;
            s.post_x = mean;
            s.post_y
        }
    }
}

#[inline(always)]
fn highpass(x: f64, state: &mut f64, g: f64) -> f64 {
    let v = (x - *state) * g;
    let low = v + *state;
    *state = low + v;
    x - low
}

/// Per-channel state of the reduced engine. Holds a model index and factor, not a reference, so it
/// can live beside the bank.
#[derive(Default, Clone, Copy)]
pub struct Kernel {
    model: usize,
    factor: usize,
    use_adaa: bool,
    first: Stage,
    second: Stage,
    input_state: f64,
    coupling_state: f64,
    output_state: f64,
    envelope: f64,
    response: [f64; 10],
}

impl Kernel {
    pub fn configure(&mut self, model: usize, factor: usize, antialias: bool) {
        self.model = model;
        self.factor = factor;
        self.use_adaa = antialias;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.input_state = 0.0;
        self.coupling_state = 0.0;
        self.output_state = 0.0;
        self.envelope = 0.0;
        self.response = [0.0; 10];
        self.first = Stage::default();
        self.second = Stage::default();
    }

    #[inline]
    pub fn process(&mut self, bank: &Bank, x: f64) -> f64 {
        if !x.is_finite() {
            self.reset();
            return 0.0;
        }
        let c = bank.get(self.model, self.factor);
        let mut v = if c.spec.input_core { c.input.process(x, &mut self.input_state) } else { highpass(x, &mut self.input_state, c.input_g) };
        v = clip(&c.first, &c.emphasis[0], v, self.use_adaa, self.factor, &mut self.first);
        if c.spec.coupling_charge_hz > 0.0 {
            // Reduced transistor input loading: a passive quadratic port with an explicit
            // trapezoidal solution, no runtime Newton solve.
            self.envelope = x.abs().max(self.envelope * c.envelope_release);
            let gate = ((self.envelope - c.spec.coupling_gate) / c.spec.coupling_gate).clamp(0.0, 1.0);
            let d = c.coupling_d * gate * gate * (3.0 - 2.0 * gate);
            let rhs = v - self.coupling_state;
            let a = 1.0 + c.coupling_a;
            let mut coupled = rhs / a;
            if coupled > c.spec.coupling_threshold {
                let delta = rhs - a * c.spec.coupling_threshold;
                coupled = c.spec.coupling_threshold + 2.0 * delta / (a + (a * a + 4.0 * d * delta).sqrt());
            }
            self.coupling_state = 2.0 * (v - coupled) - self.coupling_state;
            v = coupled;
        } else {
            v = highpass(v, &mut self.coupling_state, c.coupling_g);
        }
        v = clip(&c.second, &c.emphasis[1], v, self.use_adaa, self.factor, &mut self.second);
        v = if c.spec.output_core { c.output.process(v, &mut self.output_state) } else { highpass(v, &mut self.output_state, c.output_g) };
        // fitted linear response: a weighted sum of one-pole high passes
        // summed in two lanes (even, odd) as the 1.6.x NEON path did, so the result is bit-identical
        let (mut even, mut odd) = (0.0, 0.0);
        for i in (0..10).step_by(2) {
            even += c.spec.weights[i] * highpass(v, &mut self.response[i], c.response_g[i]);
            odd += c.spec.weights[i + 1] * highpass(v, &mut self.response[i + 1], c.response_g[i + 1]);
        }
        even + odd
    }
}

impl Kernel {
    /// [`Kernel::process`] over a block. Brit (no transformer cores) runs stage by stage over runs of
    /// samples: the stages share no state, so every sample sees the same arithmetic in the same order.
    pub fn process_block(&mut self, bank: &Bank, data: &mut [f32]) {
        const RUN: usize = 64;
        let c = bank.get(self.model, self.factor);
        if c.spec.input_core || c.spec.output_core || c.spec.coupling_charge_hz > 0.0 {
            // The transformer recursions bound these models (stage by stage measured slower): one
            // sample at a time.
            for x in data.iter_mut() {
                *x = self.process(bank, *x as f64) as f32;
            }
            return;
        }
        let (adaa, factor) = (self.use_adaa, self.factor);
        let mut t = [0.0f64; RUN];
        for run in data.chunks_mut(RUN) {
            let t = &mut t[..run.len()];
            for (x, v) in run.iter().zip(t.iter_mut()) {
                let x = *x as f64;
                if !x.is_finite() {
                    self.input_state = 0.0;
                    self.first = Stage::default();
                    continue;
                }
                let u = highpass(x, &mut self.input_state, c.input_g);
                *v = clip(&c.first, &c.emphasis[0], u, adaa, factor, &mut self.first);
            }
            for (x, v) in run.iter().zip(t.iter_mut()) {
                if !(*x as f64).is_finite() {
                    self.coupling_state = 0.0;
                    self.envelope = 0.0;
                    self.second = Stage::default();
                    continue;
                }
                let w = highpass(*v, &mut self.coupling_state, c.coupling_g);
                *v = clip(&c.second, &c.emphasis[1], w, adaa, factor, &mut self.second);
            }
            for (x, &v) in run.iter_mut().zip(t.iter()) {
                if !(*x as f64).is_finite() {
                    self.output_state = 0.0;
                    self.response = [0.0; 10];
                    *x = 0.0;
                    continue;
                }
                let v = highpass(v, &mut self.output_state, c.output_g);
                let (mut even, mut odd) = (0.0, 0.0);
                for i in (0..10).step_by(2) {
                    even += c.spec.weights[i] * highpass(v, &mut self.response[i], c.response_g[i]);
                    odd += c.spec.weights[i + 1] * highpass(v, &mut self.response[i + 1], c.response_g[i + 1]);
                }
                *x = (even + odd) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(bank: &Bank, k: &mut Kernel, hz: f64, rate: f64, n: usize) -> Vec<f64> {
        (0..n).map(|i| k.process(bank, 0.01 * (2.0 * PI * hz * i as f64 / rate).sin())).collect()
    }

    fn rms(y: &[f64]) -> f64 {
        (y.iter().map(|v| v * v).sum::<f64>() / y.len() as f64).sqrt()
    }

    #[test]
    fn oversampled_adaa_keeps_a_quiet_top_end() {
        let bank = Bank::new(48000.0);
        for model in 0..4 {
            for factor in [2usize, 4] {
                let level = |adaa: bool| {
                    let mut k = Kernel::default();
                    k.configure(model, factor, adaa);
                    // 20 kHz: 4.8 samples a cycle at 2x, so 48000 samples hold whole cycles.
                    rms(&tone(&bank, &mut k, 20000.0, 48000.0 * factor as f64, 96000)[48000..])
                };
                let db = 20.0 * (level(true) / level(false)).log10();
                assert!(db.abs() < 0.05, "model {model} {factor}x: {db} dB");
            }
        }
    }

    #[test]
    fn a_model_switch_leaves_no_adaa_state() {
        let bank = Bank::new(48000.0);
        let mut used = Kernel::default();
        used.configure(1, 2, true);
        tone(&bank, &mut used, 5000.0, 96000.0, 1000);
        used.configure(3, 4, true);
        let mut fresh = Kernel::default();
        fresh.configure(3, 4, true);
        assert_eq!(tone(&bank, &mut used, 5000.0, 192000.0, 1000), tone(&bank, &mut fresh, 5000.0, 192000.0, 1000));
    }
}
