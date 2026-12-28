//! Mapping between the application state and `.df` project files.

use crate::analysis::Analysis;
use crate::app::Settings;
use crate::plots::PlotsState;
use crate::studies_ui::{GoalForm, OptForm, ParamTable, StudyResults};
use dfcore::dffile::{Artifact, DfFile, Meta, Results, Table};
use dfcore::UnitSystem;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Application state stored in the `PROJ` section (JSON). Every field has a
/// default so that files written by older versions keep opening. Borrowed
/// from the application when it is written.
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct ProjectState<'a> {
    unit_system: Option<Cow<'a, UnitSystem>>,
    #[serde(serialize_with = "sorted")]
    display_units: Cow<'a, HashMap<String, String>>,
    /// Display preset and per-quantity units (absent in files before 0.2.2).
    unit_prefs: Cow<'a, crate::units_ui::UnitPrefs>,
    live_solve: Option<bool>,
    /// Solve > Time limit (absent in files before 1.7).
    solve_time_limit: Option<f64>,
    /// First parametric table, as written before multiple tables (kept so
    /// older versions still open the file).
    table: Cow<'a, ParamTable>,
    /// All parametric tables (absent in files before 0.3.0).
    tables: Cow<'a, [ParamTable]>,
    table_sel: usize,
    goal: Cow<'a, GoalForm>,
    opt: Cow<'a, OptForm>,
    plots: Cow<'a, PlotsState>,
    cycle: Cow<'a, crate::cycle::CycleDiagram>,
    init: Cow<'a, BTreeMap<String, crate::analysis::InitEntry>>,
    /// Goal seek and optimisation results (absent in files before 1.7.2).
    studies: Cow<'a, StudyResults>,
}

/// A map in the order of its keys: the same project gives the same file.
fn sorted<S: serde::Serializer>(m: &HashMap<String, String>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(m.iter().collect::<BTreeMap<_, _>>())
}

const PARAM_TABLE: &str = "Parametric";

/// Name of the results table of parametric table `k` in the file
/// ("Parametric", "Parametric 2", ...).
fn param_table_name(k: usize) -> String {
    if k == 0 {
        PARAM_TABLE.into()
    } else {
        format!("{PARAM_TABLE} {}", k + 1)
    }
}

fn project_state<'a>(s: &'a Settings, studies: &'a StudyResults) -> ProjectState<'a> {
    ProjectState {
        unit_system: Some(Cow::Borrowed(&s.unit_system)),
        display_units: Cow::Borrowed(&s.display_units),
        unit_prefs: Cow::Borrowed(&s.unit_prefs),
        live_solve: Some(s.live_solve),
        solve_time_limit: Some(s.solve_time_limit),
        table: s.tables.first().map(Cow::Borrowed).unwrap_or_default(),
        tables: Cow::Borrowed(&s.tables),
        table_sel: s.table_sel,
        goal: Cow::Borrowed(&s.goal),
        opt: Cow::Borrowed(&s.opt),
        plots: Cow::Borrowed(&s.plots),
        cycle: Cow::Borrowed(&s.cycle),
        init: Cow::Borrowed(&s.init),
        studies: Cow::Borrowed(studies),
    }
}

/// Build a project file from the current state.
pub fn to_df(s: &Settings, studies: &StudyResults, analysis: Option<&Analysis>, files: &[Artifact], meta: &Meta) -> DfFile {
    let st = project_state(s, studies);
    let mut f = DfFile::new(s.text.clone());
    f.meta = meta.clone();
    f.project = serde_json::to_string_pretty(&st).ok();
    if let Some(a) = analysis {
        if let Some(sol) = &a.solution {
            f.results = Some(Results::from_solution(&a.model, sol));
        }
    }
    // parametric results as numeric tables (inputs, outputs, converged flag)
    let du = analysis.map(|a| s.units_for(&a.model)).unwrap_or_default();
    let unit = |n: &str| analysis.and_then(|a| a.model.var(n).map(|v| crate::studies_ui::conv(&a.model, &du, v).1.symbol)).unwrap_or_default();
    for (k, t) in s.tables.iter().enumerate() {
        if t.rows() == 0 || t.results.iter().all(|r| r.is_none()) {
            continue;
        }
        let mut columns: Vec<(String, String)> = t.inputs.iter().map(|n| (n.clone(), unit(n))).collect();
        // the unit the values are in, also while the script has an error
        columns.extend(t.outputs.iter().enumerate().map(|(j, n)| (n.clone(), t.shown.get(j).filter(|u| !u.is_empty()).cloned().unwrap_or_else(|| unit(n)))));
        columns.push(("converged".into(), String::new()));
        let mut data = Vec::with_capacity(t.rows() * columns.len());
        for r in 0..t.rows() {
            for k in 0..t.inputs.len() {
                data.push(t.cells[r].get(k).and_then(|c| c.trim().parse().ok()).unwrap_or(f64::NAN));
            }
            for j in 0..t.outputs.len() {
                data.push(t.results.get(r).and_then(|x| x.as_ref()).and_then(|x| x.get(j).copied()).unwrap_or(f64::NAN));
            }
            data.push(if t.converged.get(r).copied().unwrap_or(false) { 1.0 } else { 0.0 });
        }
        f.tables.push(Table { name: param_table_name(k), columns, rows: t.rows(), data });
    }
    f.files = files.to_vec();
    f
}

/// Put the state that belongs to a project file back to that of a new
/// project, so that nothing of the previous project remains when another
/// one is started or opened. Preferences (live solve, time limit, plot
/// style) are kept.
pub fn reset(s: &mut Settings) {
    s.text.clear();
    s.unit_system = UnitSystem::si();
    s.display_units.clear();
    s.unit_prefs = crate::app::default_unit_prefs();
    s.tables = vec![ParamTable::default()];
    s.table_sel = 0;
    s.goal = GoalForm::default();
    s.opt = OptForm::default();
    s.plots = PlotsState { style: std::mem::take(&mut s.plots.style), ..PlotsState::default() };
    s.cycle = crate::cycle::CycleDiagram::default();
    s.init.clear();
}

/// Fingerprint of what a save writes for the project at `path`: the script
/// alone for a script file, otherwise the script, the project state, the
/// parametric and study results and the attached files. The pan and zoom
/// of the cycle diagram are left out (a view, not a change of the model).
pub fn fingerprint(s: &Settings, studies: &StudyResults, files: &[Artifact]) -> u64 {
    use std::hash::{Hash, Hasher};
    use std::io::Write;
    /// Feeds what is written to it to a hasher.
    struct Feed<'a, H>(&'a mut H);
    impl<H: Hasher> Write for Feed<'_, H> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.write(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.text.hash(&mut h);
    if s.path.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e == "dfs" || e == "txt")) {
        return h.finish();
    }
    let mut st = project_state(s, studies);
    // view state, saved but not an edit: the pan and zoom of the cycle
    // diagram and the plot shown
    if st.cycle.offset != [0.0; 2] || st.cycle.zoom != 1.0 {
        let c = st.cycle.to_mut();
        c.offset = [0.0; 2];
        c.zoom = 1.0;
    }
    if st.plots.sel != 0 {
        st.plots.to_mut().sel = 0;
    }
    // the tables are hashed below, field by field
    st.table = Cow::default();
    st.tables = Cow::Borrowed(&[]);
    let mut w = std::io::BufWriter::new(Feed(&mut h));
    let _ = serde_json::to_writer(&mut w, &st);
    let _ = w.flush();
    drop(w);
    s.tables.len().hash(&mut h);
    for t in &s.tables {
        // `solved` (what the results were solved for) follows the results, it
        // is not an edit of its own; `raw` and `shown` are the results again
        let ParamTable { name, inputs, outputs, cells, results, converged, fill_from, fill_to, grid_n, solved: _, raw: _, shown: _ } = t;
        (name, inputs, outputs, cells, fill_from, fill_to, grid_n, results.len()).hash(&mut h);
        for r in results {
            r.as_ref().map(|v| v.len()).hash(&mut h);
            for x in r.iter().flatten() {
                h.write_u64(x.to_bits());
            }
        }
        converged.hash(&mut h);
    }
    for f in files {
        f.name.hash(&mut h);
        h.write_u64(content_hash(&f.data));
    }
    h.finish()
}

/// Hash of the bytes of an attached file, eight at a time: the files can
/// hold megabytes and the project is compared four times a second.
fn content_hash(b: &[u8]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mix = |h: u64, w: u64| {
        let m = (h ^ w) as u128 * K as u128;
        (m as u64 ^ (m >> 64) as u64).wrapping_add(K)
    };
    let (words, rest) = b.split_at(b.len() & !7);
    let mut h = words.chunks_exact(8).fold(b.len() as u64, |h, w| mix(h, u64::from_le_bytes(w.try_into().unwrap_or_default())));
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    h = mix(h, u64::from_le_bytes(last));
    h
}

/// Files a script can name (`$Include`, lookup tables): the files attached
/// to the project first, then the files next to it on disk (in `dir`).
pub fn script_files(files: &[Artifact], dir: Option<&Path>) -> dfcore::compile::Files {
    let attached: Vec<(String, Vec<u8>)> = files.iter().map(|f| (f.name.clone(), f.data.clone())).collect();
    let dir = dir.map(Path::to_path_buf);
    dfcore::compile::Files::new(move |name| {
        let base = |n: &str| n.rsplit(['/', '\\']).next().unwrap_or(n).to_ascii_lowercase();
        if let Some((_, d)) = attached.iter().find(|(n, _)| base(n) == base(name)) {
            return Some(dfcore::compile::read_text(d));
        }
        std::fs::read(dir.as_ref()?.join(name)).ok().map(|b| dfcore::compile::read_text(&b))
    })
}

/// The project state of a file. A part that cannot be read (damaged, or
/// written by a newer version in another form) starts empty, and is named
/// in the list returned; the others are kept.
fn read_state(json: &str) -> (ProjectState<'static>, Vec<String>) {
    use serde_json::{Map, Value};
    if let Ok(st) = serde_json::from_str(json) {
        return (st, Vec::new());
    }
    let Ok(Value::Object(all)) = serde_json::from_str(json) else {
        return (ProjectState::default(), vec!["settings".into()]);
    };
    let (mut good, mut lost) = (Map::new(), Vec::new());
    for (k, v) in all {
        let mut one = Map::from_iter([(k.clone(), v)]);
        if serde_json::from_value::<ProjectState>(Value::Object(one.clone())).is_ok() {
            good.append(&mut one);
        } else {
            lost.push(k);
        }
    }
    (serde_json::from_value(Value::Object(good)).unwrap_or_default(), lost)
}

/// Apply a project file to the application state, after [`reset`]. Returns
/// the attached files, the saved study results and the names of the parts
/// of the project that could not be read.
pub fn apply_df(f: DfFile, s: &mut Settings) -> (Vec<Artifact>, StudyResults, Vec<String>) {
    reset(s);
    s.text = f.script;
    let (st, lost) = f.project.as_deref().map(read_state).unwrap_or_default();
    if let Some(u) = st.unit_system {
        s.unit_system = u.into_owned();
    }
    s.display_units = st.display_units.into_owned();
    s.unit_prefs = st.unit_prefs.into_owned();
    if let Some(l) = st.live_solve {
        s.live_solve = l;
    }
    if let Some(t) = st.solve_time_limit {
        s.solve_time_limit = t;
    }
    s.tables = if st.tables.is_empty() { vec![st.table.into_owned()] } else { st.tables.into_owned() };
    s.table_sel = st.table_sel.min(s.tables.len() - 1);
    s.goal = st.goal.into_owned();
    s.opt = st.opt.into_owned();
    s.plots = st.plots.into_owned();
    s.cycle = st.cycle.into_owned();
    s.cycle.migrate();
    s.init = st.init.into_owned();
    let studies = st.studies.into_owned();
    // restore parametric results so plots show without re-running the tables
    for (k, t) in s.tables.iter_mut().enumerate() {
        let name = param_table_name(k);
        let Some(tab) = f.tables.iter().find(|x| x.name == name) else {
            continue;
        };
        let ncol = tab.columns.len();
        let col = |name: &str| tab.columns.iter().position(|c| c.0 == name);
        let out_idx: Vec<Option<usize>> = t.outputs.iter().map(|o| col(o)).collect();
        let conv_idx = col("converged");
        if tab.rows == t.rows() {
            let results = (0..tab.rows).map(|r| Some(out_idx.iter().map(|j| j.map(|j| tab.data[r * ncol + j]).unwrap_or(f64::NAN)).collect())).collect();
            let converged = (0..tab.rows).map(|r| conv_idx.map(|j| tab.data[r * ncol + j] != 0.0).unwrap_or(true)).collect();
            t.set_results(results, converged, out_idx.iter().map(|j| j.map(|j| tab.columns[j].1.clone()).unwrap_or_default()).collect());
        }
    }
    (f.files, studies, lost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{run, Request};

    /// Files written before per-quantity units (no `unit_prefs`) keep their
    /// per-variable units and get no preset.
    #[test]
    fn old_project_state_loads() {
        let old = r#"{"display_units":{"m_dot":"kg/h","T[1]":"K"},"live_solve":true}"#;
        let mut f = DfFile::new("x = 1".to_string());
        f.project = Some(old.into());
        let mut s = Settings::default();
        apply_df(f, &mut s);
        assert_eq!(s.display_units.get("m_dot").map(String::as_str), Some("kg/h"));
        assert!(s.unit_prefs.is_empty());
    }

    /// A new model is in SI model units with Engineering display units; a
    /// project saved with another model unit system keeps it.
    #[test]
    fn default_units_and_saved_units() {
        let s = Settings::default();
        assert_eq!(s.unit_system, UnitSystem::si());
        assert_eq!(s.unit_prefs.display_system, Some(crate::units_ui::DisplayPreset::Engineering));
        let mut old = Settings { unit_system: UnitSystem::engineering(), unit_prefs: Default::default(), ..Settings::default() };
        old.text = "x = 1".into();
        let f = to_df(&old, &Default::default(), None, &[], &Meta::default());
        let mut s = Settings::default();
        apply_df(f, &mut s);
        assert_eq!(s.unit_system, UnitSystem::engineering());
        assert!(s.unit_prefs.is_empty());
    }

    /// Files written before multiple parametric tables (a single `table`)
    /// open with that table as the only one, results included.
    #[test]
    fn single_table_project_loads() {
        let old = r#"{"table":{"inputs":["x"],"outputs":["y"],"cells":[["1"],["2"]],"fill_from":[""],"fill_to":[""]}}"#;
        let mut f = DfFile::new("y = 2*x\nx = 1".to_string());
        f.project = Some(old.into());
        f.tables.push(Table {
            name: PARAM_TABLE.into(),
            columns: vec![("x".into(), String::new()), ("y".into(), String::new()), ("converged".into(), String::new())],
            rows: 2,
            data: vec![1.0, 2.0, 1.0, 2.0, 4.0, 1.0],
        });
        let mut s = Settings::default();
        apply_df(f, &mut s);
        assert_eq!(s.tables.len(), 1);
        assert_eq!(s.tables[0].inputs, vec!["x".to_string()]);
        assert_eq!(s.tables[0].results, vec![Some(vec![2.0]), Some(vec![4.0])]);
    }

    /// Stored settings with the single `table` of older versions migrate to
    /// one table in `tables`.
    #[test]
    fn single_table_settings_migrate() {
        let mut t = ParamTable::default();
        t.inputs = vec!["x".into()];
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        let o = v.as_object_mut().unwrap();
        o.remove("tables");
        o.remove("table_sel");
        o.insert("table".into(), serde_json::to_value(&t).unwrap());
        let mut s: Settings = serde_json::from_value(v).unwrap();
        s.upgrade();
        assert_eq!(s.tables.len(), 1);
        assert_eq!(s.tables[0].inputs, t.inputs);
        assert!(serde_json::to_value(&s).unwrap().get("table").is_none());
    }

    #[test]
    fn project_round_trip() {
        let mut s = Settings::default();
        s.display_units.insert("t[3]".into(), "K".into());
        s.unit_prefs.set_preset(crate::units_ui::DisplayPreset::Engineering);
        s.unit_prefs.quantities.insert("mass_flow".into(), "t/h".into());
        let t = &mut s.tables[0];
        t.inputs = vec!["P[2]".into()];
        t.outputs = vec!["eta_th".into()];
        t.cells = vec![vec!["20".into()], vec!["40".into()]];
        t.results = vec![Some(vec![0.30]), Some(vec![0.33])];
        t.converged = vec![true, false];
        let mut t2 = s.tables[0].clone();
        t2.name = "second".into();
        t2.results = vec![Some(vec![0.25]), Some(vec![0.27])];
        s.tables.push(t2);
        s.table_sel = 1;
        let a = run(Request {
            gen: 1,
            text: s.text.clone(),
            opts: Default::default(),
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        });
        let files = vec![Artifact { name: "notes.txt".into(), data: b"hello".to_vec() }];
        let mut f = to_df(&s, &Default::default(), Some(&a), &files, &Meta::default());
        let dir = std::env::temp_dir().join("dfstudio-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rankine.df");
        f.save(&path).unwrap();
        let g = DfFile::load(&path).unwrap();
        let r = g.results.as_ref().unwrap();
        assert!((r.get("eta_th").unwrap() - 0.3706).abs() < 1e-3);
        assert_eq!(r.units[r.names.iter().position(|n| n == "h[3]").unwrap()], "kJ/kg");
        let mut s2 = Settings { text: String::new(), ..Settings::default() };
        let (files2, _, lost) = apply_df(g, &mut s2);
        assert_eq!(s2.text, s.text);
        assert_eq!(s2.display_units.get("t[3]").map(String::as_str), Some("K"));
        assert_eq!(s2.unit_prefs, s.unit_prefs);
        assert_eq!(s2.tables.len(), 2);
        assert_eq!(s2.table_sel, 1);
        assert_eq!(s2.tables[0].results, s.tables[0].results);
        assert_eq!(s2.tables[0].converged, vec![true, false]);
        assert_eq!(s2.tables[1].name, "second");
        assert_eq!(s2.tables[1].results, s.tables[1].results);
        assert_eq!(files2, files);
        assert!(lost.is_empty());
        if let Ok(out) = std::env::var("DF_FILE_OUT") {
            std::fs::copy(&path, out).unwrap();
        }
    }

    /// Study results are saved with the project and come back with it; a
    /// file without them opens with none, whatever was on screen before.
    #[test]
    fn study_results_bound_to_file() {
        let s = Settings::default();
        let r = StudyResults {
            opt_msg: "Best point after 12 evaluations".into(),
            opt: Some(crate::studies_ui::OptOutcome { best: vec![2.0], objective: 0.4, history: vec![0.3, 0.4], evaluations: 12, message: "ok".into() }),
            opt_vars: vec!["x".into()],
            goal: Some(vec![("y".into(), 1.5)]),
            ..Default::default()
        };
        let f = to_df(&s, &r, None, &[], &Meta::default());
        let g = DfFile::from_bytes(&f.to_bytes().unwrap()).unwrap();
        let mut s2 = Settings::default();
        let (_, r2, _) = apply_df(g, &mut s2);
        assert_eq!(r2, r);
        // an older file (no studies) opens with none
        let mut old = DfFile::new("x = 1".to_string());
        old.project = Some(r#"{"live_solve":true}"#.into());
        let (_, r3, _) = apply_df(old, &mut s2);
        assert_eq!(r3, StudyResults::default());
    }

    /// An optimisation whose first points were not feasible has no best
    /// value for them (infinite, `null` in the file): the project opens
    /// with everything it holds, files of earlier versions included.
    #[test]
    fn infeasible_start_of_an_optimisation_opens() {
        let mut s = Settings { text: "x = 1".into(), ..Settings::default() };
        s.tables[0].inputs = vec!["x".into()];
        s.cycle.title = "Rankine".into();
        let r = StudyResults {
            opt: Some(crate::studies_ui::OptOutcome { best: vec![2.0], objective: 0.4, history: vec![f64::INFINITY, 0.4], evaluations: 2, message: "ok".into() }),
            ..Default::default()
        };
        let f = to_df(&s, &r, None, &[], &Meta::default());
        assert!(f.project.as_ref().unwrap().contains("null"));
        let mut s2 = Settings::default();
        let (_, r2, lost) = apply_df(f, &mut s2);
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(s2.tables[0].inputs, s.tables[0].inputs);
        assert_eq!(s2.cycle.title, "Rankine");
        let h = r2.opt.unwrap().history;
        assert!(!h[0].is_finite() && h[1] == 0.4);
    }

    /// A part of the project that cannot be read is reported, and the
    /// others open.
    #[test]
    fn unreadable_part_does_not_lose_the_others() {
        let mut s = Settings { text: "x = 1".into(), ..Settings::default() };
        s.tables[0].inputs = vec!["x".into()];
        s.cycle.title = "Rankine".into();
        let mut f = to_df(&s, &Default::default(), None, &[], &Meta::default());
        let mut v: serde_json::Value = serde_json::from_str(f.project.as_ref().unwrap()).unwrap();
        v["plots"] = serde_json::json!({"plots": [{"kind": "FromTheFuture"}]});
        f.project = Some(v.to_string());
        let mut s2 = Settings::default();
        let (_, _, lost) = apply_df(f.clone(), &mut s2);
        assert_eq!(lost, ["plots"]);
        assert_eq!(s2.tables[0].inputs, s.tables[0].inputs);
        assert_eq!(s2.cycle.title, "Rankine");
        f.project = Some("{".into());
        assert_eq!(apply_df(f, &mut s2).2.len(), 1);
    }

    /// The same project gives the same file, whatever order its display
    /// units were set in.
    #[test]
    fn project_state_is_reproducible() {
        let state = |k: &mut dyn Iterator<Item = i32>| {
            let mut s = Settings::default();
            for k in k {
                s.display_units.insert(format!("v{k}"), "K".into());
            }
            to_df(&s, &Default::default(), None, &[], &Meta::default()).project.unwrap()
        };
        assert_eq!(state(&mut (0..50)), state(&mut (0..50).rev()));
    }

    /// Scripts read the attached files first, then those next to the project.
    #[test]
    fn script_files_attached_first() {
        let dir = std::env::temp_dir().join(format!("dfstudio-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["a.dfs", "b.dfs"] {
            std::fs::write(dir.join(n), "on disk").unwrap();
        }
        let f = script_files(&[Artifact { name: "data/A.dfs".into(), data: b"attached".to_vec() }], Some(&dir));
        assert_eq!(f.read("a.dfs").as_deref(), Some("attached"));
        assert_eq!(f.read("b.dfs").as_deref(), Some("on disk"));
        assert_eq!(f.read("c.dfs"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn attached_files_are_told_apart() {
        let a: Vec<u8> = (0..100u8).collect();
        for i in 0..a.len() {
            let mut b = a.clone();
            b[i] ^= 1;
            assert_ne!(content_hash(&a), content_hash(&b));
            assert_ne!(content_hash(&a), content_hash(&a[..i]));
        }
        assert_ne!(content_hash(&[0; 8]), content_hash(&[0; 16]));
        assert_ne!(content_hash(&[]), content_hash(&[0]));
    }

    /// Opening a file leaves nothing of the previous project: a file
    /// without a cycle diagram, plots or tables opens with none.
    #[test]
    fn open_resets_previous_project() {
        let mut s = Settings::default();
        s.cycle.title = "previous".into();
        s.cycle.next_id = 7;
        s.plots.sel = 2;
        s.tables[0].inputs = vec!["x".into()];
        s.opt.objective = "eta".into();
        s.init.insert("x".into(), Default::default());
        let f = DfFile::new("y = 2".to_string());
        apply_df(f, &mut s);
        assert_eq!(s.text, "y = 2");
        assert!(s.cycle.title.is_empty() && s.cycle.comps.is_empty());
        assert!(s.plots.plots.is_empty() && s.plots.sel == 0);
        assert!(s.tables.len() == 1 && s.tables[0].inputs.is_empty());
        assert!(s.opt.objective.is_empty());
        assert!(s.init.is_empty());
    }

    /// The fingerprint follows every saved change, and not the pan and zoom
    /// of the diagram or the plot shown.
    #[test]
    fn fingerprint_follows_saved_state() {
        let mut s = Settings::default();
        s.path = Some("a.df".into());
        let r = StudyResults::default();
        let h0 = fingerprint(&s, &r, &[]);
        s.cycle.zoom = 2.5;
        s.cycle.offset = [10.0, -4.0];
        assert_eq!(fingerprint(&s, &r, &[]), h0);
        // choosing another plot to show is not an edit
        s.plots.sel = 3;
        assert_eq!(fingerprint(&s, &r, &[]), h0);
        s.plots.sel = 0;
        s.cycle.title = "Rankine".into();
        let h1 = fingerprint(&s, &r, &[]);
        assert_ne!(h1, h0);
        s.cycle.title.clear();
        assert_eq!(fingerprint(&s, &r, &[]), h0, "undoing a change is no change");
        let r2 = StudyResults { opt_msg: "done".into(), ..Default::default() };
        assert_ne!(fingerprint(&s, &r2, &[]), h0);
        s.tables[0].results = vec![Some(vec![1.0])];
        assert_ne!(fingerprint(&s, &r, &[]), h0);
        s.tables[0].results.clear();
        assert_ne!(fingerprint(&s, &r, &[Artifact { name: "a.txt".into(), data: vec![1] }]), h0);
        // a script file saves the script alone
        s.path = Some("a.dfs".into());
        let h2 = fingerprint(&s, &r, &[]);
        s.cycle.title = "Rankine".into();
        assert_eq!(fingerprint(&s, &r, &[]), h2);
        s.text.push_str("\nz = 3");
        assert_ne!(fingerprint(&s, &r, &[]), h2);
    }
}
