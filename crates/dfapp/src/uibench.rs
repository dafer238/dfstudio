//! Benchmark of the interactive side: the whole application driven without a
//! window, one frame at a time, with synthetic mouse and keyboard input.
//!
//! ```bash
//! cargo test --release -p dfapp --features uibench ui_bench -- --ignored --nocapture
//! ```
//!
//! Each line gives, for one scenario, the time of a frame (median, 95th
//! percentile and slowest), the heap allocations per frame, and a
//! fingerprint of what the last frame draws, to check that a change of the
//! code does not change the picture. A frame is everything the CPU does for
//! it up to the triangles handed to the graphics card: the application's
//! code, egui's layout and the tessellation. Uploading and drawing them is
//! not included.
//!
//! `UIBENCH_FILTER=text` runs the scenarios whose name contains the text,
//! `UIBENCH_FRAMES=n` sets the frames per scenario, `UIBENCH_MODEL=a.df,b.df`
//! adds project files, and `UIBENCH_OUT=file.tsv` also writes the table there.

use super::*;
use crate::plots::PlotKind;
use egui::{pos2, vec2, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TouchPhase};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

struct Counting;
static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(l.size() as u64, Relaxed);
        LIVE.fetch_add(l.size() as u64, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as u64, Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Relaxed);
        BYTES.fetch_add(n as u64, Relaxed);
        LIVE.fetch_add(n as u64, Relaxed);
        LIVE.fetch_sub(l.size() as u64, Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const SIZE: egui::Vec2 = vec2(1400.0, 860.0);

struct Bench {
    ctx: egui::Context,
    app: DfApp,
    frame: eframe::Frame,
    time: f64,
    /// (ms, allocations, bytes) of the frames of the running scenario.
    log: Vec<(f64, u64, u64)>,
    look: u64,
    delay: Duration,
    filter: String,
    frames: usize,
    out: String,
    model: String,
}

impl Bench {
    fn new(model: &str, set: impl FnOnce(&mut DfApp)) -> Bench {
        let ctx = egui::Context::default();
        ctx.set_theme(egui::ThemePreference::Light);
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = DfApp::new(&cc, None);
        set(&mut app);
        let env = |k: &str| std::env::var(k).ok();
        let mut b = Bench {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            log: Vec::new(),
            look: 0,
            delay: Duration::ZERO,
            filter: env("UIBENCH_FILTER").unwrap_or_default(),
            frames: env("UIBENCH_FRAMES").and_then(|n| n.parse().ok()).unwrap_or(120),
            out: String::new(),
            model: model.into(),
        };
        b.settle();
        b
    }

    /// Run frames until the analysis of the text on screen has arrived.
    fn settle(&mut self) {
        for _ in 0..3 {
            self.step(vec![]);
        }
        let t = Instant::now();
        while (self.app.worker.busy || self.app.last_edit.is_some()) && t.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(10));
            self.step(vec![]);
        }
        // the times shown in the status bar differ from run to run
        self.new_solution();
        for _ in 0..5 {
            self.step(vec![]);
        }
    }

    /// One frame with these input events.
    fn step(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.time), events, focused: true, ..Default::default() };
        let (a0, b0, t0) = (ALLOCS.load(Relaxed), BYTES.load(Relaxed), Instant::now());
        let out = self.ctx.run_ui(input, |ui| eframe::App::ui(&mut self.app, ui, &mut self.frame));
        let prims = self.ctx.tessellate(out.shapes.clone(), out.pixels_per_point);
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        self.log.push((ms, ALLOCS.load(Relaxed) - a0, BYTES.load(Relaxed) - b0));
        self.delay = out.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for p in &prims {
            for x in [p.clip_rect.min.x, p.clip_rect.min.y, p.clip_rect.max.x, p.clip_rect.max.y] {
                x.to_bits().hash(&mut h);
            }
            if let egui::epaint::Primitive::Mesh(m) = &p.primitive {
                for v in &m.vertices {
                    (v.pos.x.to_bits(), v.pos.y.to_bits(), v.color.to_array()).hash(&mut h);
                }
            }
        }
        self.look = h.finish();
        out.drop_without_applying_deltas();
    }

    /// Time `n` frames, frame `k` with the events `ev(k)`.
    fn run(&mut self, name: &str, n: usize, mut ev: impl FnMut(&mut Bench, usize) -> Vec<Event>) {
        if !format!("{}/{name}", self.model).contains(&self.filter) {
            return;
        }
        for _ in 0..4 {
            self.step(vec![]);
        }
        self.log.clear();
        for k in 0..n {
            let e = ev(self, k);
            self.step(e);
        }
        if n == 0 {
            return;
        }
        // comparing what is drawn: let the note of unsaved changes, which
        // follows the clock, appear first
        if std::env::var("UIBENCH_LOOK").is_ok() {
            let log = self.log.clone();
            std::thread::sleep(Duration::from_millis(270));
            for _ in 0..3 {
                self.step(vec![]);
            }
            self.log = log;
        }
        self.report(name);
        // let go of everything
        self.step(vec![Event::PointerGone]);
    }

    fn report(&mut self, name: &str) {
        let mut ms: Vec<f64> = self.log.iter().map(|l| l.0).collect();
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        let q = |p: f64| ms[((n - 1) as f64 * p).round() as usize];
        let mean = |f: fn(&(f64, u64, u64)) -> u64| self.log.iter().map(f).sum::<u64>() as f64 / n as f64;
        let line = format!("{}/{name}\t{:.3}\t{:.3}\t{:.3}\t{:.0}\t{:.1}\t{:016x}", self.model, q(0.5), q(0.95), q(1.0), mean(|l| l.1), mean(|l| l.2) / 1024.0, self.look);
        println!("{line}");
        let _ = writeln!(self.out, "{line}");
    }

    /// Leave the application alone for a while: how often it redraws and
    /// what that costs.
    fn idle(&mut self, name: &str, secs: f64) {
        if !format!("{}/{name}", self.model).contains(&self.filter) {
            return;
        }
        for _ in 0..30 {
            self.step(vec![]);
        }
        self.log.clear();
        let t = Instant::now();
        while t.elapsed().as_secs_f64() < secs {
            let left = secs - t.elapsed().as_secs_f64();
            std::thread::sleep(self.delay.min(Duration::from_secs_f64(left.max(0.0))));
            if t.elapsed().as_secs_f64() < secs {
                self.time = self.time.max(t.elapsed().as_secs_f64());
                self.step(vec![]);
            }
        }
        let cpu: f64 = self.log.iter().map(|l| l.0).sum();
        let line = format!("{}/{name}\t{:.2} frames/s\t{:.3} ms of CPU per s", self.model, self.log.len() as f64 / secs, cpu / secs);
        println!("{line}");
        let _ = writeln!(self.out, "{line}");
    }

    /// Replace the analysis by a newer one of the same model, as a live
    /// solve does.
    fn new_solution(&mut self) {
        let Some(a) = self.app.analysis.clone() else { return };
        self.app.gen += 1;
        let warm: HashMap<String, (f64, String)> = match &a.solution {
            Some(s) => a
                .model
                .vars
                .iter()
                .enumerate()
                .map(|(i, v)| (v.name.clone(), (s.x[i], a.model.unit_system.unit_for(a.model.var_dim(i as u32).unwrap_or(dfcore::units::Dim::NONE)).symbol)))
                .collect(),
            None => HashMap::new(),
        };
        let mut n = crate::analysis::run(Request {
            gen: self.app.gen,
            text: self.app.s.text.clone(),
            opts: CompileOptions { unit_system: Some(self.app.s.unit_system.clone()), check_fluids: true, files: Default::default() },
            solve: true,
            solve_opts: Default::default(),
            warm: Some(Arc::new(warm)),
            fallback: None,
            init: Arc::new(self.app.s.init.clone()),
        });
        n.compile_ms = 1.0;
        n.analyse_ms = 1.0;
        if let Some(s) = &mut n.solution {
            s.elapsed_ms = 1.0;
        }
        self.app.analysis = Some(Arc::new(n));
    }

    fn all(&mut self) {
        let n = self.frames;
        let mid = pos2(700.0, 450.0);
        let moving = |k: usize| vec![Event::PointerMoved(mid + vec2(3.0 * (k % 80) as f32, 2.0 * (k % 60) as f32))];
        let wheel = |d: f32, m: Modifiers| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, d),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: m,
        };
        let button = |p: Pos2, pressed: bool| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };

        // ---- equations
        self.app.tab = Tab::Equations;
        self.app.eq_view = EqView::Editor;
        self.idle("editor idle", 3.0);
        self.run("editor hover", n, |_, k| moving(k));
        self.run("editor scroll", n, |_, k| vec![Event::PointerMoved(pos2(500.0, 400.0)), wheel(if (k / 40) % 2 == 0 { -60.0 } else { 60.0 }, Modifiers::NONE)]);
        let live = std::mem::replace(&mut self.app.s.live_solve, false);
        let text = self.app.s.text.clone();
        let at = pos2(500.0, 330.0);
        self.run("editor typing", n, |b, k| match k {
            0 => vec![Event::PointerMoved(at), button(at, true), button(at, false)],
            _ if k % 8 == 7 => vec![Event::Text(" ".into())],
            _ => {
                b.app.editor.completion_rows = 12;
                vec![Event::Text("a".into())]
            }
        });
        self.app.s.text = text;
        self.app.s.live_solve = live;
        self.app.editor.completion = None;
        self.app.last_edit = Some(Instant::now());
        self.settle();
        let first = self.app.analysis.as_ref().and_then(|a| a.model.vars.last().map(|v| v.name.clone()));
        self.app.focus = first.clone();
        self.run("editor focus", n, |_, k| moving(k));
        self.app.eq_view = EqView::Dependencies;
        self.app.graph.show_all = false;
        self.run("dependencies focus", n, |_, k| moving(k));
        self.app.focus = None;
        self.run("dependencies all", n / 2, |_, k| moving(k));
        self.app.eq_view = EqView::InitialValues;
        self.run("initial values", n, |_, k| moving(k));
        self.app.eq_view = EqView::Editor;

        // ---- solution
        self.app.tab = Tab::Solution;
        self.run("solution hover", n, |_, k| moving(k));
        self.run("solution scroll", n, |_, k| vec![Event::PointerMoved(mid), wheel(if (k / 60) % 2 == 0 { -60.0 } else { 60.0 }, Modifiers::NONE)]);
        self.app.sol_view = SolView::Arrays;
        self.run("arrays scroll", n, |_, k| vec![Event::PointerMoved(mid), wheel(if (k / 60) % 2 == 0 { -60.0 } else { 60.0 }, Modifiers::NONE)]);
        self.app.sol_view = SolView::Variables;

        // ---- cycle diagram
        if !self.app.s.cycle.comps.is_empty() {
            self.app.tab = Tab::Cycle;
            self.app.cycle_view = CycleView::Diagram;
            self.run("cycle hover", n, |_, k| moving(k));
            self.idle("cycle idle", 3.0);
            self.run("cycle pan", n, |_, k| {
                let p = mid + vec2(2.0 * (k % 50) as f32, 1.0 * (k % 50) as f32);
                let mut e = vec![Event::PointerMoved(p)];
                if k == 0 {
                    e.push(Event::PointerButton { pos: p, button: PointerButton::Middle, pressed: true, modifiers: Modifiers::NONE });
                }
                if k == n - 1 {
                    e.push(Event::PointerButton { pos: p, button: PointerButton::Middle, pressed: false, modifiers: Modifiers::NONE });
                }
                e
            });
            self.run("cycle zoom", n, |_, k| vec![Event::PointerMoved(mid), wheel(if (k / 10) % 2 == 0 { 20.0 } else { -20.0 }, Modifiers::NONE)]);
            self.run("cycle move component", n, |b, k| {
                let c = &mut b.app.s.cycle.comps[0];
                c.pos[0] += if (k / 20) % 2 == 0 { 2.0 } else { -2.0 };
                vec![Event::PointerMoved(mid)]
            });
            self.run("cycle new solution", 8, |b, _| {
                b.new_solution();
                vec![]
            });
            self.app.cycle_view = CycleView::Components;
            self.run("components hover", n, |_, k| moving(k));
            self.app.cycle_view = CycleView::Diagram;
        }

        // ---- plots
        self.app.tab = Tab::Plots;
        for i in 0..self.app.s.plots.plots.len() {
            self.app.s.plots.sel = i;
            let p = &self.app.s.plots.plots[i];
            let tag = format!("plot {i} {:?}", p.kind);
            let xy = [p.kind == PlotKind::Surface];
            self.run(&format!("{tag} first"), 1, |b, _| {
                b.app.plots = PlotsUi::default();
                crate::curves::forget();
                vec![]
            });
            self.run(&format!("{tag} hover"), n, |_, k| moving(k));
            self.run(&format!("{tag} pan"), n, |_, k| {
                let p = pos2(750.0, 450.0) + vec2(2.0 * (k % 50) as f32, 1.0 * (k % 50) as f32);
                let mut e = vec![Event::PointerMoved(p)];
                if k == 0 || k == n - 1 {
                    e.push(button(p, k == 0));
                }
                e
            });
            self.run(&format!("{tag} zoom"), n, |_, k| vec![Event::PointerMoved(mid), wheel(if (k / 10) % 2 == 0 { 20.0 } else { -20.0 }, Modifiers::COMMAND)]);
            if !xy[0] {
                self.run(&format!("{tag} edit title"), n / 2, |b, k| {
                    b.app.s.plots.plots[i].title = format!("Title {}", k % 10);
                    vec![]
                });
            }
            self.run(&format!("{tag} new solution"), 5, |b, _| {
                b.new_solution();
                vec![]
            });
        }
        self.app.s.plots.sel = 0;
        self.idle("plots idle", 3.0);

        // ---- one tab after another
        self.run("switch tabs", n, |b, k| {
            b.app.tab = [Tab::Equations, Tab::Solution, Tab::Analysis, Tab::Plots, Tab::Cycle][k % 5];
            vec![]
        });
    }
}

/// One plot of every kind.
fn add_plots(app: &mut DfApp, kinds: &[PlotKind]) {
    let Some(a) = app.analysis.clone() else { return };
    for k in kinds {
        let d = {
            let inp = PlotInputs {
                analysis: &a,
                tables: &app.s.tables,
                studies: &app.studies,
                display_units: &app.units,
                unit_prefs: Some(&app.s.unit_prefs),
                script: &app.s.text,
                cycle: Some(&app.s.cycle),
            };
            PlotsUi::new_plot(*k, &app.s.plots, &inp)
        };
        app.s.plots.plots.push(d);
    }
}

/// A long script: `n` states, five equations each, one per line.
fn long_script(n: usize) -> String {
    let mut s = String::from("$UnitSystem SI\n// a long model, one equation per line\n");
    for i in 1..=n {
        let _ = writeln!(s, "// state {i}");
        let _ = writeln!(s, "T[{i}] = {} [K]", 300 + i);
        let _ = writeln!(s, "P[{i}] = {} [kPa]            // pressure", 100 + 5 * i);
        let _ = writeln!(s, "h[{i}] = enthalpy(Water, T=T[{i}], P=P[{i}])");
        let _ = writeln!(s, "s[{i}] = entropy(Water, T=T[{i}], P=P[{i}])");
        let _ = writeln!(s, "x_{i} = h[{i}] - 273.15 [K] * s[{i}]");
    }
    s
}

#[test]
#[ignore = "benchmark: run in release with --nocapture"]
fn ui_bench() {
    println!("scenario\tmedian ms\tp95 ms\tmax ms\tallocs/frame\tKiB/frame\tlook");
    let mut out = String::new();
    let run = |mut b: Bench, out: &mut String| {
        b.all();
        println!("{}/heap in use\t{:.2} MiB", b.model, LIVE.load(Relaxed) as f64 / 1048576.0);
        out.push_str(&b.out);
    };
    let only = std::env::var("UIBENCH_ONLY").unwrap_or_default();
    let on = |m: &str| only.is_empty() || only.split(',').any(|o| o == m);
    if on("rankine") {
        let mut b = Bench::new("rankine", |app| {
            let t = &crate::templates::ALL[0];
            app.reset_document();
            app.s.text = t.script.into();
            app.s.cycle = (t.diagram)();
            (t.studies)(&mut app.s);
            app.submit(true);
        });
        let a = b.app.analysis.clone().unwrap();
        let du = b.app.units.clone();
        for t in &mut b.app.s.tables {
            t.solve_now(&a, &du).unwrap();
        }
        let have: Vec<PlotKind> = b.app.s.plots.plots.iter().map(|p| p.kind).collect();
        let more: Vec<PlotKind> = PlotKind::MENU.iter().flat_map(|m| m.1).copied().filter(|k| !have.contains(k)).collect();
        add_plots(&mut b.app, &more);
        run(b, &mut out);
    }
    if on("table") {
        let mut b = Bench::new("table", |app| {
            let t = &crate::templates::ALL[0];
            app.reset_document();
            app.s.text = t.script.into();
            (t.studies)(&mut app.s);
            app.s.plots.plots.clear();
            app.submit(true);
        });
        let a = b.app.analysis.clone().unwrap();
        let du = b.app.units.clone();
        // a table of 3000 rows: the rows of the template over and over
        b.app.s.tables.truncate(1);
        let t = &mut b.app.s.tables[0];
        t.solve_now(&a, &du).unwrap();
        let n = t.rows();
        for k in n..3000 {
            let row = t.cells[k % n].clone();
            t.cells.push(row);
            let shifted = t.results[k % n].as_ref().map(|r| r.iter().map(|x| x * (1.0 + 1e-4 * (k / n) as f64)).collect());
            t.results.push(shifted);
            t.converged.push(t.converged[k % n]);
        }
        add_plots(&mut b.app, &[PlotKind::XY, PlotKind::Scatter, PlotKind::Histogram]);
        run(b, &mut out);
    }
    if on("long") {
        let mut b = Bench::new("long", |app| {
            app.reset_document();
            app.s.text = long_script(200);
            for k in 0..6 {
                let t = &crate::templates::ALL[k % 4];
                crate::templates::insert(&mut app.s.cycle, &(t.diagram)());
            }
            app.submit(true);
        });
        add_plots(&mut b.app, &[PlotKind::XY, PlotKind::Property]);
        run(b, &mut out);
    }
    for p in std::env::var("UIBENCH_MODEL").unwrap_or_default().split(',').filter(|p| !p.is_empty()) {
        let name = std::path::Path::new(p).file_stem().unwrap().to_string_lossy().to_string();
        if !on(&name) {
            continue;
        }
        let mut b = Bench::new(&name, |app| {
            assert!(app.load_path(p.into()), "{}", app.status);
        });
        if b.app.s.plots.plots.is_empty() {
            add_plots(&mut b.app, &[PlotKind::Property, PlotKind::Composite]);
        }
        run(b, &mut out);
    }
    if let Ok(f) = std::env::var("UIBENCH_OUT") {
        std::fs::write(f, out).unwrap();
    }
}
