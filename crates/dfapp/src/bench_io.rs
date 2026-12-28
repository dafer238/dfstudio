//! Benchmark of input and output: figure export in every format, the PDF
//! report, tables as XLSX and CSV, and project files. Built only with the
//! `bench-io` feature, so it costs nothing elsewhere:
//!
//! ```text
//! cargo test --release -p dfapp --features bench-io bench_io -- --nocapture
//! ```
//!
//! One line per case: median and minimum time, peak of live heap memory
//! above the start of the case, memory allocated in total, number of
//! allocations and size of the output. `DF_BENCH_ONLY=text` runs the cases
//! whose name holds the text, `DF_BENCH_PROJECT=file.df` adds the same
//! operations on a project of your own, `DF_BENCH_SECONDS` sets the time
//! spent on each case (1 s).

use crate::analysis::{run, Analysis, Request};
use crate::app::Settings;
use crate::figplot::{mm_to_pt, render, PlotSpec, SeriesSpec};
use crate::figure::{encode, Figure, Format};
use crate::plots::{Marker, PlotInputs, PlotKind, PlotsUi};
use crate::plotstyle::{PlotStyle, Preset};
use crate::studies_ui::ParamTable;
use dfcore::dffile::{Artifact, DfFile};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// The system allocator, counting.
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);

fn grown(n: usize) {
    PEAK.fetch_max(LIVE.fetch_add(n, Relaxed) + n, Relaxed);
    TOTAL.fetch_add(n, Relaxed);
    COUNT.fetch_add(1, Relaxed);
}

// SAFETY: every call is passed on to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        grown(l.size());
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        grown(l.size());
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        // the old block counts until the new one is there, as when it moves
        grown(n);
        LIVE.fetch_sub(l.size(), Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Run `f` for about a second (3 to 300 times) and print its line. `f`
/// returns the size of its output.
fn case(name: &str, mut f: impl FnMut() -> usize) {
    if std::env::var("DF_BENCH_ONLY").is_ok_and(|o| !name.contains(&o)) {
        return;
    }
    let secs = std::env::var("DF_BENCH_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    // the first run fills caches (fonts) and is not counted
    let size = f();
    let live = LIVE.load(Relaxed);
    PEAK.store(live, Relaxed);
    let (total, count) = (TOTAL.load(Relaxed), COUNT.load(Relaxed));
    f();
    let (peak, total, count) = (PEAK.load(Relaxed) - live, TOTAL.load(Relaxed) - total, COUNT.load(Relaxed) - count);
    let mut ms = Vec::new();
    let t0 = Instant::now();
    while ms.len() < 3 || (t0.elapsed().as_secs_f64() < secs && ms.len() < 300) {
        let t = Instant::now();
        std::hint::black_box(f());
        ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    ms.sort_by(f64::total_cmp);
    let mb = |b: usize| b as f64 / 1048576.0;
    println!("{name:<34} {:>10.3} ms (min {:>10.3})  peak {:>8.2} MB  total {:>8.2} MB  {count:>8} allocs  out {size:>9} B", ms[ms.len() / 2], ms[0], mb(peak), mb(total));
}

fn solve(s: &Settings) -> Analysis {
    run(Request {
        gen: 1,
        text: s.text.clone(),
        opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
        solve: true,
        solve_opts: Default::default(),
        warm: None,
        fallback: None,
        init: s.init.clone().into(),
    })
}

/// A parametric table of `rows` runs, 3 inputs and 5 outputs, as solved.
fn large_table(a: &Analysis, rows: usize) -> ParamTable {
    let names: Vec<String> = a.model.vars.iter().map(|v| v.name.clone()).take(8).collect();
    let x = |r: usize, k: usize| 100.0 * (1.0 + (r * (k + 3)) as f64 * 1.234567e-3).sin() + 300.0;
    let mut t = ParamTable { inputs: names[..3].to_vec(), outputs: names[3..].to_vec(), ..Default::default() };
    t.fill_from = vec!["1".into(); 3];
    t.fill_to = vec!["2".into(); 3];
    t.cells = (0..rows).map(|r| (0..3).map(|k| format!("{:.4}", x(r, k))).collect()).collect();
    t.results = (0..rows).map(|r| Some((3..8).map(|k| x(r, k)).collect())).collect();
    t.converged = vec![true; rows];
    t
}

/// What the report shows, as the application collects it.
fn content(s: &Settings, a: &Analysis, title: &str) -> crate::report::Content {
    let du = s.units_for(&a.model);
    let st = PlotStyle::preset(Preset::Ieee);
    let size = (mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
    let studies = crate::studies_ui::StudiesUi::default();
    let cinp = crate::cycle::CycleInputs { analysis: a, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text };
    let reports = crate::components::reports(&s.cycle, &cinp);
    let book = book(s, a, Some(&reports));
    let inp = PlotInputs { analysis: a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
    let mut ui = PlotsUi::default();
    let plots = s
        .plots
        .plots
        .iter()
        .filter(|d| d.kind != PlotKind::Surface)
        .filter_map(|d| ui.spec(d, &inp, &st, false).map(|sp| (d.name.clone(), render(&sp, &st, size.0, size.1))))
        .collect();
    let charts = reports
        .iter()
        .map(|r| {
            let figs = r.charts.iter().filter(|c| c.missing.is_empty()).map(|ch| render(&crate::components::chart_spec(ch, &st), &st, size.0, size.1)).collect();
            (r.title.clone(), figs)
        })
        .collect();
    let diagram = crate::cycle::diagram_figure(&s.cycle, &cinp, 1.0);
    crate::report::Content { title: title.into(), subtitle: "Unit system: benchmark".into(), script: s.text.clone(), book, plots, opt_plot: None, diagram, charts }
}

fn book(s: &Settings, a: &Analysis, reports: Option<&[crate::components::Report]>) -> crate::tables::Book {
    let du = s.units_for(&a.model);
    let src = crate::tables::Source {
        a,
        units: &du,
        unit_prefs: Some(&s.unit_prefs),
        script: &s.text,
        init: &s.init,
        tables: &s.tables,
        opt: &s.opt,
        opt_result: None,
        opt_vars: &[],
        goal: None,
        cycle: &s.cycle,
        role: &|_| "calc",
        reports,
    };
    crate::tables::collect(&src, Default::default())
}

fn figure_cases(name: &str, fig: &Figure) {
    for f in Format::ALL {
        case(&format!("{name}: {}", f.ext()), || encode(fig, f, 600.0, name).unwrap().len());
    }
}

/// Save, open, compare and report a project.
fn project_cases(name: &str, s: &Settings, a: &Analysis, files: &[Artifact]) {
    use dfcore::locale::Separators;
    let r = Default::default();
    let bytes = || crate::project::to_df(s, &r, Some(a), files, &Default::default()).to_bytes().unwrap();
    case(&format!("{name}: save .df"), || bytes().len());
    let b = bytes();
    let mut s2 = Settings::default();
    case(&format!("{name}: open .df"), || {
        let (f, ..) = crate::project::apply_df(DfFile::from_bytes(&b).unwrap(), &mut s2);
        f.len() + s2.text.len()
    });
    case(&format!("{name}: unsaved-changes check"), || crate::project::fingerprint(s, &r, files) as usize & 1);
    let bk = book(s, a, None);
    case(&format!("{name}: tables xlsx"), || crate::tables::book_xlsx(&bk).unwrap().len());
    case(&format!("{name}: tables csv"), || crate::tables::book_csv(&bk, Separators::Comma).len());
    case(&format!("{name}: report, collect"), || content(s, a, name).plots.len());
    let c = content(s, a, name);
    case(&format!("{name}: report, pdf"), || crate::report::build(&c, &Default::default()).len());
}

#[test]
fn bench_io() {
    // figures of an example, as exported by default (600 dpi)
    let t = crate::templates::ALL.iter().find(|t| t.name == "Recuperated Brayton").unwrap();
    let mut s = Settings { text: t.script.to_string(), cycle: (t.diagram)(), ..Default::default() };
    (t.studies)(&mut s);
    let a = solve(&s);
    let du = s.units_for(&a.model);
    for table in &mut s.tables {
        table.solve_now(&a, &du).unwrap();
    }
    let c = content(&s, &a, "example");
    figure_cases("T-s plot", &c.plots[0].1);
    figure_cases("cycle diagram", c.diagram.as_ref().unwrap());

    // a study of many points: four curves of 5000 points with markers
    let st = PlotStyle::preset(Preset::Elsevier);
    let mut spec = PlotSpec { grid: true, ..Default::default() };
    for k in 0..4 {
        let y = |i: usize| (i as f64 * 0.004 + k as f64).sin() * (1.0 + 0.2 * (i as f64 * 0.11).cos()) + k as f64;
        let mut x = SeriesSpec::line((0..5000).map(|i| [i as f64 * 0.01, y(i)]).collect(), st.color(k), st.line_pt);
        x.marker = Marker::Circle;
        x.size = st.marker_pt;
        spec.series.push(x);
    }
    let (w, h) = (mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
    figure_cases("20000-point plot", &render(&spec, &st, w, h));

    project_cases("example", &s, &a, &[]);
    // a large project: 5000 runs and 4 MB of attached data
    let csv: String = (0..200_000).map(|i| format!("{i},{:.6}\n", (i as f64 * 0.37).sin())).collect();
    s.tables = vec![large_table(&a, 5000)];
    project_cases("large", &s, &a, &[Artifact { name: "data.csv".into(), data: csv.into_bytes() }]);

    if let Ok(p) = std::env::var("DF_BENCH_PROJECT") {
        let mut s = Settings::default();
        let (files, ..) = crate::project::apply_df(DfFile::load(&p).unwrap(), &mut s);
        let a = solve(&s);
        let c = content(&s, &a, "project");
        if let Some((_, f)) = c.plots.first() {
            figure_cases("project plot", f);
        }
        if let Some(f) = &c.diagram {
            figure_cases("project diagram", f);
        }
        project_cases("project", &s, &a, &files);
    }
}
