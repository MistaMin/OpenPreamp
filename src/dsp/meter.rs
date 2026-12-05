//! Audio-clocked meter detectors (OpenPreamp 1.3.0's `Metering.h`): Peak, RMS, VU (second-order,
//! IEC 268-17), K-12/14/20, and the DIN, Nordic, BBC and EBU PPMs, with A/B/C/D/K weighting for the
//! RMS family and the AES-17 (+3 dB) option. No allocation; each tap owns its histories.

use std::f64::consts::{PI, SQRT_2};

/// Choice indices 0 and 1 keep the Peak/RMS values of older sessions.
pub const PEAK: usize = 0;
pub const RMS: usize = 1;
pub const VU: usize = 2;
pub const K12: usize = 3;
pub const K20: usize = 5;
pub const DIN: usize = 6;
pub const NORDIC: usize = 7;
pub const BBC: usize = 8;

/// Weighting curves: none (Z), A, B, C, D, K.
const Z: usize = 0;
const A: usize = 1;
const B: usize = 2;
const C: usize = 3;
const D: usize = 4;
const K: usize = 5;

/// The RMS family: plain RMS and the K scales (the modes the weighting applies to).
pub fn is_rms(mode: usize) -> bool {
    mode == RMS || (K12..=K20).contains(&mode)
}

fn db(x: f64) -> f32 {
    if x > 1e-10 { (20.0 * x.log10()) as f32 } else { -99.0 }
}

#[derive(Clone, Copy)]
struct Section {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Default for Section {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}

impl Section {
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn magnitude(&self, w: f64) -> f64 {
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let num = (self.b0 + self.b1 * c1 + self.b2 * c2).hypot(self.b1 * s1 + self.b2 * s2);
        let den = (1.0 + self.a1 * c1 + self.a2 * c2).hypot(self.a1 * s1 + self.a2 * s2);
        num / den
    }
}

#[derive(Clone, Copy, Default)]
struct Weighting {
    stages: [Section; 3],
    count: usize,
}

impl Weighting {
    /// Bilinear transform of the analog section (b2 s^2 + b1 s + b0) / (a2 s^2 + a1 s + a0).
    #[allow(clippy::too_many_arguments)]
    fn analog(&mut self, fs: f64, b2: f64, b1: f64, b0: f64, a2: f64, a1: f64, a0: f64) {
        let t = 2.0 * fs;
        let den = a2 * t * t + a1 * t + a0;
        self.stages[self.count] = Section {
            b0: (b2 * t * t + b1 * t + b0) / den,
            b1: (-2.0 * b2 * t * t + 2.0 * b0) / den,
            b2: (b2 * t * t - b1 * t + b0) / den,
            a1: (-2.0 * a2 * t * t + 2.0 * a0) / den,
            a2: (a2 * t * t - a1 * t + a0) / den,
            ..Section::default()
        };
        self.count += 1;
    }

    /// Inverse bilinear transform of the normative 48 kHz BS.1770 coefficients.
    fn from48(&mut self, fs: f64, b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) {
        let t = 96000.0;
        self.analog(fs, (b0 - b1 + b2) / (t * t), 2.0 * (b0 - b2) / t, b0 + b1 + b2, (1.0 - a1 + a2) / (t * t), 2.0 * (1.0 - a2) / t, 1.0 + a1 + a2);
    }

    fn prepare(&mut self, fs: f64, curve: usize) {
        *self = Self::default();
        if curve == K {
            self.from48(fs, 1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585);
            self.from48(fs, 1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621);
        } else if (A..=C).contains(&curve) {
            let lo = 2.0 * PI * 20.598997;
            let hi = 2.0 * PI * 12194.217;
            self.analog(fs, 1.0, 0.0, 0.0, 1.0, 2.0 * lo, lo * lo);
            if curve == A {
                self.analog(fs, 1.0, 0.0, 0.0, 1.0, 2.0 * PI * (107.65265 + 737.86223), 4.0 * PI * PI * 107.65265 * 737.86223);
            }
            if curve == B {
                self.analog(fs, 0.0, 1.0, 0.0, 0.0, 1.0, 2.0 * PI * 158.489319);
            }
            self.analog(fs, 0.0, 0.0, hi * hi, 1.0, 2.0 * hi, hi * hi);
        } else if curve == D {
            // IEC 537 aircraft-noise weighting, in rad/s; normalized at 1 kHz.
            self.analog(fs, 0.0, 1.0, 0.0, 0.0, 1.0, 1776.3);
            self.analog(fs, 1.0, 6532.0, 40975000.0, 1.0, 21514.0, 388360000.0);
            self.analog(fs, 0.0, 0.0, 7288.5, 0.0, 1.0, 7288.5);
        }
        if curve != Z && curve != K {
            let h: f64 = self.stages[..self.count].iter().map(|s| s.magnitude(2.0 * PI * 1000.0 / fs)).product();
            let s = &mut self.stages[0];
            s.b0 /= h;
            s.b1 /= h;
            s.b2 /= h;
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        self.stages[..self.count].iter_mut().fold(x, |x, s| s.tick(x))
    }
}

#[derive(Clone, Copy, Default)]
struct Channel {
    filter: Weighting,
    power: f64,
    vu: f64,
    vu_velocity: f64,
    ppm: f64,
    peak: f64,
}

/// VU movement: second order, position the full-wave-rectified level scaled to RMS.
const VU_ZETA: f64 = 0.82;
const VU_WN: f64 = 14.0;
const SINE_TO_RMS: f64 = PI / (2.0 * SQRT_2);
/// Above this position (-120 dB) the needle is far from its 1e-9 floor for a whole sample.
const VU_LINEAR_ABOVE: f64 = 1e-6;

pub struct Meter {
    channels: [Channel; 2],
    level: [f32; 2],
    rate: f64,
    rms_c: f64,
    attack_c: f64,
    release_c: f64,
    peak_c: f64,
    mode: Option<usize>,
    weight: usize,
    vu_substeps: usize,
    vu_step: f64,
    /// One sample of the movement (all its substeps) as one linear step: rows for the position and
    /// the velocity, columns for the old position, the old velocity and the rectified input.
    vu_map: [[f64; 3]; 2],
    aes: bool,
}

impl Default for Meter {
    fn default() -> Self {
        let mut m = Self {
            channels: Default::default(),
            level: [-99.0; 2],
            rate: 48000.0,
            rms_c: 0.0,
            attack_c: 0.0,
            release_c: 0.0,
            peak_c: 0.0,
            mode: None,
            weight: Z,
            vu_substeps: 1,
            vu_step: 1.0 / 48000.0,
            vu_map: [[0.0; 3]; 2],
            aes: false,
        };
        m.prepare(48000.0);
        m
    }
}

impl Meter {
    pub fn prepare(&mut self, fs: f64) {
        self.rate = fs.max(8000.0);
        self.mode = None;
        self.configure(VU, Z, false);
    }

    /// Cheap when nothing changed. AES-17 is a scale offset, not a new detector, so it keeps the
    /// histories.
    pub fn configure(&mut self, mode: usize, weight: usize, aes: bool) {
        let mode = mode.min(9);
        let weight = if is_rms(mode) { weight.min(5) } else { Z };
        self.aes = aes;
        if self.mode == Some(mode) && self.weight == weight {
            return;
        }
        self.mode = Some(mode);
        self.weight = weight;
        let rate = self.rate;
        self.rms_c = (-1.0 / (rate * 0.3)).exp();
        self.vu_substeps = ((192000.0 / rate).ceil() as usize).max(1);
        self.vu_step = 1.0 / (rate * self.vu_substeps as f64);
        // The substeps are linear away from the needle's floor: run them on the three unit inputs.
        let unit = |vu: f64, velocity: f64, a: f64| {
            let (mut vu, mut velocity) = (vu, velocity);
            for _ in 0..self.vu_substeps {
                velocity += (VU_WN * VU_WN * (a * SINE_TO_RMS - vu) - 2.0 * VU_ZETA * VU_WN * velocity) * self.vu_step;
                vu += velocity * self.vu_step;
            }
            [vu, velocity]
        };
        let (p, v, a) = (unit(1.0, 0.0, 0.0), unit(0.0, 1.0, 0.0), unit(0.0, 0.0, 1.0));
        self.vu_map = [[p[0], v[0], a[0]], [p[1], v[1], a[1]]];
        let integration = if mode == DIN || mode == NORDIC { 0.005 } else { 0.010 };
        self.attack_c = (-(2.2 * 5f64.ln()) / (rate * integration)).exp();
        let fall_seconds = match mode {
            DIN => 1.5,
            NORDIC => 1.7,
            BBC => 3.0,
            _ => 2.8,
        };
        let fall_db = match mode {
            DIN | NORDIC => 20.0,
            BBC => 26.0,
            _ => 24.0,
        };
        self.release_c = 10f64.powf(-fall_db / (20.0 * rate * fall_seconds));
        self.peak_c = 10f64.powf(-24.0 / (20.0 * rate));
        for (c, l) in self.channels.iter_mut().zip(&mut self.level) {
            *c = Channel::default();
            c.filter.prepare(rate, weight);
            *l = -99.0;
        }
    }

    pub fn reset(&mut self) {
        if let Some(mode) = self.mode.take() {
            self.configure(mode, self.weight, self.aes);
        }
    }

    /// Up to two channels of one block; a missing channel reads as silence.
    pub fn push(&mut self, io: &[&mut [f32]], frames: usize) {
        let mode = self.mode.unwrap_or(VU);
        if mode == VU {
            self.push_vu(io, frames);
        } else {
            for ch in 0..2 {
                let s = &mut self.channels[ch];
                let data = io.get(ch).map(|d| &d[..frames]);
                for i in 0..frames {
                    let x = data.map_or(0.0, |d| d[i] as f64);
                    let x = if x.is_finite() { x } else { 0.0 };
                    let a = x.abs();
                    match mode {
                        PEAK => s.peak = a.max(s.peak * self.peak_c),
                        m if is_rms(m) => {
                            let y = s.filter.tick(x);
                            s.power = self.rms_c * s.power + (1.0 - self.rms_c) * y * y;
                        }
                        _ => s.ppm = if a > s.ppm { self.attack_c * s.ppm + (1.0 - self.attack_c) * a } else { s.ppm * self.release_c },
                    }
                }
            }
        }
        for (s, level) in self.channels.iter().zip(&mut self.level) {
            let amplitude = match mode {
                PEAK => s.peak,
                m if is_rms(m) => s.power.max(0.0).sqrt() * if self.aes || m != RMS { SQRT_2 } else { 1.0 },
                VU => s.vu * SQRT_2,
                _ => s.ppm,
            };
            *level = db(amplitude);
        }
    }

    /// The VU movement of both channels side by side: each is a chain of dependent steps (four per
    /// sample at 48 kHz), so two at once take the time of one. The arithmetic per channel is unchanged.
    fn push_vu(&mut self, io: &[&mut [f32]], frames: usize) {
        let data = [0, 1].map(|ch| io.get(ch).map(|d| &d[..frames]));
        let mut vu = self.channels.each_ref().map(|c| c.vu);
        let mut velocity = self.channels.each_ref().map(|c| c.vu_velocity);
        for i in 0..frames {
            let a = data.map(|d| {
                let x = d.map_or(0.0, |d| d[i] as f64);
                if x.is_finite() { x.abs() } else { 0.0 }
            });
            let m = &self.vu_map;
            let next = [0, 1].map(|ch| m[0][0] * vu[ch] + m[0][1] * velocity[ch] + m[0][2] * a[ch]);
            // Well above the floor the sample's substeps are one linear step (four per sample at 48 kHz
            // were the meter's main cost). Near the floor they run one by one, as the floor acts on each.
            if vu[0].min(vu[1]).min(next[0]).min(next[1]) > VU_LINEAR_ABOVE {
                velocity = [0, 1].map(|ch| m[1][0] * vu[ch] + m[1][1] * velocity[ch] + m[1][2] * a[ch]);
                vu = next;
            } else {
                // Substeps keep the integration at 192 kHz or more, where the overswing is verified.
                for _ in 0..self.vu_substeps {
                    for ch in 0..2 {
                        let accel = VU_WN * VU_WN * (a[ch] * SINE_TO_RMS - vu[ch]) - 2.0 * VU_ZETA * VU_WN * velocity[ch];
                        velocity[ch] += accel * self.vu_step;
                        vu[ch] = (vu[ch] + velocity[ch] * self.vu_step).max(1e-9);
                    }
                }
            }
        }
        for ch in 0..2 {
            self.channels[ch].vu = vu[ch];
            self.channels[ch].vu_velocity = velocity[ch];
        }
    }

    /// The level of channel 0 or 1 after the last block, dB (-99 for silence).
    pub fn level_db(&self, ch: usize) -> f32 {
        self.level[ch.min(1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(mode: usize, weight: usize, hz: f64, amp: f32) -> f32 {
        let mut m = Meter::default();
        m.configure(mode, weight, false);
        let mut buf = vec![0.0f32; 480];
        for b in 0..300 {
            for (i, x) in buf.iter_mut().enumerate() {
                *x = amp * (2.0 * PI * hz * (b * 480 + i) as f64 / 48000.0).sin() as f32;
            }
            m.push(&[&mut buf[..]], 480);
        }
        m.level_db(0)
    }

    #[test]
    fn a_sine_reads_its_calibrated_level() {
        let half = 0.5f32; // -6.02 dBFS peak
        assert!((steady(PEAK, Z, 1000.0, half) + 6.02).abs() < 0.1);
        assert!((steady(RMS, Z, 1000.0, half) + 9.03).abs() < 0.1, "RMS without AES-17");
        assert!((steady(K12, Z, 1000.0, half) + 6.02).abs() < 0.1, "K-meters read sine RMS + 3 dB");
        assert!((steady(VU, Z, 1000.0, half) + 6.02).abs() < 0.2, "VU calibrated to the sine peak");
        assert!((steady(RMS, A, 1000.0, half) + 9.03).abs() < 0.1, "A weighting is 0 dB at 1 kHz");
        assert!(steady(RMS, A, 100.0, half) < -27.0, "A weighting is about -19 dB at 100 Hz");
    }

    /// The one-step VU movement reads as the substep loop does: a burst, its release to the floor
    /// and a mono block, at three rates.
    #[test]
    fn the_one_step_vu_reads_as_the_substeps() {
        for rate in [44100.0, 48000.0, 192000.0] {
            let (mut fast, mut slow) = (Meter::default(), Meter::default());
            fast.prepare(rate);
            slow.prepare(rate);
            slow.vu_map[0] = [-1e300, 0.0, 0.0]; // predicts a position below the floor: always the substeps
            let mut worst = 0.0f32;
            for b in 0..(rate as usize * 12 / 480) {
                let t = b as f64 * 480.0 / rate;
                let amp = if t < 2.0 { 0.5 } else if t < 9.0 { 0.0 } else { 1e-4 };
                let mut l: Vec<f32> = (0..480).map(|i| (amp * (0.13 * (b * 480 + i) as f64).sin()) as f32).collect();
                let mut r: Vec<f32> = l.iter().map(|x| -0.3 * x).collect();
                fast.push(&[&mut l[..], &mut r[..]], 480);
                slow.push(&[&mut l[..], &mut r[..]], 480);
                for ch in 0..2 {
                    worst = worst.max((fast.level_db(ch) - slow.level_db(ch)).abs());
                }
            }
            assert!(worst < 1e-4, "{rate}: {worst} dB");
            assert!(fast.level_db(0) > -90.0 && fast.level_db(0) < -70.0);
        }
    }
}
