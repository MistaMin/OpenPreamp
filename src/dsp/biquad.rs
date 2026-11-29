//! Second-order sections and the cookbook low and high pass the preamp's band limits use.

use std::f64::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Default for Coeffs {
    fn default() -> Self {
        Self::BYPASS
    }
}

impl Coeffs {
    pub const BYPASS: Coeffs = Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };
}

/// Transposed direct form II, double-precision state.
#[derive(Debug, Clone, Copy, Default)]
pub struct Biquad {
    pub c: Coeffs,
    z1: f64,
    z2: f64,
}

impl Biquad {
    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline(always)]
    pub fn tick(&mut self, x: f64) -> f64 {
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    /// One sample through, rounded to `f32` as the 1.6.x section did.
    #[inline(always)]
    pub fn process(&mut self, x: f32) -> f32 {
        self.tick(x as f64) as f32
    }
}

fn cookbook_lp(w0: f64, q: f64) -> Coeffs {
    let alpha = w0.sin() / (2.0 * q);
    let c = w0.cos();
    let a0 = 1.0 + alpha;
    Coeffs { b0: (1.0 - c) / 2.0 / a0, b1: (1.0 - c) / a0, b2: (1.0 - c) / 2.0 / a0, a1: -2.0 * c / a0, a2: (1.0 - alpha) / a0 }
}

fn cookbook_hp(w0: f64, q: f64) -> Coeffs {
    let alpha = w0.sin() / (2.0 * q);
    let c = w0.cos();
    let a0 = 1.0 + alpha;
    Coeffs { b0: (1.0 + c) / 2.0 / a0, b1: -(1.0 + c) / a0, b2: (1.0 + c) / 2.0 / a0, a1: -2.0 * c / a0, a2: (1.0 - alpha) / a0 }
}

pub fn low_pass(sr: f64, freq: f64, q: f64) -> Coeffs {
    cookbook_lp(2.0 * PI * freq / sr, q)
}

pub fn high_pass(sr: f64, freq: f64, q: f64) -> Coeffs {
    cookbook_hp(2.0 * PI * freq / sr, q)
}

/// Numerical safety net only: a bilinear design at or above Nyquist is unstable.
pub fn safe_freq(sr: f64, freq: f64) -> f64 {
    freq.min(sr * 0.49)
}
