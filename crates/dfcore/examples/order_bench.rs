//! Cold-start solve time of a model under permutations of its equations.
//!
//! ```text
//! cargo run --release -p dfcore --example order_bench -- model.df [shuffles] [time-limit-s]
//! ```
//! Solves the model as written, reversed, and `shuffles` random
//! permutations of its equations (fixed seeds), each from the automatic
//! start values, and prints the time and outcome of each solve. The solution
//! of a well-posed model does not depend on the order of its equations; the
//! time to reach it from a cold start should not either.

use dfcore::dffile::{is_df, DfFile};
use dfcore::{compile, solver, CompileOptions, SolveOptions};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("usage: order_bench model.df|model.dfs [shuffles] [time-limit-s]");
    let shuffles: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
    let limit: f64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(15.0);
    let raw = std::fs::read(path).expect("read");
    let mut opts = CompileOptions::default();
    let dir = std::path::Path::new(path).parent().map(|d| d.to_path_buf()).unwrap_or_default();
    opts.files = dfcore::compile::Files::dir(dir);
    let src = if is_df(&raw) {
        let f = DfFile::from_bytes(&raw).expect("project");
        opts.unit_system =
            f.project.as_deref().and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok()).and_then(|v| serde_json::from_value(v.get("unit_system")?.clone()).ok());
        f.script.clone()
    } else {
        String::from_utf8_lossy(&raw).into_owned()
    };
    let base = compile(&src, &opts);
    assert!(!base.has_errors(), "the model has errors");
    let n = base.eqs.len();
    let sopts = SolveOptions { robust_seconds: limit, ..SolveOptions::default() };
    let mut runs: Vec<(String, Vec<usize>)> = vec![("as written".into(), (0..n).collect()), ("reversed".into(), (0..n).rev().collect())];
    for seed in 1..=shuffles {
        // xorshift64* Fisher-Yates
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = || {
            s ^= s >> 12;
            s ^= s << 25;
            s ^= s >> 27;
            s.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let mut p: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            p.swap(i, (next() % (i as u64 + 1)) as usize);
        }
        runs.push((format!("shuffle {seed}"), p));
    }
    for (name, perm) in runs {
        let mut m = compile(&src, &opts);
        let eqs = std::mem::take(&mut m.eqs);
        let mut slots: Vec<Option<_>> = eqs.into_iter().map(Some).collect();
        m.eqs = perm.iter().map(|&i| slots[i].take().unwrap()).collect();
        let t = std::time::Instant::now();
        let (_, sol) = solver::solve(&m, &sopts);
        println!(
            "{name:<12} {:>8.2} s  {}",
            t.elapsed().as_secs_f64(),
            if sol.converged { "converged".to_string() } else { format!("FAILED: {}", sol.message.chars().take(80).collect::<String>()) }
        );
    }
}
