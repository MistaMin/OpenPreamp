//! OpenPreamp's signal path, framework-free. The solver, circuits, ADAA, reduced engine and
//! multirate stages come from HybridEQ's port of the same C++ (OpenPreamp was extracted from it);
//! `preamp` is adapted to OpenPreamp's use of them, and `cuts` and `meter` are OpenPreamp's own.

pub mod adaa;
pub mod biquad;
pub mod circuits;
mod kernels;
pub mod cuts;
pub mod meter;
pub mod multirate;
pub mod preamp;
pub mod reduced;
pub mod solver;
