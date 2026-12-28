//! Numerical solution of the block-triangularised system.
//!
//! * Size-1 blocks whose equation is explicit in its unknown (`x = f(...)`)
//!   are evaluated directly — no iteration.
//! * Other blocks are solved with a damped Newton–Raphson method with
//!   backtracking (Armijo) line search on the scaled residual norm, falling
//!   back to Levenberg–Marquardt steps when the Jacobian is singular
//!   (Dennis & Schnabel, *Numerical Methods for Unconstrained Optimization
//!   and Nonlinear Equations*, SIAM 1996, ch. 6; Nocedal & Wright,
//!   *Numerical Optimization*, 2nd ed., Springer 2006, ch. 11).
//! * Jacobians are exact (reverse-mode AD on the tapes, analytic CoolProp
//!   partials).

use crate::compile::Model;
use crate::funcs::ArgKind;
use crate::structure::{analyze_active, EqStatus, Structure, VarStatus};
use crate::tape::{Op, Scratch, VarId};
use crate::units::{Dim, UnitSystem};
use rayon::prelude::*;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct SolveOptions {
    pub max_iter: usize,
    /// Convergence on the scaled residual `|lhs - rhs| / s`, where `s` is the
    /// largest absolute additive term of the equation (1 if that is ~0).
    pub rtol: f64,
    /// Guess for variables without a guess whose kind and dimension give no
    /// better choice (1). See [`auto_start`].
    pub default_guess: f64,
    /// Time allowed, in seconds, for the robust start-up of blocks that
    /// Newton's method cannot solve from their start values (see
    /// [`robust_solve`]), shared by all such blocks of one solve and counted
    /// from the start of the solve (a block reached later gets at least 3 s).
    /// The first Newton runs of each block stop at the same limit. 0 turns
    /// the robust start-up and the limit off.
    #[serde(default = "default_robust_seconds")]
    pub robust_seconds: f64,
    /// Set from another thread to stop the solve: the block being solved
    /// and those after it are reported as not converged.
    #[serde(skip)]
    pub cancel: Option<Arc<AtomicBool>>,
    /// Filled by the solver as it works, for a live display of its state
    /// (block, method, residual and whether it is falling).
    #[serde(skip)]
    pub progress: Option<Progress>,
}

/// Live state of a running solve (see [`SolveOptions::progress`]).
#[derive(Debug, Clone, Default)]
pub struct SolveProgress {
    /// Block being solved (from 1) and the number of blocks.
    pub block: usize,
    pub blocks: usize,
    /// Equations of the block.
    pub size: usize,
    /// What the solver is doing, e.g. "Newton" or "robust start-up: tear
    /// iteration, start 4/64".
    pub stage: String,
    /// Current residual of the method in use (scaled; NaN: none yet).
    pub residual: f64,
    /// Smallest residual of the current stage.
    pub best: f64,
    /// Residual updates since the best one last fell by 1 % or more.
    pub stalled: usize,
    /// Continuation parameter (0 to 1) while a homotopy runs.
    pub lambda: Option<f64>,
    /// Start of the solve, and the time allowed for the robust start-up.
    pub started: Option<Instant>,
    pub limit: f64,
}

impl SolveProgress {
    fn set_stage(&mut self, stage: String) {
        self.stage = stage;
        self.lambda = None;
        self.residual = f64::NAN;
        self.best = f64::INFINITY;
        self.stalled = 0;
    }
    fn set_residual(&mut self, r: f64) {
        self.residual = r;
        if r.is_finite() && r < 0.99 * self.best {
            self.best = r;
            self.stalled = 0;
        } else {
            self.stalled += 1;
        }
    }
    /// The residual is falling: it reached a new low within the last few
    /// updates.
    pub fn falling(&self) -> bool {
        self.best.is_finite() && self.stalled < 5
    }
}

pub type Progress = Arc<std::sync::Mutex<SolveProgress>>;

fn default_robust_seconds() -> f64 {
    15.0
}

impl Default for SolveOptions {
    fn default() -> Self {
        SolveOptions { max_iter: 250, rtol: 1e-10, default_guess: 1.0, robust_seconds: default_robust_seconds(), cancel: None, progress: None }
    }
}

impl SolveOptions {
    pub fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }
    fn report(&self, f: impl FnOnce(&mut SolveProgress)) {
        if let Some(p) = &self.progress {
            if let Ok(mut g) = p.lock() {
                f(&mut g);
            }
        }
    }
    fn stage(&self, stage: impl FnOnce() -> String) {
        self.report(|p| p.set_stage(stage()));
    }
    fn residual(&self, r: f64) {
        self.report(|p| p.set_residual(r));
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BlockReport {
    pub size: usize,
    pub iterations: usize,
    pub residual: f64,
    pub converged: bool,
    pub explicit: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Solution {
    pub x: Vec<f64>,
    /// Which variables hold a computed (or fixed) value.
    pub known: Vec<bool>,
    pub converged: bool,
    pub blocks: Vec<BlockReport>,
    /// Scaled residual of every equation (NaN if not evaluated).
    pub residuals: Vec<f64>,
    pub max_residual: f64,
    pub elapsed_ms: f64,
    pub message: String,
    /// The robust start-up of a block that failed used all the time allowed
    /// ([`SolveOptions::robust_seconds`]): a longer limit may solve it.
    pub out_of_time: bool,
    /// Variables of the first block that failed for which a guess would
    /// help most: those its tearing sweep started from (the rest of the
    /// block follows from them).
    pub guess_hint: Vec<VarId>,
}

/// Precomputed solution plan for a given set of fixed variables. Reusable
/// for many solves (parametric tables, optimisation).
#[derive(Debug, Clone)]
pub struct Plan {
    pub structure: Structure,
    pub fixed: Vec<bool>,
    blocks: Vec<PBlock>,
}

#[derive(Debug, Clone)]
struct PBlock {
    eqs: Vec<u32>,
    vars: Vec<VarId>,
    /// for each eq, position of each eq var in `vars` (or usize::MAX)
    cols: Vec<Vec<usize>>,
    explicit: Option<Explicit>,
    /// Positions in `eqs`: first the equations of arithmetic alone, then
    /// (from `calls` on) those with external functions, such as property
    /// calls, which take nearly all the time (see [`trial_eval`]).
    by_cost: Vec<u32>,
    calls: usize,
}

#[derive(Debug, Clone, Copy)]
struct Explicit {
    /// The unknown is on the lhs (else rhs)
    on_lhs: bool,
}

impl Plan {
    pub fn new(model: &Model, fixed_vars: &[VarId]) -> Plan {
        Plan::with_inactive(model, fixed_vars, &[])
    }

    /// Plan with some variables fixed and some equations disabled (studies
    /// replace e.g. `x = 5` by a value chosen by the optimiser).
    pub fn with_inactive(model: &Model, fixed_vars: &[VarId], inactive_eqs: &[u32]) -> Plan {
        let mut fixed = vec![false; model.vars.len()];
        for &v in fixed_vars {
            fixed[v as usize] = true;
        }
        let mut active = vec![true; model.eqs.len()];
        for &e in inactive_eqs {
            active[e as usize] = false;
        }
        let eq_vars: Vec<&[VarId]> = model.eqs.iter().map(|e| e.vars.as_slice()).collect();
        let structure = analyze_active(model.vars.len(), &eq_vars, &fixed, Some(&active));
        let blocks = structure
            .blocks
            .iter()
            .map(|b| {
                let cols = b.eqs.iter().map(|&e| model.eqs[e as usize].vars.iter().map(|v| b.vars.iter().position(|x| x == v).unwrap_or(usize::MAX)).collect()).collect();
                let explicit = if b.eqs.len() == 1 {
                    let eq = &model.eqs[b.eqs[0] as usize];
                    let v = b.vars[0];
                    let is_var = |n: u32| matches!(eq.tape.ops[n as usize], Op::Var(x) if x == v);
                    if is_var(eq.lhs) && !eq.tape.vars_of(eq.rhs).contains(&v) {
                        Some(Explicit { on_lhs: true })
                    } else if is_var(eq.rhs) && !eq.tape.vars_of(eq.lhs).contains(&v) {
                        Some(Explicit { on_lhs: false })
                    } else {
                        None
                    }
                } else {
                    None
                };
                let external = |i: &u32| model.eqs[b.eqs[*i as usize] as usize].tape.ops.iter().any(|op| matches!(op, Op::Ext(..)));
                let (mut by_cost, ext): (Vec<u32>, Vec<u32>) = (0..b.eqs.len() as u32).partition(|i| !external(i));
                let calls = by_cost.len();
                by_cost.extend(ext);
                PBlock { eqs: b.eqs.clone(), vars: b.vars.clone(), cols, explicit, by_cost, calls }
            })
            .collect();
        Plan { structure, fixed, blocks }
    }
}

/// Where the starting value of a variable comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StartSource {
    /// `$Guess` or the Initial values table.
    Guess,
    /// The last solution (warm start).
    Previous,
    /// Chosen from the variable's kind or dimension ([`auto_start`]).
    Automatic,
}

/// Safe bounds, in model units, for a variable of a given kind. The lower
/// limits are just above zero, so they never exclude a valid state.
pub fn kind_bounds(k: ArgKind, us: &UnitSystem) -> (f64, f64) {
    match k {
        ArgKind::AbsTemp => (us.unit_for(Dim::TEMP).from_si(1e-3), f64::INFINITY),
        ArgKind::AbsPressure => (us.unit_for(Dim::PRESSURE).from_si(1e-6), f64::INFINITY),
        ArgKind::Fraction => (0.0, 1.0),
        ArgKind::Positive => (1e-12, f64::INFINITY),
    }
}

/// Automatic starting value of a variable without a guess, in model units:
/// 25 °C for temperatures, 1 bar for pressures, 0.5 for a quality and
/// `default_guess` (1) otherwise. Only blocks solved by Newton's method use
/// it; a variable computed explicitly does not need a start value.
pub fn auto_start(model: &Model, v: VarId, opts: &SolveOptions) -> f64 {
    let us = &model.unit_system;
    let kind = model.var_kinds.get(v as usize).copied().flatten();
    let dim = model.var_dim(v);
    match (kind, dim) {
        (Some(ArgKind::Fraction), _) => 0.5,
        (Some(ArgKind::AbsTemp), _) | (_, Some(Dim::TEMP)) => us.unit_for(Dim::TEMP).from_si(298.15),
        (Some(ArgKind::AbsPressure), _) | (_, Some(Dim::PRESSURE)) => us.unit_for(Dim::PRESSURE).from_si(1e5),
        _ => opts.default_guess,
    }
}

/// Initial values: guesses, then automatic values ([`auto_start`]).
pub fn initial_values(model: &Model, opts: &SolveOptions) -> Vec<f64> {
    let mut x: Vec<f64> = (0..model.vars.len()).map(|v| auto_start(model, v as VarId, opts)).collect();
    for (v, g) in &model.guesses {
        x[*v as usize] = *g;
    }
    x
}

/// Initial values with a warm start: guesses first, then the previous
/// solution (finite entries of `warm`, indexed like the variables), then
/// automatic values. Returns the values and their sources.
pub fn start_values(model: &Model, opts: &SolveOptions, warm: Option<&[f64]>) -> (Vec<f64>, Vec<StartSource>) {
    let mut x = initial_values(model, opts);
    let mut src = vec![StartSource::Automatic; x.len()];
    if let Some(w) = warm {
        for (i, v) in w.iter().enumerate().take(x.len()) {
            if v.is_finite() {
                x[i] = *v;
                src[i] = StartSource::Previous;
            }
        }
    }
    for (v, g) in &model.guesses {
        x[*v as usize] = *g;
        src[*v as usize] = StartSource::Guess;
    }
    (x, src)
}

#[inline]
fn scale_of(sc: &Scratch, terms: &[u32]) -> f64 {
    let mut s = 0.0f64;
    for &t in terms {
        s = s.max(Scratch_val(sc, t).abs());
    }
    if s > 1e-12 && s.is_finite() {
        s
    } else {
        1.0
    }
}

struct Ctx<'a> {
    model: &'a Model,
    sc: Scratch,
    grad: Vec<f64>,
    /// Newton on the equations as written instead of the form with the
    /// denominators cleared (fallback when that form has a spurious root).
    natural: bool,
    /// Roots of the current block to steer away from (deflation): the
    /// residuals are multiplied by Π (1/‖(x - r)/s‖² + 1) (Farrell,
    /// Birkisson & Funke, SIAM J. Sci. Comput. 37 (2015) A2026-A2045).
    deflate: Vec<(Vec<f64>, Vec<f64>)>,
    /// End of the time allowed for the robust start-up, set when it is
    /// first needed in this solve ([`SolveOptions::robust_seconds`]).
    deadline: Option<Instant>,
    /// Start of the solve.
    t0: Instant,
    /// Variables torn by the first tearing sweep of the last robust
    /// start-up: given start values, the rest of the block follows from them.
    tears: Vec<VarId>,
    /// The last block's robust start-up ended on the time limit.
    timed_out: bool,
    /// Inside [`robust_solve`]: the deadline applies.
    robust: bool,
    /// End of the time allowed for the current short Newton run, so that a
    /// block whose equations are costly to evaluate (e.g. an exchanger with
    /// an interior pinch search) reaches the robust start-up quickly.
    short_until: Option<Instant>,
    /// Mean time (s) of one equation with external functions in the last
    /// group evaluated by [`trial_eval`].
    call_time: f64,
}

impl<'a> Ctx<'a> {
    fn new(model: &'a Model) -> Ctx<'a> {
        Ctx {
            model,
            sc: Scratch::default(),
            grad: Vec::new(),
            natural: false,
            deflate: Vec::new(),
            deadline: None,
            robust: false,
            t0: Instant::now(),
            tears: Vec::new(),
            timed_out: false,
            short_until: None,
            call_time: 0.0,
        }
    }
    /// Whether the current iteration must stop: the user cancelled, or the
    /// solve ran out of time (the robust start-up's deadline, or the limit of
    /// a Newton run, `short_until`).
    fn stop(&self, opts: &SolveOptions) -> bool {
        opts.cancelled() || (self.robust && self.deadline.is_some_and(|d| Instant::now() >= d)) || self.short_until.is_some_and(|d| Instant::now() >= d)
    }
    /// scaled residual of equation e
    fn resid(&mut self, e: u32, x: &[f64]) -> Option<f64> {
        let eq = &self.model.eqs[e as usize];
        let r = eq.tape.eval(eq.root, x, &mut self.sc).ok()?;
        let v = r / scale_of(&self.sc, &eq.terms);
        v.is_finite().then_some(v)
    }
}

#[allow(non_snake_case)]
#[inline]
fn Scratch_val(s: &Scratch, n: u32) -> f64 {
    crate::tape::Tape::node_value(s, n)
}

/// The blocks of a plan that do not depend on the variables a study varies,
/// solved once and reused in every evaluation ([`solve_common`]).
#[derive(Debug, Clone, Default)]
pub struct Common {
    /// Report of each solved block (`None`: solved in every evaluation).
    blocks: Vec<Option<BlockReport>>,
    values: Vec<(VarId, f64)>,
    /// Scaled residual of the equations of the solved blocks.
    residuals: Vec<Option<f64>>,
    warnings: Vec<String>,
}

impl Common {
    /// Number of blocks solved.
    pub fn len(&self) -> usize {
        self.blocks.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Whether block `k` of the plan is one of them.
    pub fn has(&self, k: usize) -> bool {
        self.blocks[k].is_some()
    }
}

/// Solve the blocks of `plan` that do not depend on `inputs`, directly or
/// through other blocks, from the start values `x`. A block that does not
/// converge is left, with those that depend on it, to each evaluation, which
/// may start it from other values.
pub fn solve_common(model: &Model, plan: &Plan, inputs: &[VarId], x: &[f64], opts: &SolveOptions) -> Common {
    let mut out = Common { blocks: vec![None; plan.blocks.len()], residuals: vec![None; model.eqs.len()], ..Default::default() };
    let mut x = x.to_vec();
    let mut varies = vec![false; model.vars.len()];
    inputs.iter().for_each(|v| varies[*v as usize] = true);
    let mut known = plan.fixed.clone();
    let mut ctx = Ctx::new(model);
    crate::funcs::take_warnings();
    for (bi, b) in plan.blocks.iter().enumerate() {
        let depends = b.eqs.iter().any(|e| model.eqs[*e as usize].vars.iter().any(|v| varies[*v as usize]));
        if !depends && !opts.cancelled() {
            clamp_start(model, b, &mut x);
            ctx.tears.clear();
            ctx.timed_out = false;
            let rep = match b.explicit {
                Some(ex) => solve_explicit(&mut ctx, b, ex, &mut x),
                None => solve_block(&mut ctx, b, &mut x, opts, &known),
            };
            // only the warnings at the solution count
            crate::funcs::take_warnings();
            let res: Option<Vec<f64>> = if rep.converged { b.eqs.iter().map(|e| ctx.resid(*e, &x)).collect() } else { None };
            if let Some(res) = res {
                for w in crate::funcs::take_warnings() {
                    if !out.warnings.contains(&w) {
                        out.warnings.push(w);
                    }
                }
                for (e, r) in b.eqs.iter().zip(res) {
                    out.residuals[*e as usize] = Some(r);
                }
                for v in &b.vars {
                    known[*v as usize] = true;
                    out.values.push((*v, x[*v as usize]));
                }
                out.blocks[bi] = Some(rep);
                continue;
            }
        }
        b.vars.iter().for_each(|v| varies[*v as usize] = true);
    }
    crate::funcs::take_warnings();
    out
}

/// Bring the start values of a block's unknowns within their bounds.
fn clamp_start(model: &Model, b: &PBlock, x: &mut [f64]) {
    for &v in &b.vars {
        if let Some((lo, hi)) = model.bounds.get(&v) {
            x[v as usize] = x[v as usize].clamp(*lo, *hi);
        }
    }
}

/// Solve the model with a plan. `x` holds fixed values and initial guesses
/// on entry and the solution on exit.
pub fn solve_with_plan(model: &Model, plan: &Plan, x: &mut [f64], opts: &SolveOptions) -> Solution {
    solve_with_common(model, plan, None, x, opts)
}

/// [`solve_with_plan`] with some blocks solved before ([`solve_common`],
/// with the same model and plan).
pub fn solve_with_common(model: &Model, plan: &Plan, common: Option<&Common>, x: &mut [f64], opts: &SolveOptions) -> Solution {
    let mut ctx = Ctx::new(model);
    let t0 = ctx.t0;
    for (v, val) in common.iter().flat_map(|c| &c.values) {
        x[*v as usize] = *val;
    }
    let mut reports = Vec::with_capacity(plan.blocks.len());
    let mut known = plan.fixed.clone();
    let mut converged = true;
    let mut first_fail: Option<String> = None;
    let mut guess_hint: Vec<VarId> = Vec::new();
    let mut out_of_time = false;
    for (bi, b) in plan.blocks.iter().enumerate() {
        if opts.cancelled() {
            converged = false;
            first_fail.get_or_insert_with(|| "stopped by the user".into());
            reports.push(BlockReport {
                size: b.vars.len(),
                iterations: 0,
                residual: f64::NAN,
                converged: false,
                explicit: b.explicit.is_some(),
                message: Some("stopped by the user".into()),
            });
            continue;
        }
        if let Some(rep) = common.and_then(|c| c.blocks[bi].as_ref()) {
            b.vars.iter().for_each(|v| known[*v as usize] = true);
            reports.push(rep.clone());
            continue;
        }
        clamp_start(model, b, x);
        ctx.tears.clear();
        ctx.timed_out = false;
        if b.explicit.is_none() {
            opts.report(|p| {
                p.block = bi + 1;
                p.blocks = plan.blocks.len();
                p.size = b.vars.len();
                p.started.get_or_insert(t0);
                p.limit = opts.robust_seconds;
                p.set_stage("Newton".into());
            });
        }
        // a block that uses a variable of an earlier block that failed: its
        // values mean nothing, and iterating on it would only take time
        let inputs_known = b.eqs.iter().zip(&b.cols).all(|(&e, cols)| model.eqs[e as usize].vars.iter().zip(cols).all(|(&v, &c)| c != usize::MAX || known[v as usize]));
        let mut rep = match b.explicit {
            Some(ex) => solve_explicit(&mut ctx, b, ex, x),
            None if inputs_known => solve_block(&mut ctx, b, x, opts, &known),
            None => BlockReport { size: b.vars.len(), iterations: 0, residual: f64::NAN, converged: false, explicit: false, message: None },
        };
        if !inputs_known {
            rep.converged = false;
            rep.message = Some("depends on variables that were not solved".into());
        }
        if rep.converged {
            for &v in &b.vars {
                known[v as usize] = true;
            }
        } else {
            converged = false;
            if first_fail.is_none() {
                let names: Vec<&str> = b.vars.iter().take(6).map(|v| model.vars[*v as usize].display.as_str()).collect();
                let mut f = format!(
                    "block {} ({} eq.) did not converge for {}{}: {}",
                    bi + 1,
                    b.vars.len(),
                    names.join(", "),
                    if b.vars.len() > 6 { ", ..." } else { "" },
                    rep.message.clone().unwrap_or_default()
                );
                if b.explicit.is_none() && !opts.cancelled() {
                    // the variables the block's equations can be solved
                    // from one at a time: the guesses that help most
                    guess_hint = ctx.tears.iter().copied().filter(|v| !model.guesses.contains_key(v)).collect();
                    if guess_hint.is_empty() {
                        f.push_str(". Initial values for the unknowns of this block may help");
                    } else {
                        let hint: Vec<&str> = guess_hint.iter().map(|v| model.vars[*v as usize].display.as_str()).collect();
                        f.push_str(&format!(
                            ". Initial values for any unknown of this block help; the most effective are {}: the rest of the block follows from them",
                            hint.join(", ")
                        ));
                    }
                    if ctx.timed_out {
                        out_of_time = true;
                        f.push_str(&format!(". The robust start-up stopped at the time limit ({} s): a longer limit (Solve menu) may find the solution", opts.robust_seconds));
                    }
                }
                first_fail = Some(f);
            }
        }
        reports.push(rep);
    }
    // residuals of all evaluable equations; `Call Warning` messages of the
    // functions at the solution
    crate::funcs::take_warnings();
    let mut residuals = vec![f64::NAN; model.eqs.len()];
    let mut max_res: f64 = 0.0;
    for (e, eq) in model.eqs.iter().enumerate() {
        if matches!(plan.structure.eq_status[e], EqStatus::UnderDetermined | EqStatus::Inactive) {
            continue;
        }
        if eq.vars.iter().all(|v| known[*v as usize]) {
            let r = match common.and_then(|c| c.residuals[e]) {
                Some(r) => r,
                None => ctx.resid(e as u32, x).unwrap_or(f64::NAN),
            };
            residuals[e] = r;
            if r.is_nan() || r.abs() > max_res {
                max_res = if r.is_nan() { f64::INFINITY } else { r.abs() };
            }
        }
    }
    let mut msg = String::new();
    let s = &plan.structure;
    if first_fail.is_none() && !max_res.is_finite() {
        // a computed equation that cannot be evaluated at the solution
        converged = false;
        let bad = residuals.iter().position(|r| r.is_nan()).map(|e| model.eqs[e].label.clone()).unwrap_or_default();
        first_fail = Some(format!("an equation cannot be evaluated at the solution: {bad}"));
    }
    if let Some(f) = first_fail {
        msg = f;
    } else if s.dof > 0 {
        msg = format!("{} degree(s) of freedom left: {} variable(s) are not determined", s.dof, s.count(VarStatus::UnderDetermined));
    } else if !s.redundant.is_empty() {
        let bad = s.redundant.iter().filter(|e| residuals[**e as usize].abs() > opts.rtol.sqrt()).count();
        msg = if bad > 0 {
            converged = false;
            format!("{} equation(s) more than unknowns; {} of them are not satisfied", s.redundant.len(), bad)
        } else {
            format!("{} redundant equation(s) (consistent)", s.redundant.len())
        };
    }
    if converged && msg.is_empty() {
        msg = format!("Solved {} equations in {} blocks, max residual {:.2e}", model.eqs.len(), plan.blocks.len(), max_res);
    }
    let mut warnings = common.map(|c| c.warnings.clone()).unwrap_or_default();
    for w in crate::funcs::take_warnings() {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    for w in warnings {
        msg.push_str(&format!("\nWarning: {w}"));
    }
    Solution {
        x: x.to_vec(),
        known,
        converged: converged && s.dof == 0,
        blocks: reports,
        residuals,
        max_residual: max_res,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1e3,
        message: msg,
        out_of_time,
        guess_hint,
    }
}

/// Convenience: analyse and solve with default guesses.
pub fn solve(model: &Model, opts: &SolveOptions) -> (Plan, Solution) {
    let plan = Plan::new(model, &[]);
    let mut x = initial_values(model, opts);
    let sol = solve_with_plan(model, &plan, &mut x, opts);
    (plan, sol)
}

/// Start point for the retry of a block: evaluate the block's definitions
/// (`v = expression without v`) in turn from the current values, so that
/// e.g. temperature differences follow from guessed temperatures.
fn presweep(ctx: &mut Ctx, b: &PBlock, x: &mut [f64]) {
    for _ in 0..2 {
        for &e in &b.eqs {
            let eq = &ctx.model.eqs[e as usize];
            for (side, other) in [(eq.lhs, eq.rhs), (eq.rhs, eq.lhs)] {
                if let Op::Var(v) = eq.tape.ops[side as usize] {
                    if b.vars.contains(&v) && !eq.tape.vars_of(other).contains(&v) {
                        if let Ok(val) = eq.tape.eval(other, x, &mut ctx.sc) {
                            if val.is_finite() {
                                let (lo, hi) = ctx.model.bounds.get(&v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
                                x[v as usize] = val.clamp(lo, hi);
                            }
                        }
                        break;
                    }
                }
            }
        }
    }
}

/// Solve a Newton block (§5.2 of docs/HOW_IT_WORKS.md): Newton on the
/// Newton form, then on the equations as written; if both fail, the robust
/// start-up ([`robust_solve`]) and, last, full-length Newton runs, within the
/// time allowed by [`SolveOptions::robust_seconds`]. With the robust
/// start-up on, the first two Newton runs are kept short (a block that
/// Newton solves from its start values converges in a few iterations), so
/// that a block that cannot be solved from there reaches the robust start-up
/// quickly.
fn solve_block(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], opts: &SolveOptions, known: &[bool]) -> BlockReport {
    let get = |x: &[f64]| -> Vec<f64> { b.vars.iter().map(|v| x[*v as usize]).collect() };
    let put = |x: &mut [f64], vals: &[f64]| {
        for (k, v) in b.vars.iter().enumerate() {
            x[*v as usize] = vals[k];
        }
    };
    let robust_on = opts.robust_seconds > 0.0;
    let short = if robust_on { SolveOptions { max_iter: opts.max_iter.min(SHORT_NEWTON), ..opts.clone() } } else { opts.clone() };
    // the robust start-up builds its own consistent start from the
    // automatic values; the fluid-aware start serves the direct Newton runs
    let auto0 = get(x);
    fluid_start(ctx, b, x, opts, known);
    let start = get(x);
    ctx.natural = false;
    // the short Newton runs stop at the solve's time limit too, so that a
    // block whose iterations are slow (e.g. functions with loops) cannot
    // hold an unsolvable model far beyond it; a block reached late still
    // gets a short allowance, as in the robust start-up
    let limit = robust_on.then(|| {
        let budget = Duration::from_secs_f64(opts.robust_seconds);
        (ctx.t0 + budget).max(Instant::now() + budget.min(Duration::from_secs(3)))
    });
    ctx.short_until = limit;
    let rep = newton(ctx, b, x, &short);
    ctx.short_until = None;
    if rep.converged {
        return rep;
    }
    // clearing denominators adds roots where a denominator is zero (e.g.
    // ln(dT1/dT2) = 0 in an LMTD); retry the block on the equations as
    // written from the same start
    let first = get(x);
    let natural = |ctx: &mut Ctx, x: &mut [f64], o: &SolveOptions| -> BlockReport {
        put(x, &start);
        presweep(ctx, b, x);
        ctx.natural = true;
        let rep = newton(ctx, b, x, o);
        ctx.natural = false;
        rep
    };
    // the natural form runs only after the usual form has failed: when its
    // iterations are slow, it gets a bounded share of the time before the
    // robust start-up
    // (only when the usual form could not even start, i.e. the start
    // values are far from a solution; a block that Newton started on keeps
    // its natural-form run whole)
    ctx.short_until = limit;
    if robust_on && rep.iterations == 0 {
        let cap = Instant::now() + Duration::from_secs_f64((opts.robust_seconds * 0.05).max(0.5));
        ctx.short_until = limit.map(|l| l.min(cap));
    }
    opts.stage(|| "Newton (equations as written)".into());
    let rep2 = natural(ctx, x, &short);
    ctx.short_until = None;
    if rep2.converged {
        return rep2;
    }
    let out_of_time = |ctx: &Ctx| opts.cancelled() || ctx.deadline.is_some_and(|d| Instant::now() >= d);
    if robust_on && !out_of_time(ctx) {
        // the time allowed counts from the start of the solve, so that a
        // model that cannot be solved fails within about that time; a block
        // reached late still gets a short allowance
        let (t0, budget) = (ctx.t0, Duration::from_secs_f64(opts.robust_seconds));
        ctx.deadline.get_or_insert_with(|| (t0 + budget).max(Instant::now() + budget.min(Duration::from_secs(3))));
        ctx.robust = true;
        // robust start: a consistent start point from the block's own
        // equations (tearing sweep), Newton, then continuation
        put(x, &auto0);
        let rep3 = robust_solve(ctx, b, x, opts, known);
        if rep3.converged {
            ctx.robust = false;
            return rep3;
        }
        // last resort: the full-length Newton runs, in the time left
        if short.max_iter < opts.max_iter {
            for form in 0..2 {
                if out_of_time(ctx) {
                    break;
                }
                opts.stage(|| "Newton, full length".into());
                let rep4 = if form == 0 {
                    put(x, &start);
                    ctx.natural = false;
                    newton(ctx, b, x, opts)
                } else {
                    natural(ctx, x, opts)
                };
                if rep4.converged {
                    ctx.robust = false;
                    return rep4;
                }
            }
        }
        ctx.robust = false;
        put(x, &first);
        ctx.timed_out = !opts.cancelled() && out_of_time(ctx);
        let base = rep.message.clone().unwrap_or_default();
        let msg = if opts.cancelled() {
            format!("{base}; stopped by the user")
        } else if ctx.timed_out {
            base // the time limit is reported with the solve's message
        } else {
            format!("{base}; robust start-up: {}", rep3.message.clone().unwrap_or_default())
        };
        return BlockReport { message: Some(msg), ..rep };
    }
    put(x, &first);
    rep
}

/// Fluid-aware start values for the unknowns of a block that still have
/// their automatic start ([`auto_start`]), such as an enthalpy at 1 J/kg,
/// where the fluid's properties cannot be evaluated:
/// 1. an input of a property call whose output has a value, e.g. h in
///    `T = temperature(CO2, P=p, h=h)` with T set, takes the value that makes
///    the call consistent (h from T and P; [`invert_eq`]);
/// 2. otherwise an input of a property call whose other input is a set
///    pressure, e.g. h in `s = entropy(Water, P=p, h=h)`, takes its value at
///    that pressure and the temperature of the states nearby (25 °C if none).
/// Repeated while it sets values, so that they propagate through the block.
fn fluid_start(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], opts: &SolveOptions, known: &[bool]) {
    let model = ctx.model;
    let mut auto: Vec<bool> = b.vars.iter().map(|&v| !model.guesses.contains_key(&v) && x[v as usize] == auto_start(model, v, opts)).collect();
    if !auto.iter().any(|a| *a) {
        return;
    }
    let pos = |v: VarId| b.vars.iter().position(|w| *w == v);
    for pass in 0..6 {
        let mut changed = false;
        for (i, &e) in b.eqs.iter().enumerate() {
            for k in 0..b.vars.len() {
                let v = b.vars[k];
                if !auto[k] || !b.cols[i].contains(&k) {
                    continue;
                }
                let is_set = |u: VarId| known[u as usize] || pos(u).is_some_and(|p| !auto[p]);
                let val = match prop_input(model, e, v) {
                    Some((out, f, ka, args)) => {
                        let vals: Option<Vec<f64>> =
                            args.iter().enumerate().map(|(j, &n)| if j == ka { Some(f64::NAN) } else { model.eqs[e as usize].tape.eval(n, x, &mut ctx.sc).ok() }).collect();
                        let others_set = args.iter().enumerate().all(|(j, &n)| j == ka || model.eqs[e as usize].tape.vars_of(n).iter().all(|u| is_set(*u)));
                        match (vals, others_set) {
                            (Some(vals), true) if is_set(out) => f.invert(ka, &vals, x[out as usize]),
                            (Some(vals), true) if pass >= 2 => {
                                let t = neighbour_temperature(model, v, x, is_set).unwrap_or(298.15);
                                f.state_start(ka, &vals, t)
                            }
                            _ => None,
                        }
                    }
                    None => None,
                };
                if let Some(val) = val {
                    let (lo, hi) = model.bounds.get(&v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
                    x[v as usize] = val.clamp(lo, hi);
                    auto[k] = false;
                    changed = true;
                }
            }
        }
        if !changed && pass >= 2 {
            break;
        }
    }
}

/// For an equation `u = f(args)` with `f` external and `v` a direct
/// argument: (u, f, position of v, argument nodes).
fn prop_input(model: &Model, e: u32, v: VarId) -> Option<(VarId, std::sync::Arc<dyn crate::funcs::ExtFn>, usize, Vec<u32>)> {
    let eq = &model.eqs[e as usize];
    let t = &eq.tape;
    for (side, other) in [(eq.lhs, eq.rhs), (eq.rhs, eq.lhs)] {
        let Op::Var(u) = t.ops[side as usize] else { continue };
        if u == v {
            continue;
        }
        let Op::Ext(f, st, l) = &t.ops[other as usize] else { continue };
        let args: Vec<u32> = t.args[*st as usize..(*st + *l) as usize].to_vec();
        let k = args.iter().position(|&n| matches!(t.ops[n as usize], Op::Var(w) if w == v))?;
        return Some((u, f.clone(), k, args));
    }
    None
}

/// Mean absolute temperature (K) of the set states within two equations of
/// `v`, if any.
fn neighbour_temperature(model: &Model, v: VarId, x: &[f64], is_set: impl Fn(VarId) -> bool) -> Option<f64> {
    let mut vals = Vec::new();
    let mut front = vec![v];
    let mut seen = vec![false; model.vars.len()];
    seen[v as usize] = true;
    for _ in 0..2 {
        let mut next = Vec::new();
        for &u in &front {
            for eq in &model.eqs {
                if !eq.vars.contains(&u) {
                    continue;
                }
                for &w in &eq.vars {
                    if !seen[w as usize] {
                        seen[w as usize] = true;
                        next.push(w);
                        if is_set(w) && state_dim(model, w) == Some(Dim::TEMP) && x[w as usize].is_finite() {
                            vals.push(model.unit_system.unit_for(Dim::TEMP).to_si(x[w as usize]));
                        }
                    }
                }
            }
        }
        if !vals.is_empty() {
            break;
        }
        front = next;
    }
    (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64)
}

/// Newton iterations allowed before a block goes to the robust start-up.
const SHORT_NEWTON: usize = 60;

/// Robust solution of a block whose Newton iteration failed from the given
/// start (typically automatic start values: 25 °C, 1 bar and 1 for every
/// other quantity, which leave e.g. enthalpies outside the range of the fluid).
///
/// Up to [`ROBUST_STARTS`] start points are built (step 1) and tried with
/// Newton (step 2, short runs); continuation (step 3) is then tried from
/// each of them in turn. It stops when the time allowed by
/// [`SolveOptions::robust_seconds`] is over or the solve is cancelled.
///
/// 1. *Consistent start by tearing* ([`tearing_sweep`]): the block's
///    equations are solved one at a time for their single unassigned
///    unknown, in causal order, from a few torn variables. Tears are chosen
///    among the variables whose start value is meaningful (user guesses,
///    temperatures, pressures, fractions), so that derived quantities
///    (enthalpies, entropies, flows, duties) follow from them. A torn
///    temperature or pressure starts from the mean of the absolute states
///    near it in the equation graph (first start) or from a Halton sample of
///    the range of the states already known (later starts). The sweep
///    visits equations and unknowns in an order independent of the script
///    ([`canonical_order`]); the later starts are tried from the smallest
///    leftover residual up.
/// 2. Newton's method from that point.
/// 3. A Newton homotopy `F(x) - (1 - λ) F(x₀)`, then a fixed-point homotopy
///    `λ F(x) + (1 - λ)(x - x₀)`, each followed from λ = 0 to 1 by
///    pseudo-arclength continuation ([`homotopy`]; Allgower & Georg,
///    *Introduction to Numerical Continuation Methods*, SIAM 2003; Wayburn &
///    Seader, Comput. Chem. Eng. 11 (1987) 7-25).
///
/// A converged point is accepted only if it is a regular root ([`pivot_ratio`]).
/// A singular one (e.g. the zero-flow solution of a cycle) is deflated
/// ([`deflate`]) and the same start is tried again; if no regular root is
/// found, the block is reported as not converged.
fn robust_solve(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], opts: &SolveOptions, known: &[bool]) -> BlockReport {
    let n = b.vars.len();
    ctx.tears.clear();
    let start: Vec<f64> = b.vars.iter().map(|v| x[*v as usize]).collect();
    let span = state_span(ctx.model, x, known);
    let get = |x: &[f64]| -> Vec<f64> { b.vars.iter().map(|v| x[*v as usize]).collect() };
    let put = |x: &mut [f64], vals: &[f64]| {
        for (k, v) in b.vars.iter().enumerate() {
            x[*v as usize] = vals[k];
        }
    };
    // Newton from a sweep start rarely needs many iterations: a short run
    // leaves time for the other starts
    let quick = SolveOptions { max_iter: opts.max_iter.min(60), ..opts.clone() };
    let mut last = None;
    // singular roots found so far: kept aside and deflated in the following
    // solves
    let mut singular: Vec<BlockReport> = Vec::new();
    // a converged point: Some(true) if regular, Some(false) if singular (it
    // is then deflated and the same start is tried again), None otherwise
    let mut check = |ctx: &mut Ctx, x: &mut [f64], rep: BlockReport, last: &mut Option<BlockReport>| -> Option<bool> {
        if !rep.converged {
            *last = Some(rep);
            return None;
        }
        if pivot_ratio(ctx, b, x) > SINGULAR_RATIO {
            *last = Some(rep);
            return Some(true);
        }
        let root = get(x);
        let scale: Vec<f64> = root.iter().map(|v| v.abs().max(1.0)).collect();
        ctx.deflate.push((root, scale));
        singular.push(rep);
        Some(false)
    };
    // 1. consistent starts by tearing. Each is first improved by Newton on
    // the tears alone (cheap: a few unknowns, every iterate consistent),
    // so many starts can be tried; a start whose tear iteration converges
    // is polished by Newton on the whole block.
    //
    // The first start takes its tears from the values nearby; the others
    // sample the range of the known states. When the first fails, the
    // samples are screened (one sweep each, far cheaper than a tear
    // iteration) and iterated from the smallest leftover residual up, so
    // that the time goes to the starts nearest a solution rather than to
    // the first ones of the sequence.
    // (leftover residual norm, attempt, start point, causal order)
    let mut cands: Vec<(f64, usize, Vec<f64>, SweepOrder)> = Vec::new();
    {
        put(x, &start);
        let mut order = SweepOrder::default();
        tearing_sweep(ctx, b, x, known, 0, &span, &mut order);
        cands.push((0.0, 0, get(x), order));
    }
    let mut screened = false;
    let mut done = false;
    let mut ci = 0;
    'tears: loop {
        if ctx.stop(opts) {
            break;
        }
        if ci == cands.len() {
            if screened {
                break;
            }
            screened = true;
            for attempt in 1..TEAR_STARTS {
                if ctx.stop(opts) {
                    break;
                }
                opts.stage(|| format!("robust start-up: screening start {}/{TEAR_STARTS}", attempt + 1));
                put(x, &start);
                let mut order = SweepOrder::default();
                if tearing_sweep(ctx, b, x, known, attempt, &span, &mut order) == 0 {
                    break; // nothing to vary: further starts would repeat the first
                }
                let f = left_residuals(ctx, b, x, &order).map(|g| norm2(&g)).filter(|f| f.is_finite()).unwrap_or(f64::INFINITY);
                cands.push((f, attempt, get(x), order));
            }
            cands[1..].sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
            continue;
        }
        let (f, attempt, x0, order) = cands[ci].clone();
        ci += 1;
        if !f.is_finite() {
            break; // the remaining samples cannot be evaluated
        }
        put(x, &x0);
        opts.stage(|| format!("robust start-up: tear iteration on {} unknowns, start {ci}/{}", order.tears.len(), if screened { cands.len() } else { TEAR_STARTS }));
        let solved = tear_newton(ctx, b, x, &order, opts)
            || (attempt == 0 && {
                opts.stage(|| "robust start-up: scan of the tear range".into());
                tear_bracket(ctx, b, x, &order, &span, opts)
            });
        if !solved {
            continue;
        }
        let x0 = get(x);
        for _pass in 0..2 {
            put(x, &x0);
            ctx.natural = false;
            let rep = newton(ctx, b, x, &quick);
            match check(ctx, x, rep, &mut last) {
                Some(true) => {
                    done = true;
                    break 'tears;
                }
                Some(false) => continue,
                None => break,
            }
        }
    }
    let starts: Vec<Vec<f64>> = cands.iter().take(ROBUST_STARTS).map(|c| c.2.clone()).collect();
    // 2. Newton on the whole block from the sweep starts
    if !done {
        'starts: for (si, x0) in starts.iter().enumerate() {
            opts.stage(|| format!("robust start-up: Newton from start {}/{}", si + 1, starts.len()));
            for _pass in 0..2 {
                if ctx.stop(opts) {
                    break 'starts;
                }
                put(x, x0);
                ctx.natural = false;
                let rep = newton(ctx, b, x, &quick);
                match check(ctx, x, rep, &mut last) {
                    Some(true) => {
                        done = true;
                        break 'starts;
                    }
                    Some(false) => continue, // deflated: once more from the same start
                    None => break,
                }
            }
        }
    }
    // 3. continuation from the same starts
    if !done {
        'paths: for (si, x0) in starts.iter().enumerate() {
            for fixed_point in [false, true] {
                opts.stage(|| format!("robust start-up: continuation ({} homotopy) from start {}/{}", if fixed_point { "fixed-point" } else { "Newton" }, si + 1, starts.len()));
                for _pass in 0..2 {
                    if ctx.stop(opts) {
                        break 'paths;
                    }
                    put(x, x0);
                    ctx.natural = false;
                    let rep = homotopy(ctx, b, x, opts, fixed_point);
                    match check(ctx, x, rep, &mut last) {
                        Some(true) => {
                            done = true;
                            break 'paths;
                        }
                        Some(false) => continue,
                        None => break,
                    }
                }
            }
        }
    }
    ctx.deflate.clear();
    if done {
        return last.expect("converged report");
    }
    if let Some(rep) = singular.into_iter().next() {
        return BlockReport { converged: false, message: Some("found only a singular solution (e.g. zero flow, where the stream states drop out of the balances)".into()), ..rep };
    }
    last.unwrap_or_else(|| BlockReport { size: n, iterations: 0, residual: f64::NAN, converged: false, explicit: false, message: Some("no start point".into()) })
}

/// Smallest-to-largest pivot ratio of the block Jacobian at `x`, after
/// row and column equilibration (Gaussian elimination with partial
/// pivoting): a rough reciprocal condition number. A converged point where
/// it is tiny is not an isolated root, e.g. the zero-flow solution of a
/// cycle, where the states of the stream no longer enter any balance.
fn pivot_ratio(ctx: &mut Ctx, b: &PBlock, x: &[f64]) -> f64 {
    let n = b.vars.len();
    let mut r = vec![0.0; n];
    let mut a = vec![0.0; n * n];
    let mut scl = vec![0.0; n];
    if block_eval(ctx, b, x, &mut r, Some(&mut a), &mut scl).is_err() || a.iter().any(|v| !v.is_finite()) {
        return 0.0;
    }
    for c in 0..n {
        let m = (0..n).fold(0.0f64, |q, i| q.max(a[i * n + c].abs()));
        if m == 0.0 {
            return 0.0;
        }
        (0..n).for_each(|i| a[i * n + c] /= m);
    }
    for i in 0..n {
        let m = a[i * n..(i + 1) * n].iter().fold(0.0f64, |q, v| q.max(v.abs()));
        if m == 0.0 {
            return 0.0;
        }
        a[i * n..(i + 1) * n].iter_mut().for_each(|v| *v /= m);
    }
    let (mut pmin, mut pmax) = (f64::INFINITY, 0.0f64);
    for k in 0..n {
        let (mut p, mut pv) = (k, a[k * n + k].abs());
        for i in k + 1..n {
            if a[i * n + k].abs() > pv {
                p = i;
                pv = a[i * n + k].abs();
            }
        }
        pmin = pmin.min(pv);
        pmax = pmax.max(pv);
        if pv == 0.0 {
            return 0.0;
        }
        if p != k {
            for c in 0..n {
                a.swap(k * n + c, p * n + c);
            }
        }
        let d = a[k * n + k];
        for i in k + 1..n {
            let f = a[i * n + k] / d;
            if f != 0.0 {
                for c in k..n {
                    a[i * n + c] -= f * a[k * n + c];
                }
            }
        }
    }
    pmin / pmax
}

/// Pivot ratio below which a converged point is taken as a singular root.
const SINGULAR_RATIO: f64 = 1e-12;

/// Start points tried by [`robust_solve`]: the first from neighbouring
/// values, the others spread over the model's temperature and pressure range.
const ROBUST_STARTS: usize = 8;

/// Start points whose tears are iterated alone ([`tear_newton`]) before
/// Newton on the whole block is tried: cheap, so many more.
const TEAR_STARTS: usize = 64;

/// Range of the absolute temperatures and pressures already set (known
/// from earlier blocks or fixed by the start values of the block): over all
/// states, and for each fluid (the states of a working fluid lie between its
/// own set temperatures far more often than between those of a hot gas and a
/// cooling water).
struct StateSpan {
    all: [(f64, f64); 2],
    fluid: std::collections::HashMap<String, [(f64, f64); 2]>,
}

impl StateSpan {
    /// Range for an unknown of dimension index `i` (0 temperature, 1
    /// pressure): its fluid's, when that holds two distinct values.
    fn get(&self, model: &Model, v: VarId, i: usize) -> (f64, f64) {
        if let Some(r) = var_fluid(model, v).and_then(|f| self.fluid.get(&f)).map(|s| s[i]) {
            if r.0 < r.1 {
                return r;
            }
        }
        let r = self.all[i];
        if r.0 < r.1 {
            return r;
        }
        // fewer than two distinct set states: the usual range of
        // engineering systems (250-1500 K, 0.1-300 bar), widened to include
        // the set state
        let (d, lo, hi) = if i == 0 { (Dim::TEMP, 250.0, 1500.0) } else { (Dim::PRESSURE, 1e4, 3e7) };
        let u = model.unit_system.unit_for(d);
        let (lo, hi) = (u.from_si(lo), u.from_si(hi));
        if r.0.is_finite() {
            (lo.min(r.0), hi.max(r.1))
        } else {
            (lo, hi)
        }
    }
}

fn state_span(model: &Model, x: &[f64], known: &[bool]) -> StateSpan {
    let mut span = StateSpan { all: [(f64::INFINITY, f64::NEG_INFINITY); 2], fluid: std::collections::HashMap::new() };
    for v in 0..model.vars.len() {
        if !known.get(v).copied().unwrap_or(false) || !x[v].is_finite() {
            continue;
        }
        let i = match state_dim(model, v as VarId) {
            Some(Dim::TEMP) => 0,
            Some(Dim::PRESSURE) => 1,
            _ => continue,
        };
        span.all[i] = (span.all[i].0.min(x[v]), span.all[i].1.max(x[v]));
        if let Some(f) = var_fluid(model, v as VarId) {
            let e = span.fluid.entry(f).or_insert([(f64::INFINITY, f64::NEG_INFINITY); 2]);
            e[i] = (e[i].0.min(x[v]), e[i].1.max(x[v]));
        }
    }
    span
}

/// The fluid of the first property call that takes `v` directly as an
/// argument.
fn var_fluid(model: &Model, v: VarId) -> Option<String> {
    for eq in &model.eqs {
        let t = &eq.tape;
        for op in &t.ops {
            if let Op::Ext(f, st, l) = op {
                let Some(fl) = f.fluid() else { continue };
                if t.args[*st as usize..(*st + *l) as usize].iter().any(|&n| matches!(t.ops[n as usize], Op::Var(w) if w == v)) {
                    return Some(fl.to_string());
                }
            }
        }
    }
    None
}

/// Radical inverse of `i` in base `p` (Halton sequence, a low-discrepancy
/// sample of (0, 1); Halton, Numer. Math. 2 (1960) 84-90).
fn halton(mut i: usize, p: usize) -> f64 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= p as f64;
        r += f * (i % p) as f64;
        i /= p;
    }
    r
}

/// Variables whose start value carries information: user guesses, and
/// temperatures, pressures and fractions (their automatic values are valid
/// states).
fn meaningful_start(model: &Model, v: VarId) -> u32 {
    if model.guesses.contains_key(&v) {
        return 3;
    }
    let kind = model.var_kinds.get(v as usize).copied().flatten();
    match (kind, model.var_dim(v)) {
        (Some(ArgKind::AbsTemp), _) | (_, Some(Dim::TEMP)) => 2,
        (Some(ArgKind::AbsPressure), _) | (_, Some(Dim::PRESSURE)) => 2,
        (Some(ArgKind::Fraction), _) => 1,
        _ => 0,
    }
}

/// Assign the block's unknowns one equation at a time (see [`robust_solve`]).
/// The causal order a tearing sweep found: the equations solved one at a
/// time for one unknown each (block positions), the torn unknowns, and the
/// equations left over once every unknown was assigned. Replaying the order
/// from new tear values gives a consistent point; the leftover residuals
/// are then functions of the tears alone ([`tear_newton`]).
#[derive(Default, Clone)]
struct SweepOrder {
    steps: Vec<(usize, usize)>,
    tears: Vec<usize>,
    left: Vec<usize>,
}

fn tearing_sweep(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], known: &[bool], attempt: usize, span: &StateSpan, rec: &mut SweepOrder) -> usize {
    *rec = SweepOrder::default();
    const PRIMES: [usize; 12] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    let mut torn = 0usize;
    let n = b.vars.len();
    let model = ctx.model;
    let mut assigned = vec![false; n];
    let mut used = vec![false; b.eqs.len()];
    // user guesses are kept
    for (k, v) in b.vars.iter().enumerate() {
        if model.guesses.contains_key(v) {
            assigned[k] = true;
        }
    }
    let unassigned_in = |i: usize, assigned: &[bool]| -> Vec<usize> { b.cols[i].iter().filter(|&&c| c != usize::MAX && !assigned[c]).copied().collect() };
    // equations with an expensive function (e.g. a search over an exchanger)
    // are not solved for an unknown by iteration: their unknown is torn and
    // they stay residuals of the tear iteration; an explicit definition
    // (`v = f(...)`) is still evaluated directly
    let costly: Vec<bool> = b
        .eqs
        .iter()
        .map(|&e| {
            let t = &model.eqs[e as usize].tape;
            t.ops.iter().any(|op| matches!(op, Op::Ext(f, ..) if f.costly()))
        })
        .collect();
    let explicit_in = |i: usize, v: VarId| -> bool {
        let eq = &model.eqs[b.eqs[i] as usize];
        [(eq.lhs, eq.rhs), (eq.rhs, eq.lhs)].iter().any(|&(side, other)| matches!(eq.tape.ops[side as usize], Op::Var(u) if u == v) && !eq.tape.vars_of(other).contains(&v))
    };
    let (eq_ord, var_ord) = canonical_order(model, b);
    loop {
        // an equation with exactly one unassigned unknown: solve it for that unknown
        let mut progress = false;
        for &i in &eq_ord {
            if used[i] {
                continue;
            }
            let un = unassigned_in(i, &assigned);
            match un.len() {
                0 => {
                    used[i] = true;
                    rec.left.push(i);
                }
                1 if costly[i] && !explicit_in(i, b.vars[un[0]]) => {}
                1 => {
                    let k = un[0];
                    let v = b.vars[k];
                    rec.steps.push((i, k));
                    if !solve_scalar(ctx, b.eqs[i], v, x) && !model.guesses.contains_key(&v) {
                        // e.g. a property inversion that cannot start from
                        // the automatic value: start from the values of the
                        // same quantity nearby
                        let x_keep = x[v as usize];
                        let is_set = |u: VarId| known[u as usize] || b.vars.iter().position(|w| *w == u).is_some_and(|p| assigned[p]);
                        let mut cands = neighbour_values(model, v, x, is_set);
                        if !cands.is_empty() {
                            cands.insert(0, cands.iter().sum::<f64>() / cands.len() as f64);
                        }
                        let mut solved = false;
                        let fallback = cands.first().copied().unwrap_or(x_keep);
                        for c in cands.into_iter().take(8) {
                            x[v as usize] = c;
                            if solve_scalar(ctx, b.eqs[i], v, x) {
                                solved = true;
                                break;
                            }
                        }
                        if !solved {
                            x[v as usize] = fallback;
                        }
                    }
                    assigned[k] = true;
                    used[i] = true;
                    progress = true;
                }
                _ => {}
            }
        }
        if progress {
            continue;
        }
        if assigned.iter().all(|a| *a) {
            break;
        }
        // tear: the unassigned variable with a meaningful start that unlocks
        // the most equations (those left with two unknowns)
        let mut best: Option<(usize, (u32, usize, usize))> = None;
        for &k in &var_ord {
            if assigned[k] {
                continue;
            }
            let mut unlock = 0;
            let mut occ = 0;
            for i in 0..b.eqs.len() {
                if used[i] || !b.cols[i].contains(&k) {
                    continue;
                }
                occ += 1;
                if unassigned_in(i, &assigned).len() == 2 {
                    unlock += 1;
                }
            }
            let score = (meaningful_start(model, b.vars[k]), unlock, occ);
            if best.as_ref().is_none_or(|(_, s)| score > *s) {
                best = Some((k, score));
            }
        }
        match best {
            Some((k, _)) => {
                let v = b.vars[k];
                if !model.guesses.contains_key(&v) {
                    rec.tears.push(k);
                    let sd = state_dim(model, v);
                    if attempt == 0 || sd.is_none() {
                        let is_set = |u: VarId| known[u as usize] || b.vars.iter().position(|w| *w == u).is_some_and(|p| assigned[p]);
                        if let Some(val) = neighbour_seed(model, v, x, is_set) {
                            x[v as usize] = val;
                        }
                    } else if let Some(d) = sd {
                        // spread over the range of the states already known
                        let (lo, hi) = span.get(model, v, if d == Dim::TEMP { 0 } else { 1 });
                        if lo < hi {
                            let u = halton(attempt, PRIMES[torn % PRIMES.len()]);
                            x[v as usize] = if d == Dim::PRESSURE && lo > 0.0 { lo * (hi / lo).powf(u) } else { lo + (hi - lo) * u };
                        }
                    }
                    if sd.is_some() {
                        torn += 1;
                    }
                    if attempt == 0 {
                        ctx.tears.push(v);
                    }
                }
                assigned[k] = true;
            }
            None => break,
        }
    }
    torn
}

/// Orders of a block's equations and unknowns (block positions) that do not
/// depend on the order in which they were written: equations by their text
/// (with loop indices), unknowns by name. A tearing sweep that visits them in
/// these orders, and breaks ties by them, finds the same causal order, tears
/// and start points however the script is arranged.
fn canonical_order(model: &Model, b: &PBlock) -> (Vec<usize>, Vec<usize>) {
    let mut eq_ord: Vec<usize> = (0..b.eqs.len()).collect();
    let eq_key = |i: usize| {
        let eq = &model.eqs[b.eqs[i] as usize];
        let mut names: Vec<&str> = eq.vars.iter().map(|&v| model.vars[v as usize].name.as_str()).collect();
        names.sort_unstable();
        (eq.label.as_str(), eq.text.as_str(), names)
    };
    eq_ord.sort_by(|&p, &q| eq_key(p).cmp(&eq_key(q)).then(p.cmp(&q)));
    let mut var_ord: Vec<usize> = (0..b.vars.len()).collect();
    var_ord.sort_by(|&p, &q| model.vars[b.vars[p] as usize].name.cmp(&model.vars[b.vars[q] as usize].name).then(p.cmp(&q)));
    (eq_ord, var_ord)
}

/// Recompute the block from the tears in the causal order of a sweep
/// ([`SweepOrder`]), each step from the current values. False if a step
/// cannot be solved.
fn replay(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], order: &SweepOrder) -> bool {
    for &(i, k) in &order.steps {
        let ok = solve_scalar(ctx, b.eqs[i], b.vars[k], x);
        if !ok && ctx.resid(b.eqs[i], x).is_none_or(|r| r.abs() > 1e-9) {
            return false;
        }
    }
    true
}

/// Residuals (scaled) of the equations a sweep left over.
fn left_residuals(ctx: &mut Ctx, b: &PBlock, x: &[f64], order: &SweepOrder) -> Option<Vec<f64>> {
    order.left.iter().map(|&i| ctx.resid(b.eqs[i], x)).collect()
}

/// Newton's method on the torn unknowns of a block (reduced space): the
/// other unknowns follow from the tears by replaying the sweep's causal
/// order, so every iterate is a consistent state of the block, and the
/// unknowns are the leftover equations' residuals as functions of the tears
/// (tearing with Newton on the tear variables, the method of
/// sequential-modular flowsheet simulators; Westerberg et al., *Process
/// Flowsheeting*, Cambridge University Press 1979, ch. 4; Biegler, Grossmann
/// & Westerberg, *Systematic Methods of Chemical Process Design*, Prentice
/// Hall 1997, ch. 4). The Jacobian is by forward differences over the few
/// tears; steps are Levenberg-Marquardt with a backtracking line search.
/// `x` is left at the best consistent point found. Returns whether the
/// leftover residuals vanished.
/// One tear and one residual: scan the tear over its range for a sign
/// change of the residual and bisect it. Unlike Newton's method this crosses
/// a jump, such as that of u(T, P) at the saturation temperature when a
/// closed system is heated from liquid to vapour at constant pressure; a
/// jump itself, which also changes sign, is rejected by the polish that
/// follows, and the next bracket is tried.
fn tear_bracket(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], order: &SweepOrder, span: &StateSpan, opts: &SolveOptions) -> bool {
    if order.tears.len() != 1 || order.left.len() != 1 {
        return false;
    }
    let v = b.vars[order.tears[0]];
    let model = ctx.model;
    let (lo, hi) = match state_dim(model, v) {
        Some(Dim::TEMP) => span.get(model, v, 0),
        Some(Dim::PRESSURE) => span.get(model, v, 1),
        _ => return false,
    };
    let (blo, bhi) = model.bounds.get(&v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
    let (lo, hi) = (lo.max(blo), hi.min(bhi));
    if !(lo < hi) {
        return false;
    }
    let base = x.to_vec();
    let res = |ctx: &mut Ctx, t: f64| -> Option<(f64, Vec<f64>)> {
        let mut xt = base.clone();
        xt[v as usize] = t;
        if !replay(ctx, b, &mut xt, order) {
            return None;
        }
        let g = left_residuals(ctx, b, &xt, order)?;
        g[0].is_finite().then_some((g[0], xt))
    };
    const N: usize = 48;
    let grid: Vec<f64> = (0..=N).map(|k| lo + (hi - lo) * k as f64 / N as f64).collect();
    let mut prev: Option<(f64, f64)> = None;
    for &t in &grid {
        if ctx.stop(opts) {
            return false;
        }
        let Some((g, _)) = res(ctx, t) else {
            prev = None;
            continue;
        };
        if let Some((tp, gp)) = prev {
            if gp.signum() != g.signum() {
                let (mut a, mut ga, mut c) = (tp, gp, t);
                for _ in 0..60 {
                    let m = 0.5 * (a + c);
                    match res(ctx, m) {
                        Some((gm, _)) if gm.signum() == ga.signum() => {
                            a = m;
                            ga = gm;
                        }
                        Some(_) => c = m,
                        None => break,
                    }
                    if (c - a).abs() <= 1e-12 * m.abs().max(1.0) {
                        break;
                    }
                }
                if let Some((gm, xt)) = res(ctx, 0.5 * (a + c)) {
                    // a root, not a jump: the residual vanishes there
                    if gm.abs() < 1e-6 {
                        x.copy_from_slice(&xt);
                        return true;
                    }
                }
            }
        }
        prev = Some((t, g));
    }
    false
}

fn tear_newton(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], order: &SweepOrder, opts: &SolveOptions) -> bool {
    let m = order.tears.len();
    let nr = order.left.len();
    if m == 0 || nr == 0 || m > 12 {
        return false;
    }
    let tv: Vec<VarId> = order.tears.iter().map(|&k| b.vars[k]).collect();
    let bounds: Vec<(f64, f64)> = tv.iter().map(|v| ctx.model.bounds.get(v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY))).collect();
    let mut cur = x.to_vec();
    if !replay(ctx, b, &mut cur, order) {
        return false;
    }
    let Some(mut g) = left_residuals(ctx, b, &cur, order) else { return false };
    let mut f = norm2(&g);
    let mut lambda = 1e-6f64;
    let f0 = f;
    for it in 0..40 {
        // a start that does not make progress is left for the next one
        // (a start in the basin of a solution reduces the residual by tens
        // of per cent in its first steps even within the trust region; one
        // near a spurious minimum stalls within a few per cent)
        if (it == 3 && f > 0.97 * f0) || (it == 6 && f > 0.8 * f0) || (it == 10 && f > 0.25 * f0) {
            break;
        }
        if ctx.stop(opts) {
            break;
        }
        opts.residual(f.sqrt());
        if g.iter().all(|r| r.abs() < 1e-9) {
            break;
        }
        // forward-difference Jacobian (nr x m)
        let mut jac = vec![0.0; nr * m];
        let mut ok = true;
        for j in 0..m {
            let v = tv[j] as usize;
            let t = cur[v];
            let mut h = 1e-7 * t.abs().max(1.0);
            if t + h > bounds[j].1 {
                h = -h;
            }
            let mut xp = cur.clone();
            xp[v] = t + h;
            let gp = if replay(ctx, b, &mut xp, order) { left_residuals(ctx, b, &xp, order) } else { None };
            match gp {
                Some(gp) => {
                    for i in 0..nr {
                        jac[i * m + j] = (gp[i] - g[i]) / h;
                    }
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            break;
        }
        // Levenberg-Marquardt step: (JtJ + lambda diag) dt = -Jt g
        let mut accepted = false;
        for _ in 0..12 {
            let mut a = vec![0.0; m * m];
            let mut rhs = vec![0.0; m];
            for p in 0..m {
                for q in 0..m {
                    a[p * m + q] = (0..nr).map(|i| jac[i * m + p] * jac[i * m + q]).sum();
                }
                rhs[p] = (0..nr).map(|i| jac[i * m + p] * g[i]).sum();
            }
            for p in 0..m {
                a[p * m + p] *= 1.0 + lambda;
                a[p * m + p] += lambda * 1e-12;
            }
            let mut dt = vec![0.0; m];
            if !lu_solve(&a, &rhs, &mut dt, m) {
                lambda = (lambda * 10.0).max(1e-6);
                continue;
            }
            // trust region: no tear moves by more than 10 % of its value
            // (states such as temperatures and pressures change gradually
            // between consistent points), then backtracking
            let big = (0..m).map(|j| dt[j].abs() / (0.1 * cur[tv[j] as usize].abs().max(1.0))).fold(0.0f64, f64::max);
            let mut step = if big > 1.0 { 1.0 / big } else { 1.0 };
            for _ in 0..8 {
                let mut xt = cur.clone();
                for j in 0..m {
                    let v = tv[j] as usize;
                    xt[v] = (cur[v] + step * dt[j]).clamp(bounds[j].0, bounds[j].1);
                }
                if replay(ctx, b, &mut xt, order) {
                    if let Some(gt) = left_residuals(ctx, b, &xt, order) {
                        let ft = norm2(&gt);
                        if ft < f {
                            cur = xt;
                            g = gt;
                            f = ft;
                            accepted = true;
                            break;
                        }
                    }
                }
                step *= 0.5;
            }
            if accepted {
                lambda = (lambda * 0.1).max(1e-12);
                break;
            }
            lambda = (lambda * 10.0).max(1e-6);
            if lambda > 1e8 {
                break;
            }
        }
        if !accepted {
            break;
        }
    }
    for v in &b.vars {
        x[*v as usize] = cur[*v as usize];
    }
    g.iter().all(|r| r.abs() < 1e-9)
}

/// Values already set near `v` in the equation graph for quantities of the
/// same kind (see [`seed_dim`]): those found at the smallest distance, at
/// most four equation hops away; e.g. the inlet and outlet temperatures of
/// the streams an unknown outlet exchanges heat with, or the enthalpies of
/// the neighbouring states of the same fluid. Empty for quantities of
/// unknown or ambiguous nature.
fn neighbour_values(model: &Model, v: VarId, x: &[f64], is_set: impl Fn(VarId) -> bool) -> Vec<f64> {
    let Some(dim) = seed_dim(model, v) else {
        return Vec::new();
    };
    let nv = model.vars.len();
    let mut seen_v = vec![false; nv];
    let mut seen_e = vec![false; model.eqs.len()];
    seen_v[v as usize] = true;
    let mut frontier = vec![v];
    for _depth in 0..4 {
        let mut next = Vec::new();
        for &u in &frontier {
            for (e, eq) in model.eqs.iter().enumerate() {
                if seen_e[e] || !eq.vars.contains(&u) {
                    continue;
                }
                seen_e[e] = true;
                for &w in &eq.vars {
                    if !seen_v[w as usize] {
                        seen_v[w as usize] = true;
                        next.push(w);
                    }
                }
            }
        }
        let vals: Vec<f64> = next.iter().filter(|&&w| is_set(w) && seed_dim(model, w) == Some(dim)).map(|&w| x[w as usize]).filter(|y| y.is_finite()).collect();
        if !vals.is_empty() {
            return vals;
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    Vec::new()
}

/// Mean of [`neighbour_values`].
fn neighbour_seed(model: &Model, v: VarId, x: &[f64], is_set: impl Fn(VarId) -> bool) -> Option<f64> {
    let vals = neighbour_values(model, v, x, is_set);
    (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64)
}

/// Kind of quantity whose values may seed one another: absolute
/// temperatures and pressures ([`state_dim`]), and other dimensional
/// quantities (enthalpies, entropies, flows...) by their dimension.
/// Temperature differences and dimensionless or undimensioned variables are
/// excluded.
fn seed_dim(model: &Model, v: VarId) -> Option<Dim> {
    if let Some(d) = state_dim(model, v) {
        return Some(d);
    }
    let d = model.var_dim(v)?;
    (!d.is_none() && d != Dim::TEMP && d != Dim::PRESSURE).then_some(d)
}

/// Dimension of a variable that is an absolute thermodynamic state
/// (temperature or pressure): used as a property-function argument, or
/// declared with an absolute unit. Temperature differences (`dK`) and
/// variables of unknown nature are excluded, so that a pinch or approach
/// value never seeds a stream temperature.
fn state_dim(model: &Model, v: VarId) -> Option<Dim> {
    match model.var_kinds.get(v as usize).copied().flatten() {
        Some(ArgKind::AbsTemp) => return Some(Dim::TEMP),
        Some(ArgKind::AbsPressure) => return Some(Dim::PRESSURE),
        _ => {}
    }
    let hint = model.display_units.get(&v).or(model.vars[v as usize].unit_hint.as_ref())?;
    if crate::units::is_delta_symbol(hint) {
        return None;
    }
    let dim = model.parse_unit(hint).ok()?.dim;
    (dim == Dim::TEMP || dim == Dim::PRESSURE).then_some(dim)
}

/// The value of `v` that satisfies an equation `u = f(..., v, ...)` where
/// `f` is an external function that can be inverted for that argument
/// ([`crate::funcs::ExtFn::invert`]): a property call evaluated with another
/// input pair, e.g. h from T and P for `T = temperature(CO2, P=p, h=h)`.
/// `v` must be a direct argument of `f` and appear nowhere else.
fn invert_eq(ctx: &mut Ctx, e: u32, v: VarId, x: &[f64]) -> Option<f64> {
    let eq = &ctx.model.eqs[e as usize];
    let t = &eq.tape;
    for (side, other) in [(eq.lhs, eq.rhs), (eq.rhs, eq.lhs)] {
        let Op::Var(u) = t.ops[side as usize] else { continue };
        if u == v {
            continue;
        }
        let Op::Ext(f, st, l) = &t.ops[other as usize] else { continue };
        let args = &t.args[*st as usize..(*st + *l) as usize];
        let k = args.iter().position(|&n| matches!(t.ops[n as usize], Op::Var(w) if w == v))?;
        if args.iter().enumerate().any(|(j, &n)| j != k && t.vars_of(n).contains(&v)) {
            return None;
        }
        let mut vals = Vec::with_capacity(args.len());
        for (j, &n) in args.iter().enumerate() {
            vals.push(if j == k { f64::NAN } else { t.eval(n, x, &mut ctx.sc).ok()? });
        }
        let y = x[u as usize];
        if !y.is_finite() {
            return None;
        }
        return f.invert(k, &vals, y);
    }
    None
}

/// Solve one equation for one unknown, the others held at their values:
/// direct evaluation when the equation defines it (`v = f(...)`), else a
/// safeguarded scalar Newton iteration. The value is kept only if it is
/// finite and lowers the residual.
fn solve_scalar(ctx: &mut Ctx, e: u32, v: VarId, x: &mut [f64]) -> bool {
    let eq = &ctx.model.eqs[e as usize];
    let (lo, hi) = ctx.model.bounds.get(&v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
    for (side, other) in [(eq.lhs, eq.rhs), (eq.rhs, eq.lhs)] {
        if matches!(eq.tape.ops[side as usize], Op::Var(u) if u == v) && !eq.tape.vars_of(other).contains(&v) {
            if let Ok(val) = eq.tape.eval(other, x, &mut ctx.sc) {
                if val.is_finite() {
                    x[v as usize] = val.clamp(lo, hi);
                    return true;
                }
            }
            return false;
        }
    }
    let Some(pos) = eq.vars.iter().position(|u| *u == v) else {
        return false;
    };
    // a property call: computed directly with another input pair
    if let Some(val) = invert_eq(ctx, e, v, x) {
        let keep = x[v as usize];
        x[v as usize] = val.clamp(lo, hi);
        if ctx.resid(e, x).is_some_and(|r| r.abs() < 1e-8) {
            return true;
        }
        x[v as usize] = keep;
    }
    let eq = &ctx.model.eqs[e as usize];
    let x_start = x[v as usize];
    let mut grad = vec![0.0; eq.vars.len()];
    let resid = |ctx: &mut Ctx, x: &[f64], grad: &mut [f64]| -> Option<(f64, f64)> {
        let eq = &ctx.model.eqs[e as usize];
        let r = eq.tape.eval_grad(eq.nroot, x, &eq.vars, grad, &mut ctx.sc).ok()?;
        (r.is_finite() && grad[pos].is_finite()).then_some((r, grad[pos]))
    };
    let Some((mut r, mut d)) = resid(ctx, x, &mut grad) else {
        return false;
    };
    let r_start = r.abs();
    for _ in 0..60 {
        if r == 0.0 {
            break;
        }
        if d == 0.0 {
            break;
        }
        let x_old = x[v as usize];
        let mut step = -r / d;
        let mut ok = false;
        for _ in 0..30 {
            x[v as usize] = (x_old + step).clamp(lo, hi);
            if let Some((r2, d2)) = resid(ctx, x, &mut grad) {
                if r2.abs() < r.abs() {
                    r = r2;
                    d = d2;
                    ok = true;
                    break;
                }
            }
            step *= 0.5;
        }
        if !ok {
            x[v as usize] = x_old;
            break;
        }
        if (x[v as usize] - x_old).abs() <= 1e-12 * x_old.abs().max(1e-12) {
            break;
        }
    }
    if r == 0.0 && r_start == 0.0 {
        return true;
    }
    if !(r.abs() < r_start) || !x[v as usize].is_finite() {
        x[v as usize] = x_start;
        return false;
    }
    true
}

/// Newton homotopy `H(x, λ) = F(x) - (1 - λ) F(x₀)`, followed from the
/// current point x₀ (λ = 0) to λ = 1 by pseudo-arclength continuation
/// (tangent predictor, Newton corrector on the arclength-augmented system),
/// which also passes turning points of the path in λ (Allgower & Georg,
/// 2003, ch. 2; Keller, 1977). Unknowns are scaled by their start
/// magnitudes (or their residual sensitivity) so that the arclength mixes
/// quantities of any size.
fn homotopy(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], opts: &SolveOptions, fixed_point: bool) -> BlockReport {
    let n = b.vars.len();
    let m = n + 1;
    let fail = |it, res: f64, msg: String| BlockReport { size: n, iterations: it, residual: res, converged: false, explicit: false, message: Some(msg) };
    let mut scl = vec![0.0; n];
    let mut f0 = vec![0.0; n];
    let mut jac = vec![0.0; n * n];
    if let Err(e) = block_eval(ctx, b, x, &mut f0, Some(&mut jac), &mut scl) {
        return fail(0, f64::NAN, format!("cannot evaluate at the initial guess: {e}"));
    }
    // scale of each unknown: its start magnitude, or the change that moves
    // the (scaled) residuals by one when that is larger
    let s: Vec<f64> = (0..n)
        .map(|c| {
            let colmax = (0..n).fold(0.0f64, |q, i| q.max(jac[i * n + c].abs()));
            let sens = if colmax > 0.0 && colmax.is_finite() { 1.0 / colmax } else { 1.0 };
            x[b.vars[c] as usize].abs().max(sens).max(1e-12)
        })
        .collect();
    // y = (x/s, λ); augmented Jacobian [[J·diag(s), F₀], [tᵀ]]
    let bounds: Vec<(f64, f64)> = b.vars.iter().map(|v| ctx.model.bounds.get(v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY))).collect();
    let mut y: Vec<f64> = b.vars.iter().enumerate().map(|(k, v)| x[*v as usize] / s[k]).chain([0.0]).collect();
    let mut t_prev = vec![0.0; m];
    t_prev[n] = 1.0;
    let mut a = vec![0.0; m * m];
    let mut rhs = vec![0.0; m];
    let mut d = vec![0.0; m];
    let mut r = vec![0.0; n];
    let y0 = y.clone();
    // augmented Jacobian [[∂H/∂y, ∂H/∂λ], [last]] at (y, λ) with residuals r = F(x)
    let fill = |a: &mut [f64], jac: &[f64], r: &[f64], y: &[f64], last: &[f64]| {
        let lam = y[n];
        for i in 0..n {
            for c in 0..n {
                a[i * m + c] = if fixed_point { lam * jac[i * n + c] * s[c] + if i == c { 1.0 - lam } else { 0.0 } } else { jac[i * n + c] * s[c] };
            }
            a[i * m + n] = if fixed_point { r[i] - (y[i] - y0[i]) } else { f0[i] };
        }
        a[n * m..].copy_from_slice(last);
    };
    // H(y, λ): Newton homotopy F - (1-λ)F₀, or fixed-point homotopy
    // λF + (1-λ)(y - y₀)
    let hval = |r: &[f64], y: &[f64], i: usize| -> f64 {
        let lam = y[n];
        if fixed_point {
            lam * r[i] + (1.0 - lam) * (y[i] - y0[i])
        } else {
            r[i] - (1.0 - lam) * f0[i]
        }
    };
    let set_x = |x: &mut [f64], y: &[f64]| {
        for k in 0..n {
            x[b.vars[k] as usize] = y[k] * s[k];
        }
    };
    let mut h = 0.1f64;
    let mut it_total = 0usize;
    for _step in 0..400 {
        if ctx.stop(opts) {
            break;
        }
        opts.report(|p| p.lambda = Some(y[n]));
        // tangent at y: [[Jₛ, F₀], [t_prevᵀ]] t = e_{n+1}
        set_x(x, &y);
        if block_eval(ctx, b, x, &mut r, Some(&mut jac), &mut scl).is_err() {
            break;
        }
        fill(&mut a, &jac, &r, &y, &t_prev);
        rhs.iter_mut().for_each(|v| *v = 0.0);
        rhs[n] = -1.0; // lu_solve returns -A⁻¹·rhs
        if !lu_solve(&a, &rhs, &mut d, m) {
            break;
        }
        let nt = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !(nt > 0.0 && nt.is_finite()) {
            break;
        }
        let t: Vec<f64> = d.iter().map(|v| v / nt).collect();
        // predictor-corrector with step control
        let mut accepted = None;
        while h > 1e-7 {
            let yp: Vec<f64> = (0..m).map(|k| y[k] + h * t[k]).collect();
            let mut yc = yp.clone();
            let mut ok = false;
            let mut its = 0;
            for _ in 0..12 {
                its += 1;
                it_total += 1;
                set_x(x, &yc);
                if (0..n).any(|k| !(bounds[k].0..=bounds[k].1).contains(&x[b.vars[k] as usize])) {
                    break; // the path leaves the declared range: shorten the step
                }
                if block_eval(ctx, b, x, &mut r, Some(&mut jac), &mut scl).is_err() {
                    break;
                }
                for i in 0..n {
                    rhs[i] = hval(&r, &yc, i);
                }
                rhs[n] = (0..m).map(|k| t[k] * (yc[k] - yp[k])).sum();
                let gn = rhs[..n].iter().fold(0.0f64, |q, v| q.max(v.abs()));
                if !gn.is_finite() {
                    break;
                }
                fill(&mut a, &jac, &r, &yc, &t);
                if !lu_solve(&a, &rhs, &mut d, m) {
                    break;
                }
                let dn = d.iter().fold(0.0f64, |q, v| q.max(v.abs()));
                if !dn.is_finite() || dn > 0.5 * h.max(0.05) + 1.0 {
                    break; // corrector diverging: shorten the step
                }
                for k in 0..m {
                    yc[k] += d[k];
                }
                if gn <= 1e-7 && dn <= 1e-7 * (1.0 + yc.iter().fold(0.0f64, |q, v| q.max(v.abs()))) {
                    ok = true;
                    break;
                }
            }
            if ok {
                accepted = Some((yc, its));
                break;
            }
            h *= 0.5;
        }
        let Some((yn, its)) = accepted else {
            break;
        };
        if yn[n] >= 1.0 {
            // crossed λ = 1: start Newton on F from the interpolated point
            let w = ((1.0 - y[n]) / (yn[n] - y[n])).clamp(0.0, 1.0);
            let yi: Vec<f64> = (0..m).map(|k| y[k] + w * (yn[k] - y[k])).collect();
            for cand in [&yi, &yn] {
                set_x(x, cand);
                let rep = newton(ctx, b, x, opts);
                if rep.converged {
                    return BlockReport { iterations: rep.iterations + it_total, ..rep };
                }
            }
            break;
        }
        if yn[n] < -1.0 {
            y = yn;
            break; // the path turned away from λ = 1
        }
        t_prev = (0..m).map(|k| yn[k] - y[k]).collect();
        let tn = t_prev.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
        t_prev.iter_mut().for_each(|v| *v /= tn);
        y = yn;
        if its <= 3 {
            h = (h * 2.0).min(1e4);
        }
    }
    // stalled: Newton on F itself from the furthest point of the path (the
    // residual there is (1 - λ)·F₀, small when λ came close to 1)
    set_x(x, &y);
    if y[n] > 0.5 && !ctx.stop(opts) {
        let rep = newton(ctx, b, x, opts);
        if rep.converged {
            return BlockReport { iterations: rep.iterations + it_total, ..rep };
        }
        set_x(x, &y);
    }
    let res = true_residual(ctx, b, x);
    fail(it_total, res, format!("homotopy stalled at λ = {:.4} (residual {res:.3e})", y[n]))
}

fn solve_explicit(ctx: &mut Ctx, b: &PBlock, ex: Explicit, x: &mut [f64]) -> BlockReport {
    let eq = &ctx.model.eqs[b.eqs[0] as usize];
    let v = b.vars[0] as usize;
    let side = if ex.on_lhs { eq.rhs } else { eq.lhs };
    let res = eq.tape.eval(side, x, &mut ctx.sc);
    match res {
        Ok(val) if val.is_finite() => {
            x[v] = val;
            BlockReport { size: 1, iterations: 0, residual: 0.0, converged: true, explicit: true, message: None }
        }
        Ok(val) => BlockReport { size: 1, iterations: 0, residual: f64::NAN, converged: false, explicit: true, message: Some(format!("evaluates to {val}")) },
        Err(e) => BlockReport { size: 1, iterations: 0, residual: f64::NAN, converged: false, explicit: true, message: Some(e.0) },
    }
}

/// Residual vector (Newton form, divided by the fixed scales `sc`) and
/// optionally the Jacobian of a block. With `sc[i] == 0` the scale is
/// computed at `x` and stored.
fn block_eval(ctx: &mut Ctx, b: &PBlock, x: &[f64], r: &mut [f64], jac: Option<&mut [f64]>, sc: &mut [f64]) -> Result<(), String> {
    let n = b.vars.len();
    let mut jac = jac;
    for (i, &e) in b.eqs.iter().enumerate() {
        let eq = &ctx.model.eqs[e as usize];
        if let Some(j) = jac.as_deref_mut() {
            ctx.grad.clear();
            ctx.grad.resize(eq.vars.len(), 0.0);
            let (root, terms) = if ctx.natural { (eq.root, &eq.terms) } else { (eq.nroot, &eq.nterms) };
            let val = eq.tape.eval_grad(root, x, &eq.vars, &mut ctx.grad, &mut ctx.sc).map_err(|e| e.0)?;
            if sc[i] == 0.0 {
                sc[i] = scale_of(&ctx.sc, terms);
            }
            let s = sc[i];
            r[i] = val / s;
            for c in 0..n {
                j[i * n + c] = 0.0;
            }
            for (k, &col) in b.cols[i].iter().enumerate() {
                if col != usize::MAX {
                    j[i * n + col] = ctx.grad[k] / s;
                }
            }
        } else {
            let (root, terms) = if ctx.natural { (eq.root, &eq.terms) } else { (eq.nroot, &eq.nterms) };
            let val = eq.tape.eval(root, x, &mut ctx.sc).map_err(|e| e.0)?;
            if sc[i] == 0.0 {
                sc[i] = scale_of(&ctx.sc, terms);
            }
            r[i] = val / sc[i];
        }
        if !r[i].is_finite() {
            return Err(format!("non-finite residual in: {}", eq.label));
        }
    }
    if !ctx.deflate.is_empty() {
        deflate(&ctx.deflate, b, x, r, jac);
    }
    Ok(())
}

/// Work (s) in a group of equations from which it is shared between cores.
const PARALLEL_FROM: f64 = 3e-4;

/// Residuals of a block at a trial point of Newton's line search, as
/// [`block_eval`] with the scales `sc` already set. `None` if an equation
/// cannot be evaluated, or if the point is certain to be rejected: the sum
/// of squares of the residuals known so far already exceeds `limit`.
///
/// The arithmetic equations come first, then those with external functions,
/// in groups evaluated in parallel. `order` starts as [`PBlock::by_cost`];
/// the equation that rejects a point moves to the front of its part, since
/// it often rejects the next, shorter step too. The residuals are those of
/// [`block_eval`], bit by bit.
fn trial_eval(ctx: &mut Ctx, b: &PBlock, order: &mut [u32], x: &[f64], r: &mut [f64], sc: &[f64], limit: f64) -> Option<()> {
    // the sum of squares is accumulated here in another order than in
    // `norm2`: the margin covers the rounding. Deflation only multiplies the
    // residuals by a factor >= 1.
    let limit = limit * (1.0 + 1e-9);
    let (model, natural) = (ctx.model, ctx.natural);
    let eval = |i: usize, scratch: &mut Scratch| -> Option<f64> {
        let eq = &model.eqs[b.eqs[i] as usize];
        let v = eq.tape.eval(if natural { eq.root } else { eq.nroot }, x, scratch).ok()? / sc[i];
        v.is_finite().then_some(v)
    };
    let mut sum = 0.0;
    let mut add = |i: usize, v: f64| {
        r[i] = v;
        sum += v * v;
        sum <= limit
    };
    let (cheap, calls) = order.split_at_mut(b.calls);
    for k in 0..cheap.len() {
        let i = cheap[k] as usize;
        if !eval(i, &mut ctx.sc).is_some_and(|v| add(i, v)) {
            cheap[..=k].rotate_right(1);
            return None;
        }
    }
    // within a rayon worker (a study solving its cases in parallel) the
    // cores are taken; and waiting there could start another case
    let threads = if rayon::current_thread_index().is_some() { 1 } else { rayon::current_num_threads() };
    // the first one alone: it is the one that rejected the last point
    let (mut k, mut size) = (0, 1);
    while k < calls.len() {
        let group = &calls[k..(k + size).min(calls.len())];
        // waking the workers takes some 0.05 ms: only for calls that are not
        // answered from memory
        let parallel = threads > 1 && group.len() > 1 && ctx.call_time * group.len() as f64 > PARALLEL_FROM;
        let one = |scratch: &mut Scratch, &i: &u32| {
            let t = Instant::now();
            let v = eval(i as usize, scratch);
            (v, t.elapsed().as_secs_f64())
        };
        let vals: Vec<(Option<f64>, f64)> = if parallel {
            let one = |scratch: &mut Scratch, i: &u32| {
                let v = one(scratch, i);
                // `Call Warning` messages count at the solution only
                crate::funcs::take_warnings();
                v
            };
            group.par_iter().with_max_len(1).map_init(Scratch::default, one).collect()
        } else {
            group.iter().map(|i| one(&mut ctx.sc, i)).collect()
        };
        ctx.call_time = vals.iter().map(|v| v.1).sum::<f64>() / vals.len() as f64;
        let bad = group.iter().zip(vals).position(|(&i, (v, _))| !v.is_some_and(|v| add(i as usize, v)));
        if let Some(j) = bad {
            calls[..=k + j].rotate_right(1);
            return None;
        }
        k += size;
        size = (2 * size).clamp(threads, 8 * threads);
    }
    if !ctx.deflate.is_empty() {
        deflate(&ctx.deflate, b, x, r, None);
    }
    Some(())
}

/// Apply the deflation operator `M(x) = Π_j (1/‖d_j‖² + 1)`,
/// `d_j = (x - r_j)/s_j`, to a block's residuals `F` and Jacobian `J`:
/// `G = M F`, `∂G = M J + F ∇Mᵀ`. `G` vanishes where `F` does, except at
/// the deflated roots, which repel Newton's iteration.
fn deflate(roots: &[(Vec<f64>, Vec<f64>)], b: &PBlock, x: &[f64], r: &mut [f64], jac: Option<&mut [f64]>) {
    let n = b.vars.len();
    let mut m = 1.0;
    let mut glog = vec![0.0; n]; // ∇ ln M
    for (root, s) in roots {
        let d: Vec<f64> = (0..n).map(|k| (x[b.vars[k] as usize] - root[k]) / s[k]).collect();
        let q = d.iter().map(|v| v * v).sum::<f64>().max(1e-300);
        let mj = 1.0 / q + 1.0;
        m *= mj;
        for k in 0..n {
            glog[k] += (-2.0 * d[k] / (q * q * s[k])) / mj;
        }
    }
    if let Some(j) = jac {
        for i in 0..n {
            for c in 0..n {
                j[i * n + c] = m * (j[i * n + c] + r[i] * glog[c]);
            }
        }
    }
    r.iter_mut().for_each(|v| *v *= m);
}

/// Max relative residual of the original equations of a block.
fn true_residual(ctx: &mut Ctx, b: &PBlock, x: &[f64]) -> f64 {
    let mut m = 0.0f64;
    for &e in &b.eqs {
        // NaN must not pass as converged (f64::max ignores NaN)
        match ctx.resid(e, x) {
            Some(v) if v.is_finite() => m = m.max(v.abs()),
            _ => return f64::INFINITY,
        }
    }
    m
}

fn norm2(r: &[f64]) -> f64 {
    r.iter().map(|v| v * v).sum::<f64>()
}

fn newton(ctx: &mut Ctx, b: &PBlock, x: &mut [f64], opts: &SolveOptions) -> BlockReport {
    let n = b.vars.len();
    let mut r = vec![0.0; n];
    let mut jac = vec![0.0; n * n];
    let mut dx = vec![0.0; n];
    let mut x_old = vec![0.0; n];
    let mut r_try = vec![0.0; n];
    let mut order = b.by_cost.clone();
    let bounds: Vec<(f64, f64)> = b.vars.iter().map(|v| ctx.model.bounds.get(v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY))).collect();
    let mut lambda = 0.0f64; // LM damping
    let mut it = 0;
    let mut scl = vec![0.0; n];
    let fail = |it, res: f64, m: String| BlockReport { size: n, iterations: it, residual: res, converged: false, explicit: false, message: Some(m) };

    if let Err(e) = block_eval(ctx, b, x, &mut r, Some(&mut jac), &mut scl) {
        // try to move away from a bad initial point (e.g. guesses of 1)
        return fail(0, f64::NAN, format!("cannot evaluate at the initial guess: {e}"));
    }
    let mut f = norm2(&r);
    loop {
        let maxr = true_residual(ctx, b, x);
        opts.residual(maxr);
        if maxr <= opts.rtol {
            return BlockReport { size: n, iterations: it, residual: maxr, converged: true, explicit: false, message: None };
        }
        if it >= opts.max_iter {
            return fail(it, maxr, format!("no convergence after {it} iterations (residual {maxr:.3e})"));
        }
        if ctx.stop(opts) {
            return fail(it, maxr, format!("stopped after {it} iterations (residual {maxr:.3e})"));
        }
        it += 1;
        // Newton step  J dx = -r  (LM if singular)
        let ok = if lambda == 0.0 { lu_solve(&jac, &r, &mut dx, n) } else { false };
        if !ok {
            lambda = if lambda == 0.0 { 1e-6 } else { (lambda * 10.0).min(1e6) };
            lm_step(&jac, &r, &mut dx, n, lambda);
        }
        // line search
        for k in 0..n {
            x_old[k] = x[b.vars[k] as usize];
        }
        let slope = -2.0 * f; // directional derivative of |r|^2 along a Newton step
        let mut t = 1.0;
        let mut accepted = false;
        for _ in 0..40 {
            for k in 0..n {
                let v = (x_old[k] + t * dx[k]).clamp(bounds[k].0, bounds[k].1);
                x[b.vars[k] as usize] = v;
            }
            let (armijo, decrease) = (f + 1e-4 * t * slope.min(0.0), f * (1.0 - 1e-4 * t));
            if trial_eval(ctx, b, &mut order, x, &mut r_try, &scl, armijo.max(decrease)).is_some() {
                let ft = norm2(&r_try);
                if ft <= armijo || ft < decrease {
                    accepted = true;
                    break;
                }
            }
            t *= 0.5;
        }
        if !accepted {
            // restore, try stronger damping next
            for k in 0..n {
                x[b.vars[k] as usize] = x_old[k];
            }
            if r.iter().all(|v| v.abs() <= 1e-13) {
                // the equations as written must hold too: the form with the
                // denominators cleared can vanish where they cannot be evaluated
                let maxr = true_residual(ctx, b, x);
                if maxr <= opts.rtol.sqrt() {
                    return BlockReport { size: n, iterations: it, residual: maxr, converged: true, explicit: false, message: Some("converged at machine precision".into()) };
                }
                return fail(
                    it,
                    maxr,
                    format!("reached a point where the equations as written do not hold (residual {maxr:.3e}): a denominator is zero there; give guess values or bounds"),
                );
            }
            if lambda >= 1e6 {
                let maxr = r.iter().fold(0.0f64, |m, v| m.max(v.abs()));
                return fail(it, maxr, format!("line search failed (residual {maxr:.3e}); check guess values or bounds"));
            }
            lambda = if lambda == 0.0 { 1e-3 } else { lambda * 10.0 };
            continue;
        }
        lambda = (lambda * 0.1).max(0.0);
        if lambda < 1e-9 {
            lambda = 0.0;
        }
        // refresh scales every few iterations (the start point may be poor)
        if it % 8 == 0 {
            scl.iter_mut().for_each(|s| *s = 0.0);
        }
        if let Err(e) = block_eval(ctx, b, x, &mut r, Some(&mut jac), &mut scl) {
            return fail(it, f64::NAN, e);
        }
        let fnew = norm2(&r);
        // stagnation: tiny step and tiny change
        let step = (0..n).map(|k| (t * dx[k]).abs() / x_old[k].abs().max(1e-8)).fold(0.0f64, f64::max);
        f = fnew;
        if step < 1e-15 && f.sqrt() > opts.rtol {
            let maxr = true_residual(ctx, b, x);
            if maxr < opts.rtol.sqrt() {
                return BlockReport { size: n, iterations: it, residual: maxr, converged: true, explicit: false, message: Some("converged to reduced tolerance".into()) };
            }
            return fail(it, maxr, format!("stagnated (residual {maxr:.3e})"));
        }
    }
}

/// Solve `J dx = -r` (dense, partial pivoting). Public helper for studies.
pub fn dense_solve(jac: &[f64], r: &[f64], dx: &mut [f64], n: usize) -> bool {
    lu_solve(jac, r, dx, n)
}

/// Dense LU with partial pivoting; solves `J dx = -r`. Returns false if singular.
fn lu_solve(jac: &[f64], r: &[f64], dx: &mut [f64], n: usize) -> bool {
    if n == 1 {
        if jac[0] == 0.0 || !jac[0].is_finite() {
            return false;
        }
        dx[0] = -r[0] / jac[0];
        return dx[0].is_finite();
    }
    let mut a = jac.to_vec();
    let mut b: Vec<f64> = r.iter().map(|v| -v).collect();
    let maxabs = a.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if maxabs == 0.0 || !maxabs.is_finite() {
        return false;
    }
    for k in 0..n {
        let (mut p, mut pv) = (k, a[k * n + k].abs());
        for i in k + 1..n {
            let v = a[i * n + k].abs();
            if v > pv {
                p = i;
                pv = v;
            }
        }
        if pv <= 1e-14 * maxabs {
            return false;
        }
        if p != k {
            for c in 0..n {
                a.swap(k * n + c, p * n + c);
            }
            b.swap(k, p);
        }
        let d = a[k * n + k];
        for i in k + 1..n {
            let f = a[i * n + k] / d;
            if f != 0.0 {
                a[i * n + k] = 0.0;
                for c in k + 1..n {
                    a[i * n + c] -= f * a[k * n + c];
                }
                b[i] -= f * b[k];
            }
        }
    }
    for k in (0..n).rev() {
        let mut s = b[k];
        for c in k + 1..n {
            s -= a[k * n + c] * dx[c];
        }
        dx[k] = s / a[k * n + k];
    }
    dx.iter().all(|v| v.is_finite())
}

/// Levenberg–Marquardt step: (JᵀJ + λ diag(JᵀJ) + λ I) dx = -Jᵀ r
fn lm_step(jac: &[f64], r: &[f64], dx: &mut [f64], n: usize, lambda: f64) {
    let mut a = vec![0.0; n * n];
    let mut g = vec![0.0; n];
    // each sum over the rows k in ascending order, a row at a time: most
    // entries of a row are zero and add nothing (unless the other is not
    // finite)
    let finite = jac.iter().all(|v| v.is_finite());
    for (row, rk) in jac.chunks_exact(n).zip(r) {
        for i in 0..n {
            if row[i] == 0.0 && finite {
                continue;
            }
            for (s, v) in a[i * n..(i + 1) * n].iter_mut().zip(row) {
                *s += row[i] * v;
            }
        }
        for (s, v) in g.iter_mut().zip(row) {
            *s += v * rk;
        }
    }
    for i in 0..n {
        a[i * n + i] += lambda * (a[i * n + i] + 1.0);
    }
    if !lu_solve(&a, &g, dx, n) {
        for i in 0..n {
            dx[i] = -g[i] / (a[i * n + i].max(1e-300));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compile, CompileOptions};

    /// The tearing sweep of every block (causal order, tears, leftover
    /// equations, by equation text and variable name) for the equations of
    /// `src` arranged in the order `perm`.
    fn sweeps(src: &str, perm: &[usize]) -> Vec<(Vec<(String, String)>, Vec<String>, Vec<String>)> {
        let mut model = compile(src, &CompileOptions::default());
        assert!(!model.has_errors(), "{:?}", model.diagnostics);
        let mut slots: Vec<Option<_>> = std::mem::take(&mut model.eqs).into_iter().map(Some).collect();
        model.eqs = perm.iter().map(|&i| slots[i].take().unwrap()).collect();
        let opts = SolveOptions::default();
        let plan = Plan::new(&model, &[]);
        let mut ctx = Ctx::new(&model);
        let known = vec![false; model.vars.len()];
        let mut out = Vec::new();
        for b in plan.blocks.iter().filter(|b| b.eqs.len() > 1) {
            let mut x = initial_values(&model, &opts);
            let span = state_span(&model, &x, &known);
            let mut rec = SweepOrder::default();
            tearing_sweep(&mut ctx, b, &mut x, &known, 0, &span, &mut rec);
            let eq = |i: usize| model.eqs[b.eqs[i] as usize].label.clone();
            let var = |k: usize| model.vars[b.vars[k] as usize].name.clone();
            out.push((rec.steps.iter().map(|&(i, k)| (eq(i), var(k))).collect(), rec.tears.iter().map(|&k| var(k)).collect(), rec.left.iter().map(|&i| eq(i)).collect()));
        }
        out.sort();
        out
    }

    /// The robust start-up does not depend on the order in which the
    /// equations are written: every arrangement of the script tears the same
    /// variables and solves the same equation for the same unknown.
    #[test]
    fn tearing_sweep_does_not_depend_on_equation_order() {
        // a ring of equations with three unknowns each: structurally
        // symmetric, so every tear is a tie between equals; plus a
        // temperature-pressure pair, where the kind of quantity decides
        let src = "a*b = 1 + c\nb*c = 2 + d\nc*d = 3 + e\nd*e = 4 + f\ne*f = 5 + a\nf*a = 6 + b\n\
                   T = 300 [K] + P/(1 [bar])*1 [K] + y; y*y = P/(1 [bar]) + 1; P = y*1 [bar] + 2 [bar]\n";
        let n = compile(src, &CompileOptions::default()).eqs.len();
        let orders: Vec<Vec<usize>> = vec![
            (0..n).collect(),
            (0..n).rev().collect(),
            (0..n).filter(|i| i % 2 == 1).chain((0..n).filter(|i| i % 2 == 0)).collect(),
            (0..n).map(|i| (i * 7 + 3) % n).collect::<Vec<_>>(),
        ];
        let first = sweeps(src, &orders[0]);
        assert!(first.iter().any(|s| !s.1.is_empty()), "the example has no torn block");
        for p in &orders[1..] {
            let mut q = p.clone();
            q.sort_unstable();
            q.dedup();
            if q.len() != n {
                continue; // not a permutation for this n
            }
            assert_eq!(sweeps(src, p), first);
        }
    }

    /// The residuals of the line search are those of the full evaluation,
    /// bit by bit, evaluated in one thread or several, and a point is given
    /// up only when its norm exceeds the limit.
    #[test]
    fn trial_point_matches_the_full_evaluation() {
        let src = "x1 + x2 = 5 + 0*w\nx1*x2 = exp(-x3) + 6\nh1 = enthalpy(CO2, P=80, T=40 + x3)\nh2 = enthalpy(CO2, P=90, T=50 + x1)\n\
                   h3 = enthalpy(CO2, P=100, T=60 + x2)\nh4 = enthalpy(Water, P=2, T=150 + x3)\nh1 + h2 + h3 + h4 = 4000 + x1 + w\n\
                   s1 = entropy(CO2, P=80, h=h1 + x2)\nw = s1 + x3/10\n";
        let opts = CompileOptions { unit_system: Some(UnitSystem::engineering()), ..CompileOptions::default() };
        let model = compile(src, &opts);
        assert!(!model.has_errors(), "{:?}", model.diagnostics);
        let plan = Plan::new(&model, &[]);
        let b = plan.blocks.iter().max_by_key(|b| b.vars.len()).unwrap();
        assert!(b.vars.len() - b.calls >= 4, "the block has too few property calls");
        let n = b.vars.len();
        for (call_time, natural) in [(0.0, false), (1.0, false), (1.0, true)] {
            let mut ctx = Ctx { natural, call_time, ..Ctx::new(&model) };
            let x: Vec<f64> = model.vars.iter().enumerate().map(|(k, v)| if v.name.starts_with('h') { 420.0 + k as f64 } else { 1.5 + 0.3 * k as f64 }).collect();
            let (mut r, mut scl) = (vec![0.0; n], vec![0.0; n]);
            block_eval(&mut ctx, b, &x, &mut r, None, &mut scl).unwrap();
            let f = norm2(&r);
            let mut order = b.by_cost.clone();
            let mut rt = vec![0.0; n];
            assert!(trial_eval(&mut ctx, b, &mut order, &x, &mut rt, &scl, f).is_some());
            assert_eq!(r.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), rt.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
            ctx.call_time = call_time;
            assert!(trial_eval(&mut ctx, b, &mut order, &x, &mut rt, &scl, 0.999 * f).is_none());
            // the order changes, the set of equations does not
            let (mut p, mut q) = (order[..b.calls].to_vec(), b.by_cost[..b.calls].to_vec());
            p.sort_unstable();
            q.sort_unstable();
            assert_eq!(p, q);
        }
    }

    /// Levenberg-Marquardt step against the normal equations written out.
    #[test]
    fn lm_step_solves_the_damped_normal_equations() {
        let j = [2.0, 0.0, 1.0, 0.0, 3.0, -1.0, 4.0, 0.0, 0.5];
        let r = [1.0, -2.0, 0.5];
        let mut dx = [0.0; 3];
        lm_step(&j, &r, &mut dx, 3, 1e-2);
        for i in 0..3 {
            let a = |i: usize, k: usize| (0..3).map(|m| j[m * 3 + i] * j[m * 3 + k]).sum::<f64>();
            let lhs: f64 = (0..3).map(|k| (a(i, k) + if i == k { 1e-2 * (a(i, i) + 1.0) } else { 0.0 }) * dx[k]).sum();
            let g: f64 = (0..3).map(|m| j[m * 3 + i] * r[m]).sum();
            assert!((lhs + g).abs() < 1e-12, "{lhs} {g}");
        }
    }
}
