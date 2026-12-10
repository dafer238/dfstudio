//! Full project report as a vector PDF, in the order a model is built,
//! studied and solved: equations, initial values, results (variables and
//! arrays), parametric tables, goal seek and optimisation, plots, the cycle
//! (flowsheet, KPIs and states) and a breakdown of every component (streams,
//! results and charts).
//!
//! Content flows from page to page without forced breaks, so that short
//! sections share a page; long narrow tables are set in several columns and
//! wide ones are split into column groups that repeat the first column.
//! Tables are the ones of *Export > Tables* ([`crate::tables`]), so the
//! values match the app: display units (or the model units, when
//! [`ReportOpts::model_units`] is set) and the decimals of *View > Numbers*.

use crate::figure::Figure;
use crate::pdf::{self, Align, Pdf, Rgb};
use crate::tables::{Cell, Table};
use crate::varname::Seg;

const BLACK: Rgb = [0, 0, 0];
const GREY: Rgb = [105, 105, 105];
const RULE: Rgb = [150, 150, 150];
const SHADE: Rgb = [242, 242, 242];
const ACCENT: Rgb = [0, 70, 140];

/// Paper sizes in points (portrait).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Paper {
    A4,
    A3,
    A5,
    Letter,
    Legal,
}

impl Paper {
    pub const ALL: [Paper; 5] = [Paper::A4, Paper::A3, Paper::A5, Paper::Letter, Paper::Legal];
    pub fn label(self) -> &'static str {
        match self {
            Paper::A4 => "A4 (210 × 297 mm)",
            Paper::A3 => "A3 (297 × 420 mm)",
            Paper::A5 => "A5 (148 × 210 mm)",
            Paper::Letter => "Letter (8.5 × 11 in)",
            Paper::Legal => "Legal (8.5 × 14 in)",
        }
    }
    fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (595.28, 841.89),
            Paper::A3 => (841.89, 1190.55),
            Paper::A5 => (419.53, 595.28),
            Paper::Letter => (612.0, 792.0),
            Paper::Legal => (612.0, 1008.0),
        }
    }
}

/// Report settings, kept with the project.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ReportOpts {
    pub paper: Paper,
    pub landscape: bool,
    pub equations: bool,
    pub initial: bool,
    pub results: bool,
    pub parametric: bool,
    pub studies: bool,
    pub plots: bool,
    pub cycle: bool,
    pub components: bool,
    /// Charts of the components (T-s, T-Q, energy chain).
    pub component_charts: bool,
    /// Values in the model units instead of the display units.
    pub model_units: bool,
}

impl Default for ReportOpts {
    fn default() -> Self {
        ReportOpts {
            paper: Paper::A4,
            landscape: false,
            equations: true,
            initial: true,
            results: true,
            parametric: true,
            studies: true,
            plots: true,
            cycle: true,
            components: true,
            component_charts: true,
            model_units: false,
        }
    }
}

impl ReportOpts {
    /// The table groups the report needs.
    pub fn include(&self) -> crate::tables::Include {
        crate::tables::Include {
            variables: self.results,
            initial: self.initial,
            parametric: self.parametric,
            studies: self.studies,
            cycle: self.cycle,
            components: self.components,
        }
    }
}

/// What goes into the report besides the tables.
pub struct Content {
    pub title: String,
    /// Line under the title: unit system, solve status.
    pub subtitle: String,
    pub script: String,
    pub book: crate::tables::Book,
    /// Plots of the Plots tab, rendered in the current plot style.
    pub plots: Vec<(String, Figure)>,
    /// Optimisation history, when there is one.
    pub opt_plot: Option<Figure>,
    /// Flowsheet.
    pub diagram: Option<Figure>,
    /// Charts of each component, by component title.
    pub charts: Vec<(String, Vec<Figure>)>,
}

// ------------------------------------------------------------------ layout

struct Doc {
    pdf: Pdf,
    w: f32,
    h: f32,
    m: f32,
    y: f32,
    section: usize,
    started: bool,
}

impl Doc {
    fn new(opts: &ReportOpts, title: &str) -> Doc {
        let (pw, ph) = opts.paper.size();
        let (w, h) = if opts.landscape { (ph, pw) } else { (pw, ph) };
        let m = if w < 450.0 { 32.0 } else { 42.0 };
        Doc { pdf: Pdf::new(w, h, title), w, h, m, y: m, section: 0, started: false }
    }
    fn width(&self) -> f32 {
        self.w - 2.0 * self.m
    }
    /// Lowest y content may reach (the footer is below).
    fn bottom(&self) -> f32 {
        self.h - self.m - 6.0
    }
    fn page(&mut self) -> &mut pdf::Page {
        self.pdf.current()
    }
    fn new_page(&mut self) {
        self.pdf.page();
        self.y = self.m;
        self.started = true;
    }
    /// Start a new page unless `h` points fit below the cursor.
    fn need(&mut self, h: f32) {
        if !self.started || self.y + h > self.bottom() {
            self.new_page();
        }
    }
    fn gap(&mut self, h: f32) {
        if self.y > self.m + 1.0 {
            self.y += h;
        }
    }
    /// Numbered section heading; it stays with at least `keep` points of
    /// what follows.
    fn section(&mut self, title: &str, keep: f32) {
        self.section += 1;
        self.gap(10.0);
        self.need(26.0 + keep);
        let (m, y, w) = (self.m, self.y, self.width());
        let n = self.section;
        let p = self.page();
        p.text(m, y + 12.0, 12.5, &format!("{n}  {title}"), true, Align::Left, ACCENT);
        p.line([m, y + 17.0], [m + w, y + 17.0], 0.6, ACCENT);
        self.y += 26.0;
    }
    fn subheading(&mut self, segs: &[Seg], keep: f32) {
        self.gap(5.0);
        self.need(15.0 + keep);
        let (m, y) = (self.m, self.y);
        self.page().rich(m, y + 9.0, 9.5, segs, true, Align::Left, BLACK);
        self.y += 14.0;
    }
    /// Wrapped paragraph.
    fn para(&mut self, text: &str, size: f32, color: Rgb) {
        let lh = size * 1.3;
        for line in wrap(text, size, self.width()) {
            self.need(lh);
            let (m, y) = (self.m, self.y);
            self.page().text(m, y + size, size, &line, false, Align::Left, color);
            self.y += lh;
        }
    }

    // -------------------------------------------------------------- tables

    /// A table, set as compactly as the page allows: several side-by-side
    /// columns for long narrow tables, groups of columns (each repeating
    /// the first) for wide ones, the header repeated on each page.
    fn table(&mut self, t: &Table) {
        if t.rows.is_empty() {
            return;
        }
        let ncol = t.head.len().max(t.rows.iter().map(|r| r.len()).max().unwrap_or(0));
        let unit_col: Vec<bool> = (0..ncol).map(|j| t.head.get(j).is_some_and(|h| h == "Unit")).collect();
        let numeric: Vec<bool> = (0..ncol).map(|j| t.rows.iter().any(|r| matches!(r.get(j), Some(Cell::Num { .. })))).collect();
        let avail = self.width();
        // natural widths at the base size, then a smaller size if needed
        let pad = 4.0;
        let widths_at = |fs: f32| -> Vec<f32> {
            (0..ncol)
                .map(|j| {
                    let hw = t.head.get(j).map(|h| pdf::rich_width(&crate::varname::head_segs(h), fs, true)).unwrap_or(0.0);
                    let cw = t
                        .rows
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !t.groups.contains(i))
                        .map(|(_, r)| r.get(j).map(|c| pdf::rich_width(&cell_segs(c, unit_col[j]), fs, false)).unwrap_or(0.0))
                        .fold(0.0, f32::max);
                    // notes are wrapped rather than widening the table
                    hw.max(cw.min(avail * 0.4)) + 2.0 * pad
                })
                .collect()
        };
        let mut fs = 7.5;
        let mut widths = widths_at(fs);
        while widths.iter().sum::<f32>() > avail && fs > 6.0 {
            fs -= 0.25;
            widths = widths_at(fs);
        }
        // column groups that fit the width; the first column is repeated
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = vec![0];
        let mut cw = widths[0];
        for j in 1..ncol {
            if cw + widths[j] > avail && cur.len() > 1 {
                groups.push(std::mem::replace(&mut cur, vec![0, j]));
                cw = widths[0] + widths[j];
            } else {
                cur.push(j);
                cw += widths[j];
            }
        }
        groups.push(cur);
        let multi = groups.len() > 1;
        for (gi, g) in groups.iter().enumerate() {
            if multi {
                self.need(30.0);
                let (m, y) = (self.m, self.y);
                self.page().text(m, y + 7.0, 6.5, &format!("columns {} of {}", gi + 1, groups.len()), false, Align::Left, GREY);
                self.y += 9.0;
            }
            self.table_part(t, g, &widths, &numeric, &unit_col, fs);
        }
    }

    fn table_part(&mut self, t: &Table, cols: &[usize], widths: &[f32], numeric: &[bool], unit_col: &[bool], fs: f32) {
        let tw: f32 = cols.iter().map(|&j| widths[j]).sum();
        let gap = 14.0;
        let avail = self.width();
        // side-by-side copies for long narrow tables
        let copies = (((avail + gap) / (tw + gap)).floor() as usize).clamp(1, 3);
        let copies = if t.rows.len() >= 12 { copies } else { 1 };
        let rh = fs * 1.55;
        let hh = rh + 2.0;
        let mut row = 0;
        while row < t.rows.len() {
            self.need(hh + rh * 3.0);
            let per = (((self.bottom() - self.y - hh) / rh).floor() as usize).max(1);
            let left = t.rows.len() - row;
            // balance the rows across the copies on this page (at least
            // 6 rows each)
            let k = copies.min(left.div_ceil(6)).max(1);
            let per = if left <= per * k { left.div_ceil(k) } else { per };
            let y0 = self.y;
            let mut ymax = y0;
            for c in 0..k {
                if row >= t.rows.len() {
                    break;
                }
                let x0 = self.m + c as f32 * (tw + gap);
                let end = (row + per).min(t.rows.len());
                let y = self.draw_rows(t, row..end, cols, widths, numeric, unit_col, fs, x0, y0);
                ymax = ymax.max(y);
                row = end;
            }
            self.y = ymax;
            if row < t.rows.len() {
                self.new_page();
            }
        }
        self.y += 4.0;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rows(&mut self, t: &Table, rows: std::ops::Range<usize>, cols: &[usize], widths: &[f32], numeric: &[bool], unit_col: &[bool], fs: f32, x0: f32, y0: f32) -> f32 {
        let rh = fs * 1.55;
        let pad = 4.0;
        let tw: f32 = cols.iter().map(|&j| widths[j]).sum();
        let p = self.pdf.current();
        let mut y = y0;
        // header
        let mut x = x0;
        for &j in cols {
            if let Some(h) = t.head.get(j) {
                let segs = crate::varname::head_segs(h);
                let segs = if unit_col[j] { vec![Seg::Text(h.as_str())] } else { segs };
                if numeric[j] {
                    p.rich(x + widths[j] - pad, y + rh * 0.72, fs, &segs, true, Align::Right, BLACK);
                } else {
                    p.rich(x + pad, y + rh * 0.72, fs, &segs, true, Align::Left, BLACK);
                }
            }
            x += widths[j];
        }
        y += rh + 1.0;
        p.line([x0, y - 1.0], [x0 + tw, y - 1.0], 0.5, BLACK);
        let mut n = 0;
        for i in rows {
            let r = &t.rows[i];
            if t.groups.contains(&i) {
                if let Some(Cell::Text(g)) = r.first() {
                    p.text(x0 + pad, y + rh * 0.78, fs, g, true, Align::Left, GREY);
                }
                y += rh;
                n = 0;
                continue;
            }
            if n % 2 == 1 {
                p.rect(x0, y, tw, rh, 0.0, None, Some(SHADE));
            }
            n += 1;
            let mut x = x0;
            for &j in cols {
                if let Some(c) = r.get(j) {
                    let segs = cell_segs(c, unit_col[j]);
                    // a long text is cut to its column
                    let mut segs = segs;
                    let fit = widths[j] - 2.0 * pad;
                    let cut;
                    if pdf::rich_width(&segs, fs, false) > fit + 0.5 {
                        cut = ellipsis(&crate::varname::concat(&segs), fs, fit);
                        segs = vec![Seg::Text(cut.as_str())];
                    }
                    if numeric[j] {
                        p.rich(x + widths[j] - pad, y + rh * 0.72, fs, &segs, false, Align::Right, BLACK);
                    } else {
                        p.rich(x + pad, y + rh * 0.72, fs, &segs, false, Align::Left, BLACK);
                    }
                }
                x += widths[j];
            }
            y += rh;
        }
        p.line([x0, y], [x0 + tw, y], 0.4, RULE);
        y
    }

    // -------------------------------------------------------------- figures

    /// Figures in a grid of `per_row` cells, scaled to the cell width (at
    /// most their natural size), each row kept on one page.
    fn figures(&mut self, figs: &[(String, &Figure)], per_row: usize) {
        let gap = 12.0;
        let cell = (self.width() - gap * (per_row - 1) as f32) / per_row as f32;
        for chunk in figs.chunks(per_row) {
            let scale = |f: &Figure| (cell / f.w).min(1.0);
            let caption = chunk.iter().any(|(c, _)| !c.is_empty());
            let cap_h = if caption { 11.0 } else { 0.0 };
            let row_h = chunk.iter().map(|(_, f)| f.h * scale(f)).fold(0.0, f32::max) + cap_h;
            self.need(row_h + 4.0);
            let y0 = self.y;
            for (k, (cap, f)) in chunk.iter().enumerate() {
                let s = scale(f);
                let x = self.m + k as f32 * (cell + gap) + (cell - f.w * s) / 2.0;
                let p = self.pdf.current();
                crate::figure::draw_pdf(f, p, [x, y0], s);
                if !cap.is_empty() {
                    let cx = self.m + k as f32 * (cell + gap) + cell / 2.0;
                    let segs = crate::varname::head_segs(cap);
                    p.rich(cx, y0 + f.h * s + 8.5, 7.5, &segs, false, Align::Center, GREY);
                }
            }
            self.y = y0 + row_h + 8.0;
        }
    }

    /// Height of a row of figures as [`Doc::figures`] sets it.
    fn figure_row_h(&self, row: &[(String, &Figure)], per_row: usize) -> f32 {
        let gap = 12.0;
        let cell = (self.width() - gap * (per_row - 1) as f32) / per_row as f32;
        let cap = if row.iter().any(|(c, _)| !c.is_empty()) { 11.0 } else { 0.0 };
        row.iter().map(|(_, f)| f.h * (cell / f.w).min(1.0)).fold(0.0, f32::max) + cap + 4.0
    }

    /// One figure across the width, at most `max_h` high.
    fn wide_figure(&mut self, f: &Figure, max_h: f32) {
        let s = (self.width() / f.w).min(max_h / f.h).min(1.5);
        self.need(f.h * s + 4.0);
        let x = self.m + (self.width() - f.w * s) / 2.0;
        let y = self.y;
        crate::figure::draw_pdf(f, self.pdf.current(), [x, y], s);
        self.y += f.h * s + 8.0;
    }

    // -------------------------------------------------------------- code

    fn code(&mut self, script: &str) {
        let fs = 7.0;
        let lh = fs * 1.3;
        let cw = fs * 0.6;
        let lines: Vec<&str> = script.lines().collect();
        let nw = (lines.len().max(1).to_string().len() as f32 + 1.0) * cw;
        let max_chars = (((self.width() - nw) / cw).floor() as usize).max(20);
        for (i, line) in lines.iter().enumerate() {
            let line = line.replace('\t', "    ");
            let chunks: Vec<String> = if line.is_empty() { vec![String::new()] } else { line.chars().collect::<Vec<_>>().chunks(max_chars).map(|c| c.iter().collect()).collect() };
            let comment = {
                let t = line.trim_start();
                t.starts_with('"') || t.starts_with("//") || t.starts_with('{')
            };
            for (k, c) in chunks.iter().enumerate() {
                self.need(lh);
                let (m, y) = (self.m, self.y);
                let p = self.page();
                if k == 0 {
                    p.text(m + nw - cw, y + fs, fs - 0.5, &(i + 1).to_string(), false, Align::Right, RULE);
                }
                p.mono(m + nw, y + fs, fs, c, if comment { GREY } else { BLACK });
                self.y += lh;
            }
        }
    }

    // -------------------------------------------------------------- finish

    fn finish(mut self, title: &str) -> Vec<u8> {
        let n = self.pdf.pages_mut().len();
        let (m, w, h) = (self.m, self.w, self.h);
        for (i, p) in self.pdf.pages_mut().iter_mut().enumerate() {
            let y = h - m * 0.55;
            p.line([m, y - 9.0], [w - m, y - 9.0], 0.3, RULE);
            p.text(m, y, 7.0, &format!("DeltaF Studio {} · {title}", env!("CARGO_PKG_VERSION")), false, Align::Left, GREY);
            p.text(w - m, y, 7.0, &format!("{} / {n}", i + 1), false, Align::Right, GREY);
        }
        self.pdf.finish()
    }
}

/// The segments a cell is drawn with: names typeset, units formatted.
fn cell_segs(c: &Cell, unit: bool) -> Vec<Seg<'_>> {
    match c {
        Cell::Num { text, .. } => vec![Seg::Text(text.as_str())],
        Cell::Text(t) if unit => vec![Seg::Unit(t.as_str())],
        Cell::Text(t) => crate::varname::head_segs(t),
        Cell::Empty => Vec::new(),
    }
}

/// Text cut to `w` points with an ellipsis.
fn ellipsis(s: &str, size: f32, w: f32) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if pdf::text_width(&format!("{out}{c}…"), size, false) > w {
            out.push('…');
            return out;
        }
        out.push(c);
    }
    out
}

/// Lines of at most `w` points for the subtitle of the title block: its
/// parts (separated by " · ") kept whole on a line where they fit, a part
/// longer than a line broken at spaces.
fn subtitle_lines(text: &str, size: f32, w: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for part in text.split(" · ") {
        let cand = if cur.is_empty() { part.to_string() } else { format!("{cur} · {part}") };
        if pdf::text_width(&cand, size, false) <= w || cur.is_empty() && pdf::text_width(part, size, false) <= w {
            cur = cand;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if pdf::text_width(part, size, false) <= w {
            cur = part.to_string();
        } else {
            let mut ws = wrap(part, size, w);
            cur = ws.pop().unwrap_or_default();
            lines.extend(ws);
        }
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Lines of at most `w` points, broken at spaces.
fn wrap(text: &str, size: f32, w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ') {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if pdf::text_width(&cand, size, false) > w && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            } else {
                cur = cand;
            }
        }
        lines.push(cur);
    }
    lines
}

/// Today's date (UTC) as YYYY-MM-DD.
pub fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // civil from days (H. Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

// ------------------------------------------------------------------ report

/// Tables of a sheet of the book (empty when the sheet is not there).
fn sheet<'b>(book: &'b crate::tables::Book, name: &str) -> &'b [Table] {
    book.iter().find(|s| s.name == name).map(|s| s.tables.as_slice()).unwrap_or(&[])
}

/// The report as PDF bytes.
pub fn build(c: &Content, opts: &ReportOpts) -> Vec<u8> {
    let mut d = Doc::new(opts, &c.title);
    d.new_page();
    // title block
    {
        let (m, w) = (d.m, d.width());
        let date = today();
        // the subtitle wraps short of the date, at its " · " separators
        // first, so that a long one never runs under the date
        let sub_w = w - pdf::text_width(&date, 8.5, false) - 12.0;
        let sub = subtitle_lines(&c.subtitle, 8.5, sub_w);
        let p = d.page();
        p.text(m, m + 16.0, 18.0, &c.title, true, Align::Left, BLACK);
        for (i, l) in sub.iter().enumerate() {
            p.text(m, m + 30.0 + 11.0 * i as f32, 8.5, l, false, Align::Left, GREY);
        }
        p.text(m + w, m + 30.0, 8.5, &date, false, Align::Right, GREY);
        let rule = m + 36.0 + 11.0 * (sub.len().max(1) - 1) as f32;
        p.line([m, rule], [m + w, rule], 0.8, BLACK);
        d.y = rule + 8.0;
    }
    let figs_per_row = if d.width() > 700.0 {
        3
    } else if d.width() > 420.0 {
        2
    } else {
        1
    };

    if opts.equations && !c.script.trim().is_empty() {
        d.section("Equations", 40.0);
        d.code(&c.script);
    }
    let vars = sheet(&c.book, "Variables");
    if opts.initial {
        d.section("Initial values", 30.0);
        match vars.iter().find(|t| t.title == "Initial values") {
            Some(t) => d.table(t),
            None => d.para("No guesses or bounds set: the solver starts from the last solution or from automatic values.", 8.0, GREY),
        }
    }
    if opts.results {
        let res: Vec<&Table> = vars.iter().filter(|t| t.title != "Initial values").collect();
        if !res.is_empty() {
            d.section("Results", 40.0);
            for t in res {
                d.subheading(&[Seg::Text(t.title.as_str())], 50.0);
                for n in &t.notes {
                    d.para(n, 8.0, [200, 30, 30]);
                }
                d.table(t);
            }
        }
    }
    let par = sheet(&c.book, "Parametric");
    if opts.parametric && !par.is_empty() {
        d.section("Parametric tables", 40.0);
        for t in par {
            d.subheading(&[Seg::Text(t.title.as_str())], 50.0);
            for n in &t.notes {
                d.para(n, 8.0, GREY);
            }
            d.table(t);
        }
    }
    let st = sheet(&c.book, "Optimisation");
    if opts.studies && !st.is_empty() {
        d.section("Goal seek and optimisation", 40.0);
        for t in st.iter().filter(|t| t.title != "Optimisation history") {
            d.subheading(&[Seg::Text(t.title.as_str())], 50.0);
            for n in &t.notes {
                d.para(n, 8.0, GREY);
            }
            d.table(t);
        }
        if let Some(f) = &c.opt_plot {
            d.figures(&[("Best objective after each evaluation".to_string(), f)], figs_per_row);
        }
    }
    if opts.plots && !c.plots.is_empty() {
        let figs: Vec<(String, &Figure)> = c.plots.iter().map(|(n, f)| (n.clone(), f)).collect();
        let keep = d.figure_row_h(&figs[..figs.len().min(figs_per_row)], figs_per_row);
        d.section("Plots", keep);
        d.figures(&figs, figs_per_row);
    }
    let cy = sheet(&c.book, "Cycle");
    if opts.cycle && (c.diagram.is_some() || !cy.is_empty()) {
        let max_h = (d.bottom() - d.m) * 0.55;
        let keep = c.diagram.as_ref().map(|f| f.h * (d.width() / f.w).min(max_h / f.h).min(1.5) + 8.0).unwrap_or(60.0);
        d.section("Cycle", keep);
        if let Some(f) = &c.diagram {
            d.wide_figure(f, max_h);
        }
        for t in cy {
            d.subheading(&[Seg::Text(t.title.as_str())], 50.0);
            d.table(t);
        }
    }
    let comps = sheet(&c.book, "Components");
    if opts.components && !comps.is_empty() {
        d.section("Components", 60.0);
        // each component: its streams table, then its results table (the
        // book holds them in that order), then its charts
        let mut i = 0;
        while i < comps.len() {
            let (streams, results) =
                if comps[i].title.ends_with(": streams") { (Some(&comps[i]), comps.get(i + 1).filter(|t| !t.title.ends_with(": streams"))) } else { (None, Some(&comps[i])) };
            i += streams.is_some() as usize + results.is_some() as usize;
            let title = results.map(|t| t.title.clone()).or_else(|| streams.map(|t| t.title.trim_end_matches(": streams").to_string())).unwrap_or_default();
            d.subheading(&[Seg::Text(title.as_str())], 50.0);
            if let Some(t) = results {
                for n in &t.notes {
                    d.para(n, 7.5, if n.starts_with("Warning") { [200, 30, 30] } else { GREY });
                }
            }
            if let Some(t) = streams {
                d.table(t);
            }
            if let Some(t) = results {
                d.component_results(t);
            }
            if opts.component_charts {
                if let Some((_, figs)) = c.charts.iter().find(|(n, _)| *n == title) {
                    let figs: Vec<(String, &Figure)> = figs.iter().map(|f| (String::new(), f)).collect();
                    d.figures(&figs, figs_per_row.max(2));
                }
            }
        }
    }
    d.finish(&c.title)
}

impl Doc {
    /// Results of a component (Section, Quantity, Value, Unit, Note), set
    /// as one table with a heading row for each section.
    fn component_results(&mut self, t: &Table) {
        let mut part = Table::new(t.title.clone(), t.head[1..].to_vec());
        let mut last: Option<String> = None;
        for r in &t.rows {
            let sec = match r.first() {
                Some(Cell::Text(s)) => s.clone(),
                _ => String::new(),
            };
            if last.as_ref() != Some(&sec) {
                part.groups.push(part.rows.len());
                part.rows.push(vec![Cell::Text(sec.clone())]);
                last = Some(sec);
            }
            part.rows.push(r[1..].to_vec());
        }
        self.table(&part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil() {
        let t = today();
        assert_eq!(t.len(), 10);
        assert!(t.starts_with("20"));
    }

    #[test]
    fn subtitle_wraps_at_its_separators() {
        let w = pdf::text_width("unit system: SI · 276 equations", 8.5, false) + 0.1;
        let l = subtitle_lines("unit system: SI · 276 equations · solved, max. residual 2e-11", 8.5, w);
        assert_eq!(l, vec!["unit system: SI · 276 equations", "solved, max. residual 2e-11"]);
        assert!(l.iter().all(|s| pdf::text_width(s, 8.5, false) <= w));
        assert_eq!(subtitle_lines("short", 8.5, 500.0), vec!["short"]);
    }

    #[test]
    fn wraps_at_spaces() {
        let l = wrap("aaa bbb ccc ddd", 10.0, pdf::text_width("aaa bbb", 10.0, false) + 0.1);
        assert_eq!(l, vec!["aaa bbb", "ccc ddd"]);
    }
}
