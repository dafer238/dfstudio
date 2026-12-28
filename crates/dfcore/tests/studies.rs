#![cfg(feature = "coolprop")]
use dfcore::studies::*;
use dfcore::{compile, CompileOptions, SolveOptions};

const RANKINE: &str = include_str!("../../../examples/rankine.dfs");

#[test]
fn parametric_rows_in_parallel() {
    let m = compile(RANKINE, &CompileOptions::default());
    let p2 = m.var("P[2]").unwrap();
    let rows: Vec<Vec<f64>> = (0..40).map(|i| vec![20.0 + 5.0 * i as f64]).collect();
    let sols = parametric(&m, &[p2], &rows, &SolveOptions::default(), None).unwrap();
    assert_eq!(sols.len(), 40);
    assert!(sols.iter().all(|s| s.converged));
    let eta = m.var("eta_th").unwrap() as usize;
    // efficiency increases with boiler pressure in this range
    assert!(sols[39].x[eta] > sols[0].x[eta]);
}

/// The rows are reported as they finish (live table and status line), the
/// predictor and continuation give the same results as solving each row on
/// its own, and a stopped table leaves the rows not started unsolved.
#[test]
fn parametric_progress_predictor_and_stop() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    let m = compile(RANKINE, &CompileOptions::default());
    let p2 = m.var("P[2]").unwrap();
    let rows: Vec<Vec<f64>> = (0..24).map(|i| vec![20.0 + 10.0 * i as f64]).collect();
    let prog: ParamHandle = Default::default();
    let sols = parametric_with(&m, &[p2], &rows, &SolveOptions::default(), None, Some(&prog)).unwrap();
    let g = prog.lock().unwrap();
    assert_eq!((g.total, g.done, g.failed), (24, 24, 0));
    assert!(g.running.is_empty() && g.finished.iter().all(|s| s.is_some()));
    // same as each row solved alone
    let eta = m.var("eta_th").unwrap() as usize;
    let study = Study::new(&m, &[p2], &SolveOptions::default(), None).unwrap();
    for (r, s) in rows.iter().zip(&sols) {
        let alone = study.eval(r);
        assert!((alone.x[eta] - s.x[eta]).abs() < 1e-9);
    }
    // stopped before it starts: nothing is solved
    let stop = SolveOptions { cancel: Some(Arc::new(AtomicBool::new(true))), ..SolveOptions::default() };
    let sols = parametric(&m, &[p2], &rows, &stop, None).unwrap();
    assert_eq!(sols.len(), 24);
    assert!(sols.iter().all(|s| !s.converged));
}

/// The table solved with `n` threads.
fn table_on(n: usize, m: &dfcore::Model, inputs: &[u32], rows: &[Vec<f64>]) -> Vec<std::sync::Arc<Row>> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap();
    pool.install(|| parametric(m, inputs, rows, &SolveOptions::default(), None).unwrap())
}

/// The results do not depend, to the last bit, on the number of threads.
#[test]
fn parametric_results_do_not_depend_on_threads() {
    let bits =
        |v: &[std::sync::Arc<Row>]| -> Vec<(bool, Vec<bool>, Vec<u64>)> { v.iter().map(|s| (s.converged, s.known.clone(), s.x.iter().map(|x| x.to_bits()).collect())).collect() };
    let recuperated = include_str!("../../../examples/brayton_recuperated.dfs");
    let line: Vec<Vec<f64>> = (0..30).map(|i| vec![2.0 + 0.4 * i as f64]).collect();
    let grid: Vec<Vec<f64>> = (0..8).flat_map(|i| (0..7).map(move |j| vec![20.0 + 25.0 * i as f64, 450.0 + 30.0 * j as f64])).collect();
    // b > a has no solution; the block of x and y needs iterations
    let half = "a = 1\nb = 1\nx + y = a\nx*y = b\n";
    let region: Vec<Vec<f64>> = (0..5).flat_map(|i| (0..5).map(move |j| vec![1.0 + i as f64, 0.1 + 0.5 * j as f64])).collect();
    let opts = SolveOptions { robust_seconds: 0.0, ..SolveOptions::default() };
    for (src, inputs, rows) in [(recuperated, vec!["r_p"], &line), (RANKINE, vec!["P[2]", "T[3]"], &grid)] {
        let m = compile(src, &CompileOptions::default());
        let inputs: Vec<u32> = inputs.iter().map(|n| m.var(n).unwrap()).collect();
        let one = table_on(1, &m, &inputs, rows);
        assert!(one.iter().all(|s| s.converged));
        for n in [2, 3, 8] {
            assert!(bits(&one) == bits(&table_on(n, &m, &inputs, rows)), "{n} threads");
        }
    }
    let m = compile(half, &CompileOptions::default());
    let inputs = [m.var("a").unwrap(), m.var("b").unwrap()];
    let solve = |n: usize| rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap().install(|| parametric(&m, &inputs, &region, &opts, None).unwrap());
    let one = solve(1);
    for (r, s) in region.iter().zip(&one) {
        assert_eq!(s.converged, r[0] * r[0] >= 4.0 * r[1], "{r:?}: {}", s.message);
    }
    assert!(bits(&one) == bits(&solve(4)));
}

/// Rows far from the script's values stay on the solution the table follows:
/// from there, a = 16 converges to another one, x = -4.
#[test]
fn parametric_rows_follow_the_solution_of_the_script() {
    let m = compile("a = 4\nx^3 = a*x\n$Guess x = 2\n", &CompileOptions::default());
    let (a, x) = (m.var("a").unwrap(), m.var("x").unwrap() as usize);
    let alone = parametric(&m, &[a], &[vec![16.0]], &SolveOptions::default(), None).unwrap();
    assert!(alone[0].converged && alone[0].x[x] < 1.0, "a = 16 no longer leaves the solution: {}", alone[0].x[x]);
    for n in [2, 9, 12, 13, 100] {
        let mut rows: Vec<Vec<f64>> = (0..n).map(|i| vec![4.0 + 12.0 * i as f64 / (n - 1) as f64]).collect();
        if n == 2 {
            rows[1] = vec![6.0];
        }
        for _ in 0..2 {
            for threads in [1, 3] {
                for (r, s) in rows.iter().zip(table_on(threads, &m, &[a], &rows)) {
                    assert!(s.converged && (s.x[x] - r[0].sqrt()).abs() < 1e-7, "{n} rows, a = {}: x = {}", r[0], s.x[x]);
                }
            }
            rows.reverse();
        }
    }
}

/// Blocks that no input changes are solved once: same values, residuals and
/// warnings as a whole solve, and only for the inputs they were solved for.
#[test]
fn blocks_common_to_all_rows() {
    use dfcore::solver::{initial_values, solve_common, solve_with_common, Plan};
    let src = "Function check(x)\n  If x > 3 Then\n    Call Warning('large value')\n  EndIf\n  check := 2*x\nEnd\n\
               a = 1\nb = 4\nc = check(b)\nx + y = b\nx*y = 3\nz = a*x + c\nw^3 + w = z\nv = check(w + 4)\n$Guess x = 5\n";
    let m = compile(src, &CompileOptions::default());
    assert!(!m.has_errors(), "{:?}", m.diagnostics);
    let a = m.var("a").unwrap();
    let opts = SolveOptions::default();
    let plan = Plan::with_inactive(&m, &[a], &constant_eqs_of(&m, a));
    let x0 = initial_values(&m, &opts);
    let common = solve_common(&m, &plan, &[a], &x0, &opts);
    assert_eq!(common.len(), 3, "b, c and the block of x and y");
    for v in [1.0, 2.5, -7.0] {
        let run = |c| {
            let mut x = x0.clone();
            x[a as usize] = v;
            solve_with_common(&m, &plan, c, &mut x, &opts)
        };
        let (part, whole) = (run(Some(&common)), run(None));
        assert!(part.converged && whole.converged);
        assert_eq!((&part.x, &part.known, &part.message), (&whole.x, &whole.known, &whole.message));
        assert_eq!(part.residuals.iter().map(|r| r.to_bits()).collect::<Vec<_>>(), whole.residuals.iter().map(|r| r.to_bits()).collect::<Vec<_>>());
        assert_eq!(part.blocks.len(), whole.blocks.len());
        assert_eq!(part.message.matches("large value").count(), 1, "{}", part.message);
    }
    // a block that fails is left to each evaluation
    let m = compile("a = 1\nb = -1\nc = sqrt(b)\nd = a + 1\n", &CompileOptions::default());
    let a = m.var("a").unwrap();
    let plan = Plan::with_inactive(&m, &[a], &constant_eqs_of(&m, a));
    let x0 = initial_values(&m, &opts);
    let common = solve_common(&m, &plan, &[a], &x0, &opts);
    let mut x = x0.clone();
    let s = solve_with_common(&m, &plan, Some(&common), &mut x, &opts);
    assert!(!s.converged && s.message.contains("did not converge") && !s.known[m.var("c").unwrap() as usize]);
}

/// The property library gives the same values, to the last bit, when many
/// threads use it at once, whatever each of them computed before.
#[test]
fn property_calls_are_safe_to_run_concurrently() {
    use dfcore::props::{backend::props, Key};
    let fluids = ["Water", "CarbonDioxide", "R134a", "Air", "Ammonia", "IF97::Water"];
    let jobs: Vec<(&str, f64, f64)> = fluids.iter().flat_map(|f| (0..40).map(move |i| (*f, 310.0 + 7.0 * (i % 20) as f64, if i < 20 { 2e5 } else { 9e6 }))).collect();
    let eval = |(f, t, p): (&str, f64, f64)| -> Vec<Result<u64, String>> {
        let h = props(f, Key::H, &[Key::T, Key::P], &[t, p], None);
        let s = h.clone().and_then(|h| props(f, Key::S, &[Key::P, Key::H], &[p, h], None));
        let back = s.clone().and_then(|s| props(f, Key::T, &[Key::P, Key::S], &[p, s], None));
        [h, s, back].map(|r| r.map(f64::to_bits)).to_vec()
    };
    let one: Vec<_> = jobs.iter().map(|j| eval(*j)).collect();
    assert!(one.iter().filter(|r| r.iter().all(|v| v.is_ok())).count() > jobs.len() * 9 / 10);
    std::thread::scope(|s| {
        for k in 0..8 {
            let (jobs, one) = (&jobs, &one);
            s.spawn(move || {
                for i in 0..jobs.len() {
                    let i = (i * (2 * k + 1) * 7 + 31 * k) % jobs.len();
                    assert_eq!(eval(jobs[i]), one[i], "{:?}", jobs[i]);
                }
            });
        }
    });
}

#[test]
fn goal_seek_turbine_exit_quality() {
    let m = compile(RANKINE, &CompileOptions::default());
    let t3 = m.var("T[3]").unwrap();
    let x4 = m.var("x[4]").unwrap();
    let r = goal_seek(&m, t3, x4, 0.9, &SolveOptions::default(), None).unwrap();
    assert!((r.solution.x[x4 as usize] - 0.9).abs() < 1e-8, "{:?}", r.method);
    assert!(r.value > 550.0);
}

#[test]
fn optimise_pressure_for_net_power_density() {
    // maximise eta_th - 0.0005*P[2]: an interior optimum exists
    let src = format!("{RANKINE}\nJ = eta_th - 0.0005*P[2]\n");
    let m = compile(&src, &CompileOptions::default());
    let spec = OptSpec { objective: m.var("J").unwrap(), maximize: true, vars: vec![(m.var("P[2]").unwrap(), 5.0, 300.0)], method: OptMethod::Brent, max_evals: 200, tol: 1e-8 };
    let r = optimize(&m, &spec, &SolveOptions::default(), None).unwrap();
    let nm = optimize(&m, &OptSpec { method: OptMethod::NelderMead, ..spec.clone() }, &SolveOptions::default(), None).unwrap();
    let de = optimize(&m, &OptSpec { method: OptMethod::DifferentialEvolution, max_evals: 400, ..spec.clone() }, &SolveOptions::default(), None).unwrap();
    assert!(r.best[0] > 5.0 && r.best[0] < 300.0);
    assert!((nm.objective - r.objective).abs() < 1e-5, "{} vs {}", nm.objective, r.objective);
    assert!((de.objective - r.objective).abs() < 1e-4, "{} vs {}", de.objective, r.objective);
}

#[test]
fn control_loop_directive() {
    let src = format!("{RANKINE}\n$Control vary m_dot to make W_t = 100000\n");
    let m = compile(&src, &CompileOptions::default());
    assert!(!m.has_errors(), "{:?}", m.diagnostics);
    let (_, s, log) = solve_with_controls(&m, &SolveOptions::default(), None).unwrap();
    assert!(s.converged, "{} {:?}", s.message, log);
    assert!((s.x[m.var("W_t").unwrap() as usize] - 100000.0).abs() < 1e-4);
}

#[test]
fn goal_seek_two_targets() {
    // vary boiler pressure and turbine inlet temperature so that the cycle
    // efficiency and the turbine exit quality both reach given values
    let m = compile(RANKINE, &CompileOptions::default());
    let (p2, t3) = (m.var("P[2]").unwrap(), m.var("T[3]").unwrap());
    let (eta, x4) = (m.var("eta_th").unwrap(), m.var("x[4]").unwrap());
    let r = goal_seek_multi(&m, &[p2, t3], &[(eta, 0.36), (x4, 0.88)], &SolveOptions::default(), None).unwrap();
    let s = &r.solution;
    assert!(s.converged);
    assert!((s.x[eta as usize] - 0.36).abs() < 1e-7, "eta {} ({})", s.x[eta as usize], r.method);
    assert!((s.x[x4 as usize] - 0.88).abs() < 1e-7, "x4 {}", s.x[x4 as usize]);
    assert_eq!(r.values, vec![s.x[p2 as usize], s.x[t3 as usize]]);
    // single pair goes through the 1-D path
    let r1 = goal_seek_multi(&m, &[t3], &[(x4, 0.9)], &SolveOptions::default(), None).unwrap();
    assert!((r1.solution.x[x4 as usize] - 0.9).abs() < 1e-8);
    assert!(goal_seek_multi(&m, &[t3], &[(x4, 0.9), (eta, 0.3)], &SolveOptions::default(), None).is_err());
}

#[test]
fn parameter_matching_by_difference() {
    // the app turns "make W_t equal to W_target by changing m_dot" into
    // `__match_0 = (W_t) - (W_target)` driven to zero
    let src = format!("{RANKINE}\nW_target = 50000\n\n__match_0 = (W_t) - (W_target)\n");
    let m = compile(&src, &CompileOptions::default());
    let (md, mt) = (m.var("m_dot").unwrap(), m.var("__match_0").unwrap());
    let r = goal_seek_multi(&m, &[md], &[(mt, 0.0)], &SolveOptions::default(), None).unwrap();
    let wt = r.solution.x[m.var("W_t").unwrap() as usize];
    assert!((wt - 50000.0).abs() < 1e-4, "W_t = {wt} ({})", r.method);
    assert!((r.values[0] - 50.0 * 50000.0 / 60944.396).abs() < 1e-3, "m_dot = {}", r.values[0]);
}
