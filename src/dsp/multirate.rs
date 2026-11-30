//! 1x / 2x / 4x oversampling around the preamp, as OpenPreamp 1.3.0 ran it: 2x with a minimum-phase
//! anti-alias filter (1.3.0: polyphase IIR; low latency, no pre-ringing) and 4x with a linear-phase
//! one (1.3.0: equiripple FIR). Each 2x stage is a polyphase FIR whose taps come from the SDK's
//! designs (Kaiser low pass, and its minimum-phase factoring), as in HybridEQ's port. The first stage
//! carries the steep transition; later ones are cheap. The responses differ in detail from JUCE's.

use openplugin::dsp::{design_kaiser, fir_group_delay, FirKind, MinPhaseHalfband};

/// Passband edge as a share of the session rate; the stopband starts at its mirror image.
const PASSBAND: f64 = 0.45;
const STOPBAND_DB: f64 = 100.0;

/// One polyphase branch: a dot product, or a single tap. A half-band design leaves one branch
/// with only its centre tap (the others are zero to f32 rounding), which is then a plain delay.
enum Phase {
    Taps(Vec<f64>),
    Single(usize, f64),
}

impl Phase {
    fn new(taps: Vec<f64>) -> Self {
        let peak = taps.iter().fold(0.0f64, |m, t| m.max(t.abs()));
        let mut live = taps.iter().enumerate().filter(|(_, t)| t.abs() > 1e-7 * peak);
        match (live.next(), live.next()) {
            (Some((i, &t)), None) => Phase::Single(i, t),
            _ => Phase::Taps(taps),
        }
    }
}

/// Outputs computed side by side. Each lane adds up its own dot product in the original order
/// (taps ascending, from -0.0), so the result is bit for bit that of one output at a time; the
/// lanes only give the core independent additions to overlap.
const LANES: usize = 8;

/// Input history then the block, oldest first: `buf[hist - 1 + i - j]` is x[i - j] when `hist`
/// samples of history precede the block.
struct Line {
    buf: Vec<f64>,
    hist: usize,
}

impl Line {
    fn new(hist: usize, max_block: usize) -> Self {
        Self { buf: vec![0.0; hist + max_block], hist }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    #[inline]
    fn load(&mut self, input: impl Iterator<Item = f32>) {
        for (d, x) in self.buf[self.hist..].iter_mut().zip(input) {
            *d = x as f64;
        }
    }
    /// Keeps the newest `hist` samples after a block of `n`.
    #[inline]
    fn advance(&mut self, n: usize) {
        self.buf.copy_within(n..n + self.hist, 0);
    }
}

/// out(i, a, b) for i in 0..count, a = sum_j ta[j] x_a[i - j], b = sum_j tb[j] x_b[i - j], where
/// x_a[i - j] = la[oa + i - j] (and likewise b).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn fir2(la: &[f64], oa: usize, ta: &[f64], lb: &[f64], ob: usize, tb: &[f64], count: usize, mut out: impl FnMut(usize, f64, f64)) {
    let k = ta.len().min(tb.len());
    let mut i = 0;
    while i + LANES <= count {
        let (mut a, mut b) = ([-0.0f64; LANES], [-0.0f64; LANES]);
        for j in 0..k {
            let (ca, cb) = (ta[j], tb[j]);
            let xa = &la[oa + i - j..][..LANES];
            let xb = &lb[ob + i - j..][..LANES];
            for ((a, b), (xa, xb)) in a.iter_mut().zip(b.iter_mut()).zip(xa.iter().zip(xb)) {
                *a += xa * ca;
                *b += xb * cb;
            }
        }
        for l in 0..LANES {
            out(i + l, a[l], b[l]);
        }
        i += LANES;
    }
    while i < count {
        let (mut a, mut b) = (-0.0f64, -0.0f64);
        for j in 0..k {
            a += la[oa + i - j] * ta[j];
            b += lb[ob + i - j] * tb[j];
        }
        out(i, a, b);
        i += 1;
    }
}

/// One branch over a line, any kind: the dot products side by side, or the single tap.
#[inline(always)]
fn fir1(l: &[f64], o: usize, phase: &Phase, count: usize, mut out: impl FnMut(usize, f64)) {
    match phase {
        Phase::Single(idx, t) => {
            for i in 0..count {
                out(i, l[o + i - idx] * t);
            }
        }
        Phase::Taps(taps) => {
            let k = taps.len();
            let mut i = 0;
            while i + LANES <= count {
                let mut a = [-0.0f64; LANES];
                for j in 0..k {
                    let c = taps[j];
                    let x = &l[o + i - j..][..LANES];
                    for (s, x) in a.iter_mut().zip(x) {
                        *s += x * c;
                    }
                }
                for (q, &a) in a.iter().enumerate() {
                    out(i + q, a);
                }
                i += LANES;
            }
            while i < count {
                let mut a = -0.0f64;
                for j in 0..k {
                    a += l[o + i - j] * taps[j];
                }
                out(i, a);
                i += 1;
            }
        }
    }
}

/// One 2x stage: polyphase interpolation (gain 2) and decimation with the same taps.
struct Stage {
    even: Phase,
    odd: Phase,
    k: usize,
    up: Line,
    down_even: Line,
    down_odd: Line,
}

impl Stage {
    fn new(taps: &[f64], max_in: usize) -> Self {
        let k = taps.len().div_ceil(2);
        let mut even = vec![0.0; k];
        let mut odd = vec![0.0; k];
        for (i, &t) in taps.iter().enumerate() {
            if i % 2 == 0 {
                even[i / 2] = t;
            } else {
                odd[i / 2] = t;
            }
        }
        // up: k - 1 samples of history; down: the odd phase lags the even one by a sample.
        Self { even: Phase::new(even), odd: Phase::new(odd), k, up: Line::new(k - 1, max_in), down_even: Line::new(k - 1, max_in), down_odd: Line::new(k, max_in) }
    }

    fn reset(&mut self) {
        self.up.clear();
        self.down_even.clear();
        self.down_odd.clear();
    }

    fn upsample(&mut self, input: &[f32], output: &mut [f32]) {
        let n = input.len();
        self.up.load(input.iter().copied());
        let (l, o) = (&self.up.buf[..], self.k - 1);
        match (&self.even, &self.odd) {
            (Phase::Taps(even), Phase::Taps(odd)) => fir2(l, o, even, l, o, odd, n, |i, e, d| {
                output[2 * i] = (2.0 * e) as f32;
                output[2 * i + 1] = (2.0 * d) as f32;
            }),
            (even, odd) => {
                fir1(l, o, even, n, |i, e| output[2 * i] = (2.0 * e) as f32);
                fir1(l, o, odd, n, |i, d| output[2 * i + 1] = (2.0 * d) as f32);
            }
        }
        self.up.advance(n);
    }

    fn downsample(&mut self, input: &[f32], output: &mut [f32]) {
        // y[n] = sum h[k] x[2n - k]: even taps on even samples, odd taps on the sample before
        let n = output.len();
        self.down_even.load(input.iter().step_by(2).copied());
        self.down_odd.load(input.iter().skip(1).step_by(2).copied());
        let (le, lo, o) = (&self.down_even.buf[..], &self.down_odd.buf[..], self.k - 1);
        match (&self.even, &self.odd) {
            (Phase::Taps(even), Phase::Taps(odd)) => fir2(le, o, even, lo, o, odd, n, |i, e, d| output[i] = (e + d) as f32),
            (Phase::Taps(_), Phase::Single(idx, t)) => fir1(le, o, &self.even, n, |i, e| output[i] = (e + lo[o + i - idx] * t) as f32),
            (Phase::Single(idx, t), Phase::Taps(_)) => fir1(lo, o, &self.odd, n, |i, d| output[i] = (le[o + i - idx] * t + d) as f32),
            (Phase::Single(ie, te), Phase::Single(io, to)) => {
                for i in 0..n {
                    output[i] = (le[o + i - ie] * te + lo[o + i - io] * to) as f32;
                }
            }
        }
        self.down_even.advance(n);
        self.down_odd.advance(n);
    }
}

/// The stages for one factor and filter kind, per channel.
struct Chain {
    stages: Vec<[Stage; 2]>,
    latency: usize,
}

fn design(session_rate: f64, stage: usize, linear: bool) -> (Vec<f64>, f64) {
    let rate = session_rate * (1 << stage) as f64; // this stage's input rate
    let pass = PASSBAND * session_rate;
    if linear {
        let taps: Vec<f64> = design_kaiser(FirKind::LowPass { cutoff_hz: rate / 2.0 }, 2.0 * rate, STOPBAND_DB, rate - 2.0 * pass)
            .expect("valid half-band design")
            .into_iter()
            .map(f64::from)
            .collect();
        // linear phase: (N - 1) / 2 at the 2x rate, one way
        let delay = (taps.len() - 1) as f64 / 2.0;
        (taps, delay)
    } else {
        let h = MinPhaseHalfband::design(rate, pass, STOPBAND_DB).expect("valid half-band design");
        let taps: Vec<f64> = h.taps().iter().map(|&v| v as f64).collect();
        // group delay at low frequencies, at the 2x rate, one way
        let delay = fir_group_delay(h.taps(), 100.0 / (2.0 * rate));
        (taps, delay)
    }
}

impl Chain {
    fn new(session_rate: f64, factor: usize, linear: bool, max_block: usize) -> Self {
        let n = factor.trailing_zeros() as usize;
        let mut stages = Vec::with_capacity(n);
        let mut latency = 0.0;
        for s in 0..n {
            let (taps, delay) = design(session_rate, s, linear);
            // one way at the 2x rate of stage s, there and back, in session samples
            latency += delay / (1 << (s + 1)) as f64 * 2.0;
            stages.push([Stage::new(&taps, max_block << s), Stage::new(&taps, max_block << s)]);
        }
        Self { stages, latency: latency.round() as usize }
    }

    fn reset(&mut self) {
        for pair in &mut self.stages {
            for s in pair {
                s.reset();
            }
        }
    }
}

pub struct Multirate {
    two: Chain,
    four: Chain,
    /// per channel: working buffers for the up and down path, sized for 4x
    bufs: [[Vec<f32>; 2]; 2],
    factor: usize,
}

impl Multirate {
    /// Designs both paths (allocates) for blocks of up to `max_block` session samples.
    pub fn new(session_rate: f64, max_block: usize) -> Self {
        let buf = || [vec![0.0f32; max_block * 4], vec![0.0f32; max_block * 4]];
        Self { two: Chain::new(session_rate, 2, false, max_block), four: Chain::new(session_rate, 4, true, max_block), bufs: [buf(), buf()], factor: 1 }
    }

    /// Selects 1, 2 or 4; a change resets the filters of the new path.
    pub fn set(&mut self, factor: usize) {
        if factor == self.factor {
            return;
        }
        self.factor = factor;
        if let Some(c) = self.chain_mut() {
            c.reset();
        }
    }

    pub fn reset(&mut self) {
        self.two.reset();
        self.four.reset();
    }

    /// Latency in session samples of the path for `factor`.
    pub fn latency_for(&self, factor: usize) -> usize {
        match factor {
            2 => self.two.latency,
            4 => self.four.latency,
            _ => 0,
        }
    }

    fn chain_mut(&mut self) -> Option<&mut Chain> {
        match self.factor {
            2 => Some(&mut self.two),
            4 => Some(&mut self.four),
            _ => None,
        }
    }

    /// Runs `core` on `io` (up to two channels of `frames` session samples) at the selected rate.
    pub fn process(&mut self, io: &mut [&mut [f32]], frames: usize, core: impl FnOnce(&mut [&mut [f32]])) {
        let channels = io.len().min(2);
        if channels == 0 {
            return;
        }
        let chain = match self.factor {
            2 => &mut self.two,
            4 => &mut self.four,
            _ => {
                let (a, b) = io.split_at_mut(1);
                match channels {
                    2 => core(&mut [&mut a[0][..frames], &mut b[0][..frames]]),
                    _ => core(&mut [&mut a[0][..frames]]),
                }
                return;
            }
        };
        let stages = chain.stages.len();
        // Up stages write x, y, x: the top rate ends in x for an odd count, y for an even one.
        let top_in_x = stages % 2 == 1;
        let n_top = frames << stages;
        for ch in 0..channels {
            let [x, y] = &mut self.bufs[ch];
            let mut n = frames;
            for (s, pair) in chain.stages.iter_mut().enumerate() {
                match s {
                    0 => pair[ch].upsample(&io[ch][..n], &mut x[..2 * n]),
                    s if s % 2 == 1 => pair[ch].upsample(&x[..n], &mut y[..2 * n]),
                    _ => pair[ch].upsample(&y[..n], &mut x[..2 * n]),
                }
                n *= 2;
            }
        }
        {
            let [b0, b1] = &mut self.bufs;
            let t = usize::from(!top_in_x);
            if channels == 2 {
                core(&mut [&mut b0[t][..n_top], &mut b1[t][..n_top]]);
            } else {
                core(&mut [&mut b0[t][..n_top]]);
            }
        }
        // Down: back through the stages in reverse, alternating buffers, the last into `io`.
        for ch in 0..channels {
            let [x, y] = &mut self.bufs[ch];
            let mut n = n_top;
            let mut in_x = top_in_x;
            for (s, pair) in chain.stages.iter_mut().enumerate().rev() {
                match (s, in_x) {
                    (0, true) => pair[ch].downsample(&x[..n], &mut io[ch][..n / 2]),
                    (0, false) => pair[ch].downsample(&y[..n], &mut io[ch][..n / 2]),
                    (_, true) => pair[ch].downsample(&x[..n], &mut y[..n / 2]),
                    (_, false) => pair[ch].downsample(&y[..n], &mut x[..n / 2]),
                }
                in_x = !in_x;
                n /= 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f64, rate: f64, n: usize) -> f32 {
        (2.0 * std::f64::consts::PI * f * n as f64 / rate).sin() as f32
    }

    fn run(m: &mut Multirate, io: &mut [Vec<f32>; 2], core: impl FnOnce(&mut [&mut [f32]])) {
        m.process(&mut io.iter_mut().map(Vec::as_mut_slice).collect::<Vec<_>>(), 512, core);
    }

    /// The block FIR against the plain per-sample sums (taps ascending from -0.0), bit for bit, over
    /// blocks of every size up to 40 and both filter kinds (all taps, and a half-band's single tap).
    #[test]
    fn block_fir_matches_the_per_sample_sums_bit_for_bit() {
        for linear in [false, true] {
            let (taps, _) = design(48000.0, 0, linear);
            let k = taps.len().div_ceil(2);
            let tap = |phase: usize, j: usize| taps.get(2 * j + phase).copied().unwrap_or(0.0);
            let live = |phase: usize| match Phase::new((0..k).map(|j| tap(phase, j)).collect()) {
                Phase::Taps(_) => None,
                Phase::Single(i, t) => Some((i, t)),
            };
            let sum = |phase: usize, x: &dyn Fn(isize) -> f64, n: isize| match live(phase) {
                Some((i, t)) => x(n - i as isize) * t,
                None => (0..k).fold(-0.0, |s, j| s + x(n - j as isize) * tap(phase, j)),
            };
            let mut stage = Stage::new(&taps, 64);
            let input: Vec<f32> = (0..2000).map(|i| ((i as f64 * 0.37).sin() * (i as f64 * 0.011).cos()) as f32).collect();
            let x = |n: isize| if n < 0 { 0.0 } else { input[n as usize] as f64 };
            let (mut up, mut start, mut size) = (vec![0.0f32; 4000], 0, 1);
            while start < input.len() {
                let n = size.min(input.len() - start);
                stage.upsample(&input[start..start + n], &mut up[2 * start..2 * (start + n)]);
                start += n;
                size = size % 40 + 1;
            }
            for i in 0..input.len() {
                assert_eq!(up[2 * i].to_bits(), ((2.0 * sum(0, &x, i as isize)) as f32).to_bits(), "up even {i}");
                assert_eq!(up[2 * i + 1].to_bits(), ((2.0 * sum(1, &x, i as isize)) as f32).to_bits(), "up odd {i}");
            }
            let (mut down, mut start, mut size) = (vec![0.0f32; 1000], 0, 7);
            while start < down.len() {
                let n = size.min(down.len() - start);
                stage.downsample(&up[2 * start..2 * (start + n)], &mut down[start..start + n]);
                start += n;
                size = size % 40 + 1;
            }
            let xe = |n: isize| if n < 0 { 0.0 } else { up[2 * n as usize] as f64 };
            let xo = |n: isize| if n < 0 { 0.0 } else { up[2 * n as usize + 1] as f64 };
            for (i, d) in down.iter().enumerate() {
                let want = (sum(0, &xe, i as isize) + sum(1, &xo, i as isize - 1)) as f32;
                assert_eq!(d.to_bits(), want.to_bits(), "down {i}");
            }
        }
    }

    #[test]
    fn passband_is_transparent() {
        for factor in [2, 4] {
            for f in [100.0, 1000.0, 10000.0, 20000.0] {
                let mut m = Multirate::new(48000.0, 512);
                m.set(factor);
                let (mut sin, mut sout) = (0.0f64, 0.0f64);
                for b in 0..60 {
                    let block: Vec<f32> = (0..512).map(|i| 0.5 * tone(f, 48000.0, b * 512 + i)).collect();
                    let mut io = [block.clone(), block.clone()];
                    run(&mut m, &mut io, |_| {});
                    if b >= 20 {
                        sin += block.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
                        sout += io[0].iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
                    }
                }
                let db = 10.0 * (sout / sin).log10();
                assert!(db.abs() < 0.05, "factor {factor} {f} Hz: {db:.3} dB");
            }
        }
    }

    #[test]
    fn content_above_the_session_nyquist_does_not_fold_back() {
        for factor in [2usize, 4] {
            let mut m = Multirate::new(48000.0, 512);
            m.set(factor);
            let rate = 48000.0 * factor as f64;
            let mut peak = 0.0f32;
            for b in 0..100 {
                let mut io = [vec![0.0f32; 512], vec![0.0f32; 512]];
                run(&mut m, &mut io, |ch| {
                    for data in ch.iter_mut() {
                        for (i, x) in data.iter_mut().enumerate() {
                            *x = tone(30000.0, rate, b * 512 * factor + i);
                        }
                    }
                });
                if b > 10 {
                    peak = io[0].iter().fold(peak, |p, x| p.max(x.abs()));
                }
            }
            assert!(peak < 3e-5, "factor {factor}: alias {:.1} dB", 20.0 * peak.log10());
        }
    }

    #[test]
    fn linear_phase_latency_is_the_impulse_delay() {
        let mut m = Multirate::new(48000.0, 512);
        m.set(4);
        let mut io = [vec![0.0f32; 512], vec![0.0f32; 512]];
        io[0][0] = 1.0;
        run(&mut m, &mut io, |_| {});
        let at = io[0].iter().enumerate().fold((0, 0.0f32), |b, (i, x)| if x.abs() > b.1 { (i, x.abs()) } else { b }).0;
        assert!(at.abs_diff(m.latency_for(4)) <= 1, "peak at {at}, reported {}", m.latency_for(4));
    }
}
