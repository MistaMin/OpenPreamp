//! The preamp: light static models with optional ADAA (Standard) or the full netlist simulations
//! (Circuit HQ), for Brit, N-Type, FSF and A-Type, plus a clean Off. The reduced Circuit engine lives
//! in `reduced` and is driven by the plugin.
//!
//! OpenPreamp runs this stage at unity drive (its input and output trims run at the session rate,
//! outside oversampling) and runs the netlists at the oversampled rate itself, without decimation.

use super::adaa::{self, Mode};
use super::biquad::{self, Biquad};
use super::circuits::{AType, Brit, Circuit, Fsf, NType};
use super::solver::Solver;
use std::f64::consts::PI;

/// Two f64 lanes, one per channel, with separate multiply and add (never fused) on the gate
/// architectures.
#[cfg(target_arch = "aarch64")]
mod pair_v2 {
    use std::arch::aarch64::*;

    #[derive(Clone, Copy)]
    pub(super) struct V(float64x2_t);

    impl V {
        #[inline(always)]
        pub fn splat(x: f64) -> Self {
            Self(unsafe { vdupq_n_f64(x) })
        }
        #[inline(always)]
        pub fn new(a: f64, b: f64) -> Self {
            Self(unsafe {
                let lo = vdup_n_f64(a);
                let hi = vdup_n_f64(b);
                vcombine_f64(lo, hi)
            })
        }
        #[inline(always)]
        pub fn lane0(self) -> f64 {
            unsafe { vgetq_lane_f64::<0>(self.0) }
        }
        #[inline(always)]
        pub fn lane1(self) -> f64 {
            unsafe { vgetq_lane_f64::<1>(self.0) }
        }
        #[inline(always)]
        pub fn add(self, o: Self) -> Self {
            Self(unsafe { vaddq_f64(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sub(self, o: Self) -> Self {
            Self(unsafe { vsubq_f64(self.0, o.0) })
        }
        #[inline(always)]
        pub fn mul(self, o: Self) -> Self {
            Self(unsafe { vmulq_f64(self.0, o.0) })
        }
        #[inline(always)]
        pub fn div(self, o: Self) -> Self {
            Self(unsafe { vdivq_f64(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sqrt(self) -> Self {
            Self(unsafe { vsqrtq_f64(self.0) })
        }
        #[inline(always)]
        pub fn abs(self) -> Self {
            Self(unsafe { vabsq_f64(self.0) })
        }
        #[inline(always)]
        pub fn neg(self) -> Self {
            Self(unsafe { vnegq_f64(self.0) })
        }
        #[inline(always)]
        pub fn gt(self, o: Self) -> Self {
            Self(unsafe { vreinterpretq_f64_u64(vcgtq_f64(self.0, o.0)) })
        }
        #[inline(always)]
        pub fn ge(self, o: Self) -> Self {
            Self(unsafe { vreinterpretq_f64_u64(vcgeq_f64(self.0, o.0)) })
        }
        #[inline(always)]
        pub fn le(self, o: Self) -> Self {
            Self(unsafe { vreinterpretq_f64_u64(vcleq_f64(self.0, o.0)) })
        }
        #[inline(always)]
        pub fn and(self, o: Self) -> Self {
            unsafe {
                let (a, b) = (vreinterpretq_u64_f64(self.0), vreinterpretq_u64_f64(o.0));
                Self(vreinterpretq_f64_u64(vandq_u64(a, b)))
            }
        }
        #[inline(always)]
        pub fn select(self, if_true: Self, if_false: Self) -> Self {
            unsafe {
                let m = vreinterpretq_u64_f64(self.0);
                Self(vbslq_f64(m, if_true.0, if_false.0))
            }
        }
        #[inline(always)]
        pub fn min(self, o: Self) -> Self {
            Self(unsafe { vminnmq_f64(self.0, o.0) })
        }
        #[inline(always)]
        pub fn max(self, o: Self) -> Self {
            Self(unsafe { vmaxnmq_f64(self.0, o.0) })
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod pair_v2 {
    use std::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub(super) struct V(__m128d);

    impl V {
        #[inline(always)]
        pub fn splat(x: f64) -> Self {
            Self(unsafe { _mm_set1_pd(x) })
        }
        #[inline(always)]
        pub fn new(a: f64, b: f64) -> Self {
            Self(unsafe { _mm_set_pd(b, a) })
        }
        #[inline(always)]
        pub fn lane0(self) -> f64 {
            unsafe { _mm_cvtsd_f64(self.0) }
        }
        #[inline(always)]
        pub fn lane1(self) -> f64 {
            unsafe { _mm_cvtsd_f64(_mm_unpackhi_pd(self.0, self.0)) }
        }
        #[inline(always)]
        pub fn add(self, o: Self) -> Self {
            Self(unsafe { _mm_add_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sub(self, o: Self) -> Self {
            Self(unsafe { _mm_sub_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn mul(self, o: Self) -> Self {
            Self(unsafe { _mm_mul_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn div(self, o: Self) -> Self {
            Self(unsafe { _mm_div_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sqrt(self) -> Self {
            Self(unsafe { _mm_sqrt_pd(self.0) })
        }
        #[inline(always)]
        pub fn abs(self) -> Self {
            Self(unsafe { _mm_andnot_pd(_mm_set1_pd(-0.0), self.0) })
        }
        #[inline(always)]
        pub fn neg(self) -> Self {
            Self(unsafe { _mm_xor_pd(self.0, _mm_set1_pd(-0.0)) })
        }
        #[inline(always)]
        pub fn eq(self, o: Self) -> Self {
            Self(unsafe { _mm_cmpeq_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn lt(self, o: Self) -> Self {
            Self(unsafe { _mm_cmplt_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn gt(self, o: Self) -> Self {
            Self(unsafe { _mm_cmpgt_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn ge(self, o: Self) -> Self {
            Self(unsafe { _mm_cmpge_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn le(self, o: Self) -> Self {
            Self(unsafe { _mm_cmple_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn not(self) -> Self {
            Self(unsafe { _mm_xor_pd(self.0, _mm_castsi128_pd(_mm_set1_epi64x(-1))) })
        }
        #[inline(always)]
        pub fn and(self, o: Self) -> Self {
            Self(unsafe { _mm_and_pd(self.0, o.0) })
        }
        #[inline(always)]
        pub fn select(self, if_true: Self, if_false: Self) -> Self {
            Self(unsafe { _mm_or_pd(_mm_and_pd(self.0, if_true.0), _mm_andnot_pd(self.0, if_false.0)) })
        }
        #[inline(always)]
        pub fn min(self, o: Self) -> Self {
            let o_nan = o.eq(o).not();
            o_nan.select(self, self.lt(o).select(self, o))
        }
        #[inline(always)]
        pub fn max(self, o: Self) -> Self {
            let o_nan = o.eq(o).not();
            o_nan.select(self, self.gt(o).select(self, o))
        }
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
mod pair_v2 {
    #[derive(Clone, Copy)]
    pub(super) struct V([f64; 2]);

    impl V {
        #[inline(always)]
        pub fn splat(x: f64) -> Self {
            Self([x, x])
        }
        #[inline(always)]
        pub fn new(a: f64, b: f64) -> Self {
            Self([a, b])
        }
        #[inline(always)]
        pub fn lane0(self) -> f64 {
            self.0[0]
        }
        #[inline(always)]
        pub fn lane1(self) -> f64 {
            self.0[1]
        }
        #[inline(always)]
        fn map2(self, o: Self, f: impl Fn(f64, f64) -> f64) -> Self {
            Self([f(self.0[0], o.0[0]), f(self.0[1], o.0[1])])
        }
        #[inline(always)]
        pub fn add(self, o: Self) -> Self {
            self.map2(o, |a, b| a + b)
        }
        #[inline(always)]
        pub fn sub(self, o: Self) -> Self {
            self.map2(o, |a, b| a - b)
        }
        #[inline(always)]
        pub fn mul(self, o: Self) -> Self {
            self.map2(o, |a, b| a * b)
        }
        #[inline(always)]
        pub fn div(self, o: Self) -> Self {
            self.map2(o, |a, b| a / b)
        }
        #[inline(always)]
        pub fn sqrt(self) -> Self {
            Self([self.0[0].sqrt(), self.0[1].sqrt()])
        }
        #[inline(always)]
        pub fn abs(self) -> Self {
            Self([self.0[0].abs(), self.0[1].abs()])
        }
        #[inline(always)]
        pub fn neg(self) -> Self {
            Self([-self.0[0], -self.0[1]])
        }
        #[inline(always)]
        pub fn eq(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(if a == b { u64::MAX } else { 0 }))
        }
        #[inline(always)]
        pub fn lt(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(if a < b { u64::MAX } else { 0 }))
        }
        #[inline(always)]
        pub fn gt(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(if a > b { u64::MAX } else { 0 }))
        }
        #[inline(always)]
        pub fn ge(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(if a >= b { u64::MAX } else { 0 }))
        }
        #[inline(always)]
        pub fn le(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(if a <= b { u64::MAX } else { 0 }))
        }
        #[inline(always)]
        pub fn not(self) -> Self {
            Self([f64::from_bits(!self.0[0].to_bits()), f64::from_bits(!self.0[1].to_bits())])
        }
        #[inline(always)]
        pub fn and(self, o: Self) -> Self {
            self.map2(o, |a, b| f64::from_bits(a.to_bits() & b.to_bits()))
        }
        #[inline(always)]
        pub fn select(self, if_true: Self, if_false: Self) -> Self {
            let f = |m: f64, t: f64, e: f64| f64::from_bits((m.to_bits() & t.to_bits()) | (!m.to_bits() & e.to_bits()));
            Self([f(self.0[0], if_true.0[0], if_false.0[0]), f(self.0[1], if_true.0[1], if_false.0[1])])
        }
        #[inline(always)]
        pub fn min(self, o: Self) -> Self {
            let o_nan = o.eq(o).not();
            o_nan.select(self, self.lt(o).select(self, o))
        }
        #[inline(always)]
        pub fn max(self, o: Self) -> Self {
            let o_nan = o.eq(o).not();
            o_nan.select(self, self.gt(o).select(self, o))
        }
    }
}

use pair_v2::V;

const KNEE: f64 = 0.3;

/// Local copy of `adaa::Residual` so the paired path can keep both channel states in SIMD lanes
/// while the scalar path shares the same fields bit for bit.
#[derive(Debug, Clone, Copy, Default)]
struct AdaResidual {
    x1: f64,
    f1: f64,
    r1: f64,
    apx: f64,
    apy: f64,
    primed: bool,
}

impl AdaResidual {
    #[inline]
    fn reset(&mut self) {
        self.primed = false;
    }

    #[inline]
    fn step(&mut self, x: f64, f: f64, big_f: f64, slope: f64, mode: Mode) -> f64 {
        if mode == Mode::Off {
            self.primed = false;
            return f;
        }
        let lin_in = slope * x;
        if !self.primed {
            self.apx = lin_in;
            self.apy = lin_in;
        }
        let lin = (1.0 / 3.0) * (lin_in - self.apy) + self.apx;
        self.apx = lin_in;
        self.apy = lin;

        let r = f - lin_in;
        let fr = big_f - 0.5 * slope * x * x;
        let mut result = lin + r;
        if self.primed {
            let dx = x - self.x1;
            if dx.abs() > 1.0e-5 {
                let mut mean_r = (fr - self.f1) / dx;
                let lo = r.min(self.r1);
                let hi = r.max(self.r1);
                let tol = (hi - lo) + 1.0e-6 * (1.0 + r.abs());
                if !(mean_r >= lo - tol && mean_r <= hi + tol) {
                    mean_r = r;
                }
                let c = if x.abs() > 1.0e-9 { 1.0 - f / lin_in } else { 0.0 };
                let c2 = c * c;
                let c4 = c2 * c2;
                let c8 = c4 * c4;
                let k2 = KNEE * KNEE;
                let k4 = k2 * k2;
                let w = c8 / (c8 + k4 * k4);
                result = lin + mean_r + w * (0.5 * slope * (x + self.x1) - lin);
            }
        }
        self.x1 = x;
        self.f1 = fr;
        self.r1 = r;
        self.primed = true;
        result
    }
}

#[derive(Clone, Copy)]
struct PairResidual {
    x1: V,
    f1: V,
    r1: V,
    apx: V,
    apy: V,
}

impl PairResidual {
    #[inline(always)]
    fn load(a: &AdaResidual, b: &AdaResidual) -> Self {
        Self { x1: V::new(a.x1, b.x1), f1: V::new(a.f1, b.f1), r1: V::new(a.r1, b.r1), apx: V::new(a.apx, b.apx), apy: V::new(a.apy, b.apy) }
    }

    #[inline(always)]
    fn store(self, a: &mut AdaResidual, b: &mut AdaResidual) {
        a.x1 = self.x1.lane0();
        b.x1 = self.x1.lane1();
        a.f1 = self.f1.lane0();
        b.f1 = self.f1.lane1();
        a.r1 = self.r1.lane0();
        b.r1 = self.r1.lane1();
        a.apx = self.apx.lane0();
        b.apx = self.apx.lane1();
        a.apy = self.apy.lane0();
        b.apy = self.apy.lane1();
    }

    /// Mode::On step with both lanes already primed, in the scalar path's exact operation order.
    #[inline(always)]
    fn step_primed(&mut self, x: V, f: V, big_f: V, slope: V, half_slope: V) -> V {
        let lin_in = slope.mul(x);
        let lin = third().mul(lin_in.sub(self.apy)).add(self.apx);
        self.apx = lin_in;
        self.apy = lin;

        let r = f.sub(lin_in);
        let fr = big_f.sub(half_slope.mul(x).mul(x));
        let result = lin.add(r);
        let dx = x.sub(self.x1);
        let active = dx.abs().gt(V::splat(1.0e-5));
        let mean_raw = fr.sub(self.f1).div(dx);
        let lo = r.min(self.r1);
        let hi = r.max(self.r1);
        let tol = hi.sub(lo).add(V::splat(1.0e-6).mul(V::splat(1.0).add(r.abs())));
        let in_range = mean_raw.ge(lo.sub(tol)).and(mean_raw.le(hi.add(tol)));
        let mean_r = in_range.select(mean_raw, r);
        let c = x.abs().gt(V::splat(1.0e-9)).select(V::splat(1.0).sub(f.div(lin_in)), V::splat(0.0));
        let c2 = c.mul(c);
        let c4 = c2.mul(c2);
        let c8 = c4.mul(c4);
        let k2 = KNEE * KNEE;
        let k4 = k2 * k2;
        let w = c8.div(c8.add(V::splat(k4 * k4)));
        let branch = lin.add(mean_r).add(w.mul(half_slope.mul(x.add(self.x1)).sub(lin)));
        let result = active.select(branch, result);
        self.x1 = x;
        self.f1 = fr;
        self.r1 = r;
        result
    }
}

#[inline(always)]
fn third() -> V {
    V::splat(1.0 / 3.0)
}

/// `tanh_log_cosh` for both lanes, its exact scalar expression per lane with the two independent
/// exponential/log chains interleaved.
#[inline(always)]
fn tanh_log_cosh_pair(x0: f64, x1: f64) -> (V, V) {
    let (a0, a1) = (x0.abs(), x1.abs());
    let e0 = (-2.0 * a0).exp();
    let e1 = (-2.0 * a1).exp();
    let ln0 = e0.ln_1p();
    let ln1 = e1.ln_1p();
    let t0 = (1.0 - e0) / (1.0 + e0) * x0.signum();
    let t1 = (1.0 - e1) / (1.0 + e1) * x1.signum();
    let l0 = a0 + ln0 - std::f64::consts::LN_2;
    let l1 = a1 + ln1 - std::f64::consts::LN_2;
    (V::new(t0, t1), V::new(l0, l1))
}

#[inline(always)]
fn core_saturate_pair<const ON: bool>(v: V, sat: f64) -> (V, V) {
    let r = v.div(V::splat(sat));
    let root = V::splat(1.0).add(r.mul(r)).sqrt();
    let f = v.div(root);
    let big_f = if ON { V::splat(sat * sat).mul(root) } else { V::splat(0.0) };
    (f, big_f)
}

#[inline(always)]
fn rail_limit_pair<const ON: bool>(v: V, rail: f64, table: &adaa::RailTable) -> (V, V) {
    let t = v.abs().div(V::splat(rail));
    let t2 = t.mul(t);
    let t4 = t2.mul(t2);
    let root = V::splat(1.0).add(t4.mul(t4)).sqrt().sqrt().sqrt();
    let f = v.div(root);
    let big_f = if ON {
        let integral = V::new(table.integral(t.lane0()), table.integral(t.lane1()));
        V::splat(rail * rail).mul(integral)
    } else {
        V::splat(0.0)
    };
    (f, big_f)
}

#[inline(always)]
fn asym_limit_pair<const ON: bool>(v: V, pos: f64, neg: f64, table: &adaa::RailTable) -> (V, V) {
    let rail = v.ge(V::splat(0.0)).select(V::splat(pos), V::splat(neg));
    let t = v.abs().div(rail);
    let t2 = t.mul(t);
    let t4 = t2.mul(t2);
    let root = V::splat(1.0).add(t4.mul(t4)).sqrt().sqrt().sqrt();
    let f = v.div(root);
    let big_f = if ON {
        let integral = V::new(table.integral(t.lane0()), table.integral(t.lane1()));
        rail.mul(rail).mul(integral)
    } else {
        V::splat(0.0)
    };
    (f, big_f)
}

#[inline(always)]
fn brit_input<const ON: bool>(v: V, legs: &LegTable, half_swing: V, one_mismatch: V, mismatch: V, half_kappa: V) -> (V, V) {
    let leg_a = legs.leg_pair(v);
    let leg_b = legs.leg_pair(v.neg());
    let f = half_swing.mul(one_mismatch.mul(leg_a).sub(leg_b).sub(mismatch));
    let big_f = if ON {
        let leg_fa = leg_a.add(half_kappa.mul(leg_a).mul(leg_a));
        let leg_fb = leg_b.add(half_kappa.mul(leg_b).mul(leg_b));
        let term = one_mismatch.mul(leg_fa).add(leg_fb).sub(mismatch.mul(v));
        half_swing.mul(term)
    } else {
        V::splat(0.0)
    };
    (f, big_f)
}

#[inline(always)]
fn atype_input<const ON: bool>(vl: f64, vr: f64) -> (V, V, V) {
    let v = V::new(vl, vr);
    let (t, l) = tanh_log_cosh_pair(1.4 * vl, 1.4 * vr);
    let av = v.abs();
    let f = t.div(V::splat(1.4)).add(V::splat(0.03).mul(v).mul(av));
    let big = if ON {
        l.div(V::splat(1.4 * 1.4)).add(V::splat(0.01).mul(v).mul(v).mul(av))
    } else {
        V::splat(0.0)
    };
    (v, f, big)
}


#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn n_pair_stage0<const ON: bool>(rl: &[f32], rr: &[f32], t: &mut [V], sl: &mut AdaResidual, sr: &mut AdaResidual, gain: &Loop) {
    let n = rl.len();
    let mut st = PairResidual::load(sl, sr);
    let mut start = 0;
    if ON && !(sl.primed && sr.primed) {
        let (xl, xr) = (rl[0] as f64, rr[0] as f64);
        let x = V::new(xl, xr);
        let (f, big) = core_saturate_pair::<true>(x, 2.0);
        let yl = sl.step(xl, f.lane0(), big.lane0(), 1.0, Mode::On);
        let yr = sr.step(xr, f.lane1(), big.lane1(), 1.0, Mode::On);
        t[0] = V::new(gain.process(yl), gain.process(yr));
        st = PairResidual::load(sl, sr);
        start = 1;
    }
    if ON {
        let slope = V::splat(1.0);
        let half = V::splat(0.5 * 1.0);
        for i in start..n {
            let x = V::new(rl[i] as f64, rr[i] as f64);
            let (f, big) = core_saturate_pair::<true>(x, 2.0);
            t[i] = st.step_primed(x, f, big, slope, half);
        }
        st.store(sl, sr);
        for v in &mut t[start..n] {
            *v = gain.process_pair(*v);
        }
    } else {
        for i in 0..n {
            let x = V::new(rl[i] as f64, rr[i] as f64);
            let f = core_saturate_pair::<false>(x, 2.0).0;
            t[i] = gain.process_pair(f);
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn n_pair_stage1<const ON: bool>(
    t: &mut [V],
    sl: &mut AdaResidual,
    sr: &mut AdaResidual,
    dc1l: &mut f64,
    dc1r: &mut f64,
    dc_a: f64,
    rail: &adaa::RailTable,
    drive: &Loop,
    fs: &mut [V],
    bigs: &mut [V],
) {
    let n = t.len();
    let slope = V::splat(1.0);
    let half = V::splat(0.5 * 1.0);
    let dca = V::splat(dc_a);
    let mut dc = V::new(*dc1l, *dc1r);
    let mut st = PairResidual::load(sl, sr);
    let mut start = 0;
    if ON {
        for i in 0..n {
            let (f, big) = asym_limit_pair::<true>(t[i], 1.5, 1.1, rail);
            fs[i] = f;
            bigs[i] = big;
        }
        if !(sl.primed && sr.primed) {
            let y = t[0];
            let (f, big) = (fs[0], bigs[0]);
            let y1l = sl.step(y.lane0(), f.lane0(), big.lane0(), 1.0, Mode::On);
            let y1r = sr.step(y.lane1(), f.lane1(), big.lane1(), 1.0, Mode::On);
            *dc1l += dc_a * (y1l - *dc1l);
            let y1l = y1l - *dc1l;
            *dc1r += dc_a * (y1r - *dc1r);
            let y1r = y1r - *dc1r;
            t[0] = V::new(drive.process(y1l), drive.process(y1r));
            dc = V::new(*dc1l, *dc1r);
            st = PairResidual::load(sl, sr);
            start = 1;
        }
        for i in start..n {
            let y = t[i];
            let y1 = st.step_primed(y, fs[i], bigs[i], slope, half);
            dc = dc.add(dca.mul(y1.sub(dc)));
            t[i] = y1.sub(dc);
        }
        st.store(sl, sr);
        for v in &mut t[start..n] {
            *v = drive.process_pair(*v);
        }
    } else {
        for v in &mut t[..n] {
            let y = *v;
            let f = asym_limit_pair::<false>(y, 1.5, 1.1, rail).0;
            dc = dc.add(dca.mul(f.sub(dc)));
            let y1 = f.sub(dc);
            *v = drive.process_pair(y1);
        }
    }
    *dc1l = dc.lane0();
    *dc1r = dc.lane1();
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn n_pair_stage23<const ON: bool>(
    t: &mut [V],
    rl: &mut [f32],
    rr: &mut [f32],
    s2l: &mut AdaResidual,
    s2r: &mut AdaResidual,
    s3l: &mut AdaResidual,
    s3r: &mut AdaResidual,
    dc2l: &mut f64,
    dc2r: &mut f64,
    dc_a: f64,
    rail: &adaa::RailTable,
    fs: &mut [V],
    bigs: &mut [V],
) {
    let n = t.len();
    let slope = V::splat(1.0);
    let half = V::splat(0.5 * 1.0);
    let dca = V::splat(dc_a);
    let mut dc = V::new(*dc2l, *dc2r);
    let mut st2 = PairResidual::load(s2l, s2r);
    let mut st3 = PairResidual::load(s3l, s3r);
    let mut start = 0;
    if ON {
        let (f2s, big2s) = (&mut *fs, &mut *bigs);
        for i in 0..n {
            let (f2, big2) = asym_limit_pair::<true>(t[i], 1.6, 1.3, rail);
            f2s[i] = f2;
            big2s[i] = big2;
        }
        if !(s2l.primed && s2r.primed && s3l.primed && s3r.primed) {
            let y = t[0];
            let (f2, big2) = (f2s[0], big2s[0]);
            let y2l = s2l.step(y.lane0(), f2.lane0(), big2.lane0(), 1.0, Mode::On);
            let y2r = s2r.step(y.lane1(), f2.lane1(), big2.lane1(), 1.0, Mode::On);
            *dc2l += dc_a * (y2l - *dc2l);
            let y2l = y2l - *dc2l;
            *dc2r += dc_a * (y2r - *dc2r);
            let y2r = y2r - *dc2r;
            let y2 = V::new(y2l, y2r);
            let (f3, big3) = core_saturate_pair::<true>(y2, 2.5);
            let out_l = s3l.step(y2l, f3.lane0(), big3.lane0(), 1.0, Mode::On);
            let out_r = s3r.step(y2r, f3.lane1(), big3.lane1(), 1.0, Mode::On);
            rl[0] = out_l as f32;
            rr[0] = out_r as f32;
            dc = V::new(*dc2l, *dc2r);
            st2 = PairResidual::load(s2l, s2r);
            st3 = PairResidual::load(s3l, s3r);
            start = 1;
        }
        for i in start..n {
            let y = t[i];
            let y2 = st2.step_primed(y, f2s[i], big2s[i], slope, half);
            dc = dc.add(dca.mul(y2.sub(dc)));
            t[i] = y2.sub(dc);
        }
        for i in start..n {
            let (f3, big3) = core_saturate_pair::<true>(t[i], 2.5);
            fs[i] = f3;
            bigs[i] = big3;
        }
        for i in start..n {
            let out = st3.step_primed(t[i], fs[i], bigs[i], slope, half);
            rl[i] = out.lane0() as f32;
            rr[i] = out.lane1() as f32;
        }
        st2.store(s2l, s2r);
        st3.store(s3l, s3r);
    } else {
        for i in 0..n {
            let y = t[i];
            let f2 = asym_limit_pair::<false>(y, 1.6, 1.3, rail).0;
            dc = dc.add(dca.mul(f2.sub(dc)));
            let y2 = f2.sub(dc);
            let f3 = core_saturate_pair::<false>(y2, 2.5).0;
            rl[i] = f3.lane0() as f32;
            rr[i] = f3.lane1() as f32;
        }
    }
    *dc2l = dc.lane0();
    *dc2r = dc.lane1();
}


const BRIT_OPEN_GAIN: f64 = BRIT_KAPPA + 1.0;
const BRIT_SWING: f64 = 1.0;
const BRIT_V_SCALE: f64 = BRIT_OPEN_GAIN / BRIT_SWING;
const BRIT_LEG_MISMATCH: f64 = 0.0015;
const BRIT_RAIL_CLIP: f64 = 1.2;

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn b_pair_stage0<const ON: bool>(
    rl: &[f32],
    rr: &[f32],
    t: &mut [V],
    vs: &mut [V],
    fs: &mut [V],
    bigs: &mut [V],
    sl: &mut AdaResidual,
    sr: &mut AdaResidual,
    legs: &LegTable,
) {
    let n = rl.len();
    let v_scale = V::splat(BRIT_V_SCALE);
    let half_swing = V::splat(0.5 * BRIT_SWING);
    let one_mismatch = V::splat(1.0 + BRIT_LEG_MISMATCH);
    let mismatch = V::splat(BRIT_LEG_MISMATCH);
    let half_kappa = V::splat(0.5 * BRIT_KAPPA);
    let slope_in = 0.5 * BRIT_SWING * (2.0 + BRIT_LEG_MISMATCH) / (1.0 + BRIT_KAPPA);
    let slope_in_v = V::splat(slope_in);
    let half_slope_in = V::splat(0.5 * slope_in);
    let mut st = PairResidual::load(sl, sr);
    let mut start = 0;
    if ON {
        for i in 0..n {
            let v = V::new(rl[i] as f64, rr[i] as f64).mul(v_scale);
            let (f, big) = brit_input::<true>(v, legs, half_swing, one_mismatch, mismatch, half_kappa);
            vs[i] = v;
            fs[i] = f;
            bigs[i] = big;
        }
        if !(sl.primed && sr.primed) {
            let v = vs[0];
            let (f, big) = (fs[0], bigs[0]);
            let yl = sl.step(v.lane0(), f.lane0(), big.lane0(), slope_in, Mode::On);
            let yr = sr.step(v.lane1(), f.lane1(), big.lane1(), slope_in, Mode::On);
            t[0] = V::new(yl, yr);
            st = PairResidual::load(sl, sr);
            start = 1;
        }
        for i in start..n {
            t[i] = st.step_primed(vs[i], fs[i], bigs[i], slope_in_v, half_slope_in);
        }
        st.store(sl, sr);
    } else {
        for i in 0..n {
            let v = V::new(rl[i] as f64, rr[i] as f64).mul(v_scale);
            t[i] = brit_input::<false>(v, legs, half_swing, one_mismatch, mismatch, half_kappa).0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn b_pair_stage1<const ON: bool>(
    t: &mut [V],
    fs: &mut [V],
    bigs: &mut [V],
    sl: &mut AdaResidual,
    sr: &mut AdaResidual,
    rail_tbl: &adaa::RailTable,
) {
    let n = t.len();
    let slope = V::splat(1.0);
    let half = V::splat(0.5 * 1.0);
    let mut st = PairResidual::load(sl, sr);
    let mut start = 0;
    if ON {
        for i in 0..n {
            let (f, big) = rail_limit_pair::<true>(t[i], BRIT_RAIL_CLIP, rail_tbl);
            fs[i] = f;
            bigs[i] = big;
        }
        if !(sl.primed && sr.primed) {
            let o = t[0];
            let (f, big) = (fs[0], bigs[0]);
            let yl = sl.step(o.lane0(), f.lane0(), big.lane0(), 1.0, Mode::On);
            let yr = sr.step(o.lane1(), f.lane1(), big.lane1(), 1.0, Mode::On);
            t[0] = V::new(yl, yr);
            st = PairResidual::load(sl, sr);
            start = 1;
        }
        for i in start..n {
            t[i] = st.step_primed(t[i], fs[i], bigs[i], slope, half);
        }
        st.store(sl, sr);
    } else {
        for v in &mut t[..n] {
            *v = rail_limit_pair::<false>(*v, BRIT_RAIL_CLIP, rail_tbl).0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn b_pair_stage2<const ON: bool>(
    t: &[V],
    rl: &mut [f32],
    rr: &mut [f32],
    fs: &mut [V],
    bigs: &mut [V],
    sl: &mut AdaResidual,
    sr: &mut AdaResidual,
    rail_tbl: &adaa::RailTable,
) {
    let n = t.len();
    let slope = V::splat(1.0);
    let half = V::splat(0.5 * 1.0);
    let mut st = PairResidual::load(sl, sr);
    let mut start = 0;
    if ON {
        for i in 0..n {
            let (f, big) = rail_limit_pair::<true>(t[i], BRIT_RAIL_CLIP, rail_tbl);
            fs[i] = f;
            bigs[i] = big;
        }
        if !(sl.primed && sr.primed) {
            let o = t[0];
            let (f, big) = (fs[0], bigs[0]);
            let yl = sl.step(o.lane0(), f.lane0(), big.lane0(), 1.0, Mode::On);
            let yr = sr.step(o.lane1(), f.lane1(), big.lane1(), 1.0, Mode::On);
            rl[0] = yl as f32;
            rr[0] = yr as f32;
            st = PairResidual::load(sl, sr);
            start = 1;
        }
        for i in start..n {
            let out = st.step_primed(t[i], fs[i], bigs[i], slope, half);
            rl[i] = out.lane0() as f32;
            rr[i] = out.lane1() as f32;
        }
        st.store(sl, sr);
    } else {
        for i in 0..n {
            let y = rail_limit_pair::<false>(t[i], BRIT_RAIL_CLIP, rail_tbl).0;
            rl[i] = y.lane0() as f32;
            rr[i] = y.lane1() as f32;
        }
    }
}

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
    n_adaa: [[AdaResidual; 4]; MAX_CH],
    b_adaa: [[AdaResidual; 3]; MAX_CH],
    f_adaa: [[AdaResidual; 2]; MAX_CH],
    a_adaa: [AdaResidual; MAX_CH],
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

    /// A stereo pair: HQ netlists as before, Standard static models through the paired path.
    /// False leaves the buffers untouched for the caller's per-channel fallback.
    pub fn process_pair(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        if self.bypassed {
            return false;
        }
        if self.circuit_on {
            return self.process_hq_pair(l, r);
        }
        let t = self.kind;
        if t == PreampType::Off || l.len() != r.len() {
            return false;
        }
        self.ensure_config(t, false);
        let mode = self.adaa_mode();
        match t {
            PreampType::Brit => self.process_brit_pair(l, r, mode),
            PreampType::NType => self.process_n_pair(l, r, mode),
            PreampType::Fsf => self.process_fsf_pair(l, r, mode),
            PreampType::AType => self.process_atype_pair(l, r, mode),
            PreampType::Off => {}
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

    #[inline(never)]
    fn process_n_pair(&mut self, l: &mut [f32], r: &mut [f32], mode: Mode) {
        match mode {
            Mode::On => self.process_n_pair_mode::<true>(l, r),
            Mode::Off => self.process_n_pair_mode::<false>(l, r),
        }
    }

    #[inline(never)]
    fn process_n_pair_mode<const ON: bool>(&mut self, l: &mut [f32], r: &mut [f32]) {
        if l.is_empty() {
            return;
        }
        const RUN: usize = 64;
        let [gain, drive] = n_loops();
        let dc_a = self.dc_a;
        let rail = adaa::rail_table();
        let [row0, row1] = &mut self.n_adaa;
        let [n0l, n1l, n2l, n3l] = row0;
        let [n0r, n1r, n2r, n3r] = row1;
        let [dc1l, dc1r] = &mut self.n_dc1;
        let [dc2l, dc2r] = &mut self.n_dc2;
        if !ON {
            for s in [&mut *n0l, &mut *n1l, &mut *n2l, &mut *n3l, &mut *n0r, &mut *n1r, &mut *n2r, &mut *n3r] {
                s.primed = false;
            }
        }
        let mut t = [V::splat(0.0); RUN];
        let mut fs = [V::splat(0.0); RUN];
        let mut bigs = [V::splat(0.0); RUN];
        for (rl, rr) in l.chunks_mut(RUN).zip(r.chunks_mut(RUN)) {
            let n = rl.len();
            let (t, fs, bigs) = (&mut t[..n], &mut fs[..n], &mut bigs[..n]);
            n_pair_stage0::<ON>(rl, rr, t, n0l, n0r, gain);
            n_pair_stage1::<ON>(&mut *t, n1l, n1r, dc1l, dc1r, dc_a, rail, drive, fs, bigs);
            n_pair_stage23::<ON>(&mut *t, rl, rr, n2l, n2r, n3l, n3r, dc2l, dc2r, dc_a, rail, fs, bigs);
        }
    }

    #[inline(never)]
    fn process_brit_pair(&mut self, l: &mut [f32], r: &mut [f32], mode: Mode) {
        match mode {
            Mode::On => self.process_brit_pair_mode::<true>(l, r),
            Mode::Off => self.process_brit_pair_mode::<false>(l, r),
        }
    }

    #[inline(never)]
    fn process_brit_pair_mode<const ON: bool>(&mut self, l: &mut [f32], r: &mut [f32]) {
        if l.is_empty() {
            return;
        }
        let legs = leg_table();
        let rail_tbl = adaa::rail_table();
        let mut t = [V::splat(0.0); 64];
        let mut vs = [V::splat(0.0); 64];
        let mut fs = [V::splat(0.0); 64];
        let mut bigs = [V::splat(0.0); 64];
        let [row0, row1] = &mut self.b_adaa;
        let [b0l, b1l, b2l] = row0;
        let [b0r, b1r, b2r] = row1;
        if !ON {
            for s in [&mut *b0l, &mut *b1l, &mut *b2l, &mut *b0r, &mut *b1r, &mut *b2r] {
                s.primed = false;
            }
        }
        for (rl, rr) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            let n = rl.len();
            let (t, vs, fs, bigs) = (&mut t[..n], &mut vs[..n], &mut fs[..n], &mut bigs[..n]);
            b_pair_stage0::<ON>(rl, rr, t, vs, fs, bigs, b0l, b0r, legs);
            b_pair_stage1::<ON>(t, fs, bigs, b1l, b1r, rail_tbl);
            b_pair_stage2::<ON>(t, rl, rr, fs, bigs, b2l, b2r, rail_tbl);
        }
    }

    #[inline(never)]
    fn process_fsf_pair(&mut self, l: &mut [f32], r: &mut [f32], mode: Mode) {
        match mode {
            Mode::On => self.process_fsf_pair_mode::<true>(l, r),
            Mode::Off => self.process_fsf_pair_mode::<false>(l, r),
        }
    }

    #[inline(never)]
    fn process_fsf_pair_mode<const ON: bool>(&mut self, l: &mut [f32], r: &mut [f32]) {
        if l.is_empty() {
            return;
        }
        const IN_W1: f64 = 0.62;
        const IN_K1: f64 = 1.15;
        const IN_W2: f64 = 0.38;
        const IN_K2: f64 = 2.2;
        const IN_NORM: f64 = IN_W1 * IN_K1 + IN_W2 * IN_K2;
        const IN_ASYM: f64 = 0.06;
        const OUT_DRIVE: f64 = 1.35;
        const OUT_ASYM: f64 = 0.08;
        let slope = V::splat(1.0);
        let half = V::splat(0.5 * 1.0);
        let in_w1 = V::splat(IN_W1);
        let in_w2 = V::splat(IN_W2);
        let in_k1 = V::splat(IN_K1);
        let in_k2 = V::splat(IN_K2);
        let in_norm = V::splat(IN_NORM);
        let in_asym = V::splat(IN_ASYM);
        let out_drive = V::splat(OUT_DRIVE);
        let out_asym = V::splat(OUT_ASYM);
        let three = V::splat(3.0);
        let mut t = [V::splat(0.0); 64];
        let [row0, row1] = &mut self.f_adaa;
        let [f0l, f1l] = row0;
        let [f0r, f1r] = row1;
        if !ON {
            for s in [&mut *f0l, &mut *f1l, &mut *f0r, &mut *f1r] {
                s.primed = false;
            }
        }
        for (rl, rr) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            let n = rl.len();
            let t = &mut t[..n];
            // Stage 0: transformer input.
            {
                let mut st = PairResidual::load(f0l, f0r);
                let mut start = 0;
                if ON && !(f0l.primed && f0r.primed) {
                    let (sl, sr) = (rl[0] as f64, rr[0] as f64);
                    let s = V::new(sl, sr);
                    let (t1, l1) = tanh_log_cosh_pair(IN_K1 * sl, IN_K1 * sr);
                    let (t2, l2) = tanh_log_cosh_pair(IN_K2 * sl, IN_K2 * sr);
                    let q = in_asym.mul(s);
                    let q2 = q.mul(s);
                    let f = in_w1.mul(t1).add(in_w2.mul(t2)).div(in_norm).add(q2);
                    let big = if ON {
                        in_w1.mul(l1).div(in_k1).add(in_w2.mul(l2).div(in_k2)).div(in_norm).add(q2.mul(s).div(three))
                    } else {
                        V::splat(0.0)
                    };
                    let yl = f0l.step(sl, f.lane0(), big.lane0(), 1.0, Mode::On);
                    let yr = f0r.step(sr, f.lane1(), big.lane1(), 1.0, Mode::On);
                    t[0] = V::new(yl, yr);
                    st = PairResidual::load(f0l, f0r);
                    start = 1;
                }
                if ON {
                    for i in start..n {
                        let (sl, sr) = (rl[i] as f64, rr[i] as f64);
                        let s = V::new(sl, sr);
                        let (t1, l1) = tanh_log_cosh_pair(IN_K1 * sl, IN_K1 * sr);
                        let (t2, l2) = tanh_log_cosh_pair(IN_K2 * sl, IN_K2 * sr);
                        let q2 = in_asym.mul(s).mul(s);
                        let f = in_w1.mul(t1).add(in_w2.mul(t2)).div(in_norm).add(q2);
                        let big = in_w1.mul(l1).div(in_k1).add(in_w2.mul(l2).div(in_k2)).div(in_norm).add(q2.mul(s).div(three));
                        t[i] = st.step_primed(s, f, big, slope, half);
                    }
                    st.store(f0l, f0r);
                } else {
                    for i in 0..n {
                        let (sl, sr) = (rl[i] as f64, rr[i] as f64);
                        let s = V::new(sl, sr);
                        let (t1, l1) = tanh_log_cosh_pair(IN_K1 * sl, IN_K1 * sr);
                        let (t2, l2) = tanh_log_cosh_pair(IN_K2 * sl, IN_K2 * sr);
                        let q2 = in_asym.mul(s).mul(s);
                        let f = in_w1.mul(t1).add(in_w2.mul(t2)).div(in_norm).add(q2);
                        let _ = (l1, l2);
                        t[i] = f;
                    }
                }
            }
            // Stage 1: transformer output, then the f32 conversion.
            {
                let mut st = PairResidual::load(f1l, f1r);
                let mut start = 0;
                if ON && !(f1l.primed && f1r.primed) {
                    let inp = t[0];
                    let (t3, l3) = tanh_log_cosh_pair(OUT_DRIVE * inp.lane0(), OUT_DRIVE * inp.lane1());
                    let al = inp.abs();
                    let q = out_asym.mul(inp);
                    let q2 = q.mul(inp);
                    let f = t3.div(out_drive).add(q.mul(al));
                    let big = if ON {
                        l3.div(V::splat(OUT_DRIVE * OUT_DRIVE)).add(q2.mul(al).div(three))
                    } else {
                        V::splat(0.0)
                    };
                    let yl = f1l.step(inp.lane0(), f.lane0(), big.lane0(), 1.0, Mode::On);
                    let yr = f1r.step(inp.lane1(), f.lane1(), big.lane1(), 1.0, Mode::On);
                    rl[0] = yl as f32;
                    rr[0] = yr as f32;
                    st = PairResidual::load(f1l, f1r);
                    start = 1;
                }
                if ON {
                    for i in start..n {
                        let inp = t[i];
                        let (t3, l3) = tanh_log_cosh_pair(OUT_DRIVE * inp.lane0(), OUT_DRIVE * inp.lane1());
                        let al = inp.abs();
                        let q = out_asym.mul(inp);
                        let q2 = q.mul(inp);
                        let f = t3.div(out_drive).add(q.mul(al));
                        let big = l3.div(V::splat(OUT_DRIVE * OUT_DRIVE)).add(q2.mul(al).div(three));
                        let y = st.step_primed(inp, f, big, slope, half);
                        rl[i] = y.lane0() as f32;
                        rr[i] = y.lane1() as f32;
                    }
                    st.store(f1l, f1r);
                } else {
                    for i in 0..n {
                        let inp = t[i];
                        let (t3, l3) = tanh_log_cosh_pair(OUT_DRIVE * inp.lane0(), OUT_DRIVE * inp.lane1());
                        let al = inp.abs();
                        let q = out_asym.mul(inp);
                        let f = t3.div(out_drive).add(q.mul(al));
                        let _ = l3;
                        rl[i] = f.lane0() as f32;
                        rr[i] = f.lane1() as f32;
                    }
                }
            }
        }
    }

    #[inline(never)]
    fn process_atype_pair(&mut self, l: &mut [f32], r: &mut [f32], mode: Mode) {
        match mode {
            Mode::On => self.process_atype_pair_mode::<true>(l, r),
            Mode::Off => self.process_atype_pair_mode::<false>(l, r),
        }
    }

    #[inline(never)]
    fn process_atype_pair_mode<const ON: bool>(&mut self, l: &mut [f32], r: &mut [f32]) {
        if l.is_empty() {
            return;
        }
        let slope = V::splat(1.0);
        let half = V::splat(0.5 * 1.0);
        let [al, ar] = &mut self.a_adaa;
        if !ON {
            al.primed = false;
            ar.primed = false;
        }
        let mut st = PairResidual::load(al, ar);
        let mut start = 0;
        if ON && !(al.primed && ar.primed) {
            let (vl, vr) = (l[0] as f64, r[0] as f64);
            let (v, f, big) = atype_input::<true>(vl, vr);
            let yl = al.step(v.lane0(), f.lane0(), big.lane0(), 1.0, Mode::On);
            let yr = ar.step(v.lane1(), f.lane1(), big.lane1(), 1.0, Mode::On);
            l[0] = yl as f32;
            r[0] = yr as f32;
            st = PairResidual::load(al, ar);
            start = 1;
        }
        if ON {
            for i in start..l.len() {
                let (vl, vr) = (l[i] as f64, r[i] as f64);
                let (v, f, big) = atype_input::<true>(vl, vr);
                let y = st.step_primed(v, f, big, slope, half);
                l[i] = y.lane0() as f32;
                r[i] = y.lane1() as f32;
            }
            st.store(al, ar);
        } else {
            for i in 0..l.len() {
                let (vl, vr) = (l[i] as f64, r[i] as f64);
                let (_, f, _) = atype_input::<false>(vl, vr);
                l[i] = f.lane0() as f32;
                r[i] = f.lane1() as f32;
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
            self.n_adaa[ch].iter_mut().for_each(AdaResidual::reset);
            self.b_adaa[ch].iter_mut().for_each(AdaResidual::reset);
            self.f_adaa[ch].iter_mut().for_each(AdaResidual::reset);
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
    table: LoopTable,
}

const N_V_S: f64 = 20.0;
const LOOP_CURVE: usize = 2049;

/// Local copy of the warped Catmull-Rom table so the paired path can interpolate both lanes.
struct LoopTable {
    values: Box<[f64; LOOP_CURVE]>,
    limit: f64,
    warped_limit: f64,
    scale: f64,
}

impl LoopTable {
    fn build(extent: f64, f: impl Fn(f64) -> f64) -> Self {
        let warped_limit = extent / (1.0 + extent);
        let scale = (LOOP_CURVE - 1) as f64 / (2.0 * warped_limit);
        let mut values = Box::new([0.0; LOOP_CURVE]);
        for (i, v) in values.iter_mut().enumerate() {
            let u = -warped_limit + i as f64 / scale;
            *v = f(u / (1.0 - u.abs()));
        }
        Self { values, limit: extent, warped_limit, scale }
    }

    #[inline]
    fn lookup(&self, x: f64) -> f64 {
        let u = x / (1.0 + x.abs());
        let position = ((u + self.warped_limit) * self.scale).clamp(0.0, (LOOP_CURVE - 1) as f64);
        let i = (position as usize).min(LOOP_CURVE - 2);
        let t = position - i as f64;
        let v = &self.values;
        if i == 0 || i >= LOOP_CURVE - 2 {
            return v[i] + t * (v[i + 1] - v[i]);
        }
        let (a, b, c, d) = (v[i - 1], v[i], v[i + 1], v[i + 2]);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    }

    /// Both inputs are known finite and inside `limit`.
    #[inline(always)]
    fn lookup_pair_inside(&self, x: V, xl: f64, xr: f64) -> V {
        let u = x.div(V::splat(1.0).add(x.abs()));
        let pos = u.add(V::splat(self.warped_limit)).mul(V::splat(self.scale));
        let pos = pos.max(V::splat(0.0)).min(V::splat((LOOP_CURVE - 1) as f64));
        let (pl, pr) = (pos.lane0(), pos.lane1());
        let i0 = (pl as usize).min(LOOP_CURVE - 2);
        let i1 = (pr as usize).min(LOOP_CURVE - 2);
        if i0 == 0 || i0 >= LOOP_CURVE - 2 || i1 == 0 || i1 >= LOOP_CURVE - 2 {
            return self.lookup_pair_slow(xl, xr);
        }
        let t = pos.sub(V::new(i0 as f64, i1 as f64));
        let v = &self.values;
        let (a, b, c, d) = (
            V::new(v[i0 - 1], v[i1 - 1]),
            V::new(v[i0], v[i1]),
            V::new(v[i0 + 1], v[i1 + 1]),
            V::new(v[i0 + 2], v[i1 + 2]),
        );
        let inner = V::splat(3.0).mul(b.sub(c)).add(d).sub(a);
        let term = V::splat(2.0).mul(a).sub(V::splat(5.0).mul(b)).add(V::splat(4.0).mul(c)).sub(d).add(t.mul(inner));
        let poly = c.sub(a).add(t.mul(term));
        b.add(V::splat(0.5).mul(t).mul(poly))
    }

    #[cold]
    #[inline(never)]
    fn lookup_pair_slow(&self, xl: f64, xr: f64) -> V {
        V::new(self.lookup(xl), self.lookup(xr))
    }
}

impl Loop {
    fn new(a0: f64, kappa: f64) -> Self {
        // Unity closed-loop gain at 0 dB drive.
        let beta = 1.0 - 1.0 / (a0 / (1.0 + kappa));
        Self { beta, a0, kappa, table: LoopTable::build(16.0, |x| loop_root(x, beta, a0, kappa)) }
    }

    #[inline]
    fn process(&self, x: f64) -> f64 {
        if x.abs() < self.table.limit {
            self.table.lookup(x)
        } else {
            loop_root(x, self.beta, self.a0, self.kappa)
        }
    }

    #[inline(always)]
    fn process_pair(&self, x: V) -> V {
        let (xl, xr) = (x.lane0(), x.lane1());
        if xl.abs() < self.table.limit && xr.abs() < self.table.limit {
            self.table.lookup_pair_inside(x, xl, xr)
        } else {
            self.process_pair_slow(xl, xr)
        }
    }

    #[cold]
    #[inline(never)]
    fn process_pair_slow(&self, xl: f64, xr: f64) -> V {
        V::new(self.process(xl), self.process(xr))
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

    #[inline]
    fn leg_pair(&self, v: V) -> V {
        let (vl, vr) = (v.lane0(), v.lane1());
        let (ul, ur) = ((vl + LEG_MAX) * LEG_PER_VOLT, (vr + LEG_MAX) * LEG_PER_VOLT);
        let n = (self.value.len() - 1) as f64;
        if !(ul >= 0.0 && ul < n && ur >= 0.0 && ur < n) {
            return self.leg_pair_slow(vl, vr);
        }
        let (il, ir) = (ul as usize, ur as usize);
        let (s1, s2) = (ul - il as f64, ur - ir as f64);
        // Bounds checked above: il, ir <= len - 2.
        let (y0l, y1l, d0l, d1l) = unsafe {
            (*self.value.get_unchecked(il), *self.value.get_unchecked(il + 1), *self.slope.get_unchecked(il), *self.slope.get_unchecked(il + 1))
        };
        let (y0r, y1r, d0r, d1r) = unsafe {
            (*self.value.get_unchecked(ir), *self.value.get_unchecked(ir + 1), *self.slope.get_unchecked(ir), *self.slope.get_unchecked(ir + 1))
        };
        let s = V::new(s1, s2);
        let s2 = s.mul(s);
        let s3 = s2.mul(s);
        let y0 = V::new(y0l, y0r);
        let y1 = V::new(y1l, y1r);
        let d0 = V::new(d0l, d0r);
        let d1 = V::new(d1l, d1r);
        let w0 = V::splat(2.0).mul(s3).sub(V::splat(3.0).mul(s2)).add(V::splat(1.0));
        let w1 = s3.sub(V::splat(2.0).mul(s2)).add(s);
        let w2 = V::splat(3.0).mul(s2).sub(V::splat(2.0).mul(s3));
        let w3 = s3.sub(s2);
        w0.mul(y0).add(w1.mul(d0)).add(w2.mul(y1)).add(w3.mul(d1))
    }

    #[cold]
    #[inline(never)]
    fn leg_pair_slow(&self, vl: f64, vr: f64) -> V {
        V::new(self.leg(vl), self.leg(vr))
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

    const TYPES: [PreampType; 4] = [PreampType::Brit, PreampType::NType, PreampType::Fsf, PreampType::AType];

    fn preamp_for(t: PreampType, adaa: bool, rate: f64) -> Preamp {
        let mut p = Preamp::default();
        p.set_sample_rate(rate);
        adaa::rail_table();
        n_loops();
        leg_table();
        p.set_type(t);
        p.set_adaa_enabled(adaa);
        p
    }

    fn next_u64(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *state
    }

    fn signal(seed: u64, len: usize) -> (Vec<f32>, Vec<f32>) {
        let mut state = seed;
        let gen = |state: &mut u64| {
            let u = (next_u64(state) >> 11) as f64 / (1u64 << 53) as f64;
            ((u - 0.5) * 2.6) as f32
        };
        ((0..len).map(|_| gen(&mut state)).collect(), (0..len).map(|_| gen(&mut state)).collect())
    }

    fn assert_bits(a: &[f32], b: &[f32], what: &str) {
        assert_eq!(a.len(), b.len(), "{what}: length");
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "{what}: sample {i}: {x:?} vs {y:?}");
        }
    }

    fn same_bits_or_nan(a: f32, b: f32) -> bool {
        a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
    }

    fn assert_bits_nonfinite(a: &[f32], b: &[f32], what: &str) {
        assert_eq!(a.len(), b.len(), "{what}: length");
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            assert!(same_bits_or_nan(*x, *y), "{what}: sample {i}: {x:?} ({:08x}) vs {y:?} ({:08x})", x.to_bits(), y.to_bits());
        }
    }

    fn run_scalar(p: &mut Preamp, blocks: &[(Vec<f32>, Vec<f32>)], out: &mut (Vec<f32>, Vec<f32>)) {
        for (l, r) in blocks {
            let (mut l, mut r) = (l.clone(), r.clone());
            p.process(&mut l, 0);
            p.process(&mut r, 1);
            out.0.extend_from_slice(&l);
            out.1.extend_from_slice(&r);
        }
    }

    fn run_pair(p: &mut Preamp, blocks: &[(Vec<f32>, Vec<f32>)], out: &mut (Vec<f32>, Vec<f32>)) {
        for (l, r) in blocks {
            let (mut l, mut r) = (l.clone(), r.clone());
            assert!(p.process_pair(&mut l, &mut r));
            out.0.extend_from_slice(&l);
            out.1.extend_from_slice(&r);
        }
    }

    fn split_blocks(l: &[f32], r: &[f32], sizes: &[usize]) -> Vec<(Vec<f32>, Vec<f32>)> {
        let mut blocks = Vec::new();
        let (mut pos, mut k) = (0usize, 0usize);
        while pos < l.len() {
            let n = sizes[k % sizes.len()].min(l.len() - pos);
            blocks.push((l[pos..pos + n].to_vec(), r[pos..pos + n].to_vec()));
            pos += n;
            k += 1;
        }
        blocks
    }

    #[test]
    fn local_residual_matches_adaa_residual() {
        let mut state = 0x1234_5678_9abc_def0u64;
        let edge = [
            0.0,
            -0.0,
            1.0e-9,
            -1.0e-9,
            1.0000001e-9,
            1.0e-5,
            -1.0e-5,
            1.00001e-5,
            0.1,
            -0.7,
            2.5,
            -8.0,
            1.0e300,
            -1.0e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_1234),
            f64::from_bits(1),
            f64::MIN_POSITIVE,
        ];
        for &(mode, slope) in &[(Mode::On, 1.0), (Mode::On, 0.05), (Mode::Off, 1.0), (Mode::On, -3.0)] {
            let mut a = AdaResidual::default();
            let mut b = adaa::Residual::default();
            for step in 0..20_000 {
                let (x, f, big) = if step % 3 == 0 {
                    let x = edge[step / 3 % edge.len()];
                    let f = edge[(step / 3 + 1) % edge.len()] * 0.75;
                    let big = edge[(step / 3 + 5) % edge.len()] * 0.5;
                    (x, f, big)
                } else {
                    let pick = |s: &mut u64| {
                        let u = ((next_u64(s) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 12.0;
                        if step % 97 == 0 { u * 1.0e-4 } else { u }
                    };
                    (pick(&mut state), pick(&mut state), pick(&mut state))
                };
                let ra = a.step(x, f, big, slope, mode);
                let rb = b.step(x, f, big, slope, mode);
                assert_eq!(ra.to_bits(), rb.to_bits(), "mode {mode:?} slope {slope} step {step}");
                if step % 5000 == 4999 {
                    a.reset();
                    b.reset();
                }
            }
        }
    }

    #[test]
    fn shared_helpers_match_scalar_formulas_bit_for_bit() {
        let values = [
            0.0,
            -0.0,
            1.0e-300,
            -1.0e-300,
            1.0e-12,
            -1.0e-12,
            0.001,
            -0.001,
            0.3,
            -0.5,
            1.0,
            -1.2,
            2.0,
            -2.5,
            7.99,
            -7.99,
            8.0,
            -9.5,
            100.0,
            -1.0e5,
            1.0e300,
            -1.0e300,
            f64::MIN_POSITIVE,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_0042),
            f64::from_bits(0xfff8_0000_0000_0001),
        ];
        let table = adaa::rail_table();
        let check = |bits: u64, scalar_bits: u64, what: &str| {
            assert_eq!(bits, scalar_bits, "{what}: {bits:016x} vs {scalar_bits:016x}");
        };
        for &a in &values {
            for &b in &values {
                let v = V::new(a, b);
                for &(sat, pos, neg, rail) in &[(2.0, 1.5, 1.1, 1.2), (2.5, 1.6, 1.3, 1.2)] {
                    let (f, big) = core_saturate_pair::<true>(v, sat);
                    for (lanes, scalar) in [((f.lane0(), big.lane0()), a), ((f.lane1(), big.lane1()), b)] {
                        check(lanes.0.to_bits(), core_saturate(scalar, sat).to_bits(), "core f");
                        check(lanes.1.to_bits(), adaa::core_saturate_f(scalar, sat).to_bits(), "core big");
                    }
                    let (f, big) = asym_limit_pair::<true>(v, pos, neg, table);
                    for (lanes, scalar) in [((f.lane0(), big.lane0()), a), ((f.lane1(), big.lane1()), b)] {
                        let want_f = asym_limit(scalar, pos, neg);
                        let want_big = adaa::asym_limit_f(scalar, pos, neg);
                        check(lanes.0.to_bits(), want_f.to_bits(), "asym f");
                        check(lanes.1.to_bits(), want_big.to_bits(), "asym big");
                    }
                    let (f, big) = rail_limit_pair::<true>(v, rail, table);
                    for (lanes, scalar) in [((f.lane0(), big.lane0()), a), ((f.lane1(), big.lane1()), b)] {
                        check(lanes.0.to_bits(), rail_limit(scalar, rail).to_bits(), "rail f");
                        check(lanes.1.to_bits(), adaa::rail_limit_f(scalar, rail).to_bits(), "rail big");
                    }
                }
                for &k1 in &[1.15, 2.2, 1.36] {
                    let (t, l) = tanh_log_cosh_pair(k1 * a, k1 * b);
                    let (s0, l0) = adaa::tanh_log_cosh(k1 * a);
                    let (s1, l1) = adaa::tanh_log_cosh(k1 * b);
                    check(t.lane0().to_bits(), s0.to_bits(), "tanh0");
                    check(t.lane1().to_bits(), s1.to_bits(), "tanh1");
                    check(l.lane0().to_bits(), l0.to_bits(), "logcosh0");
                    check(l.lane1().to_bits(), l1.to_bits(), "logcosh1");
                }
                let v = V::new(a, b);
                let same = |x: f64, y: f64| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan());
                assert!(same(v.min(V::splat(0.25)).lane0(), a.min(0.25)));
                assert!(same(v.min(V::splat(0.25)).lane1(), b.min(0.25)));
                assert!(same(v.max(V::splat(0.25)).lane0(), a.max(0.25)));
                assert!(same(v.max(V::splat(0.25)).lane1(), b.max(0.25)));
            }
        }
    }

    #[test]
    fn loop_tables_and_pair_lookup_match_scalar() {
        for &(a0, kappa) in &[(300.0, 0.5), (60.0, 2.0)] {
            let beta = 1.0 - 1.0 / (a0 / (1.0 + kappa));
            let reference = crate::dsp::reduced::Curve::build(16.0, |x| loop_root(x, beta, a0, kappa));
            let lp = Loop::new(a0, kappa);
            assert_eq!(lp.table.limit.to_bits(), reference.limit.to_bits());
            let mut state = 0x1234_5678_9abc_def0u64;
            let mut values = vec![
                -16.0,
                -15.999999,
                -15.9999,
                -8.0,
                -1.0,
                -1.0e-9,
                -0.0,
                0.0,
                1.0e-9,
                0.5,
                15.9999,
                15.999999,
                16.0,
            ];
            for _ in 0..5000 {
                let x = ((next_u64(&mut state) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 33.0;
                values.push(x);
            }
            for &x in &values {
                if x.abs() < lp.table.limit {
                    assert_eq!(lp.table.lookup(x).to_bits(), reference.lookup(x).to_bits(), "table lookup {x}");
                }
            }
            let edge = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0e300, -1.0e300, 16.0, -16.0, -0.0, 1.0e-300];
            for (i, &a) in values.iter().chain(edge.iter()).enumerate() {
                let b = values[(i * 7 + 3) % values.len()];
                let got = lp.process_pair(V::new(a, b));
                let want_a = lp.process(a);
                let want_b = lp.process(b);
                let same = |x: f64, y: f64| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan());
                assert!(same(got.lane0(), want_a), "pair L {a} {b}: {:016x} vs {:016x}", got.lane0().to_bits(), want_a.to_bits());
                assert!(same(got.lane1(), want_b), "pair R {a} {b}: {:016x} vs {:016x}", got.lane1().to_bits(), want_b.to_bits());
            }
        }
    }

    #[test]
    fn pair_residual_step_matches_scalar_step_bit_for_bit() {
        let edge = [
            0.0,
            -0.0,
            1.0e-9,
            -1.0e-9,
            1.0000001e-9,
            1.0e-5,
            -1.0e-5,
            1.00001e-5,
            0.1,
            -0.7,
            2.5,
            -8.0,
            1.0e300,
            -1.0e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_1234),
            f64::from_bits(0x7ff8_0000_0000_5678),
            f64::from_bits(1),
            f64::MIN_POSITIVE,
        ];
        let mut state = 0xfeed_face_cafe_beefu64;
        let pick = |s: &mut u64| {
            ((next_u64(s) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 6.0
        };
        let same = |a: f64, b: f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
        for &slope in &[1.0, 0.0500375, -2.0] {
            let mut da = AdaResidual { x1: 0.1, f1: 0.2, r1: 0.3, apx: 0.4, apy: 0.5, primed: true };
            let mut db = AdaResidual { x1: -0.1, f1: -0.2, r1: -0.3, apx: -0.4, apy: -0.5, primed: true };
            for trial in 0..20_000 {
                let (xa, xb, fa, fb, ba, bb) = if trial % 2 == 0 {
                    let e = |i: usize| edge[i % edge.len()];
                    (e(trial), e(trial / 7 + 3), e(trial / 11 + 5), e(trial / 13 + 1), e(trial / 17 + 9), e(trial / 19 + 4))
                } else {
                    (pick(&mut state), pick(&mut state), pick(&mut state), pick(&mut state), pick(&mut state), pick(&mut state))
                };
                let (mut ca, mut cb) = (da, db);
                let want_a = da.step(xa, fa, ba, slope, Mode::On);
                let want_b = db.step(xb, fb, bb, slope, Mode::On);
                let mut ps = PairResidual::load(&ca, &cb);
                let got = ps.step_primed(V::new(xa, xb), V::new(fa, fb), V::new(ba, bb), V::splat(slope), V::splat(0.5 * slope));
                assert!(same(got.lane0(), want_a), "L slope {slope} trial {trial}: {:016x} vs {:016x}", got.lane0().to_bits(), want_a.to_bits());
                assert!(same(got.lane1(), want_b), "R slope {slope} trial {trial}: {:016x} vs {:016x}", got.lane1().to_bits(), want_b.to_bits());
                ps.store(&mut ca, &mut cb);
                for (name, a, b) in [
                    ("x1", ca.x1, da.x1),
                    ("f1", ca.f1, da.f1),
                    ("r1", ca.r1, da.r1),
                    ("apx", ca.apx, da.apx),
                    ("apy", ca.apy, da.apy),
                    ("x1b", cb.x1, db.x1),
                    ("f1b", cb.f1, db.f1),
                    ("r1b", cb.r1, db.r1),
                    ("apxb", cb.apx, db.apx),
                    ("apyb", cb.apy, db.apy),
                ] {
                    assert!(same(a, b), "{name} trial {trial}: {:016x} vs {:016x}", a.to_bits(), b.to_bits());
                }
                da = ca;
                db = cb;
            }
        }
    }

    #[test]
    fn pair_matches_scalar_every_type_adaa_and_block_size() {
        let sizes_list: [&[usize]; 5] = [&[1], &[37], &[64], &[512], &[4096]];
        for t in TYPES {
            for adaa_on in [false, true] {
                for sizes in sizes_list {
                    let total = 3000 + sizes[0];
                    let (l, r) = signal(0x9e37_79b9_7f4a_7c15 ^ ((t as u64) << 32) ^ (adaa_on as u64), total);
                    let blocks = split_blocks(&l, &r, sizes);
                    let mut scalar = preamp_for(t, adaa_on, 48000.0);
                    let mut pair = preamp_for(t, adaa_on, 48000.0);
                    let (mut out_s, mut out_p) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
                    run_scalar(&mut scalar, &blocks, &mut out_s);
                    run_pair(&mut pair, &blocks, &mut out_p);
                    assert_bits(&out_s.0, &out_p.0, &format!("{t:?} adaa={adaa_on} sizes={sizes:?} L"));
                    assert_bits(&out_s.1, &out_p.1, &format!("{t:?} adaa={adaa_on} sizes={sizes:?} R"));
                    // Drain both with identical blocks: any internal-state drift shows up here.
                    let (dl, dr) = signal(0xdead_beef_cafe_f00d, 777);
                    let drain = split_blocks(&dl, &dr, &[13, 64, 1, 128]);
                    let (mut drain_s, mut drain_p) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
                    run_scalar(&mut scalar, &drain, &mut drain_s);
                    run_pair(&mut pair, &drain, &mut drain_p);
                    assert_bits(&drain_s.0, &drain_p.0, &format!("{t:?} adaa={adaa_on} drain L"));
                    assert_bits(&drain_s.1, &drain_p.1, &format!("{t:?} adaa={adaa_on} drain R"));
                }
            }
        }
    }

    #[test]
    fn pair_matches_scalar_rates_mono_reset_and_non_finite() {
        let edge: Vec<f32> = vec![
            0.0,
            -0.0,
            f32::from_bits(1),
            1.0e-30,
            -1.0e-30,
            0.25,
            -0.75,
            1.5,
            -2.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            f32::from_bits(0x7fc0_1234),
            f32::MAX,
            f32::MIN,
            0.5,
        ];
        for t in TYPES {
            for adaa_on in [false, true] {
                for &rate in &[44100.0, 96000.0, 192000.0] {
                    let mut scalar = preamp_for(t, adaa_on, rate);
                    let mut pair = preamp_for(t, adaa_on, rate);
                    let mut state = 0x1357_9bdf_2468_ace0u64 ^ ((t as u64) << 8);
                    let mut blocks = Vec::new();
                    for b in 0..9 {
                        let n = [1usize, 37, 64, edge.len(), 512, 129, 64, 17, 64][b];
                        let mut l = Vec::with_capacity(n);
                        let mut r = Vec::with_capacity(n);
                        for i in 0..n {
                            if b == 3 && i < edge.len() {
                                l.push(edge[i]);
                                r.push(edge[edge.len() - 1 - i]);
                            } else {
                                l.push(((next_u64(&mut state) >> 11) as f64 / (1u64 << 53) as f64 * 2.4 - 1.2) as f32);
                                r.push(((next_u64(&mut state) >> 11) as f64 / (1u64 << 53) as f64 * 2.4 - 1.2) as f32);
                            }
                        }
                        blocks.push((l, r));
                    }
                    let (mut out_s, mut out_p) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
                    run_scalar(&mut scalar, &blocks[..4], &mut out_s);
                    run_pair(&mut pair, &blocks[..4], &mut out_p);
                    assert_bits_nonfinite(&out_s.0, &out_p.0, &format!("{t:?} adaa={adaa_on} {rate} nonfinite L"));
                    assert_bits_nonfinite(&out_s.1, &out_p.1, &format!("{t:?} adaa={adaa_on} {rate} nonfinite R"));
                    scalar.reset();
                    pair.reset();
                    let (mut out_s2, mut out_p2) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
                    run_scalar(&mut scalar, &blocks[4..], &mut out_s2);
                    run_pair(&mut pair, &blocks[4..], &mut out_p2);
                    assert_bits(&out_s2.0, &out_p2.0, &format!("{t:?} adaa={adaa_on} {rate} reset L"));
                    assert_bits(&out_s2.1, &out_p2.1, &format!("{t:?} adaa={adaa_on} {rate} reset R"));

                    // Mono: one channel through the scalar process, matching the pair path's channel 0.
                    let mut mono = preamp_for(t, adaa_on, rate);
                    let (ml, mr) = blocks[0].clone();
                    let mut mono_out = ml.clone();
                    mono.process(&mut mono_out, 0);
                    let mut pair_mono = preamp_for(t, adaa_on, rate);
                    let mut pl = ml;
                    let mut pr = mr.clone();
                    assert!(pair_mono.process_pair(&mut pl, &mut pr));
                    assert_bits(&mono_out, &pl, &format!("{t:?} adaa={adaa_on} {rate} mono"));
                }
            }
        }
    }

    #[test]
    fn pair_matches_scalar_nonfinite_both_channels_positions_and_unreset_recovery() {
        let edges = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        let positions = [0usize, 1, 63, 64, 127, 128];
        let mut scenarios = 0usize;
        let mut compared = 0usize;
        let mut subsequent_compared = 0usize;
        let mut by_edge_side = [[0usize; 2]; 3];
        for t in TYPES {
            for adaa_on in [false, true] {
                for (edge_idx, &edge) in edges.iter().enumerate() {
                    for (side, side_count) in by_edge_side[edge_idx].iter_mut().enumerate() {
                        for &at in &positions {
                            let mut scalar = preamp_for(t, adaa_on, 48000.0);
                            let mut pair = preamp_for(t, adaa_on, 48000.0);
                            for block in 0..4 {
                                let mut l: Vec<f32> = (0..129).map(|i| (((i + block * 129) as f32) * 0.051).sin() * 0.7).collect();
                                let mut r: Vec<f32> = (0..129).map(|i| (((i + block * 129) as f32) * 0.073).cos() * 0.6).collect();
                                if block == 1 {
                                    if side == 0 {
                                        l[at] = edge;
                                        assert!(if edge.is_nan() { l[at].is_nan() } else { l[at] == edge && l[at].is_infinite() });
                                    } else {
                                        r[at] = edge;
                                        assert!(if edge.is_nan() { r[at].is_nan() } else { r[at] == edge && r[at].is_infinite() });
                                    }
                                }
                                let (mut sl, mut sr, mut pl, mut pr) = (l.clone(), r.clone(), l, r);
                                scalar.process(&mut sl, 0);
                                scalar.process(&mut sr, 1);
                                assert!(pair.process_pair(&mut pl, &mut pr));
                                for (chan, expected, got) in [(0, &sl, &pl), (1, &sr, &pr)] {
                                    assert_eq!(expected.len(), got.len());
                                    for (i, (a, b)) in expected.iter().zip(got).enumerate() {
                                        assert!(
                                            same_bits_or_nan(*a, *b),
                                            "{t:?} adaa={adaa_on} edge={edge:?} side={side} at={at} block={block} chan={chan} sample={i}: {a:?} ({:08x}) vs {b:?} ({:08x})",
                                            a.to_bits(),
                                            b.to_bits()
                                        );
                                        compared += 1;
                                        if block >= 2 {
                                            subsequent_compared += 1;
                                        }
                                    }
                                }
                            }
                            scenarios += 1;
                            *side_count += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(scenarios, 4 * 2 * 3 * 2 * 6);
        assert_eq!(compared, scenarios * 4 * 129 * 2);
        assert_eq!(subsequent_compared, scenarios * 2 * 129 * 2);
        assert_eq!(by_edge_side, [[48, 48], [48, 48], [48, 48]]);
    }

    #[test]
    fn pair_mixed_scalar_calls_and_unequal_lengths() {
        let (l, r) = signal(0xfeed_f00d_1234_5678, 600);
        for t in TYPES {
            for adaa_on in [false, true] {
                let mut scalar = preamp_for(t, adaa_on, 48000.0);
                let mut mixed = preamp_for(t, adaa_on, 48000.0);
                let (mut sl, mut sr) = (l.clone(), r.clone());
                scalar.process(&mut sl, 0);
                scalar.process(&mut sr, 1);
                let (mut ml, mut mr) = (l.clone(), r.clone());
                assert!(mixed.process_pair(&mut ml[..37], &mut mr[..37]));
                mixed.process(&mut ml[37..119], 0);
                mixed.process(&mut mr[37..119], 1);
                assert!(mixed.process_pair(&mut ml[119..400], &mut mr[119..400]));
                mixed.process(&mut ml[400..], 0);
                mixed.process(&mut mr[400..], 1);
                assert_bits(&sl, &ml, &format!("{t:?} adaa={adaa_on} mixed L"));
                assert_bits(&sr, &mr, &format!("{t:?} adaa={adaa_on} mixed R"));

                let mut uneven = preamp_for(t, adaa_on, 48000.0);
                let mut ul = vec![0.5f32; 10];
                let mut ur = vec![0.25f32; 7];
                let (ul0, ur0) = (ul.clone(), ur.clone());
                assert!(!uneven.process_pair(&mut ul, &mut ur));
                assert_eq!(ul, ul0);
                assert_eq!(ur, ur0);
                let mut expected_l = ul0.clone();
                let mut expected_r = ur0.clone();
                let mut expected = preamp_for(t, adaa_on, 48000.0);
                expected.process(&mut expected_l, 0);
                expected.process(&mut expected_r, 1);
                uneven.process(&mut ul, 0);
                uneven.process(&mut ur, 1);
                assert_bits(&ul, &expected_l, &format!("{t:?} adaa={adaa_on} uneven L"));
                assert_bits(&ur, &expected_r, &format!("{t:?} adaa={adaa_on} uneven R"));
            }
        }
    }

    #[test]
    fn pair_dispatch_preserves_fallback_and_hq() {
        for t in TYPES {
            let mut p = preamp_for(t, true, 48000.0);
            p.set_bypassed(true);
            let (mut l, mut r) = (vec![0.25f32; 33], vec![-0.5f32; 33]);
            let (l0, r0) = (l.clone(), r.clone());
            assert!(!p.process_pair(&mut l, &mut r));
            assert_eq!(l, l0);
            assert_eq!(r, r0);

            p.set_bypassed(false);
            p.set_type(PreampType::Off);
            assert!(!p.process_pair(&mut l, &mut r));
            assert_eq!(l, l0);
            assert_eq!(r, r0);
        }
        // HQ: process_pair keeps routing to the untouched process_hq_pair path.
        let mut n = Preamp::default();
        n.prepare(48000.0);
        n.set_type(PreampType::NType);
        n.set_circuit_enabled(true);
        let mut n2 = Preamp::default();
        n2.prepare(48000.0);
        n2.set_type(PreampType::NType);
        n2.set_circuit_enabled(true);
        n.set_adaa_enabled(false);
        n2.set_adaa_enabled(false);
        let (l, r) = signal(0x0bad_c0de_5555_aaaa, 16);
        let (mut l1, mut r1, mut l2, mut r2) = (l.clone(), r.clone(), l.clone(), r.clone());
        let hq = n.process_hq_pair(&mut l1, &mut r1);
        let pair = n2.process_pair(&mut l2, &mut r2);
        assert_eq!(hq, pair);
        if hq {
            assert_bits(&l1, &l2, "HQ L");
            assert_bits(&r1, &r2, "HQ R");
        }
        let mut hq_direct = Preamp::default();
        hq_direct.prepare(48000.0);
        assert!(!hq_direct.process_hq_pair(&mut l1, &mut r1));
    }

    #[test]
    fn paired_leg_table_matches_scalar() {
        let t = leg_table();
        let values = [
            -40.0,
            -39.999,
            -20.0,
            -1.0,
            -1.0e-12,
            -0.0,
            0.0,
            1.0e-12,
            0.5,
            20.0,
            39.999,
            40.0,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
            f64::from_bits(0x7ff8_0000_0000_1234),
        ];
        let mut state = 0x2468_ace0_1357_9bdfu64;
        for i in 0..20_000 {
            let a = if i < values.len() * values.len() {
                values[i / values.len() % values.len()]
            } else {
                ((next_u64(&mut state) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 90.0
            };
            let b = if i < values.len() * values.len() {
                values[i % values.len()]
            } else {
                ((next_u64(&mut state) >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 90.0
            };
            let got = t.leg_pair(V::new(a, b));
            let same = |x: f64, y: f64| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan());
            assert!(same(got.lane0(), t.leg(a)), "leg L {a} {b}: {:016x} vs {:016x}", got.lane0().to_bits(), t.leg(a).to_bits());
            assert!(same(got.lane1(), t.leg(b)), "leg R {a} {b}: {:016x} vs {:016x}", got.lane1().to_bits(), t.leg(b).to_bits());
        }
    }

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
