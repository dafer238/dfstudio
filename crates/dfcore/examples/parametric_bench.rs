//! Time and memory of parametric tables.
//!
//! ```text
//! cargo run --release -p dfcore --example parametric_bench -- [--repeat N] [--only TEXT] [--out DIR] [model.df ...]
//! ```
//! Runs built-in tables on the example models, and the first parametric
//! table of each project given, as the app does (warm start from the
//! model's solution). Prints for each the median and the fastest wall time
//! after one warm-up run, the peak heap of the Rust side during the table
//! (CoolProp's own memory is not counted) and the rows converged. `--out`
//! writes every value of every row, to compare two versions or thread counts
//! (`RAYON_NUM_THREADS`).

use dfcore::compile::Files;
use dfcore::dffile::DfFile;
use dfcore::studies::parametric;
use dfcore::{compile, solver, CompileOptions, Model, SolveOptions};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(LIVE.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

struct Case {
    name: String,
    model: Model,
    inputs: Vec<u32>,
    rows: Vec<Vec<f64>>,
}

fn case(name: &str, src: &str, inputs: &[&str], rows: Vec<Vec<f64>>) -> Case {
    let model = compile(src, &CompileOptions::default());
    assert!(!model.has_errors(), "{name}: the model has errors");
    let inputs = inputs.iter().map(|n| model.var(n).expect("input")).collect();
    Case { name: name.into(), model, inputs, rows }
}

fn line(n: usize, a: f64, b: f64) -> Vec<f64> {
    (0..n).map(|i| a + (b - a) * i as f64 / (n - 1) as f64).collect()
}

fn grid(a: &[f64], b: &[f64]) -> Vec<Vec<f64>> {
    a.iter().flat_map(|x| b.iter().map(move |y| vec![*x, *y])).collect()
}

fn built_in() -> Vec<Case> {
    let rankine = include_str!("../../../examples/rankine.dfs");
    let recuperated = include_str!("../../../examples/brayton_recuperated.dfs");
    let refrigeration = include_str!("../../../examples/refrigeration.dfs");
    let col = |v: Vec<f64>| v.into_iter().map(|x| vec![x]).collect::<Vec<_>>();
    let algebra = "a = 1\nb = 2\nx + y = a + 3\nx*y = b\nz = x^2 + ln(y + 4)\nDuplicate i = 1, 40\n  w[i] = z*i + a/i\nEnd\n";
    vec![
        case("rankine, 1 input", rankine, &["P[2]"], col(line(400, 20.0, 250.0))),
        case("rankine, 40x40 grid", rankine, &["P[2]", "T[3]"], grid(&line(40, 20.0, 200.0), &line(40, 450.0, 650.0))),
        case("recuperated, 1 input", recuperated, &["r_p"], col(line(400, 2.0, 15.0))),
        case("refrigeration, 1 input", refrigeration, &["T_evap"], col(line(400, -30.0, 10.0))),
        case("algebra, 20000 rows", algebra, &["a"], col(line(20_000, 1.0, 9.0))),
        // no solution where b > a
        case("infeasible half, 100x100 grid", "a = 1\nb = 1\nx = b/(a + 1)\ny = sqrt(a - b)\nz = x*y\n", &["a", "b"], grid(&line(100, 0.0, 9.0), &line(100, 0.0, 9.0))),
    ]
}

/// The first table of a project, its cells taken in model units.
fn project(path: &str) -> Case {
    let f = DfFile::from_bytes(&std::fs::read(path).expect("read")).expect("project");
    let j: serde_json::Value = serde_json::from_str(f.project.as_deref().expect("project settings")).expect("project settings");
    let attached = f.files.clone();
    let files = Files::new(move |name| attached.iter().find(|a| a.name == name).map(|a| String::from_utf8_lossy(&a.data).into_owned()));
    let opts = CompileOptions { unit_system: serde_json::from_value(j["unit_system"].clone()).ok(), files, ..Default::default() };
    let model = compile(&f.script, &opts);
    let t = &j["tables"][0];
    let inputs = t["inputs"].as_array().expect("a table").iter().map(|n| model.var(n.as_str().unwrap()).expect("input")).collect();
    let rows = t["cells"].as_array().unwrap().iter().map(|r| r.as_array().unwrap().iter().map(|c| c.as_str().unwrap().trim().parse().expect("number")).collect()).collect();
    let name = std::path::Path::new(path).file_stem().unwrap().to_string_lossy().into_owned();
    Case { name, model, inputs, rows }
}

fn main() {
    let (mut repeat, mut only, mut out, mut files) = (5usize, None, None, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--repeat" => repeat = args.next().and_then(|s| s.parse().ok()).expect("--repeat N"),
            "--only" => only = args.next(),
            "--out" => out = args.next(),
            _ => files.push(a),
        }
    }
    let mut cases = if files.is_empty() { built_in() } else { files.iter().map(|f| project(f)).collect() };
    cases.retain(|c| only.as_ref().is_none_or(|o| c.name.contains(o.as_str())));
    println!("threads: {}", rayon::current_num_threads());
    println!("{:<34} {:>6} {:>9} {:>11} {:>11} {:>11}", "table", "rows", "converged", "median ms", "fastest ms", "peak MiB");
    for c in cases {
        let opts = SolveOptions::default();
        let warm = solver::solve(&c.model, &opts).1.x;
        let run = || parametric(&c.model, &c.inputs, &c.rows, &opts, Some(&warm)).expect("table");
        let mut sols = run();
        let mut ms = Vec::new();
        let mut peak = 0;
        for _ in 0..repeat {
            drop(std::mem::take(&mut sols));
            // the work of a first run, not results remembered from the last one
            dfcore::props::backend::forget_results();
            let live = LIVE.load(Relaxed);
            PEAK.store(live, Relaxed);
            let t = Instant::now();
            sols = run();
            ms.push(t.elapsed().as_secs_f64() * 1e3);
            peak = PEAK.load(Relaxed) - live;
        }
        ms.sort_by(f64::total_cmp);
        let ok = sols.iter().filter(|s| s.converged).count();
        let med = ms.get(ms.len() / 2).copied().unwrap_or(f64::NAN);
        println!("{:<34} {:>6} {:>9} {:>11.2} {:>11.2} {:>11.2}", c.name, c.rows.len(), ok, med, ms.first().copied().unwrap_or(f64::NAN), peak as f64 / 1048576.0);
        if let Some(dir) = &out {
            std::fs::create_dir_all(dir).expect("--out");
            let mut s = String::from("converged");
            c.model.vars.iter().for_each(|v| s += &format!("\t{}", v.display));
            for r in &sols {
                s += &format!("\n{}", r.converged as u8);
                for (x, k) in r.x.iter().zip(&r.known) {
                    s += &if *k { format!("\t{x:e}") } else { "\t".into() };
                }
            }
            let file: String = c.name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
            std::fs::write(format!("{dir}/{file}.tsv"), s + "\n").expect("write");
        }
    }
}
