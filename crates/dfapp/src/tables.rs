//! Export of every result table as a spreadsheet (XLSX) or as CSV.
//!
//! The tables are collected once into a [`Book`] of sheets, each holding
//! titled tables stacked one below the other, with the values as the user
//! sees them: display units and the number of decimals of *View > Numbers*.
//! CSV follows the separators of the equation editor: `1.5` and `,`
//! (US / UK) or `1,5` and `;` (Spanish / European). XLSX stores numbers as
//! numbers, with a number format that shows the same decimals; Excel then
//! shows them with the separators of its own locale.

use dfcore::locale::Separators;

/// One cell: text, or a number with the text the app shows for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Text(String),
    Num { v: f64, text: String },
    Empty,
}

impl Cell {
    /// A cell from the text shown in the app: a number when it reads as
    /// one (`300.150`, `1.234e-8`, `+12.3`), text otherwise (`liquid`, `—`).
    pub fn shown(s: &str) -> Cell {
        let t = s.trim();
        if t.is_empty() {
            return Cell::Empty;
        }
        match t.parse::<f64>() {
            Ok(v) if v.is_finite() => Cell::Num { v, text: t.to_string() },
            _ => Cell::Text(t.to_string()),
        }
    }
    /// A number written as the result tables write it.
    pub fn num(v: f64) -> Cell {
        if v.is_finite() {
            Cell::Num { v, text: crate::numfmt::fmt(v) }
        } else {
            Cell::Text("—".into())
        }
    }
    pub fn text(s: impl Into<String>) -> Cell {
        Cell::Text(s.into())
    }
}

/// A titled table: header names (with their units) and rows.
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub title: String,
    pub head: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// Lines under the title (method, notes, warnings).
    pub notes: Vec<String>,
    /// Rows that are group headings (their first cell names the group);
    /// used by the PDF report.
    pub groups: Vec<usize>,
}

impl Table {
    pub fn new(title: impl Into<String>, head: Vec<String>) -> Table {
        Table { title: title.into(), head, ..Default::default() }
    }
}

/// A group of related tables: one XLSX sheet.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    pub name: String,
    pub tables: Vec<Table>,
}

pub type Book = Vec<Sheet>;

/// `name [unit]`, or the name alone without a unit.
pub fn head(name: &str, unit: &str) -> String {
    let u = unit.trim();
    if u.is_empty() || u == "-" {
        name.to_string()
    } else {
        format!("{name} [{u}]")
    }
}

// ------------------------------------------------------------------ collection

/// What the tables are made from.
pub struct Source<'a> {
    pub a: &'a crate::analysis::Analysis,
    /// Display unit of every variable (as in the tables of the app).
    pub units: &'a std::collections::HashMap<String, String>,
    /// Units of the quantities that are no variable (component results);
    /// `None`: the model units.
    pub unit_prefs: Option<&'a crate::units_ui::UnitPrefs>,
    pub script: &'a str,
    pub init: &'a std::collections::BTreeMap<String, crate::analysis::InitEntry>,
    pub tables: &'a [crate::studies_ui::ParamTable],
    pub opt: &'a crate::studies_ui::OptForm,
    pub opt_result: Option<&'a crate::studies_ui::OptOutcome>,
    /// Decision variables of the last optimisation run.
    pub opt_vars: &'a [String],
    /// Varied variables of the last goal seek and their values (model units).
    pub goal: Option<&'a [(String, f64)]>,
    pub cycle: &'a crate::cycle::CycleDiagram,
    /// Role tag of a variable (`input`, `calc`, ...).
    pub role: &'a dyn Fn(usize) -> &'static str,
    /// Results of the components ([`crate::components::reports`]) if they
    /// are at hand; `None`: computed here.
    pub reports: Option<&'a [crate::components::Report]>,
}

/// Which groups of tables to include.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Include {
    pub variables: bool,
    pub initial: bool,
    pub parametric: bool,
    pub studies: bool,
    pub cycle: bool,
    pub components: bool,
}

impl Default for Include {
    fn default() -> Self {
        Include { variables: true, initial: true, parametric: true, studies: true, cycle: true, components: true }
    }
}

impl Source<'_> {
    /// (value, unit) of variable `i` in display units.
    fn shown(&self, i: usize, x: f64) -> (f64, String) {
        crate::app::display_in(self.units, self.a, i, x)
    }
    fn value(&self, i: usize) -> Option<f64> {
        let sol = self.a.solution.as_ref()?;
        sol.known[i].then(|| self.shown(i, sol.x[i]).0)
    }
    fn unit(&self, i: usize) -> String {
        self.shown(i, 0.0).1
    }
    fn unit_of(&self, name: &str) -> String {
        self.a.model.var(name).map(|v| self.unit(v as usize)).unwrap_or_default()
    }
    fn display_name(&self, name: &str) -> String {
        self.a.model.var(name).map(|v| self.a.model.vars[v as usize].display.clone()).unwrap_or_else(|| name.to_string())
    }
}

/// All the tables, grouped in sheets in the order the model is built and
/// studied: variables and initial values, parametric tables, goal seek and
/// optimisation, the cycle (KPIs and states), then each component.
pub fn collect(src: &Source, inc: Include) -> Book {
    let mut book = Book::new();
    let m = &src.a.model;
    let natord = crate::app::natord;

    // ---- variables and arrays, initial values
    let mut sh = Sheet { name: "Variables".into(), tables: Vec::new() };
    if inc.variables && !m.vars.is_empty() {
        let mut idx: Vec<usize> = (0..m.vars.len()).collect();
        idx.sort_by(|x, y| natord(&m.vars[*x].name, &m.vars[*y].name));
        let mut t = Table::new("Variables", vec!["Variable".into(), "Value".into(), "Unit".into(), "Role".into()]);
        match &src.a.solution {
            Some(sol) if sol.converged => {}
            Some(sol) => t.notes.push(format!("Solution NOT converged (max. residual {:.1e})", sol.max_residual)),
            None => t.notes.push("Not solved".into()),
        }
        for &i in &idx {
            let v = src.value(i).map(Cell::num).unwrap_or_else(|| Cell::text("—"));
            t.rows.push(vec![Cell::text(&m.vars[i].display), v, Cell::text(src.unit(i)), Cell::text((src.role)(i))]);
        }
        sh.tables.push(t);
        // arrays: one column per array, one row per index
        let mut bases: Vec<String> = Vec::new();
        let mut cell: std::collections::HashMap<(String, i64), usize> = std::collections::HashMap::new();
        let mut ks: Vec<i64> = Vec::new();
        for (i, v) in m.vars.iter().enumerate() {
            if v.index.len() == 1 {
                if !bases.contains(&v.base) {
                    bases.push(v.base.clone());
                }
                cell.insert((v.base.clone(), v.index[0]), i);
                ks.push(v.index[0]);
            }
        }
        ks.sort_unstable();
        ks.dedup();
        if !bases.is_empty() {
            let mut heads = vec!["i".to_string()];
            // every element in the unit of its column
            let mut units = Vec::new();
            for b in &bases {
                let first = ks.iter().find_map(|k| cell.get(&(b.clone(), *k))).copied().unwrap_or(0);
                let name = m.vars[first].display.split('[').next().unwrap_or(b).to_string();
                units.push(src.unit(first));
                heads.push(head(&name, units.last().map_or("", |u| u.as_str())));
            }
            let mut t = Table::new("Arrays", heads);
            for k in &ks {
                let mut r = vec![Cell::Num { v: *k as f64, text: k.to_string() }];
                for (b, unit) in bases.iter().zip(&units) {
                    r.push(match cell.get(&(b.clone(), *k)) {
                        Some(&i) => src.value(i).map(|x| Cell::num(crate::studies_ui::to_shared(m, x, &src.unit(i), unit))).unwrap_or_else(|| Cell::text("—")),
                        None => Cell::Empty,
                    });
                }
                t.rows.push(r);
            }
            sh.tables.push(t);
        }
    }
    if inc.initial {
        let set: Vec<(&String, &crate::analysis::InitEntry)> = src.init.iter().filter(|(_, e)| !e.is_empty()).collect();
        if !set.is_empty() {
            let mut t = Table::new("Initial values", vec!["Variable".into(), "Guess".into(), "Lower".into(), "Upper".into(), "Unit".into()]);
            let mut set = set;
            set.sort_by(|a, b| natord(a.0, b.0));
            let opt = |x: Option<f64>| x.map(Cell::num).unwrap_or(Cell::Empty);
            for (n, e) in set {
                t.rows.push(vec![Cell::text(src.display_name(n)), opt(e.guess), opt(e.lower), opt(e.upper), Cell::text(&e.unit)]);
            }
            sh.tables.push(t);
        }
    }
    if !sh.tables.is_empty() {
        book.push(sh);
    }

    // ---- parametric tables (values as in the table: display units)
    if inc.parametric {
        let mut sh = Sheet { name: "Parametric".into(), tables: Vec::new() };
        for (k, pt) in src.tables.iter().enumerate() {
            if pt.inputs.is_empty() || pt.rows() == 0 {
                continue;
            }
            let mut heads = vec!["Run".to_string()];
            heads.extend(pt.inputs.iter().chain(&pt.outputs).map(|n| head(&src.display_name(n), &src.unit_of(n))));
            heads.push("Converged".into());
            let mut t = Table::new(pt.title(k), heads);
            if pt.results.is_empty() {
                t.notes.push("Not run: inputs only".into());
            }
            for (i, r) in pt.cells.iter().enumerate() {
                let mut row = vec![Cell::Num { v: (i + 1) as f64, text: (i + 1).to_string() }];
                row.extend(r.iter().map(|c| Cell::shown(c)));
                for j in 0..pt.outputs.len() {
                    row.push(pt.results.get(i).and_then(|v| v.as_ref()).and_then(|v| v.get(j)).map(|x| Cell::num(*x)).unwrap_or(Cell::Empty));
                }
                row.push(match pt.converged.get(i) {
                    Some(true) => Cell::text("yes"),
                    Some(false) => Cell::text("no"),
                    None => Cell::Empty,
                });
                t.rows.push(row);
            }
            sh.tables.push(t);
        }
        if !sh.tables.is_empty() {
            book.push(sh);
        }
    }

    // ---- goal seek and optimisation
    if inc.studies {
        use crate::studies_ui::conv;
        let mut sh = Sheet { name: "Optimisation".into(), tables: Vec::new() };
        if let Some(g) = src.goal.filter(|g| !g.is_empty()) {
            let mut t = Table::new("Goal seek", vec!["Variable".into(), "Value".into(), "Unit".into()]);
            for (n, x) in g {
                if let Some(v) = m.var(n) {
                    let (mu, du) = conv(m, src.units, v);
                    t.rows.push(vec![Cell::text(src.display_name(n)), Cell::num(mu.convert(*x, &du)), Cell::text(du.symbol)]);
                }
            }
            sh.tables.push(t);
        }
        if let (Some(r), Some(ov)) = (src.opt_result, m.var(&src.opt.objective)) {
            let o = src.opt;
            let method = match o.method {
                dfcore::studies::OptMethod::Brent => "Brent",
                dfcore::studies::OptMethod::NelderMead => "Nelder-Mead",
                dfcore::studies::OptMethod::DifferentialEvolution => "differential evolution",
            };
            let mut t = Table::new("Optimum", vec!["Variable".into(), "Value".into(), "Unit".into(), "Lower bound".into(), "Upper bound".into()]);
            // the solver's message repeats the optimum in model units: the table below gives it
            t.notes.push(format!("{} {} by {method}, {} evaluations", if o.maximize { "Maximise" } else { "Minimise" }, src.display_name(&o.objective), r.evaluations));
            let (mu, du) = conv(m, src.units, ov);
            t.rows.push(vec![
                Cell::text(format!("{} (objective)", src.display_name(&o.objective))),
                Cell::num(mu.convert(r.objective, &du)),
                Cell::text(&du.symbol),
                Cell::Empty,
                Cell::Empty,
            ]);
            for (k, n) in src.opt_vars.iter().enumerate() {
                if let (Some(v), Some(b)) = (m.var(n), r.best.get(k)) {
                    let (mu, d) = conv(m, src.units, v);
                    let (lo, hi) = o.vars.iter().find(|x| &x.0 == n).map(|x| (Cell::shown(&x.1), Cell::shown(&x.2))).unwrap_or((Cell::Empty, Cell::Empty));
                    t.rows.push(vec![Cell::text(src.display_name(n)), Cell::num(mu.convert(*b, &d)), Cell::text(d.symbol), lo, hi]);
                }
            }
            sh.tables.push(t);
            let mut h = Table::new("Optimisation history", vec!["Evaluation".into(), head(&format!("best {}", src.display_name(&o.objective)), &du.symbol)]);
            for (i, x) in r.history.iter().enumerate() {
                if x.is_finite() {
                    h.rows.push(vec![Cell::Num { v: (i + 1) as f64, text: (i + 1).to_string() }, Cell::num(mu.convert(*x, &du))]);
                }
            }
            sh.tables.push(h);
        }
        if !sh.tables.is_empty() {
            book.push(sh);
        }
    }

    // ---- cycle: KPIs and states, then each component
    let d = src.cycle;
    let has_cycle = d.comps.iter().any(|c| c.kind != crate::cycle::Kind::Label);
    if has_cycle && src.a.solution.is_some() && (inc.cycle || inc.components) {
        let inp = crate::cycle::CycleInputs { analysis: src.a, display_units: src.units, unit_prefs: src.unit_prefs, script: src.script };
        if inc.cycle {
            let mut sh = Sheet { name: "Cycle".into(), tables: Vec::new() };
            let kpis = crate::cycle::kpi_values(d, &inp);
            if !kpis.is_empty() {
                let mut t = Table::new("Key performance indicators", vec!["KPI".into(), "Value".into(), "Unit".into()]);
                for (n, x, u) in kpis {
                    t.rows.push(vec![Cell::text(n), Cell::num(x), Cell::text(u)]);
                }
                sh.tables.push(t);
            }
            let st = crate::cycle::state_table(d, &inp);
            if !st.rows.is_empty() {
                let mut heads = vec!["State".to_string()];
                heads.extend(st.heads.iter().map(|(n, u)| head(n, u)));
                let mut t = Table::new("States", heads);
                for (k, r) in &st.rows {
                    let mut row = vec![Cell::Num { v: *k as f64, text: k.to_string() }];
                    row.extend(r.iter().map(|c| Cell::shown(c)));
                    t.rows.push(row);
                }
                sh.tables.push(t);
            }
            if !sh.tables.is_empty() {
                book.push(sh);
            }
        }
        if inc.components {
            let mut sh = Sheet { name: "Components".into(), tables: Vec::new() };
            let computed = src.reports.is_none().then(|| crate::components::reports(d, &inp));
            for r in src.reports.or(computed.as_deref()).unwrap_or_default() {
                let mut t = Table::new(r.title.clone(), vec!["Section".into(), "Quantity".into(), "Value".into(), "Unit".into(), "Note".into()]);
                t.notes.extend(r.warnings.iter().map(|w| format!("Warning: {w}")));
                t.notes.extend(r.notes.iter().cloned());
                for sec in &r.sections {
                    if !sec.missing.is_empty() {
                        continue;
                    }
                    for row in &sec.rows {
                        t.rows.push(vec![Cell::text(&sec.title), Cell::text(&row.label), Cell::shown(&row.value), Cell::text(&row.unit), Cell::text(&row.note)]);
                    }
                }
                if !r.streams.is_empty() {
                    use dfcore::props::Key;
                    use dfcore::units::Dim;
                    // in the units of the report (display or model), like the other tables
                    let [um, up, ut, uh, us, ud] = [Dim::MASS_FLOW, Dim::PRESSURE, Dim::TEMP, Dim::SPEC_ENERGY, Dim::SPEC_ENTROPY, Dim::DENSITY].map(|d| inp.unit_of(d));
                    let col = |n: &str, u: &dfcore::units::Unit| head(n, &u.symbol);
                    let mut s = Table::new(
                        format!("{}: streams", r.title),
                        vec![
                            "port".into(),
                            "state".into(),
                            "fluid".into(),
                            col("m", &um),
                            col("P", &up),
                            col("T", &ut),
                            col("h", &uh),
                            col("s", &us),
                            "x".into(),
                            "subcooling / superheat".into(),
                            col("rho", &ud),
                            col("cp", &us),
                        ],
                    );
                    for sr in &r.streams {
                        let st = &sr.st;
                        let (xq, dt) = st.phase().cells();
                        let mut row = vec![
                            Cell::text(format!("{} ({})", sr.port, if sr.inlet { "in" } else { "out" })),
                            Cell::Num { v: st.k as f64, text: st.k.to_string() },
                            Cell::text(st.fluid.clone().unwrap_or_else(|| "—".into())),
                        ];
                        row.extend([um.from_si(st.m), up.from_si(st.p), ut.from_si(st.t), uh.from_si(st.h), us.from_si(st.s)].map(Cell::num));
                        row.push(Cell::shown(&xq));
                        row.push(Cell::text(dt));
                        row.extend([ud.from_si(st.derived(Key::D)), us.from_si(st.derived(Key::Cp))].map(Cell::num));
                        s.rows.push(row);
                    }
                    sh.tables.push(s);
                }
                if !t.rows.is_empty() || !t.notes.is_empty() {
                    sh.tables.push(t);
                }
            }
            if !sh.tables.is_empty() {
                book.push(sh);
            }
        }
    }
    book
}

// ------------------------------------------------------------------ CSV

fn list_sep(sep: Separators) -> char {
    match sep {
        Separators::Point => ',',
        Separators::Comma => ';',
    }
}

/// Append a CSV field, quoted when it holds the separator, a quote or a
/// line break.
fn field(out: &mut String, s: &str, ls: char) {
    if s.contains([ls, '"', '\n', '\r']) {
        out.push('"');
        out.push_str(&s.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(s);
    }
}

/// Append a cell, its numbers with the decimal separator of `sep`.
fn cell_field(out: &mut String, c: &Cell, sep: Separators) {
    let ls = list_sep(sep);
    match c {
        Cell::Text(t) => field(out, t, ls),
        Cell::Num { text, .. } if sep == Separators::Comma => field(out, &text.replace('.', ","), ls),
        Cell::Num { text, .. } => field(out, text, ls),
        Cell::Empty => {}
    }
}

/// One table as CSV lines: header and rows (no title).
pub fn table_csv(t: &Table, sep: Separators) -> String {
    let mut out = String::new();
    push_table(&mut out, t, sep);
    out
}

fn push_table(out: &mut String, t: &Table, sep: Separators) {
    let ls = list_sep(sep);
    for (j, h) in t.head.iter().enumerate() {
        if j > 0 {
            out.push(ls);
        }
        field(out, h, ls);
    }
    if !t.head.is_empty() {
        out.push_str("\r\n");
    }
    for r in &t.rows {
        for (j, c) in r.iter().enumerate() {
            if j > 0 {
                out.push(ls);
            }
            cell_field(out, c, sep);
        }
        out.push_str("\r\n");
    }
}

/// The whole book as one CSV file: each table under a `# sheet: title`
/// line and its notes, tables separated by an empty line. A UTF-8 byte
/// order mark first, so that Excel reads the units (`°`, `³`) right.
pub fn book_csv(book: &Book, sep: Separators) -> String {
    let ls = list_sep(sep);
    let mut out = String::from("\u{feff}");
    let mut first = true;
    for sh in book {
        for t in &sh.tables {
            if !first {
                out.push_str("\r\n");
            }
            first = false;
            field(&mut out, &format!("# {}: {}", sh.name, t.title), ls);
            out.push_str("\r\n");
            for n in &t.notes {
                field(&mut out, &format!("# {n}"), ls);
                out.push_str("\r\n");
            }
            push_table(&mut out, t, sep);
        }
    }
    out
}

/// A file name from a sheet and table title: letters, digits, `-` and `_`.
pub fn file_stem(sheet: &str, title: &str) -> String {
    let mut s: String = format!("{sheet}_{title}").chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    s.trim_matches('_').to_string()
}

/// One CSV file per table: (file name, content). Names are made unique.
pub fn book_csv_files(book: &Book, sep: Separators) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for sh in book {
        for t in &sh.tables {
            let stem = file_stem(&sh.name, &t.title);
            let mut name = format!("{stem}.csv");
            let mut k = 2;
            while out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                name = format!("{stem}_{k}.csv");
                k += 1;
            }
            out.push((name, format!("\u{feff}{}", table_csv(t, sep))));
        }
    }
    out
}

// ------------------------------------------------------------------ XLSX

/// Excel number format showing a number as the app writes it: the same
/// decimals, scientific notation where the app uses it, a `+` kept.
fn xl_format(text: &str) -> String {
    let (plus, n, sci) = xl_shape(text);
    let mut f = String::from("0");
    if n > 0 {
        f.push('.');
        f.push_str(&"0".repeat(n));
    }
    if sci {
        f.push_str("E+00");
    }
    if plus {
        format!("+{f};-{f};{f}")
    } else {
        f
    }
}

/// What the format of a number depends on: a `+` shown, the decimals, and
/// whether it is in scientific notation.
fn xl_shape(text: &str) -> (bool, usize, bool) {
    let t = text.trim_start_matches(['+', '-']);
    let (mant, sci) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], true),
        None => (t, false),
    };
    let n = mant.find('.').map(|i| mant.len() - i - 1).unwrap_or(0);
    (text.starts_with('+'), n, sci)
}

/// Excel sheet name: at most 31 characters, none of `[]:*?/\`, unique.
fn sheet_name(name: &str, used: &[String]) -> String {
    let clean: String = name.chars().map(|c| if "[]:*?/\\".contains(c) { '_' } else { c }).collect();
    let base: String = clean.chars().take(31).collect();
    let mut n = base.clone();
    let mut k = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&n)) {
        let suffix = format!(" ({k})");
        n = format!("{}{suffix}", base.chars().take(31 - suffix.len()).collect::<String>());
        k += 1;
    }
    n
}

/// The book as an XLSX workbook: one worksheet per sheet, tables stacked
/// with their title in bold, the header underlined and one empty row
/// between tables.
pub fn book_xlsx(book: &Book) -> Result<Vec<u8>, String> {
    use rust_xlsxwriter::{Format, FormatAlign, FormatBorder, Workbook};
    let mut wb = Workbook::new();
    let title_f = Format::new().set_bold().set_font_size(12);
    let note_f = Format::new().set_italic().set_font_color(0x595959);
    let head_f = Format::new().set_bold().set_border_bottom(FormatBorder::Thin);
    let head_r = head_f.clone().set_align(FormatAlign::Right);
    let text_r = Format::new().set_align(FormatAlign::Right);
    // text after a number keeps a small gap from it
    let head_l = head_f.clone().set_indent(1);
    let text_l = Format::new().set_indent(1);
    let mut formats: std::collections::HashMap<(bool, usize, bool), Format> = std::collections::HashMap::new();
    let mut used: Vec<String> = Vec::new();
    for sh in book {
        let name = sheet_name(&sh.name, &used);
        used.push(name.clone());
        let ws = wb.add_worksheet();
        ws.set_name(&name).map_err(|e| e.to_string())?;
        let mut row: u32 = 0;
        for t in &sh.tables {
            ws.write_string_with_format(row, 0, &t.title, &title_f).map_err(|e| e.to_string())?;
            row += 1;
            for n in &t.notes {
                ws.write_string_with_format(row, 0, n, &note_f).map_err(|e| e.to_string())?;
                row += 1;
            }
            // columns holding numbers are right-aligned, header and text too
            let numeric: Vec<bool> =
                (0..t.head.len().max(t.rows.iter().map(|r| r.len()).max().unwrap_or(0))).map(|j| t.rows.iter().any(|r| matches!(r.get(j), Some(Cell::Num { .. })))).collect();
            for (j, h) in t.head.iter().enumerate() {
                ws.write_string_with_format(
                    row,
                    j as u16,
                    h,
                    if numeric[j] {
                        &head_r
                    } else if j > 0 {
                        &head_l
                    } else {
                        &head_f
                    },
                )
                .map_err(|e| e.to_string())?;
            }
            if !t.head.is_empty() {
                row += 1;
            }
            for r in &t.rows {
                for (j, c) in r.iter().enumerate() {
                    let col = j as u16;
                    match c {
                        Cell::Text(s) if numeric[j] => {
                            ws.write_string_with_format(row, col, s, &text_r).map_err(|e| e.to_string())?;
                        }
                        Cell::Text(s) if j > 0 => {
                            ws.write_string_with_format(row, col, s, &text_l).map_err(|e| e.to_string())?;
                        }
                        Cell::Text(s) => {
                            ws.write_string(row, col, s).map_err(|e| e.to_string())?;
                        }
                        Cell::Num { v, text } => {
                            let f = formats.entry(xl_shape(text)).or_insert_with(|| Format::new().set_num_format(xl_format(text)));
                            ws.write_number_with_format(row, col, *v, f).map_err(|e| e.to_string())?;
                        }
                        Cell::Empty => {}
                    }
                }
                row += 1;
            }
            row += 1;
        }
        // column widths from the text shown (header and cells; titles and
        // notes run over the empty cells to their right)
        let mut widths: Vec<usize> = Vec::new();
        for t in &sh.tables {
            let mut grow = |j: usize, s: &str| {
                if widths.len() <= j {
                    widths.resize(j + 1, 0);
                }
                widths[j] = widths[j].max(s.chars().count());
            };
            for (j, h) in t.head.iter().enumerate() {
                grow(j, h);
            }
            for r in &t.rows {
                for (j, c) in r.iter().enumerate() {
                    grow(
                        j,
                        match c {
                            Cell::Text(s) | Cell::Num { text: s, .. } => s,
                            Cell::Empty => "",
                        },
                    );
                }
            }
        }
        for (j, w) in widths.iter().enumerate() {
            ws.set_column_width(j as u16, (*w as f64 * 1.1 + 2.0).clamp(6.0, 60.0)).map_err(|e| e.to_string())?;
        }
    }
    wb.save_to_buffer().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        let mut t = Table::new("States", vec![head("State", ""), head("T", "C"), head("x", ""), head("note", "")]);
        t.rows.push(vec![Cell::num(1.0), Cell::shown("300.150"), Cell::shown("liquid"), Cell::text("a, b; \"c\"")]);
        t.rows.push(vec![Cell::num(2.0), Cell::shown("1.234e-8"), Cell::shown("+12.300"), Cell::Empty]);
        vec![Sheet { name: "Cycle".into(), tables: vec![t] }]
    }

    #[test]
    fn cells_from_shown_text() {
        assert_eq!(Cell::shown("300.150"), Cell::Num { v: 300.15, text: "300.150".into() });
        assert_eq!(Cell::shown("—"), Cell::Text("—".into()));
        assert_eq!(Cell::shown(" "), Cell::Empty);
        assert!(matches!(Cell::shown("+2.5"), Cell::Num { .. }));
    }

    #[test]
    fn csv_follows_the_editor_separators() {
        crate::numfmt::set_decimals(3);
        let us = book_csv(&book(), Separators::Point);
        assert!(us.starts_with('\u{feff}'));
        assert!(us.contains("State,T [C],x,note\r\n"), "{us}");
        assert!(us.contains("1.000,300.150,liquid,\"a, b; \"\"c\"\"\"\r\n"), "{us}");
        let es = book_csv(&book(), Separators::Comma);
        assert!(es.contains("State;T [C];x;note\r\n"), "{es}");
        assert!(es.contains("1,000;300,150;liquid;\"a, b; \"\"c\"\"\"\r\n"), "{es}");
        assert!(es.contains("2,000;1,234e-8;+12,300;\r\n"), "{es}");
        let files = book_csv_files(&book(), Separators::Comma);
        assert_eq!(files[0].0, "Cycle_States.csv");
    }

    #[test]
    fn excel_formats_show_the_same_decimals() {
        assert_eq!(xl_format("300.150"), "0.000");
        assert_eq!(xl_format("12"), "0");
        assert_eq!(xl_format("-1.234e-8"), "0.000E+00");
        assert_eq!(xl_format("+12.30"), "+0.00;-0.00;0.00");
        assert_eq!(sheet_name("a/b:c", &[]), "a_b_c");
        assert_eq!(sheet_name("Cycle", &["cycle".into()]), "Cycle (2)");
    }

    /// An array whose elements were typed in different units: every table
    /// gives it in the unit of its heading.
    #[test]
    fn array_columns_have_one_unit() {
        use crate::cycle::{state_table_with, CycleDiagram, CycleInputs, Link};
        let mut s = crate::app::Settings { text: "P[1] = 1 [bar]\nP[2] = 500 [kPa]\nT[1] = 300 [K]\nT[2] = 77 [C]\n".into(), ..Default::default() };
        let link = |k: u32| Link { id: k, from: (90, 0), to: (91, 0), state: Some(k as i64), color: None, fluid: "-".into(), label_t: None, label_off: None };
        s.cycle = CycleDiagram { links: vec![link(1), link(2)], state_vars: vec!["p".into(), "t".into()], ..Default::default() };
        let a = crate::analysis::run(crate::analysis::Request {
            gen: 1,
            text: s.text.clone(),
            opts: Default::default(),
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        });
        let du = s.units_for(&a.model);
        let role = |_: usize| "calc";
        let src = Source {
            a: &a,
            units: &du,
            unit_prefs: None,
            script: &s.text,
            init: &s.init,
            tables: &s.tables,
            opt: &s.opt,
            opt_result: None,
            opt_vars: &[],
            goal: None,
            cycle: &s.cycle,
            role: &role,
            reports: None,
        };
        let near = |x: f64, y: f64| assert!((x - y).abs() < 1e-9, "{x} != {y}");
        let book = collect(&src, Include::default());
        let t = book[0].tables.iter().find(|t| t.title == "Arrays").unwrap();
        assert_eq!(t.head, vec!["i", "P [bar]", "T [K]"]);
        let v = |r: usize, c: usize| match &t.rows[r][c] {
            Cell::Num { v, .. } => *v,
            c => panic!("{c:?}"),
        };
        near(v(1, 1), 5.0);
        near(v(1, 2), 350.15);
        let inp = CycleInputs { analysis: &a, display_units: &du, unit_prefs: None, script: &s.text };
        let st = state_table_with(&s.cycle, &inp, crate::studies_ui::fmt_full);
        let col = |n: &str| st.heads.iter().position(|h| h.0 == n).unwrap();
        assert_eq!(st.heads[col("P")].1, "bar");
        near(st.rows[1].1[col("P")].parse().unwrap(), 5.0);
        near(st.rows[1].1[col("T")].parse().unwrap(), 350.15);
    }

    /// Every template: the tables of its solved model, parametric tables
    /// and an optimisation, as XLSX and CSV in both locales (written to
    /// `$DF_TABLES_OUT` when set).
    #[test]
    fn templates_export_their_tables() {
        use crate::analysis::{run, Request};
        let dir = std::env::var("DF_TABLES_OUT").ok();
        crate::numfmt::set_decimals(3);
        for t in &crate::templates::ALL {
            let mut s = crate::app::Settings::default();
            s.text = t.script.to_string();
            s.cycle = (t.diagram)();
            (t.studies)(&mut s);
            let a = run(Request {
                gen: 1,
                text: s.text.clone(),
                opts: dfcore::CompileOptions { unit_system: Some(s.unit_system.clone()), check_fluids: true, files: Default::default() },
                solve: true,
                solve_opts: Default::default(),
                warm: None,
                fallback: None,
                init: Default::default(),
            });
            let du = s.units_for(&a.model);
            for table in &mut s.tables {
                let _ = table.solve_now(&a, &du);
            }
            // an optimisation of the first KPI over the first input, if any
            let m = &a.model;
            let opt = s.cycle.kpis.first().and_then(|k| m.var(&k.var)).zip(s.tables.first().and_then(|t| t.inputs.first()).and_then(|n| m.var(n)));
            let mut opt_vars = Vec::new();
            let opt_result = opt.and_then(|(obj, x)| {
                let sol = a.solution.as_ref()?;
                let x0 = sol.x[x as usize];
                let spec = dfcore::studies::OptSpec {
                    objective: obj,
                    maximize: true,
                    vars: vec![(x, 0.8 * x0, 1.2 * x0)],
                    method: dfcore::studies::OptMethod::Brent,
                    max_evals: 30,
                    tol: 1e-6,
                };
                let (mu, d) = crate::studies_ui::conv(m, &du, x);
                let name = m.vars[x as usize].name.clone();
                s.opt.objective = m.vars[obj as usize].name.clone();
                s.opt.method = spec.method;
                s.opt.vars = vec![(name.clone(), crate::numfmt::fmt(mu.convert(0.8 * x0, &d)), crate::numfmt::fmt(mu.convert(1.2 * x0, &d)))];
                opt_vars.push(name);
                dfcore::studies::optimize(m, &spec, &Default::default(), Some(&sol.x)).ok().map(crate::studies_ui::OptOutcome::from)
            });
            let role = |_: usize| "calc";
            let src = Source {
                a: &a,
                units: &du,
                unit_prefs: None,
                script: &s.text,
                init: &s.init,
                tables: &s.tables,
                opt: &s.opt,
                opt_result: opt_result.as_ref(),
                opt_vars: &opt_vars,
                goal: None,
                cycle: &s.cycle,
                role: &role,
                reports: None,
            };
            let book = collect(&src, Include::default());
            let names: Vec<&str> = book.iter().map(|s| s.name.as_str()).collect();
            assert!(names.contains(&"Variables") && names.contains(&"Cycle") && names.contains(&"Components"), "{}: {names:?}", t.name);
            let xlsx = book_xlsx(&book).unwrap();
            let us = book_csv(&book, Separators::Point);
            let es = book_csv(&book, Separators::Comma);
            assert!(us.contains("# Cycle: States") && es.contains("# Cycle: States"));
            if let Some(d) = &dir {
                let stem = t.name.replace(' ', "_");
                std::fs::write(format!("{d}/{stem}.xlsx"), xlsx).unwrap();
                std::fs::write(format!("{d}/{stem}_en.csv"), us).unwrap();
                std::fs::write(format!("{d}/{stem}_es.csv"), es).unwrap();
            }
        }
    }

    #[test]
    fn xlsx_is_a_zip() {
        let b = book_xlsx(&book()).unwrap();
        assert_eq!(&b[..2], b"PK");
        if let Ok(dir) = std::env::var("DF_TABLES_OUT") {
            std::fs::write(format!("{dir}/unit.xlsx"), &b).unwrap();
        }
    }
}
