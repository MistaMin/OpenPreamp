//! The session-rate filters ahead of the preamp: 12 dB/octave Butterworth high and low cuts, and the
//! 6 dB/octave mono maker (a one-pole high pass on Side). Coefficients, state and the 10 ms frequency
//! smoothing all run at the host rate, outside oversampling.

use super::biquad::{self, Biquad};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

fn slew(rate: f64) -> f64 {
    1.0 - (-1.0 / (0.01 * rate)).exp()
}

pub struct Cuts {
    rate: f64,
    hp: f64,
    lp: f64,
    hp_target: f64,
    lp_target: f64,
    slew: f64,
    phase: u32,
    moving: bool,
    high: [Biquad; 2],
    low: [Biquad; 2],
}

impl Default for Cuts {
    fn default() -> Self {
        let mut c = Self { rate: 48000.0, hp: 20.0, lp: 20000.0, hp_target: 20.0, lp_target: 20000.0, slew: 0.0, phase: 0, moving: false, high: Default::default(), low: Default::default() };
        c.prepare(48000.0);
        c
    }
}

impl Cuts {
    /// Jumps to the target frequencies and clears the filters (no allocation).
    pub fn prepare(&mut self, rate: f64) {
        self.rate = rate;
        self.hp = self.hp_target;
        self.lp = self.lp_target;
        self.phase = 0;
        self.moving = false;
        self.slew = slew(rate);
        self.reset();
        self.update();
    }

    pub fn reset(&mut self) {
        self.high.iter_mut().chain(self.low.iter_mut()).for_each(Biquad::reset);
    }

    pub fn set_frequencies(&mut self, high_pass: f64, low_pass: f64) {
        self.moving = self.moving || high_pass != self.hp_target || low_pass != self.lp_target;
        self.hp_target = high_pass;
        self.lp_target = low_pass;
    }

    /// Once per sample: glides toward the targets, new coefficients every 16 samples.
    #[inline]
    pub fn tick(&mut self) {
        if !self.moving {
            return;
        }
        self.hp += self.slew * (self.hp_target - self.hp);
        self.lp += self.slew * (self.lp_target - self.lp);
        let settled = (self.hp - self.hp_target).abs() < 1e-7 * self.hp_target && (self.lp - self.lp_target).abs() < 1e-7 * self.lp_target;
        if settled {
            self.hp = self.hp_target;
            self.lp = self.lp_target;
            self.moving = false;
        }
        self.phase += 1;
        if self.phase == 16 || settled {
            self.phase = 0;
            self.update();
        }
    }

    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        self.low[ch].process(self.high[ch].process(x))
    }

    fn update(&mut self) {
        let f = |hz: f64| hz.clamp(5.0, self.rate * 0.475);
        let (hp, lp) = (biquad::high_pass(self.rate, f(self.hp), FRAC_1_SQRT_2), biquad::low_pass(self.rate, f(self.lp), FRAC_1_SQRT_2));
        for b in &mut self.high {
            b.c = hp;
        }
        for b in &mut self.low {
            b.c = lp;
        }
    }
}

/// One-pole, bilinear-transform high pass, -3 dB at the cutoff (20 to 500 Hz).
pub struct MonoMaker {
    rate: f64,
    frequency: f64,
    target: f64,
    slew: f64,
    state: f64,
    coefficient: f64,
    phase: u32,
    moving: bool,
}

impl Default for MonoMaker {
    fn default() -> Self {
        let mut m = Self { rate: 48000.0, frequency: 20.0, target: 20.0, slew: 0.0, state: 0.0, coefficient: 0.0, phase: 0, moving: false };
        m.prepare(48000.0, 20.0);
        m
    }
}

impl MonoMaker {
    pub fn prepare(&mut self, rate: f64, cutoff: f64) {
        self.rate = rate;
        self.frequency = cutoff;
        self.target = cutoff;
        self.phase = 0;
        self.moving = false;
        self.slew = slew(rate);
        self.reset();
        self.update();
    }

    pub fn reset(&mut self) {
        self.state = 0.0;
    }

    pub fn set_frequency(&mut self, cutoff: f64) {
        self.moving = self.moving || cutoff != self.target;
        self.target = cutoff;
    }

    #[inline]
    pub fn process(&mut self, side: f32) -> f32 {
        if self.moving {
            self.frequency += self.slew * (self.target - self.frequency);
            if (self.frequency - self.target).abs() < 1e-7 * self.target {
                self.frequency = self.target;
                self.moving = false;
            }
            // PF-1: a new coefficient (a `tan`) every 16 samples of a glide, as the cuts do.
            self.phase += 1;
            if self.phase == 16 || !self.moving {
                self.phase = 0;
                self.update();
            }
        }
        let x = side as f64;
        let v = (x - self.state) * self.coefficient;
        let low = v + self.state;
        self.state = low + v;
        (x - low) as f32
    }

    fn update(&mut self) {
        let g = (PI * self.frequency.clamp(20.0, (self.rate * 0.475).min(500.0)) / self.rate).tan();
        self.coefficient = g / (1.0 + g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_db(rate: f64, hz: f64, mut f: impl FnMut(f32) -> f32) -> f64 {
        let n = (rate * 2.0) as usize;
        let (mut si, mut so) = (0.0, 0.0);
        for i in 0..n {
            let x = (2.0 * PI * hz * i as f64 / rate).sin() as f32;
            let y = f(x);
            if i > n / 2 {
                si += (x as f64).powi(2);
                so += (y as f64).powi(2);
            }
        }
        10.0 * (so / si).log10()
    }

    #[test]
    fn cuts_are_minus_3_db_at_the_corner_and_12_db_per_octave_below() {
        let mut c = Cuts::default();
        c.set_frequencies(200.0, 20000.0);
        c.prepare(48000.0);
        assert!((gain_db(48000.0, 200.0, |x| c.process(0, x)) + 3.0).abs() < 0.1);
        c.reset();
        assert!((gain_db(48000.0, 25.0, |x| c.process(0, x)) + 36.0).abs() < 0.5, "three octaves below: -36 dB");
    }

    #[test]
    fn a_mono_maker_glide_ends_on_the_target_coefficient() {
        let (mut glided, mut direct) = (MonoMaker::default(), MonoMaker::default());
        glided.prepare(48000.0, 20.0);
        direct.prepare(48000.0, 300.0);
        glided.set_frequency(300.0);
        for _ in 0..48000 {
            glided.process(0.1);
        }
        assert!(!glided.moving);
        assert_eq!(glided.coefficient, direct.coefficient);
    }

    #[test]
    fn mono_maker_is_minus_3_db_at_the_corner_and_6_db_per_octave_below() {
        let mut m = MonoMaker::default();
        m.prepare(48000.0, 160.0);
        assert!((gain_db(48000.0, 160.0, |x| m.process(x)) + 3.01).abs() < 0.1);
        m.reset();
        assert!((gain_db(48000.0, 20.0, |x| m.process(x)) + 18.0).abs() < 0.5, "three octaves below: about -18 dB");
    }
}
