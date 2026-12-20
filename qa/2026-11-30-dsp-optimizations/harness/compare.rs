//! Times every engine setting on the same noise and hashes the output, so a change can be shown
//! to be bit-identical. `dspaudit [filter] [seconds]`
use openplugin::prelude::*;
use std::time::Instant;



fn main() {
    let env = |k: &str, d: f32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    #[allow(non_snake_case)]
    let (RATE, BLOCK, CH) = (env("RATE", 48000.0), env("BLOCK", 256.0) as usize, env("CH", 2.0) as usize);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let filter = args.first().cloned().unwrap_or_default();
    let seconds: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4.0);
    let types = [("Brit", 0.0), ("N-Type", 1.0), ("FSF", 2.0), ("A-Type", 4.0)];
    // name, circuit, engine
    let engines = [("Standard", 0.0, 0.0), ("Circuit", 1.0, 1.0), ("HQ", 1.0, 0.0)];
    let meter: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let _ = openpreamp::OpenPreamp::default().prepare(RATE, BLOCK, 2); // one-time tables out of the timing
    println!("{:<26} {:>9} {:>9} {:>8}  hash", "case", "median ns", "p5 ns", "% core");
    for (tn, t) in types {
        for (en, circuit, engine) in engines {
            for os in [1.0f32, 2.0, 3.0] {
                let name = format!("{tn} {en} {}x", 1 << (os as usize - 1));
                if !name.contains(&filter) {
                    continue;
                }
                let mut p = openpreamp::OpenPreamp::default();
                for (id, v) in [("preampType", t), ("preampCircuit", circuit), ("circuitEngine", engine), ("preampOversampling", os), ("preampGain", std::env::var("GAIN").ok().and_then(|v| v.parse().ok()).unwrap_or(6.0)), ("meterType", meter)] {
                    assert!(p.set_param(id, v));
                }
                p.prepare(RATE, BLOCK, CH);
                let blocks = (seconds * RATE as f64 / BLOCK as f64) as usize;
                let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
                let mut seed = 0x9E3779B97F4A7C15u64;
                let mut hash = 0xcbf29ce484222325u64;
                let mut keep: Vec<f32> = Vec::new();
                let out_dir = std::env::var("OUT").ok();
                let mut times = Vec::with_capacity(blocks);
                for b in 0..blocks {
                    for i in 0..BLOCK {
                        // noise at about -12 dBFS peak under a slow swell that reaches full scale, plus a 60 Hz tone
                        let mut n = || {
                            seed ^= seed << 13;
                            seed ^= seed >> 7;
                            seed ^= seed << 17;
                            (seed >> 40) as f32 / (1u64 << 23) as f32 - 1.0
                        };
                        let k = (b * BLOCK + i) as f32 / RATE;
                        let swell = 0.25 + 0.75 * (0.5 - 0.5 * (std::f32::consts::TAU * 0.5 * k).cos());
                        let tone = 0.5 * (std::f32::consts::TAU * 60.0 * k).sin();
                        l[i] = swell * (0.5 * n() + tone);
                        r[i] = swell * (0.5 * n() - tone);
                    }
                    let t0 = Instant::now();
                    if CH == 2 { p.process(&mut [&mut l[..], &mut r[..]], BLOCK) } else { p.process(&mut [&mut l[..]], BLOCK) };
                    let dt = t0.elapsed().as_secs_f64();
                    times.push(dt);
                    if out_dir.is_some() { keep.extend_from_slice(&l); if CH == 2 { keep.extend_from_slice(&r); } }
                    let m = p.meters();
                    for x in l.iter().chain(r.iter()).chain(&m.input_db).chain(&m.output_db) {
                        hash = (hash ^ x.to_bits() as u64).wrapping_mul(0x100000001b3);
                    }
                }
                if let Some(d) = &out_dir { let bytes: Vec<u8> = keep.iter().flat_map(|x| x.to_le_bytes()).collect(); std::fs::write(format!("{d}/{}.f32", name.replace(' ', "_")), bytes).unwrap(); }
                times.sort_by(|a, b| a.total_cmp(b));
                let ns = times[times.len() / 2] / BLOCK as f64 * 1e9;
                let lo = times[times.len() / 20] / BLOCK as f64 * 1e9;
                println!("{name:<26} {ns:>9.1} {lo:>9.1} {:>8.2}  {hash:016x}", ns * 1e-9 * RATE as f64 * 100.0);
            }
        }
    }
}
