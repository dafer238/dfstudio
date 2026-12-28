//! The application driven without a window: when it draws again by itself,
//! and what it keeps from one frame to the next.

use super::*;
use egui::{pos2, Event, Modifiers, RawInput, Rect};

struct Run {
    ctx: egui::Context,
    app: DfApp,
    frame: eframe::Frame,
    t0: Instant,
    /// When the application wants to be drawn again.
    delay: Duration,
    /// Titles asked for in the last frame.
    titles: Vec<String>,
    frames: usize,
}

impl Run {
    fn new(script: &str) -> Run {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = DfApp::new(&cc, None);
        app.new_project();
        app.s.text = script.into();
        app.submit(true);
        let mut r = Run { ctx, app, frame: eframe::Frame::_new_kittest(), t0: Instant::now(), delay: Duration::ZERO, titles: Vec::new(), frames: 0 };
        let t = Instant::now();
        while r.app.worker.busy || r.app.analysis.is_none() {
            assert!(t.elapsed() < Duration::from_secs(60), "the analysis did not arrive");
            std::thread::sleep(Duration::from_millis(5));
            r.step(vec![]);
        }
        r
    }

    fn step(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1200.0, 800.0))),
            time: Some(self.t0.elapsed().as_secs_f64()),
            events,
            ..Default::default()
        };
        let out = self.ctx.run_ui(input, |ui| eframe::App::ui(&mut self.app, ui, &mut self.frame));
        let v = &out.viewport_output[&egui::ViewportId::ROOT];
        self.delay = v.repaint_delay;
        self.titles = v
            .commands
            .iter()
            .filter_map(|c| match c {
                egui::ViewportCommand::Title(t) => Some(t.clone()),
                _ => None,
            })
            .collect();
        self.frames += 1;
        out.drop_without_applying_deltas();
    }

    /// Draw only when the application asks for it, as eframe does, until
    /// `done` or until it asks for nothing within the next `rest`.
    fn alone(&mut self, rest: Duration, done: impl Fn(&Run) -> bool) {
        let t = Instant::now();
        while self.delay < rest && !done(self) {
            assert!(t.elapsed() < Duration::from_secs(20), "still drawing after 20 s ({} frames)", self.frames);
            std::thread::sleep(self.delay);
            self.step(vec![]);
        }
    }
}

const REST: Duration = Duration::from_secs(10);

fn key() -> Event {
    Event::Key { key: egui::Key::F9, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn an_idle_window_is_not_drawn() {
    let mut r = Run::new("x = 5\ny = 2*x");
    r.alone(REST, |_| false);
    // after the last input eframe still has the session to store, once
    assert!(r.delay <= STORE_SESSION_AFTER, "{:?}", r.delay);
    eframe::App::save(&mut r.app, &mut NoStorage);
    r.step(vec![]);
    r.alone(Duration::MAX, |_| false);
    assert_eq!(r.delay, Duration::MAX);
    // the pointer passing over the window is drawn and nothing else follows
    let n = r.frames;
    r.step(vec![Event::PointerMoved(pos2(600.0, 780.0))]);
    r.alone(REST, |_| false);
    assert!(r.frames - n < 60, "{} frames after a move of the pointer", r.frames - n);
}

struct NoStorage;
impl eframe::Storage for NoStorage {
    fn get_string(&self, _: &str) -> Option<String> {
        None
    }
    fn set_string(&mut self, _: &str, _: String) {}
    fn remove_string(&mut self, _: &str) {}
    fn flush(&mut self) {}
}

/// The note of unsaved changes, the title and the auto save come by
/// themselves after an edit, with no further input.
#[test]
fn an_edit_is_noticed_and_auto_saved_without_more_input() {
    let dir = std::env::temp_dir().join(format!("dfstudio_ui_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("auto.df");
    let mut r = Run::new("x = 5\ny = 2*x");
    r.app.s.path = Some(path.clone());
    r.app.save(false);
    assert!(path.is_file(), "{}", r.app.status);
    r.app.auto_save = true;
    r.alone(REST, |_| false);
    assert!(!r.app.modified);
    assert!(r.app.title_shown.ends_with("auto.df"), "{}", r.app.title_shown);

    r.step(vec![key()]);
    r.app.s.text.push_str("\nz = 3*x");
    r.alone(REST, |r| r.app.modified);
    assert!(r.app.modified, "the edit was not noticed");
    r.alone(REST, |r| r.app.title_shown.ends_with('*'));
    assert!(r.app.title_shown.ends_with("auto.df *"), "{}", r.app.title_shown);
    r.alone(REST, |_| false);
    assert!(!r.app.modified, "not saved: {}", r.app.status);
    assert!(r.app.title_shown.ends_with("auto.df"), "{}", r.app.title_shown);
    let mut other = Run::new("");
    assert!(other.app.load_path(path));
    assert!(other.app.s.text.contains("z = 3*x"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_title_is_sent_when_it_changes() {
    let mut r = Run::new("x = 5");
    r.alone(REST, |_| false);
    r.step(vec![]);
    assert!(r.titles.is_empty(), "{:?}", r.titles);
    r.app.s.path = Some("other.df".into());
    r.step(vec![]);
    assert_eq!(r.titles.len(), 1, "{:?}", r.titles);
    assert!(r.titles[0].contains("other.df"));
}

/// Kept rows are the rows computed again, and follow the filter, the role,
/// the units and the solution.
#[test]
fn kept_rows_follow_what_they_show() {
    let mut script = String::from("$UnitSystem SI\n");
    for i in 1..=12 {
        script += &format!("T[{i}] = {} [K]\nx_{i} = 2*T[{i}]\n", 300 + i);
    }
    let mut r = Run::new(&script);
    r.step(vec![]);
    let names = |a: &Analysis, v: &VarRows| -> Vec<String> { v.idx.iter().map(|&i| a.model.vars[i].name.clone()).collect() };
    let a = r.app.analysis.clone().unwrap();
    let rows = r.app.var_rows["vars_side"].clone();
    // the order of a plain sort by `natord`
    let mut sorted: Vec<String> = a.model.vars.iter().map(|v| v.name.clone()).collect();
    sorted.sort_by(|x, y| natord(x, y));
    assert_eq!(names(&a, &rows), sorted);
    r.step(vec![]);
    assert!(Rc::ptr_eq(&rows, &r.app.var_rows["vars_side"]), "kept while nothing changes");

    r.app.var_filter = "T[1".into();
    r.step(vec![]);
    let v = r.app.var_rows["vars_side"].clone();
    assert_eq!(names(&a, &v), ["t[1]", "t[10]", "t[11]", "t[12]"]);
    assert_eq!(v.units[0], "K");
    let kelvin = v.vals.clone();
    r.app.s.display_units.insert("t[1]".into(), "C".into());
    r.step(vec![]);
    let v = r.app.var_rows["vars_side"].clone();
    assert_eq!((v.units[0].as_str(), v.units[1].as_str()), ("C", "K"));
    assert_ne!(v.vals[0], kelvin[0]);
    assert!(v.vals[0].trim().parse::<f64>().is_ok_and(|x| (x - 27.85).abs() < 1e-9), "{:?}", v.vals);
    r.app.role_filter = RoleFilter::Calculated;
    r.step(vec![]);
    assert!(r.app.var_rows["vars_side"].idx.is_empty(), "T[i] are inputs");

    // the arrays table and a new solution
    r.app.tab = Tab::Solution;
    r.app.sol_view = SolView::Arrays;
    r.step(vec![]);
    let t = r.app.array_rows.clone().unwrap();
    assert_eq!((t.bases.as_slice(), t.idxs.len()), (["t".to_string()].as_slice(), 12));
    assert_eq!(t.heads[0], ("T".to_string(), "C".to_string()));
    // T[2] has K for its own unit: shown in that of the heading
    assert!(t.cols[0][1].trim().parse::<f64>().is_ok_and(|x| (x - 28.85).abs() < 1e-9), "{:?}", t.cols);
    r.app.s.text = script.replace("T[2] = 302", "T[2] = 402");
    r.app.submit(true);
    let s = Instant::now();
    while r.app.worker.busy && s.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(5));
        r.step(vec![]);
    }
    let u = r.app.array_rows.clone().unwrap();
    assert!(!Rc::ptr_eq(&t, &u));
    assert_ne!(t.cols[0][1], u.cols[0][1]);
    // (128.85 is wider: the column is aligned again)
    assert_eq!(t.cols[0][2].trim(), u.cols[0][2].trim());
}

/// A parametric table keeps its results after an edit of the script, says
/// that they are out of date until the edit is undone, and does not keep an
/// idle window drawing.
#[test]
fn an_outdated_table_is_marked_and_the_window_rests() {
    let script = "$UnitSystem SI\nx = 5\ny = 2*x";
    let mut r = Run::new(script);
    let a = r.app.analysis.clone().unwrap();
    let units = r.app.units.clone();
    let t = &mut r.app.s.tables[0];
    (t.inputs, t.outputs) = (vec!["x".into()], vec!["y".into()]);
    t.cells = vec![vec!["1".into()], vec!["2".into()]];
    t.solve_now(&a, &units).unwrap();
    r.app.tab = Tab::Analysis;
    r.step(vec![key()]);
    let outdated = |r: &Run| r.app.s.tables[0].outdated(r.app.analysis.as_ref().unwrap(), &r.app.units).is_some();
    let solve = |r: &mut Run, text: &str| {
        r.app.s.text = text.into();
        r.app.submit(true);
        let s = Instant::now();
        while r.app.worker.busy && s.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(5));
            r.step(vec![]);
        }
    };
    assert!(!outdated(&r));
    solve(&mut r, "$UnitSystem SI\nx = 5\ny = 3*x");
    assert!(outdated(&r));
    assert_eq!(r.app.s.tables[0].results, [Some(vec![2.0]), Some(vec![4.0])]);
    r.alone(REST, |_| false);
    solve(&mut r, script);
    assert!(!outdated(&r));
}

/// The dependency tables of a dropped analysis never pass for those of
/// a later one that took its place in memory.
#[test]
fn dependencies_belong_to_one_analysis() {
    let make = |n: usize| {
        let text: String = (0..=n).map(|i| format!("v{i} = {i}\n")).collect();
        let opts = CompileOptions { unit_system: None, check_fluids: false, files: Default::default() };
        let req = Request { gen: 0, text, opts, solve: false, solve_opts: SolveOptions::default(), warm: None, fallback: None, init: Default::default() };
        Arc::new(crate::analysis::run(req))
    };
    for n in 1..40 {
        let a = make(n);
        let d = Deps::new(&a);
        assert!(d.is_for(&a));
        drop(a);
        assert!(!d.is_for(&make(n + 1)));
    }
}
