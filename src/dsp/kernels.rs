//! Generated straight-line solves for the four HQ netlists (`tools/gen_solver_kernels.py`). Each is
//! the solver's paired frozen solve written out for one elimination plan, bit for bit the same
//! arithmetic, without the loops and index loads. A plan that differs (another rate's pivot order, a
//! re-freeze under overload) runs the general solve.

mod a_type;
mod brit;
mod fsf;
mod n_type;

pub type SolvePair = fn(&mut [f64], &mut [f64], &mut [f64], &[f64], &mut [f64], &mut [f64], &mut [f64], &mut [f64], &[f64], &mut [f64]) -> bool;

/// A kernel and the plan it was generated from.
pub struct Kernel {
    pub n: usize,
    pub nconst: usize,
    pub cols: &'static [[u32; 8]],
    pub nz: &'static [u32],
    pub els: &'static [[u32; 2]],
    pub solve_pair: SolvePair,
}

macro_rules! kernel {
    ($m:ident) => {
        Kernel { n: $m::N, nconst: $m::NCONST, cols: $m::COLS, nz: $m::NZ, els: $m::ELS, solve_pair: $m::solve_pair }
    };
}

pub static ALL: [Kernel; 4] = [kernel!(n_type), kernel!(brit), kernel!(fsf), kernel!(a_type)];
