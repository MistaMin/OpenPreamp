//! VU ballistics of the plugin's meter (IEC 60268-17): calibration, rise to 99 %, overshoot, fall.
use openpreamp::dsp::meter::{self, Meter};
use std::f64::consts::TAU;

fn main() {
    println!("rate hz | steady dB (in -6.02) | rise to 99 % ms | overshoot % | fall to 1 % ms (of the steady reading)");
    for rate in [44100.0f64, 48000.0, 96000.0, 192000.0] {
        for hz in [100.0, 1000.0, 10000.0] {
            let mut m = Meter::default();
            m.prepare(rate);
            m.configure(meter::VU, 0, false);
            let block = 16usize;
            let amp = 0.5f64;
            let lin = |db: f32| 10f64.powf(db as f64 / 20.0);
            let (mut steady, mut peak, mut rise, mut fall) = (0.0f64, 0.0f64, f64::NAN, f64::NAN);
            let on = (rate * 3.0) as usize;
            let total = (rate * 6.0) as usize;
            let mut trace = Vec::new();
            let mut i = 0;
            while i < total {
                let mut l: Vec<f32> = (0..block).map(|k| if i + k < on { (amp * (TAU * hz * (i + k) as f64 / rate).sin()) as f32 } else { 0.0 }).collect();
                m.push(&[&mut l[..]], block);
                i += block;
                trace.push((i as f64 / rate, lin(m.level_db(0))));
            }
            for &(t, v) in &trace {
                if t <= 3.0 {
                    peak = peak.max(v);
                    if (2.5..3.0).contains(&t) {
                        steady = v;
                    }
                }
            }
            for &(t, v) in &trace {
                if rise.is_nan() && v >= 0.99 * steady {
                    rise = t * 1000.0;
                }
                if t > 3.0 && fall.is_nan() && v <= 0.01 * steady {
                    fall = (t - 3.0) * 1000.0;
                }
            }
            println!("{rate:>6} {hz:>6} | {:>7.3} | {rise:>6.1} | {:>5.2} | {fall:>6.1}", 20.0 * steady.log10(), 100.0 * (peak / steady - 1.0));
        }
    }
}
