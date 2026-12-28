//! Background worker: compiles, analyses and (optionally) solves the script
//! off the UI thread so typing never blocks. Requests are coalesced: only
//! the most recent text is processed.

use dfcore::solver::{solve_with_plan, start_values, Plan, StartSource};
use dfcore::units::parse_unit;
use dfcore::{compile, CompileOptions, EqStatus, Model, Solution, SolveOptions, VarStatus};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Request {
    pub gen: u64,
    pub text: String,
    pub opts: CompileOptions,
    pub solve: bool,
    pub solve_opts: SolveOptions,
    /// Values of a previous solution (warm start), by canonical name, with
    /// the unit they are expressed in (empty: model units, no conversion).
    pub warm: Option<Arc<HashMap<String, (f64, String)>>>,
    /// A second start, tried when the solve from `warm` fails.
    pub fallback: Option<Arc<HashMap<String, (f64, String)>>>,
    /// Guesses and bounds from the Initial values table, by canonical name.
    pub init: Arc<std::collections::BTreeMap<String, InitEntry>>,
}

/// Guess and bounds of one variable set in the Initial values table, in
/// `unit` (empty: model units). `None`: not set (automatic).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct InitEntry {
    pub guess: Option<f64>,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub unit: String,
}

impl InitEntry {
    pub fn is_empty(&self) -> bool {
        self.guess.is_none() && self.lower.is_none() && self.upper.is_none()
    }
}

/// Convert `v` from the unit symbol `from` into the model unit of the same
/// dimension (no conversion for an empty or unknown unit).
pub fn to_model_units(model: &Model, v: f64, from: &str) -> f64 {
    to_unit_system(&model.unit_system, v, from)
}

fn to_unit_system(us: &dfcore::UnitSystem, v: f64, from: &str) -> f64 {
    if from.trim().is_empty() {
        return v;
    }
    match parse_unit(from) {
        Ok(u) if !u.dim.is_none() => u.convert(v, &us.unit_for(u.dim)),
        Ok(u) => us.angle_unit(&u).map_or_else(|| u.to_si(v), |a| u.convert(v, &a)),
        Err(_) => v,
    }
}

/// Apply the Initial values table to a compiled model: its guesses replace
/// `$Guess` values, its bounds replace `$Bounds` and the automatic bounds.
pub fn apply_init(model: &mut Model, init: &std::collections::BTreeMap<String, InitEntry>) {
    for (name, e) in init {
        let Some(v) = model.var(name) else { continue };
        let us = model.unit_system.clone();
        let c = |x: f64| to_unit_system(&us, x, &e.unit);
        if let Some(g) = e.guess {
            model.guesses.insert(v, c(g));
        }
        if e.lower.is_some() || e.upper.is_some() {
            let (mut lo, mut hi) = model.bounds.get(&v).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
            if model.auto_bounds.contains(&v) {
                (lo, hi) = (f64::NEG_INFINITY, f64::INFINITY);
            }
            if let Some(l) = e.lower {
                lo = c(l);
            }
            if let Some(h) = e.upper {
                hi = c(h);
            }
            // a lower bound above the upper one (often while one of them is
            // being typed) holds no value: ignored, as clamping to it fails
            if !(lo <= hi) {
                continue;
            }
            model.bounds.insert(v, (lo, hi));
            model.auto_bounds.remove(&v);
        }
    }
}

/// The system of equations of a script as a list of hashes, one per token:
/// comments, layout, letter case, and directives that only guide or present
/// the solution (`$Guess`, `$Units`) are left out, so that they do not make
/// results out of date. Undoing an edit gives the same signature back.
#[derive(Default)]
pub struct SystemSig {
    /// Unit system, bounds, and files the script reads.
    base: u64,
    /// Byte range and hash of each token.
    toks: Vec<(usize, usize, u64)>,
}

fn hash_of(x: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

impl SystemSig {
    fn new(text: &str, model: &Model, files: &dfcore::compile::Files, init: &std::collections::BTreeMap<String, InitEntry>) -> SystemSig {
        use dfcore::lexer::Tok;
        let us = dfcore::UnitSystem { name: String::new(), ..model.unit_system.clone() };
        let bounds: Vec<String> = init.iter().filter(|(_, e)| e.lower.is_some() || e.upper.is_some()).map(|(n, e)| format!("{n} {:?} {:?} {}", e.lower, e.upper, e.unit)).collect();
        let mut base = hash_of((serde_json::to_string(&us).unwrap_or_default(), bounds));
        let lexed = dfcore::lexer::lex(text).tokens;
        let mut toks = Vec::with_capacity(lexed.len());
        let is_table_fn = |n: &str| n.eq_ignore_ascii_case("lookup") || n.get(..11).is_some_and(|h| h.eq_ignore_ascii_case("interpolate"));
        let reads_tables = lexed.iter().any(|t| matches!(&t.tok, Tok::Ident(n) if is_table_fn(n)));
        let mut read = |name: &str| {
            if let Some(t) = files.read(name) {
                base = hash_of((base, t));
            }
        };
        for (k, t) in lexed.iter().enumerate() {
            let h = match &t.tok {
                Tok::Newline | Tok::Semicolon | Tok::Eof => continue,
                Tok::Directive(n, a) => {
                    let n = n.trim_start_matches('$').to_lowercase();
                    if matches!(n.as_str(), "guess" | "units" | "tabstops" | "warnings" | "checkunits" | "arrays") {
                        continue;
                    }
                    if n == "include" {
                        read(a.split(['{', '"']).next().unwrap_or("").split("//").next().unwrap_or(""));
                    }
                    hash_of((n, a.split_whitespace().collect::<Vec<_>>()))
                }
                Tok::Ident(n) => {
                    // the table of `interpolate(data, ...)` without quotes
                    if reads_tables && k >= 2 && lexed[k - 1].tok == Tok::LParen && matches!(&lexed[k - 2].tok, Tok::Ident(f) if is_table_fn(f)) {
                        read(n);
                    }
                    hash_of(("id", n.to_lowercase()))
                }
                Tok::Str(s) => {
                    if reads_tables {
                        read(s);
                    }
                    hash_of(("str", s))
                }
                Tok::Num(v) => hash_of(("num", v.to_bits())),
                other => hash_of(format!("{other:?}")),
            };
            toks.push((t.span.start, t.span.end, h));
        }
        SystemSig { base, toks }
    }
}

impl Analysis {
    /// Signature of the system solved when `inputs` are fixed by a study.
    /// Their own `x = value` equations are not part of it.
    pub fn system_key(&self, inputs: &[String]) -> u64 {
        let mut skip: Vec<(usize, usize)> = Vec::new();
        for v in inputs.iter().filter_map(|n| self.model.var(n)) {
            for e in dfcore::studies::constant_eqs_of(&self.model, v) {
                let s = self.model.eqs[e as usize].span;
                // an equation of a Duplicate block sets other variables too
                if self.model.eqs.iter().filter(|q| q.span.start == s.start).count() == 1 {
                    skip.push((s.start, s.end));
                }
            }
        }
        let mut names: Vec<&String> = inputs.iter().collect();
        names.sort();
        let toks: Vec<u64> = self.sig.toks.iter().filter(|(a, b, _)| !skip.iter().any(|(s, e)| a >= s && b <= e)).map(|t| t.2).collect();
        hash_of((self.sig.base, names, toks))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineStatus {
    Determined,
    Pending,
    Over,
    Error,
    Failed,
}

pub struct Analysis {
    pub gen: u64,
    pub model: Arc<Model>,
    pub plan: Plan,
    pub solution: Option<Solution>,
    pub line_status: HashMap<u32, LineStatus>,
    /// canonical variable or array-base name -> aggregated status
    pub name_status: HashMap<String, VarStatus>,
    pub compile_ms: f64,
    pub analyse_ms: f64,
    pub explicit_solve: bool,
    pub control_log: Vec<String>,
    /// Value each variable started from in the last solve, and its source.
    pub start: Vec<f64>,
    pub start_src: Vec<StartSource>,
    /// Files the script names, and the Initial values table, as compiled
    /// (to compile a variant of the script).
    pub files: dfcore::compile::Files,
    pub init: Arc<std::collections::BTreeMap<String, InitEntry>>,
    /// What the equations of the script are, to tell whether results
    /// computed from another version of it still hold.
    pub sig: SystemSig,
}

pub struct Worker {
    tx: Sender<Request>,
    rx: Receiver<Analysis>,
    pub busy: bool,
    /// A solve is running (or queued): the Stop button is offered.
    pub solving: bool,
    /// Cancel flag of the last solve submitted.
    cancel: Arc<AtomicBool>,
    /// Live state of the solve running now (block, method, residual):
    /// one for all solves, reset when each starts, so that it always shows
    /// the solve that runs rather than one still queued behind it.
    pub progress: dfcore::solver::Progress,
    /// Generation of the last request submitted, and of the last solve.
    latest: u64,
    latest_solve: u64,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Closing the application: stop the thread and wait for its end. Left to
/// itself it frees its CoolProp states while the process unloads CoolProp,
/// and the two together corrupt the heap (a crash on closing).
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
        self.tx = channel().0; // the thread's loop ends without a sender
        let Some(t) = self.thread.take() else { return };
        // a long step that cannot be stopped does not hold the window back
        let t0 = Instant::now();
        while !t.is_finished() && t0.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if t.is_finished() {
            let _ = t.join();
        }
    }
}

impl Worker {
    pub fn new(ctx: eframe::egui::Context) -> Worker {
        let (tx, rx_req) = channel::<Request>();
        let (tx_res, rx) = channel::<Analysis>();
        let thread = std::thread::Builder::new()
            .name("dfstudio-analysis".into())
            .stack_size(32 << 20)
            .spawn(move || {
                while let Ok(mut req) = rx_req.recv() {
                    // (the progress is shared by all requests: see below)
                    // coalesce: keep only the newest request, but never drop an explicit solve
                    while let Ok(r) = rx_req.try_recv() {
                        let solve = req.solve && !r.solve;
                        let cancel = req.solve_opts.cancel.clone();
                        let progress = req.solve_opts.progress.clone();
                        req = r;
                        if solve {
                            req.solve = true;
                            if req.solve_opts.cancel.is_none() {
                                req.solve_opts.cancel = cancel;
                            }
                            if req.solve_opts.progress.is_none() {
                                req.solve_opts.progress = progress;
                            }
                        }
                    }
                    if let Some(p) = req.solve_opts.progress.as_ref().filter(|_| req.solve) {
                        if let Ok(mut p) = p.lock() {
                            *p = Default::default();
                            p.stage = "Compiling and analysing the equations".into();
                        }
                    }
                    let res = run(req);
                    if tx_res.send(res).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawn analysis thread");
        Worker { tx, rx, busy: false, solving: false, cancel: Arc::new(AtomicBool::new(false)), progress: Default::default(), latest: 0, latest_solve: 0, thread: Some(thread) }
    }

    pub fn submit(&mut self, mut r: Request) {
        self.busy = true;
        self.latest = r.gen;
        if r.solve {
            // a newer solve supersedes the one running or queued (e.g. live
            // solves while a value is typed digit by digit): stop it, so
            // that the solve of the text on screen starts at once instead
            // of after the time limit of an intermediate value
            if self.solving {
                self.cancel.store(true, Ordering::Relaxed);
            }
            // a fresh flag per solve: stopping one never stops the next
            self.cancel = Arc::new(AtomicBool::new(false));
            r.solve_opts.cancel = Some(self.cancel.clone());
            r.solve_opts.progress = Some(self.progress.clone());
            self.solving = true;
            self.latest_solve = r.gen;
        }
        let _ = self.tx.send(r);
    }

    /// A solve result made obsolete by a newer solve submitted since (and
    /// stopped by it): not to be shown.
    pub fn superseded(&self, a: &Analysis) -> bool {
        a.explicit_solve && a.gen < self.latest_solve
    }

    /// Stop the running solve: the blocks not yet solved are reported as
    /// not converged, and the values reached so far are kept.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// One line on the state of the running solve, and a longer hover text;
    /// before the first block that needs an iteration, what precedes it.
    pub fn progress_text(&self) -> Option<(String, String)> {
        let p = self.progress.lock().ok()?.clone();
        if p.block == 0 {
            let s = if p.stage.is_empty() { "Waiting for the previous analysis to stop".to_string() } else { format!("{}…", p.stage) };
            return Some((s, "The script is compiled, its equations split into blocks, and the blocks that need no iteration are evaluated.".into()));
        }
        let mut line = format!("Block {}/{} ({} eq.): {}", p.block, p.blocks, p.size, p.stage);
        if let Some(l) = p.lambda {
            line += &format!(", λ = {l:.3}");
        } else if p.residual.is_finite() {
            line += &format!(", residual {:.1e} {}", p.residual, if p.falling() { "falling" } else { "not falling" });
        }
        if let Some(t0) = p.started {
            line += &format!(" · {:.1} s", t0.elapsed().as_secs_f64());
        }
        let hover = format!(
            "Block {} of {} that needs an iteration has {} equations.\n\
             Newton's method is tried first. When it cannot solve a block from its start values, the robust start-up \
             takes over: it iterates on a few torn unknowns from up to 64 starts, then Newton from those starts, then \
             continuation (λ from 0 to 1).\n\
             A falling residual means the current method is converging; one that stops falling over several starts \
             suggests the model needs start values (Initial values) or has no solution.\n\
             The robust start-up stops after {:.0} s from the start of the solve (Solve > Time limit).",
            p.block, p.blocks, p.size, p.limit
        );
        Some((line, hover))
    }

    pub fn poll(&mut self) -> Option<Analysis> {
        let mut last = None;
        while let Ok(a) = self.rx.try_recv() {
            last = Some(a);
        }
        // busy until the result of the last request submitted arrives: an
        // older one (superseded, or coalesced away) does not end it
        if last.as_ref().is_some_and(|a: &Analysis| a.gen >= self.latest) {
            self.busy = false;
            self.solving = false;
        }
        last
    }
}

pub(crate) fn run(req: Request) -> Analysis {
    let t0 = Instant::now();
    let mut model = compile(&req.text, &req.opts);
    // unit text (Initial values, warm start) is read with the model's custom units
    let _units = dfcore::units::enter_ctx(&model.units.clone());
    apply_init(&mut model, &req.init);
    let compile_ms = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = Instant::now();
    let mut plan = Plan::new(&model, &[]);
    let mut control_log = Vec::new();
    let sig = SystemSig::new(&req.text, &model, &req.opts.files, &req.init);
    let to_x =
        |w: &HashMap<String, (f64, String)>| -> Vec<f64> { model.vars.iter().map(|v| w.get(&v.name).map(|(x, u)| to_model_units(&model, *x, u)).unwrap_or(f64::NAN)).collect() };
    let warm: Option<Vec<f64>> = req.warm.as_deref().map(to_x);
    let (mut start, mut start_src) = start_values(&model, &req.solve_opts, warm.as_deref());
    let solution = if req.solve && !model.has_errors() {
        if !model.controls.is_empty() {
            match dfcore::studies::solve_with_controls(&model, &req.solve_opts, warm.as_deref()) {
                Ok((p, s, log)) => {
                    plan = p;
                    control_log = log;
                    Some(s)
                }
                Err(e) => {
                    control_log.push(e);
                    None
                }
            }
        } else {
            let mut x = start.clone();
            let mut sol = solve_with_plan(&model, &plan, &mut x, &req.solve_opts);
            // when the warm start leads nowhere, try the second start
            if let Some(fb) = req.fallback.as_deref().filter(|_| !sol.converged && !req.solve_opts.cancelled()) {
                let w2 = to_x(fb);
                let (s2, src2) = start_values(&model, &req.solve_opts, Some(&w2));
                if let Some(p) = &req.solve_opts.progress {
                    if let Ok(mut p) = p.lock() {
                        *p = Default::default();
                    }
                }
                let mut x2 = s2.clone();
                let sol2 = solve_with_plan(&model, &plan, &mut x2, &req.solve_opts);
                if sol2.converged {
                    sol = sol2;
                    start = s2;
                    start_src = src2;
                }
            }
            Some(sol)
        }
    } else {
        None
    };
    let st = &plan.structure;
    // per-line status
    let mut line_status: HashMap<u32, LineStatus> = HashMap::new();
    let rank = |s: LineStatus| match s {
        LineStatus::Determined => 0,
        LineStatus::Pending => 1,
        LineStatus::Over => 2,
        LineStatus::Failed => 3,
        LineStatus::Error => 4,
    };
    let mut put = |line: u32, s: LineStatus| {
        let e = line_status.entry(line).or_insert(s);
        if rank(s) > rank(*e) {
            *e = s;
        }
    };
    let failed_vars: Vec<bool> = match &solution {
        Some(sol) => sol.known.iter().map(|k| !k).collect(),
        None => vec![false; model.vars.len()],
    };
    for (e, eq) in model.eqs.iter().enumerate() {
        let mut s = match st.eq_status[e] {
            EqStatus::Determined | EqStatus::Inactive => LineStatus::Determined,
            EqStatus::UnderDetermined => LineStatus::Pending,
            EqStatus::OverDetermined | EqStatus::Redundant => LineStatus::Over,
        };
        if s == LineStatus::Determined {
            if let Some(v) = st.eq_match[e] {
                if failed_vars[v as usize] {
                    s = LineStatus::Failed;
                }
            }
        }
        put(eq.span.line, s);
    }
    for d in &model.diagnostics {
        if d.severity == dfcore::Severity::Error {
            put(d.span.line, LineStatus::Error);
        }
    }
    let mut name_status: HashMap<String, VarStatus> = HashMap::new();
    let vrank = |s: VarStatus| match s {
        VarStatus::Fixed | VarStatus::Determined | VarStatus::Unused => 0,
        VarStatus::UnderDetermined => 1,
        VarStatus::OverDetermined => 2,
    };
    for (i, v) in model.vars.iter().enumerate() {
        let s = st.var_status[i];
        for key in [&v.name, &v.base] {
            let e = name_status.entry(key.clone()).or_insert(s);
            if vrank(s) > vrank(*e) {
                *e = s;
            }
        }
    }
    Analysis {
        gen: req.gen,
        model: Arc::new(model),
        plan,
        solution,
        line_status,
        name_status,
        compile_ms,
        analyse_ms: t1.elapsed().as_secs_f64() * 1e3,
        explicit_solve: req.solve,
        control_log,
        start,
        start_src,
        files: req.opts.files,
        init: req.init,
        sig,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(gen: u64, text: &str, limit: f64) -> Request {
        Request {
            gen,
            text: text.into(),
            opts: CompileOptions::default(),
            solve: true,
            solve_opts: SolveOptions { robust_seconds: limit, ..SolveOptions::default() },
            warm: None,
            fallback: None,
            init: Default::default(),
        }
    }

    /// Wait for results until the worker is idle; the results received.
    fn drain(w: &mut Worker, secs: f64) -> Vec<Analysis> {
        let t = Instant::now();
        let mut got = Vec::new();
        while w.busy && t.elapsed().as_secs_f64() < secs {
            if let Some(a) = w.poll() {
                got.push(a);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    /// A value typed digit by digit submits a live solve per keystroke. The
    /// newest stops the one running (which may be stuck in the robust
    /// start-up of a meaningless intermediate value), the worker stays busy
    /// until the newest result, the progress line always describes the
    /// solve that runs, and the stopped solve's result is not shown.
    #[test]
    fn a_newer_solve_supersedes_the_running_one() {
        let mut w = Worker::new(egui::Context::default());
        // no real root: Newton fails, the robust start-up runs to its limit
        w.submit(request(1, "x^2 + 1 = 0", 20.0));
        let t = Instant::now();
        let mut line = None;
        while t.elapsed() < Duration::from_secs(5) {
            line = w.progress_text().map(|l| l.0);
            if line.as_deref().is_some_and(|l| l.starts_with("Block")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(line.as_deref().is_some_and(|l| l.starts_with("Block")), "{line:?}");
        w.submit(request(2, "y = 2", 20.0));
        assert!(w.busy && w.solving);
        let t = Instant::now();
        let got = drain(&mut w, 10.0);
        assert!(t.elapsed() < Duration::from_secs(5), "the superseded solve was not stopped: {:?}", t.elapsed());
        let last = got.last().expect("a result");
        assert_eq!(last.gen, 2);
        assert!(!w.busy && !w.solving);
        assert!(last.solution.as_ref().is_some_and(|s| s.converged));
        for a in &got[..got.len() - 1] {
            assert!(w.superseded(a));
        }
        assert!(!w.superseded(last));
    }

    /// While the script is compiled, before any block is iterated, the
    /// progress line says so instead of staying empty.
    #[test]
    fn progress_text_before_the_first_block() {
        let w = Worker::new(egui::Context::default());
        *w.progress.lock().unwrap() = Default::default();
        assert!(w.progress_text().is_some());
        w.progress.lock().unwrap().stage = "Compiling and analysing the equations".into();
        assert_eq!(w.progress_text().unwrap().0, "Compiling and analysing the equations…");
    }
}
