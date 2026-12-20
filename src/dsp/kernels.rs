//! Generated frozen solver kernels; see tools/gen_solver_kernels.py.

pub type SolvePair = fn(&mut [f64], &mut [f64], &mut [f64], &[f64], &mut [f64], &mut [f64], &mut [f64], &mut [f64], &[f64], &mut [f64]) -> bool;
pub type SolveSingle = fn(&mut [f64], &mut [f64], &mut [f64], &[f64], &mut [f64]) -> bool;
pub type ChordPair = fn(&[f64], &mut [f64], &mut [f64], &[f64], &[f64], &[f64], &mut [f64], &mut [f64], &[f64], &[f64]) -> bool;
pub type ChordSingle = fn(&[f64], &mut [f64], &mut [f64], &[f64], &[f64]) -> bool;
pub struct Kernel {
    pub n: usize, pub nconst: usize, pub cols: &'static [[u32; 8]],
    pub nz: &'static [u32], pub els: &'static [[u32; 2]],
    pub solve_pair: SolvePair, pub solve_single: SolveSingle,
    pub solve_chord_pair: ChordPair, pub solve_chord_single: ChordSingle,
}
macro_rules! kernel {
    ($m:ident) => { Kernel { n: $m::N, nconst: $m::NCONST, cols: $m::COLS, nz: $m::NZ, els: $m::ELS, solve_pair: $m::solve_pair, solve_single: $m::solve_single, solve_chord_pair: $m::solve_chord_pair, solve_chord_single: $m::solve_chord_single } };
}
mod plan_0;
mod plan_1;
mod plan_2;
mod plan_3;
mod plan_4;
mod plan_5;
mod plan_6;
mod plan_7;
mod plan_8;
mod plan_9;
mod plan_10;
mod plan_11;
mod plan_12;
mod plan_13;
pub static ALL: [Kernel; 14] = [kernel!(plan_0), kernel!(plan_1), kernel!(plan_2), kernel!(plan_3), kernel!(plan_4), kernel!(plan_5), kernel!(plan_6), kernel!(plan_7), kernel!(plan_8), kernel!(plan_9), kernel!(plan_10), kernel!(plan_11), kernel!(plan_12), kernel!(plan_13)];
