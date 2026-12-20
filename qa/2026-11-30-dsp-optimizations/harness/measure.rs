//! Sound measurements of every engine setting, one line per case, for comparing two builds:
//! level, response at five frequencies, harmonics and distortion of 1 kHz at three levels, and
//! aliasing of two high tones. Tones are coherent with the window, so every harmonic sits on a bin.
//! `measure [filter]`
use openplugin::prelude::*;
use std::f64::consts::TAU;

const RATE: f64 = 48000.0;
const N: usize = 1 << 16;
const SETTLE: usize = 96000;
const BLOCK: usize = 256;

fn goertzel(x: &[f64], bin: usize) -> f64 {
    let w = TAU * bin as f64 / x.len() as f64;
    let (s, c) = w.sin_cos();
    let (mut re, mut im) = (0.0, 0.0);
    // direct sums in blocks keep rounding small for 65536 points
    let (mut cr, mut ci) = (1.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        if i % 4096 == 0 {
            let a = w * i as f64;
            cr = a.cos();
            ci = a.sin();
        }
        re += v * cr;
        im -= v * ci;
        (cr, ci) = (cr * c - ci * s, ci * c + cr * s);
    }
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-15).log10()
}

/// Left-channel output over the window for a sine of `bin` at `amp` (right gets the same).
fn render(sets: &[(&str, f32)], bin: usize, amp: f64) -> Vec<f64> {
    let mut p = openpreamp::OpenPreamp::default();
    for (id, v) in sets {
        assert!(p.set_param(id, *v));
    }
    p.prepare(RATE as f32, BLOCK, 2);
    let lat = p.latency();
    let total = SETTLE + N + lat;
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut out = Vec::with_capacity(N);
    let mut i = 0;
    while i < total {
        for k in 0..BLOCK {
            let v = (amp * (TAU * bin as f64 * (i + k) as f64 / N as f64).sin()) as f32;
            l[k] = v;
            r[k] = v;
        }
        p.process(&mut [&mut l[..], &mut r[..]], BLOCK);
        for k in 0..BLOCK {
            let t = i + k;
            if t >= SETTLE + lat && out.len() < N {
                out.push(l[k] as f64);
            }
        }
        i += BLOCK;
    }
    out
}

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let types = [("Brit", 0.0), ("N-Type", 1.0), ("FSF", 2.0), ("A-Type", 4.0)];
    let engines = [("Standard", 0.0, 0.0), ("Circuit", 1.0, 1.0), ("HQ", 1.0, 0.0)];
    let k1 = 1365; // 999.8 Hz
    println!("case level_db r30 r100 r10k r18k thd18 h2_18 h3_18 thd6 h2_6 h3_6 thd0 h2_0 h3_0 alias7k alias12k");
    for (tn, t) in types {
        for (en, circuit, engine) in engines {
            for os in [1.0f32, 2.0, 3.0] {
                let name = format!("{tn}_{en}_{}x", 1 << (os as usize - 1));
                if !name.contains(&filter) {
                    continue;
                }
                let sets = [("preampType", t), ("preampCircuit", circuit), ("circuitEngine", engine), ("preampOversampling", os)];
                let mut line = name.clone();
                let amp = |d: f64| 10f64.powf(d / 20.0);
                // level and response
                let y = render(&sets, k1, amp(-18.0));
                let lvl = goertzel(&y, k1);
                line += &format!(" {:.4}", db(lvl));
                for bin in [41usize, 137, 13653, 24576] {
                    let y = render(&sets, bin, amp(-30.0));
                    line += &format!(" {:.4}", db(goertzel(&y, bin) / amp(-30.0)));
                }
                // harmonics of 1 kHz
                for level in [-18.0, -6.0, 0.0] {
                    let y = render(&sets, k1, amp(level));
                    let f = goertzel(&y, k1);
                    let h: Vec<f64> = (2..=17).map(|n| goertzel(&y, n * k1)).collect();
                    let thd = h.iter().map(|v| v * v).sum::<f64>().sqrt();
                    line += &format!(" {:.2} {:.2} {:.2}", db(thd / f), db(h[0] / f), db(h[1] / f));
                }
                // aliasing: everything that is neither the tone, its harmonics below Nyquist, nor below 20 Hz
                for bin in [9557usize, 16001] {
                    let y = render(&sets, bin, amp(0.0));
                    let total: f64 = y.iter().map(|v| v * v).sum::<f64>() / N as f64;
                    let mut known = 0.0;
                    let mut n = 1;
                    while n * bin < N / 2 {
                        let a = goertzel(&y, n * bin);
                        known += a * a / 2.0;
                        n += 1;
                    }
                    let dc = y.iter().sum::<f64>() / N as f64;
                    known += dc * dc;
                    for b in 1..28 {
                        let a = goertzel(&y, b);
                        known += a * a / 2.0;
                    }
                    let f = goertzel(&y, bin);
                    line += &format!(" {:.2}", 10.0 * ((total - known).max(1e-30) / (f * f / 2.0)).log10());
                }
                println!("{line}");
            }
        }
    }
}
