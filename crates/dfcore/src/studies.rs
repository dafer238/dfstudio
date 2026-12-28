//! Studies built on top of the block solver: parametric tables, goal seek,
//! optimisation and control loops.
//!
//! Every study works by *fixing* some variables (inputs chosen by the study)
//! and *deactivating* the equations that set those variables to constants in
//! the script (`P[7] = 282`). The structural plan is computed once and then
//! reused for every evaluation, and so are the blocks that none of the
//! inputs changes ([`Common`]): a study evaluation costs one solve of the
//! blocks that do change.
//!
//! Algorithms: Brent's bounded minimiser (Brent, *Algorithms for
//! Minimization without Derivatives*, Prentice-Hall 1973, ch. 5),
//! Nelder–Mead simplex (Nelder & Mead, *Computer Journal* 7(4):308–313,
//! 1965, doi:10.1093/comjnl/7.4.308), differential evolution DE/rand/1/bin
//! (Storn & Price, *J. Global Optimization* 11:341–359, 1997,
//! doi:10.1023/A:1008202821328), and the secant/bisection safeguarded root
//! finder of Brent (1973, ch. 4) for one-dimensional goal seek.

use crate::compile::Model;
use crate::solver::{initial_values, solve_common, solve_with_common, solve_with_plan, start_values, Common, Plan, Progress, Solution, SolveOptions};
use crate::tape::{Scratch, VarId};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;

/// Equations whose only variable is `v` (e.g. `x = 5 [bar]`).
pub fn constant_eqs_of(model: &Model, v: VarId) -> Vec<u32> {
    model.eqs.iter().enumerate().filter(|(_, e)| e.vars.len() == 1 && e.vars[0] == v).map(|(i, _)| i as u32).collect()
}

/// Value of `v` as set by its constant equation, if any.
pub fn script_value(model: &Model, v: VarId) -> Option<f64> {
    let e = *constant_eqs_of(model, v).first()?;
    let eq = &model.eqs[e as usize];
    // residual is linear in v for `v = c`: evaluate at 0 and 1
    let mut s = Scratch::default();
    let mut x = vec![0.0; model.vars.len()];
    let r0 = eq.tape.eval(eq.root, &x, &mut s).ok()?;
    x[v as usize] = 1.0;
    let r1 = eq.tape.eval(eq.root, &x, &mut s).ok()?;
    let d = r1 - r0;
    (d != 0.0).then(|| -r0 / d)
}

/// An error if a study would vary a variable whose value the script uses to
/// lay out its equations (see [`Model::structural`]): the ranges and indices
/// would keep the value of the script, and the results would be wrong.
fn check_varied(model: &Model, inputs: &[VarId]) -> Result<(), String> {
    match inputs.iter().find(|v| model.structural.contains(v)) {
        Some(v) => Err(format!(
            "{} sets a Duplicate or Sum range or an array index, which are fixed when the script is compiled, so it cannot be varied: change its value in the script",
            model.vars[*v as usize].display
        )),
        None => Ok(()),
    }
}

/// A reusable evaluator: fix `inputs`, solve the rest.
pub struct Study<'m> {
    pub model: &'m Model,
    pub plan: Plan,
    pub inputs: Vec<VarId>,
    pub base: Vec<f64>,
    pub opts: SolveOptions,
    /// The blocks that no input changes, solved once.
    common: Common,
}

impl<'m> Study<'m> {
    pub fn new(model: &'m Model, inputs: &[VarId], opts: &SolveOptions, warm: Option<&[f64]>) -> Result<Study<'m>, String> {
        let mut inactive = Vec::new();
        for &v in inputs {
            inactive.extend(constant_eqs_of(model, v));
        }
        let plan = Plan::with_inactive(model, inputs, &inactive);
        let st = &plan.structure;
        if !st.redundant.is_empty() {
            let names: Vec<String> = inputs.iter().filter(|v| st.var_block[**v as usize].is_none()).map(|v| model.vars[*v as usize].display.clone()).collect();
            return Err(format!(
                "the system is over-specified when these inputs are fixed ({} extra equation(s)); an input is probably computed by other equations{}",
                st.redundant.len(),
                if names.is_empty() { String::new() } else { format!(": {}", names.join(", ")) }
            ));
        }
        if st.dof > 0 {
            let pending: Vec<&str> =
                st.var_status.iter().enumerate().filter(|(_, s)| **s == crate::VarStatus::UnderDetermined).take(8).map(|(i, _)| model.vars[i].display.as_str()).collect();
            return Err(format!("{} degree(s) of freedom remain with these inputs (undetermined: {})", st.dof, pending.join(", ")));
        }
        let base = start_values(model, opts, warm).0;
        let common = solve_common(model, &plan, inputs, &base, opts);
        Ok(Study { model, plan, inputs: inputs.to_vec(), base, opts: opts.clone(), common })
    }

    /// Solve with `vals` for the inputs, starting from `x` (updated in place).
    pub fn eval_from(&self, vals: &[f64], x: &mut [f64]) -> Solution {
        self.eval_with(vals, x, &self.opts)
    }

    /// As [`Study::eval_from`], with other solver options.
    pub fn eval_with(&self, vals: &[f64], x: &mut [f64], opts: &SolveOptions) -> Solution {
        for (k, v) in self.inputs.iter().enumerate() {
            x[*v as usize] = vals[k];
        }
        solve_with_common(self.model, &self.plan, Some(&self.common), x, opts)
    }

    /// Whether an evaluation that failed fails from any start values: no
    /// block up to the first that failed is solved by iteration.
    fn fails_from_any_start(&self, s: &Solution) -> bool {
        let first = s.blocks.iter().position(|b| !b.converged).map_or(s.blocks.len(), |k| k + 1);
        s.blocks[..first].iter().enumerate().all(|(k, b)| b.explicit || self.common.has(k))
    }

    pub fn eval(&self, vals: &[f64]) -> Solution {
        let mut x = self.base.clone();
        self.eval_from(vals, &mut x)
    }
}

// ------------------------------------------------------------------ parametric

/// A solved row of a parametric table: what the table needs of its
/// [`Solution`], without the reports and residuals of every block.
#[derive(Debug, Clone)]
pub struct Row {
    pub x: Vec<f64>,
    /// Which variables hold a computed (or fixed) value.
    pub known: Vec<bool>,
    pub converged: bool,
    pub max_residual: f64,
    pub message: String,
}

impl From<Solution> for Row {
    fn from(s: Solution) -> Row {
        Row { x: s.x, known: s.known, converged: s.converged, max_residual: s.max_residual, message: s.message }
    }
}

/// Live state of a running parametric table ([`parametric_with`]).
#[derive(Debug, Default)]
pub struct ParamProgress {
    /// Rows in the table, rows finished, and those of them not converged.
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    /// Start of the table.
    pub started: Option<Instant>,
    /// Rows being solved now: row index (from 0), its start, and the live
    /// state of its solver.
    pub running: Vec<(usize, Instant, Progress)>,
    /// Solutions of the rows finished so far, in row order.
    pub finished: Vec<Option<Arc<Row>>>,
}

pub type ParamHandle = Arc<Mutex<ParamProgress>>;

/// Solve one row per entry of `rows` (values of `inputs`, in model units).
pub fn parametric(model: &Model, inputs: &[VarId], rows: &[Vec<f64>], opts: &SolveOptions, warm: Option<&[f64]>) -> Result<Vec<Arc<Row>>, String> {
    parametric_with(model, inputs, rows, opts, warm, None)
}

/// [`parametric`], reporting each row as it starts and finishes to
/// `progress`.
///
/// The rows are solved from coarse to fine ([`schedule`]): first a few rows
/// spread over the table, then the row halfway between each two solved ones,
/// and so on. Of the first rows, only the one nearest the base point starts
/// from it. The others follow one another away from that one, each from the
/// linear extrapolation of the last two solved, otherwise from the last: far
/// from the base point, a start from it may converge to another solution of
/// the equations, such as the trivial one without flow. A row between two
/// others on a line of the input space starts from the linear interpolation
/// of their solutions, otherwise from the nearer one (continuation with a
/// first-order predictor; Allgower & Georg, *Introduction to Numerical
/// Continuation Methods*, SIAM 2003, ch. 2). These starts are first tried
/// with a short Newton run only; a row that fails from them is solved again
/// with the robust start-up from the nearest solved row, and at last from
/// the base point.
///
/// Where a row starts from depends only on its position in the table, never
/// on the number of threads or on which row finishes first, so neither do
/// the results. Once `opts.cancel` is set, the rows not yet started are
/// returned unsolved.
pub fn parametric_with(
    model: &Model,
    inputs: &[VarId],
    rows: &[Vec<f64>],
    opts: &SolveOptions,
    warm: Option<&[f64]>,
    progress: Option<&ParamHandle>,
) -> Result<Vec<Arc<Row>>, String> {
    // an input kept at its value in the script changes nothing
    let varied: Vec<VarId> = inputs
        .iter()
        .enumerate()
        .filter(|(k, v)| model.structural.contains(v) && script_value(model, **v).is_none_or(|c| rows.iter().any(|r| (r[*k] - c).abs() > 1e-9 * c.abs().max(1.0))))
        .map(|(_, v)| *v)
        .collect();
    check_varied(model, &varied)?;
    let study = Study::new(model, inputs, opts, warm)?;
    let report = |f: &mut dyn FnMut(&mut ParamProgress)| {
        if let Some(p) = progress {
            if let Ok(mut g) = p.lock() {
                f(&mut g);
            }
        }
    };
    report(&mut |p| {
        p.total = rows.len();
        p.started = Some(Instant::now());
        p.finished = vec![None; rows.len()];
    });
    let scale = InputScale::new(rows);
    let steps = schedule(rows.len(), |i| {
        let base: Vec<f64> = inputs.iter().map(|v| study.base[*v as usize]).collect();
        scale.dist(&rows[i], &base)
    });
    let deps: Vec<Vec<usize>> = {
        // the job that leaves each row solved, and the one that follows to it
        let (mut solves, mut follows) = (vec![0; rows.len()], vec![0; rows.len()]);
        for (k, s) in steps.iter().enumerate() {
            match s {
                Step::Follow { row, .. } => follows[*row] = k,
                Step::Finish { row } | Step::Between { row, .. } => solves[*row] = k,
            }
        }
        let of = |s: &Step| match *s {
            Step::Follow { after, .. } => after.map(|a| follows[a]).into_iter().collect(),
            Step::Finish { row } => vec![follows[row]],
            Step::Between { a, b, .. } => vec![solves[a], solves[b]],
        };
        steps.iter().map(of).collect()
    };
    let solved: Vec<OnceLock<Tried>> = rows.iter().map(|_| OnceLock::new()).collect();
    // the last two rows solved on the way to each of the first rows, itself
    // included, the nearer first: only these are looked at, never what other
    // threads may have solved meanwhile
    let trails: Vec<OnceLock<Vec<usize>>> = rows.iter().map(|_| OnceLock::new()).collect();
    run_jobs(&deps, &|k| {
        let row = steps[k].row();
        if matches!(steps[k], Step::Finish { .. }) && solved[row].get().is_some() {
            return;
        }
        let live: Progress = Default::default();
        let ropts = SolveOptions { progress: Some(live.clone()), ..opts.clone() };
        if !opts.cancelled() {
            report(&mut |p| p.running.push((row, Instant::now(), live.clone())));
        }
        let at = |i: usize| (i, &*solved[i].get().expect("solved before").row);
        let trail = |i: usize| trails[i].get().expect("followed before").clone();
        let t = match steps[k] {
            Step::Follow { after, .. } => {
                let mut on = after.map(&trail).unwrap_or_default();
                let near = Near::new(rows, row, on.iter().map(|i| at(*i)).collect(), &scale);
                let t = match after {
                    None => Some(solve_fully(&study, &rows[row], &near, &ropts)),
                    Some(_) => solve_quickly(&study, rows, row, &near, AHEAD, &ropts),
                };
                if t.as_ref().is_some_and(|t| t.row.converged) {
                    on.insert(0, row);
                    on.truncate(2);
                }
                let _ = trails[row].set(on);
                t
            }
            Step::Finish { .. } => {
                let near = Near::new(rows, row, trail(row).into_iter().map(at).collect(), &scale);
                Some(solve_fully(&study, &rows[row], &near, &ropts))
            }
            Step::Between { a, b, .. } => {
                let near = Near::new(rows, row, [a, b].map(at).into_iter().filter(|(_, s)| s.converged).collect(), &scale);
                Some(solve_quickly(&study, rows, row, &near, BETWEEN, &ropts).unwrap_or_else(|| solve_fully(&study, &rows[row], &near, &ropts)))
            }
        };
        report(&mut |p| {
            p.running.retain(|(i, ..)| *i != row);
            if let Some(t) = &t {
                p.done += 1;
                p.failed += usize::from(!t.row.converged);
                p.finished[row] = Some(t.row.clone());
            }
        });
        if let Some(t) = t {
            let _ = solved[row].set(t);
        }
    });
    let mut out: Vec<Tried> = solved.into_iter().map(|c| c.into_inner().expect("every row is solved")).collect();
    retry_from_neighbours(&study, rows, opts, &scale, &mut out, &report);
    Ok(out.into_iter().map(|t| t.row).collect())
}

/// Applies an update to the live progress of a table, if any.
type Report<'a> = dyn Fn(&mut dyn FnMut(&mut ParamProgress)) + Sync + 'a;

/// A job of a table.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// Solve one of the first rows from the rows solved on the way to
    /// `after`, with a short Newton run; `None`: from the base point.
    Follow { row: usize, after: Option<usize> },
    /// Solve a first row where [`Step::Follow`] did not, with the robust
    /// start-up. It is a job of its own so that a region without solutions,
    /// where that takes long, does not hold up the rows that follow.
    Finish { row: usize },
    /// Solve a row between two solved ones.
    Between { row: usize, a: usize, b: usize },
}

impl Step {
    fn row(self) -> usize {
        match self {
            Step::Follow { row, .. } | Step::Finish { row } | Step::Between { row, .. } => row,
        }
    }
}

/// Number of first rows, at most (and one more: the last row).
const FIRST_ROWS: usize = 16;

/// The jobs that solve the `n` rows of a table: every `stride`-th row and
/// the last, one after another in both directions from the one nearest the
/// base point (`dist`), then the rows halfway between them, and so on.
fn schedule(n: usize, dist: impl Fn(usize) -> f64) -> Vec<Step> {
    let Some(last) = n.checked_sub(1) else { return Vec::new() };
    let stride = n.div_ceil(FIRST_ROWS).next_power_of_two().max(2);
    let first: Vec<usize> = (0..last).step_by(stride).chain([last]).collect();
    let start = (0..first.len()).min_by(|a, b| dist(first[*a]).total_cmp(&dist(first[*b]))).unwrap_or(0);
    let mut out = vec![Step::Follow { row: first[start], after: None }];
    // the two directions in turns, so that both advance
    for d in 1..first.len() {
        if let Some(k) = start.checked_sub(d) {
            out.push(Step::Follow { row: first[k], after: Some(first[k + 1]) });
        }
        if let Some(row) = first.get(start + d) {
            out.push(Step::Follow { row: *row, after: Some(first[start + d - 1]) });
        }
    }
    out.extend(first.iter().map(|row| Step::Finish { row: *row }));
    let mut h = stride / 2;
    while h > 0 {
        out.extend((h..last).step_by(2 * h).map(|row| Step::Between { row, a: row - h, b: (row + h).min(last) }));
        h /= 2;
    }
    out
}

/// Run job `k` for every `k`, on as many threads as rayon uses, each once
/// the jobs in `deps[k]` (all smaller than `k`) are done; the first ready job
/// goes first.
///
/// Not on rayon's own threads: a job that waits there for a parallel part of
/// its own (the gradient of a costly function) may be given another job
/// meanwhile, which then counts against the time limit of the first.
fn run_jobs(deps: &[Vec<usize>], job: &(dyn Fn(usize) + Sync)) {
    struct Queue {
        ready: BTreeSet<usize>,
        waits: Vec<usize>,
        left: usize,
        /// Threads waiting for a job.
        idle: usize,
        /// A job panicked: the others stop (the panic is passed on).
        broken: bool,
    }
    struct Guard<'a>(&'a Mutex<Queue>, &'a Condvar);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                self.0.lock().unwrap_or_else(|e| e.into_inner()).broken = true;
                self.1.notify_all();
            }
        }
    }
    let n = deps.len();
    let mut next = vec![Vec::new(); n];
    for (k, d) in deps.iter().enumerate() {
        d.iter().for_each(|i| next[*i].push(k));
    }
    let waits: Vec<usize> = deps.iter().map(|d| d.len()).collect();
    let ready = (0..n).filter(|k| waits[*k] == 0).collect();
    let queue = Mutex::new(Queue { ready, waits, left: n, idle: 0, broken: false });
    let wake = Condvar::new();
    let work = || {
        let _guard = Guard(&queue, &wake);
        let lock = || queue.lock().unwrap_or_else(|e| e.into_inner());
        let mut q = lock();
        loop {
            if q.left == 0 || q.broken {
                return;
            }
            let Some(k) = q.ready.pop_first() else {
                q.idle += 1;
                q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                q.idle -= 1;
                continue;
            };
            drop(q);
            job(k);
            q = lock();
            q.left -= 1;
            let mut new = 0;
            for &m in &next[k] {
                q.waits[m] -= 1;
                if q.waits[m] == 0 {
                    q.ready.insert(m);
                    new += 1;
                }
            }
            // this thread takes one of the new jobs itself
            if q.left == 0 {
                wake.notify_all();
            } else {
                (1..new.min(q.idle + 1)).for_each(|_| wake.notify_one());
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..rayon::current_num_threads().min(n) {
            s.spawn(work);
        }
        work();
    });
}

/// Distances between rows: over the inputs, each scaled by its range in the
/// table.
struct InputScale(Vec<f64>);

impl InputScale {
    fn new(rows: &[Vec<f64>]) -> InputScale {
        let nin = rows.first().map_or(0, |r| r.len());
        InputScale(
            (0..nin)
                .map(|k| {
                    let (lo, hi) = rows.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), r| (lo.min(r[k]), hi.max(r[k])));
                    if hi > lo && (hi - lo).is_finite() {
                        hi - lo
                    } else {
                        1.0
                    }
                })
                .collect(),
        )
    }
    /// Squared distance.
    fn dist(&self, a: &[f64], b: &[f64]) -> f64 {
        a.iter().zip(b).zip(&self.0).map(|((a, b), s)| ((a - b) / s).powi(2)).sum()
    }
}

/// A row and what was tried for it.
struct Tried {
    row: Arc<Row>,
    /// Distance of the nearest converged row it was started from.
    from: f64,
    /// It fails whatever the start values.
    hopeless: bool,
}

/// The solved rows a row can start from, at most two.
struct Near<'a> {
    rows: Vec<(usize, &'a Row)>,
    /// The nearest of them, and its distance.
    nearest: Option<&'a Row>,
    from: f64,
}

impl<'a> Near<'a> {
    fn new(rows: &[Vec<f64>], i: usize, near: Vec<(usize, &'a Row)>, scale: &InputScale) -> Near<'a> {
        let (mut from, mut nearest) = (f64::INFINITY, None);
        for (k, s) in &near {
            let d = scale.dist(&rows[i], &rows[*k]);
            if d < from {
                (from, nearest) = (d, Some(*s));
            }
        }
        Near { rows: near, nearest, from }
    }
    fn tried(&self, s: Solution, hopeless: bool) -> Tried {
        Tried { row: Arc::new(s.into()), from: self.from, hopeless }
    }
}

/// Solve row `i` with short Newton runs: from the solution predicted from
/// the two rows near it, if it lies within `range` of them ([`predict`]),
/// then from the nearest. `None` if neither converges.
fn solve_quickly(study: &Study, rows: &[Vec<f64>], i: usize, near: &Near, range: (f64, f64), opts: &SolveOptions) -> Option<Tried> {
    let quick = SolveOptions { robust_seconds: 0.0, max_iter: opts.max_iter.min(20), ..opts.clone() };
    let predicted = || match near.rows[..] {
        [(a, xa), (b, xb)] => predict(&rows[a], &xa.x, &rows[b], &xb.x, &rows[i], range),
        _ => None,
    };
    let starts: [&dyn Fn() -> Option<Vec<f64>>; 2] = [&predicted, &|| near.nearest.map(|s| s.x.clone())];
    for mut x in starts.iter().filter_map(|f| f()) {
        let s = study.eval_with(&rows[i], &mut x, &quick);
        if s.converged || opts.cancelled() {
            return Some(near.tried(s, false));
        }
        if study.fails_from_any_start(&s) {
            return Some(near.tried(s, true));
        }
    }
    None
}

/// Solve the row of inputs `r` with the robust start-up, from the nearest
/// solved row, then from the base point.
fn solve_fully(study: &Study, r: &[f64], near: &Near, opts: &SolveOptions) -> Tried {
    let mut failed: Option<Solution> = None;
    for start in near.nearest.map(|s| &s.x).into_iter().chain([&study.base]) {
        let mut x = start.clone();
        let s = study.eval_with(r, &mut x, opts);
        if s.converged || opts.cancelled() {
            return near.tried(s, false);
        }
        let hopeless = study.fails_from_any_start(&s);
        let s = failed.take().unwrap_or(s);
        if hopeless {
            return near.tried(s, true);
        }
        failed = Some(s);
    }
    near.tried(failed.expect("tried from the base point"), false)
}

/// Passes of [`retry_from_neighbours`] at most.
const RETRY_PASSES: usize = 3;

/// Second pass of [`parametric_with`]: each row that did not converge is
/// solved again from the solution of the nearest converged row (inputs
/// scaled by their range over the table), in parallel, and again while a
/// pass converges new rows. In a grid of two or more inputs the rows solved
/// first may lie far from the base point, and those around a row in the
/// table may be far from it over the inputs; a row that fails there usually
/// converges from a neighbour (natural-parameter continuation; Allgower &
/// Georg, *Introduction to Numerical Continuation Methods*, SIAM 2003,
/// ch. 1). A row is tried again only from a neighbour closer than the last
/// one, and for at most [`RETRY_PASSES`] passes, so that rows that have no
/// solution (an infeasible region) do not cost the table much more time.
fn retry_from_neighbours(study: &Study, rows: &[Vec<f64>], opts: &SolveOptions, scale: &InputScale, sols: &mut [Tried], report: &Report) {
    for _ in 0..RETRY_PASSES {
        if opts.cancelled() {
            return;
        }
        let failed: Vec<usize> = (0..rows.len()).filter(|i| !sols[*i].row.converged && !sols[*i].hopeless).collect();
        let good: Vec<usize> = (0..rows.len()).filter(|i| sols[*i].row.converged).collect();
        let nearest = |i: usize| {
            good.iter().map(|j| (*j, scale.dist(&rows[i], &rows[*j]))).fold(None, |m: Option<(usize, f64)>, c| match m {
                Some(m) if c.1.total_cmp(&m.1).is_ge() => Some(m),
                _ => Some(c),
            })
        };
        let jobs: Vec<(usize, usize, f64)> =
            failed.into_par_iter().filter_map(|i| nearest(i).map(|(j, d)| (i, j, d))).filter(|(i, _, d)| *d < sols[*i].from * (1.0 - 1e-9)).collect();
        if jobs.is_empty() {
            return;
        }
        for (i, _, d) in &jobs {
            sols[*i].from = *d;
        }
        let new: Vec<OnceLock<Arc<Row>>> = jobs.iter().map(|_| OnceLock::new()).collect();
        let done: &[Tried] = sols;
        run_jobs(&vec![Vec::new(); jobs.len()], &|k| {
            if opts.cancelled() {
                return;
            }
            let (i, j, _) = jobs[k];
            let live: Progress = Default::default();
            let ropts = SolveOptions { progress: Some(live.clone()), ..opts.clone() };
            report(&mut |p| p.running.push((i, Instant::now(), live.clone())));
            let mut x = done[j].row.x.clone();
            let s: Arc<Row> = Arc::new(study.eval_with(&rows[i], &mut x, &ropts).into());
            report(&mut |p| {
                p.running.retain(|(r, ..)| *r != i);
                if s.converged {
                    p.failed = p.failed.saturating_sub(1);
                    p.finished[i] = Some(s.clone());
                }
            });
            if s.converged {
                let _ = new[k].set(s);
            }
        });
        let mut any = false;
        for ((i, ..), s) in jobs.iter().zip(new) {
            if let Some(s) = s.into_inner() {
                sols[*i].row = s;
                any = true;
            }
        }
        if !any {
            return;
        }
    }
}

/// Positions between two rows, and ahead of the first of them, seen from
/// the second, by at most twice their distance ([`predict`]).
const BETWEEN: (f64, f64) = (0.0, 1.0);
const AHEAD: (f64, f64) = (-2.0, 0.0);

/// The solution at the inputs `r` on the straight line through two solved
/// rows; `None` unless `r` lies on the line through `ra` (position 0) and
/// `rb` (position 1), within `range`.
fn predict(ra: &[f64], xa: &[f64], rb: &[f64], xb: &[f64], r: &[f64], range: (f64, f64)) -> Option<Vec<f64>> {
    let d: Vec<f64> = rb.iter().zip(ra).map(|(b, a)| b - a).collect();
    let dd: f64 = d.iter().map(|v| v * v).sum();
    if dd == 0.0 || !dd.is_finite() {
        return None;
    }
    let t = r.iter().zip(ra).zip(&d).map(|((r, a), d)| (r - a) * d).sum::<f64>() / dd;
    // off the line, relative to the distance of the two rows
    let off: f64 = r.iter().zip(ra).zip(&d).map(|((r, a), d)| (r - a - t * d).powi(2)).sum::<f64>();
    if !(t > range.0 - 1e-9 && t < range.1 + 1e-9) || t == 0.0 || t == 1.0 || off > 1e-12 * dd {
        return None;
    }
    Some(xa.iter().zip(xb).map(|(a, b)| if a.is_finite() && b.is_finite() { a + t * (b - a) } else { *a }).collect())
}

// ------------------------------------------------------------------ goal seek

#[derive(Debug, Clone, Serialize)]
pub struct GoalResult {
    pub value: f64,
    pub solution: Solution,
    pub evaluations: usize,
    pub method: String,
}

/// Find the value of `vary` that makes `target_var == target`.
/// First tries the simultaneous formulation (swap: fix the target, free the
/// varied variable); if that is not structurally square or does not
/// converge, falls back to an outer safeguarded secant loop.
pub fn goal_seek(model: &Model, vary: VarId, target_var: VarId, target: f64, opts: &SolveOptions, warm: Option<&[f64]>) -> Result<GoalResult, String> {
    check_varied(model, &[vary])?;
    let x0 = warm.map(|w| w[vary as usize]).filter(|v| v.is_finite()).or_else(|| script_value(model, vary)).unwrap_or(opts.default_guess);
    // simultaneous
    let inactive = constant_eqs_of(model, vary);
    let plan = Plan::with_inactive(model, &[target_var], &inactive);
    if plan.structure.is_square() {
        let mut x = initial_values(model, opts);
        if let Some(w) = warm {
            for (i, v) in w.iter().enumerate() {
                if v.is_finite() {
                    x[i] = *v;
                }
            }
        }
        x[vary as usize] = x0;
        x[target_var as usize] = target;
        let sol = solve_with_plan(model, &plan, &mut x, opts);
        if sol.converged {
            return Ok(GoalResult { value: sol.x[vary as usize], solution: sol, evaluations: 1, method: "simultaneous".into() });
        }
    }
    // outer loop
    let study = Study::new(model, &[vary], opts, warm)?;
    let mut evals = 0;
    let mut last: Option<Solution> = None;
    let mut f = |v: f64, last: &mut Option<Solution>| -> Option<f64> {
        evals += 1;
        let s = study.eval(&[v]);
        let y = s.x[target_var as usize];
        let ok = s.converged;
        *last = Some(s);
        ok.then_some(y - target)
    };
    let (a, fa) = (x0, f(x0, &mut last).ok_or("the model does not solve at the starting value")?);
    if fa == 0.0 {
        let s = last.unwrap();
        return Ok(GoalResult { value: a, solution: s, evaluations: evals, method: "outer secant".into() });
    }
    let bounds = model.bounds.get(&vary).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
    // secant iterations with step control
    let mut b = if x0 != 0.0 { x0 * 1.01 } else { 1e-3 };
    b = b.clamp(bounds.0, bounds.1);
    let mut fb = f(b, &mut last).ok_or("the model does not solve near the starting value")?;
    let (mut a, mut fa) = (a, fa);
    for _ in 0..100 {
        let tol = opts.rtol.max(1e-12) * target.abs().max(1.0);
        if fb.abs() <= tol * 10.0 {
            let s = last.unwrap();
            return Ok(GoalResult { value: b, solution: s, evaluations: evals, method: "outer secant".into() });
        }
        let denom = fb - fa;
        let mut c = if denom != 0.0 { b - fb * (b - a) / denom } else { b * 1.1 + 1e-3 };
        // limit the step to 4x the previous one
        let maxstep = 4.0 * (b - a).abs().max(1e-9 * b.abs().max(1.0));
        c = c.clamp(b - maxstep, b + maxstep).clamp(bounds.0, bounds.1);
        let mut fc = f(c, &mut last);
        let mut tries = 0;
        while fc.is_none() && tries < 20 {
            c = 0.5 * (b + c);
            fc = f(c, &mut last);
            tries += 1;
        }
        let Some(fcv) = fc else { return Err("goal seek: model fails to solve along the search".into()) };
        a = b;
        fa = fb;
        b = c;
        fb = fcv;
        if (b - a).abs() <= 1e-14 * b.abs().max(1.0) {
            break;
        }
    }
    let s = last.unwrap();
    if fb.abs() < 1e-6 * target.abs().max(1.0) {
        Ok(GoalResult { value: b, solution: s, evaluations: evals, method: "outer secant".into() })
    } else {
        Err(format!("goal seek did not converge (residual {fb:.3e})"))
    }
}

// ------------------------------------------------------------------ optimisation

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OptMethod {
    /// 1-D: Brent's bounded minimiser (golden section + parabolic steps).
    Brent,
    /// n-D local: Nelder–Mead simplex with bounds.
    NelderMead,
    /// n-D global: differential evolution (population evaluated in parallel).
    DifferentialEvolution,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptSpec {
    pub objective: VarId,
    pub maximize: bool,
    /// (variable, lower, upper) in model units
    pub vars: Vec<(VarId, f64, f64)>,
    pub method: OptMethod,
    pub max_evals: usize,
    pub tol: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OptResult {
    pub best: Vec<f64>,
    pub objective: f64,
    pub solution: Solution,
    /// Best objective after each evaluation.
    pub history: Vec<f64>,
    pub evaluations: usize,
    pub message: String,
}

pub fn optimize(model: &Model, spec: &OptSpec, opts: &SolveOptions, warm: Option<&[f64]>) -> Result<OptResult, String> {
    let inputs: Vec<VarId> = spec.vars.iter().map(|v| v.0).collect();
    check_varied(model, &inputs)?;
    let study = Study::new(model, &inputs, opts, warm)?;
    let lo: Vec<f64> = spec.vars.iter().map(|v| v.1).collect();
    let hi: Vec<f64> = spec.vars.iter().map(|v| v.2).collect();
    for k in 0..lo.len() {
        if !(lo[k] < hi[k]) || !lo[k].is_finite() || !hi[k].is_finite() {
            return Err(format!("invalid bounds for {}", model.vars[inputs[k] as usize].display));
        }
    }
    let sign = if spec.maximize { -1.0 } else { 1.0 };
    let obj = |p: &[f64]| -> f64 {
        let s = study.eval(p);
        if s.converged {
            let v = s.x[spec.objective as usize];
            if v.is_finite() {
                return sign * v;
            }
        }
        f64::INFINITY
    };
    let mut history: Vec<f64> = Vec::new();
    let mut best_f = f64::INFINITY;
    let mut record = |f: f64, history: &mut Vec<f64>| {
        if f < best_f {
            best_f = f;
        }
        history.push(sign * best_f);
    };
    let n = lo.len();
    let best: Vec<f64> = match spec.method {
        OptMethod::Brent => {
            if n != 1 {
                return Err("Brent's method optimises exactly one variable; use Nelder-Mead or DE".into());
            }
            brent_min(
                |x| {
                    let f = obj(&[x]);
                    record(f, &mut history);
                    f
                },
                lo[0],
                hi[0],
                spec.tol.max(1e-10),
                spec.max_evals,
            )
        }
        OptMethod::NelderMead => {
            let x0: Vec<f64> = (0..n)
                .map(|k| {
                    let w = study.base[inputs[k] as usize];
                    let sv = script_value(model, inputs[k]).unwrap_or(w);
                    if sv.is_finite() && sv >= lo[k] && sv <= hi[k] {
                        sv
                    } else {
                        0.5 * (lo[k] + hi[k])
                    }
                })
                .collect();
            nelder_mead(
                |p| {
                    let f = obj(p);
                    record(f, &mut history);
                    f
                },
                &x0,
                &lo,
                &hi,
                spec.tol.max(1e-10),
                spec.max_evals,
            )
        }
        OptMethod::DifferentialEvolution => {
            let (b, hist) = differential_evolution(&obj, &lo, &hi, spec.max_evals, spec.tol);
            for f in hist {
                record(f, &mut history);
            }
            b
        }
    };
    let solution = study.eval(&best);
    let objective = solution.x[spec.objective as usize];
    if !solution.converged {
        return Err(format!("no feasible point found: {}", solution.message));
    }
    let evaluations = history.len();
    Ok(OptResult {
        message: format!("{} {} = {} after {} evaluations", if spec.maximize { "max" } else { "min" }, model.vars[spec.objective as usize].display, objective, evaluations),
        best,
        objective,
        solution,
        history,
        evaluations,
    })
}

/// Brent's bounded scalar minimiser.
pub fn brent_min(mut f: impl FnMut(f64) -> f64, a0: f64, b0: f64, tol: f64, max_evals: usize) -> Vec<f64> {
    let cgold = 0.381_966_011_250_105_1;
    let (mut a, mut b) = (a0, b0);
    let mut x = a + cgold * (b - a);
    let (mut w, mut v) = (x, x);
    let mut fx = f(x);
    let (mut fw, mut fv) = (fx, fx);
    let (mut d, mut e) = (0.0f64, 0.0f64);
    for _ in 0..max_evals.max(3) {
        let xm = 0.5 * (a + b);
        let tol1 = tol * x.abs() + 1e-12;
        let tol2 = 2.0 * tol1;
        if (x - xm).abs() <= tol2 - 0.5 * (b - a) {
            break;
        }
        let mut golden = true;
        if e.abs() > tol1 && fx.is_finite() && fw.is_finite() && fv.is_finite() {
            let r = (x - w) * (fx - fv);
            let mut q = (x - v) * (fx - fw);
            let mut p = (x - v) * q - (x - w) * r;
            q = 2.0 * (q - r);
            if q > 0.0 {
                p = -p;
            }
            q = q.abs();
            let etemp = e;
            e = d;
            if !(p.abs() >= (0.5 * q * etemp).abs() || p <= q * (a - x) || p >= q * (b - x)) {
                d = p / q;
                let u = x + d;
                if u - a < tol2 || b - u < tol2 {
                    d = if xm >= x { tol1 } else { -tol1 };
                }
                golden = false;
            }
        }
        if golden {
            e = if x >= xm { a - x } else { b - x };
            d = cgold * e;
        }
        let u = if d.abs() >= tol1 { x + d } else { x + if d >= 0.0 { tol1 } else { -tol1 } };
        let fu = f(u);
        if fu <= fx {
            if u >= x {
                a = x
            } else {
                b = x
            }
            v = w;
            fv = fw;
            w = x;
            fw = fx;
            x = u;
            fx = fu;
        } else {
            if u < x {
                a = u
            } else {
                b = u
            }
            if fu <= fw || w == x {
                v = w;
                fv = fw;
                w = u;
                fw = fu;
            } else if fu <= fv || v == x || v == w {
                v = u;
                fv = fu;
            }
        }
    }
    vec![x]
}

/// Nelder–Mead with box constraints enforced by projection.
pub fn nelder_mead(mut f: impl FnMut(&[f64]) -> f64, x0: &[f64], lo: &[f64], hi: &[f64], tol: f64, max_evals: usize) -> Vec<f64> {
    let n = x0.len();
    let clamp = |p: &mut Vec<f64>| {
        for k in 0..n {
            p[k] = p[k].clamp(lo[k], hi[k]);
        }
    };
    let mut simplex: Vec<Vec<f64>> = vec![x0.to_vec()];
    for k in 0..n {
        let mut p = x0.to_vec();
        let step = 0.1 * (hi[k] - lo[k]);
        p[k] = if p[k] + step <= hi[k] { p[k] + step } else { p[k] - step };
        simplex.push(p);
    }
    let mut fs: Vec<f64> = simplex.iter().map(|p| f(p)).collect();
    let mut evals = n + 1;
    while evals < max_evals {
        let mut idx: Vec<usize> = (0..=n).collect();
        idx.sort_by(|a, b| fs[*a].partial_cmp(&fs[*b]).unwrap_or(std::cmp::Ordering::Equal));
        simplex = idx.iter().map(|i| simplex[*i].clone()).collect();
        fs = idx.iter().map(|i| fs[*i]).collect();
        let spread = (0..n).map(|k| simplex.iter().map(|p| ((p[k] - simplex[0][k]) / (hi[k] - lo[k])).abs()).fold(0.0, f64::max)).fold(0.0, f64::max);
        let fspread = (fs[n] - fs[0]).abs();
        if spread < tol && (fspread <= tol * fs[0].abs().max(1e-12) || !fs[n].is_finite()) && fs[0].is_finite() {
            break;
        }
        let mut c = vec![0.0; n];
        for p in &simplex[..n] {
            for k in 0..n {
                c[k] += p[k] / n as f64;
            }
        }
        let along = |t: f64| -> Vec<f64> {
            let mut p: Vec<f64> = (0..n).map(|k| c[k] + t * (simplex[n][k] - c[k])).collect();
            clamp(&mut p);
            p
        };
        let xr = along(-1.0);
        let fr = f(&xr);
        evals += 1;
        if fr < fs[0] {
            let xe = along(-2.0);
            let fe = f(&xe);
            evals += 1;
            if fe < fr {
                simplex[n] = xe;
                fs[n] = fe;
            } else {
                simplex[n] = xr;
                fs[n] = fr;
            }
        } else if fr < fs[n - 1] {
            simplex[n] = xr;
            fs[n] = fr;
        } else {
            let xc = if fr < fs[n] { along(-0.5) } else { along(0.5) };
            let fc = f(&xc);
            evals += 1;
            if fc < fs[n].min(fr) {
                simplex[n] = xc;
                fs[n] = fc;
            } else {
                // shrink
                for i in 1..=n {
                    let p: Vec<f64> = (0..n).map(|k| simplex[0][k] + 0.5 * (simplex[i][k] - simplex[0][k])).collect();
                    fs[i] = f(&p);
                    simplex[i] = p;
                    evals += 1;
                }
            }
        }
    }
    let i = (0..=n).min_by(|a, b| fs[*a].partial_cmp(&fs[*b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
    simplex[i].clone()
}

/// DE/rand/1/bin with a deterministic generator; the population of each
/// generation is evaluated in parallel.
pub fn differential_evolution(f: &(impl Fn(&[f64]) -> f64 + Sync), lo: &[f64], hi: &[f64], max_evals: usize, tol: f64) -> (Vec<f64>, Vec<f64>) {
    let n = lo.len();
    let np = (10 * n).clamp(16, 60);
    let mut rng = 0x9E37_79B9_7F4A_7C15u64;
    let mut rand = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut pop: Vec<Vec<f64>> = (0..np).map(|_| (0..n).map(|k| lo[k] + rand() * (hi[k] - lo[k])).collect()).collect();
    let mut fit: Vec<f64> = pop.par_iter().map(|p| f(p)).collect();
    let mut hist: Vec<f64> = fit.clone();
    let (fw, cr) = (0.7, 0.9);
    while hist.len() + np <= max_evals.max(np * 2) {
        let trials: Vec<Vec<f64>> = (0..np)
            .map(|i| {
                let mut pick = || loop {
                    let j = (rand() * np as f64) as usize % np;
                    if j != i {
                        return j;
                    }
                };
                let (a, b, c) = (pick(), pick(), pick());
                let jr = (rand() * n as f64) as usize % n;
                (0..n).map(|k| if rand() < cr || k == jr { (pop[a][k] + fw * (pop[b][k] - pop[c][k])).clamp(lo[k], hi[k]) } else { pop[i][k] }).collect()
            })
            .collect();
        let tf: Vec<f64> = trials.par_iter().map(|p| f(p)).collect();
        for i in 0..np {
            if tf[i] <= fit[i] {
                pop[i] = trials[i].clone();
                fit[i] = tf[i];
            }
        }
        hist.extend_from_slice(&tf);
        let fin: Vec<f64> = fit.iter().copied().filter(|v| v.is_finite()).collect();
        if fin.len() == np {
            let mean = fin.iter().sum::<f64>() / np as f64;
            let sd = (fin.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / np as f64).sqrt();
            if sd <= tol * mean.abs().max(1e-12) {
                break;
            }
        }
    }
    let i = (0..np).min_by(|a, b| fit[*a].partial_cmp(&fit[*b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap();
    (pop[i].clone(), hist)
}

// ------------------------------------------------------------------ control loops

/// Solve a model honouring its `$Control` directives. Each control makes a
/// target variable reach a value by varying one variable (a "control loop"). Several controls are solved together: first as a
/// simultaneous system (the targets are fixed, the varied variables become
/// unknowns), and if that fails with an outer quasi-Newton (Broyden) loop.
pub fn solve_with_controls(model: &Model, opts: &SolveOptions, warm: Option<&[f64]>) -> Result<(Plan, Solution, Vec<String>), String> {
    if model.controls.is_empty() {
        let plan = Plan::new(model, &[]);
        let mut x = start_values(model, opts, warm).0;
        let s = solve_with_plan(model, &plan, &mut x, opts);
        return Ok((plan, s, vec![]));
    }
    let mut vary = Vec::new();
    let mut targets = Vec::new();
    let mut tvals = Vec::new();
    for c in &model.controls {
        if c.vary.len() != 1 {
            return Err("each $Control must vary exactly one variable (use one directive per control)".into());
        }
        let v = model.var(&c.vary[0]).ok_or_else(|| format!("$Control: unknown variable '{}'", c.vary[0]))?;
        let (lhs, rhs) = c.target.split_once('=').ok_or("$Control: expected `to make y = value`")?;
        let t = model.var(lhs.trim()).ok_or_else(|| format!("$Control: unknown variable '{}'", lhs.trim()))?;
        let sub = crate::compile(
            &format!("__target = {}", rhs.trim()),
            &crate::CompileOptions { unit_system: Some(model.unit_system.clone()), check_fluids: false, files: Default::default() },
        );
        let (_, ss) = crate::solve(&sub, opts);
        let tv = sub.var("__target").map(|i| ss.x[i as usize]).filter(|v| v.is_finite()).ok_or("$Control: target must be a constant")?;
        vary.push(v);
        targets.push(t);
        tvals.push(tv);
    }
    match_targets(model, &vary, &targets, &tvals, opts, warm)
}

/// Vary `vary[k]` so that `targets[k] = tvals[k]` for all k (n × n matching,
/// used by `$Control` loops and by multi-variable goal seek). First the
/// simultaneous formulation (targets fixed, varied variables become
/// unknowns, their `x = constant` equations disabled); if that is not square
/// or does not converge, an outer quasi-Newton loop (finite-difference
/// Jacobian, Broyden rank-1 updates, backtracking on the max-norm; Broyden
/// 1965, Dennis & Schnabel 1996 §8.1).
pub fn match_targets(model: &Model, vary: &[VarId], targets: &[VarId], tvals: &[f64], opts: &SolveOptions, warm: Option<&[f64]>) -> Result<(Plan, Solution, Vec<String>), String> {
    if vary.len() != targets.len() || targets.len() != tvals.len() || vary.is_empty() {
        return Err("matching needs as many varied variables as targets".into());
    }
    check_varied(model, vary)?;
    let vary = vary.to_vec();
    let targets = targets.to_vec();
    let mut inactive = Vec::new();
    for &v in &vary {
        inactive.extend(constant_eqs_of(model, v));
    }
    let mut log = Vec::new();
    let plan = Plan::with_inactive(model, &targets, &inactive);
    let mut x = initial_values(model, opts);
    if let Some(w) = warm {
        for (i, v) in w.iter().enumerate() {
            if v.is_finite() {
                x[i] = *v;
            }
        }
    }
    for (k, &v) in vary.iter().enumerate() {
        if let Some(sv) = script_value(model, v) {
            if !warm.map(|w| w[v as usize].is_finite()).unwrap_or(false) {
                x[v as usize] = sv;
            }
        }
        x[targets[k] as usize] = tvals[k];
    }
    if plan.structure.is_square() {
        let s = solve_with_plan(model, &plan, &mut x, opts);
        if s.converged {
            log.push("solved simultaneously".into());
            return Ok((plan, s, log));
        }
        log.push(format!("simultaneous formulation failed ({}); using outer loop", s.message));
    }
    // outer Broyden loop
    let study = Study::new(model, &vary, opts, warm)?;
    let n = vary.len();
    let mut p: Vec<f64> = vary.iter().map(|v| script_value(model, *v).unwrap_or(study.base[*v as usize])).collect();
    let resid = |p: &[f64]| -> Option<(Vec<f64>, Solution)> {
        let s = study.eval(p);
        if !s.converged {
            return None;
        }
        Some(((0..n).map(|k| s.x[targets[k] as usize] - tvals[k]).collect(), s))
    };
    let (mut r, mut sol) = resid(&p).ok_or("model does not solve at the initial control values")?;
    // finite-difference Jacobian
    let mut jac = vec![0.0; n * n];
    for j in 0..n {
        let h = 1e-6 * p[j].abs().max(1e-3);
        let mut pp = p.clone();
        pp[j] += h;
        let (rp, _) = resid(&pp).ok_or("model does not solve near the initial control values")?;
        for i in 0..n {
            jac[i * n + j] = (rp[i] - r[i]) / h;
        }
    }
    for it in 0..100 {
        let scale: f64 = tvals.iter().map(|t| t.abs().max(1.0)).fold(0.0, f64::max);
        let rn = r.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        if rn <= 1e-9 * scale {
            log.push(format!("converged in {it} outer iterations"));
            return Ok((study.plan.clone(), sol, log));
        }
        let mut dx = vec![0.0; n];
        if !crate::solver::dense_solve(&jac, &r, &mut dx, n) {
            return Err("Jacobian is singular (does each varied variable influence the targets?)".into());
        }
        let mut t = 1.0;
        let mut accepted = None;
        for _ in 0..20 {
            let pn: Vec<f64> = (0..n).map(|k| p[k] + t * dx[k]).collect();
            if let Some((rn2, s2)) = resid(&pn) {
                if rn2.iter().fold(0.0f64, |m, v| m.max(v.abs())) < rn {
                    accepted = Some((pn, rn2, s2));
                    break;
                }
            }
            t *= 0.5;
        }
        let Some((pn, rn2, s2)) = accepted else { return Err("line search failed (targets not reachable from the start values?)".into()) };
        // Broyden rank-1 update
        let s: Vec<f64> = (0..n).map(|k| pn[k] - p[k]).collect();
        let y: Vec<f64> = (0..n).map(|k| rn2[k] - r[k]).collect();
        let ss: f64 = s.iter().map(|v| v * v).sum();
        if ss > 0.0 {
            for i in 0..n {
                let js: f64 = (0..n).map(|j| jac[i * n + j] * s[j]).sum();
                for j in 0..n {
                    jac[i * n + j] += (y[i] - js) * s[j] / ss;
                }
            }
        }
        p = pn;
        r = rn2;
        sol = s2;
    }
    Err("did not converge in 100 outer iterations".into())
}

#[derive(Debug, Clone)]
pub struct GoalMultiResult {
    /// Values of the varied variables (model units), in input order.
    pub values: Vec<f64>,
    pub solution: Solution,
    pub method: String,
}

/// Goal seek with several pairs: vary `vary[k]` until `targets[k].0` equals
/// `targets[k].1`. One pair uses [`goal_seek`]; more use [`match_targets`].
pub fn goal_seek_multi(model: &Model, vary: &[VarId], targets: &[(VarId, f64)], opts: &SolveOptions, warm: Option<&[f64]>) -> Result<GoalMultiResult, String> {
    if vary.len() != targets.len() || vary.is_empty() {
        return Err("give as many variables to change as targets".into());
    }
    if vary.len() == 1 {
        let r = goal_seek(model, vary[0], targets[0].0, targets[0].1, opts, warm)?;
        return Ok(GoalMultiResult { values: vec![r.value], solution: r.solution, method: r.method });
    }
    let tv: Vec<VarId> = targets.iter().map(|t| t.0).collect();
    let vals: Vec<f64> = targets.iter().map(|t| t.1).collect();
    let (_, sol, log) = match_targets(model, vary, &tv, &vals, opts, warm)?;
    Ok(GoalMultiResult { values: vary.iter().map(|v| sol.x[*v as usize]).collect(), solution: sol, method: log.join("; ") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn schedule_solves_each_row_once_after_its_neighbours() {
        assert!(schedule(0, |_| 0.0).is_empty());
        assert_eq!(schedule(1, |_| 0.0), [Step::Follow { row: 0, after: None }, Step::Finish { row: 0 }]);
        for n in 1..700 {
            for near in [0, n / 3, n - 1] {
                let dist = |i: usize| i.abs_diff(near) as f64;
                let (mut followed, mut done) = (vec![false; n], vec![false; n]);
                let mut first = Vec::new();
                for s in schedule(n, dist) {
                    match s {
                        Step::Follow { row, after } => {
                            assert!(!followed[row], "{n} rows: {s:?} twice");
                            assert_eq!(after.is_none(), first.is_empty());
                            assert!(after.is_none_or(|a| followed[a] && dist(a) <= dist(row)), "{n} rows: {s:?}");
                            followed[row] = true;
                            first.push(row);
                            continue;
                        }
                        Step::Finish { row } => assert!(followed[row], "{n} rows: {s:?}"),
                        Step::Between { row, a, b } => assert!(a < row && row < b && done[a] && done[b], "{n} rows: {s:?}"),
                    }
                    assert!(!done[s.row()], "{n} rows: row {} twice", s.row());
                    done[s.row()] = true;
                }
                assert!(done.iter().all(|d| *d), "{n} rows");
                assert!(first.len() <= FIRST_ROWS + 1);
                assert!(first.iter().all(|r| dist(first[0]) <= dist(*r)));
            }
        }
    }

    #[test]
    fn jobs_wait_for_those_they_depend_on() {
        let deps: Vec<Vec<usize>> = (0..500).map(|k| if k < 3 { vec![] } else { vec![k / 2, k - 3] }).collect();
        let clock = AtomicUsize::new(0);
        let ended: Vec<OnceLock<usize>> = deps.iter().map(|_| OnceLock::new()).collect();
        run_jobs(&deps, &|k| {
            deps[k].iter().for_each(|d| assert!(ended[*d].get().is_some(), "job {k} before {d}"));
            ended[k].set(clock.fetch_add(1, Ordering::Relaxed)).unwrap();
        });
        assert!(ended.iter().all(|e| e.get().is_some()));
        run_jobs(&[], &|_| unreachable!());
        // a job that panics ends the run instead of leaving threads waiting
        let r = std::panic::catch_unwind(|| run_jobs(&deps, &|k| assert!(k != 40, "expected in this test")));
        assert!(r.is_err());
    }

    #[test]
    fn prediction_only_on_the_line_and_within_range() {
        let (a, b) = ([0.0, 0.0], [2.0, 4.0]);
        let at = |r: &[f64], range| predict(&a, &[10.0, f64::NAN], &b, &[20.0, 1.0], r, range);
        assert_eq!(at(&[1.0, 2.0], BETWEEN).unwrap()[0], 15.0);
        assert!(at(&[1.0, 2.0], BETWEEN).unwrap()[1].is_nan());
        assert!(at(&[1.0, 2.1], BETWEEN).is_none() && at(&[3.0, 6.0], BETWEEN).is_none() && at(&[0.0, 0.0], BETWEEN).is_none());
        assert_eq!(at(&[-2.0, -4.0], AHEAD).unwrap()[0], 0.0);
        assert!(at(&[-5.0, -10.0], AHEAD).is_none() && at(&[1.0, 2.0], AHEAD).is_none() && at(&[-2.0, -4.1], AHEAD).is_none());
        assert!(predict(&a, &[1.0], &a, &[1.0], &a, BETWEEN).is_none());
    }
}
