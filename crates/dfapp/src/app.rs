//! Main window: menus, tabs, variables and solution tables.

use crate::analysis::{Analysis, InitEntry, Request, Worker};
use crate::cycle::{CycleDiagram, CycleInputs, CycleUi};
use crate::deps::{DepAction, Deps, GraphState};
use crate::editor::{fmt_num, status_color, Editor, EditorContext, Focus};
use crate::plots::{PlotInputs, PlotsState, PlotsUi};
use crate::studies_ui::{GoalForm, OptForm, ParamTable, StudiesUi};
use crate::units_ui::{choices_for, choices_for_var, choices_of, custom_key, effective_units, unit_fits, var_kind, DisplayPreset, Kind, UnitPrefs, QUANTITIES};
use dfcore::dffile::{Artifact, DfFile, Meta};
use dfcore::locale::Separators;
use dfcore::units::parse_unit;
use dfcore::{CompileOptions, Severity, SolveOptions, UnitSystem, VarStatus};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

const EXAMPLE: &str = include_str!("../../../examples/rankine.dfs");
const LANGUAGE_DOC: &str = include_str!("../../../docs/LANGUAGE.md");
const UNITS_DOC: &str = include_str!("../../../docs/UNITS.md");

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Equations,
    /// Variables and arrays of the solution.
    Solution,
    /// Parametric tables, goal seek and optimisation.
    Analysis,
    Plots,
    /// Cycle diagram and component library ("Define cycle").
    Cycle,
}

/// Sub-tabs of the Solution tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SolView {
    Variables,
    Arrays,
}

/// Sub-tabs of the Analysis tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AnaView {
    Parametric,
    Optimization,
}

/// Sub-tabs of the Define cycle tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CycleView {
    Diagram,
    Components,
}

/// Export > Tables: the kind of file.
#[derive(Clone, Copy)]
enum TablesAs {
    Xlsx,
    Csv,
    CsvFiles,
}

/// What a variable is in the model, for the Variables panel.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Set by a constant (`x = 5 [bar]`) or fixed by a study.
    Input,
    Calculated,
    Pending,
    Over,
    Unused,
}

impl Role {
    fn of(a: &Analysis, v: usize) -> Role {
        let st = &a.plan.structure;
        match st.var_status[v] {
            VarStatus::Fixed => Role::Input,
            VarStatus::UnderDetermined => Role::Pending,
            VarStatus::OverDetermined => Role::Over,
            VarStatus::Unused => Role::Unused,
            VarStatus::Determined => match st.var_block[v] {
                Some(b) => {
                    let bl = &st.blocks[b as usize];
                    let own = bl.eqs.len() == 1 && a.model.eqs[bl.eqs[0] as usize].vars.iter().all(|&x| x as usize == v);
                    if own {
                        Role::Input
                    } else {
                        Role::Calculated
                    }
                }
                None => Role::Calculated,
            },
        }
    }
    fn tag(self) -> &'static str {
        match self {
            Role::Input => "input",
            Role::Calculated => "calc",
            Role::Pending => "pending",
            Role::Over => "over",
            Role::Unused => "unused",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoleFilter {
    All,
    Inputs,
    Calculated,
    Problems,
}

/// Sub-views of the Equations tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EqView {
    Editor,
    Dependencies,
    InitialValues,
}

#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Settings {
    pub text: String,
    pub path: Option<PathBuf>,
    pub unit_system: UnitSystem,
    /// Display unit chosen per variable (canonical name -> unit symbol).
    pub display_units: HashMap<String, String>,
    /// Display units chosen per quantity: last preset and per-quantity units.
    #[serde(default)]
    pub unit_prefs: UnitPrefs,
    pub live_solve: bool,
    /// Time limit, in seconds, of the robust start-up of blocks that do not
    /// converge from their start values (Solve menu).
    #[serde(default = "default_time_limit")]
    pub solve_time_limit: f64,
    pub font_size: f32,
    /// Parametric tables (at least one).
    #[serde(default = "one_table")]
    pub tables: Vec<ParamTable>,
    /// Selected parametric table.
    #[serde(default)]
    pub table_sel: usize,
    /// Single table of settings written before multiple tables existed.
    #[serde(default, rename = "table", skip_serializing)]
    pub legacy_table: Option<ParamTable>,
    #[serde(default)]
    pub goal: GoalForm,
    #[serde(default)]
    pub opt: OptForm,
    #[serde(default)]
    pub plots: PlotsState,
    #[serde(default)]
    pub cycle: CycleDiagram,
    /// Guesses and bounds from the Initial values table (canonical name).
    #[serde(default)]
    pub init: std::collections::BTreeMap<String, InitEntry>,
    #[serde(default)]
    pub format: crate::format::FormatOptions,
    /// Format the script before every save.
    #[serde(default = "yes")]
    pub format_on_save: bool,
    /// Visible rows of the completion list in the editor.
    #[serde(default = "completion_rows")]
    pub completion_rows: usize,
    /// Format the script when the editor loses focus.
    #[serde(default = "yes")]
    pub format_on_blur: bool,
    /// Revision of the defaults the stored settings were written with; older
    /// settings are moved to the current defaults once.
    #[serde(default)]
    pub defaults_rev: u32,
    /// View > Variable names: typeset (Greek letters, sub- and
    /// superscripts) or as written.
    #[serde(default)]
    pub var_names: crate::varname::NameStyle,
    /// View > Variable names > Show raw names too: an extra column in the
    /// Variables sidebar and the Solution variables.
    #[serde(default)]
    pub var_names_both: bool,
    /// View > Units: with exponents (kJ kg⁻¹, the default) or as written.
    #[serde(default)]
    pub unit_style: crate::varname::UnitStyle,
    /// View > Numbers: decimal places of the values in result tables.
    #[serde(default = "default_decimals")]
    pub decimals: u8,
    /// Figure export settings (format, resolution, ...), kept between exports.
    #[serde(default)]
    pub export: crate::export_ui::ExportOpts,
    /// Export > Tables: which groups of tables to write.
    #[serde(default)]
    pub tables_include: crate::tables::Include,
    /// Export > Report: page and sections.
    #[serde(default)]
    pub report: crate::report::ReportOpts,
}

fn default_decimals() -> u8 {
    crate::numfmt::DEFAULT_DECIMALS
}

pub(crate) fn yes() -> bool {
    true
}

fn one_table() -> Vec<ParamTable> {
    vec![ParamTable::default()]
}

fn completion_rows() -> usize {
    crate::editor::COMPLETION_ROWS
}

/// Current revision of the defaults (1: format on save and on focus change,
/// indent 4, comment column 60).
const DEFAULTS_REV: u32 = 1;

impl Settings {
    /// Display unit of every variable of `model` (per variable over per
    /// quantity; see [`crate::units_ui`]).
    pub fn units_for(&self, model: &dfcore::Model) -> HashMap<String, String> {
        effective_units(model, &self.display_units, &self.unit_prefs)
    }

    pub fn upgrade(&mut self) {
        if self.defaults_rev < 1 {
            self.format_on_save = true;
            self.format_on_blur = true;
            self.format = Default::default();
        }
        self.defaults_rev = DEFAULTS_REV;
        if let Some(t) = self.legacy_table.take() {
            if self.tables.iter().all(|t| t.is_empty()) {
                self.tables = vec![t];
            }
        }
        if self.tables.is_empty() {
            self.tables = one_table();
        }
        self.table_sel = self.table_sel.min(self.tables.len() - 1);
    }
}

/// Display units of a new model: the Engineering preset (°C, bar, kJ/kg,
/// kW) over SI model units, so that equations are coherent and absolute
/// while results read in familiar units.
/// Variables with a unit of their own (from the script, a preset or a
/// choice in the Variables panel) keep it.
pub fn default_unit_prefs() -> UnitPrefs {
    UnitPrefs { display_system: Some(DisplayPreset::Engineering), ..Default::default() }
}

/// Storage key of the parametric results of the session.
const RESULTS_KEY: &str = "dfstudio_results";

/// How long a converged solution must stand, with no edit after it, to
/// become the fallback start of later solves ([`DfApp::warm_anchor`]).
const ANCHOR_AFTER: Duration = Duration::from_secs(5);

fn default_time_limit() -> f64 {
    SolveOptions::default().robust_seconds
}

/// What a failed solve suggests: a longer time limit, guesses for some
/// variables (shown in a window after an explicit solve).
struct SolveHelp {
    block: String,
    out_of_time: bool,
    hint: Vec<String>,
    /// Canonical name of a variable of the failing block, to show the block
    /// in the Dependencies view.
    focus: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            text: EXAMPLE.to_string(),
            path: None,
            unit_system: UnitSystem::si(),
            display_units: HashMap::new(),
            unit_prefs: default_unit_prefs(),
            live_solve: true,
            solve_time_limit: default_time_limit(),
            font_size: 14.0,
            tables: one_table(),
            table_sel: 0,
            legacy_table: None,
            goal: GoalForm::default(),
            opt: OptForm::default(),
            plots: PlotsState::default(),
            cycle: CycleDiagram::default(),
            init: Default::default(),
            format: Default::default(),
            format_on_save: true,
            format_on_blur: true,
            completion_rows: completion_rows(),
            defaults_rev: DEFAULTS_REV,
            var_names: Default::default(),
            var_names_both: false,
            unit_style: Default::default(),
            decimals: default_decimals(),
            export: Default::default(),
            tables_include: Default::default(),
            report: Default::default(),
        }
    }
}

/// An action that replaces or closes the project on screen, asked for while
/// it has unsaved changes.
#[derive(Clone)]
enum Pending {
    New,
    Open,
    /// A file dropped onto the window.
    Path(PathBuf),
    /// File > Open recent.
    Recent(PathBuf),
    Example,
    Close,
}

/// The rows of a table of variables, kept until something they show changes
/// (sorting the names and writing the values takes far longer than drawing
/// the few rows in view).
struct VarRows {
    of: Weak<Analysis>,
    units_rev: u64,
    decimals: u8,
    filter: String,
    roles: RoleFilter,
    /// Variables shown, in order, with their value and unit.
    idx: Vec<usize>,
    vals: Vec<String>,
    units: Vec<String>,
}

/// The arrays side by side, kept as [`VarRows`].
struct ArrayRows {
    of: Weak<Analysis>,
    units_rev: u64,
    decimals: u8,
    bases: Vec<String>,
    /// Name shown and unit (of the first element) of each array.
    heads: Vec<(String, String)>,
    /// Variable of each array and index.
    cell: HashMap<(String, i64), usize>,
    idxs: Vec<i64>,
    /// Values of each array as shown.
    cols: Vec<Vec<String>>,
}

/// Checks of the project against the saved one after the last input: the
/// last ones find what a frame drawn after the input still changed.
const CHECKS_AFTER_INPUT: u8 = 5;
/// eframe stores the session at most every 30 s, and only after a frame.
const STORE_SESSION_AFTER: Duration = Duration::from_secs(31);

pub struct DfApp {
    pub s: Settings,
    /// Window title last asked for.
    title_shown: String,
    /// Comparisons with the saved project left to do ([`Self::track_changes`]).
    checks_left: u8,
    /// Something may have changed since eframe last stored the session.
    session_dirty: bool,
    var_rows: HashMap<&'static str, Rc<VarRows>>,
    array_rows: Option<Rc<ArrayRows>>,
    /// The project differs from its last save (or, for a new project, from
    /// an empty one): `*` in the title and a note in the status bar.
    modified: bool,
    /// Action waiting for an answer to "save the changes?" (Save, Don't
    /// save, Cancel).
    pending: Option<Pending>,
    /// The window may close (the changes were saved or discarded).
    allow_close: bool,
    /// Generation of the first analysis request of the project on screen:
    /// results of older requests (of the previous project) are dropped.
    doc_gen: u64,
    worker: Worker,
    pub analysis: Option<Arc<Analysis>>,
    gen: u64,
    last_edit: Option<Instant>,
    tab: Tab,
    editor: Editor,
    var_filter: String,
    sol_filter: String,
    show_diag: bool,
    show_help: bool,
    /// Help > Units guide window open.
    show_units_help: bool,
    show_support: bool,
    library: crate::library::Library,
    status: String,
    studies: StudiesUi,
    plots: PlotsUi,
    cycle: CycleUi,
    /// Files attached to the project (saved inside the .df file).
    files: Vec<Artifact>,
    /// Sections of the open project written by a newer version, kept on save.
    unknown: Vec<dfcore::dffile::RawSection>,
    /// Part of the project file could not be read: it is not overwritten,
    /// Save asks for another file.
    partial: bool,
    meta: Meta,
    show_files: bool,
    /// File > Export simplified script: the exported text while its window is open.
    export: Option<dfcore::ees_export::Export>,
    /// Figure export window.
    fig_export: Option<crate::export_ui::ExportWindow>,
    /// Export > Report window open.
    report_open: bool,
    /// Variable under study (canonical name): highlighted in the editor and
    /// analysed in the Dependencies view.
    focus: Option<String>,
    eq_view: EqView,
    sol_view: SolView,
    ana_view: AnaView,
    cycle_view: CycleView,
    deps: Option<Deps>,
    graph: GraphState,
    role_filter: RoleFilter,
    /// Save automatically (a few seconds after the last change) to the
    /// current path. Off for opened files, on for a project started from
    /// scratch once it has been saved for the first time.
    auto_save: bool,
    /// Project started from scratch and never saved.
    fresh: bool,
    /// Fingerprint of the project at the last save or load.
    saved_hash: u64,
    /// Last time the project state differed from the saved one.
    changed_at: Option<Instant>,
    /// Last comparison of the project with the saved one.
    last_check: Option<Instant>,
    ctx: egui::Context,
    /// Last known value of every variable that has been solved (canonical
    /// name -> value, unit symbol): the start of the next solve. Values
    /// of blocks that fail to converge do not replace good ones.
    warm: HashMap<String, (f64, String)>,
    /// The last converged solution that stood (no edit for
    /// [`ANCHOR_AFTER`] after it): the start of the next solves, ahead of
    /// `warm`. Solutions of values typed half-way (7 on the way from 630
    /// to 747), replaced within moments, do not become it, so they cannot
    /// lead the solves that follow to another root of the equations (a
    /// cycle with negative efficiency, say); `warm`, the latest values, is
    /// tried when the solve from it fails ([`Request::fallback`]).
    warm_anchor: HashMap<String, (f64, String)>,
    /// Generation and arrival of the last converged solution, until it
    /// stands long enough to become `warm_anchor`.
    anchor_candidate: Option<(u64, Instant)>,
    /// Initial values table: filter, "iterative only", cell being edited.
    init_filter: String,
    /// Window shown after a solve that did not converge.
    solve_help: Option<SolveHelp>,
    init_all: bool,
    init_edit: Option<(String, u8, String)>,
    /// Display unit of every variable (per variable over per quantity), and
    /// what it was computed from.
    units: HashMap<String, String>,
    /// Counts the times `units` was computed.
    units_rev: u64,
    units_src: Option<(Option<Arc<Analysis>>, UnitPrefs, HashMap<String, String>)>,
    /// File > Open recent.
    recent: crate::recent::Recent,
    /// Signature of the parametric results last stored with the session.
    stored_results: Option<u64>,
}

impl DfApp {
    pub fn new(cc: &eframe::CreationContext<'_>, file: Option<String>) -> Self {
        // SVG icons (components library, menus)
        egui_extras::install_image_loaders(&cc.egui_ctx);
        // a little more air between rows and widgets than egui's defaults
        cc.egui_ctx.all_styles_mut(|st| {
            st.spacing.item_spacing = egui::vec2(8.0, 6.0);
            st.spacing.button_padding = egui::vec2(6.0, 3.0);
            st.spacing.interact_size.y = 22.0;
            st.spacing.menu_margin = egui::Margin::same(8);
            st.spacing.window_margin = egui::Margin::same(10);
        });
        let mut s: Settings = cc.storage.and_then(|st| eframe::get_value(st, "dfstudio")).unwrap_or_default();
        s.upgrade();
        let status = String::from("Ready");
        let mut editor = Editor::new();
        editor.font_size = s.font_size;
        editor.fluids = {
            let mut f = dfcore::props::backend::fluid_list();
            f.sort_by_key(|a| a.to_lowercase());
            f
        };
        let mut app = DfApp {
            s,
            title_shown: String::new(),
            checks_left: CHECKS_AFTER_INPUT,
            session_dirty: true,
            var_rows: HashMap::new(),
            array_rows: None,
            modified: false,
            pending: None,
            allow_close: false,
            doc_gen: 0,
            worker: Worker::new(cc.egui_ctx.clone()),
            analysis: None,
            gen: 0,
            last_edit: None,
            tab: Tab::Equations,
            editor,
            var_filter: String::new(),
            sol_filter: String::new(),
            show_diag: true,
            show_help: false,
            show_units_help: false,
            show_support: false,
            library: Default::default(),
            status,
            studies: StudiesUi::default(),
            plots: PlotsUi::default(),
            cycle: CycleUi::default(),
            files: Vec::new(),
            unknown: Vec::new(),
            partial: false,
            meta: Meta::default(),
            show_files: false,
            export: None,
            fig_export: None,
            report_open: false,
            focus: None,
            eq_view: EqView::Editor,
            sol_view: SolView::Variables,
            ana_view: AnaView::Parametric,
            cycle_view: CycleView::Diagram,
            deps: None,
            graph: GraphState::default(),
            role_filter: RoleFilter::All,
            auto_save: false,
            fresh: false,
            saved_hash: 0,
            units: HashMap::new(),
            units_rev: 0,
            units_src: None,
            changed_at: None,
            last_check: None,
            ctx: cc.egui_ctx.clone(),
            warm: HashMap::new(),
            warm_anchor: HashMap::new(),
            anchor_candidate: None,
            init_filter: String::new(),
            solve_help: None,
            init_all: false,
            init_edit: None,
            recent: cc.storage.and_then(|st| eframe::get_value(st, crate::recent::KEY)).unwrap_or_default(),
            stored_results: None,
        };
        match file {
            Some(f) => {
                app.load_path(PathBuf::from(f));
            }
            None => {
                // a restored session without a file is work from scratch:
                // unsaved if it holds anything
                app.fresh = app.s.path.is_none();
                if let Some(r) = cc.storage.and_then(|st| eframe::get_value::<String>(st, RESULTS_KEY)) {
                    crate::studies_ui::restore_results(&mut app.s.tables, &r);
                }
                app.saved_hash = app.reattach().unwrap_or_else(|| app.state_hash());
                if app.fresh && (!app.s.text.trim().is_empty() || !app.s.cycle.comps.is_empty()) {
                    app.saved_hash = app.saved_hash.wrapping_add(1);
                }
                app.track_changes(&cc.egui_ctx.clone(), true);
                app.submit(app.s.live_solve)
            }
        }
        app
    }

    /// After a solve that did not converge: what may help (a longer time
    /// limit, guesses for the variables the failing block follows from).
    fn solve_help_window(&mut self, ctx: &egui::Context) {
        let Some(h) = &self.solve_help else {
            return;
        };
        let (mut open, mut again, mut to_init, mut to_deps) = (true, false, false, false);
        let longer = (self.s.solve_time_limit * 3.0).max(30.0).round();
        egui::Window::new("Model not solved").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(format!("{} did not converge.", capitalize(&h.block))).strong());
            if h.out_of_time {
                ui.add_space(4.0);
                ui.label(format!("The robust start-up stopped at the time limit ({} s) before finding a solution. A longer limit may find one.", self.s.solve_time_limit));
                if ui.button(format!("Solve again with {longer} s")).clicked() {
                    again = true;
                }
            }
            if !h.hint.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    "Initial values (guesses) for any unknown of this block help; values for variables outside it do not. \
                     The most effective are those the rest of the block follows from:",
                );
                ui.label(RichText::new(h.hint.join(", ")).monospace());
                ui.horizontal(|ui| {
                    if ui.button("Open Initial values").clicked() {
                        to_init = true;
                    }
                    if h.focus.is_some() && ui.button("Show the block in Dependencies").on_hover_text("Every unknown of the block, its equations and their residuals").clicked() {
                        to_deps = true;
                    }
                });
            }
        });
        if again {
            self.s.solve_time_limit = longer;
            self.submit(true);
        }
        if to_init {
            self.tab = Tab::Equations;
            self.eq_view = EqView::InitialValues;
        }
        if to_deps {
            self.tab = Tab::Equations;
            self.eq_view = EqView::Dependencies;
            self.focus = self.solve_help.as_ref().and_then(|h| h.focus.clone());
        }
        if !open || again || to_init || to_deps {
            self.solve_help = None;
        }
    }

    fn submit(&mut self, solve: bool) {
        self.gen += 1;
        // start from the solution that stood, completed by the latest
        // values (variables added since); the latest values alone second
        let mut start = self.warm.clone();
        start.extend(self.warm_anchor.iter().map(|(k, v)| (k.clone(), v.clone())));
        let warm = (!start.is_empty()).then(|| Arc::new(start));
        let fallback = (!self.warm_anchor.is_empty() && self.warm != self.warm_anchor).then(|| Arc::new(self.warm.clone()));
        self.worker.submit(Request {
            gen: self.gen,
            text: self.s.text.clone(),
            opts: CompileOptions { unit_system: Some(self.s.unit_system.clone()), check_fluids: true, files: self.script_files() },
            solve,
            solve_opts: SolveOptions { robust_seconds: self.s.solve_time_limit, ..SolveOptions::default() },
            warm,
            fallback,
            init: Arc::new(self.s.init.clone()),
        });
    }

    /// Files a script can name (`$Include`, lookup tables): the files
    /// attached to the project first, then the files next to it on disk.
    fn script_files(&self) -> dfcore::compile::Files {
        crate::project::script_files(&self.files, self.s.path.as_ref().and_then(|p| p.parent()))
    }

    /// Fingerprint of everything a save writes (script, settings, studies
    /// and their results, plots, diagram, attached files).
    fn state_hash(&self) -> u64 {
        crate::project::fingerprint(&self.s, &self.studies.results(), &self.files)
    }

    /// A few times a second (every frame with `now`), compare the project
    /// with the saved one: sets `modified`, and with File > Auto save,
    /// saves once the project has been unchanged for 3 s after an edit.
    fn track_changes(&mut self, ctx: &egui::Context, now: bool) {
        let t = Instant::now();
        // an idle window: nothing to compare, and no reason to draw it again
        if !now && self.checks_left == 0 && self.changed_at.is_none() {
            return;
        }
        if !now && self.last_check.is_some_and(|c| t - c < Duration::from_millis(250)) {
            ctx.request_repaint_after(Duration::from_millis(250));
            return;
        }
        self.last_check = Some(t);
        self.checks_left = self.checks_left.saturating_sub(1);
        if self.checks_left > 0 {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.modified = self.state_hash() != self.saved_hash;
        if !self.modified || !self.auto_save || self.partial || self.s.path.is_none() {
            self.changed_at = None;
            return;
        }
        match self.changed_at {
            None => self.changed_at = Some(t),
            Some(c) if t - c >= Duration::from_secs(3) && self.last_edit.is_none() => {
                self.save(false);
                // (a failed save keeps its own message)
                if let Some(p) = self.status.strip_prefix("Saved ") {
                    self.status = format!("Auto-saved {p}");
                }
                self.changed_at = None;
            }
            _ => {}
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    /// Note whether this frame can change the project: it has input (other
    /// than the pointer passing over the window), or something that works in
    /// the background is running.
    fn note_activity(&mut self, ctx: &egui::Context) {
        let input = ctx.input(|i| {
            i.pointer.any_down()
                || i.pointer.any_released()
                || !i.raw.dropped_files.is_empty()
                || i.raw.events.iter().any(|e| !matches!(e, egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_) | egui::Event::PointerGone))
        });
        if input || self.worker.busy || self.studies.running.is_some() || self.last_edit.is_some() || self.pending.is_some() {
            self.checks_left = CHECKS_AFTER_INPUT;
            self.session_dirty = true;
        }
        if self.session_dirty {
            ctx.request_repaint_after(STORE_SESSION_AFTER);
        }
    }

    /// Do `act`, which replaces or closes the project, at once when the
    /// project has no unsaved changes; otherwise ask first (see
    /// [`Self::unsaved_window`]).
    fn request(&mut self, act: Pending) {
        self.modified = self.state_hash() != self.saved_hash;
        if self.modified {
            self.pending = Some(act);
        } else {
            self.perform(act);
        }
    }

    fn perform(&mut self, act: Pending) {
        match act {
            Pending::New => self.new_project(),
            Pending::Open => self.open(),
            Pending::Path(p) => {
                self.load_path(p);
            }
            Pending::Recent(p) => self.open_recent(p),
            Pending::Example => self.load_example(),
            Pending::Close => {
                self.allow_close = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// "Save the changes?" before an action that would lose them: Save
    /// (then the action, if the save succeeded), Don't save (the action)
    /// or Cancel (nothing).
    fn unsaved_window(&mut self, ctx: &egui::Context) {
        let Some(act) = self.pending.clone() else { return };
        let name = self.s.path.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "untitled".into());
        let what = match &act {
            Pending::New => "starting a new project",
            Pending::Open | Pending::Path(_) | Pending::Recent(_) | Pending::Example => "opening another file",
            Pending::Close => "closing",
        };
        let (mut save, mut discard, mut cancel) = (false, false, false);
        egui::Modal::new(egui::Id::unique("unsaved_changes")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.heading("Unsaved changes");
            ui.add_space(4.0);
            ui.label(format!("Save the changes to {name} before {what}?"));
            ui.label(RichText::new("Changes that are not saved are lost.").weak());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                save = ui.button(RichText::new("Save").strong()).clicked();
                discard = ui.button("Don't save").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if cancel {
            self.pending = None;
        } else if discard {
            self.pending = None;
            self.perform(act);
        } else if save {
            self.pending = None;
            self.save(false);
            // a save that failed or whose dialog was cancelled keeps the
            // project and its changes
            if self.state_hash() == self.saved_hash {
                self.perform(act);
            }
        }
    }

    /// Mark the project as saved as it is now (after a save or a load).
    fn mark_saved(&mut self) {
        self.saved_hash = self.state_hash();
        self.modified = false;
        self.changed_at = None;
    }

    /// Forget everything that belongs to the project on screen (script,
    /// studies and their results, plots, diagram, attached files, undo
    /// histories, warm start), before another one is started or opened.
    fn reset_document(&mut self) {
        self.reset_warm(None);
        crate::project::reset(&mut self.s);
        self.studies.restore(Default::default());
        self.cycle = CycleUi::default();
        self.plots = PlotsUi::default();
        let ctx = self.ctx.clone();
        self.editor.clear_history(&ctx);
        self.files.clear();
        self.unknown.clear();
        self.partial = false;
        self.meta = Meta::default();
        self.analysis = None;
        self.doc_gen = self.gen + 1;
        self.focus = None;
        self.deps = None;
        self.solve_help = None;
        self.init_edit = None;
        self.export = None;
        self.fig_export = None;
    }

    /// Format the script (an undo point is recorded first).
    fn format_script(&mut self) {
        let f = crate::format::format(&self.s.text, &self.s.format);
        if f != self.s.text {
            let ctx = self.ctx.clone();
            self.editor.checkpoint(&ctx, &self.s.text);
            self.s.text = f;
            self.last_edit = Some(Instant::now());
        }
    }

    /// Convert the script to the other decimal / list separators (an undo
    /// point is recorded first).
    fn set_separators(&mut self, to: Separators) {
        let f = dfcore::locale::convert(&self.s.text, to);
        if f != self.s.text {
            let ctx = self.ctx.clone();
            self.editor.checkpoint(&ctx, &self.s.text);
            self.s.text = f;
            self.last_edit = Some(Instant::now());
            self.status = match to {
                Separators::Point => "Converted to decimal points and ',' separators".into(),
                Separators::Comma => "Converted to decimal commas and ';' separators".into(),
            };
        }
    }

    fn undo_redo(&mut self, redo: bool) {
        if self.tab == Tab::Cycle {
            self.cycle.undo_redo(&mut self.s.cycle, redo);
            return;
        }
        let ctx = self.ctx.clone();
        if self.editor.history(&ctx, &mut self.s.text, redo) {
            self.last_edit = Some(Instant::now());
        }
    }

    /// Keep the values of a solve as the start of the next (warm start).
    /// Only a converged solve replaces values: a failed one (e.g. while a
    /// value is typed, at a half-typed value that has no solution) only
    /// adds the variables not seen before, so that it cannot spoil the
    /// start of the solves that follow. A converged solution that stands
    /// becomes the start of the next solves ([`DfApp::warm_anchor`]).
    fn remember_solution(&mut self, a: &Analysis) {
        let Some(sol) = &a.solution else { return };
        if sol.converged {
            self.anchor_candidate = Some((a.gen, Instant::now()));
        }
        for (i, v) in a.model.vars.iter().enumerate() {
            if sol.known[i] && sol.x[i].is_finite() && (sol.converged || !self.warm.contains_key(&v.name)) {
                let unit = a.model.var_dim(i as u32).map(|d| a.model.unit_system.unit_for(d).symbol).unwrap_or_default();
                self.warm.insert(v.name.clone(), (sol.x[i], unit));
            }
        }
    }

    /// Start a new set of warm-start values, from the results stored in a
    /// project file if any.
    fn reset_warm(&mut self, results: Option<&dfcore::dffile::Results>) {
        self.warm.clear();
        self.warm_anchor.clear();
        self.anchor_candidate = None;
        if let Some(r) = results {
            for i in 0..r.names.len() {
                if r.known.get(i).copied().unwrap_or(false) && r.values[i].is_finite() {
                    self.warm.insert(dfcore::parser::canon(&r.names[i]), (r.values[i], r.units.get(i).cloned().unwrap_or_default()));
                }
            }
        }
        // the results saved with a project are a solution that stood
        self.warm_anchor = self.warm.clone();
    }

    /// File > New: an empty project with the default units (SI model
    /// units, Engineering display units); nothing of the previous project
    /// remains.
    fn new_project(&mut self) {
        self.reset_document();
        self.s.path = None;
        self.fresh = true;
        self.auto_save = false;
        self.mark_saved();
        self.status = "New project".into();
        self.submit(false);
    }

    fn title(&self) -> String {
        let name = self.s.path.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| "untitled".into());
        format!("DeltaF Studio — {}{}", name, if self.modified { " *" } else { "" })
    }

    // ------------------------------------------------------------ files
    fn open(&mut self) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("DeltaF Studio project or script", &["df", "dfs", "ees", "txt"])
            .add_filter("DeltaF Studio project", &["df"])
            .add_filter("Equation scripts", &["dfs", "ees", "txt"])
            .add_filter("All files", &["*"])
            .pick_file()
        {
            self.load_path(p);
        }
    }

    /// Entries of File > Open recent, newest first. A file no longer on
    /// disk is shown dimmed and cannot be clicked.
    fn recent_menu(&mut self, ui: &mut egui::Ui) {
        let mut pick = None;
        for (p, label) in self.recent.files.iter().zip(self.recent.labels()) {
            let exists = p.is_file();
            let r = ui.add_enabled(exists, egui::Button::new(label));
            let r = if exists { r.on_hover_text(p.display().to_string()) } else { r.on_disabled_hover_text(format!("Not found: {}", p.display())) };
            if r.clicked() {
                pick = Some(p.clone());
            }
        }
        ui.separator();
        if ui.button("Clear recent files").clicked() {
            self.recent.files.clear();
            ui.close();
        }
        if let Some(p) = pick {
            self.request(Pending::Recent(p));
        }
    }

    /// Pick a model in the examples folder (next to the executable, in the
    /// source tree or in the working directory); without one, load the
    /// built-in Rankine example.
    fn load_example(&mut self) {
        let mut cands: Vec<PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            let exe = exe.canonicalize().unwrap_or(exe);
            if let Some(dir) = exe.parent() {
                // installed: next to the executable (Windows), in the app
                // bundle's Resources (macOS) or in share/ (AppImage)
                for sub in ["examples", "../Resources/examples", "../share/dfstudio/examples"] {
                    cands.push(dir.join(sub));
                }
            }
            for a in exe.ancestors().skip(2).take(3) {
                cands.push(a.join("examples"));
            }
        }
        cands.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"));
        if let Ok(cwd) = std::env::current_dir() {
            cands.push(cwd.join("examples"));
        }
        match cands.into_iter().find(|d| d.is_dir()) {
            Some(dir) => {
                let dir = dir.canonicalize().unwrap_or(dir);
                if let Some(p) = rfd::FileDialog::new()
                    .set_title("Load example")
                    .set_directory(&dir)
                    .add_filter("DeltaF Studio project or script", &["df", "dfs", "ees", "txt"])
                    .add_filter("All files", &["*"])
                    .pick_file()
                {
                    self.load_path(p);
                }
            }
            None => {
                self.reset_document();
                self.s.path = None;
                self.fresh = true;
                self.auto_save = false;
                self.mark_saved();
                self.s.text = EXAMPLE.into();
                self.status = "No examples folder found: loaded the built-in Rankine example".into();
                self.submit(self.s.live_solve);
            }
        }
    }

    /// Open a `.df` project (recognised by its signature) or a text script.
    /// Nothing of the project on screen remains: what the file does not
    /// hold (studies, results, plots, diagram) starts empty.
    pub fn load_path(&mut self, p: PathBuf) -> bool {
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                self.status = format!("Cannot open {}: {e}", p.display());
                return false;
            }
        };
        if dfcore::dffile::is_df(&bytes) || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("df")) {
            match DfFile::from_bytes(&bytes) {
                Ok(f) => {
                    self.reset_document();
                    self.meta = f.meta.clone();
                    self.reset_warm(f.results.as_ref());
                    self.unknown = f.unknown.clone();
                    let n_unknown = f.unknown.len();
                    let (files, studies, lost) = crate::project::apply_df(f, &mut self.s);
                    self.files = files;
                    self.studies.restore(studies);
                    self.partial = !lost.is_empty();
                    self.status = format!(
                        "Opened project {} ({} attached file{}){}",
                        p.display(),
                        self.files.len(),
                        if self.files.len() == 1 { "" } else { "s" },
                        if n_unknown > 0 { format!(" · {n_unknown} section(s) from a newer version kept") } else { String::new() }
                    );
                    if self.partial {
                        self.status += &format!(" · could not read: {} (left empty; Save asks for a new file, to keep this one)", lost.join(", "));
                    }
                }
                Err(e) => {
                    self.status = format!("Cannot open {}: {e}", p.display());
                    return false;
                }
            }
        } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")) {
            // EES model: binary (equations + Variable Information) or text
            match dfcore::ees::read(&bytes) {
                Ok(e) => {
                    self.reset_document();
                    self.s.text = e.to_script();
                    self.status = if e.version.is_empty() {
                        format!("Opened EES text file {}", p.display())
                    } else {
                        format!(
                            "Imported EES {} file {}: equations, and units, bounds and last solution (as guesses) from the Variable Information; EES tables, plots and diagrams are not imported. Save as .df or .dfs.",
                            e.version.trim_start_matches('X'),
                            p.display()
                        )
                    };
                }
                Err(err) => {
                    self.status = format!("Cannot open {}: {err}", p.display());
                    return false;
                }
            }
        } else {
            self.reset_document();
            self.s.text = dfcore::compile::read_text(&bytes);
            self.status = format!("Opened {}", p.display());
        }
        self.recent.push(&p);
        self.s.path = Some(p);
        // opened files are not auto-saved unless asked (File > Auto save)
        self.auto_save = false;
        self.fresh = false;
        self.mark_saved();
        self.submit(self.s.live_solve);
        true
    }

    /// The session of the last time holds the script and the settings, not
    /// what a `.df` file has besides them: its attached files, study
    /// results and last solution are read again, and the parametric results
    /// of tables that lost theirs, or the next save would drop them from
    /// the file. Returns the fingerprint of the project as it is on disk.
    fn reattach(&mut self) -> Option<u64> {
        let bytes = std::fs::read(self.s.path.as_ref()?).ok()?;
        if !dfcore::dffile::is_df(&bytes) {
            return None;
        }
        let f = DfFile::from_bytes(&bytes).ok()?;
        self.meta = f.meta.clone();
        self.reset_warm(f.results.as_ref());
        let mut disk = self.s.clone();
        self.unknown = f.unknown.clone();
        let (files, studies, lost) = crate::project::apply_df(f, &mut disk);
        self.partial = !lost.is_empty();
        for (t, d) in self.s.tables.iter_mut().zip(&disk.tables) {
            if t.results.is_empty() && t.inputs == d.inputs && t.outputs == d.outputs && t.cells == d.cells {
                *t = d.clone();
            }
        }
        let on_disk = crate::project::fingerprint(&disk, &studies, &files);
        self.files = files;
        self.studies.restore(studies);
        Some(on_disk)
    }

    /// File > Open recent: open a listed file; one that cannot be opened
    /// (moved, deleted, unreadable) leaves the list.
    fn open_recent(&mut self, p: PathBuf) {
        if !self.load_path(p.clone()) {
            self.recent.remove(&p);
        }
    }

    fn save(&mut self, as_new: bool) {
        let is_script = |p: &PathBuf| p.extension().is_some_and(|e| e == "dfs" || e == "txt");
        let is_df = |p: &PathBuf| p.extension().is_some_and(|e| e == "df");
        let path = match (&self.s.path, as_new) {
            (Some(p), false) if !self.partial && (is_df(p) || is_script(p)) => Some(p.clone()),
            _ => {
                let stem = self.s.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "model".into());
                rfd::FileDialog::new()
                    .add_filter("DeltaF Studio project (equations, settings, results, attached files)", &["df"])
                    .add_filter("Equation script only (text)", &["dfs"])
                    .set_file_name(format!("{stem}.df"))
                    .save_file()
            }
        };
        let Some(mut p) = path else { return };
        if p.extension().is_none() {
            p.set_extension("df");
        }
        if self.s.format_on_save {
            self.format_script();
        }
        let r = if is_script(&p) {
            dfcore::dffile::save_script(&p, &self.s.text)
        } else {
            let mut f = crate::project::to_df(&self.s, &self.studies.results(), self.analysis.as_deref(), &self.files, &self.meta);
            f.unknown = self.unknown.clone();
            let r = f.save(&p);
            self.meta = f.meta;
            r
        };
        match r {
            Ok(()) => {
                self.status = format!("Saved {}", p.display());
                self.recent.push(&p);
                self.s.path = Some(p);
                self.partial = false;
                if self.fresh {
                    // first save of a project started from scratch
                    self.fresh = false;
                    self.auto_save = true;
                }
                self.mark_saved();
            }
            Err(e) => self.status = format!("Cannot save: {e}"),
        }
    }

    // ------------------------------------------------------------ figures

    /// The figure the Export menu acts on: the selected plot (Plots tab) or
    /// the cycle diagram (Define cycle tab).
    fn current_figure(&self) -> Option<crate::export_ui::Target> {
        use crate::export_ui::Target;
        match self.tab {
            Tab::Plots => self.s.plots.plots.get(self.s.plots.sel).filter(|p| p.kind != crate::plots::PlotKind::Surface).map(|_| Target::Plot(self.s.plots.sel)),
            Tab::Cycle if !self.s.cycle.comps.is_empty() => Some(Target::Cycle),
            _ => None,
        }
    }

    fn figure_name(&self, t: &crate::export_ui::Target) -> String {
        use crate::export_ui::Target;
        match t {
            Target::Plot(i) => self.s.plots.plots.get(*i).map(|p| p.name.clone()).unwrap_or_default(),
            Target::Cycle => {
                if self.s.cycle.title.is_empty() {
                    "Cycle diagram".into()
                } else {
                    self.s.cycle.title.clone()
                }
            }
            Target::Chart(id, key) => format!("{} {key}", self.s.cycle.comps.iter().find(|c| c.id == *id).map(|c| c.label.as_str()).unwrap_or("component")),
        }
    }

    /// Build a figure with the current style and export settings.
    fn build_figure(&mut self, t: &crate::export_ui::Target) -> Option<crate::figure::Figure> {
        self.build_figure_in(t, false)
    }

    /// Build a figure; `shared`: a plot in the shared style even if it has
    /// one of its own (the shared style being edited).
    fn build_figure_in(&mut self, t: &crate::export_ui::Target, shared: bool) -> Option<crate::figure::Figure> {
        use crate::export_ui::Target;
        use crate::figplot::{mm_to_pt, render};
        let a = self.analysis.clone()?;
        let svg_text = self.s.export.svg_text;
        let fig = match t {
            Target::Plot(i) => {
                let def = self.s.plots.plots.get(*i)?.clone();
                let inp = PlotInputs {
                    analysis: &a,
                    tables: &self.s.tables,
                    studies: &self.studies,
                    display_units: &self.units,
                    unit_prefs: Some(&self.s.unit_prefs),
                    script: &self.s.text,
                    cycle: Some(&self.s.cycle),
                };
                let st = if shared { &self.s.plots.style } else { def.style_or(&self.s.plots.style) };
                let mut spec = self.plots.spec(&def, &inp, st, self.s.export.zoomed)?;
                spec.limits = self.s.export.limits.get(&self.figure_name(t)).copied().unwrap_or_default();
                spec.steps = self.s.export.steps.get(&self.figure_name(t)).copied().unwrap_or_default();
                Some(render(&spec, st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm)))
            }
            Target::Cycle => {
                let inp = CycleInputs { analysis: &a, display_units: &self.units, unit_prefs: Some(&self.s.unit_prefs), script: &self.s.text };
                crate::cycle::diagram_figure(&self.s.cycle, &inp, self.s.export.diagram_scale)
            }
            Target::Chart(id, key) => {
                let inp = CycleInputs { analysis: &a, display_units: &self.units, unit_prefs: Some(&self.s.unit_prefs), script: &self.s.text };
                let r = self.cycle.report(&self.s.cycle, &inp, *id);
                let ch = r.charts.iter().find(|c| crate::components::chart_key(c) == *key && c.missing.is_empty())?;
                let st = &self.s.plots.style;
                let mut spec = crate::components::chart_spec(ch, st);
                spec.limits = self.s.export.limits.get(&self.figure_name(t)).copied().unwrap_or_default();
                spec.steps = self.s.export.steps.get(&self.figure_name(t)).copied().unwrap_or_default();
                Some(render(&spec, st, mm_to_pt(st.width_mm), mm_to_pt(st.height_mm)))
            }
        };
        fig.map(|mut f| {
            f.svg_text = svg_text;
            f
        })
    }

    fn figure_request(&mut self, t: crate::export_ui::Target, req: crate::export_ui::Request, ctx: &egui::Context) {
        let name = self.figure_name(&t);
        match req {
            crate::export_ui::Request::Dialog => self.fig_export = Some(crate::export_ui::ExportWindow::new(t, name)),
            crate::export_ui::Request::Copy => self.copy_figure(t, true, ctx),
        }
    }

    fn copy_figure(&mut self, t: crate::export_ui::Target, vector: bool, ctx: &egui::Context) {
        self.status = match self.build_figure(&t) {
            Some(f) => crate::clipboard::copy(ctx, &f, self.s.export.dpi, vector).map(|s| s.to_string()).unwrap_or_else(|e| format!("Could not copy: {e}")),
            None => "Nothing to copy yet: solve the model first".into(),
        };
    }

    fn figure_window(&mut self, ctx: &egui::Context) {
        use crate::export_ui::{Action, PlotFlags, Target};
        let Some(mut w) = self.fig_export.take() else { return };
        let fig = self.build_figure_in(&w.target, w.shared);
        w.y2 = match w.target {
            Target::Plot(i) => self.s.plots.plots.get(i).is_some_and(|p| p.kind == crate::plots::PlotKind::XY && p.series.iter().any(|s| s.y2)),
            _ => false,
        };
        let mut flags = match w.target {
            // a plot whose settings are locked keeps them
            Target::Plot(i) => self.s.plots.plots.get(i).filter(|p| !p.lock.data).map(|p| PlotFlags { grid: p.grid, legend: p.legend }),
            _ => None,
        };
        // a plot is exported in its own style: the window edits a copy, kept
        // as the plot's own once changed; charts of components and the cycle
        // diagram use the shared style
        let plot = match w.target {
            Target::Plot(i) if i < self.s.plots.plots.len() && !w.shared => Some(i),
            _ => None,
        };
        let shared = self.s.plots.style.clone();
        let mut style = match plot {
            Some(i) => self.s.plots.plots[i].style_or(&shared).clone(),
            None => shared.clone(),
        };
        w.own_style = plot.is_some_and(|i| self.s.plots.plots[i].style.is_some());
        let before = (style.clone(), self.s.export.clone());
        let action = crate::export_ui::show(ctx, &mut w, fig.as_ref(), &mut self.s.export, &mut style, flags.as_mut());
        if let (Target::Plot(i), Some(f)) = (&w.target, flags) {
            if let Some(p) = self.s.plots.plots.get_mut(*i) {
                p.grid = f.grid;
                p.legend = f.legend;
            }
        }
        match plot {
            Some(i) => {
                let p = &mut self.s.plots.plots[i];
                if style != before.0 {
                    p.style = Some(style.clone());
                }
                match action {
                    Action::Preset(pr) => {
                        let mut st = crate::plotstyle::PlotStyle::preset(pr);
                        st.dark = style.dark;
                        if !p.lock.data {
                            p.restyle_all(&st);
                            p.grid = st.grid;
                        }
                        p.style = Some(st);
                    }
                    Action::Restyle(part) => {
                        if part == crate::plots::StylePart::LegendPlace {
                            if !p.lock.labels {
                                p.legend_at = None;
                            }
                        } else if !p.lock.data {
                            for (k, s) in p.series.iter_mut().enumerate() {
                                s.restyle_part(k, &style, part);
                            }
                        }
                    }
                    Action::SharedStyle => {
                        p.style = None;
                        if !p.lock.data {
                            p.restyle_all(&shared);
                        }
                    }
                    Action::AllPlots => {
                        for q in &mut self.s.plots.plots {
                            q.style = None;
                        }
                        self.s.plots.apply_style(style.clone(), false);
                    }
                    _ => {}
                }
            }
            None => {
                self.s.plots.style = style.clone();
                match action {
                    Action::Preset(p) => {
                        let mut st = crate::plotstyle::PlotStyle::preset(p);
                        st.dark = self.s.plots.style.dark;
                        self.s.plots.apply_style(st, true);
                    }
                    Action::Restyle(part) => self.s.plots.apply_part(part),
                    _ => {}
                }
            }
        }
        match action {
            Action::Preset(_) | Action::Restyle(_) | Action::SharedStyle | Action::AllPlots => {}
            Action::DiagramWidth(mm) => {
                if let Some(a) = self.analysis.clone() {
                    let inp = CycleInputs { analysis: &a, display_units: &self.units, unit_prefs: Some(&self.s.unit_prefs), script: &self.s.text };
                    if let Some(s) = crate::cycle::diagram_scale_for_width(&self.s.cycle, &inp, crate::figplot::mm_to_pt(mm)) {
                        self.s.export.diagram_scale = s;
                    }
                }
            }
            Action::None => {}
        }
        if before != (style, self.s.export.clone()) || action != Action::None {
            ctx.request_repaint();
        }
        if w.open {
            self.fig_export = Some(w);
        }
    }

    /// View > Plot style.
    fn plot_style_menu(&mut self, ui: &mut egui::Ui) {
        use crate::plotstyle::{PlotStyle, Preset};
        ui.label(
            egui::RichText::new("Colours, lines, markers and fonts of every plot, on screen and exported; a plot given its own style in its export window keeps it").small().weak(),
        );
        for p in Preset::ALL {
            if ui.radio(self.s.plots.style.preset == p, p.label()).on_hover_text(p.hint()).clicked() {
                let mut st = PlotStyle::preset(p);
                st.dark = self.s.plots.style.dark;
                self.s.plots.apply_style(st, true);
            }
        }
        ui.separator();
        ui.checkbox(&mut self.s.plots.style.dark, "Dark plot background");
        if ui.button("Customize…").on_hover_text("All the style settings, with a preview of the exported figure").clicked() {
            let t = self.current_figure().or_else(|| (!self.s.plots.plots.is_empty()).then_some(crate::export_ui::Target::Plot(self.s.plots.sel)));
            if let Some(t) = t {
                let name = self.figure_name(&t);
                let mut w = crate::export_ui::ExportWindow::new(t, name);
                // the shared style, shown on the current figure
                w.shared = true;
                self.fig_export = Some(w);
            } else {
                self.status = "Add a plot first (Plots tab)".into();
            }
        }
    }

    /// Export menu.
    /// The tables of Export > Tables, as the app shows them.
    fn tables_book(&self) -> Option<crate::tables::Book> {
        let a = self.analysis.clone()?;
        let role = |i: usize| Role::of(&a, i).tag();
        let src = crate::tables::Source {
            a: &a,
            units: &self.units,
            unit_prefs: Some(&self.s.unit_prefs),
            script: &self.s.text,
            init: &self.s.init,
            tables: &self.s.tables,
            opt: &self.s.opt,
            opt_result: self.studies.opt_result.as_ref(),
            opt_vars: &self.studies.opt_units,
            goal: self.studies.goal_result.as_deref(),
            cycle: &self.s.cycle,
            role: &role,
            reports: None,
        };
        Some(crate::tables::collect(&src, self.s.tables_include))
    }

    fn export_tables(&mut self, how: TablesAs) {
        let Some(book) = self.tables_book() else {
            self.status = "Nothing to export yet: solve the model first".into();
            return;
        };
        if book.is_empty() {
            self.status = "No table to export with the groups chosen in Export > Tables to include".into();
            return;
        }
        let stem = self.s.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "results".into());
        let sep = dfcore::locale::detect(&self.s.text);
        let n: usize = book.iter().map(|s| s.tables.len()).sum();
        let dir = self.s.export.dir.clone();
        let dialog = || {
            let d = rfd::FileDialog::new();
            match &dir {
                Some(p) => d.set_directory(p),
                None => d,
            }
        };
        let res: Option<Result<PathBuf, String>> = match how {
            TablesAs::Xlsx => dialog().add_filter("Excel workbook", &["xlsx"]).set_file_name(format!("{stem}_tables.xlsx")).save_file().map(|p| {
                let bytes = crate::tables::book_xlsx(&book)?;
                std::fs::write(&p, bytes).map_err(|e| format!("Cannot write {}: {e}", p.display()))?;
                Ok(p)
            }),
            TablesAs::Csv => dialog().add_filter("CSV", &["csv"]).set_file_name(format!("{stem}_tables.csv")).save_file().map(|p| {
                std::fs::write(&p, crate::tables::book_csv(&book, sep)).map_err(|e| format!("Cannot write {}: {e}", p.display()))?;
                Ok(p)
            }),
            TablesAs::CsvFiles => dialog().set_title("Folder for the CSV files").pick_folder().map(|p| {
                for (name, text) in crate::tables::book_csv_files(&book, sep) {
                    let f = p.join(format!("{stem}_{name}"));
                    std::fs::write(&f, text).map_err(|e| format!("Cannot write {}: {e}", f.display()))?;
                }
                Ok(p)
            }),
        };
        match res {
            Some(Ok(p)) => {
                self.s.export.dir = if p.is_dir() { Some(p.clone()) } else { p.parent().map(|d| d.to_path_buf()) };
                self.status = format!("{n} tables written to {}", p.display());
            }
            Some(Err(e)) => self.status = e,
            None => {}
        }
    }

    /// Everything the report shows, in the current plot style.
    fn report_content(&mut self) -> Option<crate::report::Content> {
        use crate::figplot::{mm_to_pt, render, Lbl, PlotSpec, SeriesSpec};
        let a = self.analysis.clone()?;
        let opts = self.s.report.clone();
        // the units of the report: the display units, or the model units throughout
        let (units, prefs) = if opts.model_units { (crate::units_ui::model_units_map(&a.model), None) } else { (self.units.clone(), Some(&self.s.unit_prefs)) };
        let st = self.s.plots.style.clone();
        let size = (mm_to_pt(st.width_mm), mm_to_pt(st.height_mm));
        let has_cycle = self.s.cycle.comps.iter().any(|c| c.kind != crate::cycle::Kind::Label) && a.solution.is_some();
        let inp = CycleInputs { analysis: &a, display_units: &units, unit_prefs: prefs, script: &self.s.text };
        // computed once, for the tables and the charts
        let reports = if opts.components && has_cycle { crate::components::reports(&self.s.cycle, &inp) } else { Vec::new() };
        let book = {
            let role = |i: usize| Role::of(&a, i).tag();
            let src = crate::tables::Source {
                a: &a,
                units: &units,
                unit_prefs: prefs,
                script: &self.s.text,
                init: &self.s.init,
                tables: &self.s.tables,
                opt: &self.s.opt,
                opt_result: self.studies.opt_result.as_ref(),
                opt_vars: &self.studies.opt_units,
                goal: self.studies.goal_result.as_deref(),
                cycle: &self.s.cycle,
                role: &role,
                reports: Some(&reports),
            };
            crate::tables::collect(&src, opts.include())
        };
        let mut plots = Vec::new();
        if opts.plots {
            let defs = self.s.plots.plots.clone();
            let inp = PlotInputs {
                analysis: &a,
                tables: &self.s.tables,
                studies: &self.studies,
                display_units: &units,
                unit_prefs: prefs,
                script: &self.s.text,
                cycle: Some(&self.s.cycle),
            };
            for def in defs.iter().filter(|d| d.kind != crate::plots::PlotKind::Surface) {
                // each plot in its own style and size, if it has one
                let pst = def.style_or(&st);
                if let Some(spec) = self.plots.spec(def, &inp, pst, false) {
                    plots.push((def.name.clone(), render(&spec, pst, mm_to_pt(pst.width_mm), mm_to_pt(pst.height_mm))));
                }
            }
        }
        let opt_plot = match (&self.studies.opt_result, self.s.report.studies) {
            (Some(r), true) => a.model.var(&self.s.opt.objective).map(|v| {
                let (mu, du) = crate::studies_ui::conv(&a.model, &units, v);
                let pts: Vec<[f64; 2]> = r.history.iter().enumerate().filter(|(_, x)| x.is_finite()).map(|(i, x)| [i as f64 + 1.0, mu.convert(*x, &du)]).collect();
                let mut y = vec![Lbl::Name(format!("best {}", self.s.opt.objective))];
                if !du.symbol.is_empty() && du.symbol != "-" {
                    y = vec![Lbl::Text("best ".into()), Lbl::Name(self.s.opt.objective.clone()), Lbl::Text(" [".into()), Lbl::Unit(du.symbol.clone()), Lbl::Text("]".into())];
                }
                let spec = PlotSpec {
                    x_label: vec![Lbl::Text("evaluation".into())],
                    y_label: y,
                    series: vec![SeriesSpec::line(pts, st.color(0), st.line_pt)],
                    grid: st.grid,
                    ..Default::default()
                };
                render(&spec, &st, size.0, size.1)
            }),
            _ => None,
        };
        let diagram = if opts.cycle && has_cycle { crate::cycle::diagram_figure(&self.s.cycle, &inp, 1.0) } else { None };
        let mut charts = Vec::new();
        if opts.component_charts {
            for r in &reports {
                let figs: Vec<crate::figure::Figure> =
                    r.charts.iter().filter(|c| c.missing.is_empty()).map(|ch| render(&crate::components::chart_spec(ch, &st), &st, size.0, size.1)).collect();
                if !figs.is_empty() {
                    charts.push((r.title.clone(), figs));
                }
            }
        }
        let name = self.s.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string());
        let title = name.or_else(|| (!self.s.cycle.title.trim().is_empty()).then(|| self.s.cycle.title.clone())).unwrap_or_else(|| "DeltaF Studio project".into());
        let status = match &a.solution {
            Some(s) if s.converged => format!("solved, max. residual {:.1e}", s.max_residual),
            Some(_) => "solution NOT converged".into(),
            None => "not solved".into(),
        };
        let shown = if opts.model_units {
            "values in model units".to_string()
        } else {
            let sys = match self.s.unit_prefs.open_system() {
                Some(crate::units_ui::DisplayPreset::SI) => " (SI)",
                Some(crate::units_ui::DisplayPreset::Engineering) => " (Engineering)",
                Some(crate::units_ui::DisplayPreset::Imperial) => " (Imperial)",
                _ => "",
            };
            format!("values in display units{sys}")
        };
        let subtitle = format!("Unit system: {} ({shown})   ·   {} equations, {} variables   ·   {status}", a.model.unit_system.name, a.model.eqs.len(), a.model.vars.len());
        Some(crate::report::Content { title, subtitle, script: self.s.text.clone(), book, plots, opt_plot, diagram, charts })
    }

    /// Export > Report window: page, sections, save.
    fn report_window(&mut self, ctx: &egui::Context) {
        if !self.report_open {
            return;
        }
        let mut open = true;
        let mut save = false;
        egui::Window::new("Export report (PDF)").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            let r = &mut self.s.report;
            egui::Grid::new("report_page").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Paper");
                egui::ComboBox::from_id_salt("report_paper").selected_text(r.paper.label()).show_ui(ui, |ui| {
                    for p in crate::report::Paper::ALL {
                        ui.selectable_value(&mut r.paper, p, p.label());
                    }
                });
                ui.end_row();
                ui.label("Orientation");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut r.landscape, false, "portrait");
                    ui.selectable_value(&mut r.landscape, true, "landscape");
                });
                ui.end_row();
                ui.label("Units");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut r.model_units, false, "display units").on_hover_text("As the app shows them (Units menu)");
                    ui.selectable_value(&mut r.model_units, true, "model units").on_hover_text("The unit system of the model ($UnitSystem), for every value");
                });
                ui.end_row();
            });
            ui.separator();
            ui.label(RichText::new("Sections, in this order").strong());
            ui.checkbox(&mut r.equations, "Equations");
            ui.checkbox(&mut r.initial, "Initial values (guesses and bounds)");
            ui.checkbox(&mut r.results, "Results: variables and arrays");
            ui.checkbox(&mut r.parametric, "Parametric tables");
            ui.checkbox(&mut r.studies, "Goal seek and optimisation");
            ui.checkbox(&mut r.plots, "Plots (in the current plot style)");
            ui.checkbox(&mut r.cycle, "Cycle: flowsheet, KPIs and states");
            ui.checkbox(&mut r.components, "Components: streams and results");
            ui.add_enabled_ui(r.components, |ui| {
                ui.indent("charts", |ui| {
                    ui.checkbox(&mut r.component_charts, "with their charts (T-s, T-Q, energy chain)");
                });
            });
            ui.horizontal(|ui| {
                if ui.small_button("all").clicked() {
                    *r = crate::report::ReportOpts { paper: r.paper, landscape: r.landscape, model_units: r.model_units, ..Default::default() };
                }
                if ui.small_button("none").clicked() {
                    *r = crate::report::ReportOpts {
                        paper: r.paper,
                        landscape: r.landscape,
                        equations: false,
                        initial: false,
                        results: false,
                        parametric: false,
                        studies: false,
                        plots: false,
                        cycle: false,
                        components: false,
                        component_charts: false,
                        model_units: r.model_units,
                    };
                }
            });
            ui.label(
                RichText::new("Values in the units chosen above, with the decimals of View > Numbers. Parametric tables and studies appear once run in this session.")
                    .small()
                    .weak(),
            );
            ui.separator();
            save = ui.add_enabled(self.analysis.is_some(), egui::Button::new(RichText::new("Save PDF…").strong())).clicked();
        });
        if save {
            self.save_report();
        }
        self.report_open = open;
    }

    fn save_report(&mut self) {
        let Some(c) = self.report_content() else {
            self.status = "Nothing to report yet: solve the model first".into();
            return;
        };
        let mut d = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(format!("{}_report.pdf", crate::export_ui::stem(&c.title)));
        if let Some(dir) = &self.s.export.dir {
            d = d.set_directory(dir);
        }
        if let Some(p) = d.save_file() {
            let bytes = crate::report::build(&c, &self.s.report);
            self.status = match std::fs::write(&p, bytes) {
                Ok(()) => {
                    self.s.export.dir = p.parent().map(|d| d.to_path_buf());
                    format!("Report written to {}", p.display())
                }
                Err(e) => format!("Cannot write {}: {e}", p.display()),
            };
        }
    }

    fn export_menu(&mut self, ui: &mut egui::Ui) {
        use crate::figure::Format;
        let cur = self.current_figure();
        let what = match &cur {
            Some(t) => self.figure_name(t),
            None => String::new(),
        };
        ui.label(egui::RichText::new(if cur.is_some() { format!("Figure: {what}") } else { "Open a plot or the cycle diagram to export it".into() }).small().weak());
        ui.add_enabled_ui(cur.is_some(), |ui| {
            if crate::icons::menu_item(ui, "download", "Export figure…", "").on_hover_text("Format, size and style with a preview").clicked() {
                if let Some(t) = cur.clone() {
                    self.fig_export = Some(crate::export_ui::ExportWindow::new(t, what.clone()));
                }
            }
            ui.menu_button("Save figure as", |ui| {
                for f in Format::ALL {
                    if ui.button(f.label()).clicked() {
                        if let Some(t) = cur.clone() {
                            match self.build_figure(&t) {
                                Some(fig) => {
                                    if let Some(m) = crate::export_ui::save(&fig, &what, f, &mut self.s.export) {
                                        self.status = m;
                                    }
                                }
                                None => self.status = "Nothing to export yet: solve the model first".into(),
                            }
                        }
                    }
                }
            });
            if crate::icons::menu_item(ui, "copy", "Copy figure", "").on_hover_text(crate::export_ui::COPY_HINT).clicked() {
                if let Some(t) = cur.clone() {
                    self.copy_figure(t, true, &ui.ctx().clone());
                }
            }
            if crate::clipboard::VECTOR && crate::icons::menu_item(ui, "image", "Copy figure as image", "").clicked() {
                if let Some(t) = cur.clone() {
                    self.copy_figure(t, false, &ui.ctx().clone());
                }
            }
        });
        ui.separator();
        if crate::icons::menu_item(ui, "report", "Report (PDF)…", "").on_hover_text("Equations, results, tables, studies, plots, cycle and components in one PDF").clicked() {
            self.report_open = true;
        }
        ui.separator();
        ui.label(egui::RichText::new("All tables, in display units and decimals").small().weak());
        ui.add_enabled_ui(self.analysis.is_some(), |ui| {
            if crate::icons::menu_item(ui, "table", "Tables as Excel (XLSX)…", "")
                .on_hover_text("One sheet per group: variables, parametric, optimisation, cycle, components")
                .clicked()
            {
                self.export_tables(TablesAs::Xlsx);
            }
            if crate::icons::menu_item(ui, "table", "Tables as CSV…", "").on_hover_text("Every table in one file, one after the other").clicked() {
                self.export_tables(TablesAs::Csv);
            }
            if crate::icons::menu_item(ui, "table", "Tables as CSV, one file each…", "").on_hover_text("One CSV file per table in a folder").clicked() {
                self.export_tables(TablesAs::CsvFiles);
            }
            ui.menu_button("Tables to include", |ui| {
                let inc = &mut self.s.tables_include;
                ui.checkbox(&mut inc.variables, "Variables and arrays");
                ui.checkbox(&mut inc.initial, "Initial values (guesses and bounds)");
                ui.checkbox(&mut inc.parametric, "Parametric tables");
                ui.checkbox(&mut inc.studies, "Goal seek and optimisation");
                ui.checkbox(&mut inc.cycle, "Cycle KPIs and states");
                ui.checkbox(&mut inc.components, "Component results");
            });
            let sep = dfcore::locale::detect(&self.s.text);
            ui.label(
                egui::RichText::new(match sep {
                    Separators::Comma => "CSV: decimal comma, ';' between values (as the equations)",
                    Separators::Point => "CSV: decimal point, ',' between values (as the equations)",
                })
                .small()
                .weak(),
            );
        });
        ui.separator();
        let plot = if self.tab == Tab::Plots { self.s.plots.plots.get(self.s.plots.sel).cloned() } else { None };
        ui.add_enabled_ui(plot.is_some(), |ui| {
            ui.menu_button("Python script (matplotlib)", |ui| {
                let Some(def) = plot.clone() else { return };
                let Some(a) = self.analysis.clone() else { return };
                let inp = PlotInputs {
                    analysis: &a,
                    tables: &self.s.tables,
                    studies: &self.studies,
                    display_units: &self.units,
                    unit_prefs: Some(&self.s.unit_prefs),
                    script: &self.s.text,
                    cycle: Some(&self.s.cycle),
                };
                if ui.button("Save…").on_hover_text("Self-contained matplotlib script with the data embedded").clicked() {
                    let code = self.plots.python(&def, &inp, def.style_or(&self.s.plots.style));
                    if let Some(p) = rfd::FileDialog::new().add_filter("Python", &["py"]).set_file_name(format!("{}.py", crate::export_ui::stem(&def.name))).save_file() {
                        self.status = match std::fs::write(&p, code) {
                            Ok(()) => format!("Saved {}", p.display()),
                            Err(e) => format!("Could not save: {e}"),
                        };
                    }
                }
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(self.plots.python(&def, &inp, def.style_or(&self.s.plots.style)));
                    self.status = "Python script copied to the clipboard".into();
                }
            });
        });
    }

    /// File > Export simplified script: the text, with Copy and Save.
    fn export_window(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut refresh = false;
        let Some(ex) = &self.export else { return };
        let text = ex.text.clone();
        let n_lim = ex.limitations.len();
        egui::Window::new("Export simplified script").open(&mut open).default_size([760.0, 560.0]).show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "One equation per line, numbers in the model unit system, units as comments, and fluid names chosen by the property model \
                     (formula for the ideal gas, full name for the real fluid). Whatever has no equivalent is marked NOT TRANSLATED on its line and listed at the top.",
                )
                .small()
                .weak(),
            );
            ui.horizontal(|ui| {
                if ui.button("Copy to clipboard").clicked() {
                    ui.ctx().copy_text(text.clone());
                    self.status = "Simplified script copied to the clipboard".into();
                }
                if ui.button("Save as…").clicked() {
                    let stem = self.s.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "model".into());
                    if let Some(p) = rfd::FileDialog::new().add_filter("Text", &["txt"]).set_file_name(format!("{stem}_simplified.txt")).save_file() {
                        let body = if cfg!(windows) { text.replace('\n', "\r\n") } else { text.clone() };
                        self.status = match std::fs::write(&p, body) {
                            Ok(()) => format!("Saved {}", p.display()),
                            Err(e) => format!("Cannot save {}: {e}", p.display()),
                        };
                    }
                }
                if ui.button("Refresh").on_hover_text("Export the current equations again").clicked() {
                    refresh = true;
                }
                if n_lim == 0 {
                    ui.label(RichText::new("Everything was translated").color(egui::Color32::from_rgb(0, 158, 115)));
                } else {
                    ui.label(RichText::new(format!("{n_lim} item(s) not translated: see the list at the top")).color(egui::Color32::from_rgb(213, 94, 0)));
                }
            });
            ui.separator();
            egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                let mut t = text.as_str();
                ui.add(egui::TextEdit::multiline(&mut t).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).code_editor());
            });
        });
        if refresh {
            self.export = Some(dfcore::ees_export::export(&self.s.text, &self.s.unit_system));
        }
        if !open {
            self.export = None;
        }
    }

    fn files_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_files;
        egui::Window::new("Project files").open(&mut open).default_size([520.0, 300.0]).show(ctx, |ui| {
            ui.label(RichText::new("Attached files are stored inside the .df project (data tables, images, references) and travel with it to other computers.").small().weak());
            ui.horizontal(|ui| {
                if ui.button("Add files…").clicked() {
                    if let Some(ps) = rfd::FileDialog::new().pick_files() {
                        for p in ps {
                            match std::fs::read(&p) {
                                Ok(data) => {
                                    let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                                    self.files.retain(|f| f.name != name);
                                    self.files.push(Artifact { name, data });
                                }
                                Err(e) => self.status = format!("Cannot read {}: {e}", p.display()),
                            }
                        }
                    }
                }
                ui.label(format!("{} file(s), {}", self.files.len(), human_size(self.files.iter().map(|f| f.data.len()).sum())));
            });
            ui.separator();
            let mut remove = None;
            egui::Grid::new("files").striped(true).num_columns(3).show(ui, |ui| {
                for (i, f) in self.files.iter().enumerate() {
                    ui.label(&f.name);
                    ui.label(human_size(f.data.len()));
                    ui.horizontal(|ui| {
                        if ui.small_button("extract…").clicked() {
                            if let Some(p) = rfd::FileDialog::new().set_file_name(&f.name).save_file() {
                                self.status = match std::fs::write(&p, &f.data) {
                                    Ok(()) => format!("Extracted {}", p.display()),
                                    Err(e) => format!("Cannot write {}: {e}", p.display()),
                                };
                            }
                        }
                        if ui.small_button("remove").clicked() {
                            remove = Some(i);
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                self.files.remove(i);
            }
        });
        self.show_files = open;
    }

    // ------------------------------------------------------------ units
    /// (value in display unit, unit symbol) for variable `i`.
    fn display(&self, a: &Analysis, i: usize, x: f64) -> (f64, String) {
        display_in(&self.units, a, i, x)
    }

    /// Recompute the display unit of every variable when the model or the
    /// unit choices changed.
    fn refresh_units(&mut self) {
        if let Some((a, prefs, per_var)) = &self.units_src {
            let same_model = match (a, &self.analysis) {
                (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                (None, None) => true,
                _ => false,
            };
            if same_model && *prefs == self.s.unit_prefs && *per_var == self.s.display_units {
                return;
            }
        }
        self.units = match &self.analysis {
            Some(a) => effective_units(&a.model, &self.s.display_units, &self.s.unit_prefs),
            None => self.s.display_units.clone(),
        };
        self.units_rev += 1;
        self.units_src = Some((self.analysis.clone(), self.s.unit_prefs.clone(), self.s.display_units.clone()));
        if let Some(a) = &self.analysis {
            for t in &mut self.s.tables {
                t.follow_units(a, &self.units);
            }
        }
    }

    fn focus_id(&self, a: &Analysis) -> Option<u32> {
        self.focus.as_ref().and_then(|n| a.model.var(n))
    }

    /// Lines of the script that mention the focused variable.
    fn focus_hl(&self, a: &Analysis) -> Option<Focus> {
        let v = self.focus_id(a)?;
        let vi = &a.model.vars[v as usize];
        let bytes = self.s.text.as_bytes();
        let line_of = |b: usize, from: u32, start: usize| from + bytes[start.min(bytes.len())..b.min(bytes.len())].iter().filter(|c| **c == b'\n').count() as u32;
        let mut lines = std::collections::HashSet::new();
        lines.insert(vi.line);
        for eq in &a.model.eqs {
            if eq.vars.contains(&v) {
                let last = line_of(eq.span.end, eq.span.line, eq.span.start);
                lines.extend(eq.span.line..=last);
            }
        }
        Some(Focus { base: vi.base.clone(), index: if vi.index.len() == 1 { Some(vi.index[0]) } else { None }, lines })
    }

    /// Focus a variable (or clear the focus).
    fn set_focus(&mut self, a: &Analysis, v: Option<u32>) {
        self.focus = v.map(|v| a.model.vars[v as usize].name.clone());
    }

    /// Apply a display preset to every quantity. Per-variable and
    /// per-quantity choices are reset, except dimensionless ones (%).
    fn apply_preset(&mut self, p: DisplayPreset) {
        self.s.unit_prefs.set_preset(p);
        self.s.display_units.retain(|_, u| parse_unit(u).is_ok_and(|x| x.dim.is_none()));
    }

    /// Choose the display unit of a quantity (`None`: back to the preset's).
    /// Every variable of that quantity follows, also those with a unit of
    /// their own.
    fn set_quantity_unit(&mut self, key: &str, dim: dfcore::units::Dim, unit: Option<String>) {
        match unit {
            Some(u) => self.s.unit_prefs.quantities.insert(key.to_string(), u),
            None => self.s.unit_prefs.quantities.remove(key),
        };
        // the per-variable units of that quantity only: a choice for
        // temperature differences leaves absolute temperatures alone
        match QUANTITIES.iter().find(|q| q.key == key) {
            Some(q) => self.s.display_units.retain(|_, u| !unit_fits(q, u)),
            None => self.s.display_units.retain(|_, u| parse_unit(u).map_or(true, |x| x.dim != dim)),
        }
    }

    fn reset_display_units(&mut self) {
        self.s.display_units.clear();
        self.s.unit_prefs = default_unit_prefs();
    }

    /// *Units > Units per quantity*: one submenu per quantity.
    fn quantity_units_menu(&mut self, ui: &mut egui::Ui) {
        let a = self.analysis.clone();
        let model_us = a.as_ref().map(|a| a.model.unit_system.clone()).unwrap_or_else(|| self.s.unit_system.clone());
        // number of variables of each quantity in the model
        let mut count: HashMap<(dfcore::units::Dim, Kind), usize> = HashMap::new();
        if let Some(a) = &a {
            for i in 0..a.model.vars.len() {
                if let Some(d) = a.model.var_dim(i as u32) {
                    *count.entry((d, var_kind(&a.model, i, d))).or_default() += 1;
                }
            }
        }
        ui.label(RichText::new("Applies to every variable of the quantity; a preset resets these.").small().weak());
        let mut change: Option<(String, dfcore::units::Dim, Option<String>)> = None;
        for q in QUANTITIES {
            let n = count.get(&(q.dim, q.kind)).copied().unwrap_or(0);
            let chosen = self.s.unit_prefs.chosen(q).map(str::to_string);
            let current = self.s.unit_prefs.unit_for(q.dim, q.kind, &model_us);
            let shown = current.clone().unwrap_or_else(|| "script".into());
            let mut title = format!("{}: {shown}", q.label);
            if n > 0 {
                title.push_str(&format!("  ({n})"));
            }
            let text = if chosen.is_some() {
                RichText::new(title).strong()
            } else if n == 0 {
                RichText::new(title).weak()
            } else {
                RichText::new(title)
            };
            let r = ui.menu_button(text, |ui| {
                let preset = match self.s.unit_prefs.preset_unit(q, &model_us) {
                    Some(u) => format!("Preset ({u})"),
                    None => "As in the script".into(),
                };
                if ui.radio(chosen.is_none(), preset).clicked() {
                    change = Some((q.key.to_string(), q.dim, None));
                }
                ui.separator();
                for o in choices_of(q.dim, q.kind) {
                    if ui.radio(chosen.as_deref() == Some(o), o).clicked() {
                        change = Some((q.key.to_string(), q.dim, Some(o.to_string())));
                    }
                }
                if !q.note.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(q.note).small().weak());
                }
            });
            if !q.note.is_empty() {
                r.response.on_hover_text(q.note);
            }
        }
        // quantities with custom units (EUR, EUR/yr, ...) found in the model
        if let Some(a) = &a {
            let mut customs: Vec<(dfcore::units::Dim, usize)> = count.iter().filter(|((d, _), _)| d.has_custom()).map(|((d, _), n)| (*d, *n)).collect();
            customs.sort_by_key(|(d, _)| d.to_string());
            if !customs.is_empty() {
                ui.separator();
                ui.label(RichText::new("Custom units").small().weak());
            }
            for (dim, n) in customs {
                let key = custom_key(dim);
                let chosen = self.s.unit_prefs.unit_for(dim, Kind::Plain, &model_us);
                let title = format!("{}: {}  ({n})", dim, chosen.clone().unwrap_or_else(|| "script".into()));
                let text = if chosen.is_some() { RichText::new(title).strong() } else { RichText::new(title) };
                ui.menu_button(text, |ui| {
                    if ui.radio(chosen.is_none(), "As in the script").clicked() {
                        change = Some((key.clone(), dim, None));
                    }
                    ui.separator();
                    for o in choices_for(&a.model, dim) {
                        if ui.radio(chosen.as_deref() == Some(o.as_str()), &o).clicked() {
                            change = Some((key.clone(), dim, Some(o)));
                        }
                    }
                });
            }
        }
        if let Some((k, d, u)) = change {
            self.set_quantity_unit(&k, d, u);
        }
        let n_var = self.s.display_units.len();
        if n_var > 0 {
            ui.separator();
            if crate::icons::menu_item(ui, "reset", &format!("Clear per-variable units ({n_var})"), "")
                .on_hover_text("Units set for single variables in the Variables panel; without them each variable follows its quantity")
                .clicked()
            {
                self.s.display_units.clear();
            }
        }
    }

    fn unit_combo(&mut self, ui: &mut egui::Ui, a: &Analysis, i: usize, current: &str) {
        self.unit_combo_in(ui, a, i, current, "");
    }

    fn unit_combo_in(&mut self, ui: &mut egui::Ui, a: &Analysis, i: usize, current: &str, salt: &str) {
        let Some(dim) = a.model.var_dim(i as u32) else {
            crate::varname::line_label(ui, &[crate::varname::Seg::Unit(current)], RichText::new(current), None);
            return;
        };
        let mut opts = choices_for_var(&a.model, i, dim);
        if !opts.iter().any(|o| o == current) && !current.is_empty() {
            opts.insert(0, current.to_string());
        }
        if opts.len() <= 1 {
            crate::varname::line_label(ui, &[crate::varname::Seg::Unit(current)], RichText::new(current), None);
            return;
        }
        let mut sel = current.to_string();
        egui::ComboBox::from_id_salt(("unit", i, salt)).selected_text(crate::varname::unit_text(ui, current)).width(90.0).show_ui(ui, |ui| {
            for o in &opts {
                ui.selectable_value(&mut sel, o.clone(), o);
            }
        });
        if sel != current {
            self.s.display_units.insert(a.model.vars[i].name.clone(), sel);
        }
    }

    // ------------------------------------------------------------ panels
    fn variables_panel(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.analysis.clone() else {
            ui.label("Analysing…");
            return;
        };
        let st = &a.plan.structure;
        let dark = ui.visuals().dark_mode;
        ui.horizontal_wrapped(|ui| {
            let chip = |ui: &mut egui::Ui, s: VarStatus, label: &str, n: usize| {
                dot(ui, status_color(s, dark));
                ui.label(RichText::new(format!("{label} {n}")).color(status_color(s, dark)));
            };
            chip(ui, VarStatus::Determined, "determined", st.count(VarStatus::Determined));
            chip(ui, VarStatus::UnderDetermined, "pending", st.count(VarStatus::UnderDetermined));
            chip(ui, VarStatus::OverDetermined, "over-specified", st.count(VarStatus::OverDetermined));
        });
        ui.label(format!("{} equations · {} variables · {} degree(s) of freedom open", a.model.eqs.len(), a.model.vars.len(), st.dof));
        let roles: Vec<Role> = (0..a.model.vars.len()).map(|i| Role::of(&a, i)).collect();
        let n_in = roles.iter().filter(|r| **r == Role::Input).count();
        let n_calc = roles.iter().filter(|r| **r == Role::Calculated).count();
        let n_bad = roles.iter().filter(|r| matches!(r, Role::Pending | Role::Over)).count();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.role_filter, RoleFilter::All, "All");
            ui.selectable_value(&mut self.role_filter, RoleFilter::Inputs, format!("Inputs {n_in}"))
                .on_hover_text("Set directly by a constant in the script (x = 5 [bar]) or fixed by a study");
            ui.selectable_value(&mut self.role_filter, RoleFilter::Calculated, format!("Calculated {n_calc}")).on_hover_text("Computed from the equations");
            ui.selectable_value(&mut self.role_filter, RoleFilter::Problems, format!("Pending/over {n_bad}"))
                .on_hover_text("Not determined (open degrees of freedom) or over-specified");
        });
        ui.horizontal(|ui| {
            ui.label("Filter");
            ui.text_edit_singleline(&mut self.var_filter);
        });
        ui.horizontal(|ui| {
            ui.label("Display units");
            egui::ComboBox::from_id_salt("preset").selected_text("apply preset…").show_ui(ui, |ui| {
                for p in DisplayPreset::ALL {
                    if ui.selectable_label(false, p.label()).clicked() {
                        self.apply_preset(p);
                    }
                }
                if ui.selectable_label(false, "Reset to script units").clicked() {
                    self.reset_display_units();
                }
            });
        });
        ui.separator();
        // pending first, then over, then the rest
        let rank = |i: usize| match a.plan.structure.var_status[i] {
            VarStatus::UnderDetermined => 0,
            VarStatus::OverDetermined => 1,
            _ => 2,
        };
        let rows = self.var_rows(&a, "vars_side", &self.var_filter, self.role_filter, rank);
        self.var_table(ui, &a, &rows, "vars_side");
    }

    /// Rows of the table `salt`: the variables with `filter` in their name
    /// and a role in `roles`, by `rank` and then by name.
    fn var_rows(&self, a: &Arc<Analysis>, salt: &'static str, filter: &str, roles: RoleFilter, rank: impl Fn(usize) -> u8) -> Rc<VarRows> {
        let filter = filter.to_lowercase();
        let decimals = crate::numfmt::decimals();
        if let Some(r) = self.var_rows.get(salt) {
            if r.of.as_ptr() == Arc::as_ptr(a) && r.units_rev == self.units_rev && r.decimals == decimals && r.filter == filter && r.roles == roles {
                return r.clone();
            }
        }
        let keep = |i: usize| match roles {
            RoleFilter::All => true,
            RoleFilter::Inputs => Role::of(a, i) == Role::Input,
            RoleFilter::Calculated => Role::of(a, i) == Role::Calculated,
            RoleFilter::Problems => matches!(Role::of(a, i), Role::Pending | Role::Over),
        };
        let mut idx: Vec<usize> = (0..a.model.vars.len()).filter(|&i| (filter.is_empty() || a.model.vars[i].name.contains(&filter)) && keep(i)).collect();
        idx.sort_by_cached_key(|&i| (rank(i), natkey(&a.model.vars[i].name)));
        // values in display units, aligned on the decimal point
        let (vals, units): (Vec<String>, Vec<String>) = idx
            .iter()
            .map(|&i| match &a.solution {
                Some(sol) if sol.known[i] => {
                    let (d, u) = self.display(a, i, sol.x[i]);
                    (crate::numfmt::fmt(d), u)
                }
                _ => ("—".to_string(), self.display(a, i, 0.0).1),
            })
            .unzip();
        let vals = crate::numfmt::align(&vals);
        Rc::new(VarRows { of: Arc::downgrade(a), units_rev: self.units_rev, decimals, filter, roles, idx, vals, units })
    }

    fn var_table(&mut self, ui: &mut egui::Ui, a: &Arc<Analysis>, rows: &Rc<VarRows>, salt: &'static str) {
        self.var_rows.insert(salt, rows.clone());
        let VarRows { idx, vals, units, .. } = &**rows;
        let dark = ui.visuals().dark_mode;
        let st = &a.plan.structure;
        let mut jump: Option<u32> = None;
        let mut pick: Option<Option<u32>> = None;
        let focus = self.focus_id(a);
        // View > Variable names > Show raw names too: a column with the name as written
        let both = crate::varname::both();
        ui.push_id(salt, |ui| {
            let mut tb = TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::exact(14.0))
                .column(Column::exact(48.0))
                .column(Column::initial(130.0).at_least(60.0).clip(true));
            if both {
                tb = tb.column(Column::initial(110.0).at_least(50.0).clip(true));
            }
            tb.column(Column::initial(120.0).at_least(60.0))
                .column(Column::remainder().at_least(70.0))
                .header(20.0, |mut h| {
                    h.col(|_| {});
                    h.col(|ui| {
                        ui.strong("Role").on_hover_text("input: set by a constant or a study · calc: computed by the equations");
                    });
                    h.col(|ui| {
                        ui.strong("Variable");
                    });
                    if both {
                        h.col(|ui| {
                            ui.strong("Raw name").on_hover_text("The name as written in the script");
                        });
                    }
                    h.col(|ui| {
                        ui.strong("Value");
                    });
                    h.col(|ui| {
                        ui.strong("Unit");
                    });
                })
                .body(|body| {
                    body.rows(22.0, idx.len(), |mut row| {
                        let r = row.index();
                        let i = idx[r];
                        let v = &a.model.vars[i];
                        let s = st.var_status[i];
                        row.col(|ui| {
                            dot(ui, status_color(s, dark)).on_hover_text(format!("{s:?}"));
                        });
                        let role = Role::of(a, i);
                        row.col(|ui| {
                            let t = RichText::new(role.tag()).small();
                            ui.label(match role {
                                Role::Input => t.strong(),
                                Role::Calculated => t.weak(),
                                _ => t.color(status_color(s, dark)),
                            });
                        });
                        row.col(|ui| {
                            let sel = focus == Some(i as u32);
                            if crate::varname::selectable(ui, sel, &v.display, RichText::new(&v.display).monospace())
                                .on_hover_text(format!("line {} · {:?}\nclick: highlight its equations and study its dependencies (click again to clear)", v.line, s))
                                .clicked()
                            {
                                pick = Some(if sel { None } else { Some(i as u32) });
                                if !sel {
                                    jump = Some(crate::deps::def_line(a, i as u32));
                                }
                            }
                        });
                        if both {
                            row.col(|ui| {
                                ui.label(RichText::new(&v.display).monospace().weak());
                            });
                        }
                        row.col(|ui| {
                            ui.label(RichText::new(&vals[r]).monospace());
                        });
                        row.col(|ui| {
                            self.unit_combo(ui, a, i, &units[r]);
                        });
                    });
                });
        });
        if let Some(p) = pick {
            self.set_focus(a, p);
            self.tab = Tab::Equations;
        }
        if let Some(l) = jump {
            if self.eq_view == EqView::Editor {
                self.editor.jump_to_line = Some(l);
            }
        }
    }

    /// Equations > Initial values: the value each variable starts from in
    /// Newton's method, and optional guesses and bounds, like EES's
    /// Variable Information.
    fn initial_values_view(&mut self, ui: &mut egui::Ui) {
        use dfcore::solver::StartSource;
        let Some(a) = self.analysis.clone() else {
            ui.label("Analysing…");
            return;
        };
        let m = &a.model;
        let st = &a.plan.structure;
        ui.label(
            RichText::new(
                "Empty cells are automatic. Newton's method starts each variable from its guess, else from the last solution, \
                 else from an automatic value (25 °C for temperatures, 1 bar for pressures, 0.5 for qualities, 1 otherwise). \
                 Bounds marked auto come from property-function inputs (temperature above 0 K, pressure above 0, quality 0 to 1): \
                 a valid state always lies inside them.",
            )
            .weak(),
        );
        // variables solved iteratively (the only ones whose start value matters)
        let iterative = |i: usize| -> bool {
            st.var_block[i]
                .map(|b| match a.solution.as_ref().and_then(|s| s.blocks.get(b as usize)) {
                    Some(r) => !r.explicit,
                    None => st.blocks[b as usize].eqs.len() > 1,
                })
                .unwrap_or(false)
        };
        let f = self.init_filter.to_lowercase();
        let mut idx: Vec<usize> = (0..m.vars.len())
            .filter(|&i| {
                let v = &m.vars[i];
                (f.is_empty() || v.name.contains(&f)) && (self.init_all || iterative(i) || self.s.init.contains_key(&v.name))
            })
            .collect();
        idx.sort_by_cached_key(|&i| natkey(&m.vars[i].name));
        let mut status: Option<String> = None;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Filter");
            ui.text_edit_singleline(&mut self.init_filter);
            ui.checkbox(&mut self.init_all, "All variables").on_hover_text("Off: only variables solved iteratively (in Newton blocks) and those with a guess or bounds set here");
            if ui.button("Use last solution as guesses").on_hover_text("Set the guess of every variable listed to its current value").clicked() {
                if let Some(sol) = &a.solution {
                    for &i in &idx {
                        if sol.known[i] && sol.x[i].is_finite() {
                            let (d, u) = self.display(&a, i, sol.x[i]);
                            let e = self.s.init.entry(m.vars[i].name.clone()).or_default();
                            set_unit(e, &u);
                            e.guess = Some(d);
                        }
                    }
                    changed = true;
                    status = Some("Guesses set from the last solution".into());
                }
            }
            if ui.button("Clear guesses").clicked() {
                self.s.init.values_mut().for_each(|e| e.guess = None);
                changed = true;
            }
            if ui.button("Clear bounds").clicked() {
                self.s.init.values_mut().for_each(|e| {
                    e.lower = None;
                    e.upper = None;
                });
                changed = true;
            }
        });
        ui.separator();
        if idx.is_empty() {
            ui.label("No variable is solved iteratively: every equation is evaluated directly, so no starting values are needed. Tick \"All variables\" to set guesses or bounds anyway.");
        }
        let mut edit = self.init_edit.take();
        // (variable, column 0 guess / 1 lower / 2 upper, new value, display unit)
        let mut commits: Vec<(String, u8, Option<f64>, String)> = Vec::new();
        let mut unit_change: Option<(usize, String)> = None;
        let init = self.s.init.clone();
        let du = self.units.clone();
        ui.push_id("init_values", |ui| {
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::initial(130.0).at_least(60.0).clip(true))
                .column(Column::initial(130.0).at_least(80.0))
                .column(Column::initial(100.0).at_least(60.0))
                .column(Column::initial(100.0).at_least(60.0))
                .column(Column::initial(100.0).at_least(60.0))
                .column(Column::initial(100.0).at_least(60.0))
                .column(Column::remainder().at_least(80.0))
                .header(20.0, |mut h| {
                    for (t, tip) in [
                        ("Variable", ""),
                        ("Start", "Value the last solve started from: guess, last solution or automatic"),
                        ("Guess", "Starting value (empty: last solution, else automatic)"),
                        ("Lower", "Lower bound (empty: none, or automatic)"),
                        ("Upper", "Upper bound (empty: none, or automatic)"),
                        ("Unit", "Unit of the start, guess, bounds and solution"),
                        ("Solution", ""),
                    ] {
                        h.col(|ui| {
                            let r = ui.strong(t);
                            if !tip.is_empty() {
                                r.on_hover_text(tip);
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(24.0, idx.len(), |mut row| {
                        let i = idx[row.index()];
                        let v = &m.vars[i];
                        let (_, unit) = display_in(&du, &a, i, 0.0);
                        let shown = |x: f64| display_in(&du, &a, i, x).0;
                        let ent = init.get(&v.name);
                        let in_unit = |x: f64, e: &InitEntry| convert_sym(x, &e.unit, &unit);
                        row.col(|ui| {
                            crate::varname::label(ui, &v.display, RichText::new(&v.display).monospace(), None);
                        });
                        row.col(|ui| {
                            if let (Some(x), Some(src)) = (a.start.get(i), a.start_src.get(i)) {
                                let tag = match src {
                                    StartSource::Guess => "guess",
                                    StartSource::Previous => "last",
                                    StartSource::Automatic => "auto",
                                };
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(fmt_num(shown(*x))).monospace());
                                    ui.label(RichText::new(tag).small().weak());
                                });
                            }
                        });
                        let script_guess = m.guesses.get(&(i as u32)).filter(|_| ent.and_then(|e| e.guess).is_none());
                        let (lo, hi) = m.bounds.get(&(i as u32)).copied().unwrap_or((f64::NEG_INFINITY, f64::INFINITY));
                        let auto = m.auto_bounds.contains(&(i as u32));
                        let bhint = |b: f64| -> String {
                            if !b.is_finite() {
                                return String::new();
                            }
                            format!("{} ({})", fmt_num(shown(b)), if auto { "auto" } else { "$Bounds" })
                        };
                        let cells: [(Option<f64>, String); 3] = [
                            (ent.and_then(|e| e.guess.map(|g| in_unit(g, e))), script_guess.map(|g| format!("{} ($Guess)", fmt_num(shown(*g)))).unwrap_or_default()),
                            (ent.and_then(|e| e.lower.map(|g| in_unit(g, e))), if ent.and_then(|e| e.lower).is_none() { bhint(lo) } else { String::new() }),
                            (ent.and_then(|e| e.upper.map(|g| in_unit(g, e))), if ent.and_then(|e| e.upper).is_none() { bhint(hi) } else { String::new() }),
                        ];
                        for (col, (val, hint)) in cells.into_iter().enumerate() {
                            let col = col as u8;
                            row.col(|ui| {
                                let mine = edit.as_ref().is_some_and(|(n, c, _)| *n == v.name && *c == col);
                                let mut buf = if mine { edit.as_ref().unwrap().2.clone() } else { val.map(fmt_num).unwrap_or_default() };
                                let r = ui.add(egui::TextEdit::singleline(&mut buf).hint_text(hint).desired_width(f32::INFINITY));
                                if r.has_focus() {
                                    edit = Some((v.name.clone(), col, buf.clone()));
                                }
                                if r.lost_focus() {
                                    let t = buf.trim().replace(',', ".");
                                    let new = if t.is_empty() { Some(None) } else { t.parse::<f64>().ok().map(Some) };
                                    if let Some(new) = new {
                                        if new != val {
                                            commits.push((v.name.clone(), col, new, unit.clone()));
                                        }
                                    }
                                    edit = None;
                                }
                            });
                        }
                        row.col(|ui| {
                            let before = unit.clone();
                            let mut sel = before.clone();
                            if let Some(dim) = m.var_dim(i as u32) {
                                let mut opts = choices_for_var(m, i, dim);
                                if !opts.iter().any(|o| *o == before) && !before.is_empty() {
                                    opts.insert(0, before.clone());
                                }
                                if opts.len() > 1 {
                                    egui::ComboBox::from_id_salt(("init_unit", i)).selected_text(crate::varname::unit_text(ui, &before)).width(90.0).show_ui(ui, |ui| {
                                        for o in &opts {
                                            ui.selectable_value(&mut sel, o.clone(), o);
                                        }
                                    });
                                } else {
                                    ui.label(&before);
                                }
                            } else {
                                ui.label(&before);
                            }
                            if sel != before {
                                unit_change = Some((i, sel));
                            }
                        });
                        row.col(|ui| {
                            let t = match &a.solution {
                                Some(sol) if sol.known[i] => fmt_num(shown(sol.x[i])),
                                _ => "—".into(),
                            };
                            ui.label(RichText::new(t).monospace());
                        });
                    });
                });
        });
        self.init_edit = edit;
        if let Some((i, u)) = unit_change {
            self.s.display_units.insert(m.vars[i].name.clone(), u);
        }
        for (name, col, val, unit) in commits {
            let e = self.s.init.entry(name.clone()).or_default();
            set_unit(e, &unit);
            match col {
                0 => e.guess = val,
                1 => e.lower = val,
                _ => e.upper = val,
            }
            if e.is_empty() {
                self.s.init.remove(&name);
            }
            changed = true;
        }
        if changed {
            self.s.init.retain(|_, e| !e.is_empty());
            self.submit(self.s.live_solve);
        }
        if let Some(s) = status {
            self.status = s;
        }
    }

    fn solution_tab(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.analysis.clone() else {
            return;
        };
        let Some(sol) = &a.solution else {
            ui.label("No solution yet — press Solve (F2) or enable live solve.");
            return;
        };
        let col = if sol.converged { Color32::from_rgb(80, 170, 90) } else { Color32::from_rgb(220, 120, 40) };
        ui.label(RichText::new(&sol.message).color(col).strong());
        ui.label(format!(
            "{} blocks ({} explicit, largest {}), {:.2} ms solve, {:.2} ms compile",
            sol.blocks.len(),
            sol.blocks.iter().filter(|b| b.explicit).count(),
            sol.blocks.iter().map(|b| b.size).max().unwrap_or(0),
            sol.elapsed_ms,
            a.compile_ms
        ));
        for l in &a.control_log {
            ui.label(RichText::new(format!("Control loops: {l}")).weak());
        }
        ui.horizontal(|ui| {
            ui.label("Filter");
            ui.text_edit_singleline(&mut self.sol_filter);
            if ui.button("Copy table (TSV)").clicked() {
                let mut s = String::from("variable\tvalue\tunit\n");
                for (i, v) in a.model.vars.iter().enumerate() {
                    let (d, u) = self.display(&a, i, sol.x[i]);
                    s += &format!("{}\t{}\t{}\n", v.display, d, u);
                }
                ui.ctx().copy_text(s);
                self.status = "Solution copied to clipboard".into();
            }
        });
        ui.separator();
        let rows = self.var_rows(&a, "vars_solution", &self.sol_filter, RoleFilter::All, |_| 0);
        self.var_table(ui, &a, &rows, "vars_solution");
    }

    /// Value `x` of variable `i` in the unit of the column it is shown in
    /// (that of the first element of its array).
    fn in_column(&self, a: &Analysis, i: usize, x: f64, unit: &str) -> f64 {
        let (x, u) = self.display(a, i, x);
        crate::studies_ui::to_shared(&a.model, x, &u, unit)
    }

    /// Contents of the arrays table.
    fn array_rows(&self, a: &Arc<Analysis>) -> Rc<ArrayRows> {
        let decimals = crate::numfmt::decimals();
        if let Some(r) = &self.array_rows {
            if r.of.as_ptr() == Arc::as_ptr(a) && r.units_rev == self.units_rev && r.decimals == decimals {
                return r.clone();
            }
        }
        let m = &a.model;
        let mut bases: Vec<String> = Vec::new();
        let mut cell: HashMap<(String, i64), usize> = HashMap::new();
        let mut idxs: Vec<i64> = Vec::new();
        for (i, v) in m.vars.iter().enumerate() {
            if v.index.len() == 1 {
                if !bases.contains(&v.base) {
                    bases.push(v.base.clone());
                }
                cell.insert((v.base.clone(), v.index[0]), i);
                idxs.push(v.index[0]);
            }
        }
        idxs.sort_unstable();
        idxs.dedup();
        let disp: HashMap<String, String> = m.vars.iter().filter(|v| v.index.len() == 1).map(|v| (v.base.clone(), v.display.split('[').next().unwrap_or("").to_string())).collect();
        let heads = bases
            .iter()
            .map(|b| {
                // unit of the first element
                let unit = idxs.iter().find_map(|k| cell.get(&(b.clone(), *k))).map(|&i| self.display(a, i, 0.0).1).unwrap_or_default();
                (disp[b].clone(), unit)
            })
            .collect::<Vec<(String, String)>>();
        // each column in the unit of its heading, aligned on the decimal point
        // (empty where an array has no such index)
        let cols: Vec<Vec<String>> = bases
            .iter()
            .zip(&heads)
            .map(|(b, (_, unit))| {
                let c: Vec<String> = idxs
                    .iter()
                    .map(|k| match (cell.get(&(b.clone(), *k)), &a.solution) {
                        (Some(&i), Some(sol)) if sol.known[i] => crate::numfmt::fmt(self.in_column(a, i, sol.x[i], unit)),
                        (Some(_), _) => "—".into(),
                        (None, _) => String::new(),
                    })
                    .collect();
                crate::numfmt::align(&c)
            })
            .collect();
        Rc::new(ArrayRows { of: Arc::downgrade(a), units_rev: self.units_rev, decimals, bases, heads, cell, idxs, cols })
    }

    fn arrays_tab(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.analysis.clone() else {
            return;
        };
        let rows = self.array_rows(&a);
        self.array_rows = Some(rows.clone());
        let ArrayRows { bases, heads, cell, idxs, cols, .. } = &*rows;
        if bases.is_empty() {
            ui.label("No arrays in this model.");
            return;
        }
        // export: the table as shown (display units), full precision
        let table = |sep: char| -> String {
            let q = |t: &str| {
                if sep == ',' && (t.contains(',') || t.contains('"')) {
                    format!("\"{}\"", t.replace('"', "\"\""))
                } else {
                    t.to_string()
                }
            };
            let mut out = String::from("i");
            for (name, unit) in heads {
                let h = if unit.is_empty() { name.clone() } else { format!("{name} [{unit}]") };
                out.push(sep);
                out += &q(&h);
            }
            out.push('\n');
            for k in idxs {
                out += &k.to_string();
                for (b, (_, unit)) in bases.iter().zip(heads) {
                    out.push(sep);
                    if let (Some(&i), Some(sol)) = (cell.get(&(b.clone(), *k)), &a.solution) {
                        if sol.known[i] {
                            out += &format!("{}", self.in_column(&a, i, sol.x[i], unit));
                        }
                    }
                }
                out.push('\n');
            }
            out
        };
        let path = self.s.path.clone();
        let mut status: Option<String> = None;
        ui.horizontal(|ui| {
            if ui.button("Copy table (TSV)").on_hover_text("Paste into Excel or a text editor").clicked() {
                ui.ctx().copy_text(table('\t'));
                status = Some("Arrays table copied to clipboard".into());
            }
            if ui.button("Export CSV…").clicked() {
                let stem = path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "arrays".into());
                if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name(format!("{stem}_arrays.csv")).save_file() {
                    status = Some(match std::fs::write(&p, table(',')) {
                        Ok(()) => format!("Arrays table written to {}", p.display()),
                        Err(e) => format!("Cannot write {}: {e}", p.display()),
                    });
                }
            }
            ui.label(RichText::new(format!("{} arrays × {} indices, values in display units", bases.len(), idxs.len())).weak());
        });
        if let Some(st) = status {
            self.status = st;
        }
        egui::ScrollArea::horizontal().show(ui, |ui| {
            let mut tb = TableBuilder::new(ui).striped(true).column(Column::exact(50.0));
            for _ in bases {
                tb = tb.column(Column::initial(105.0).at_least(60.0).resizable(true));
            }
            tb.header(36.0, |mut h| {
                h.col(|ui| {
                    ui.strong("i");
                });
                for (name, unit) in heads {
                    h.col(|ui| {
                        ui.vertical(|ui| {
                            crate::varname::label(ui, name, RichText::new(name).strong(), Some(ui.visuals().strong_text_color()));
                            crate::varname::unit_label(ui, unit);
                        });
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, idxs.len(), |mut row| {
                    let r = row.index();
                    let k = idxs[r];
                    row.col(|ui| {
                        ui.label(k.to_string());
                    });
                    for c in cols {
                        row.col(|ui| {
                            if !c[r].is_empty() {
                                ui.label(RichText::new(&c[r]).monospace());
                            }
                        });
                    }
                });
            });
        });
    }

    /// Dependencies sub-tab: how the focused variable is computed, and the
    /// dependency graph (of the focus, or of the whole model).
    fn deps_view(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.analysis.clone() else {
            ui.label("Analysing…");
            return;
        };
        if !self.deps.as_ref().is_some_and(|d| d.is_for(&a)) {
            self.deps = Some(Deps::new(&a));
        }
        let d = self.deps.take().unwrap();
        let focus = self.focus_id(&a);
        let m = &a.model;
        let mut act: Option<DepAction> = None;
        ui.horizontal(|ui| {
            ui.label("Variable");
            let sel = focus.map(|v| m.vars[v as usize].display.clone()).unwrap_or_else(|| "All variables".into());
            egui::ComboBox::from_id_salt("dep_focus").selected_text(sel).height(400.0).show_ui(ui, |ui| {
                if ui.selectable_label(focus.is_none(), "All variables").clicked() {
                    act = Some(DepAction::Focus(None));
                }
                let mut idx: Vec<usize> = (0..m.vars.len()).collect();
                idx.sort_by_cached_key(|&i| natkey(&m.vars[i].name));
                for i in idx {
                    if ui.selectable_label(focus == Some(i as u32), RichText::new(&m.vars[i].display).monospace()).clicked() {
                        act = Some(DepAction::Focus(Some(i as u32)));
                    }
                }
            });
            ui.separator();
            ui.add_enabled(focus.is_some(), egui::Checkbox::new(&mut self.graph.show_all, "Whole model"));
            ui.label("Depth");
            ui.add(egui::DragValue::new(&mut self.graph.depth).range(0..=50).custom_formatter(|v, _| if v == 0.0 { "all".into() } else { format!("{v}") }))
                .on_hover_text("Distance up and down from the focus (0 = all)");
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.graph.zoom, 0.2..=3.0).show_value(false)).on_hover_text("Ctrl + scroll on the graph also zooms");
            ui.separator();
            let leg = |ui: &mut egui::Ui, c: Color32, t: &str| {
                dot(ui, c);
                ui.label(RichText::new(t).small());
            };
            leg(ui, Color32::from_rgb(250, 200, 60), "focus / coupled");
            leg(ui, Color32::from_rgb(70, 140, 230), "needed by it");
            leg(ui, Color32::from_rgb(235, 140, 40), "computed from it");
        });
        ui.label(
            RichText::new("Edge u -> v: the block that computes v reads u. Boxes group variables solved simultaneously (one Newton block). Click a node to focus it, double-click to open its equation.")
                .small()
                .weak(),
        );
        ui.separator();
        let du = &self.units;
        let value = |v: u32| -> String {
            match &a.solution {
                Some(sol) if sol.known[v as usize] => {
                    let (x, u) = display_in(du, &a, v as usize, sol.x[v as usize]);
                    format!("{} {}", fmt_num(x), u)
                }
                _ => "—".into(),
            }
        };
        if let Some(v) = focus {
            egui::Panel::left("dep_info").resizable(true).default_size(420.0).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if let Some(x) = crate::deps::info(ui, &a, &d, v, &value) {
                        act = Some(x);
                    }
                });
            });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(x) = crate::deps::graph(ui, &a, &d, focus, &mut self.graph, &value) {
                act = Some(x);
            }
        });
        self.deps = Some(d);
        match act {
            Some(DepAction::Focus(v)) => self.set_focus(&a, v),
            Some(DepAction::Jump(l)) => {
                self.eq_view = EqView::Editor;
                self.editor.jump_to_line = Some(l);
            }
            None => {}
        }
    }

    fn diagnostics(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.analysis.clone() else {
            return;
        };
        egui::ScrollArea::vertical().max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
            let mut any = false;
            for d in &a.model.diagnostics {
                any = true;
                let (c, tag) = match d.severity {
                    Severity::Error => (Color32::from_rgb(230, 80, 80), "error"),
                    Severity::Warning => (Color32::from_rgb(230, 170, 60), "warning"),
                    Severity::Info => (Color32::GRAY, "info"),
                };
                if ui.link(RichText::new(format!("line {}: {tag}: {}", d.span.line, d.msg)).color(c)).clicked() {
                    self.tab = Tab::Equations;
                    self.editor.jump_to_line = Some(d.span.line);
                }
            }
            if let Some(sol) = &a.solution {
                if !sol.converged {
                    any = true;
                    ui.label(RichText::new(&sol.message).color(Color32::from_rgb(230, 130, 50)));
                }
            }
            for e in &a.plan.structure.redundant {
                any = true;
                let eq = &a.model.eqs[*e as usize];
                let res = a.solution.as_ref().map(|s| s.residuals[*e as usize]).unwrap_or(f64::NAN);
                let what = if res.is_finite() && res.abs() < 1e-6 { "redundant (consistent)" } else { "over-specifies the system" };
                if ui
                    .link(
                        RichText::new(format!("line {}: `{}` {what}: remove it or free one of its variables", eq.span.line, eq.label.trim())).color(Color32::from_rgb(230, 80, 80)),
                    )
                    .clicked()
                {
                    self.tab = Tab::Equations;
                    self.editor.jump_to_line = Some(eq.span.line);
                }
            }
            if !a.model.undeclared_units.is_empty() {
                any = true;
                let names = a.model.undeclared_units.clone();
                let line = format!("$CustomUnits {}", names.join(" "));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("custom units: {}", names.join(", "))).color(Color32::GRAY));
                    if ui
                        .small_button(format!("Add `{line}`"))
                        .on_hover_text("Declare them in the script: the notes go away, and a declared name takes precedence over a built-in unit")
                        .clicked()
                    {
                        let t = crate::units_ui::declare_custom_units(&self.s.text, &names);
                        let ctx = self.ctx.clone();
                        self.editor.checkpoint(&ctx, &self.s.text);
                        self.s.text = t;
                        self.last_edit = Some(Instant::now());
                    }
                });
            }
            for e in &a.model.unit_conflicts {
                any = true;
                let eq = &a.model.eqs[*e as usize];
                if ui.link(RichText::new(format!("line {}: unit check: terms with different dimensions in `{}`", eq.span.line, eq.text.trim())).color(Color32::GRAY)).clicked() {
                    self.tab = Tab::Equations;
                    self.editor.jump_to_line = Some(eq.span.line);
                }
            }
            if !any {
                ui.label(RichText::new("No problems").weak());
            }
        });
    }
}

impl eframe::App for DfApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.s.font_size = self.editor.font_size;
        eframe::set_value(storage, "dfstudio", &self.s);
        eframe::set_value(storage, crate::recent::KEY, &self.recent);
        // written again only when they change: they can be large
        let sig = crate::studies_ui::results_sig(&self.s.tables);
        if self.stored_results != Some(sig) {
            self.stored_results = Some(sig);
            eframe::set_value(storage, RESULTS_KEY, &crate::studies_ui::store_results(&self.s.tables));
        }
        self.session_dirty = false;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.editor.completion_rows = self.s.completion_rows;
        crate::varname::set_style(self.s.var_names, self.s.var_names_both, self.s.unit_style);
        crate::numfmt::set_decimals(self.s.decimals);
        if let Some(a) = self.worker.poll() {
            if a.gen >= self.doc_gen && !self.worker.superseded(&a) && (a.gen == self.gen || a.explicit_solve || self.analysis.is_none()) {
                if a.explicit_solve {
                    if let Some(sol) = &a.solution {
                        self.status = sol.message.clone();
                        self.solve_help = (!sol.converged && (sol.out_of_time || !sol.guess_hint.is_empty())).then(|| SolveHelp {
                            block: sol.message.split(" did not converge").next().unwrap_or_default().to_string(),
                            out_of_time: sol.out_of_time,
                            hint: sol.guess_hint.iter().map(|v| a.model.vars[*v as usize].display.clone()).collect(),
                            focus: sol.guess_hint.first().copied().map(|v| a.model.vars[v as usize].name.clone()),
                        });
                    }
                }
                self.remember_solution(&a);
                self.analysis = Some(Arc::new(a));
            }
        }
        // unit text on this thread is read with the custom units of the model on screen
        dfcore::units::set_ctx(self.analysis.as_ref().map(|a| a.model.units.clone()));
        self.refresh_units();
        self.studies.poll(&mut self.s.tables);
        if std::mem::take(&mut self.studies.param_check) {
            if let Some(a) = &self.analysis {
                self.s.tables.iter_mut().for_each(|t| t.follow_units(a, &self.units));
            }
        }
        // a converged solution that stood (no edit since) becomes the
        // fallback start of the solves that follow
        if let Some((g, t)) = self.anchor_candidate {
            if g != self.gen {
                self.anchor_candidate = None;
            } else if t.elapsed() >= ANCHOR_AFTER {
                self.warm_anchor = self.warm.clone();
                self.anchor_candidate = None;
            } else {
                ctx.request_repaint_after(ANCHOR_AFTER - t.elapsed());
            }
        }
        // debounce live analysis
        if let Some(t) = self.last_edit {
            let wait = Duration::from_millis(120);
            if t.elapsed() >= wait {
                self.last_edit = None;
                self.submit(self.s.live_solve);
            } else {
                ctx.request_repaint_after(wait - t.elapsed());
            }
        }
        // only a new title: every command to the window asks for another frame,
        // and one per frame keeps an idle application drawing without end
        let title = self.title();
        if title != self.title_shown {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title_shown = title;
        }
        // shortcuts
        let (f2, ctrl_s, ctrl_o, ctrl_n, fmt_key) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::F2),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::S),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::O),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::N),
                i.consume_key(egui::Modifiers::SHIFT | egui::Modifiers::ALT, egui::Key::F),
            )
        });
        if fmt_key {
            self.format_script();
        }
        if f2 {
            self.submit(true);
            self.status = "Solving…".into();
        }
        if ctrl_s {
            self.save(false);
        }
        if ctrl_o {
            self.request(Pending::Open);
        }
        if ctrl_n {
            self.request(Pending::New);
        }
        // closing the window with unsaved changes asks first
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            self.request(Pending::Close);
            if self.pending.is_some() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        self.unsaved_window(&ctx);
        self.note_activity(&ctx);
        self.track_changes(&ctx, false);
        if self.title() != self.title_shown {
            ctx.request_repaint();
        }

        egui::Panel::top("menu").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if crate::icons::menu_item(ui, "new", "New", "Ctrl+N").clicked() {
                        self.request(Pending::New);
                    }
                    if crate::icons::menu_item(ui, "open", "Open…", "Ctrl+O").clicked() {
                        self.request(Pending::Open);
                    }
                    ui.add_enabled_ui(!self.recent.files.is_empty(), |ui| {
                        ui.menu_image_text_button(crate::icons::image(ui, "open", 14.0), "Open recent", |ui| self.recent_menu(ui))
                            .response
                            .on_disabled_hover_text("No files opened yet");
                    });
                    if crate::icons::menu_item(ui, "save", "Save", "Ctrl+S").clicked() {
                        self.save(false);
                    }
                    if crate::icons::menu_item(ui, "save_as", "Save as…", "").clicked() {
                        self.save(true);
                    }
                    ui.checkbox(&mut self.auto_save, "Auto save")
                        .on_hover_text("Save to the current file 3 s after each change. Off for opened files; on for a new project after its first Save as.");
                    if crate::icons::menu_item(ui, "files", &format!("Project files… ({})", self.files.len()), "").clicked() {
                        self.show_files = true;
                    }
                    if crate::icons::menu_item(ui, "download", "Export simplified script…", "")
                        .on_hover_text("The script in the classic equation syntax: one equation per line, numbers in model units, units as comments, fluid names by property model. Copy it or save it as text.")
                        .clicked()
                    {
                        self.export = Some(dfcore::ees_export::export(&self.s.text, &self.s.unit_system));
                    }
                    ui.separator();
                    if crate::icons::menu_item(ui, "example", "Load example…", "").on_hover_text("Open a model from the examples folder").clicked() {
                        self.request(Pending::Example);
                    }
                });
                ui.menu_button("Edit", |ui| {
                    if crate::icons::menu_item(ui, "undo", "Undo", "Ctrl+Z").clicked() {
                        self.undo_redo(false);
                    }
                    if crate::icons::menu_item(ui, "redo", "Redo", "Ctrl+Y").clicked() {
                        self.undo_redo(true);
                    }
                    ui.separator();
                    if crate::icons::menu_item(ui, "find", "Find…", "Ctrl+F").clicked() {
                        self.tab = Tab::Equations;
                        self.eq_view = EqView::Editor;
                        self.editor.open_find(false, &self.s.text);
                    }
                    if crate::icons::menu_item(ui, "replace", "Replace…", "Ctrl+H").clicked() {
                        self.tab = Tab::Equations;
                        self.eq_view = EqView::Editor;
                        self.editor.open_find(true, &self.s.text);
                    }
                    ui.separator();
                    if crate::icons::menu_item(ui, "format", "Format script", "Shift+Alt+F")
                        .on_hover_text("Indent blocks, align trailing comments, normalise spacing (the equations do not change)")
                        .clicked()
                    {
                        self.format_script();
                    }
                    ui.checkbox(&mut self.s.format_on_save, "Format on save");
                    ui.checkbox(&mut self.s.format_on_blur, "Format when the editor loses focus");
                    ui.horizontal(|ui| {
                        ui.label("Comment column");
                        ui.add(egui::DragValue::new(&mut self.s.format.comment_col).range(16..=160));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Indent");
                        ui.add(egui::DragValue::new(&mut self.s.format.indent).range(1..=8).suffix(" spaces"));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Suggestions shown");
                        ui.add(egui::DragValue::new(&mut self.s.completion_rows).range(3..=40).suffix(" rows"))
                            .on_hover_text("Height of the completion list (Ctrl+Space), in suggestions; scroll or use the arrow keys for more. Tab accepts.");
                    });
                    ui.separator();
                    ui.label(RichText::new("Decimal and list separators").strong())
                        .on_hover_text("Detected from the script. Choosing the other one converts every number and argument list (comments are kept).");
                    let cur = dfcore::locale::detect(&self.s.text);
                    for (sep, name) in [(Separators::Point, "1.5 and f(a, b)  (US / UK)"), (Separators::Comma, "1,5 and f(a; b)  (Spanish / European)")] {
                        if ui.radio(cur == sep, name).clicked() && cur != sep {
                            self.set_separators(sep);
                        }
                    }
                });
                ui.menu_button("Insert", |ui| {
                    use crate::library::Section as S;
                    ui.label(RichText::new("Opens the library; Insert puts the entry at the cursor").small().weak());
                    for (icon, label, sec) in [
                        ("function", "Property call…", S::Builder),
                        ("function", "Property functions", S::Properties),
                        ("fluid", "Fluids", S::Fluids),
                        ("text", "State inputs", S::Inputs),
                        ("function", "Math functions", S::Math),
                        ("text", "Constants", S::Constants),
                        ("braces", "Keywords and directives", S::Keywords),
                        ("units", "Units", S::Units),
                    ] {
                        if crate::icons::menu_item(ui, icon, label, "").clicked() {
                            self.library.open_at(sec);
                        }
                    }
                });
                ui.menu_button("Solve", |ui| {
                    if crate::icons::menu_item(ui, "solve", "Solve", "F2").clicked() {
                        self.submit(true);
                    }
                    ui.checkbox(&mut self.s.live_solve, "Live solve while typing").on_hover_text(
                        "Solve after every pause in typing. Each solve starts from the last solution that stood \
                         (5 s with no edit), so values passed through while typing (7 on the way from 630 to 747) \
                         do not steer the next solves.\n\
                         On a large or strongly nonlinear model a half-typed value can still be slow or fail to \
                         solve, and an equation set can have more than one solution: check the result once \
                         you stop typing, or turn this off and solve with F2.",
                    );
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Time limit");
                        ui.add(egui::DragValue::new(&mut self.s.solve_time_limit).range(0.0..=3600.0).speed(1.0).suffix(" s"));
                    })
                    .response
                    .on_hover_text(
                        "Time allowed for the robust start-up of blocks that Newton's method cannot solve from their start values \
                         (consistent start, continuation, several start points). A model that cannot be solved fails after about this time; \
                         a longer limit may find a solution. 0 turns the robust start-up off.",
                    );
                });
                ui.menu_button("Units", |ui| {
                    ui.label(RichText::new("Model unit system").strong());
                    ui.label(RichText::new("(used to interpret the equations; $UnitSystem in the script overrides it)").small().weak());
                    for us in UnitSystem::presets() {
                        let sel = self.s.unit_system.name == us.name;
                        if ui.radio(sel, &us.name).clicked() {
                            self.s.unit_system = us;
                            self.submit(self.s.live_solve);
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("Display unit system").strong());
                    ui.label(RichText::new("(variables without a unit from the script or of their own)").small().weak());
                    for p in [DisplayPreset::SI, DisplayPreset::Engineering, DisplayPreset::Imperial] {
                        if ui.radio(self.s.unit_prefs.display_system == Some(p), p.label()).clicked() {
                            self.s.unit_prefs.display_system = Some(p);
                            self.s.unit_prefs.open_in_model = false;
                        }
                    }
                    ui.label(RichText::new("Show those variables in").strong());
                    let open = self.s.unit_prefs.open_system();
                    if ui.radio(open.is_some(), "Display unit system").on_hover_text("The display unit system chosen above").clicked() {
                        self.s.unit_prefs.open_in_model = false;
                        if open.is_none() && self.s.unit_prefs.display_system.is_none_or(|p| p == DisplayPreset::ModelUnits) {
                            self.s.unit_prefs.display_system = Some(DisplayPreset::Engineering);
                        }
                    }
                    if ui.radio(open.is_none(), "Model units").on_hover_text("The units the equations are evaluated in").clicked() {
                        self.s.unit_prefs.open_in_model = true;
                    }
                    ui.separator();
                    ui.label(RichText::new("Apply a preset to every variable").strong());
                    ui.label(RichText::new("(over the script's units; per-quantity choices are cleared)").small().weak());
                    for p in DisplayPreset::ALL {
                        if crate::icons::menu_item(ui, "units", p.label(), "").clicked() {
                            self.apply_preset(p);
                        }
                    }
                    ui.menu_button("Units per quantity", |ui| self.quantity_units_menu(ui));
                    if crate::icons::menu_item(ui, "reset", "Reset display units", "").clicked() {
                        self.reset_display_units();
                    }
                });
                ui.menu_button("View", |ui| {
                    if crate::icons::menu_item(ui, "font_larger", "Larger font", "").clicked() {
                        self.editor.font_size = (self.editor.font_size + 1.0).min(28.0);
                    }
                    if crate::icons::menu_item(ui, "font_smaller", "Smaller font", "").clicked() {
                        self.editor.font_size = (self.editor.font_size - 1.0).max(9.0);
                    }
                    ui.checkbox(&mut self.show_diag, "Problems panel");
                    ui.separator();
                    ui.label("Variable names");
                    {
                        use crate::varname::NameStyle;
                        ui.radio_value(&mut self.s.var_names, NameStyle::Formatted, "Formatted")
                            .on_hover_text("Greek letters, subscripts (_), superscripts (|) and accents (_dot, _bar...) as in EES's formatted equations");
                        ui.radio_value(&mut self.s.var_names, NameStyle::Raw, "As written");
                        ui.add_enabled(self.s.var_names == NameStyle::Formatted, egui::Checkbox::new(&mut self.s.var_names_both, "Show raw names too"))
                            .on_hover_text("Adds a column with the name as written to the Variables sidebar and the Solution variables");
                    }
                    ui.separator();
                    ui.label("Units");
                    {
                        use crate::varname::UnitStyle;
                        ui.radio_value(&mut self.s.unit_style, UnitStyle::Exponents, "With exponents (kJ kg^-1)")
                            .on_hover_text("kJ/kg-K is shown as kJ kg^-1 K^-1 with the exponents as superscripts, and C, F, R as °C, °F, °R, everywhere except text boxes, lists and exported data files");
                        ui.radio_value(&mut self.s.unit_style, UnitStyle::Raw, "As written (kJ/kg)");
                    }
                    ui.separator();
                    ui.label("Numbers");
                    ui.horizontal(|ui| {
                        ui.label("Decimal places");
                        ui.add(egui::DragValue::new(&mut self.s.decimals).range(0..=crate::numfmt::MAX_DECIMALS))
                    })
                    .inner
                    .on_hover_text(
                        "Values in result tables (Variables, Solution, Arrays, Initial values, parametric tables, States and the PDF report) \
                         have this many decimals, aligned on the decimal point. Values that would keep fewer than two significant \
                         digits (below 0.01 with 3 decimals) or from 1e7 on are in scientific notation, such as 1.234e-8. \
                         Copied tables and exports keep full precision.",
                    );
                    ui.separator();
                    ui.menu_button("Plot style", |ui| self.plot_style_menu(ui));
                    ui.separator();
                    ui.label("Theme");
                    let cur = ui.ctx().options(|o| o.theme_preference);
                    ui.horizontal(|ui| {
                        for (t, name, icon) in
                            [(egui::ThemePreference::Light, "Light", "sun"), (egui::ThemePreference::Dark, "Dark", "moon"), (egui::ThemePreference::System, "System", "monitor")]
                        {
                            if ui.add(egui::Button::selectable(cur == t, (crate::icons::image(ui, icon, 14.0), name))).clicked() {
                                ui.ctx().set_theme(t);
                            }
                        }
                    });
                });
                ui.menu_button("Export", |ui| self.export_menu(ui));
                ui.menu_button("Help", |ui| {
                    if crate::icons::menu_item(ui, "book", "Language reference", "").clicked() {
                        self.show_help = true;
                    }
                    if crate::icons::menu_item(ui, "units", "Units guide", "").clicked() {
                        self.show_units_help = true;
                    }
                    if crate::icons::menu_item(ui, "function", "Library (functions, fluids, units)", "").clicked() {
                        self.library.open_at(crate::library::Section::Properties);
                    }
                    ui.label("Ctrl+Space: completion · F2: solve");
                    ui.separator();
                    for (icon, text, url) in [
                        ("book", "Documentation", "https://github.com/dafer238/dfstudio/tree/main/docs"),
                        ("bug", "Report a problem", "https://github.com/dafer238/dfstudio/issues"),
                        ("download", "Releases", "https://github.com/dafer238/dfstudio/releases"),
                    ] {
                        if crate::icons::menu_item(ui, icon, text, "").on_hover_text(url).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                    if crate::icons::menu_item(ui, "heart", "Support DeltaF Studio", "").clicked() {
                        self.show_support = true;
                    }
                    ui.separator();
                    ui.label(format!("DeltaF Studio {}", env!("CARGO_PKG_VERSION")));
                    ui.label("Free software, GNU AGPL-3.0. Properties: CoolProp.");
                });
            });
        });

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                // with live solve the model is solved while typing: no button (F2 still works)
                if !self.s.live_solve {
                    if ui.button(RichText::new("Solve").strong()).on_hover_text("F2").clicked() {
                        self.submit(true);
                        self.status = "Solving…".into();
                    }
                    ui.separator();
                }
                let tabs = [
                    (Tab::Equations, "Equations", "tab_equations"),
                    (Tab::Solution, "Solution", "tab_solution"),
                    (Tab::Analysis, "Analysis", "tab_analysis"),
                    (Tab::Plots, "Plots", "tab_plots"),
                    (Tab::Cycle, "Define cycle", "tab_cycle"),
                ];
                for (t, label, icon) in tabs {
                    // icon + text: tabs tell apart at a glance, not by the word alone
                    let b = egui::Button::selectable(self.tab == t, (crate::icons::image(ui, icon, 15.0), label));
                    if ui.add(b).clicked() {
                        self.tab = t;
                    }
                }
                ui.separator();
                if let Some(a) = &self.analysis {
                    ui.label(RichText::new(format!("Units: {}", a.model.unit_system.name)).weak());
                }
                if self.worker.busy {
                    ui.spinner();
                    if self.worker.solving
                        && ui.small_button("Stop").on_hover_text("Stop solving: the values reached so far are kept, and the blocks not solved are marked").clicked()
                    {
                        self.worker.stop();
                        self.status = "Stopping…".into();
                    }
                    if self.worker.solving {
                        if let Some((line, hover)) = self.worker.progress_text() {
                            ui.label(RichText::new(line).weak().small()).on_hover_text(hover);
                        }
                        // the state changes while the solve runs
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    }
                }
            });
        });

        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                if self.modified {
                    ui.label(RichText::new("Unsaved changes").strong().color(Color32::from_rgb(230, 140, 30)))
                        .on_hover_text("The project differs from its last save (File > Save, Ctrl+S)");
                }
                if self.auto_save && self.s.path.is_some() {
                    ui.label(RichText::new("auto save").small().color(Color32::from_rgb(80, 170, 90))).on_hover_text("File > Auto save");
                }
                ui.label(&self.status);
                if let Some(a) = &self.analysis {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let sol = a.solution.as_ref().map(|s| format!(" · solve {:.1} ms", s.elapsed_ms)).unwrap_or_default();
                        ui.label(RichText::new(format!("compile {:.1} ms · analysis {:.1} ms{}", a.compile_ms, a.analyse_ms, sol)).weak());
                    });
                }
            });
        });
        if self.show_diag {
            egui::Panel::bottom("problems").resizable(true).show(ui, |ui| {
                ui.strong("Problems");
                self.diagnostics(ui);
            });
        }

        self.refresh_units();
        if self.tab == Tab::Equations {
            // hidden with its chevron or Ctrl+Shift+B, as the side panels of
            // the cycle and plot windows (Ctrl+B stays with the editor)
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::B)) {
                crate::sidebar::toggle(ui, "variables");
            }
            crate::sidebar::panel(ui, "variables", crate::sidebar::Side::Right, 420.0, |ui| {
                crate::sidebar::header(ui, "variables", crate::sidebar::Side::Right, |ui| {
                    ui.heading("Variables");
                });
                self.variables_panel(ui);
            });
        }

        self.refresh_units();
        egui::CentralPanel::default().show(ui, |ui| match self.tab {
            Tab::Equations => {
                let an = self.analysis.clone();
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.eq_view, EqView::Editor, "Editor");
                    ui.selectable_value(&mut self.eq_view, EqView::Dependencies, "Dependencies");
                    ui.selectable_value(&mut self.eq_view, EqView::InitialValues, "Initial values")
                        .on_hover_text("Starting values and bounds of the variables for Newton's method");
                    if let Some(a) = &an {
                        if let Some(v) = self.focus_id(a) {
                            ui.separator();
                            ui.label("Focus:");
                            let n = &a.model.vars[v as usize].display;
                            crate::varname::label(ui, n, RichText::new(n).monospace().strong(), Some(ui.visuals().strong_text_color()));
                            if ui.small_button("clear").on_hover_text("clear the focus (Esc)").clicked() {
                                self.focus = None;
                            }
                        }
                    }
                });
                if self.focus.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) && self.editor.completion.is_none() {
                    self.focus = None;
                }
                match self.eq_view {
                    EqView::Editor => {
                        let fh = an.as_deref().and_then(|a| self.focus_hl(a));
                        let ectx = EditorContext { analysis: an.as_deref(), focus: fh.as_ref() };
                        if self.editor.show(ui, &mut self.s.text, &ectx) {
                            self.last_edit = Some(Instant::now());
                            ctx.request_repaint_after(Duration::from_millis(130));
                        }
                        if self.editor.lost_focus && self.s.format_on_blur {
                            self.format_script();
                        }
                    }
                    EqView::Dependencies => self.deps_view(ui),
                    EqView::InitialValues => self.initial_values_view(ui),
                }
            }
            Tab::Solution => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.sol_view, SolView::Variables, "Variables");
                    ui.selectable_value(&mut self.sol_view, SolView::Arrays, "Arrays").on_hover_text("One-dimensional arrays side by side, one row per index");
                });
                ui.separator();
                match self.sol_view {
                    SolView::Variables => self.solution_tab(ui),
                    SolView::Arrays => self.arrays_tab(ui),
                }
            }
            Tab::Analysis => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.ana_view, AnaView::Parametric, "Parametric table");
                    ui.selectable_value(&mut self.ana_view, AnaView::Optimization, "Optimization").on_hover_text("Goal seek and optimisation");
                });
                ui.separator();
                if let Some(a) = self.analysis.clone() {
                    match self.ana_view {
                        AnaView::Parametric => {
                            self.studies.time_limit = self.s.solve_time_limit;
                            if let Some(k) = self.studies.parametric_tab(ui, &a, &mut self.s.tables, &mut self.s.table_sel, &self.units) {
                                // plots of a deleted table fall back to the first one
                                for p in &mut self.s.plots.plots {
                                    p.table = match p.table {
                                        t if t == k => 0,
                                        t if t > k => t - 1,
                                        t => t,
                                    };
                                }
                            }
                        }
                        AnaView::Optimization => {
                            egui::ScrollArea::vertical().show(ui, |ui| {
                                self.studies.optimise_tab(ui, &a, &mut self.s.goal, &mut self.s.opt, &self.units, &self.s.text);
                            });
                        }
                    }
                }
            }
            Tab::Plots => {
                if let Some(a) = self.analysis.clone() {
                    // the plot on screen draws a table solved for another script
                    let used = self.s.plots.plots.get(self.s.plots.sel).filter(|p| crate::plots::uses_parametric(p)).map(|p| p.table);
                    if let Some(t) = used.and_then(|k| self.s.tables.get(k).or(self.s.tables.first())) {
                        if let Some(why) = t.outdated(&a, &self.units) {
                            crate::studies_ui::outdated_label(ui, &why);
                        }
                    }
                    let inp = PlotInputs {
                        analysis: &a,
                        tables: &self.s.tables,
                        studies: &self.studies,
                        display_units: &self.units,
                        unit_prefs: Some(&self.s.unit_prefs),
                        script: &self.s.text,
                        cycle: Some(&self.s.cycle),
                    };
                    self.plots.show(ui, &mut self.s.plots, &inp);
                }
            }
            Tab::Cycle => {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.cycle_view, CycleView::Diagram, "Diagram");
                    ui.selectable_value(&mut self.cycle_view, CycleView::Components, "Components").on_hover_text("Components of the cycle and their equations");
                });
                ui.separator();
                if let Some(a) = self.analysis.clone() {
                    let inp = CycleInputs { analysis: &a, display_units: &self.units, unit_prefs: Some(&self.s.unit_prefs), script: &self.s.text };
                    match self.cycle_view {
                        CycleView::Diagram => self.cycle.show(ui, &mut self.s.cycle, &inp),
                        CycleView::Components => self.cycle.components_tab(ui, &mut self.s.cycle, &inp),
                    }
                }
                if let Some(t) = self.cycle.script_request.take() {
                    let ctx = self.ctx.clone();
                    self.editor.checkpoint(&ctx, &self.s.text);
                    self.s.text = t;
                    self.last_edit = Some(Instant::now());
                }
            }
        });
        if let Some(req) = self.studies.apply_request.take() {
            if let Some(a) = self.analysis.clone() {
                let vals: Vec<(u32, f64)> = req.iter().filter_map(|(n, x)| a.model.var(n).map(|v| (v, *x))).collect();
                match crate::studies_ui::apply_values(&mut self.s.text, &a.model, &vals) {
                    Ok(lines) => {
                        self.status = format!("Script updated: {}", lines.join("; "));
                        let msg = self.status.clone();
                        self.studies.set_apply_msg(msg);
                        self.submit(true);
                    }
                    Err(e) => self.studies.set_apply_msg(format!("Apply: {e}")),
                }
            }
        }
        if self.studies.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }

        if self.show_files {
            self.files_window(&ctx);
        }
        if self.export.is_some() {
            self.export_window(&ctx);
        }
        if let Some(req) = self.plots.request.take() {
            self.figure_request(crate::export_ui::Target::Plot(self.s.plots.sel), req, &ctx);
        }
        if let Some((t, req)) = self.cycle.fig_request.take() {
            self.figure_request(t, req, &ctx);
        }
        self.figure_window(&ctx);
        self.report_window(&ctx);
        // drag and drop a project or script onto the window
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())) {
            self.request(Pending::Path(p));
        }

        let us = self.analysis.as_ref().map(|a| a.model.unit_system.clone()).unwrap_or_else(|| self.s.unit_system.clone());
        if let Some(crate::library::Action::Insert(snip)) = self.library.show(&ctx, self.analysis.as_deref(), &self.s.text, &us, &self.editor.fluids) {
            self.tab = Tab::Equations;
            self.eq_view = EqView::Editor;
            self.editor.insert = Some(snip);
        }
        if self.show_support {
            crate::support::window(&ctx, &mut self.show_support);
        }
        self.solve_help_window(&ctx);
        if self.show_units_help {
            egui::Window::new("Units guide").open(&mut self.show_units_help).default_size([700.0, 600.0]).show(&ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    crate::markdown::show(ui, UNITS_DOC);
                });
            });
        }
        if self.show_help {
            egui::Window::new("Language reference").open(&mut self.show_help).default_size([640.0, 560.0]).show(&ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    crate::markdown::show(ui, LANGUAGE_DOC);
                });
            });
        }
    }
}

/// (value in display unit, unit symbol) for variable `i`.
/// Convert a value between two unit symbols of the same dimension (unchanged
/// if either is empty, unknown or of another dimension).
fn convert_sym(x: f64, from: &str, to: &str) -> f64 {
    if from == to || from.is_empty() || to.is_empty() {
        return x;
    }
    match (parse_unit(from), parse_unit(to)) {
        (Ok(f), Ok(t)) if f.dim == t.dim => f.convert(x, &t),
        _ => x,
    }
}

/// Express an Initial values entry in `unit`, converting the values it holds.
fn set_unit(e: &mut InitEntry, unit: &str) {
    if e.unit != unit {
        let from = e.unit.clone();
        for v in [&mut e.guess, &mut e.lower, &mut e.upper].into_iter().flatten() {
            *v = convert_sym(*v, &from, unit);
        }
        e.unit = unit.to_string();
    }
}

pub fn display_in(units: &HashMap<String, String>, a: &Analysis, i: usize, x: f64) -> (f64, String) {
    a.model.with_units(|| display_in_model(units, a, i, x))
}

fn display_in_model(units: &HashMap<String, String>, a: &Analysis, i: usize, x: f64) -> (f64, String) {
    let m = &a.model;
    if let Some(u) = units.get(&m.vars[i].name) {
        if let Ok(du) = parse_unit(u) {
            let mu = m.unit_system.angle_unit(&du).unwrap_or_else(|| m.unit_system.unit_for(du.dim));
            return (mu.convert(x, &du), u.clone());
        }
    }
    match m.display_unit(i as u32) {
        Some((mu, du)) => (mu.convert(x, &du), du.symbol),
        None => (x, String::new()),
    }
}

pub fn human_size(n: usize) -> String {
    match n {
        n if n < 1024 => format!("{n} B"),
        n if n < 1 << 20 => format!("{:.1} KiB", n as f64 / 1024.0),
        n => format!("{:.1} MiB", n as f64 / (1u64 << 20) as f64),
    }
}

/// Small filled status dot (painted, independent of font glyphs).
pub fn dot(ui: &mut egui::Ui, c: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(10.0, 14.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
    resp
}

/// Natural ordering so that t[2] < t[10].
pub fn natord(a: &str, b: &str) -> std::cmp::Ordering {
    natkey(a).cmp(&natkey(b))
}

/// Sort key of the natural ordering (texts and the numbers after them).
pub fn natkey(s: &str) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = Vec::new();
    let mut txt = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut txt), num.parse().unwrap_or(0)));
                num.clear();
            }
            txt.push(c);
        }
    }
    out.push((txt, num.parse().unwrap_or(-1)));
    out
}

/// First letter in upper case ("block 60 ..." -> "Block 60 ...").
fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

#[cfg(all(test, feature = "uibench"))]
#[path = "uibench.rs"]
mod uibench;

#[cfg(test)]
#[path = "ui_tests.rs"]
mod ui_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// What a newer version wrote in a project is still there after it is
    /// opened and saved, and is left behind with the project.
    #[test]
    fn sections_of_a_newer_version_are_kept() {
        let mut app = DfApp::new(&eframe::CreationContext::_new_kittest(egui::Context::default()), None);
        let p = std::env::temp_dir().join(format!("dfstudio-newer-{}.df", std::process::id()));
        let mut f = DfFile::new("x = 1");
        f.unknown.push(dfcore::dffile::RawSection { tag: *b"NEWS", name: "future".into(), data: vec![1, 2, 3] });
        f.save(&p).unwrap();
        assert!(app.load_path(p.clone()));
        app.s.text = "x = 2".into();
        app.save(false);
        let g = DfFile::load(&p).unwrap();
        assert_eq!(g.script.trim(), "x = 2");
        assert_eq!(g.unknown, f.unknown);
        // a project that cannot be read in full is not auto-saved over
        let mut v: serde_json::Value = serde_json::from_str(g.project.as_ref().unwrap()).unwrap();
        v["cycle"] = serde_json::json!("from the future");
        f.project = Some(v.to_string());
        f.save(&p).unwrap();
        assert!(app.load_path(p.clone()));
        assert!(app.partial && app.status.contains("cycle"), "{}", app.status);
        // nor when the session is restored: the file is read again
        (app.partial, app.unknown) = (false, Vec::new());
        app.reattach().unwrap();
        assert!(app.partial);
        assert_eq!(app.unknown, f.unknown);
        app.reset_document();
        assert!(app.unknown.is_empty() && !app.partial);
        std::fs::remove_file(&p).unwrap();
    }
}
