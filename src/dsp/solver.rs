//! Small real-time nonlinear circuit solver: nodal analysis, trapezoidal integration, Newton iteration
//! per sample, double precision.
//!
//! Elements: resistor, capacitor, inductor (linear or flux-saturating), ideal transformer, BJT
//! (Ebers-Moll with Early effect), diode, behavioural op-amp parts, and fixed-voltage nodes. Node 0 is
//! ground. Everything is allocated in `prepare`; `step`, `set_r`, `set_fixed` and `restore_dc` do not
//! allocate.
// Kept as 1.3.0's C++: its literal constants, index loops over parallel arrays, and negated
// comparisons that also catch NaN.
#![allow(clippy::approx_constant, clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

use super::kernels;

#[derive(Debug, Clone, Copy)]
pub struct NpnModel {
    pub is: f64,
    pub bf: f64,
    pub br: f64,
    pub va: f64,
    pub cje: f64,
    pub cjc: f64,
    /// Forward transit time: diffusion charge tf * If.
    pub tf: f64,
    /// PNP device (all junction polarities and currents mirrored).
    pub pnp: bool,
}

impl NpnModel {
    pub const fn npn(is: f64, bf: f64, br: f64, va: f64, cje: f64, cjc: f64, tf: f64) -> Self {
        Self { is, bf, br, va, cje, cjc, tf, pnp: false }
    }
}

#[derive(Clone, Copy)]
struct Res {
    a: usize,
    b: usize,
    g: f64,
    var: bool,
}
#[derive(Clone, Copy)]
struct Cap {
    a: usize,
    b: usize,
    c: f64,
    v_prev: f64,
    i_prev: f64,
    geq: f64,
}
#[derive(Clone, Copy)]
struct Ind {
    a: usize,
    b: usize,
    l0: f64,
    l_sat: f64,
    isat: f64,
    ex: usize,
    phi_prev: f64,
    v_prev: f64,
}
#[derive(Clone, Copy)]
struct Idl {
    pa: usize,
    pb: usize,
    sa: usize,
    sb: usize,
    n: f64,
    ex: usize,
}
#[derive(Clone, Copy)]
struct Dio {
    a: usize,
    c: usize,
    is: f64,
    n: f64,
}
#[derive(Clone, Copy)]
struct Gm {
    p: usize,
    n: usize,
    node: usize,
    gm: f64,
    imax: f64,
}
#[derive(Clone, Copy)]
struct Leak {
    node: usize,
    vcl: f64,
    k: f64,
}
#[derive(Clone, Copy)]
struct Buf {
    p: usize,
    n: usize,
    out: usize,
    gain: f64,
    vmax: f64,
    g: f64,
}
#[derive(Clone, Copy)]
struct Bjt {
    c: usize,
    b: usize,
    e: usize,
    m: NpnModel,
    q_prev: f64,
    iq_prev: f64,
}
#[derive(Clone, Copy)]
struct LinEntry {
    var: usize,
    val: f64,
}
#[derive(Clone, Copy)]
struct FixEntry {
    row: usize,
    var: usize,
    val: f64,
}

/// One column of the frozen elimination: where its pivot is, and its runs in `p_nz` (the columns
/// right of the pivot) and `p_els` (the rows eliminated under it).
#[derive(Clone, Copy, Default)]
struct PCol {
    piv: u32,
    prow: u32,
    prow_off: u32,
    c: u32,
    nz0: u32,
    nz1: u32,
    el0: u32,
    el1: u32,
}

/// One eliminated row: its offset in the matrix and its index.
#[derive(Clone, Copy, Default)]
struct PEl {
    row_off: u32,
    rrow: u32,
}

/// Solves jac * sol = -f along the frozen pivot order. A free function on slices (as fields of
/// `Solver` every store into `jac` made the compiler reload the lists), with:
/// - `jac`, `rhs` and `sol` a power of two long and indexed through a mask, so there is no bounds
///   check and no panic;
/// - the pivot row's magnitude scan done in the first eliminated row's pass; the pivot test then
///   comes after the column, which changes nothing: a failed solve is thrown away and redone;
/// - the unknown solved last kept in a register for the next row of the back substitution, which is
///   a chain of dependent steps (a store and reload cost more than the arithmetic).
#[allow(clippy::too_many_arguments)]
fn solve_frozen(jac: &mut [f64], rhs: &mut [f64], sol: &mut [f64], f: &[f64], cols: &[PCol], nzk: &[u32], els: &[PEl], kept: &mut [f64], nconst: usize) -> bool {
    if !jac.len().is_power_of_two() || !rhs.len().is_power_of_two() || !sol.len().is_power_of_two() {
        return false;
    }
    let (jm, rm) = (jac.len() - 1, rhs.len() - 1);
    for (r, f) in rhs.iter_mut().zip(f) {
        *r = -f;
    }
    // The leading `nconst` columns were eliminated once (`rebuild_constants`): the matrix already
    // holds their result and `kept` their multipliers, so only the right-hand side goes through them.
    let (head, tail) = cols.split_at(nconst.min(cols.len()));
    for col in head {
        let (Some(el), Some(kept)) = (els.get(col.el0 as usize..col.el1 as usize), kept.get(col.el0 as usize..col.el1 as usize)) else { return false };
        let bp = rhs[col.prow as usize & rm];
        for (e, m) in el.iter().zip(kept) {
            rhs[e.rrow as usize & rm] -= m * bp;
        }
    }
    for col in tail {
        let (Some(nz), Some(el), Some(kept)) = (nzk.get(col.nz0 as usize..col.nz1 as usize), els.get(col.el0 as usize..col.el1 as usize), kept.get_mut(col.el0 as usize..col.el1 as usize)) else { return false };
        let (pr, c) = (col.prow_off as usize, col.c as usize);
        let pivot = jac[col.piv as usize & jm];
        let mut mx = pivot.abs();
        let inv = 1.0 / pivot;
        let bp = rhs[col.prow as usize & rm];
        match (el.split_first(), kept.split_first_mut()) {
            (Some((first, rest)), Some((kept_first, kept_rest))) => {
                let row = first.row_off as usize;
                let m = jac[(row + c) & jm] * inv;
                *kept_first = m;
                for &k in nz {
                    let p = jac[(pr + k as usize) & jm];
                    mx = mx.max(p.abs());
                    jac[(row + k as usize) & jm] -= m * p;
                }
                rhs[first.rrow as usize & rm] -= m * bp;
                for (e, kept) in rest.iter().zip(kept_rest) {
                    let row = e.row_off as usize;
                    let m = jac[(row + c) & jm] * inv;
                    *kept = m;
                    for &k in nz {
                        jac[(row + k as usize) & jm] -= m * jac[(pr + k as usize) & jm];
                    }
                    rhs[e.rrow as usize & rm] -= m * bp;
                }
            }
            _ => {
                for &k in nz {
                    mx = mx.max(jac[(pr + k as usize) & jm].abs());
                }
            }
        }
        if !(pivot.abs() > 1e-9 * mx) || !(mx > 1e-290) {
            return false;
        }
    }
    back_substitute(jac, rhs, sol, cols, nzk)
}

/// The back substitution of [`solve_frozen`] on an eliminated matrix.
#[inline(always)]
fn back_substitute(jac: &[f64], rhs: &[f64], sol: &mut [f64], cols: &[PCol], nzk: &[u32]) -> bool {
    let (jm, rm, sm) = (jac.len() - 1, rhs.len() - 1, sol.len() - 1);
    let (mut last_i, mut last_v) = (usize::MAX, 0.0f64);
    for col in cols.iter().rev() {
        let Some(nz) = nzk.get(col.nz0 as usize..col.nz1 as usize) else { return false };
        let pr = col.prow_off as usize;
        let mut sum = rhs[col.prow as usize & rm];
        if let Some((&k0, rest)) = nz.split_first() {
            let s0 = if k0 as usize == last_i { last_v } else { sol[k0 as usize & sm] };
            sum -= jac[(pr + k0 as usize) & jm] * s0;
            for &k in rest {
                sum -= jac[(pr + k as usize) & jm] * sol[k as usize & sm];
            }
        }
        let v = sum / jac[col.piv as usize & jm];
        sol[col.c as usize & sm] = v;
        (last_i, last_v) = (col.c as usize, v);
    }
    true
}

/// A solve with the factors the last [`solve_frozen`] left: its kept multipliers on the new right-hand
/// side, then the back substitution. The matrix is not touched (a chord, or modified Newton, step).
#[allow(clippy::too_many_arguments)]
fn solve_kept(jac: &[f64], rhs: &mut [f64], sol: &mut [f64], f: &[f64], cols: &[PCol], nzk: &[u32], els: &[PEl], kept: &[f64]) -> bool {
    if !jac.len().is_power_of_two() || !rhs.len().is_power_of_two() || !sol.len().is_power_of_two() {
        return false;
    }
    let rm = rhs.len() - 1;
    for (r, f) in rhs.iter_mut().zip(f) {
        *r = -f;
    }
    for col in cols {
        let (Some(el), Some(kept)) = (els.get(col.el0 as usize..col.el1 as usize), kept.get(col.el0 as usize..col.el1 as usize)) else { return false };
        let bp = rhs[col.prow as usize & rm];
        for (e, m) in el.iter().zip(kept) {
            rhs[e.rrow as usize & rm] -= m * bp;
        }
    }
    back_substitute(jac, rhs, sol, cols, nzk)
}

#[allow(clippy::too_many_arguments)]
fn solve_kept_pair(ja: &[f64], ra: &mut [f64], sa: &mut [f64], fa: &[f64], ka: &[f64], jb: &[f64], rb: &mut [f64], sb: &mut [f64], fb: &[f64], kb: &[f64], cols: &[PCol], nzk: &[u32], els: &[PEl]) -> bool {
    if !ja.len().is_power_of_two() || !ra.len().is_power_of_two() || !sa.len().is_power_of_two() || ja.len() != jb.len() || ra.len() != rb.len() || sa.len() != sb.len() {
        return false;
    }
    let rm = ra.len() - 1;
    for (r, f) in ra.iter_mut().zip(fa) { *r = -f; }
    for (r, f) in rb.iter_mut().zip(fb) { *r = -f; }
    for col in cols {
        let run = col.el0 as usize..col.el1 as usize;
        let (Some(el), Some(ka), Some(kb)) = (els.get(run.clone()), ka.get(run.clone()), kb.get(run)) else { return false };
        let (a, b) = (ra[col.prow as usize & rm], rb[col.prow as usize & rm]);
        for ((e, ma), mb) in el.iter().zip(ka).zip(kb) {
            ra[e.rrow as usize & rm] -= ma * a;
            rb[e.rrow as usize & rm] -= mb * b;
        }
    }
    back_substitute(ja, ra, sa, cols, nzk) && back_substitute(jb, rb, sb, cols, nzk)
}

/// [`solve_frozen`] for two systems of one structure (the two channels of a stereo pair): every
/// operation is done for A, then for B. Each system gets exactly the arithmetic it gets alone; the
/// two chains of dependent steps overlap in the processor. False when either meets a bad pivot.
#[allow(clippy::too_many_arguments)]
fn solve_frozen_pair(ja: &mut [f64], ra: &mut [f64], sa: &mut [f64], fa: &[f64], ka: &mut [f64], jb: &mut [f64], rb: &mut [f64], sb: &mut [f64], fb: &[f64], kb: &mut [f64], cols: &[PCol], nzk: &[u32], els: &[PEl], nconst: usize) -> bool {
    if !ja.len().is_power_of_two() || !ra.len().is_power_of_two() || !sa.len().is_power_of_two() || ja.len() != jb.len() || ra.len() != rb.len() || sa.len() != sb.len() {
        return false;
    }
    let (jm, rm, sm) = (ja.len() - 1, ra.len() - 1, sa.len() - 1);
    for (r, f) in ra.iter_mut().zip(fa) {
        *r = -f;
    }
    for (r, f) in rb.iter_mut().zip(fb) {
        *r = -f;
    }
    let (head, tail) = cols.split_at(nconst.min(cols.len()));
    for col in head {
        let run = col.el0 as usize..col.el1 as usize;
        let (Some(el), Some(ka), Some(kb)) = (els.get(run.clone()), ka.get(run.clone()), kb.get(run)) else { return false };
        let (bpa, bpb) = (ra[col.prow as usize & rm], rb[col.prow as usize & rm]);
        for ((e, ma), mb) in el.iter().zip(ka).zip(kb) {
            ra[e.rrow as usize & rm] -= ma * bpa;
            rb[e.rrow as usize & rm] -= mb * bpb;
        }
    }
    for col in tail {
        let run = col.el0 as usize..col.el1 as usize;
        let (Some(nz), Some(el), Some(ka), Some(kb)) = (nzk.get(col.nz0 as usize..col.nz1 as usize), els.get(run.clone()), ka.get_mut(run.clone()), kb.get_mut(run)) else { return false };
        let (pr, c) = (col.prow_off as usize, col.c as usize);
        let (pa, pb) = (ja[col.piv as usize & jm], jb[col.piv as usize & jm]);
        let (mut mxa, mut mxb) = (pa.abs(), pb.abs());
        let (ia, ib) = (1.0 / pa, 1.0 / pb);
        let (bpa, bpb) = (ra[col.prow as usize & rm], rb[col.prow as usize & rm]);
        match (el.split_first(), ka.split_first_mut(), kb.split_first_mut()) {
            (Some((first, rest)), Some((ka_first, ka_rest)), Some((kb_first, kb_rest))) => {
                let row = first.row_off as usize;
                let ma = ja[(row + c) & jm] * ia;
                let mb = jb[(row + c) & jm] * ib;
                (*ka_first, *kb_first) = (ma, mb);
                for &k in nz {
                    let (s, t) = ((pr + k as usize) & jm, (row + k as usize) & jm);
                    let (qa, qb) = (ja[s], jb[s]);
                    mxa = mxa.max(qa.abs());
                    mxb = mxb.max(qb.abs());
                    ja[t] -= ma * qa;
                    jb[t] -= mb * qb;
                }
                ra[first.rrow as usize & rm] -= ma * bpa;
                rb[first.rrow as usize & rm] -= mb * bpb;
                for ((e, ka), kb) in rest.iter().zip(ka_rest).zip(kb_rest) {
                    let row = e.row_off as usize;
                    let ma = ja[(row + c) & jm] * ia;
                    let mb = jb[(row + c) & jm] * ib;
                    (*ka, *kb) = (ma, mb);
                    for &k in nz {
                        let (s, t) = ((pr + k as usize) & jm, (row + k as usize) & jm);
                        ja[t] -= ma * ja[s];
                        jb[t] -= mb * jb[s];
                    }
                    ra[e.rrow as usize & rm] -= ma * bpa;
                    rb[e.rrow as usize & rm] -= mb * bpb;
                }
            }
            _ => {
                for &k in nz {
                    let s = (pr + k as usize) & jm;
                    mxa = mxa.max(ja[s].abs());
                    mxb = mxb.max(jb[s].abs());
                }
            }
        }
        if !(pa.abs() > 1e-9 * mxa) || !(mxa > 1e-290) || !(pb.abs() > 1e-9 * mxb) || !(mxb > 1e-290) {
            return false;
        }
    }
    let (mut last_i, mut la, mut lb) = (usize::MAX, 0.0f64, 0.0f64);
    for col in cols.iter().rev() {
        let Some(nz) = nzk.get(col.nz0 as usize..col.nz1 as usize) else { return false };
        let pr = col.prow_off as usize;
        let (mut suma, mut sumb) = (ra[col.prow as usize & rm], rb[col.prow as usize & rm]);
        if let Some((&k0, rest)) = nz.split_first() {
            let (s0a, s0b) = if k0 as usize == last_i { (la, lb) } else { (sa[k0 as usize & sm], sb[k0 as usize & sm]) };
            let p = (pr + k0 as usize) & jm;
            suma -= ja[p] * s0a;
            sumb -= jb[p] * s0b;
            for &k in rest {
                let p = (pr + k as usize) & jm;
                suma -= ja[p] * sa[k as usize & sm];
                sumb -= jb[p] * sb[k as usize & sm];
            }
        }
        let (va, vb) = (suma / ja[col.piv as usize & jm], sumb / jb[col.piv as usize & jm]);
        sa[col.c as usize & sm] = va;
        sb[col.c as usize & sm] = vb;
        (last_i, la, lb) = (col.c as usize, va, vb);
    }
    true
}

/// Newton stops a sample's iteration when its last correction is below this many volts.
const STEP_TOL: f64 = 1e-5;
/// A full step with a largest correction below this many volts lets the next iteration of the
/// sample reuse its factors (0 turns chord steps off).
const CHORD_BELOW: f64 = 1e-3;
const VT: f64 = 0.02585;
const V_LIM: f64 = 0.95;

/// Pre-resolved variable resistor for the transient fast path (`const_in_base && !dc`).
#[derive(Clone, Copy)]
struct FastVarRes {
    res_idx: usize,
    a: usize,
    b: usize,
    ka: i32,
    kb: i32,
}

/// Pre-resolved saturating inductor for the transient fast path (`const_in_base && !dc`).
#[derive(Clone, Copy)]
struct FastSatInd {
    ind_idx: usize,
    a: usize,
    b: usize,
    ka: i32,
    kb: i32,
    ex: usize,
    j_ex: u32,
}

/// Pre-resolved diode for the transient fast path.
#[derive(Clone, Copy)]
struct FastDio {
    a: usize,
    c: usize,
    ka: i32,
    kc: i32,
    is: f64,
    n: f64,
    j_aa: u32,
    j_ac: u32,
    j_cc: u32,
    j_ca: u32,
}

/// Pre-resolved transconductor for the transient fast path.
#[derive(Clone, Copy)]
struct FastGm {
    p: usize,
    n: usize,
    kp: i32,
    kn: i32,
    knode: i32,
    gm: f64,
    imax: f64,
    j_np: u32,
    j_nn: u32,
}

/// Pre-resolved clamp leak for the transient fast path.
#[derive(Clone, Copy)]
struct FastLeak {
    kn: i32,
    vcl: f64,
    k: f64,
    j_nn: u32,
}

/// Pre-resolved buffer for the transient fast path.
#[derive(Clone, Copy)]
struct FastBuf {
    p: usize,
    n: usize,
    kp: i32,
    kn: i32,
    ko: i32,
    gain: f64,
    vmax: f64,
    g: f64,
    j_oo: u32,
    j_op: u32,
    j_on: u32,
}

/// Pre-resolved BJT topology and Jacobian offsets (parallel to `Solver::bjts`).
#[derive(Clone, Copy)]
struct FastBjt {
    b: usize,
    c: usize,
    e: usize,
    kb: i32,
    kc: i32,
    ke: i32,
    all_unknown: bool,
    pol: f64,
    neg_inv_va: f64,
    j_cb: u32,
    j_cc: u32,
    j_ce: u32,
    j_bb: u32,
    j_bc: u32,
    j_be: u32,
    j_eb: u32,
    j_ec: u32,
    j_ee: u32,
}

#[inline(always)]
fn jac_off(row: i32, col: i32, n: usize, col_pos: &[usize]) -> u32 {
    if row >= 0 && col >= 0 {
        (row as usize * n + col_pos[col as usize]) as u32
    } else {
        u32::MAX
    }
}

#[derive(Clone, Default)]
pub struct Solver {
    node_fixed: Vec<bool>,
    node_val: Vec<f64>,
    idx: Vec<i32>,
    res: Vec<Res>,
    caps: Vec<Cap>,
    inds: Vec<Ind>,
    idls: Vec<Idl>,
    bjts: Vec<Bjt>,
    dios: Vec<Dio>,
    gms: Vec<Gm>,
    leaks: Vec<Leak>,
    bufs: Vec<Buf>,
    lin_entries: Vec<LinEntry>,
    fix_entries: Vec<FixEntry>,
    inv_pos: Vec<usize>,
    x_save: Vec<f64>,
    node_prev: Vec<f64>,
    node_target: Vec<f64>,
    x: Vec<f64>,
    x_dc: Vec<f64>,
    f: Vec<f64>,
    dx: Vec<f64>,
    jac: Vec<f64>,
    rhs: Vec<f64>,
    sol: Vec<f64>,
    jac_lin: Vec<f64>,
    bconst: Vec<f64>,
    col_pos: Vec<usize>,
    rp: Vec<usize>,
    nz_idx: Vec<usize>,
    rp_s: Vec<usize>,
    s_nz_idx: Vec<usize>,
    s_elim_rows: Vec<usize>,
    s_nz_start: Vec<usize>,
    s_nz_end: Vec<usize>,
    s_elim_start: Vec<usize>,
    /// The frozen elimination as `solve_frozen` reads it (built from the lists above by `freeze`).
    p_cols: Vec<PCol>,
    p_nz: Vec<u32>,
    p_els: Vec<PEl>,
    /// The multipliers of the last frozen solve, and whether `jac` still holds its factors.
    kept: Vec<f64>,
    factored: bool,
    /// The largest voltage correction of the last full, unlimited Newton step (infinite otherwise).
    last_step: f64,
    /// The assembly in progress builds the residual only: stamps leave the matrix alone.
    residual_only: bool,
    /// Constant unknowns first (see `order_columns`): `jac_lin` plus the stamps that only change with
    /// a control (`jac_const`), that with the leading `nconst` columns eliminated (`base`), whether
    /// `jac` holds `base` outside the live positions, and whether the two need rebuilding.
    jac_const: Vec<f64>,
    base: Vec<f64>,
    base_loaded: bool,
    const_stale: bool,
    nconst: usize,
    const_row: Vec<bool>,
    const_var: Vec<bool>,
    /// Positions a state-dependent stamp writes (permuted columns).
    changing: Vec<bool>,
    /// The assembly in progress leaves the control-only stamps to `jac_const`.
    const_in_base: bool,
    use_prefix: bool,
    /// The generated straight-line solve written for the present frozen plan, if there is one.
    kernel: Option<&'static kernels::Kernel>,
    plan_id: u64,
    /// Positions of `jac` an iteration writes (a state-dependent stamp or the elimination of the
    /// columns after `nconst`), and how many of them.
    live: Vec<usize>,
    base_live: Vec<f64>,
    live_n: usize,
    /// End of each row's run in `lin_entries` (they are stored row by row).
    lin_row_end: Vec<usize>,
    pattern: Vec<bool>,
    /// Scratch copy of `pattern` for `build_symbolic` (sized once, so a rebuild does not allocate).
    pattern_scratch: Vec<bool>,
    cap_hist: Vec<(f64, f64)>,
    ind_hist: Vec<(f64, f64)>,
    static_ok: bool,
    fast_ok: bool,
    nz_start: Vec<usize>,
    nz_end: Vec<usize>,
    sr: f64,
    n: usize,
    node_unknowns: usize,
    h: f64,
    gmin: f64,
    dc: bool,
    consecutive_fails: u32,
    e_lim: f64,
    var_res_idx: Vec<usize>,
    sat_inds_idx: Vec<usize>,
    fast_var_res: Vec<FastVarRes>,
    fast_sat_inds: Vec<FastSatInd>,
    fast_dios: Vec<FastDio>,
    fast_gms: Vec<FastGm>,
    fast_leaks: Vec<FastLeak>,
    fast_bufs: Vec<FastBuf>,
    fast_bjts: Vec<FastBjt>,
}

/// Below -1 V, `exp(u / VT) < 2^-54` so `(e - 1.0)` rounds to exact `-1.0` in IEEE-754 f64.
const V_EXP_M1_EXACT: f64 = -1.0;

#[inline]
fn exp_lim(u: f64) -> (f64, f64) {
    exp_lim_cached(u, (V_LIM / VT).exp())
}

#[inline(always)]
fn exp_lim_cached(u: f64, e_lim: f64) -> (f64, f64) {
    if u < V_LIM {
        let e = (u / VT).exp();
        (e, e / VT)
    } else {
        (e_lim * (1.0 + (u - V_LIM) / VT), e_lim / VT)
    }
}

/// Value-only `exp_lim` for callers that only consume `(e - 1.0)`.
#[inline(always)]
fn exp_lim_for_m1(u: f64, e_lim: f64) -> f64 {
    if u < V_EXP_M1_EXACT {
        0.0
    } else if u < V_LIM {
        (u / VT).exp()
    } else {
        e_lim * (1.0 + (u - V_LIM) / VT)
    }
}

#[inline(always)]
fn node_v(k: i32, node: usize, x: &[f64], node_val: &[f64]) -> f64 {
    if k >= 0 { x[k as usize] } else { node_val[node] }
}

#[inline(always)]
fn stamp_bjts_residual(bjts: &[Bjt], fast: &[FastBjt], x: &[f64], node_val: &[f64], f: &mut [f64], e_lim: f64, k_diff: f64) {
    for (q, fb) in bjts.iter().zip(fast) {
        let (vb, vc, ve) = if fb.all_unknown {
            (x[fb.kb as usize], x[fb.kc as usize], x[fb.ke as usize])
        } else {
            (node_v(fb.kb, fb.b, x, node_val), node_v(fb.kc, fb.c, x, node_val), node_v(fb.ke, fb.e, x, node_val))
        };
        let vbe = fb.pol * (vb - ve);
        let vbc = fb.pol * (vb - vc);
        let ef = exp_lim_for_m1(vbe, e_lim);
        let er = exp_lim_for_m1(vbc, e_lim);
        let i_f = q.m.is * (ef - 1.0);
        let i_r = q.m.is * (er - 1.0);
        let mut e = 1.0 - vbc / q.m.va;
        if e < 0.2 {
            e = 0.2;
        }
        let ict = (i_f - i_r) * e;
        let ic = ict - i_r / q.m.br;
        let ib = i_f / q.m.bf + i_r / q.m.br;
        if fb.all_unknown {
            f[fb.kc as usize] += fb.pol * ic;
            f[fb.kb as usize] += fb.pol * ib;
            f[fb.ke as usize] += -fb.pol * (ic + ib);
            if q.m.tf > 0.0 {
                let iq = k_diff * (q.m.tf * i_f - q.q_prev) - q.iq_prev;
                f[fb.kb as usize] += fb.pol * iq;
                f[fb.ke as usize] += -fb.pol * iq;
            }
        } else {
            if fb.kc >= 0 {
                f[fb.kc as usize] += fb.pol * ic;
            }
            if fb.kb >= 0 {
                f[fb.kb as usize] += fb.pol * ib;
            }
            if fb.ke >= 0 {
                f[fb.ke as usize] += -fb.pol * (ic + ib);
            }
            if q.m.tf > 0.0 {
                let iq = k_diff * (q.m.tf * i_f - q.q_prev) - q.iq_prev;
                if fb.kb >= 0 {
                    f[fb.kb as usize] += fb.pol * iq;
                }
                if fb.ke >= 0 {
                    f[fb.ke as usize] += -fb.pol * iq;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn stamp_bjts_full(bjts: &[Bjt], fast: &[FastBjt], x: &[f64], node_val: &[f64], f: &mut [f64], jac: &mut [f64], e_lim: f64, k_diff: f64) {
    if !jac.len().is_power_of_two() {
        return;
    }
    let jm = jac.len() - 1;
    for (q, fb) in bjts.iter().zip(fast) {
        let (vb, vc, ve) = if fb.all_unknown {
            (x[fb.kb as usize], x[fb.kc as usize], x[fb.ke as usize])
        } else {
            (node_v(fb.kb, fb.b, x, node_val), node_v(fb.kc, fb.c, x, node_val), node_v(fb.ke, fb.e, x, node_val))
        };
        let vbe = fb.pol * (vb - ve);
        let vbc = fb.pol * (vb - vc);
        let (ef, def) = exp_lim_cached(vbe, e_lim);
        let (er, der) = exp_lim_cached(vbc, e_lim);
        let i_f = q.m.is * (ef - 1.0);
        let i_r = q.m.is * (er - 1.0);
        let gf = q.m.is * def;
        let gr = q.m.is * der;
        let mut e = 1.0 - vbc / q.m.va;
        let mut d_e = fb.neg_inv_va;
        if e < 0.2 {
            e = 0.2;
            d_e = 0.0;
        }
        let ict = (i_f - i_r) * e;
        let dict_be = gf * e;
        let dict_bc = -gr * e + (i_f - i_r) * d_e;
        let ic = ict - i_r / q.m.br;
        let ib = i_f / q.m.bf + i_r / q.m.br;
        let dic_be = dict_be;
        let dic_bc = dict_bc - gr / q.m.br;
        let dib_be = gf / q.m.bf;
        let dib_bc = gr / q.m.br;
        let (dic_b, dic_c, dic_e) = (dic_be + dic_bc, -dic_bc, -dic_be);
        let (dib_b, dib_c, dib_e) = (dib_be + dib_bc, -dib_bc, -dib_be);
        if fb.all_unknown {
            let (ub, uc, ue) = (fb.kb as usize, fb.kc as usize, fb.ke as usize);
            f[uc] += fb.pol * ic;
            f[ub] += fb.pol * ib;
            f[ue] += -fb.pol * (ic + ib);
            jac[fb.j_cb as usize & jm] += dic_b;
            jac[fb.j_cc as usize & jm] += dic_c;
            jac[fb.j_ce as usize & jm] += dic_e;
            jac[fb.j_bb as usize & jm] += dib_b;
            jac[fb.j_bc as usize & jm] += dib_c;
            jac[fb.j_be as usize & jm] += dib_e;
            jac[fb.j_eb as usize & jm] += -(dic_b + dib_b);
            jac[fb.j_ec as usize & jm] += -(dic_c + dib_c);
            jac[fb.j_ee as usize & jm] += -(dic_e + dib_e);
            if q.m.tf > 0.0 {
                let qd = q.m.tf * i_f;
                let iq = k_diff * (qd - q.q_prev) - q.iq_prev;
                let g = k_diff * q.m.tf * gf;
                f[ub] += fb.pol * iq;
                f[ue] += -fb.pol * iq;
                jac[fb.j_bb as usize & jm] += g;
                jac[fb.j_be as usize & jm] += -g;
                jac[fb.j_eb as usize & jm] += -g;
                jac[fb.j_ee as usize & jm] += g;
            }
        } else {
            if fb.kc >= 0 {
                f[fb.kc as usize] += fb.pol * ic;
            }
            if fb.kb >= 0 {
                f[fb.kb as usize] += fb.pol * ib;
            }
            if fb.ke >= 0 {
                f[fb.ke as usize] += -fb.pol * (ic + ib);
            }
            if fb.j_cb != u32::MAX {
                jac[fb.j_cb as usize & jm] += dic_b;
            }
            if fb.j_cc != u32::MAX {
                jac[fb.j_cc as usize & jm] += dic_c;
            }
            if fb.j_ce != u32::MAX {
                jac[fb.j_ce as usize & jm] += dic_e;
            }
            if fb.j_bb != u32::MAX {
                jac[fb.j_bb as usize & jm] += dib_b;
            }
            if fb.j_bc != u32::MAX {
                jac[fb.j_bc as usize & jm] += dib_c;
            }
            if fb.j_be != u32::MAX {
                jac[fb.j_be as usize & jm] += dib_e;
            }
            if fb.j_eb != u32::MAX {
                jac[fb.j_eb as usize & jm] += -(dic_b + dib_b);
            }
            if fb.j_ec != u32::MAX {
                jac[fb.j_ec as usize & jm] += -(dic_c + dib_c);
            }
            if fb.j_ee != u32::MAX {
                jac[fb.j_ee as usize & jm] += -(dic_e + dib_e);
            }
            if q.m.tf > 0.0 {
                let qd = q.m.tf * i_f;
                let iq = k_diff * (qd - q.q_prev) - q.iq_prev;
                let g = k_diff * q.m.tf * gf;
                if fb.kb >= 0 {
                    f[fb.kb as usize] += fb.pol * iq;
                }
                if fb.ke >= 0 {
                    f[fb.ke as usize] += -fb.pol * iq;
                }
                if fb.j_bb != u32::MAX {
                    jac[fb.j_bb as usize & jm] += g;
                }
                if fb.j_be != u32::MAX {
                    jac[fb.j_be as usize & jm] += -g;
                }
                if fb.j_eb != u32::MAX {
                    jac[fb.j_eb as usize & jm] += -g;
                }
                if fb.j_ee != u32::MAX {
                    jac[fb.j_ee as usize & jm] += g;
                }
            }
        }
    }
}

#[inline(always)]
fn stamp_var_res_fast(fast: &[FastVarRes], res: &[Res], x: &[f64], node_val: &[f64], f: &mut [f64]) {
    for vr in fast {
        let g = res[vr.res_idx].g;
        if vr.ka >= 0 && vr.kb >= 0 {
            let (ua, ub) = (vr.ka as usize, vr.kb as usize);
            let i_ = g * (x[ua] - x[ub]);
            f[ua] += i_;
            f[ub] += -i_;
        } else {
            let i_ = g * (node_v(vr.ka, vr.a, x, node_val) - node_v(vr.kb, vr.b, x, node_val));
            if vr.ka >= 0 {
                f[vr.ka as usize] += i_;
            }
            if vr.kb >= 0 {
                f[vr.kb as usize] += -i_;
            }
        }
    }
}

#[inline]
fn flux(l: &Ind, i: f64) -> f64 {
    if l.isat <= 0.0 {
        return l.l0 * i;
    }
    l.l_sat * i + (l.l0 - l.l_sat) * l.isat * (i / l.isat).tanh()
}

impl Solver {
    pub fn new() -> Self {
        Self { node_fixed: vec![true], node_val: vec![0.0], sr: 48000.0, h: 1e-5, gmin: 1e-12, use_prefix: true, e_lim: (V_LIM / VT).exp(), ..Default::default() }
    }

    pub fn add_node(&mut self) -> usize {
        self.node_fixed.push(false);
        self.node_val.push(0.0);
        self.node_fixed.len() - 1
    }

    pub fn add_fixed_node(&mut self, v: f64) -> usize {
        self.node_fixed.push(true);
        self.node_val.push(v);
        self.node_fixed.len() - 1
    }

    #[inline]
    pub fn set_fixed(&mut self, node: usize, v: f64) {
        self.node_val[node] = v;
    }

    /// Returns the resistor's index so `set_r` can change it while running.
    pub fn add_r(&mut self, a: usize, b: usize, ohm: f64, variable: bool) -> usize {
        self.res.push(Res { a, b, g: 1.0 / ohm, var: variable });
        self.res.len() - 1
    }

    #[inline]
    pub fn set_r(&mut self, index: usize, ohm: f64) {
        self.res[index].g = 1.0 / ohm;
        self.const_stale = true;
    }

    pub fn add_c(&mut self, a: usize, b: usize, farad: f64) {
        self.caps.push(Cap { a, b, c: farad, v_prev: 0.0, i_prev: 0.0, geq: 0.0 });
    }

    /// Inductor a->b. If isat > 0 the flux is lSat*i + (l0-lSat)*isat*tanh(i/isat).
    pub fn add_l(&mut self, a: usize, b: usize, l0: f64, l_sat: f64, isat: f64) {
        self.inds.push(Ind { a, b, l0, l_sat, isat, ex: 0, phi_prev: 0.0, v_prev: 0.0 });
    }

    /// Ideal transformer: v(sa)-v(sb) = n * (v(pa)-v(pb)).
    pub fn add_ideal(&mut self, pa: usize, pb: usize, sa: usize, sb: usize, ratio: f64) {
        self.idls.push(Idl { pa, pb, sa, sb, n: ratio, ex: 0 });
    }

    pub fn add_diode(&mut self, anode: usize, cathode: usize, is: f64, n: f64) {
        self.dios.push(Dio { a: anode, c: cathode, is, n });
    }

    /// Current imax*tanh(gm*(v(p)-v(n))/imax) injected into `node`.
    pub fn add_transconductor(&mut self, p: usize, n: usize, node: usize, gm: f64, imax: f64) {
        self.gms.push(Gm { p, n, node, gm, imax });
    }

    /// Steep leak pinning `node` near +/-vcl: imax at |v| = vcl, rising as (v/vcl)^16.
    pub fn add_clamp_leak(&mut self, node: usize, vcl: f64, imax: f64) {
        self.leaks.push(Leak { node, vcl, k: imax / vcl });
    }

    /// `out` driven through rout from a sharp-knee limited gain*(v(p)-v(n)).
    pub fn add_buffer(&mut self, p: usize, n: usize, out: usize, gain: f64, vmax: f64, rout: f64) {
        self.bufs.push(Buf { p, n, out, gain, vmax, g: 1.0 / rout });
    }

    /// Op-amp: input resistance, single dominant pole (gbw, aol), slew limit sr (V/us), output clip
    /// +/-vsw and output resistance.
    #[allow(clippy::too_many_arguments)]
    pub fn add_opamp(&mut self, inp: usize, inn: usize, out: usize, gbw: f64, sr: f64, aol: f64, vsw: f64, rout: f64, rin: f64) {
        let ci = 1e-12;
        let gm = 6.2831853 * gbw * ci;
        let imax = sr * 1e6 * ci;
        let n1 = self.add_node();
        self.add_r(inp, inn, rin, false);
        self.add_transconductor(inp, inn, n1, gm, imax);
        self.add_c(n1, 0, ci);
        self.add_r(n1, 0, aol / gm, false);
        self.add_clamp_leak(n1, 1.1 * vsw, imax);
        self.add_buffer(n1, 0, out, 1.0, vsw, rout);
    }

    pub fn add_npn(&mut self, c: usize, b: usize, e: usize, m: NpnModel) {
        self.bjts.push(Bjt { c, b, e, m, q_prev: 0.0, iq_prev: 0.0 });
        if m.cje > 0.0 {
            self.add_c(b, e, m.cje);
        }
        if m.cjc > 0.0 {
            self.add_c(b, c, m.cjc);
        }
    }

    /// Finish construction: allocate, solve the DC operating point, initialise reactive state.
    pub fn prepare(&mut self, sample_rate: f64) -> bool {
        // Re-probing must not use fast offsets cached from the previous prepared topology.
        self.static_ok = false;
        self.fast_ok = false;
        self.h = 0.5 / sample_rate;
        let nn = self.node_fixed.len();
        self.idx = vec![-1; nn];
        let mut k = 0usize;
        for i in 0..nn {
            if !self.node_fixed[i] {
                self.idx[i] = k as i32;
                k += 1;
            }
        }
        self.node_unknowns = k;
        for l in &mut self.inds {
            l.ex = k;
            k += 1;
        }
        for t in &mut self.idls {
            t.ex = k;
            k += 1;
        }
        self.n = k;
        let n = k;
        self.x = vec![0.0; n];
        self.f = vec![0.0; n];
        self.dx = vec![0.0; n];
        // `solve_frozen` indexes these three through a mask: a power of two long.
        self.rhs = vec![0.0; n.next_power_of_two()];
        self.sol = vec![0.0; n.next_power_of_two()];
        self.rp = vec![0; n];
        self.nz_start = vec![0; n];
        self.nz_end = vec![0; n];
        self.nz_idx = vec![0; n * n];
        self.jac = vec![0.0; (n * n).next_power_of_two()];
        self.jac_const = self.jac.clone();
        self.base = self.jac.clone();
        self.x_save = vec![0.0; n];
        self.node_target = vec![0.0; nn];
        for c in &mut self.caps {
            c.geq = 2.0 * c.c * sample_rate;
        }
        self.e_lim = (V_LIM / VT).exp();
        self.var_res_idx = self.res.iter().enumerate().filter(|(_, r)| r.var).map(|(i, _)| i).collect();
        self.sat_inds_idx = self.inds.iter().enumerate().filter(|(_, l)| l.isat > 0.0).map(|(i, _)| i).collect();
        self.order_columns();
        self.build_fast_stamps();
        self.x.fill(0.0);

        let mut ok = true;
        self.dc = true;
        for gm in [1e-3, 1e-5, 1e-7, 1e-9, 1e-12] {
            self.gmin = gm;
            ok = self.newton(200, 1e-9, 5.0) && ok;
        }
        if !ok {
            // Plain DC Newton failed: ramp the supplies and integrate to the operating point instead.
            self.dc = false;
            if self.settle(sample_rate) {
                self.dc = true;
                self.gmin = 1e-12;
                ok = self.newton(200, 1e-8, 5.0);
                if !ok {
                    ok = true; // the settled point is already a valid operating point
                }
            }
        }
        self.dc = false;
        self.gmin = 1e-12;
        self.x_dc = self.x.clone();
        self.node_prev = self.node_val.clone();
        self.sr = sample_rate;
        self.build_linear();
        self.fast_ok = true;
        self.init_history();
        self.build_symbolic();
        ok
    }

    /// The frozen plan as `tools/gen_solver_kernels.py` reads it.
    #[cfg(test)]
    pub(super) fn kernel_plan(&self) -> String {
        let cols: Vec<String> = self.p_cols.iter().map(|c| format!("[{},{},{},{},{},{},{},{}]", c.piv, c.prow, c.prow_off, c.c, c.nz0, c.nz1, c.el0, c.el1)).collect();
        let (nz_end, el_end) = self.p_cols.last().map_or((0, 0), |c| (c.nz1 as usize, c.el1 as usize));
        let els: Vec<String> = self.p_els[..el_end].iter().map(|e| format!("[{},{}]", e.row_off, e.rrow)).collect();
        format!("{{\"n\":{},\"nconst\":{},\"jac\":{},\"rhs\":{},\"cols\":[{}],\"nz\":{:?},\"els\":[{}]}}", self.n, self.nconst, self.jac.len(), self.rhs.len(), cols.join(","), &self.p_nz[..nz_end], els.join(","))
    }

    /// Whether a generated kernel is in use.
    #[cfg(test)]
    pub(super) fn has_kernel(&self) -> bool {
        self.kernel.is_some()
    }

    pub fn sample_rate(&self) -> f64 {
        self.sr
    }

    /// Back to the stored DC operating point.
    pub fn restore_dc(&mut self) {
        self.x.copy_from_slice(&self.x_dc);
        self.node_prev.copy_from_slice(&self.node_val);
        self.init_history();
    }

    /// Change the sample rate and return to the DC operating point. The constant linear Jacobian and
    /// the frozen pivot order are rebuilt for the new rate (in place, no allocation).
    pub fn restore_dc_at(&mut self, sample_rate: f64) {
        self.sr = sample_rate;
        self.h = 0.5 / sample_rate;
        for c in &mut self.caps {
            c.geq = 2.0 * c.c * sample_rate;
        }
        self.build_linear();
        self.restore_dc();
        // Capacitor g_eq, and with it the numeric pivot sequence, changes with the rate.
        self.build_symbolic();
    }

    #[inline]
    pub fn voltage(&self, node: usize) -> f64 {
        self.v(node)
    }

    /// Advance one sample (inputs already set with `set_fixed`).
    pub fn step(&mut self) {
        self.x_save.copy_from_slice(&self.x);
        if !self.newton(8, STEP_TOL, 5.0) {
            self.recover();
        }
        self.finish_step();
    }

    /// Advances two solvers of one netlist (the channels of a stereo pair) by one sample. Each does
    /// exactly the arithmetic of `step`; while both run on the same frozen pivot order their solves
    /// are done side by side (`solve_frozen_pair`).
    pub fn step_pair(a: &mut Solver, b: &mut Solver) {
        a.x_save.copy_from_slice(&a.x);
        b.x_save.copy_from_slice(&b.x);
        let (ok_a, ok_b) = Solver::newton_pair(a, b, 8, STEP_TOL, 5.0);
        if !ok_a {
            a.recover();
        }
        if !ok_b {
            b.recover();
        }
        a.finish_step();
        b.finish_step();
    }

    fn recover(&mut self) {
        // Recovery: source-step the fixed nodes from last sample's values with a tight step limit.
        self.x.copy_from_slice(&self.x_save);
        self.node_target.copy_from_slice(&self.node_val);
        let mut ok = true;
        const STEPS: usize = 8;
        let mut k = 1;
        while k <= STEPS && ok {
            for i in 0..self.node_val.len() {
                self.node_val[i] = self.node_prev[i] + (self.node_target[i] - self.node_prev[i]) * k as f64 / STEPS as f64;
            }
            ok = self.newton(40, 1e-7, 1.0);
            k += 1;
        }
        self.node_val.copy_from_slice(&self.node_target);
        if !ok || !self.x[0].is_finite() {
            self.x.copy_from_slice(&self.x_save);
            self.consecutive_fails += 1;
            if self.consecutive_fails > 200 {
                self.restore_dc();
                self.consecutive_fails = 0;
            }
        } else {
            self.consecutive_fails = 0;
        }
    }

    /// The reactive elements' histories after a step.
    fn finish_step(&mut self) {
        self.node_prev.copy_from_slice(&self.node_val);
        for i in 0..self.caps.len() {
            let c = self.caps[i];
            let vn = self.v(c.a) - self.v(c.b);
            let c = &mut self.caps[i];
            c.i_prev = c.geq * (vn - c.v_prev) - c.i_prev;
            c.v_prev = vn;
        }
        for i in 0..self.inds.len() {
            let l = self.inds[i];
            let phi = flux(&l, self.x[l.ex]);
            let v = self.v(l.a) - self.v(l.b);
            let l = &mut self.inds[i];
            l.phi_prev = phi;
            l.v_prev = v;
        }
        for i in 0..self.bjts.len() {
            let q = self.bjts[i];
            if q.m.tf <= 0.0 {
                continue;
            }
            let vbe = (if q.m.pnp { -1.0 } else { 1.0 }) * (self.v(q.b) - self.v(q.e));
            let (e, _) = exp_lim(vbe);
            let qd = q.m.tf * q.m.is * (e - 1.0);
            let sr = self.sr;
            let q = &mut self.bjts[i];
            q.iq_prev = 2.0 * sr * (qd - q.q_prev) - q.iq_prev;
            q.q_prev = qd;
        }
        self.update_const();
    }

    fn init_history(&mut self) {
        for i in 0..self.caps.len() {
            let c = self.caps[i];
            let v = self.v(c.a) - self.v(c.b);
            self.caps[i].v_prev = v;
            self.caps[i].i_prev = 0.0;
        }
        for i in 0..self.inds.len() {
            let l = self.inds[i];
            self.inds[i].phi_prev = flux(&l, self.x[l.ex]);
            self.inds[i].v_prev = 0.0;
        }
        for i in 0..self.bjts.len() {
            let q = self.bjts[i];
            let u = ((if q.m.pnp { -1.0 } else { 1.0 }) * (self.v(q.b) - self.v(q.e))).min(V_LIM);
            self.bjts[i].q_prev = q.m.tf * q.m.is * ((u / VT).exp() - 1.0);
            self.bjts[i].iq_prev = 0.0;
        }
        if !self.bconst.is_empty() {
            self.update_const();
        }
    }

    #[inline(always)]
    fn v(&self, node: usize) -> f64 {
        let k = self.idx[node];
        if k >= 0 {
            self.x[k as usize]
        } else {
            self.node_val[node]
        }
    }

    #[inline(always)]
    fn add_f(&mut self, node: usize, val: f64) {
        let k = self.idx[node];
        if k >= 0 {
            self.f[k as usize] += val;
        }
    }

    #[inline(always)]
    fn add_j(&mut self, row: usize, col: usize, val: f64) {
        if self.residual_only {
            return;
        }
        let r = self.idx[row];
        let c = self.idx[col];
        if r >= 0 && c >= 0 {
            let p = r as usize * self.n + self.col_pos[c as usize];
            self.jac[p] += val;
        }
    }

    #[inline(always)]
    fn add_jrc(&mut self, r: usize, col: usize, val: f64) {
        if self.residual_only {
            return;
        }
        let c = self.idx[col];
        if c >= 0 {
            let p = r * self.n + self.col_pos[c as usize];
            self.jac[p] += val;
        }
    }

    #[inline(always)]
    fn add_jcr(&mut self, row: usize, c: usize, val: f64) {
        if self.residual_only {
            return;
        }
        let r = self.idx[row];
        if r >= 0 {
            let p = r as usize * self.n + self.col_pos[c];
            self.jac[p] += val;
        }
    }

    #[inline(always)]
    fn add_jrr(&mut self, r: usize, c: usize, val: f64) {
        if self.residual_only {
            return;
        }
        let p = r * self.n + self.col_pos[c];
        self.jac[p] += val;
    }

    #[inline(always)]
    fn branch(&mut self, a: usize, b: usize, i: f64, g: f64) {
        self.add_f(a, i);
        self.add_f(b, -i);
        self.add_j(a, a, g);
        self.add_j(a, b, -g);
        self.add_j(b, b, g);
        self.add_j(b, a, -g);
    }

    /// Linear elements (fixed resistors, capacitors, linear inductors, ideal transformers, gmin).
    fn stamp_linear(&mut self) {
        for k in 0..self.node_unknowns {
            self.f[k] += self.gmin * self.x[k];
            let p = k * self.n + self.col_pos[k];
            self.jac[p] += self.gmin;
        }
        for i in 0..self.res.len() {
            let r = self.res[i];
            if !r.var {
                let i_ = r.g * (self.v(r.a) - self.v(r.b));
                self.branch(r.a, r.b, i_, r.g);
            }
        }
        if !self.dc {
            for i in 0..self.caps.len() {
                let c = self.caps[i];
                let i_ = c.geq * (self.v(c.a) - self.v(c.b) - c.v_prev) - c.i_prev;
                self.branch(c.a, c.b, i_, c.geq);
            }
        }
        for i in 0..self.inds.len() {
            let l = self.inds[i];
            if l.isat <= 0.0 {
                self.stamp_ind(&l);
            }
        }
        for i in 0..self.idls.len() {
            let t = self.idls[i];
            let j = self.x[t.ex];
            self.add_f(t.sa, j);
            self.add_f(t.sb, -j);
            self.add_f(t.pa, -t.n * j);
            self.add_f(t.pb, t.n * j);
            self.add_jcr(t.sa, t.ex, 1.0);
            self.add_jcr(t.sb, t.ex, -1.0);
            self.add_jcr(t.pa, t.ex, -t.n);
            self.add_jcr(t.pb, t.ex, t.n);
            self.f[t.ex] += (self.v(t.sa) - self.v(t.sb)) - t.n * (self.v(t.pa) - self.v(t.pb));
            self.add_jrc(t.ex, t.sa, 1.0);
            self.add_jrc(t.ex, t.sb, -1.0);
            self.add_jrc(t.ex, t.pa, -t.n);
            self.add_jrc(t.ex, t.pb, t.n);
        }
    }

    fn stamp_ind(&mut self, l: &Ind) {
        let i = self.x[l.ex];
        let vab = self.v(l.a) - self.v(l.b);
        self.add_f(l.a, i);
        self.add_f(l.b, -i);
        // A saturating inductor's four coupling entries do not depend on the state.
        let coupling = !self.const_in_base;
        if coupling {
            self.add_jcr(l.a, l.ex, 1.0);
            self.add_jcr(l.b, l.ex, -1.0);
        }
        if self.dc {
            self.f[l.ex] += vab;
            self.add_jrc(l.ex, l.a, 1.0);
            self.add_jrc(l.ex, l.b, -1.0);
        } else {
            let (phi, dphi) = if l.isat <= 0.0 {
                (l.l0 * i, l.l0)
            } else {
                let t = (i / l.isat).tanh();
                let phi = l.l_sat * i + (l.l0 - l.l_sat) * l.isat * t;
                let dphi = if self.residual_only { 0.0 } else { l.l_sat + (l.l0 - l.l_sat) * (1.0 - t * t) };
                (phi, dphi)
            };
            self.f[l.ex] += phi - l.phi_prev - self.h * (vab + l.v_prev);
            self.add_jrr(l.ex, l.ex, dphi);
            if coupling {
                self.add_jrc(l.ex, l.a, -self.h);
                self.add_jrc(l.ex, l.b, self.h);
            }
        }
    }

    fn build_fast_stamps(&mut self) {
        let n = self.n;
        let idx = &self.idx;
        let col_pos = &self.col_pos;
        self.fast_var_res = self
            .var_res_idx
            .iter()
            .map(|&res_idx| {
                let r = self.res[res_idx];
                FastVarRes { res_idx, a: r.a, b: r.b, ka: idx[r.a], kb: idx[r.b] }
            })
            .collect();
        self.fast_sat_inds = self
            .sat_inds_idx
            .iter()
            .map(|&ind_idx| {
                let l = self.inds[ind_idx];
                FastSatInd {
                    ind_idx,
                    a: l.a,
                    b: l.b,
                    ka: idx[l.a],
                    kb: idx[l.b],
                    ex: l.ex,
                    j_ex: (l.ex * n + col_pos[l.ex]) as u32,
                }
            })
            .collect();
        self.fast_dios = self
            .dios
            .iter()
            .map(|d| {
                let (ka, kc) = (idx[d.a], idx[d.c]);
                FastDio {
                    a: d.a,
                    c: d.c,
                    ka,
                    kc,
                    is: d.is,
                    n: d.n,
                    j_aa: jac_off(ka, ka, n, col_pos),
                    j_ac: jac_off(ka, kc, n, col_pos),
                    j_cc: jac_off(kc, kc, n, col_pos),
                    j_ca: jac_off(kc, ka, n, col_pos),
                }
            })
            .collect();
        self.fast_gms = self
            .gms
            .iter()
            .map(|t| {
                let (kp, kn, knode) = (idx[t.p], idx[t.n], idx[t.node]);
                FastGm {
                    p: t.p,
                    n: t.n,
                    kp,
                    kn,
                    knode,
                    gm: t.gm,
                    imax: t.imax,
                    j_np: jac_off(knode, kp, n, col_pos),
                    j_nn: jac_off(knode, kn, n, col_pos),
                }
            })
            .collect();
        self.fast_leaks = self
            .leaks
            .iter()
            .map(|l| {
                let kn = idx[l.node];
                FastLeak { kn, vcl: l.vcl, k: l.k, j_nn: jac_off(kn, kn, n, col_pos) }
            })
            .collect();
        self.fast_bufs = self
            .bufs
            .iter()
            .map(|b| {
                let (kp, kn, ko) = (idx[b.p], idx[b.n], idx[b.out]);
                FastBuf {
                    p: b.p,
                    n: b.n,
                    kp,
                    kn,
                    ko,
                    gain: b.gain,
                    vmax: b.vmax,
                    g: b.g,
                    j_oo: jac_off(ko, ko, n, col_pos),
                    j_op: jac_off(ko, kp, n, col_pos),
                    j_on: jac_off(ko, kn, n, col_pos),
                }
            })
            .collect();
        self.fast_bjts = self
            .bjts
            .iter()
            .map(|q| {
                let (kb, kc, ke) = (idx[q.b], idx[q.c], idx[q.e]);
                FastBjt {
                    b: q.b,
                    c: q.c,
                    e: q.e,
                    kb,
                    kc,
                    ke,
                    all_unknown: kb >= 0 && kc >= 0 && ke >= 0,
                    pol: if q.m.pnp { -1.0 } else { 1.0 },
                    neg_inv_va: -1.0 / q.m.va,
                    j_cb: jac_off(kc, kb, n, col_pos),
                    j_cc: jac_off(kc, kc, n, col_pos),
                    j_ce: jac_off(kc, ke, n, col_pos),
                    j_bb: jac_off(kb, kb, n, col_pos),
                    j_bc: jac_off(kb, kc, n, col_pos),
                    j_be: jac_off(kb, ke, n, col_pos),
                    j_eb: jac_off(ke, kb, n, col_pos),
                    j_ec: jac_off(ke, kc, n, col_pos),
                    j_ee: jac_off(ke, ke, n, col_pos),
                }
            })
            .collect();
    }

    #[inline(always)]
    fn stamp_nonlinear(&mut self) {
        if self.fast_ok && self.const_in_base && !self.dc && self.jac.len().is_power_of_two() {
            if self.residual_only {
                self.stamp_nonlinear_fast_residual();
            } else {
                self.stamp_nonlinear_fast_full();
            }
        } else {
            self.stamp_nonlinear_cold();
        }
    }

    #[inline(never)]
    fn stamp_nonlinear_fast_residual(&mut self) {
        let h = self.h;
        let sr = self.sr;
        let e_lim = self.e_lim;
        let res = &self.res;
        let inds = &self.inds;
        let x = &self.x;
        let node_val = &self.node_val;
        let f = &mut self.f;

        stamp_var_res_fast(&self.fast_var_res, res, x, node_val, f);
        for fi in &self.fast_sat_inds {
            let l = &inds[fi.ind_idx];
            let i = x[fi.ex];
            let vab = node_v(fi.ka, fi.a, x, node_val) - node_v(fi.kb, fi.b, x, node_val);
            if fi.ka >= 0 {
                f[fi.ka as usize] += i;
            }
            if fi.kb >= 0 {
                f[fi.kb as usize] += -i;
            }
            let t = (i / l.isat).tanh();
            let phi = l.l_sat * i + (l.l0 - l.l_sat) * l.isat * t;
            f[fi.ex] += phi - l.phi_prev - h * (vab + l.v_prev);
        }
        for d in &self.fast_dios {
            let u = (node_v(d.ka, d.a, x, node_val) - node_v(d.kc, d.c, x, node_val)) / d.n;
            let e = exp_lim_for_m1(u, e_lim);
            let cur = d.is * (e - 1.0);
            if d.ka >= 0 {
                f[d.ka as usize] += cur;
            }
            if d.kc >= 0 {
                f[d.kc as usize] += -cur;
            }
        }
        for t in &self.fast_gms {
            if t.knode >= 0 {
                let vd = node_v(t.kp, t.p, x, node_val) - node_v(t.kn, t.n, x, node_val);
                let cur = t.imax * (t.gm * vd / t.imax).tanh();
                f[t.knode as usize] += -cur;
            }
        }
        for l in &self.fast_leaks {
            if l.kn >= 0 {
                let u = l.kn as usize;
                let vn = x[u];
                let xx = vn / l.vcl;
                let x2 = xx * xx;
                let x4 = x2 * x2;
                let x8 = x4 * x4;
                let x16 = x8 * x8;
                f[u] += l.k * vn * x16;
            }
        }
        for b in &self.fast_bufs {
            if b.ko >= 0 {
                let uo = b.ko as usize;
                let vd = node_v(b.kp, b.p, x, node_val) - node_v(b.kn, b.n, x, node_val);
                let xx = b.gain * vd / b.vmax;
                let x2 = xx * xx;
                let x4 = x2 * x2;
                let u = 1.0 + x4 * x4;
                let ui = 1.0 / u.sqrt().sqrt().sqrt();
                let cur = (b.vmax * xx * ui - x[uo]) * b.g;
                f[uo] += -cur;
            }
        }
        if !self.fast_bjts.is_empty() {
            stamp_bjts_residual(&self.bjts, &self.fast_bjts, x, node_val, f, e_lim, 2.0 * sr);
        }
    }

    #[inline(never)]
    fn stamp_nonlinear_fast_full(&mut self) {
        let h = self.h;
        let sr = self.sr;
        let e_lim = self.e_lim;
        let res = &self.res;
        let inds = &self.inds;
        let x = &self.x;
        let node_val = &self.node_val;
        let f = &mut self.f;
        let jac = &mut self.jac;
        let jm = jac.len() - 1;

        stamp_var_res_fast(&self.fast_var_res, res, x, node_val, f);
        for fi in &self.fast_sat_inds {
            let l = &inds[fi.ind_idx];
            let i = x[fi.ex];
            let vab = node_v(fi.ka, fi.a, x, node_val) - node_v(fi.kb, fi.b, x, node_val);
            if fi.ka >= 0 {
                f[fi.ka as usize] += i;
            }
            if fi.kb >= 0 {
                f[fi.kb as usize] += -i;
            }
            let t = (i / l.isat).tanh();
            let phi = l.l_sat * i + (l.l0 - l.l_sat) * l.isat * t;
            let dphi = l.l_sat + (l.l0 - l.l_sat) * (1.0 - t * t);
            f[fi.ex] += phi - l.phi_prev - h * (vab + l.v_prev);
            jac[fi.j_ex as usize & jm] += dphi;
        }
        for d in &self.fast_dios {
            let u = (node_v(d.ka, d.a, x, node_val) - node_v(d.kc, d.c, x, node_val)) / d.n;
            let (e, de) = exp_lim_cached(u, e_lim);
            let cur = d.is * (e - 1.0);
            let g = d.is * de / d.n;
            if d.ka >= 0 {
                f[d.ka as usize] += cur;
            }
            if d.kc >= 0 {
                f[d.kc as usize] += -cur;
            }
            if d.j_aa != u32::MAX {
                jac[d.j_aa as usize & jm] += g;
            }
            if d.j_ac != u32::MAX {
                jac[d.j_ac as usize & jm] += -g;
            }
            if d.j_cc != u32::MAX {
                jac[d.j_cc as usize & jm] += g;
            }
            if d.j_ca != u32::MAX {
                jac[d.j_ca as usize & jm] += -g;
            }
        }
        for t in &self.fast_gms {
            if t.knode >= 0 {
                let vd = node_v(t.kp, t.p, x, node_val) - node_v(t.kn, t.n, x, node_val);
                let th = (t.gm * vd / t.imax).tanh();
                let cur = t.imax * th;
                let g = t.gm * (1.0 - th * th);
                f[t.knode as usize] += -cur;
                if t.j_np != u32::MAX {
                    jac[t.j_np as usize & jm] += -g;
                }
                if t.j_nn != u32::MAX {
                    jac[t.j_nn as usize & jm] += g;
                }
            }
        }
        for l in &self.fast_leaks {
            if l.kn >= 0 {
                let u = l.kn as usize;
                let vn = x[u];
                let xx = vn / l.vcl;
                let x2 = xx * xx;
                let x4 = x2 * x2;
                let x8 = x4 * x4;
                let x16 = x8 * x8;
                f[u] += l.k * vn * x16;
                jac[l.j_nn as usize & jm] += 17.0 * l.k * x16;
            }
        }
        for b in &self.fast_bufs {
            if b.ko >= 0 {
                let uo = b.ko as usize;
                let vd = node_v(b.kp, b.p, x, node_val) - node_v(b.kn, b.n, x, node_val);
                let xx = b.gain * vd / b.vmax;
                let x2 = xx * xx;
                let x4 = x2 * x2;
                let u = 1.0 + x4 * x4;
                let ui = 1.0 / u.sqrt().sqrt().sqrt();
                let dv = b.gain * ui / u;
                let cur = (b.vmax * xx * ui - x[uo]) * b.g;
                f[uo] += -cur;
                jac[b.j_oo as usize & jm] += b.g;
                if b.j_op != u32::MAX {
                    jac[b.j_op as usize & jm] += -dv * b.g;
                }
                if b.j_on != u32::MAX {
                    jac[b.j_on as usize & jm] += dv * b.g;
                }
            }
        }
        if !self.fast_bjts.is_empty() {
            stamp_bjts_full(&self.bjts, &self.fast_bjts, x, node_val, f, jac, e_lim, 2.0 * sr);
        }
    }

    /// Fallback for DC operating-point solves and `order_columns` before `fast_ok` is set.
    #[cold]
    #[inline(never)]
    fn stamp_nonlinear_cold(&mut self) {
        let e_lim = self.e_lim;
        for k in 0..self.var_res_idx.len() {
            let r = self.res[self.var_res_idx[k]];
            let i_ = r.g * (self.v(r.a) - self.v(r.b));
            if self.const_in_base {
                self.add_f(r.a, i_);
                self.add_f(r.b, -i_);
            } else {
                self.branch(r.a, r.b, i_, r.g);
            }
        }
        for k in 0..self.sat_inds_idx.len() {
            let l = self.inds[self.sat_inds_idx[k]];
            self.stamp_ind(&l);
        }
        for i in 0..self.dios.len() {
            let d = self.dios[i];
            let (e, de) = exp_lim_cached((self.v(d.a) - self.v(d.c)) / d.n, e_lim);
            self.branch(d.a, d.c, d.is * (e - 1.0), d.is * de / d.n);
        }
        for i in 0..self.gms.len() {
            let t = self.gms[i];
            let vd = self.v(t.p) - self.v(t.n);
            let th = (t.gm * vd / t.imax).tanh();
            let cur = t.imax * th;
            let g = t.gm * (1.0 - th * th);
            self.add_f(t.node, -cur);
            self.add_j(t.node, t.p, -g);
            self.add_j(t.node, t.n, g);
        }
        for i in 0..self.leaks.len() {
            let l = self.leaks[i];
            let vn = self.v(l.node);
            let xx = vn / l.vcl;
            let x2 = xx * xx;
            let x4 = x2 * x2;
            let x8 = x4 * x4;
            let x16 = x8 * x8;
            self.add_f(l.node, l.k * vn * x16);
            self.add_j(l.node, l.node, 17.0 * l.k * x16);
        }
        for i in 0..self.bufs.len() {
            let b = self.bufs[i];
            let vd = self.v(b.p) - self.v(b.n);
            let xx = b.gain * vd / b.vmax;
            let x2 = xx * xx;
            let x4 = x2 * x2;
            let u = 1.0 + x4 * x4;
            let ui = 1.0 / u.sqrt().sqrt().sqrt();
            let vt_ = b.vmax * xx * ui;
            let dv = b.gain * ui / u;
            let cur = (vt_ - self.v(b.out)) * b.g;
            self.add_f(b.out, -cur);
            self.add_j(b.out, b.out, b.g);
            self.add_j(b.out, b.p, -dv * b.g);
            self.add_j(b.out, b.n, dv * b.g);
        }
        for i in 0..self.bjts.len() {
            let q = self.bjts[i];
            let pol = if q.m.pnp { -1.0 } else { 1.0 };
            let (vb, vc, ve) = (self.v(q.b), self.v(q.c), self.v(q.e));
            let vbe = pol * (vb - ve);
            let vbc = pol * (vb - vc);
            let (ef, def) = exp_lim_cached(vbe, e_lim);
            let (er, der) = exp_lim_cached(vbc, e_lim);
            let i_f = q.m.is * (ef - 1.0);
            let i_r = q.m.is * (er - 1.0);
            let gf = q.m.is * def;
            let gr = q.m.is * der;
            let mut e = 1.0 - vbc / q.m.va;
            let mut d_e = -1.0 / q.m.va;
            if e < 0.2 {
                e = 0.2;
                d_e = 0.0;
            }
            let ict = (i_f - i_r) * e;
            let dict_be = gf * e;
            let dict_bc = -gr * e + (i_f - i_r) * d_e;
            let ic = ict - i_r / q.m.br;
            let ib = i_f / q.m.bf + i_r / q.m.br;
            let dic_be = dict_be;
            let dic_bc = dict_bc - gr / q.m.br;
            let dib_be = gf / q.m.bf;
            let dib_bc = gr / q.m.br;
            self.add_f(q.c, pol * ic);
            self.add_f(q.b, pol * ib);
            self.add_f(q.e, -pol * (ic + ib));
            let (dic_b, dic_c, dic_e) = (dic_be + dic_bc, -dic_bc, -dic_be);
            let (dib_b, dib_c, dib_e) = (dib_be + dib_bc, -dib_bc, -dib_be);
            self.add_j(q.c, q.b, dic_b);
            self.add_j(q.c, q.c, dic_c);
            self.add_j(q.c, q.e, dic_e);
            self.add_j(q.b, q.b, dib_b);
            self.add_j(q.b, q.c, dib_c);
            self.add_j(q.b, q.e, dib_e);
            self.add_j(q.e, q.b, -(dic_b + dib_b));
            self.add_j(q.e, q.c, -(dic_c + dib_c));
            self.add_j(q.e, q.e, -(dic_e + dib_e));
            if q.m.tf > 0.0 && !self.dc {
                let k = 2.0 * self.sr;
                let qd = q.m.tf * i_f;
                let iq = k * (qd - q.q_prev) - q.iq_prev;
                let g = k * q.m.tf * gf;
                self.add_f(q.b, pol * iq);
                self.add_f(q.e, -pol * iq);
                self.add_j(q.b, q.b, g);
                self.add_j(q.b, q.e, -g);
                self.add_j(q.e, q.b, -g);
                self.add_j(q.e, q.e, g);
            }
        }
    }

    fn assemble(&mut self) {
        self.factored = false;
        self.base_loaded = false;
        self.f.fill(0.0);
        self.jac.fill(0.0);
        self.stamp_linear();
        self.stamp_nonlinear();
    }

    /// Transient assembly: constant linear part copied in, only the nonlinear devices stamped.
    /// `frozen`: only the positions the frozen elimination touches are refreshed (a fifth of the
    /// matrix or less); the rest may be stale, so the pivoting solve needs a full assembly.
    fn assemble_fast(&mut self, frozen: bool) {
        self.factored = false;
        if self.const_stale {
            self.rebuild_constants();
        }
        if !frozen {
            self.jac.copy_from_slice(&self.jac_const);
            self.base_loaded = false;
        } else if self.base_loaded {
            for (&i, &value) in self.live[..self.live_n].iter().zip(&self.base_live) {
                self.jac[i] = value;
            }
        } else {
            self.jac.copy_from_slice(&self.base);
            self.base_loaded = true;
        }
        self.assemble_residual();
    }

    /// The residual `f` at the present state; with `residual_only` set the matrix is left as it is.
    fn assemble_residual(&mut self) {
        // Each row summed in a register, in the order the entries were always added.
        let mut start = 0;
        for ((f, &b), &end) in self.f.iter_mut().zip(&self.bconst).zip(&self.lin_row_end) {
            let mut sum = b;
            for e in &self.lin_entries[start..end] {
                sum += e.val * self.x[e.var];
            }
            *f = sum;
            start = end;
        }
        for e in &self.fix_entries {
            self.f[e.row] += e.val * self.node_val[e.var];
        }
        self.const_in_base = true;
        self.stamp_nonlinear();
        self.const_in_base = false;
    }

    /// `jac_const` and `base` for the present controls, rate and pivot order, and the positions an
    /// iteration writes. Bounded work on buffers sized in `prepare`.
    fn rebuild_constants(&mut self) {
        let n = self.n;
        self.jac_const.copy_from_slice(&self.jac_lin);
        for i in 0..self.res.len() {
            let r = self.res[i];
            if r.var {
                let (a, b) = (self.idx[r.a], self.idx[r.b]);
                for (row, col, val) in [(a, a, r.g), (a, b, -r.g), (b, b, r.g), (b, a, -r.g)] {
                    if row >= 0 && col >= 0 {
                        self.jac_const[row as usize * n + self.col_pos[col as usize]] += val;
                    }
                }
            }
        }
        for i in 0..self.inds.len() {
            let l = self.inds[i];
            if l.isat > 0.0 {
                let ex = self.col_pos[l.ex];
                for (node, to_node, to_branch) in [(self.idx[l.a], 1.0, -self.h), (self.idx[l.b], -1.0, self.h)] {
                    if node >= 0 {
                        self.jac_const[node as usize * n + ex] += to_node;
                        self.jac_const[l.ex * n + self.col_pos[node as usize]] += to_branch;
                    }
                }
            }
        }
        // The leading constant columns, eliminated once.
        self.base.copy_from_slice(&self.jac_const);
        for c in 0..self.nconst.min(self.p_cols.len()) {
            let col = self.p_cols[c];
            let inv = 1.0 / self.base[col.piv as usize];
            for e in col.el0 as usize..col.el1 as usize {
                let row = self.p_els[e].row_off as usize;
                let m = self.base[row + col.c as usize] * inv;
                self.kept[e] = m;
                for q in col.nz0 as usize..col.nz1 as usize {
                    let k = self.p_nz[q] as usize;
                    self.base[row + k] -= m * self.base[col.prow_off as usize + k];
                }
            }
        }
        // What an iteration writes: the state-dependent stamps and the other columns' elimination.
        let mut written = std::mem::take(&mut self.pattern_scratch);
        written.clear();
        written.extend_from_slice(&self.changing);
        for c in self.nconst..self.p_cols.len() {
            let col = self.p_cols[c];
            for e in col.el0 as usize..col.el1 as usize {
                let row = self.p_els[e].row_off as usize;
                for q in col.nz0 as usize..col.nz1 as usize {
                    written[row + self.p_nz[q] as usize] = true;
                }
            }
        }
        self.live_n = 0;
        // (Before the first freeze there is no list yet; the freeze asks for this rebuild again.)
        for (i, _) in written.iter().enumerate().filter(|(_, &on)| on) {
            if let Some(slot) = self.live.get_mut(self.live_n) {
                *slot = i;
                self.base_live[self.live_n] = self.base[i];
                self.live_n += 1;
            }
        }
        self.pattern_scratch = written;
        self.const_stale = false;
        self.base_loaded = false;
    }

    /// Constant Jacobian of the linear elements for the current sample rate. Allocates only the
    /// first time (from `prepare`); later calls reuse the buffers.
    fn build_linear(&mut self) {
        let n = self.n;
        self.base_live.resize(n * n, 0.0);
        self.dc = false;
        self.gmin = 1e-12;
        self.f.fill(0.0);
        self.jac.fill(0.0);
        self.stamp_linear();
        self.const_stale = true;
        if self.jac_lin.len() != self.jac.len() {
            self.jac_lin = self.jac.clone();
        } else {
            self.jac_lin.copy_from_slice(&self.jac);
        }
        if self.inv_pos.len() != n {
            self.inv_pos = vec![0; n];
        }
        for v in 0..n {
            self.inv_pos[self.col_pos[v]] = v;
        }
        self.lin_entries.clear();
        self.lin_row_end.clear();
        for r in 0..n {
            for c in 0..n {
                let val = self.jac_lin[r * n + c];
                if val != 0.0 {
                    self.lin_entries.push(LinEntry { var: self.inv_pos[c], val });
                }
            }
            self.lin_row_end.push(self.lin_entries.len());
        }
        if self.bconst.len() != n {
            self.bconst = vec![0.0; n];
        }

        // Couplings from the linear elements to fixed-voltage nodes: residual per volt on each.
        // The state is parked in x_save / node_target (already sized) instead of fresh copies.
        self.fix_entries.clear();
        self.x_save.copy_from_slice(&self.x);
        self.node_target.copy_from_slice(&self.node_val);
        // Reactive history is zeroed for the probe and restored afterwards (buffers sized once).
        self.cap_hist.resize(self.caps.len(), (0.0, 0.0));
        self.ind_hist.resize(self.inds.len(), (0.0, 0.0));
        for (c, h) in self.caps.iter_mut().zip(self.cap_hist.iter_mut()) {
            *h = (c.v_prev, c.i_prev);
            c.v_prev = 0.0;
            c.i_prev = 0.0;
        }
        for (l, h) in self.inds.iter_mut().zip(self.ind_hist.iter_mut()) {
            *h = (l.phi_prev, l.v_prev);
            l.phi_prev = 0.0;
            l.v_prev = 0.0;
        }
        self.x.fill(0.0);
        for k in 1..self.node_fixed.len() {
            if !self.node_fixed[k] {
                continue;
            }
            self.node_val.fill(0.0);
            self.node_val[k] = 1.0;
            self.f.fill(0.0);
            self.stamp_linear();
            for r in 0..n {
                if self.f[r] != 0.0 {
                    self.fix_entries.push(FixEntry { row: r, var: k, val: self.f[r] });
                }
            }
        }
        self.x.copy_from_slice(&self.x_save);
        self.node_val.copy_from_slice(&self.node_target);
        for (c, h) in self.caps.iter_mut().zip(&self.cap_hist) {
            (c.v_prev, c.i_prev) = *h;
        }
        for (l, h) in self.inds.iter_mut().zip(&self.ind_hist) {
            (l.phi_prev, l.v_prev) = *h;
        }
        self.update_const();
    }

    fn update_const(&mut self) {
        self.bconst.fill(0.0);
        for c in &self.caps {
            let cst = -c.geq * c.v_prev - c.i_prev;
            let ra = self.idx[c.a];
            let rb = self.idx[c.b];
            if ra >= 0 {
                self.bconst[ra as usize] += cst;
            }
            if rb >= 0 {
                self.bconst[rb as usize] -= cst;
            }
        }
        for l in &self.inds {
            if l.isat <= 0.0 {
                self.bconst[l.ex] += -l.phi_prev - self.h * l.v_prev;
            }
        }
    }

    /// Solve jac * dx = -f with numeric row pivoting over a fixed column order.
    fn solve_dynamic(&mut self) -> bool {
        self.factored = false;
        let n = self.n;
        for i in 0..n {
            self.rhs[i] = -self.f[i];
            self.rp[i] = i;
        }
        let mut nz_top = 0;
        for c in 0..n {
            let mut p = c;
            let mut best = self.jac[self.rp[c] * n + c].abs();
            for r in c + 1..n {
                let a = self.jac[self.rp[r] * n + c].abs();
                if a > best {
                    best = a;
                    p = r;
                }
            }
            if best < 1e-300 {
                return false;
            }
            if self.use_prefix && !self.dc && self.inv_pos.len() == n && self.const_var[self.inv_pos[c]] {
                // A constant unknown takes a constant row when one is within 1e-3 of the largest, so
                // its elimination can be done once.
                let (mut pc, mut bc) = (usize::MAX, 0.0f64);
                for r in c..n {
                    let a = self.jac[self.rp[r] * n + c].abs();
                    if self.const_row[self.rp[r]] && a > bc {
                        (pc, bc) = (r, a);
                    }
                }
                if pc != usize::MAX && bc >= 1e-3 * best {
                    p = pc;
                }
            }
            self.rp.swap(c, p);
            let prow = self.rp[c] * n;
            let inv = 1.0 / self.jac[prow + c];
            self.nz_start[c] = nz_top;
            for k in c + 1..n {
                if self.jac[prow + k] != 0.0 {
                    self.nz_idx[nz_top] = k;
                    nz_top += 1;
                }
            }
            self.nz_end[c] = nz_top;
            let bp = self.rhs[self.rp[c]];
            for r in c + 1..n {
                let row = self.rp[r] * n;
                if self.jac[row + c] == 0.0 {
                    continue;
                }
                let m = self.jac[row + c] * inv;
                for q in self.nz_start[c]..self.nz_end[c] {
                    let k = self.nz_idx[q];
                    self.jac[row + k] -= m * self.jac[prow + k];
                }
                self.rhs[self.rp[r]] -= m * bp;
            }
        }
        for ii in (0..n).rev() {
            let prow = self.rp[ii] * n;
            let mut sum = self.rhs[self.rp[ii]];
            for q in self.nz_start[ii]..self.nz_end[ii] {
                let k = self.nz_idx[q];
                sum -= self.jac[prow + k] * self.sol[k];
            }
            self.sol[ii] = sum / self.jac[prow + ii];
        }
        for v in 0..n {
            self.dx[v] = self.sol[self.col_pos[v]];
        }
        true
    }

    /// Fast path: pivot sequence and fill pattern frozen by `build_symbolic`. Returns false when a
    /// pivot has become unacceptably small.
    fn solve_static(&mut self) -> bool {
        let solved = match self.kernel {
            Some(k) => (k.solve_single)(&mut self.jac, &mut self.rhs, &mut self.sol, &self.f, &mut self.kept),
            None => solve_frozen(&mut self.jac, &mut self.rhs, &mut self.sol, &self.f, &self.p_cols, &self.p_nz, &self.p_els, &mut self.kept, self.nconst),
        };
        if !solved {
            return false;
        }
        self.factored = true;
        self.take_solution();
        true
    }

    /// The correction in the solver's own order of unknowns.
    fn take_solution(&mut self) {
        for (dx, &pos) in self.dx.iter_mut().zip(&self.col_pos) {
            *dx = self.sol[pos];
        }
    }

    fn solve_linear(&mut self) -> bool {
        if self.static_ok {
            if self.solve_static() {
                return true;
            }
            // The frozen pivot order no longer suits this operating point (a junction or a core
            // changed regime): solve with pivoting and freeze the order it finds here.
            self.assemble_current(false);
            let ok = self.solve_dynamic();
            if ok {
                self.freeze();
            }
            return ok;
        }
        self.solve_dynamic()
    }

    fn assemble_current(&mut self, frozen: bool) {
        if self.dc || !self.fast_ok {
            self.assemble();
        } else {
            self.assemble_fast(frozen);
        }
    }

    /// Freeze the pivot order from one factorisation at the operating point and derive the
    /// elimination lists (including fill-in).
    fn build_symbolic(&mut self) {
        self.static_ok = false;
        self.dc = false;
        self.assemble_fast(false);
        if self.solve_dynamic() {
            self.freeze();
        }
    }

    /// Freezes the pivot order of the pivoting solve that just ran.
    fn freeze(&mut self) {
        let n = self.n;
        self.static_ok = false;
        // Every buffer is reused, so a rebuild on the audio thread (a rate change) does not allocate.
        // The fill-in lists are n * n long (a clone keeps their length, not their capacity) and are
        // filled through cursors.
        self.rp_s.clear();
        self.rp_s.extend_from_slice(&self.rp);
        let mut pt = std::mem::take(&mut self.pattern_scratch);
        pt.clear();
        pt.extend_from_slice(&self.pattern);
        for v in [&mut self.s_nz_start, &mut self.s_nz_end, &mut self.s_nz_idx, &mut self.s_elim_rows] {
            v.clear();
        }
        self.s_nz_start.resize(n, 0);
        self.s_nz_end.resize(n, 0);
        self.s_nz_idx.resize(n * n, 0);
        self.s_elim_rows.resize(n * n, 0);
        self.s_elim_start.clear();
        self.s_elim_start.resize(n + 1, 0);
        let (mut nz, mut el) = (0, 0);
        for c in 0..n {
            let prow = self.rp_s[c];
            self.s_nz_start[c] = nz;
            for k in c + 1..n {
                if pt[prow * n + k] {
                    self.s_nz_idx[nz] = k;
                    nz += 1;
                }
            }
            self.s_nz_end[c] = nz;
            self.s_elim_start[c] = el;
            for r in c + 1..n {
                let rrow = self.rp_s[r];
                if !pt[rrow * n + c] {
                    continue;
                }
                self.s_elim_rows[el] = rrow;
                el += 1;
                for q in self.s_nz_start[c]..self.s_nz_end[c] {
                    pt[rrow * n + self.s_nz_idx[q]] = true;
                }
            }
        }
        self.s_elim_start[n] = el;
        // The same lists in the form `solve_frozen` reads: offsets resolved, sized once.
        self.p_cols.clear();
        self.p_cols.resize(n, PCol::default());
        self.p_nz.clear();
        self.p_nz.resize(n * n, 0);
        self.p_els.clear();
        self.p_els.resize(n * n, PEl::default());
        self.kept.clear();
        self.kept.resize(n * n, 0.0);
        self.factored = false;
        for c in 0..n {
            let prow = self.rp_s[c];
            let (nz0, nz1) = (self.s_nz_start[c], self.s_nz_end[c]);
            let (el0, el1) = (self.s_elim_start[c], self.s_elim_start[c + 1]);
            self.p_cols[c] = PCol { piv: (prow * n + c) as u32, prow: prow as u32, prow_off: (prow * n) as u32, c: c as u32, nz0: nz0 as u32, nz1: nz1 as u32, el0: el0 as u32, el1: el1 as u32 };
            for q in nz0..nz1 {
                self.p_nz[q] = self.s_nz_idx[q] as u32;
            }
            for e in el0..el1 {
                let rrow = self.s_elim_rows[e];
                self.p_els[e] = PEl { row_off: (rrow * n) as u32, rrow: rrow as u32 };
            }
        }
        self.live.clear();
        self.live.resize(n * n, 0);
        self.kernel = None;
        self.plan_id = 0;
        self.nconst = 0;
        if self.use_prefix && self.inv_pos.len() == n {
            while self.nconst < n && self.const_var[self.inv_pos[self.nconst]] && self.const_row[self.rp_s[self.nconst]] {
                self.nconst += 1;
            }
        }
        self.const_stale = true;
        if let (Some(nz_end), Some(el_end)) = (self.p_cols.last().map(|c| c.nz1 as usize), self.p_cols.last().map(|c| c.el1 as usize)) {
            let col = |c: &PCol| [c.piv, c.prow, c.prow_off, c.c, c.nz0, c.nz1, c.el0, c.el1];
            if let Some((index, k)) = kernels::ALL.iter().enumerate().find(|(_, k)| {
                n == k.n && self.nconst == k.nconst && self.p_cols.iter().map(col).eq(k.cols.iter().copied()) && self.p_nz.get(..nz_end) == Some(k.nz) && self.p_els.get(..el_end).is_some_and(|e| e.iter().map(|e| [e.row_off, e.rrow]).eq(k.els.iter().copied()))
            }) {
                self.kernel = Some(k);
                self.plan_id = index as u64 + 1;
            }
        }
        self.pattern_scratch = pt;
        self.static_ok = true;
    }

    /// Pseudo-transient continuation to the DC operating point: supplies ramped from zero, backward
    /// Euler with growing time steps until the circuit stops moving.
    fn settle(&mut self, sample_rate: f64) -> bool {
        let target = self.node_val.clone();
        self.x.fill(0.0);
        self.node_val.fill(0.0);
        for c in &mut self.caps {
            c.v_prev = 0.0;
            c.i_prev = 0.0;
        }
        for l in &mut self.inds {
            l.phi_prev = 0.0;
            l.v_prev = 0.0;
        }
        for q in &mut self.bjts {
            q.q_prev = 0.0;
            q.iq_prev = 0.0;
        }
        self.dc = false;
        self.gmin = 1e-12;
        let ramp: f64 = 0.05;
        let t_end = 6.0;
        let mut t = 0.0;
        let mut dt = 1e-6;
        let mut guard = 0;
        let mut good = true;
        while t < t_end && guard < 40000 {
            guard += 1;
            let x_prev = self.x.clone();
            let tn = t + dt;
            let sc = (tn / ramp).min(1.0);
            for k in 0..self.node_val.len() {
                self.node_val[k] = target[k] * sc;
            }
            self.sr = 0.5 / dt;
            self.h = dt;
            for c in &mut self.caps {
                c.geq = c.c / dt;
            }
            if !self.newton(60, 1e-8, 1.0) {
                self.x = x_prev;
                dt *= 0.5;
                if dt < 1e-13 {
                    good = false;
                    break;
                }
                continue;
            }
            for i in 0..self.caps.len() {
                let c = self.caps[i];
                self.caps[i].v_prev = self.v(c.a) - self.v(c.b);
                self.caps[i].i_prev = 0.0;
            }
            for i in 0..self.inds.len() {
                let l = self.inds[i];
                self.inds[i].phi_prev = flux(&l, self.x[l.ex]);
                self.inds[i].v_prev = 0.0;
            }
            for i in 0..self.bjts.len() {
                let q = self.bjts[i];
                let (e, _) = exp_lim((if q.m.pnp { -1.0 } else { 1.0 }) * (self.v(q.b) - self.v(q.e)));
                self.bjts[i].q_prev = q.m.tf * q.m.is * (e - 1.0);
                self.bjts[i].iq_prev = 0.0;
            }
            t = tn;
            dt = (dt * 1.4).min(0.02);
        }
        self.node_val = target;
        self.sr = sample_rate;
        self.h = 0.5 / sample_rate;
        for c in &mut self.caps {
            c.geq = 2.0 * c.c * sample_rate;
        }
        good
    }

    /// Column elimination order: greedy minimum degree on the structural pattern of both the DC and
    /// transient Jacobians.
    fn order_columns(&mut self) {
        let n = self.n;
        self.col_pos = (0..n).collect();
        for i in 0..n {
            self.x[i] = 0.1 * (1.7 * i as f64 + 0.3).sin() + 0.4;
        }
        let mut pat = vec![false; n * n];
        for mode in 0..2 {
            self.dc = mode == 0;
            self.assemble();
            for k in 0..n * n {
                if self.jac[k] != 0.0 {
                    pat[k] = true;
                }
            }
        }
        self.dc = false;
        // What a state-dependent stamp writes, probed at two states: an unknown no such stamp
        // touches, in its row or its column, is constant and is ordered first.
        let mut touched = vec![false; n * n];
        for shift in [0.0, 0.07] {
            for i in 0..n {
                self.x[i] = 0.1 * (1.7 * i as f64 + 0.3).sin() + 0.4 + shift * (i % 3) as f64;
            }
            self.f.fill(0.0);
            self.jac.fill(0.0);
            self.const_in_base = true;
            self.stamp_nonlinear();
            self.const_in_base = false;
            for k in 0..n * n {
                touched[k] |= self.jac[k] != 0.0;
            }
        }
        self.const_row = (0..n).map(|r| (0..n).all(|v| !touched[r * n + v])).collect();
        self.const_var = (0..n).map(|v| self.const_row[v] && (0..n).all(|r| !touched[r * n + v])).collect();
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
        for r in 0..n {
            for c in 0..n {
                if r != c && (pat[r * n + c] || pat[c * n + r]) {
                    adj[r].push(c);
                }
            }
        }
        let mut done = vec![false; n];
        let mut order = Vec::with_capacity(n);
        for _ in 0..n {
            let mut best = usize::MAX;
            let mut bd = n + 1;
            let constants_left = self.use_prefix && (0..n).any(|v| !done[v] && self.const_var[v]);
            for v in 0..n {
                if done[v] || (constants_left && !self.const_var[v]) {
                    continue;
                }
                let d = adj[v].iter().filter(|&&w| !done[w]).count();
                if d < bd {
                    bd = d;
                    best = v;
                }
            }
            done[best] = true;
            order.push(best);
            let nb: Vec<usize> = adj[best].iter().copied().filter(|&w| !done[w]).collect();
            for &a in &nb {
                for &b in &nb {
                    if a != b && !adj[a].contains(&b) {
                        adj[a].push(b);
                    }
                }
            }
        }
        for (pos, &v) in order.iter().enumerate() {
            self.col_pos[v] = pos;
        }
        let mut permuted = vec![false; n * n];
        for r in 0..n {
            for v in 0..n {
                if pat[r * n + v] {
                    permuted[r * n + self.col_pos[v]] = true;
                }
            }
        }
        self.pattern = permuted;
        self.changing = vec![false; n * n];
        for r in 0..n {
            for v in 0..n {
                self.changing[r * n + self.col_pos[v]] = touched[r * n + v];
            }
        }
    }

    fn newton(&mut self, max_it: usize, tol: f64, step_lim: f64) -> bool {
        self.last_step = f64::INFINITY;
        for _ in 0..max_it {
            if !self.assemble_and_solve() {
                return false;
            }
            if self.apply_step(tol, step_lim) {
                return true;
            }
        }
        false
    }

    /// After a small enough full step the next correction reuses that step's factors (a chord
    /// step): only the residual is assembled, and the solve is two substitutions.
    fn chord_ready(&self) -> bool {
        self.factored && self.last_step < CHORD_BELOW
    }

    fn assemble_chord(&mut self) {
        self.residual_only = true;
        self.assemble_residual();
        self.residual_only = false;
    }

    fn solve_chord(&mut self) -> bool {
        let solved = match self.kernel {
            Some(k) => (k.solve_chord_single)(&self.jac, &mut self.rhs, &mut self.sol, &self.f, &self.kept),
            None => solve_kept(&self.jac, &mut self.rhs, &mut self.sol, &self.f, &self.p_cols, &self.p_nz, &self.p_els, &self.kept),
        };
        if !solved {
            return false;
        }
        self.take_solution();
        true
    }

    /// One Newton iteration's linear solve, chord or full.
    fn assemble_and_solve(&mut self) -> bool {
        if self.chord_ready() {
            self.assemble_chord();
            self.solve_chord()
        } else {
            self.assemble_current(self.static_ok);
            self.solve_linear()
        }
    }

    /// Applies the correction, limited to `step_lim`; true when the iteration has converged.
    #[inline(always)]
    fn apply_step(&mut self, tol: f64, step_lim: f64) -> bool {
        let mut mx = 0.0f64;
        for k in 0..self.node_unknowns {
            mx = mx.max(self.dx[k].abs());
        }
        let lim = if self.dc { 2.0 } else { step_lim };
        let sc = if mx > lim { lim / mx } else { 1.0 };
        let mut mi = 0.0f64;
        for k in 0..self.n {
            self.x[k] += sc * self.dx[k];
            if k >= self.node_unknowns {
                mi = mi.max(self.dx[k].abs());
            }
        }
        self.last_step = if sc == 1.0 { mx } else { f64::INFINITY };
        sc == 1.0 && mx < tol && mi < tol * 1e-2
    }

    /// `newton` for two solvers at once: each iterates until it converges or fails, as it would
    /// alone, and where both need a solve on the same frozen order the two are done side by side.
    fn newton_pair(a: &mut Solver, b: &mut Solver, max_it: usize, tol: f64, step_lim: f64) -> (bool, bool) {
        #[derive(PartialEq, Clone, Copy)]
        enum State {
            Running,
            Converged,
            Failed,
        }
        let (mut sa, mut sb) = (State::Running, State::Running);
        (a.last_step, b.last_step) = (f64::INFINITY, f64::INFINITY);
        for _ in 0..max_it {
            let (mut solved_a, mut solved_b) = (false, false);
            let same_plan = a.static_ok && b.static_ok && if a.plan_id != 0 && b.plan_id != 0 { a.plan_id == b.plan_id } else { a.n == b.n && a.nconst == b.nconst && a.rp_s == b.rp_s };
            let together = sa == State::Running && sb == State::Running && same_plan;
            if together && a.chord_ready() && b.chord_ready() {
                a.assemble_chord();
                b.assemble_chord();
                let solved = match a.kernel {
                    Some(k) if a.plan_id == b.plan_id => (k.solve_chord_pair)(&a.jac, &mut a.rhs, &mut a.sol, &a.f, &a.kept, &b.jac, &mut b.rhs, &mut b.sol, &b.f, &b.kept),
                    _ => solve_kept_pair(&a.jac, &mut a.rhs, &mut a.sol, &a.f, &a.kept, &b.jac, &mut b.rhs, &mut b.sol, &b.f, &b.kept, &a.p_cols, &a.p_nz, &a.p_els),
                };
                if solved {
                    a.take_solution();
                    b.take_solution();
                    (solved_a, solved_b) = (true, true);
                }
            } else if together && !a.chord_ready() && !b.chord_ready() {
                a.assemble_current(true);
                b.assemble_current(true);
                // Both are on one plan (`rp_s` and `nconst` are equal), so one kernel serves both.
                let solved = match a.kernel {
                    Some(k) if a.plan_id == b.plan_id => (k.solve_pair)(&mut a.jac, &mut a.rhs, &mut a.sol, &a.f, &mut a.kept, &mut b.jac, &mut b.rhs, &mut b.sol, &b.f, &mut b.kept),
                    _ => solve_frozen_pair(&mut a.jac, &mut a.rhs, &mut a.sol, &a.f, &mut a.kept, &mut b.jac, &mut b.rhs, &mut b.sol, &b.f, &mut b.kept, &a.p_cols, &a.p_nz, &a.p_els, a.nconst),
                };
                if solved {
                    (a.factored, b.factored) = (true, true);
                    a.take_solution();
                    b.take_solution();
                    (solved_a, solved_b) = (true, true);
                }
            }
            // Alone: a chord step, a channel whose partner has finished, or a pair that met a bad
            // pivot (the paired solve overwrote both matrices, so each assembles again).
            if !solved_a && sa == State::Running {
                solved_a = a.assemble_and_solve();
                if !solved_a {
                    sa = State::Failed;
                }
            }
            if !solved_b && sb == State::Running {
                solved_b = b.assemble_and_solve();
                if !solved_b {
                    sb = State::Failed;
                }
            }
            if solved_a && a.apply_step(tol, step_lim) {
                sa = State::Converged;
            }
            if solved_b && b.apply_step(tol, step_lim) {
                sb = State::Converged;
            }
            if sa != State::Running && sb != State::Running {
                break;
            }
        }
        (sa == State::Converged, sb == State::Converged)
    }
}

#[cfg(test)]
mod tests {
    extern crate self as openpreamp;

    use super::*;
    use openpreamp::dsp::solver::Solver as PublicSolver;

    #[test]
    fn generated_kernels_match_generic_solves() {
        fn same(a: &[f64], b: &[f64]) {
            assert!(a.iter().map(|x| x.to_bits()).eq(b.iter().map(|x| x.to_bits())));
        }
        for k in &kernels::ALL {
            let cols: Vec<PCol> = k.cols.iter().map(|c| PCol { piv: c[0], prow: c[1], prow_off: c[2], c: c[3], nz0: c[4], nz1: c[5], el0: c[6], el1: c[7] }).collect();
            let els: Vec<PEl> = k.els.iter().map(|e| PEl { row_off: e[0], rrow: e[1] }).collect();
            let mut j: Vec<f64> = (0..(k.n * k.n).next_power_of_two()).map(|i| (i % 23) as f64 * 0.0001).collect();
            for col in &cols { j[col.piv as usize] = 4.0; }
            let f: Vec<f64> = (0..k.n).map(|i| i as f64 * 0.01 - 0.2).collect();
            let len = k.n.next_power_of_two();
            let (mut reference_j, mut generated_j) = (j.clone(), j.clone());
            let (mut rr, mut rg, mut sr, mut sg) = (vec![0.0; len], vec![0.0; len], vec![0.0; len], vec![0.0; len]);
            let (mut kr, mut kg) = (vec![0.001; k.n * k.n], vec![0.001; k.n * k.n]);
            assert!(solve_frozen(&mut reference_j, &mut rr, &mut sr, &f, &cols, k.nz, &els, &mut kr, k.nconst));
            assert!((k.solve_single)(&mut generated_j, &mut rg, &mut sg, &f, &mut kg));
            same(&reference_j, &generated_j);
            same(&rr, &rg);
            same(&sr, &sg);
            same(&kr, &kg);
            let (mut j1, mut j2) = (j.clone(), j.clone());
            let (mut r1, mut r2, mut s1, mut s2) = (vec![0.0; len], vec![0.0; len], vec![0.0; len], vec![0.0; len]);
            let (mut k1, mut k2) = (vec![0.001; k.n * k.n], vec![0.001; k.n * k.n]);
            assert!((k.solve_pair)(&mut j1, &mut r1, &mut s1, &f, &mut k1, &mut j2, &mut r2, &mut s2, &f, &mut k2));
            for (j, r, s, kept) in [(&j1, &r1, &s1, &k1), (&j2, &r2, &s2, &k2)] {
                same(j, &reference_j); same(r, &rr); same(s, &sr); same(kept, &kr);
            }
            assert!(solve_kept(&reference_j, &mut rr, &mut sr, &f, &cols, k.nz, &els, &kr));
            assert!((k.solve_chord_single)(&generated_j, &mut rg, &mut sg, &f, &kg));
            same(&rg, &rr); same(&sg, &sr);
            assert!((k.solve_chord_pair)(&j1, &mut r1, &mut s1, &f, &k1, &j2, &mut r2, &mut s2, &f, &k2));
            for (r, s) in [(&r1, &s1), (&r2, &s2)] { same(r, &rr); same(s, &sr); }
        }
    }

    #[test]
    #[ignore]
    fn print_all_kernel_plans() {
        use super::super::circuits::{AType, Brit, Circuit, Fsf, NType};
        fn collect<C: Circuit + Default>(name: &str) {
            let mut plans = std::collections::BTreeSet::new();
            for rate in [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0, 352800.0, 384000.0, 705600.0, 768000.0] {
                let mut c = C::default();
                assert!(c.prepare(rate));
                c.restore_dc_at(rate);
                plans.insert(c.solver().kernel_plan());
                let mut last = c.solver().rp_s.clone();
                for i in 0..4000 {
                    let amp = if i < 2000 { 0.3 } else { 4.0 };
                    c.process(amp * (i as f64 * 0.13).sin());
                    if c.solver().rp_s != last {
                        last.clone_from(&c.solver().rp_s);
                        plans.insert(c.solver().kernel_plan());
                    }
                }
            }
            for plan in plans { println!("PLAN {name} {plan}"); }
        }
        collect::<NType>("N-Type");
        collect::<Brit>("Brit");
        collect::<Fsf>("FSF");
        collect::<AType>("A-Type");
    }

    /// A diode between two RC ladders: sparse enough that most of the matrix is not `live`.
    fn ladder() -> (Solver, usize, usize) {
        let mut s = Solver::new();
        let vin = s.add_fixed_node(0.0);
        let nodes: Vec<usize> = (0..6).map(|_| s.add_node()).collect();
        s.add_r(vin, nodes[0], 1000.0, false);
        for (i, w) in nodes.windows(2).enumerate() {
            if i == 2 {
                s.add_diode(w[0], w[1], 1e-14, 1.0);
            } else {
                s.add_r(w[0], w[1], 2200.0, false);
            }
        }
        for &n in &nodes {
            s.add_c(n, 0, 1e-8);
            s.add_r(n, 0, 100_000.0, false);
        }
        assert!(s.prepare(48000.0));
        (s, vin, nodes[5])
    }

    fn ladder_with(prefix: bool) -> (Solver, usize, usize) {
        let mut s = Solver::new();
        s.use_prefix = prefix;
        let vin = s.add_fixed_node(0.0);
        let nodes: Vec<usize> = (0..6).map(|_| s.add_node()).collect();
        s.add_r(vin, nodes[0], 1000.0, false);
        for (i, w) in nodes.windows(2).enumerate() {
            if i == 2 {
                s.add_diode(w[0], w[1], 1e-14, 1.0);
            } else {
                s.add_r(w[0], w[1], 2200.0, i == 4);
            }
        }
        for &n in &nodes {
            s.add_c(n, 0, 1e-8);
            s.add_r(n, 0, 100_000.0, false);
        }
        assert!(s.prepare(48000.0));
        (s, vin, nodes[5])
    }

    /// Constant unknowns eliminated once give the answer of the plain elimination (to rounding),
    /// through a change of a variable resistor.
    #[test]
    fn constants_first_solves_the_same_circuit() {
        let ((mut plain, vin, out), (mut first, ..)) = (ladder_with(false), ladder_with(true));
        assert!(plain.static_ok && first.static_ok && plain.nconst == 0 && first.nconst >= 3, "{}", first.nconst);
        for i in 0..3000 {
            let v = 3.0 * (i as f64 * 0.05).sin();
            for s in [&mut plain, &mut first] {
                if i == 1500 {
                    s.set_r(1, 470.0);
                }
                s.set_fixed(vin, v);
                s.step();
            }
            assert!((plain.voltage(out) - first.voltage(out)).abs() < 1e-9, "sample {i}: {} {}", plain.voltage(out), first.voltage(out));
        }
        assert!(plain.voltage(out).abs() > 1e-3);
    }

    /// Two solvers stepped as a pair give what each gives alone, bit for bit, on unlike inputs and
    /// through the moments one of them needs more iterations than the other.
    #[test]
    fn a_pair_steps_as_two_singles() {
        let ((mut a, vin, out), (mut b, ..), (mut pa, ..), (mut pb, ..)) = (ladder(), ladder(), ladder(), ladder());
        for i in 0..4000 {
            let (va, vb) = (3.0 * (i as f64 * 0.05).sin(), if i % 700 < 350 { 0.0 } else { 6.0 * (i as f64 * 0.31).cos() });
            for (s, v) in [(&mut a, va), (&mut b, vb), (&mut pa, va), (&mut pb, vb)] {
                s.set_fixed(vin, v);
            }
            a.step();
            b.step();
            Solver::step_pair(&mut pa, &mut pb);
            assert_eq!((a.voltage(out).to_bits(), b.voltage(out).to_bits()), (pa.voltage(out).to_bits(), pb.voltage(out).to_bits()), "sample {i}");
        }
    }

    fn public_ladder() -> (PublicSolver, usize, usize) {
        let mut s = PublicSolver::new();
        let vin = s.add_fixed_node(0.0);
        let nodes: Vec<usize> = (0..6).map(|_| s.add_node()).collect();
        s.add_r(vin, nodes[0], 1000.0, false);
        for (i, w) in nodes.windows(2).enumerate() {
            if i == 2 {
                s.add_diode(w[0], w[1], 1e-14, 1.0);
            } else {
                s.add_r(w[0], w[1], 2200.0, false);
            }
        }
        for &n in &nodes {
            s.add_c(n, 0, 1e-8);
            s.add_r(n, 0, 100_000.0, false);
        }
        (s, vin, nodes[5])
    }

    #[test]
    fn reprepare_matches_a_fresh_public_solver_bit_for_bit() {
        for (first_rate, second_rate) in [(48000.0, 48000.0), (48000.0, 96000.0), (96000.0, 48000.0)] {
            let (mut repeated, vin, out) = public_ladder();
            let (mut fresh, fresh_vin, fresh_out) = public_ladder();
            assert!(repeated.prepare(first_rate));
            assert!(repeated.prepare(second_rate));
            assert!(fresh.prepare(second_rate));
            for i in 0..1000 {
                let v = 3.0 * (i as f64 * 0.05).sin();
                repeated.set_fixed(vin, v);
                fresh.set_fixed(fresh_vin, v);
                repeated.step();
                fresh.step();
                assert_eq!(
                    repeated.voltage(out).to_bits(),
                    fresh.voltage(fresh_out).to_bits(),
                    "{first_rate} -> {second_rate}, sample {i}: {:?} != {:?}",
                    repeated.voltage(out),
                    fresh.voltage(fresh_out)
                );
            }
        }
    }

    #[test]
    fn topology_addition_then_reprepare_matches_a_fresh_public_solver() {
        let (mut changed, vin, out) = public_ladder();
        let (mut fresh, fresh_vin, fresh_out) = public_ladder();
        assert!(changed.prepare(48000.0));
        changed.add_r(vin, out, 47_000.0, true);
        fresh.add_r(fresh_vin, fresh_out, 47_000.0, true);
        assert!(changed.prepare(96000.0));
        assert!(fresh.prepare(96000.0));
        for i in 0..1000 {
            let v = 3.0 * (i as f64 * 0.05).sin();
            changed.set_fixed(vin, v);
            fresh.set_fixed(fresh_vin, v);
            changed.step();
            fresh.step();
            assert_eq!(changed.voltage(out).to_bits(), fresh.voltage(fresh_out).to_bits(), "sample {i}");
        }
    }
}
