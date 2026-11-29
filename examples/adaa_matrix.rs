//! PF-4: aliasing, top-end response and CPU of the Standard and Circuit models at 1x, 2x and 4x, with
//! ADAA off and on, through the plugin's own oversampled core (multirate -> model -> multirate).
//!
//! `cargo run --release --example adaa_matrix` (about 15 minutes), or `-- circuit` for the Circuit rows
//! only (about a minute). Tones are coherent (a whole number of cycles in the
//! analysis window), so every harmonic and every folded component sits on its own bin: alias energy is
//! the output energy minus the harmonics (folded ones from the downsampler's transition band included)
//! and the band below 20 Hz (Goertzel bins, Parseval), relative
//! to the fundamental. CPU is the fastest of the five runs of each case.

use openpreamp::dsp::multirate::Multirate;
use openpreamp::dsp::preamp::{Preamp, PreampType};
use openpreamp::dsp::reduced::{Bank, Kernel};
use std::f64::consts::PI;
use std::time::Instant;

const RATE: f64 = 48000.0;
const N: usize = 1 << 16;
/// Long enough for the sub-hertz coupling and DC poles to settle (Brit's coupling pole is 0.1 Hz).
const SETTLE: usize = 8 * 48000;
const BLOCK: usize = 512;
const MODELS: [(&str, PreampType); 4] = [("Brit", PreampType::Brit), ("N-Type", PreampType::NType), ("FSF", PreampType::Fsf), ("A-Type", PreampType::AType)];

struct Chain {
    multirate: Multirate,
    preamp: Preamp,
    bank: Bank,
    kernel: Kernel,
    circuit: bool,
}

impl Chain {
    fn new(model: usize, circuit: bool, factor: usize, adaa: bool) -> Self {
        let mut multirate = Multirate::new(RATE, BLOCK);
        multirate.set(factor);
        let mut preamp = Preamp::default();
        preamp.prepare(RATE);
        preamp.set_sample_rate(RATE * factor as f64);
        preamp.set_type(MODELS[model].1);
        preamp.set_adaa_enabled(adaa);
        let mut kernel = Kernel::default();
        kernel.configure(model, factor, adaa);
        Self { multirate, preamp, bank: Bank::new(RATE), kernel, circuit }
    }

    /// `SETTLE + N` samples of `x(n)`; the last `N` outputs and the seconds the processing took.
    fn render(&mut self, x: impl Fn(usize) -> f64) -> (Vec<f64>, f64) {
        let (mut out, mut seconds) = (Vec::with_capacity(N), 0.0);
        let mut buf = vec![0.0f32; BLOCK];
        for start in (0..SETTLE + N).step_by(BLOCK) {
            for (i, s) in buf.iter_mut().enumerate() {
                *s = x(start + i) as f32;
            }
            let (preamp, kernel, bank, circuit) = (&mut self.preamp, &mut self.kernel, &self.bank, self.circuit);
            let t = Instant::now();
            self.multirate.process(&mut [&mut buf[..]], BLOCK, |up| {
                for data in up.iter_mut() {
                    if circuit {
                        data.iter_mut().for_each(|s| *s = kernel.process(bank, *s as f64) as f32);
                    } else {
                        preamp.process(data, 0);
                    }
                }
            });
            seconds += t.elapsed().as_secs_f64();
            if start >= SETTLE {
                out.extend(buf.iter().map(|&s| s as f64));
            }
        }
        (out, seconds)
    }
}

/// Amplitude at bin `k` of `y` (length N).
fn amplitude(y: &[f64], k: usize) -> f64 {
    let w = 2.0 * PI * k as f64 / N as f64;
    let (c, mut s1, mut s2) = (2.0 * w.cos(), 0.0, 0.0);
    for &v in y {
        let s0 = v + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let re = s1 - s2 * w.cos();
    let im = s2 * w.sin();
    2.0 * re.hypot(im) / N as f64
}

/// An odd bin near `hz`, so no folded harmonic lands on a harmonic bin.
fn bin(hz: f64) -> usize {
    ((hz * N as f64 / RATE).round() as usize) | 1
}

fn tone(m: usize, amp: f64) -> impl Fn(usize) -> f64 {
    move |n| amp * (2.0 * PI * m as f64 * n as f64 / N as f64).sin()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-20).log10()
}

/// Folded energy relative to the fundamental, dB.
fn alias_db(y: &[f64], m: usize) -> f64 {
    let total: f64 = y.iter().map(|v| v * v).sum::<f64>() / N as f64;
    // DC once, the other bins below 20 Hz twice (both sides of the spectrum).
    let low: f64 = amplitude(y, 0).powi(2) / 4.0 + (1..bin(20.0)).map(|k| amplitude(y, k).powi(2) / 2.0).sum::<f64>();
    let mut harmonic = 0.0;
    // Harmonics up to the downsampler's stopband (0.55 of the rate): those in its transition band
    // fold to just below Nyquist whatever the model does, so they count as harmonics, not aliasing.
    let mut k = m;
    while k < N * 55 / 100 {
        harmonic += amplitude(y, if k < N / 2 { k } else { N - k }).powi(2) / 2.0;
        k += m;
    }
    let fundamental = amplitude(y, m).powi(2) / 2.0;
    10.0 * ((total - low - harmonic).max(1e-30) / fundamental).log10()
}

fn main() {
    // +6 dBFS into the model: -6 dBFS with the +12 dB input trim, deep in saturation.
    const HOT: f64 = 2.0;
    const QUIET: f64 = 0.01;
    println!("model   engine    rate adaa  alias 3k  alias 7k alias 12k | H2 1k  H3 1k | 15 kHz  20 kHz (quiet, re 1 kHz) | cpu % (mono)");
    let circuit_only = std::env::args().nth(1).as_deref() == Some("circuit");
    for circuit in [false, true].into_iter().filter(|&c| c || !circuit_only) {
        for (model, (name, _)) in MODELS.iter().enumerate() {
            for factor in [1usize, 2, 4] {
                for adaa in [false, true] {
                    let fastest = std::cell::Cell::new(f64::MAX);
                    let run = |m: usize, amp: f64| {
                        let (y, secs) = Chain::new(model, circuit, factor, adaa).render(tone(m, amp));
                        fastest.set(fastest.get().min(secs));
                        y
                    };
                    let alias: Vec<f64> = [3000.0, 7000.0, 12000.0].iter().map(|&f| alias_db(&run(bin(f), HOT), bin(f))).collect();
                    let y1k = run(bin(1000.0), HOT);
                    let m1 = bin(1000.0);
                    let (h1, h2, h3) = (amplitude(&y1k, m1), amplitude(&y1k, 2 * m1), amplitude(&y1k, 3 * m1));
                    let quiet = |f: f64| amplitude(&run(bin(f), QUIET), bin(f));
                    let q1 = quiet(1000.0);
                    println!(
                        "{:<7} {:<8} {}x  {:<4} {:>9.1} {:>9.1} {:>9.1} | {:>6.1} {:>6.1} | {:>6.2}  {:>6.2}                    | {:>6.2}",
                        name,
                        if circuit { "Circuit" } else { "Standard" },
                        factor,
                        if adaa { "on" } else { "off" },
                        alias[0],
                        alias[1],
                        alias[2],
                        db(h2 / h1),
                        db(h3 / h1),
                        db(quiet(15000.0) / q1),
                        db(quiet(20000.0) / q1),
                        fastest.get() / ((SETTLE + N) as f64 / RATE) * 100.0,
                    );
                }
            }
        }
    }
}
