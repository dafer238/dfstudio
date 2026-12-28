//! Time and memory of one solve, split into its phases.
//!
//! ```text
//! cargo run --release -p dfcore --example solve_bench -- [--runs n] [--dump dir] [model.df|model.dfs ...]
//! ```
//! For each model (the scripts of `examples/` when none is given) it prints
//! the median time of
//!
//! * `compile`: script to equations (parsing, units, tapes), from the second
//!   time on, as while a script is edited;
//! * `plan`: matching and block-triangular ordering;
//! * `cold`: solve from the automatic start values and guesses;
//! * `warm`: solve from the solution (guesses keep their values, as in the app);
//!
//! and, for the cold solve, the number of heap allocations and the peak of
//! live heap memory above the level at its start. Memory of the CoolProp
//! library itself is not counted (it has its own allocator); the peak
//! resident memory of the process, printed last, includes it.
//!
//! `--dump dir` writes every solution with full precision, one file per
//! model, to compare two versions of the solver.

use dfcore::dffile::{is_df, DfFile};
use dfcore::{compile, solver, CompileOptions, SolveOptions};
use std::alloc::{GlobalAlloc, Layout, System};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// The system allocator with counters.
struct Counting;
static COUNT: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        COUNT.fetch_add(1, Relaxed);
        let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
        PEAK.fetch_max(live, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Median of some times in ms.
fn median(mut t: Vec<f64>) -> f64 {
    t.sort_by(f64::total_cmp);
    t[t.len() / 2]
}

/// Results of `f`, called on a new thread each time, at most `runs` times
/// and for about 3 s. The results of property calls kept from the run
/// before are dropped, or a run would measure how fast they are looked up
/// instead of a solve.
fn repeat<T: Send>(runs: usize, f: impl Fn() -> T + Sync) -> Vec<T> {
    let t0 = Instant::now();
    let mut out = Vec::new();
    while out.is_empty() || (out.len() < runs && t0.elapsed().as_secs_f64() < 3.0) {
        dfcore::props::backend::forget_results();
        out.push(std::thread::scope(|s| s.spawn(&f).join().expect("run")));
    }
    out
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn load(path: &Path) -> (String, CompileOptions) {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut opts = CompileOptions { files: dfcore::compile::Files::dir(path.parent().unwrap_or(Path::new("")).to_path_buf()), ..CompileOptions::default() };
    if !is_df(&raw) {
        return (String::from_utf8_lossy(&raw).into_owned(), opts);
    }
    let f = DfFile::from_bytes(&raw).expect("project");
    opts.unit_system =
        f.project.as_deref().and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()).and_then(|v| serde_json::from_value(v.get("unit_system")?.clone()).ok());
    // files attached to the project first, then the files next to it
    let dir = opts.files.clone();
    let attached = f.files;
    opts.files = dfcore::compile::Files::new(move |name| {
        let base = |n: &str| n.rsplit(['/', '\\']).next().unwrap_or(n).to_ascii_lowercase();
        match attached.iter().find(|a| base(&a.name) == base(name)) {
            Some(a) => Some(String::from_utf8_lossy(&a.data).into_owned()),
            None => dir.read(name),
        }
    });
    (f.script, opts)
}

fn main() {
    let mut runs = 9;
    let mut dump: Option<PathBuf> = None;
    let mut models: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--runs" => runs = args.next().and_then(|v| v.parse().ok()).expect("--runs n"),
            "--dump" => dump = Some(args.next().expect("--dump dir").into()),
            _ => models.push(a.into()),
        }
    }
    if models.is_empty() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        models = std::fs::read_dir(dir).expect("examples").map(|e| e.unwrap().path()).collect();
        models.sort();
    }
    println!("{:<28} {:>5} {:>10} {:>8} {:>10} {:>9} {:>10} {:>9}  status", "model", "eqs", "compile ms", "plan ms", "cold ms", "warm ms", "allocs", "peak KiB");
    for path in &models {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (src, copts) = load(path);
        // no time limit that could make the outcome depend on the speed
        let sopts = SolveOptions { robust_seconds: 600.0, ..SolveOptions::default() };
        // the first compile loads CoolProp and its fluids: not timed
        let model = compile(&src, &copts);
        assert!(!model.has_errors(), "{name}: {:?}", model.diagnostics);
        // compiling on the thread of the solve creates its CoolProp states
        let cold = repeat(runs, || {
            compile(&src, &copts);
            let t = Instant::now();
            let model = compile(&src, &copts);
            let t_compile = ms(t);
            let t = Instant::now();
            let plan = solver::Plan::new(&model, &[]);
            let t_plan = ms(t);
            let (c0, l0) = (COUNT.load(Relaxed), LIVE.load(Relaxed));
            PEAK.store(l0, Relaxed);
            let t = Instant::now();
            let mut x = solver::initial_values(&model, &sopts);
            let sol = solver::solve_with_plan(&model, &plan, &mut x, &sopts);
            ([t_compile, t_plan, ms(t)], COUNT.load(Relaxed) - c0, PEAK.load(Relaxed) - l0, sol)
        });
        let [t_compile, t_plan, t_cold] = [0, 1, 2].map(|k| median(cold.iter().map(|r| r.0[k]).collect()));
        let (_, allocs, peak, sol) = &cold[0];
        let t_warm = median(repeat(runs, || {
            let model = compile(&src, &copts);
            let plan = solver::Plan::new(&model, &[]);
            let t = Instant::now();
            let (mut x, _) = solver::start_values(&model, &sopts, Some(&sol.x));
            solver::solve_with_plan(&model, &plan, &mut x, &sopts);
            ms(t)
        }));
        println!(
            "{name:<28} {:>5} {t_compile:>10.3} {t_plan:>8.3} {t_cold:>10.3} {t_warm:>9.3} {allocs:>10} {:>9.1}  {}",
            model.eqs.len(),
            *peak as f64 / 1024.0,
            if sol.converged { "converged" } else { "NOT CONVERGED" }
        );
        if let Some(d) = &dump {
            let mut out = format!("converged {}\n", sol.converged);
            for (v, x) in model.vars.iter().zip(&sol.x) {
                out += &format!("{} {:e}\n", v.name, x);
            }
            for (i, b) in sol.blocks.iter().enumerate().filter(|(_, b)| !b.explicit) {
                out += &format!("#block {i} size {} iterations {} residual {:e}\n", b.size, b.iterations, b.residual);
            }
            std::fs::create_dir_all(d).expect("dump dir");
            std::fs::write(d.join(format!("{name}.txt")), out).expect("dump");
        }
    }
    // peak resident memory of the process (Linux)
    if let Some(l) = std::fs::read_to_string("/proc/self/status").ok().as_deref().and_then(|s| s.lines().find(|l| l.starts_with("VmHWM"))) {
        println!("peak resident memory: {}", l.trim_start_matches("VmHWM:").trim());
    }
}
