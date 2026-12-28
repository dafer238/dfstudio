//! Parametric tables, goal seek and optimisation tabs.

use crate::analysis::Analysis;
use crate::app::natord;
use crate::editor::fmt_num;
use crate::numfmt::ColumnWidth;
use crate::varname;
use dfcore::studies::{goal_seek_multi, optimize, parametric, parametric_with, GoalMultiResult, OptMethod, OptResult, OptSpec, Row};
use dfcore::units::{parse_unit, Unit};
use dfcore::{Model, SolveOptions};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

/// Unit conversions between display and model units for one variable.
pub fn conv(model: &Model, display_units: &HashMap<String, String>, v: u32) -> (Unit, Unit) {
    let name = &model.vars[v as usize].name;
    if let Some(u) = display_units.get(name) {
        if let Ok(du) = parse_unit(u) {
            return (model.unit_system.unit_for(du.dim), du);
        }
    }
    model.display_unit(v).unwrap_or_else(|| (Unit::none(), Unit::none()))
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct ParamTable {
    /// Name shown on the table's tab (empty: "Table k").
    #[serde(default)]
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// input cells as typed (display units)
    pub cells: Vec<Vec<String>>,
    #[serde(skip)]
    pub results: Vec<Option<Vec<f64>>>,
    #[serde(skip)]
    pub converged: Vec<bool>,
    pub fill_from: Vec<String>,
    pub fill_to: Vec<String>,
    /// Points per input for a full-factorial grid.
    #[serde(default)]
    pub grid_n: usize,
}

impl ParamTable {
    pub fn rows(&self) -> usize {
        self.cells.len()
    }

    /// Name of the table at position `k` (0-based).
    pub fn title(&self, k: usize) -> String {
        if self.name.trim().is_empty() {
            format!("Table {}", k + 1)
        } else {
            self.name.clone()
        }
    }

    /// Add an input column. The results no longer match the table, so
    /// they are dropped.
    pub fn add_input(&mut self, name: String) {
        if self.inputs.contains(&name) {
            return;
        }
        self.inputs.push(name);
        for r in &mut self.cells {
            r.push(String::new());
        }
        self.fill_from.push(String::new());
        self.fill_to.push(String::new());
        self.clear_results();
    }

    /// Add an output column. Results computed (or loaded from a project)
    /// before have one value per old output, so they are dropped: drawing
    /// them under the new column read past the end of each row.
    pub fn add_output(&mut self, name: String) {
        if self.outputs.contains(&name) {
            return;
        }
        self.outputs.push(name);
        self.clear_results();
    }

    pub fn clear_results(&mut self) {
        self.results.clear();
        self.converged.clear();
    }

    /// No inputs, outputs or rows.
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.outputs.is_empty() && self.cells.is_empty()
    }

    /// Solve the table now, on this thread (example projects). Fills
    /// `results` and `converged`.
    pub fn solve_now(&mut self, a: &Analysis, du: &HashMap<String, String>) -> Result<(), String> {
        let m = &a.model;
        let inputs: Vec<u32> = self.inputs.iter().map(|n| m.var(n).ok_or_else(|| format!("unknown variable {n}"))).collect::<Result<_, _>>()?;
        let rows: Vec<Vec<f64>> = self
            .cells
            .iter()
            .map(|r| {
                r.iter()
                    .enumerate()
                    .map(|(k, c)| {
                        let v: f64 = c.trim().parse().map_err(|_| format!("'{c}' is not a number"))?;
                        let (mu, d) = conv(m, du, inputs[k]);
                        Ok(d.convert(v, &mu))
                    })
                    .collect::<Result<Vec<f64>, String>>()
            })
            .collect::<Result<_, _>>()?;
        let warm = a.solution.as_ref().map(|s| s.x.clone());
        let sols = parametric(m, &inputs, &rows, &SolveOptions::default(), warm.as_deref())?;
        let outputs: Vec<Option<u32>> = self.outputs.iter().map(|n| m.var(n)).collect();
        self.results = sols
            .iter()
            .map(|s| {
                Some(
                    outputs
                        .iter()
                        .map(|o| match o {
                            Some(v) if s.known[*v as usize] => {
                                let (mu, d) = conv(m, du, *v);
                                mu.convert(s.x[*v as usize], &d)
                            }
                            _ => f64::NAN,
                        })
                        .collect(),
                )
            })
            .collect();
        self.converged = sols.iter().map(|s| s.converged).collect();
        Ok(())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct OptForm {
    pub objective: String,
    pub maximize: bool,
    pub method: OptMethod,
    pub vars: Vec<(String, String, String)>,
    pub max_evals: usize,
}

impl Default for OptForm {
    fn default() -> Self {
        OptForm { objective: String::new(), maximize: true, method: OptMethod::NelderMead, vars: Vec::new(), max_evals: 300 }
    }
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GoalForm {
    // single-row form of earlier versions (migrated into `rows`)
    pub vary: String,
    pub target: String,
    pub value: String,
    #[serde(default)]
    pub rows: Vec<GoalRow>,
}

/// One goal-seek condition: `target = value` or, when `matching`,
/// `target = other` (parameter matching), by changing `vary`.
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GoalRow {
    pub target: String,
    pub matching: bool,
    pub value: String,
    pub other: String,
    pub vary: String,
}

enum JobResult {
    Param(Result<(Vec<Vec<f64>>, Vec<bool>), String>, f64),
    /// result and the names of the varied variables
    Goal(Result<GoalMultiResult, String>, Vec<String>, f64),
    Opt(Result<OptResult, String>, f64),
}

/// Result of an optimisation, as shown in the Optimization tab and saved in
/// the project file (the full solution at the optimum is not kept).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OptOutcome {
    pub best: Vec<f64>,
    pub objective: f64,
    /// Best objective after each evaluation.
    pub history: Vec<f64>,
    pub evaluations: usize,
    pub message: String,
}

impl From<OptResult> for OptOutcome {
    fn from(r: OptResult) -> Self {
        OptOutcome { best: r.best, objective: r.objective, history: r.history, evaluations: r.evaluations, message: r.message }
    }
}

/// Results of the goal seek and optimisation studies of a project, with
/// their result lines: saved in the project file so that they belong to the
/// file they were computed for (absent in files before 1.7.2).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct StudyResults {
    pub param_msg: String,
    pub goal_msg: String,
    /// Varied variables and their values (model units).
    pub goal: Option<Vec<(String, f64)>>,
    pub opt_msg: String,
    pub opt: Option<OptOutcome>,
    /// Decision variables of `opt`, in the order of its `best` values.
    pub opt_vars: Vec<String>,
}

#[derive(Default)]
pub struct StudiesUi {
    rx: Option<Receiver<JobResult>>,
    pub running: Option<&'static str>,
    /// Result line of each study, shown below its own Run button.
    pub param_msg: String,
    pub goal_msg: String,
    pub opt_msg: String,
    /// Parametric table being solved (index).
    param_table: usize,
    /// Which study asked for `apply_request` ("goal" or "opt").
    pub apply_from: &'static str,
    /// varied variables and their values (model units)
    pub goal_result: Option<Vec<(String, f64)>>,
    /// values the user asked to write into the script: (variable, model value)
    pub apply_request: Option<Vec<(String, f64)>>,
    pub opt_result: Option<OptOutcome>,
    pub opt_units: Vec<String>,
    new_rows: usize,
    /// Time limit of the robust start-up for each solve of a study
    /// (*Solve > Time limit*), set by the app.
    pub time_limit: f64,
    /// Live state and stop flag of the parametric table being solved, and
    /// the output variables with their unit conversions, to fill the table
    /// row by row.
    param_progress: Option<dfcore::studies::ParamHandle>,
    param_cancel: Option<Arc<AtomicBool>>,
    param_out: Option<ParamOut>,
    /// The table's previous results are to be cleared when the new run
    /// reports its first state.
    param_reset: bool,
    /// Widths of the output columns of the table drawn last, and the
    /// [`results_key`] of the results they are for.
    out_widths: Option<(u64, Vec<ColumnWidth>)>,
}

/// Changes when a value of the results, the number of columns or the number
/// format changes (a hash of the values' bits).
fn results_key(results: &[Option<Vec<f64>>], cols: usize) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: u64| h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(29);
    add(crate::numfmt::decimals() as u64);
    add(cols as u64);
    for r in results {
        match r {
            Some(r) => {
                add(r.len() as u64 + 1);
                r.iter().for_each(|x| add(x.to_bits()));
            }
            None => add(0),
        }
    }
    h
}

fn column_widths(results: &[Option<Vec<f64>>], cols: usize) -> Vec<ColumnWidth> {
    let mut w = vec![ColumnWidth::default(); cols];
    for r in results.iter().flatten() {
        for (w, x) in w.iter_mut().zip(r) {
            w.add(&crate::numfmt::fmt(*x));
        }
    }
    w
}

fn rayon_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

type ParamOut = (Vec<Option<u32>>, Vec<Option<(Unit, Unit)>>);

/// Output values of a solved row, in display units (NaN where not known).
fn row_values(s: &Row, outputs: &[Option<u32>], conv: &[Option<(Unit, Unit)>]) -> Vec<f64> {
    outputs
        .iter()
        .zip(conv)
        .map(|(o, c)| match (o, c) {
            (Some(v), Some((mu, du))) if s.known[*v as usize] => mu.convert(s.x[*v as usize], du),
            _ => f64::NAN,
        })
        .collect()
}

fn var_combo(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, model: &Model, value: &mut String, filter: impl Fn(usize) -> bool) {
    let mut names: Vec<(usize, &str)> = model.vars.iter().enumerate().filter(|(i, _)| filter(*i)).map(|(i, v)| (i, v.display.as_str())).collect();
    names.sort_by(|a, b| natord(&a.1.to_lowercase(), &b.1.to_lowercase()));
    egui::ComboBox::from_id_salt(id).selected_text(if value.is_empty() { "select…" } else { value.as_str() }).height(320.0).show_ui(ui, |ui| {
        let fid = ui.scope_id().with("var_filter");
        let mut f: String = ui.data_mut(|d| d.get_temp(fid).unwrap_or_default());
        let r = ui.add(egui::TextEdit::singleline(&mut f).hint_text("type to filter").desired_width(160.0));
        if !r.has_focus() && f.is_empty() {
            r.request_focus();
        }
        let fl = f.to_lowercase();
        let mut first: Option<&str> = None;
        for (_, n) in names.iter().filter(|(_, n)| fl.is_empty() || n.to_lowercase().contains(&fl)).take(500) {
            first.get_or_insert(n);
            ui.selectable_value(value, n.to_string(), *n);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(n) = first {
                *value = n.to_string();
                ui.close();
            }
        }
        ui.data_mut(|d| d.insert_temp(fid, f));
    });
}

impl StudiesUi {
    /// The results to save with the project.
    pub fn results(&self) -> StudyResults {
        StudyResults {
            param_msg: self.param_msg.clone(),
            goal_msg: self.goal_msg.clone(),
            goal: self.goal_result.clone(),
            opt_msg: self.opt_msg.clone(),
            opt: self.opt_result.clone(),
            opt_vars: self.opt_units.clone(),
        }
    }

    /// Forget everything of the previous project (a study still running
    /// is abandoned: its result is dropped) and show `r`, the results saved
    /// with the project being opened.
    pub fn restore(&mut self, r: StudyResults) {
        *self =
            StudiesUi { param_msg: r.param_msg, goal_msg: r.goal_msg, goal_result: r.goal, opt_msg: r.opt_msg, opt_result: r.opt, opt_units: r.opt_vars, ..StudiesUi::default() };
    }

    /// Shows the result of writing values into the script below the study
    /// that asked for it.
    pub fn set_apply_msg(&mut self, msg: String) {
        match self.apply_from {
            "goal" => self.goal_msg = msg,
            _ => self.opt_msg = msg,
        }
    }

    pub fn poll(&mut self, tables: &mut [ParamTable]) {
        // rows finished so far go into the table while the others are solved
        if let (Some(p), Some((outputs, conv))) = (&self.param_progress, &self.param_out) {
            if let (Ok(g), Some(table)) = (p.lock(), tables.get_mut(self.param_table)) {
                let n = g.total;
                if n > 0 && (std::mem::take(&mut self.param_reset) || table.results.len() != n || table.converged.len() != n) {
                    table.results = vec![None; n];
                    table.converged = vec![false; n];
                }
                for (i, s) in g.finished.iter().enumerate() {
                    if let (Some(s), None) = (s, &table.results[i]) {
                        table.results[i] = Some(row_values(s, outputs, conv));
                        table.converged[i] = s.converged;
                    }
                }
            }
        }
        let Some(rx) = &self.rx else { return };
        if let Ok(r) = rx.try_recv() {
            self.running = None;
            self.rx = None;
            let stopped = self.param_cancel.take().is_some_and(|c| c.load(Ordering::Relaxed));
            self.param_progress = None;
            self.param_out = None;
            match r {
                JobResult::Param(Ok((vals, conv)), ms) => {
                    let n_ok = conv.iter().filter(|c| **c).count();
                    self.param_msg = format!("{} rows solved ({} converged) in {:.0} ms{}", conv.len(), n_ok, ms, if stopped { ", stopped by the user" } else { "" });
                    if let Some(table) = tables.get_mut(self.param_table) {
                        table.results = vals.into_iter().map(Some).collect();
                        table.converged = conv;
                    }
                }
                JobResult::Param(Err(e), _) => self.param_msg = format!("Parametric table: {e}"),
                JobResult::Goal(Ok(g), names, ms) => {
                    self.goal_msg = format!("Goal seek converged ({}, {:.0} ms)", g.method, ms);
                    self.goal_result = Some(names.into_iter().zip(g.values).collect());
                }
                JobResult::Goal(Err(e), _, _) => self.goal_msg = format!("Goal seek: {e}"),
                JobResult::Opt(Ok(o), ms) => {
                    self.opt_msg = format!("Best point after {} evaluations ({:.0} ms)", o.evaluations, ms);
                    self.opt_result = Some(o.into());
                }
                JobResult::Opt(Err(e), _) => self.opt_msg = format!("Optimisation: {e}"),
            }
        }
    }

    // ------------------------------------------------------------ parametric
    /// The Parametric sub-tab: a bar to choose, add, rename, duplicate and
    /// delete tables, then the selected table. Returns the index of a table
    /// deleted this frame, so that references to later tables can be shifted
    /// (new and duplicated tables are appended and shift nothing).
    pub fn parametric_tab(&mut self, ui: &mut egui::Ui, a: &Arc<Analysis>, tables: &mut Vec<ParamTable>, sel: &mut usize, du: &HashMap<String, String>) -> Option<usize> {
        if tables.is_empty() {
            tables.push(ParamTable::default());
        }
        *sel = (*sel).min(tables.len() - 1);
        let busy = self.running == Some("param");
        let mut remove: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            for k in 0..tables.len() {
                let label = tables[k].title(k);
                let running = busy && self.param_table == k;
                let r = ui.selectable_label(*sel == k, if running { format!("{label} …") } else { label });
                if r.clicked() {
                    *sel = k;
                }
            }
            if ui.button("+ New table").on_hover_text("Another table, with its own inputs, outputs and rows").clicked() {
                tables.push(ParamTable::default());
                *sel = tables.len() - 1;
            }
            ui.separator();
            let k = *sel;
            ui.label("Name");
            let hint = format!("Table {}", k + 1);
            ui.add(egui::TextEdit::singleline(&mut tables[k].name).desired_width(140.0).hint_text(hint));
            if ui.button("Duplicate").clicked() {
                let mut c = tables[k].clone();
                c.name = format!("{} (copy)", tables[k].title(k));
                tables.push(c);
                *sel = tables.len() - 1;
            }
            if tables.len() > 1 && ui.add_enabled(!busy, egui::Button::new("Delete")).clicked() {
                remove = Some(k);
            }
        });
        if let Some(k) = remove {
            tables.remove(k);
            *sel = (*sel).min(tables.len() - 1);
        }
        ui.separator();
        let k = *sel;
        self.parametric_table(ui, a, &mut tables[k], k, du);
        remove
    }

    fn parametric_table(&mut self, ui: &mut egui::Ui, a: &Arc<Analysis>, t: &mut ParamTable, index: usize, du: &HashMap<String, String>) {
        let m = &a.model;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Parametric table").heading());
            ui.label(
                RichText::new("Input columns are fixed per row (their `x = constant` equations are disabled); output columns are computed. Rows are solved in parallel.").weak(),
            );
        });
        ui.horizontal(|ui| {
            let mut add_in = String::new();
            ui.label("Add input");
            var_combo(ui, "add_in", m, &mut add_in, |_| true);
            if !add_in.is_empty() {
                t.add_input(add_in);
            }
            let mut add_out = String::new();
            ui.label("Add output");
            var_combo(ui, "add_out", m, &mut add_out, |_| true);
            if !add_out.is_empty() {
                t.add_output(add_out);
            }
            ui.separator();
            if self.new_rows == 0 {
                self.new_rows = 10;
            }
            ui.add(egui::DragValue::new(&mut self.new_rows).range(1..=10000).prefix("rows "));
            if ui.button("Set rows").clicked() {
                t.cells.resize(self.new_rows, vec![String::new(); t.inputs.len()]);
                t.results.clear();
            }
            if ui.button("Clear").clicked() {
                *t = ParamTable { name: std::mem::take(&mut t.name), ..Default::default() };
            }
        });
        if !t.inputs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Fill input");
                t.fill_from.resize(t.inputs.len(), String::new());
                t.fill_to.resize(t.inputs.len(), String::new());
                for k in 0..t.inputs.len() {
                    ui.label(RichText::new(&t.inputs[k]).monospace());
                    ui.add(egui::TextEdit::singleline(&mut t.fill_from[k]).desired_width(60.0).hint_text("from"));
                    ui.add(egui::TextEdit::singleline(&mut t.fill_to[k]).desired_width(60.0).hint_text("to"));
                    if ui.small_button("linear").clicked() {
                        if let (Ok(a0), Ok(b0)) = (t.fill_from[k].trim().parse::<f64>(), t.fill_to[k].trim().parse::<f64>()) {
                            let n = t.cells.len().max(2);
                            if t.cells.len() < 2 {
                                t.cells.resize(n, vec![String::new(); t.inputs.len()]);
                            }
                            for (i, r) in t.cells.iter_mut().enumerate() {
                                r[k] = fmt_num(a0 + (b0 - a0) * i as f64 / (n - 1) as f64);
                            }
                        }
                    }
                    ui.separator();
                }
                if t.inputs.len() >= 2 {
                    if t.grid_n < 2 {
                        t.grid_n = 10;
                    }
                    ui.add(egui::DragValue::new(&mut t.grid_n).range(2..=100).prefix("n = "));
                    let total = t.grid_n.saturating_pow(t.inputs.len() as u32);
                    let ranges: Vec<Option<(f64, f64)>> =
                        (0..t.inputs.len()).map(|k| t.fill_from[k].trim().parse::<f64>().ok().zip(t.fill_to[k].trim().parse::<f64>().ok())).collect();
                    let ok = total <= 20_000 && ranges.iter().all(|r| r.is_some());
                    if ui
                        .add_enabled(ok, egui::Button::new("full grid"))
                        .on_hover_text(format!("Full-factorial table: every combination of n values per input ({total} rows); needs every from/to range"))
                        .clicked()
                    {
                        let n = t.grid_n;
                        let k = t.inputs.len();
                        t.cells = (0..total)
                            .map(|row| {
                                let mut r = row;
                                let mut cells = vec![String::new(); k];
                                // last input varies fastest
                                for j in (0..k).rev() {
                                    let (a0, b0) = ranges[j].unwrap();
                                    cells[j] = fmt_num(a0 + (b0 - a0) * (r % n) as f64 / (n - 1) as f64);
                                    r /= n;
                                }
                                cells
                            })
                            .collect();
                        t.results.clear();
                        t.converged.clear();
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let can = !t.inputs.is_empty() && t.rows() > 0 && self.running.is_none();
            if ui.add_enabled(can, egui::Button::new(RichText::new("Run table").strong())).clicked() {
                self.run_param(a, t, index, du);
            }
            if self.running == Some("param") {
                ui.spinner();
                if let Some(c) = &self.param_cancel {
                    if ui
                        .small_button("Stop")
                        .on_hover_text("Stop the table: the rows being solved finish their current solve as not converged, the rows not started are left empty")
                        .clicked()
                    {
                        c.store(true, Ordering::Relaxed);
                    }
                }
                if let Some((line, hover)) = self.param_status() {
                    ui.label(RichText::new(line).weak().small()).on_hover_text(hover);
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
            if ui.button("Copy (TSV)").clicked() {
                let mut s = t.inputs.iter().chain(&t.outputs).cloned().collect::<Vec<_>>().join("\t") + "\n";
                for (i, r) in t.cells.iter().enumerate() {
                    let mut row = r.clone();
                    if let Some(Some(v)) = t.results.get(i) {
                        row.extend(v.iter().map(|x| x.to_string()));
                    }
                    s += &(row.join("\t") + "\n");
                }
                ui.ctx().copy_text(s);
            }
            if self.param_table == index {
                ui.label(&self.param_msg);
            }
        });
        ui.separator();
        // header units
        let unit_of = |name: &str| m.var(name).map(|v| conv(m, du, v).1.symbol).unwrap_or_default();
        let mut remove_in: Option<usize> = None;
        let mut remove_out: Option<usize> = None;
        // output columns are aligned on the decimal point: their widths come
        // from every row, the text only from the rows in view
        let key = results_key(&t.results, t.outputs.len());
        if self.out_widths.as_ref().is_none_or(|(k, _)| *k != key) {
            self.out_widths = Some((key, column_widths(&t.results, t.outputs.len())));
        }
        let widths = self.out_widths.as_ref().map(|(_, w)| w.as_slice()).unwrap_or_default();
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let mut tb = TableBuilder::new(ui).striped(true).column(Column::exact(44.0));
            for _ in 0..t.inputs.len() + t.outputs.len() {
                tb = tb.column(Column::initial(110.0).at_least(60.0).resizable(true));
            }
            tb.header(40.0, |mut h| {
                h.col(|ui| {
                    ui.strong("Run");
                });
                for (k, n) in t.inputs.iter().enumerate() {
                    h.col(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                let c = Color32::from_rgb(120, 170, 255);
                                varname::label(ui, n, RichText::new(n).strong().color(c), Some(c));
                                if ui.small_button("x").clicked() {
                                    remove_in = Some(k);
                                }
                            });
                            varname::unit_label(ui, &unit_of(n));
                        });
                    });
                }
                for (k, n) in t.outputs.iter().enumerate() {
                    h.col(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                varname::label(ui, n, RichText::new(n).strong(), Some(ui.visuals().strong_text_color()));
                                if ui.small_button("x").clicked() {
                                    remove_out = Some(k);
                                }
                            });
                            varname::unit_label(ui, &unit_of(n));
                        });
                    });
                }
            })
            .body(|body| {
                let nin = t.inputs.len();
                body.rows(22.0, t.cells.len(), |mut row| {
                    let i = row.index();
                    let ok = t.converged.get(i).copied();
                    row.col(|ui| {
                        let c = match ok {
                            Some(true) => Color32::from_rgb(90, 180, 90),
                            Some(false) => Color32::from_rgb(220, 80, 80),
                            None => ui.visuals().weak_text_color(),
                        };
                        ui.label(RichText::new((i + 1).to_string()).color(c));
                    });
                    for k in 0..nin {
                        row.col(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut t.cells[i][k]).desired_width(f32::INFINITY));
                        });
                    }
                    for k in 0..t.outputs.len() {
                        row.col(|ui| {
                            // a run finishing after a column was added has fewer values
                            if let Some(x) = t.results.get(i).and_then(|v| v.as_ref()).and_then(|v| v.get(k)) {
                                ui.label(RichText::new(widths[k].pad(&crate::numfmt::fmt(*x))).monospace());
                            }
                        });
                    }
                });
            });
        });
        if let Some(k) = remove_in {
            t.inputs.remove(k);
            for r in &mut t.cells {
                if k < r.len() {
                    r.remove(k);
                }
            }
            t.clear_results();
        }
        if let Some(k) = remove_out {
            t.outputs.remove(k);
            t.clear_results();
        }
    }

    /// One line on the table being solved (rows done, rows running and the
    /// state of the slowest), and a longer hover text.
    fn param_status(&self) -> Option<(String, String)> {
        let g = self.param_progress.as_ref()?.lock().ok()?;
        let mut line = format!("Row {}/{} done", g.done, g.total);
        if g.failed > 0 {
            line += &format!(" ({} not converged)", g.failed);
        }
        let mut running: Vec<&(usize, Instant, dfcore::solver::Progress)> = g.running.iter().collect();
        running.sort_by_key(|(i, ..)| *i);
        if !running.is_empty() {
            let rows: Vec<String> = running.iter().map(|(i, ..)| (i + 1).to_string()).collect();
            line += &format!(" · solving row{} {}", if rows.len() > 1 { "s" } else { "" }, rows.join(", "));
        }
        // the row solved longest: what it is doing
        let slow = running.iter().min_by_key(|(_, t, _)| *t);
        if let Some((i, t, p)) = slow {
            if let Ok(p) = p.lock() {
                if p.block > 0 && t.elapsed().as_secs_f64() > 1.0 {
                    line += &format!(" · row {}: block {}/{} {}", i + 1, p.block, p.blocks, p.stage);
                    if let Some(l) = p.lambda {
                        line += &format!(", λ = {l:.3}");
                    } else if p.residual.is_finite() {
                        line += &format!(", residual {:.1e} {}", p.residual, if p.falling() { "falling" } else { "not falling" });
                    }
                }
            }
        }
        if let Some(t0) = g.started {
            line += &format!(" · {:.1} s", t0.elapsed().as_secs_f64());
        }
        let hover = format!(
            "Rows are solved in parallel on {} threads: first rows spread over the table, from the model's solution, then the rows \
             between them, each from the interpolation of its two neighbours. A row that does not converge is tried again from the \
             nearest row and from the model's solution. Finished rows appear in the table as they are solved.\n\
             The line shows the row solved longest: its block, method and residual. Each row's robust start-up is limited to {:.0} s \
             (Solve > Time limit).",
            rayon_threads(),
            self.time_limit
        );
        Some((line, hover))
    }

    fn run_param(&mut self, a: &Arc<Analysis>, t: &ParamTable, index: usize, du: &HashMap<String, String>) {
        self.param_table = index;
        let m = a.model.clone();
        let mut inputs = Vec::new();
        for n in &t.inputs {
            match m.var(n) {
                Some(v) => inputs.push(v),
                None => {
                    self.param_msg = format!("unknown variable {n}");
                    return;
                }
            }
        }
        let outputs: Vec<Option<u32>> = t.outputs.iter().map(|n| m.var(n)).collect();
        let mut rows = Vec::new();
        for (i, r) in t.cells.iter().enumerate() {
            let mut vals = Vec::new();
            for (k, c) in r.iter().enumerate() {
                let Ok(v) = c.trim().parse::<f64>() else {
                    self.param_msg = format!("row {}: '{}' is not a number", i + 1, c);
                    return;
                };
                let (mu, d) = conv(&m, du, inputs[k]);
                vals.push(d.convert(v, &mu));
            }
            rows.push(vals);
        }
        let out_conv: Vec<Option<(Unit, Unit)>> = outputs.iter().map(|o| o.map(|v| conv(&m, du, v))).collect();
        let warm = a.solution.as_ref().map(|s| s.x.clone());
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.running = Some("param");
        let progress: dfcore::studies::ParamHandle = Default::default();
        let cancel = Arc::new(AtomicBool::new(false));
        self.param_progress = Some(progress.clone());
        self.param_cancel = Some(cancel.clone());
        self.param_out = Some((outputs.clone(), out_conv.clone()));
        self.param_reset = true;
        let opts = SolveOptions { robust_seconds: self.time_limit, cancel: Some(cancel), ..SolveOptions::default() };
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let r = parametric_with(&m, &inputs, &rows, &opts, warm.as_deref(), Some(&progress)).map(|sols| {
                let vals = sols.iter().map(|s| row_values(s, &outputs, &out_conv)).collect();
                (vals, sols.iter().map(|s| s.converged).collect())
            });
            let _ = tx.send(JobResult::Param(r, t0.elapsed().as_secs_f64() * 1e3));
        });
    }

    // ------------------------------------------------------------ goal seek + optimisation
    pub fn optimise_tab(&mut self, ui: &mut egui::Ui, a: &Arc<Analysis>, g: &mut GoalForm, o: &mut OptForm, du: &HashMap<String, String>, script: &str) {
        let m = a.model.clone();
        ui.heading("Goal seek and parameter matching");
        ui.label(
            RichText::new("Change variables (normally set by `x = constant`) until each condition holds: a variable reaches a value (Excel-like goal seek) or equals another variable (parameter matching). Use as many conditions as variables to change.")
                .weak(),
        );
        if g.rows.is_empty() {
            g.rows.push(GoalRow { target: std::mem::take(&mut g.target), value: std::mem::take(&mut g.value), vary: std::mem::take(&mut g.vary), ..Default::default() });
        }
        let mut remove = None;
        let nrows = g.rows.len();
        for (k, r) in g.rows.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label("Make");
                var_combo(ui, ("gs_target", k), &m, &mut r.target, |_| true);
                egui::ComboBox::from_id_salt(("gs_mode", k)).width(70.0).selected_text(if r.matching { "equal to" } else { "=" }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut r.matching, false, "= value");
                    ui.selectable_value(&mut r.matching, true, "equal to variable");
                });
                if r.matching {
                    var_combo(ui, ("gs_other", k), &m, &mut r.other, |_| true);
                } else {
                    ui.add(egui::TextEdit::singleline(&mut r.value).desired_width(80.0));
                    if let Some(v) = m.var(&r.target) {
                        let u = conv(&m, du, v).1.symbol;
                        varname::line_label(ui, &[varname::Seg::Unit(&u)], RichText::new(&u), None);
                    }
                }
                ui.label("by changing");
                var_combo(ui, ("gs_vary", k), &m, &mut r.vary, |_| true);
                if nrows > 1 && ui.small_button("remove").clicked() {
                    remove = Some(k);
                }
            });
        }
        if let Some(k) = remove {
            g.rows.remove(k);
        }
        ui.horizontal(|ui| {
            if ui.button("Add condition").on_hover_text("Solve several conditions together (n variables changed for n conditions)").clicked() {
                g.rows.push(GoalRow::default());
            }
            let valid =
                |r: &GoalRow| m.var(&r.target).is_some() && m.var(&r.vary).is_some() && if r.matching { m.var(&r.other).is_some() } else { r.value.trim().parse::<f64>().is_ok() };
            let can = self.running.is_none() && g.rows.iter().all(valid);
            if ui.add_enabled(can, egui::Button::new(RichText::new("Run").strong())).clicked() {
                // matching conditions become `__match_k = (y1) - (y2)` driven to zero
                let mut src = script.to_string();
                for (k, r) in g.rows.iter().enumerate().filter(|(_, r)| r.matching) {
                    src.push_str(&format!("\n__match_{k} = ({}) - ({})\n", r.target, r.other));
                }
                let m2 = Arc::new(dfcore::compile(&src, &dfcore::CompileOptions { unit_system: Some(m.unit_system.clone()), check_fluids: false, files: Default::default() }));
                let mut targets = Vec::new();
                for (k, r) in g.rows.iter().enumerate() {
                    if r.matching {
                        targets.push((m2.var(&format!("__match_{k}")).unwrap(), 0.0));
                    } else {
                        let tv = m.var(&r.target).unwrap();
                        let (mu, d) = conv(&m, du, tv);
                        targets.push((m2.var(&r.target).unwrap(), d.convert(r.value.trim().parse::<f64>().unwrap(), &mu)));
                    }
                }
                let vary: Vec<u32> = g.rows.iter().map(|r| m2.var(&r.vary).unwrap()).collect();
                let names: Vec<String> = g.rows.iter().map(|r| r.vary.clone()).collect();
                // warm start mapped by name (the augmented model has extra variables)
                let warm = a.solution.as_ref().map(|s| m2.vars.iter().map(|v| m.var(&v.name).map(|i| s.x[i as usize]).unwrap_or(f64::NAN)).collect::<Vec<f64>>());
                let (tx, rx) = channel();
                self.rx = Some(rx);
                self.running = Some("goal");
                std::thread::spawn(move || {
                    let t0 = Instant::now();
                    let r = goal_seek_multi(&m2, &vary, &targets, &SolveOptions::default(), warm.as_deref());
                    let _ = tx.send(JobResult::Goal(r, names, t0.elapsed().as_secs_f64() * 1e3));
                });
                self.goal_result = None;
            }
            if self.running == Some("goal") {
                ui.spinner();
            }
            ui.label(&self.goal_msg);
        });
        if let Some(res) = &self.goal_result {
            ui.horizontal_wrapped(|ui| {
                for (n, x) in res {
                    if let Some(v) = m.var(n) {
                        let (mu, d) = conv(&m, du, v);
                        let unit = if d.symbol == "-" { "" } else { d.symbol.as_str() };
                        let rest = format!(" = {} {unit}", fmt_num(mu.convert(*x, &d))).trim_end().to_string();
                        let c = Color32::from_rgb(90, 180, 90);
                        varname::line_label(ui, &varname::with_value(n, &rest), RichText::new(format!("{n}{rest}")).strong().color(c), Some(c));
                    }
                }
                if ui.button("Apply to script").on_hover_text("Overwrite the `x = value` equations of the changed variables with these results").clicked() {
                    self.apply_request = Some(res.clone());
                    self.apply_from = "goal";
                }
            });
        }
        ui.add_space(12.0);
        ui.separator();
        ui.heading("Optimisation");
        ui.horizontal(|ui| {
            ui.radio_value(&mut o.maximize, true, "Maximise");
            ui.radio_value(&mut o.maximize, false, "Minimise");
            var_combo(ui, "opt_obj", &m, &mut o.objective, |_| true);
            ui.label("Method");
            egui::ComboBox::from_id_salt("opt_method")
                .selected_text(match o.method {
                    OptMethod::Brent => "Brent (1 variable)",
                    OptMethod::NelderMead => "Nelder-Mead (local)",
                    OptMethod::DifferentialEvolution => "Differential evolution (global)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut o.method, OptMethod::Brent, "Brent (1 variable)");
                    ui.selectable_value(&mut o.method, OptMethod::NelderMead, "Nelder-Mead (local)");
                    ui.selectable_value(&mut o.method, OptMethod::DifferentialEvolution, "Differential evolution (global)");
                });
            ui.add(egui::DragValue::new(&mut o.max_evals).range(10..=100000).prefix("max evals "));
        });
        ui.label("Decision variables and bounds (display units):");
        let mut remove = None;
        for (k, (n, lo, hi)) in o.vars.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                var_combo(ui, ("opt_var", k), &m, n, |_| true);
                ui.add(egui::TextEdit::singleline(lo).desired_width(70.0).hint_text("lower"));
                ui.label("…");
                ui.add(egui::TextEdit::singleline(hi).desired_width(70.0).hint_text("upper"));
                if let Some(v) = m.var(n) {
                    let u = conv(&m, du, v).1.symbol;
                    varname::line_label(ui, &[varname::Seg::Unit(&u)], RichText::new(&u), None);
                }
                if ui.small_button("remove").clicked() {
                    remove = Some(k);
                }
            });
        }
        if let Some(k) = remove {
            o.vars.remove(k);
        }
        ui.horizontal(|ui| {
            if ui.button("Add variable").clicked() {
                o.vars.push(Default::default());
            }
            let can = self.running.is_none() && m.var(&o.objective).is_some() && !o.vars.is_empty();
            if ui.add_enabled(can, egui::Button::new(RichText::new("Optimise").strong())).clicked() {
                let mut vars = Vec::new();
                for (n, lo, hi) in &o.vars {
                    let (Some(v), Ok(l), Ok(h)) = (m.var(n), lo.trim().parse::<f64>(), hi.trim().parse::<f64>()) else {
                        self.opt_msg = format!("check variable '{n}' and its bounds");
                        return;
                    };
                    let (mu, d) = conv(&m, du, v);
                    vars.push((v, d.convert(l, &mu), d.convert(h, &mu)));
                }
                let spec = OptSpec { objective: m.var(&o.objective).unwrap(), maximize: o.maximize, vars, method: o.method, max_evals: o.max_evals, tol: 1e-8 };
                self.opt_units = o.vars.iter().map(|(n, ..)| n.clone()).collect();
                let warm = a.solution.as_ref().map(|s| s.x.clone());
                let (tx, rx) = channel();
                self.rx = Some(rx);
                self.running = Some("opt");
                let m2 = m.clone();
                std::thread::spawn(move || {
                    let t0 = Instant::now();
                    let r = optimize(&m2, &spec, &SolveOptions::default(), warm.as_deref());
                    let _ = tx.send(JobResult::Opt(r, t0.elapsed().as_secs_f64() * 1e3));
                });
                self.opt_result = None;
            }
            if self.running == Some("opt") {
                ui.spinner();
            }
            ui.label(&self.opt_msg);
        });
        if let Some(r) = &self.opt_result {
            ui.add_space(6.0);
            if let Some(ov) = m.var(&o.objective) {
                let (mu, d) = conv(&m, du, ov);
                let rest = format!(" = {} {}", fmt_num(mu.convert(r.objective, &d)), d.symbol);
                let c = Color32::from_rgb(90, 180, 90);
                varname::line_label(ui, &varname::with_value(&o.objective, &rest), RichText::new(format!("{}{rest}", o.objective)).strong().color(c), Some(c));
            }
            for (k, n) in self.opt_units.iter().enumerate() {
                if let (Some(v), Some(b)) = (m.var(n), r.best.get(k)) {
                    let (mu, d) = conv(&m, du, v);
                    let rest = format!(" = {} {}", fmt_num(mu.convert(*b, &d)), d.symbol);
                    varname::line_label(ui, &varname::with_value(n, &rest), RichText::new(format!("{n}{rest}")), None);
                }
            }
            if ui.button("Apply to script").on_hover_text("Overwrite the `x = value` equations of the decision variables with the optimum").clicked() {
                self.apply_request = Some(self.opt_units.iter().cloned().zip(r.best.iter().copied()).collect());
                self.apply_from = "opt";
            }
            // history of the best objective, in display units, with the
            // same hover read-out as the other plots
            let (mu, d) = m.var(&o.objective).map(|v| conv(&m, du, v)).unwrap_or_else(|| (Unit::none(), Unit::none()));
            let pts: Vec<[f64; 2]> = r.history.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| [i as f64 + 1.0, mu.convert(*v, &d)]).collect();
            let unit = if d.symbol == "-" || d.symbol.is_empty() { String::new() } else { format!(" [{}]", d.symbol) };
            let name = format!("best {}", o.objective);
            let color = ui.visuals().hyperlink_color;
            let r = egui_plot::Plot::new("opt_hist")
                .height(220.0)
                .x_axis_label("evaluation")
                .y_axis_label(varname::widget_text(ui.ctx(), &varname::head_segs(&format!("{}{unit}", o.objective)), egui::TextStyle::Body.resolve(ui.style())))
                .show_x(false)
                .show_y(false)
                .show(ui, |p| {
                    p.line(egui_plot::Line::new(name.clone(), pts.clone()).color(color));
                    let series: Vec<crate::plots::HoverSeries> = vec![(name.clone(), color, pts.as_slice())];
                    crate::plots::hover_readout(p, &series, &[]).map(|(x, _, rows)| (x, rows))
                });
            if let Some((x, rows)) = r.inner {
                if r.response.hovered() {
                    let rows: Vec<(String, Color32, String)> = rows.into_iter().map(|(n, c, y)| (n, c, fmt_num(y))).collect();
                    crate::plots::hover_tooltip(r.response, format!("evaluation {}", x.round()), &rows);
                }
            }
        }
    }
}

/// Number with ~9 significant digits, trailing zeros removed (enough to
/// reproduce goal-seek and optimisation results to their tolerance).
pub fn fmt_full(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let a = x.abs();
    if !(1e-4..1e9).contains(&a) {
        return format!("{x:.8e}");
    }
    let d = (8 - a.log10().floor() as i32).clamp(0, 12) as usize;
    let s = format!("{x:.d$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Overwrite the `x = constant` equation of each variable in the script with
/// a new value (model units). A unit literal in the original equation
/// (`P[2] = 150 [bar]`) is kept and the value converted to it. Returns the
/// rewritten lines; fails without changing the text if any variable has no
/// constant equation or the script changed since it was analysed.
pub fn apply_values(text: &mut String, model: &Model, vals: &[(u32, f64)]) -> Result<Vec<String>, String> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for &(v, x) in vals {
        let name = &model.vars[v as usize].display;
        let Some(&e) = dfcore::studies::constant_eqs_of(model, v).first() else {
            return Err(format!("{name} is not set by an `{name} = value` equation in the script, so there is nothing to overwrite"));
        };
        let eq = &model.eqs[e as usize];
        let src = text.get(eq.span.start..eq.span.end).ok_or("the script changed since the last analysis; solve again first")?;
        if !src.contains('=') || src.trim() != eq.text.trim() {
            return Err("the script changed since the last analysis; solve again first".into());
        }
        // keep the unit of a literal such as `150 [bar]`
        let rhs_src = src.split_once('=').map(|x| x.1).unwrap_or("");
        let unit = rhs_src.rfind('[').and_then(|i| rhs_src[i + 1..].find(']').map(|j| rhs_src[i + 1..i + 1 + j].trim().to_string()));
        let rhs = match unit.as_deref().and_then(|u| parse_unit(u).ok().map(|pu| (u.to_string(), pu))) {
            Some((u, pu)) if !src.trim_end().ends_with(name.as_str()) => {
                let mu = model.unit_system.unit_for(pu.dim);
                format!("{} [{u}]", fmt_full(mu.convert(x, &pu)))
            }
            _ => fmt_full(x),
        };
        // keep the left-hand side as written when it is the variable itself
        let lhs = src.split('=').next().unwrap_or("").trim();
        let new = if dfcore::parser::canon(lhs).replace(' ', "") == model.vars[v as usize].name.replace(' ', "") { format!("{lhs} = {rhs}") } else { format!("{name} = {rhs}") };
        edits.push((eq.span.start, eq.span.end, new));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut lines = Vec::new();
    for (a, b, new) in edits {
        text.replace_range(a..b, &new);
        lines.push(new);
    }
    lines.reverse();
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw the parametric table once, headless.
    fn draw(t: &mut ParamTable, a: &Arc<Analysis>) {
        let ctx = egui::Context::default();
        let mut ui_state = StudiesUi::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui_state.parametric_table(ui, a, t, 0, &HashMap::new());
        });
        out.textures_delta.clear();
    }

    /// Time of a frame of a large table: `cargo test --release -p dfapp
    /// large_table_frame -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark"]
    fn large_table_frame() {
        let a = Arc::new(crate::analysis::run(crate::analysis::Request {
            gen: 1,
            text: "x = 2\ny = 3*x\nz = x + y\n".into(),
            opts: dfcore::CompileOptions::default(),
            solve: true,
            solve_opts: SolveOptions::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        }));
        for n in [100, 2000, 20_000] {
            let mut t = ParamTable { inputs: vec!["x".into()], outputs: vec!["y".into(), "z".into()], cells: (0..n).map(|i| vec![i.to_string()]).collect(), ..Default::default() };
            t.solve_now(&a, &HashMap::new()).unwrap();
            let ctx = egui::Context::default();
            let mut ui_state = StudiesUi::default();
            let mut ms: Vec<f64> = (0..60)
                .map(|_| {
                    let t0 = Instant::now();
                    let mut out = ctx
                        .run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 860.0))), ..Default::default() }, |ui| {
                            ui_state.parametric_table(ui, &a, &mut t, 0, &HashMap::new())
                        });
                    out.textures_delta.clear();
                    t0.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("{n} rows: median frame {:.2} ms", ms[ms.len() / 2]);
        }
    }

    /// The column widths kept between frames follow the results and the
    /// number format, and pad as aligning the whole column does.
    #[test]
    fn output_widths_follow_the_results() {
        let mut r = vec![Some(vec![1.5, -2.0]), None, Some(vec![1234.25, f64::NAN]), Some(vec![2e-9])];
        let w = column_widths(&r, 2);
        for (k, w) in w.iter().enumerate() {
            let cells: Vec<String> = r.iter().map(|v| v.as_ref().and_then(|v| v.get(k)).map(|x| crate::numfmt::fmt(*x)).unwrap_or_default()).collect();
            assert_eq!(crate::numfmt::align(&cells), cells.iter().map(|c| w.pad(c)).collect::<Vec<_>>());
        }
        let key = results_key(&r, 2);
        assert_eq!(key, results_key(&r.clone(), 2));
        assert_ne!(key, results_key(&r, 1));
        r[1] = Some(vec![0.0, 0.0]);
        let filled = results_key(&r, 2);
        assert_ne!(key, filled);
        r[1] = Some(vec![0.0, 1.0]);
        assert_ne!(filled, results_key(&r, 2));
    }

    /// Adding an output to a table with results (from a run, or loaded
    /// from a `.df` project) used to index past the end of each result row
    /// while drawing it and abort the program.
    #[test]
    fn add_output_to_table_with_results() {
        let a = Arc::new(crate::analysis::run(crate::analysis::Request {
            gen: 1,
            text: "x = 2\ny = 3*x\nz = x + y\n".into(),
            opts: dfcore::CompileOptions::default(),
            solve: true,
            solve_opts: SolveOptions::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        }));
        let mut t = ParamTable { inputs: vec!["x".into()], outputs: vec!["y".into()], cells: vec![vec!["1".into()], vec!["2".into()]], ..Default::default() };
        t.solve_now(&a, &HashMap::new()).unwrap();
        assert_eq!(t.results, vec![Some(vec![3.0]), Some(vec![6.0])]);
        t.add_output("z".into());
        assert!(t.results.is_empty() && t.converged.is_empty());
        draw(&mut t, &a);
        // results a run started before the column was added deliver are short
        t.results = vec![Some(vec![3.0]), Some(vec![6.0])];
        draw(&mut t, &a);
        t.solve_now(&a, &HashMap::new()).unwrap();
        assert_eq!(t.results, vec![Some(vec![3.0, 4.0]), Some(vec![6.0, 8.0])]);
        // inputs too: the results were for the old columns
        t.add_input("y".into());
        assert!(t.results.is_empty() && t.cells.iter().all(|r| r.len() == 2) && t.fill_from.len() == 2);
        t.add_input("y".into());
        assert_eq!(t.inputs.len(), 2);
    }

    #[test]
    fn apply_keeps_units_and_layout() {
        let src = "P[1] = 0.1 [bar];  x[1] = 0\nP[2] = 150 [bar]\nT[3] = 550 [C]\neta = 0.85\ny = 2*eta + P[2] + T[3]\n";
        let m = dfcore::compile(src, &dfcore::CompileOptions { unit_system: Some(dfcore::UnitSystem::engineering()), ..Default::default() });
        let mut t = src.to_string();
        let p2 = m.var("P[2]").unwrap();
        let t3 = m.var("T[3]").unwrap();
        let eta = m.var("eta").unwrap();
        let x1 = m.var("x[1]").unwrap();
        // model units are the engineering system (bar, C)
        let lines = apply_values(&mut t, &m, &[(p2, 123.456789012), (t3, 600.0), (eta, 0.9), (x1, 0.5)]).unwrap();
        assert_eq!(t, "P[1] = 0.1 [bar];  x[1] = 0.5\nP[2] = 123.456789 [bar]\nT[3] = 600 [C]\neta = 0.9\ny = 2*eta + P[2] + T[3]\n");
        assert_eq!(lines.len(), 4);
        let y = m.var("y").unwrap();
        assert!(apply_values(&mut t, &m, &[(y, 1.0)]).is_err());
        assert_eq!(fmt_full(0.123456789123), "0.123456789");
    }
}
