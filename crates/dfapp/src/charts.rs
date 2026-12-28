//! Chart types of the Plots tab besides x-y plots and property diagrams:
//! bar charts (grouped, stacked, 100 %), waterfall (cascade) charts, pie
//! and donut charts, scatter plots coloured by a variable, histograms, box
//! and violin plots, and contour maps / heat maps. Each chart is built as a
//! [`PlotSpec`], which the screen ([`crate::chartview`]), the figure export
//! ([`crate::figplot::render`]) and the Python export draw alike, so what
//! is seen is what is exported.
//!
//! Every chart reads any data: the columns of a parametric table, the
//! arrays of the solution or the optimisation history, or values typed as
//! expressions of the solution's variables ([`crate::expr`]).
//!
//! Statistics follow the usual definitions, as numpy and matplotlib use
//! them: quartiles by linear interpolation between order statistics
//! (Hyndman & Fan, 1996, definition 7); box-plot whiskers at the furthest
//! data within 1.5 IQR of the quartiles (Tukey, 1977); histogram bins by
//! the larger of the Sturges (1926) and Freedman–Diaconis (1981) counts
//! (numpy's "auto"); violins as Gaussian kernel density estimates with
//! Scott's (1992) or Silverman's (1986) bandwidth.

use crate::cmap::Cmap;
use crate::expr::Scope;
use crate::figplot::{owned, ColorbarSpec, Lbl, PatchSpec, PlotSpec, SeriesSpec, TextSpec};
use crate::figure::HAlign;
use crate::plots::{Column, LineKind, Marker, PlotDef, PlotInputs, PlotKind, Series};
use crate::plotstyle::PlotStyle;
use crate::varname;
use eframe::egui::{self, RichText};

// ------------------------------------------------------------------ options

/// Where the values of a bar, waterfall or pie chart come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum DataMode {
    /// Values typed as expressions of the solution's variables.
    #[default]
    Values,
    /// Rows of a table (parametric table, arrays, optimisation history).
    Columns,
}

/// Kind of a waterfall step.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Step {
    /// A bar from zero to the value; the running total starts there.
    Start,
    /// Adds the value to the running total.
    #[default]
    Add,
    /// Subtracts the value from the running total.
    Subtract,
    /// A bar from zero to the running total (subtotal or result).
    Total,
}

impl Step {
    const ALL: [Step; 4] = [Step::Start, Step::Add, Step::Subtract, Step::Total];
    fn label(self) -> &'static str {
        match self {
            Step::Start => "Start",
            Step::Add => "+ Add",
            Step::Subtract => "− Subtract",
            Step::Total => "= Total",
        }
    }
}

/// A labelled value: a bar category, a waterfall step, a pie slice.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Item {
    pub label: String,
    /// One expression per series (bars); waterfalls and pies use the first.
    pub exprs: Vec<String>,
    /// Colour; `None`: the style's colour of its place.
    pub color: Option<[u8; 3]>,
    /// Opacity of its bar or slice (1: opaque).
    pub alpha: f32,
    pub step: Step,
    /// Pie: slice pulled out by this fraction of the radius.
    pub explode: f32,
}

impl Default for Item {
    fn default() -> Self {
        Item { label: String::new(), exprs: Vec::new(), color: None, alpha: 1.0, step: Step::default(), explode: 0.0 }
    }
}

impl Item {
    pub fn new(label: &str, expr: &str) -> Self {
        Item { label: label.into(), exprs: vec![expr.into()], ..Default::default() }
    }
    fn expr(&self, k: usize) -> &str {
        self.exprs.get(k).map(String::as_str).unwrap_or("")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BarLayout {
    #[default]
    Grouped,
    Stacked,
    /// Stacked, each category scaled to 100 %.
    Percent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    None,
    Ascending,
    Descending,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum LabelPos {
    /// Beyond the end of the bar (outside the slice).
    #[default]
    Outside,
    /// Inside, near the end of the bar (inside the slice).
    Inside,
    Center,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct BarOpts {
    pub layout: BarLayout,
    pub horizontal: bool,
    /// Width of a group of bars as a fraction of the category spacing.
    pub width: f32,
    /// Space between the bars of a group (fraction of a bar).
    pub gap: f32,
    /// Outline of the bars (pt; 0: none).
    pub edge: f32,
    pub edge_color: [u8; 3],
    pub values: bool,
    pub label_pos: LabelPos,
    /// Decimals of the values (-1: automatic).
    pub decimals: i32,
    pub sort: Sort,
    /// A single series coloured bar by bar (by the item colours).
    pub per_bar_colors: bool,
    /// Categories of a table: text before the row's x value.
    pub cat_prefix: String,
}

impl Default for BarOpts {
    fn default() -> Self {
        BarOpts {
            layout: BarLayout::Grouped,
            horizontal: false,
            width: 0.8,
            gap: 0.0,
            edge: 0.0,
            edge_color: [0, 0, 0],
            values: false,
            label_pos: LabelPos::Outside,
            decimals: -1,
            sort: Sort::None,
            per_bar_colors: true,
            cat_prefix: String::new(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct WaterfallOpts {
    pub up: [u8; 3],
    pub down: [u8; 3],
    pub total: [u8; 3],
    /// Opacities of the increase, decrease and total colours.
    pub alpha: [f32; 3],
    pub connectors: bool,
    pub values: bool,
    pub decimals: i32,
    pub width: f32,
    pub horizontal: bool,
    /// Outline of the bars (pt; 0: none).
    pub edge: f32,
}

impl Default for WaterfallOpts {
    fn default() -> Self {
        WaterfallOpts {
            up: [0, 158, 115],
            down: [213, 94, 0],
            total: [0, 114, 178],
            alpha: [1.0; 3],
            connectors: true,
            values: true,
            decimals: -1,
            width: 0.6,
            horizontal: false,
            edge: 0.0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PieText {
    None,
    Name,
    #[default]
    Percent,
    Value,
    NamePercent,
    NameValue,
}

impl PieText {
    const ALL: [PieText; 6] = [PieText::None, PieText::Name, PieText::Percent, PieText::Value, PieText::NamePercent, PieText::NameValue];
    fn label(self) -> &'static str {
        match self {
            PieText::None => "No labels",
            PieText::Name => "Name",
            PieText::Percent => "Percent",
            PieText::Value => "Value",
            PieText::NamePercent => "Name and percent",
            PieText::NameValue => "Name and value",
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PieOpts {
    /// Hole radius as a fraction of the radius (0: pie).
    pub hole: f32,
    /// Angle of the start of the first slice (degrees, anticlockwise from 3 o'clock).
    pub start: f32,
    pub clockwise: bool,
    pub text: PieText,
    pub text_pos: LabelPos,
    pub decimals: i32,
    /// Slices under this percentage get no label.
    pub min_pct: f32,
    /// Separation between slices (pt of outline in the background colour).
    pub edge: f32,
    /// Text in the hole of a donut.
    pub center: String,
}

impl Default for PieOpts {
    fn default() -> Self {
        PieOpts { hole: 0.0, start: 90.0, clockwise: true, text: PieText::Percent, text_pos: LabelPos::Inside, decimals: 1, min_pct: 2.0, edge: 0.8, center: String::new() }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ScatterOpts {
    pub cmap: Cmap,
    pub reverse: bool,
    /// Colour range (empty: the data's).
    pub cmin: String,
    pub cmax: String,
    pub marker: Marker,
    /// Marker radius (pt).
    pub size: f32,
    /// Column that sets the marker size (empty: all alike).
    pub size_by: String,
    /// Marker radii (pt) of the smallest and largest `size_by` values.
    pub size_range: [f32; 2],
    /// Join the points in their order.
    pub line: bool,
    pub line_color: [u8; 3],
    pub colorbar: bool,
    pub cbar_label: String,
}

impl Default for ScatterOpts {
    fn default() -> Self {
        ScatterOpts {
            cmap: Cmap::Viridis,
            reverse: false,
            cmin: String::new(),
            cmax: String::new(),
            marker: Marker::Circle,
            size: 3.0,
            size_by: String::new(),
            size_range: [1.5, 6.0],
            line: false,
            line_color: [150, 150, 150],
            colorbar: true,
            cbar_label: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum BinRule {
    /// numpy's "auto": the larger of the Sturges and Freedman–Diaconis counts.
    #[default]
    Auto,
    Sturges,
    FreedmanDiaconis,
    Count,
    Width,
}

impl BinRule {
    const ALL: [BinRule; 5] = [BinRule::Auto, BinRule::Sturges, BinRule::FreedmanDiaconis, BinRule::Count, BinRule::Width];
    fn label(self) -> &'static str {
        match self {
            BinRule::Auto => "Automatic",
            BinRule::Sturges => "Sturges",
            BinRule::FreedmanDiaconis => "Freedman–Diaconis",
            BinRule::Count => "Number of bins",
            BinRule::Width => "Bin width",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Norm {
    #[default]
    Count,
    /// Fraction of the data in each bin.
    Probability,
    /// Probability density (the area is 1).
    Density,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum HistLayout {
    #[default]
    Overlay,
    Stacked,
    /// The bars of each bin side by side.
    Dodge,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Whisker {
    /// 1.5 IQR (Tukey).
    #[default]
    Tukey,
    MinMax,
    /// 5th and 95th percentiles.
    P5,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Bandwidth {
    #[default]
    Scott,
    Silverman,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Inner {
    None,
    #[default]
    Box,
    Quartiles,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DistOpts {
    pub bins: BinRule,
    pub nbins: usize,
    pub bin_width: f64,
    pub norm: Norm,
    pub cumulative: bool,
    pub layout: HistLayout,
    /// Outline only (matplotlib's histtype="step").
    pub step: bool,
    pub alpha: f32,
    pub whisker: Whisker,
    pub mean: bool,
    pub outliers: bool,
    /// The data points over the boxes or violins (jittered).
    pub points: bool,
    pub horizontal: bool,
    pub bandwidth: Bandwidth,
    /// Multiplies the bandwidth.
    pub bw_adjust: f64,
    pub inner: Inner,
    /// Width of a box or violin as a fraction of the spacing.
    pub width: f32,
    /// Outline width (pt).
    pub edge: f32,
}

impl Default for DistOpts {
    fn default() -> Self {
        DistOpts {
            bins: BinRule::Auto,
            nbins: 10,
            bin_width: 1.0,
            norm: Norm::Count,
            cumulative: false,
            layout: HistLayout::Overlay,
            step: false,
            alpha: 0.75,
            whisker: Whisker::Tukey,
            mean: false,
            outliers: true,
            points: false,
            horizontal: false,
            bandwidth: Bandwidth::Scott,
            bw_adjust: 1.0,
            inner: Inner::Box,
            width: 0.7,
            edge: 0.8,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ContourMode {
    #[default]
    Filled,
    Lines,
    FilledLines,
    Heatmap,
}

impl ContourMode {
    const ALL: [ContourMode; 4] = [ContourMode::Filled, ContourMode::FilledLines, ContourMode::Lines, ContourMode::Heatmap];
    fn label(self) -> &'static str {
        match self {
            ContourMode::Filled => "Filled contours",
            ContourMode::Lines => "Contour lines",
            ContourMode::FilledLines => "Filled with lines",
            ContourMode::Heatmap => "Heat map (cells)",
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ContourOpts {
    pub mode: ContourMode,
    /// About this many levels at round values.
    pub levels: usize,
    /// Levels typed by hand ("0.40, 0.42, 0.44"); empty: automatic.
    pub level_list: String,
    pub cmap: Cmap,
    pub reverse: bool,
    /// Lines in one colour (`None`: the text colour; with "Contour lines"
    /// alone, `None` colours them by level).
    pub line_color: Option<[u8; 3]>,
    pub line_width: f32,
    /// Values on the lines.
    pub labels: bool,
    pub decimals: i32,
    /// Finer grid by bicubic (Catmull–Rom) interpolation: 1 = none.
    pub refine: usize,
    /// The computed points.
    pub points: bool,
    pub colorbar: bool,
    pub cbar_label: String,
    /// Heat map: the value in each cell.
    pub cell_values: bool,
}

impl Default for ContourOpts {
    fn default() -> Self {
        ContourOpts {
            mode: ContourMode::Filled,
            levels: 10,
            level_list: String::new(),
            cmap: Cmap::Viridis,
            reverse: false,
            line_color: None,
            line_width: 0.6,
            labels: true,
            decimals: -1,
            refine: 4,
            points: false,
            colorbar: true,
            cbar_label: String::new(),
            cell_values: false,
        }
    }
}

/// Options of the chart types of this module and of the Sankey, composite
/// curve, psychrometric and phase-equilibrium charts (absent in files
/// before 1.8).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ChartOpts {
    pub data: DataMode,
    pub items: Vec<Item>,
    pub bar: BarOpts,
    pub waterfall: WaterfallOpts,
    pub pie: PieOpts,
    pub scatter: ScatterOpts,
    pub dist: DistOpts,
    pub contour: ContourOpts,
    pub sankey: crate::sankey::SankeyOpts,
    pub composite: crate::pinch::CompositeOpts,
    pub psychro: crate::psychro::PsychroOpts,
    pub vle: crate::vle::VleOpts,
}

// ------------------------------------------------------------------ helpers

/// A value with a number of decimals (-1: automatic).
/// A value with four significant digits and no trailing zeros (479.5,
/// 1607, 0.4669), in scientific notation outside 1e-3..1e6.
pub fn auto_num(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    let s = if !(1e-3..1e6).contains(&a) {
        format!("{v:.3e}")
    } else {
        let dec = (3 - a.log10().floor() as i32).max(0) as usize;
        let s = format!("{v:.dec$}");
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    s.replace('-', "\u{2212}")
}

pub fn fmt_val(v: f64, dec: i32) -> String {
    if !v.is_finite() {
        return "—".into();
    }
    if dec < 0 {
        auto_num(v)
    } else {
        format!("{v:.*}", dec as usize).replace('-', "\u{2212}")
    }
}

fn find<'a>(cols: &'a [Column], name: &str) -> Option<&'a Column> {
    cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

fn header(c: &Column) -> String {
    if c.unit.is_empty() || c.unit == "-" {
        c.name.clone()
    } else {
        format!("{} [{}]", c.name, c.unit)
    }
}

/// Values of a column on an axis (or in a stack) in `unit`.
fn in_unit(inp: &PlotInputs, c: &Column, unit: &str) -> Vec<f64> {
    c.values.iter().map(|x| crate::studies_ui::to_shared(&inp.analysis.model, *x, &c.unit, unit)).collect()
}

fn user_or(user: &str, auto: &str) -> Vec<Lbl> {
    let s = if user.is_empty() { auto } else { user };
    owned(&varname::label_segs(s))
}

fn lbl(s: &str) -> Vec<Lbl> {
    owned(&varname::label_segs(s))
}

/// Quantile by linear interpolation (Hyndman & Fan definition 7) of sorted data.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let h = (sorted.len() - 1) as f64 * q.clamp(0.0, 1.0);
    let (i, f) = (h.floor() as usize, h - h.floor());
    if i + 1 < sorted.len() {
        sorted[i] + f * (sorted[i + 1] - sorted[i])
    } else {
        sorted[i]
    }
}

fn finite_sorted(v: &[f64]) -> Vec<f64> {
    let mut s: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    s.sort_by(|a, b| a.total_cmp(b));
    s
}

/// Sample standard deviation (n - 1).
fn std_dev(v: &[f64]) -> f64 {
    let n = v.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let m = v.iter().sum::<f64>() / n;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1.0)).sqrt()
}

/// Round level values: about `n` levels spanning [lo, hi].
pub fn nice_levels(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    if !(hi > lo) || !lo.is_finite() {
        return vec![lo, lo + 1.0];
    }
    let raw = (hi - lo) / n.max(2) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw * 0.999).unwrap_or(raw);
    let a = (lo / step).floor() * step;
    let mut v = Vec::new();
    let mut k = 0;
    loop {
        let x = a + k as f64 * step;
        v.push(if x.abs() < 1e-12 * step { 0.0 } else { x });
        if x >= hi - 1e-9 * step {
            break;
        }
        k += 1;
        if k > 200 {
            break;
        }
    }
    v
}

/// Values of the categories (rows) × series of a bar chart, their labels
/// and units.
struct Table {
    cats: Vec<String>,
    /// Series names, colours and outlines.
    series: Vec<(String, [u8; 3], f32)>,
    /// vals[series][category]
    vals: Vec<Vec<f64>>,
    unit: String,
    /// Item colours (single series, coloured bar by bar).
    item_colors: Vec<([u8; 3], f32)>,
}

fn bar_table(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> Table {
    let ch = &def.ch;
    let scope = Scope::new(inp.analysis, inp.display_units);
    match ch.data {
        DataMode::Values => {
            let cats: Vec<String> = ch.items.iter().map(|i| i.label.clone()).collect();
            let mut unit = String::new();
            let nser = def.series.len().max(1);
            let mut vals = vec![vec![f64::NAN; cats.len()]; nser];
            for (i, it) in ch.items.iter().enumerate() {
                for (k, row) in vals.iter_mut().enumerate() {
                    if let Ok((v, u)) = scope.eval(it.expr(k)) {
                        row[i] = v;
                        if unit.is_empty() {
                            unit = u;
                        }
                    }
                }
            }
            let series = if def.series.is_empty() {
                vec![(String::new(), st.color(0), 1.0)]
            } else {
                def.series.iter().enumerate().map(|(k, s)| (if s.label.is_empty() { format!("Series {}", k + 1) } else { s.label.clone() }, s.color, s.alpha)).collect()
            };
            let item_colors = ch.items.iter().enumerate().map(|(i, it)| (it.color.unwrap_or(st.cat_color(i, ch.items.len())), it.alpha)).collect();
            Table { cats, series, vals, unit, item_colors }
        }
        DataMode::Columns => {
            let cols = crate::plots::columns(def.source, def.table, inp);
            let n = cols.first().map(|c| c.values.len()).unwrap_or(0);
            let cats: Vec<String> = match find(&cols, &def.x) {
                Some(xc) => xc.values.iter().map(|v| format!("{}{}", ch.bar.cat_prefix, auto_num(*v))).collect(),
                None => (1..=n).map(|k| format!("{}{k}", ch.bar.cat_prefix)).collect(),
            };
            let mut unit = String::new();
            let mut series = Vec::new();
            let mut vals = Vec::new();
            for s in &def.series {
                let Some(c) = find(&cols, &s.y) else { continue };
                if unit.is_empty() {
                    unit = c.unit.clone();
                }
                series.push((if s.label.is_empty() { header(c) } else { s.label.clone() }, s.color, s.alpha));
                vals.push(in_unit(inp, c, &unit));
            }
            let item_colors = (0..cats.len()).map(|i| (st.cat_color(i, cats.len()), 1.0)).collect();
            Table { cats, series, vals, unit, item_colors }
        }
    }
}

// ------------------------------------------------------------------ bar chart

fn bar_spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.bar;
    let mut tb = bar_table(def, inp, st);
    // order of the categories by the total of their bars
    let mut order: Vec<usize> = (0..tb.cats.len()).collect();
    if o.sort != Sort::None {
        let tot = |i: usize| tb.vals.iter().map(|r| r.get(i).copied().unwrap_or(0.0)).filter(|v| v.is_finite()).sum::<f64>();
        order.sort_by(|a, b| tot(*a).total_cmp(&tot(*b)));
        if o.sort == Sort::Descending {
            order.reverse();
        }
    }
    let cats: Vec<String> = order.iter().map(|&i| tb.cats[i].clone()).collect();
    for row in &mut tb.vals {
        *row = order.iter().map(|&i| row.get(i).copied().unwrap_or(f64::NAN)).collect();
    }
    tb.item_colors = order.iter().map(|&i| tb.item_colors.get(i).copied().unwrap_or(([0, 0, 0], 1.0))).collect();
    let ns = tb.series.len().max(1);
    let single = ns == 1 && o.per_bar_colors && def.ch.data == DataMode::Values;
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend && !single && tb.series.iter().any(|s| !s.0.is_empty()), grid: def.grid, ..Default::default() };
    let axis = if o.layout == BarLayout::Percent {
        "Share [%]".to_string()
    } else if tb.unit.is_empty() || tb.unit == "-" {
        String::new()
    } else {
        format!("[{}]", tb.unit)
    };
    let vlabel = user_or(if o.horizontal { &def.x_label } else { &def.y_label }, &axis);
    let clabel = if o.horizontal { lbl(&def.y_label) } else { lbl(&def.x_label) };
    if o.horizontal {
        spec.x_label = vlabel;
        spec.y_label = clabel;
        spec.sticky = [true, false];
        spec.log_x = def.log_x;
    } else {
        spec.y_label = vlabel;
        spec.x_label = clabel;
        spec.sticky = [false, true];
        spec.log_y = def.log_y;
    }
    let pos = |i: usize| if o.horizontal { (cats.len() - 1 - i) as f64 } else { i as f64 };
    let cat_axis: Vec<(f64, String)> = cats.iter().enumerate().map(|(i, c)| (pos(i), c.clone())).collect();
    if o.horizontal {
        spec.y_cats = cat_axis;
    } else {
        spec.x_cats = cat_axis;
    }
    let group_w = o.width.clamp(0.05, 1.0) as f64;
    let edge = (o.edge > 0.0).then_some((o.edge, o.edge_color));
    let log = if o.horizontal { def.log_x } else { def.log_y };
    let base0 = if log { 1e-300 } else { 0.0 };
    let mut legend_done = vec![false; ns];
    for (i, cat) in cats.iter().enumerate() {
        let c = pos(i);
        let total: f64 = tb.vals.iter().map(|r| r[i]).filter(|v| v.is_finite()).map(f64::abs).sum();
        let (mut up, mut down) = (0.0f64, 0.0f64);
        for (k, (sname, scol, salpha)) in tb.series.iter().enumerate() {
            let mut v = tb.vals.get(k).map(|r| r[i]).unwrap_or(f64::NAN);
            if !v.is_finite() {
                continue;
            }
            if o.layout == BarLayout::Percent {
                v = if total > 0.0 { 100.0 * v / total } else { 0.0 };
            }
            let (a, b, lo, hi) = match o.layout {
                BarLayout::Grouped => {
                    let w = group_w / ns as f64;
                    let gap = w * o.gap.clamp(0.0, 0.9) as f64;
                    let a = c - group_w / 2.0 + k as f64 * w + gap / 2.0;
                    (a, a + w - gap, base0, v)
                }
                _ => {
                    let (lo, hi) = if v >= 0.0 {
                        up += v;
                        (up - v, up)
                    } else {
                        down += v;
                        (down - v, down)
                    };
                    (c - group_w / 2.0, c + group_w / 2.0, lo, hi)
                }
            };
            let (color, alpha) = if single { tb.item_colors.get(i).copied().unwrap_or((*scol, *salpha)) } else { (*scol, *salpha) };
            let mut p = if o.horizontal { PatchSpec::rect(lo, a, hi, b, color) } else { PatchSpec::rect(a, lo, b, hi, color) };
            p.alpha = alpha;
            p.stroke = edge;
            let unit = if o.layout == BarLayout::Percent {
                " %".to_string()
            } else if tb.unit.is_empty() || tb.unit == "-" {
                String::new()
            } else {
                format!(" {}", tb.unit)
            };
            p.tip = format!("{}{cat}\n{}{unit}", if sname.is_empty() { String::new() } else { format!("{sname}: ") }, fmt_val(v, o.decimals));
            if !single && !legend_done[k] && !sname.is_empty() {
                p.label = lbl(sname);
                legend_done[k] = true;
            }
            spec.patches.push(p);
            if o.values && (o.layout == BarLayout::Grouped || o.label_pos != LabelPos::Outside) {
                spec.texts.push(value_text(o.horizontal, (a + b) / 2.0, lo, hi, v, o.label_pos, o.decimals));
            }
        }
        // stacked: the total over the stack
        if o.values && o.layout == BarLayout::Stacked && o.label_pos == LabelPos::Outside {
            let t: f64 = tb.vals.iter().map(|r| r[i]).filter(|v| v.is_finite()).sum();
            let end = if t >= 0.0 { up } else { down };
            spec.texts.push(value_text(o.horizontal, c, 0.0, end, t, LabelPos::Outside, o.decimals));
        }
    }
    spec
}

/// The value of a bar, at its end (outside or inside) or its middle.
fn value_text(horizontal: bool, mid: f64, lo: f64, hi: f64, v: f64, pos: LabelPos, dec: i32) -> TextSpec {
    let neg = hi < lo;
    let text = fmt_val(v, dec);
    let mut t = match (horizontal, pos) {
        (false, LabelPos::Outside) => TextSpec::pinned([mid, hi], text, HAlign::Center, if neg { 1 } else { -1 }, 0.75),
        (false, LabelPos::Inside) => TextSpec::pinned([mid, hi], text, HAlign::Center, if neg { -1 } else { 1 }, 0.75),
        (false, LabelPos::Center) => TextSpec::pinned([mid, 0.5 * (lo + hi)], text, HAlign::Center, 0, 0.75),
        (true, LabelPos::Outside) => TextSpec::pinned([hi, mid], format!(" {text} "), if neg { HAlign::Right } else { HAlign::Left }, 0, 0.75),
        (true, LabelPos::Inside) => TextSpec::pinned([hi, mid], format!(" {text} "), if neg { HAlign::Left } else { HAlign::Right }, 0, 0.75),
        (true, LabelPos::Center) => TextSpec::pinned([0.5 * (lo + hi), mid], text, HAlign::Center, 0, 0.75),
    };
    if pos != LabelPos::Outside {
        t.color = Some([255, 255, 255]);
    }
    t
}

// ------------------------------------------------------------------ waterfall

fn waterfall_spec(def: &PlotDef, inp: &PlotInputs) -> PlotSpec {
    let o = &def.ch.waterfall;
    let scope = Scope::new(inp.analysis, inp.display_units);
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend, grid: def.grid, ..Default::default() };
    let mut unit = String::new();
    let mut run = 0.0f64;
    let w = o.width.clamp(0.05, 1.0) as f64;
    let n = def.ch.items.len();
    let pos = |i: usize| if o.horizontal { (n - 1 - i) as f64 } else { i as f64 };
    let mut prev_end: Option<(f64, f64)> = None;
    let mut seen = [false; 3];
    let edge = (o.edge > 0.0).then_some((o.edge, [0, 0, 0]));
    for (i, it) in def.ch.items.iter().enumerate() {
        let (v, u) = scope.eval(it.expr(0)).unwrap_or((f64::NAN, String::new()));
        if unit.is_empty() {
            unit = u;
        }
        let (lo, hi, kind) = match it.step {
            Step::Start => {
                run = v;
                (0.0, v, 2)
            }
            Step::Total => (0.0, run, 2),
            Step::Add | Step::Subtract => {
                let d = if it.step == Step::Subtract { -v } else { v };
                let a = run;
                run += d;
                (a, run, if d >= 0.0 { 0 } else { 1 })
            }
        };
        let c = pos(i);
        if !(lo.is_finite() && hi.is_finite()) {
            continue;
        }
        let color = it.color.unwrap_or(match kind {
            0 => o.up,
            1 => o.down,
            _ => o.total,
        });
        let alpha = if it.color.is_some() { it.alpha } else { o.alpha.get(kind).copied().unwrap_or(1.0) };
        let mut p = if o.horizontal {
            PatchSpec::rect(lo.min(hi), c - w / 2.0, lo.max(hi), c + w / 2.0, color)
        } else {
            PatchSpec::rect(c - w / 2.0, lo.min(hi), c + w / 2.0, lo.max(hi), color)
        };
        p.alpha = alpha;
        p.stroke = edge;
        let shown = match it.step {
            Step::Subtract => -v,
            Step::Total => run,
            _ => v,
        };
        let us = if unit.is_empty() || unit == "-" { String::new() } else { format!(" {unit}") };
        p.tip = format!("{}\n{}{us}\nrunning total {}{us}", it.label, fmt_val(shown, o.decimals), fmt_val(run, o.decimals));
        if !seen[kind] && it.color.is_none() {
            p.label = vec![Lbl::Text(["Increase", "Decrease", "Total"][kind].into())];
            seen[kind] = true;
        }
        spec.patches.push(p);
        if o.values {
            let txt = match it.step {
                Step::Add => format!("+{}", fmt_val(v, o.decimals)),
                Step::Subtract => format!("\u{2212}{}", fmt_val(v, o.decimals)),
                _ => fmt_val(hi, o.decimals),
            };
            let up = hi >= lo;
            let t = if o.horizontal {
                TextSpec::pinned([lo.max(hi), c], format!(" {txt}"), HAlign::Left, 0, 0.75)
            } else {
                TextSpec::pinned([c, if up { hi } else { lo }], txt, HAlign::Center, -1, 0.75)
            };
            spec.texts.push(t);
        }
        // connector from the end of the previous bar to this one's start
        if o.connectors {
            if let Some((pc, pv)) = prev_end {
                let a = [pc + w / 2.0 * if o.horizontal { -1.0 } else { 1.0 }, pv];
                let b = [c - w / 2.0 * if o.horizontal { -1.0 } else { 1.0 }, pv];
                let pts = if o.horizontal { vec![[a[1], a[0]], [b[1], b[0]]] } else { vec![a, b] };
                let mut s = SeriesSpec::line(pts, [120, 120, 120], 0.6);
                s.line = LineKind::Dashed;
                spec.series.push(s);
            }
        }
        prev_end = Some((c, run));
    }
    let cats: Vec<(f64, String)> = def.ch.items.iter().enumerate().map(|(i, it)| (pos(i), it.label.clone())).collect();
    let axis = if unit.is_empty() || unit == "-" { String::new() } else { format!("[{unit}]") };
    if o.horizontal {
        spec.y_cats = cats;
        spec.x_label = user_or(&def.x_label, &axis);
        spec.y_label = lbl(&def.y_label);
        spec.sticky = [true, false];
    } else {
        spec.x_cats = cats;
        spec.y_label = user_or(&def.y_label, &axis);
        spec.x_label = lbl(&def.x_label);
        spec.sticky = [false, true];
    }
    spec
}

// ------------------------------------------------------------------ pie

fn pie_spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.pie;
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend, frameless: true, ..Default::default() };
    let (labels, vals, colors, explode, unit): (Vec<String>, Vec<f64>, Vec<([u8; 3], f32)>, Vec<f32>, String) = match def.ch.data {
        DataMode::Values => {
            let scope = Scope::new(inp.analysis, inp.display_units);
            let mut unit = String::new();
            let vals = def
                .ch
                .items
                .iter()
                .map(|it| match scope.eval(it.expr(0)) {
                    Ok((v, u)) => {
                        if unit.is_empty() {
                            unit = u;
                        }
                        v
                    }
                    Err(_) => f64::NAN,
                })
                .collect();
            (
                def.ch.items.iter().map(|i| i.label.clone()).collect(),
                vals,
                def.ch.items.iter().enumerate().map(|(i, it)| (it.color.unwrap_or(st.cat_color(i, def.ch.items.len())), it.alpha)).collect(),
                def.ch.items.iter().map(|i| i.explode).collect(),
                unit,
            )
        }
        DataMode::Columns => {
            let cols = crate::plots::columns(def.source, def.table, inp);
            let Some(yc) = def.series.first().and_then(|s| find(&cols, &s.y)) else { return spec };
            let labels = match find(&cols, &def.x) {
                Some(xc) => xc.values.iter().map(|v| auto_num(*v)).collect(),
                None => (1..=yc.values.len()).map(|k| k.to_string()).collect(),
            };
            (labels, yc.values.clone(), (0..yc.values.len()).map(|i| (st.cat_color(i, yc.values.len()), 1.0)).collect(), vec![0.0; yc.values.len()], yc.unit.clone())
        }
    };
    let total: f64 = vals.iter().filter(|v| v.is_finite() && **v > 0.0).sum();
    if !(total > 0.0) {
        return spec;
    }
    let dir = if o.clockwise { -1.0 } else { 1.0 };
    let mut a0 = (o.start as f64).to_radians();
    let hole = o.hole.clamp(0.0, 0.95) as f64;
    let bg = st.ink().bg;
    let us = if unit.is_empty() || unit == "-" { String::new() } else { format!(" {unit}") };
    for (i, v) in vals.iter().enumerate() {
        if !(v.is_finite() && *v > 0.0) {
            continue;
        }
        let frac = v / total;
        let a1 = a0 + dir * frac * std::f64::consts::TAU;
        let mid = 0.5 * (a0 + a1);
        let ex = explode.get(i).copied().unwrap_or(0.0) as f64;
        let (ox, oy) = (ex * mid.cos(), ex * mid.sin());
        let n = ((frac * 180.0).ceil() as usize).max(2);
        let mut pts: Vec<[f64; 2]> = (0..=n).map(|k| a0 + (a1 - a0) * k as f64 / n as f64).map(|a| [ox + a.cos(), oy + a.sin()]).collect();
        if hole > 0.0 {
            pts.extend((0..=n).rev().map(|k| a0 + (a1 - a0) * k as f64 / n as f64).map(|a| [ox + hole * a.cos(), oy + hole * a.sin()]));
        } else {
            pts.push([ox, oy]);
        }
        let mut p = PatchSpec::filled(pts, colors[i].0);
        p.alpha = colors[i].1;
        if o.edge > 0.0 {
            p.stroke = Some((o.edge, bg));
        }
        p.label = lbl(&labels[i]);
        p.tip = format!("{}\n{}{us}  ({:.1} %)", labels[i], fmt_val(*v, -1), 100.0 * frac);
        spec.patches.push(p);
        let pct = 100.0 * frac;
        if o.text != PieText::None && pct >= o.min_pct as f64 {
            let pc = format!("{} %", fmt_val(pct, o.decimals));
            let vs = format!("{}{us}", fmt_val(*v, -1));
            let text = match o.text {
                PieText::None => String::new(),
                PieText::Name => labels[i].clone(),
                PieText::Percent => pc,
                PieText::Value => vs,
                PieText::NamePercent => format!("{}\n{pc}", labels[i]),
                PieText::NameValue => format!("{}\n{vs}", labels[i]),
            };
            let (r, outside) = match o.text_pos {
                LabelPos::Outside => (1.12, true),
                LabelPos::Center => (0.5 * (1.0 + hole), false),
                LabelPos::Inside => (if hole > 0.0 { 0.5 * (1.0 + hole) } else { 0.62 }, false),
            };
            let at = [ox + r * mid.cos(), oy + r * mid.sin()];
            let (align, vv) = if outside {
                (
                    if mid.cos() > 0.15 {
                        HAlign::Left
                    } else if mid.cos() < -0.15 {
                        HAlign::Right
                    } else {
                        HAlign::Center
                    },
                    if mid.sin() > 0.5 {
                        -1
                    } else if mid.sin() < -0.5 {
                        1
                    } else {
                        0
                    },
                )
            } else {
                (HAlign::Center, 0)
            };
            let mut t = TextSpec::pinned(at, text, align, vv, 0.85);
            if !outside {
                // light text on dark slices, dark on light ones
                // (a translucent slice: its colour over the background)
                let (c, al) = colors[i];
                let y = |c: [u8; 3]| 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
                let al = al.clamp(0.0, 1.0);
                let lum = al * y(c) + (1.0 - al) * y(bg);
                t.color = Some(if lum < 140.0 { [255, 255, 255] } else { [0, 0, 0] });
            }
            spec.texts.push(t);
        }
        a0 = a1;
    }
    if hole > 0.0 && !o.center.is_empty() {
        let txt = o.center.replace("{total}", &format!("{}{us}", fmt_val(total, -1)));
        spec.texts.push(TextSpec::pinned([0.0, 0.0], txt, HAlign::Center, 0, 1.0));
    }
    spec
}

// ------------------------------------------------------------------ scatter

fn scatter_spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.scatter;
    let cols = crate::plots::columns(def.source, def.table, inp);
    let mut spec = PlotSpec { title: def.title.clone(), legend: false, grid: def.grid, log_x: def.log_x, log_y: def.log_y, ..Default::default() };
    let (Some(xc), Some(yc)) = (find(&cols, &def.x), find(&cols, &def.y3)) else { return spec };
    spec.x_label = user_or(&def.x_label, &header(xc));
    spec.y_label = user_or(&def.y_label, &header(yc));
    let cc = find(&cols, &def.z3);
    let sc = find(&cols, &o.size_by);
    let n = xc.values.len().min(yc.values.len());
    let pts: Vec<[f64; 2]> = (0..n).map(|i| [xc.values[i], yc.values[i]]).collect();
    if o.line {
        let mut s = SeriesSpec::line(pts.clone(), o.line_color, st.line_pt * 0.8);
        s.line = LineKind::Solid;
        spec.series.push(s);
    }
    let mut scope = Scope::new(inp.analysis, inp.display_units);
    if let Some(u) = cc.and_then(|c| inp.analysis.model.parse_unit(&c.unit).ok()) {
        scope = scope.axis(&u);
    }
    let lim = |s: &str| if s.trim().is_empty() { None } else { scope.eval(s).ok().map(|r| r.0).filter(|v| v.is_finite()) };
    let cvals: Vec<f64> = cc.map(|c| c.values.clone()).unwrap_or_default();
    let (mut lo, mut hi) = cvals.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
    if let Some(v) = lim(&o.cmin) {
        lo = v;
    }
    if let Some(v) = lim(&o.cmax) {
        hi = v;
    }
    let cb = (cc.is_some() && lo.is_finite() && hi.is_finite()).then(|| ColorbarSpec {
        cmap: o.cmap,
        reverse: o.reverse,
        lo,
        hi: if hi > lo { hi } else { lo + 1.0 },
        label: user_or(&o.cbar_label, &cc.map(header).unwrap_or_default()),
        levels: Vec::new(),
    });
    let svals: Vec<f64> = sc.map(|c| c.values.clone()).unwrap_or_default();
    let (slo, shi) = svals.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
    // one series per marker size (a size column gives each point its own)
    let size_of = |i: usize| -> f32 {
        match svals.get(i) {
            Some(v) if v.is_finite() && shi > slo => o.size_range[0] + (o.size_range[1] - o.size_range[0]) * ((v - slo) / (shi - slo)) as f32,
            _ => o.size,
        }
    };
    let color_of = |i: usize| -> [u8; 3] {
        match (&cb, cvals.get(i)) {
            (Some(cb), Some(v)) if v.is_finite() => cb.color(*v),
            _ => st.color(0),
        }
    };
    let tip = |i: usize| {
        let mut t = format!("{} = {}\n{} = {}", xc.name, fmt_val(xc.values[i], -1), yc.name, fmt_val(yc.values[i], -1));
        if let Some(c) = cc {
            t += &format!("\n{} = {}", c.name, fmt_val(c.values[i], -1));
        }
        if let Some(c) = sc {
            t += &format!("\n{} = {}", c.name, fmt_val(c.values[i], -1));
        }
        t
    };
    if sc.is_some() {
        for i in 0..n {
            let mut s = SeriesSpec::line(vec![pts[i]], color_of(i), 0.0);
            s.line = LineKind::None;
            s.marker = o.marker;
            s.size = size_of(i);
            s.marker_color = color_of(i);
            s.tips = vec![tip(i)];
            spec.series.push(s);
        }
    } else {
        let mut s = SeriesSpec::line(pts, st.color(0), 0.0);
        s.line = LineKind::None;
        s.marker = o.marker;
        s.size = o.size;
        s.point_colors = (0..n).map(color_of).collect();
        s.tips = (0..n).map(tip).collect();
        spec.series.push(s);
    }
    if o.colorbar {
        spec.colorbar = cb;
    }
    spec
}

// ------------------------------------------------------------------ distributions

/// Bin edges of a histogram of `all` (every series' data).
fn bin_edges(all: &[f64], o: &DistOpts) -> Vec<f64> {
    let s = finite_sorted(all);
    if s.is_empty() {
        return Vec::new();
    }
    let (lo, hi) = (s[0], s[s.len() - 1]);
    let (lo, hi) = if hi > lo { (lo, hi) } else { (lo - 0.5, hi + 0.5) };
    let n = s.len() as f64;
    let sturges = (n.log2() + 1.0).ceil().max(1.0) as usize;
    let fd = {
        let iqr = quantile(&s, 0.75) - quantile(&s, 0.25);
        let h = 2.0 * iqr * n.powf(-1.0 / 3.0);
        if h > 0.0 {
            ((hi - lo) / h).ceil().max(1.0) as usize
        } else {
            sturges
        }
    };
    let count = match o.bins {
        BinRule::Auto => sturges.max(fd),
        BinRule::Sturges => sturges,
        BinRule::FreedmanDiaconis => fd,
        BinRule::Count => o.nbins.max(1),
        BinRule::Width => {
            let w = o.bin_width.abs().max((hi - lo) / 1000.0);
            let a = (lo / w).floor() * w;
            let mut e = vec![a];
            while *e.last().unwrap() < hi {
                let next = e.last().unwrap() + w;
                if next <= *e.last().unwrap() {
                    // the width is below the resolution of the values
                    break;
                }
                e.push(next);
            }
            return e;
        }
    }
    .min(500);
    (0..=count).map(|k| lo + (hi - lo) * k as f64 / count as f64).collect()
}

fn hist_counts(data: &[f64], edges: &[f64]) -> Vec<f64> {
    let nb = edges.len().saturating_sub(1);
    let mut c = vec![0.0; nb];
    for &v in data.iter().filter(|v| v.is_finite()) {
        if nb == 0 || v < edges[0] || v > edges[nb] {
            continue;
        }
        // the last bin is closed, as numpy's
        let k = edges.partition_point(|e| *e <= v).saturating_sub(1).min(nb - 1);
        c[k] += 1.0;
    }
    c
}

/// Columns of the distribution charts: (name, colour, opacity, values).
fn dist_data(def: &PlotDef, inp: &PlotInputs) -> (Vec<(String, [u8; 3], f32, Vec<f64>)>, String) {
    let cols = crate::plots::columns(def.source, def.table, inp);
    let mut unit = String::new();
    let mut out = Vec::new();
    for s in &def.series {
        if let Some(c) = find(&cols, &s.y) {
            if unit.is_empty() {
                unit = c.unit.clone();
            }
            out.push((if s.label.is_empty() { c.name.clone() } else { s.label.clone() }, s.color, s.alpha, in_unit(inp, c, &unit)));
        }
    }
    (out, unit)
}

fn histogram_spec(def: &PlotDef, inp: &PlotInputs) -> PlotSpec {
    let o = &def.ch.dist;
    let (data, unit) = dist_data(def, inp);
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend && data.len() > 1, grid: def.grid, log_y: def.log_y, sticky: [false, true], ..Default::default() };
    let first = data.first().map(|d| if unit.is_empty() || unit == "-" { d.0.clone() } else { format!("{} [{unit}]", d.0) }).unwrap_or_default();
    spec.x_label = user_or(
        &def.x_label,
        if data.len() == 1 {
            &first
        } else if unit.is_empty() || unit == "-" {
            ""
        } else {
            ""
        },
    );
    if def.x_label.is_empty() && data.len() > 1 && !(unit.is_empty() || unit == "-") {
        spec.x_label = lbl(&format!("[{unit}]"));
    }
    spec.y_label = user_or(
        &def.y_label,
        match (o.norm, o.cumulative) {
            (Norm::Count, false) => "Count",
            (Norm::Count, true) => "Cumulative count",
            (Norm::Probability, false) => "Fraction",
            (Norm::Probability, true) => "Cumulative fraction",
            (Norm::Density, false) => "Probability density",
            (Norm::Density, true) => "Cumulative probability",
        },
    );
    let all: Vec<f64> = data.iter().flat_map(|d| d.3.iter().copied()).collect();
    let edges = bin_edges(&all, o);
    if edges.len() < 2 {
        return spec;
    }
    let nb = edges.len() - 1;
    let ns = data.len();
    let mut base = vec![0.0f64; nb];
    for (k, (name, color, salpha, vals)) in data.iter().enumerate() {
        let n = vals.iter().filter(|v| v.is_finite()).count() as f64;
        let mut c = hist_counts(vals, &edges);
        for (j, x) in c.iter_mut().enumerate() {
            let w = edges[j + 1] - edges[j];
            *x = match o.norm {
                Norm::Count => *x,
                Norm::Probability => *x / n.max(1.0),
                Norm::Density => *x / (n.max(1.0) * w),
            };
        }
        if o.cumulative {
            let mut acc = 0.0;
            for (j, x) in c.iter_mut().enumerate() {
                let w = if o.norm == Norm::Density { edges[j + 1] - edges[j] } else { 1.0 };
                acc += *x * w;
                *x = acc;
            }
        }
        let label = lbl(name);
        if o.step {
            let mut pts = vec![[edges[0], if o.layout == HistLayout::Stacked { base[0] } else { 0.0 }]];
            for j in 0..nb {
                let b = if o.layout == HistLayout::Stacked { base[j] } else { 0.0 };
                pts.push([edges[j], b + c[j]]);
                pts.push([edges[j + 1], b + c[j]]);
            }
            pts.push([edges[nb], 0.0]);
            let mut s = SeriesSpec::line(pts, *color, o.edge.max(0.6));
            s.alpha = *salpha;
            s.label = label;
            s.legend = true;
            spec.series.push(s);
        } else {
            for j in 0..nb {
                let (mut a, mut b) = (edges[j], edges[j + 1]);
                let lo = if o.layout == HistLayout::Stacked { base[j] } else { 0.0 };
                if o.layout == HistLayout::Dodge {
                    let w = (b - a) / ns as f64;
                    a += k as f64 * w;
                    b = a + w;
                }
                if c[j] == 0.0 {
                    continue;
                }
                let mut p = PatchSpec::rect(a, lo, b, lo + c[j], *color);
                p.alpha = salpha * if o.layout == HistLayout::Overlay && ns > 1 { o.alpha } else { 1.0 };
                if o.edge > 0.0 {
                    p.stroke = Some((o.edge * 0.5, if o.layout == HistLayout::Overlay && ns > 1 { *color } else { [255, 255, 255] }));
                }
                p.tip = format!("{name}\n[{}, {}): {}", fmt_val(edges[j], -1), fmt_val(edges[j + 1], -1), fmt_val(c[j], if o.norm == Norm::Count { 0 } else { -1 }));
                if !p.label.is_empty() || spec.patches.iter().all(|q| q.label != label) {
                    p.label = label.clone();
                }
                spec.patches.push(p);
            }
        }
        if o.layout == HistLayout::Stacked {
            for j in 0..nb {
                base[j] += c[j];
            }
        }
    }
    spec
}

/// Gaussian kernel density estimate of `s` at `x`, bandwidth `h`.
fn kde(s: &[f64], h: f64, x: f64) -> f64 {
    let n = s.len() as f64;
    let c = 1.0 / (n * h * (std::f64::consts::TAU).sqrt());
    s.iter().map(|v| (-0.5 * ((x - v) / h).powi(2)).exp()).sum::<f64>() * c
}

/// Box, whiskers, outliers, mean and the jittered data of the box and
/// violin charts.
fn box_violin_spec(def: &PlotDef, inp: &PlotInputs, violin: bool) -> PlotSpec {
    let o = &def.ch.dist;
    let (data, unit) = dist_data(def, inp);
    let mut spec = PlotSpec { title: def.title.clone(), legend: false, grid: def.grid, ..Default::default() };
    let hz = o.horizontal;
    let vlabel = if unit.is_empty() || unit == "-" {
        if data.len() == 1 {
            data[0].0.clone()
        } else {
            String::new()
        }
    } else if data.len() == 1 {
        format!("{} [{unit}]", data[0].0)
    } else {
        format!("[{unit}]")
    };
    let n = data.len();
    let pos = |k: usize| if hz { (n - 1 - k) as f64 } else { k as f64 };
    let cats: Vec<(f64, String)> = data.iter().enumerate().map(|(k, d)| (pos(k), d.0.clone())).collect();
    if hz {
        spec.x_label = user_or(&def.x_label, &vlabel);
        spec.y_label = lbl(&def.y_label);
        spec.y_cats = cats;
        spec.log_x = def.log_x;
    } else {
        spec.y_label = user_or(&def.y_label, &vlabel);
        spec.x_label = lbl(&def.x_label);
        spec.x_cats = cats;
        spec.log_y = def.log_y;
    }
    // (category axis, value axis) -> (x, y)
    let xy = |c: f64, v: f64| if hz { [v, c] } else { [c, v] };
    let half = (o.width.clamp(0.05, 1.0) / 2.0) as f64;
    for (k, (name, color, salpha, vals)) in data.iter().enumerate() {
        let s = finite_sorted(vals);
        if s.is_empty() {
            continue;
        }
        let c = pos(k);
        let (q1, med, q3) = (quantile(&s, 0.25), quantile(&s, 0.5), quantile(&s, 0.75));
        let iqr = q3 - q1;
        let (wl, wh) = match o.whisker {
            Whisker::Tukey => (s.iter().copied().find(|v| *v >= q1 - 1.5 * iqr).unwrap_or(s[0]), s.iter().rev().copied().find(|v| *v <= q3 + 1.5 * iqr).unwrap_or(s[s.len() - 1])),
            Whisker::MinMax => (s[0], s[s.len() - 1]),
            Whisker::P5 => (quantile(&s, 0.05), quantile(&s, 0.95)),
        };
        let mean = s.iter().sum::<f64>() / s.len() as f64;
        let ink = [40, 40, 40];
        let tip = format!(
            "{name}\nn = {}\nmedian {}\nquartiles {} – {}\nwhiskers {} – {}\nmean {}",
            s.len(),
            fmt_val(med, -1),
            fmt_val(q1, -1),
            fmt_val(q3, -1),
            fmt_val(wl, -1),
            fmt_val(wh, -1),
            fmt_val(mean, -1)
        );
        // jittered points go under the group's lines and markers
        let first = spec.series.len();
        if violin {
            let sd = std_dev(&s);
            let iq = iqr / 1.349;
            let spread = if iq > 0.0 { sd.min(iq) } else { sd };
            let nf = s.len() as f64;
            let factor = match o.bandwidth {
                Bandwidth::Scott => nf.powf(-0.2),
                Bandwidth::Silverman => (nf * 3.0 / 4.0).powf(-0.2),
            };
            let h = (if sd > 0.0 { sd } else { spread.max(1e-9) }) * factor * o.bw_adjust.max(1e-3);
            let (a, b) = (s[0], s[s.len() - 1]);
            let m = 100;
            let grid: Vec<f64> = (0..=m).map(|i| a + (b - a) * i as f64 / m as f64).collect();
            let dens: Vec<f64> = grid.iter().map(|x| kde(&s, h.max(1e-12), *x)).collect();
            let dmax = dens.iter().copied().fold(0.0, f64::max).max(1e-300);
            let mut pts: Vec<[f64; 2]> = grid.iter().zip(&dens).map(|(v, d)| xy(c + half * d / dmax, *v)).collect();
            pts.extend(grid.iter().zip(&dens).rev().map(|(v, d)| xy(c - half * d / dmax, *v)));
            let mut p = PatchSpec::filled(pts, *color);
            p.alpha = o.alpha * salpha;
            p.stroke = (o.edge > 0.0).then_some((o.edge, *color));
            p.tip = tip.clone();
            spec.patches.push(p);
            match o.inner {
                Inner::None => {}
                Inner::Box => {
                    let bw = half * 0.12;
                    let mut bx = if hz { PatchSpec::rect(q1, c - bw, q3, c + bw, ink) } else { PatchSpec::rect(c - bw, q1, c + bw, q3, ink) };
                    bx.tip = tip.clone();
                    spec.patches.push(bx);
                    spec.series.push(SeriesSpec::line(vec![xy(c, wl), xy(c, wh)], ink, 0.8));
                    let mut md = SeriesSpec::line(vec![xy(c, med)], [255, 255, 255], 0.0);
                    md.line = LineKind::None;
                    md.marker = Marker::Circle;
                    md.size = 1.6;
                    md.marker_color = [255, 255, 255];
                    md.tips = vec![tip.clone()];
                    spec.series.push(md);
                }
                Inner::Quartiles => {
                    for (q, dash) in [(q1, true), (med, false), (q3, true)] {
                        let d = kde(&s, h.max(1e-12), q) / dmax * half;
                        let mut l = SeriesSpec::line(vec![xy(c - d, q), xy(c + d, q)], ink, if dash { 0.6 } else { 1.0 });
                        if dash {
                            l.line = LineKind::Dashed;
                        }
                        spec.series.push(l);
                    }
                }
            }
        } else {
            let mut bx = if hz { PatchSpec::rect(q1, c - half, q3, c + half, *color) } else { PatchSpec::rect(c - half, q1, c + half, q3, *color) };
            bx.alpha = o.alpha * salpha;
            bx.stroke = Some((o.edge.max(0.4), ink));
            bx.tip = tip.clone();
            spec.patches.push(bx);
            let w = o.edge.max(0.4);
            spec.series.push(SeriesSpec::line(vec![xy(c - half, med), xy(c + half, med)], ink, w * 1.6));
            for (from, to) in [(q1, wl), (q3, wh)] {
                spec.series.push(SeriesSpec::line(vec![xy(c, from), xy(c, to)], ink, w));
                spec.series.push(SeriesSpec::line(vec![xy(c - half * 0.5, to), xy(c + half * 0.5, to)], ink, w));
            }
        }
        if o.outliers && !o.points {
            let out: Vec<[f64; 2]> = s.iter().filter(|v| **v < wl || **v > wh).map(|v| xy(c, *v)).collect();
            if !out.is_empty() {
                let mut f = SeriesSpec::line(out, ink, 0.0);
                f.line = LineKind::None;
                f.marker = Marker::Circle;
                f.size = 1.4;
                f.marker_color = [255, 255, 255];
                spec.series.push(f.clone());
                f.size = 1.0;
                f.marker_color = ink;
                spec.series.push(f);
            }
        }
        if o.mean {
            let mut m = SeriesSpec::line(vec![xy(c, mean)], ink, 0.0);
            m.line = LineKind::None;
            m.marker = Marker::Up;
            m.size = 1.8;
            m.marker_color = [255, 255, 255];
            m.tips = vec![format!("{name}\nmean {}", fmt_val(mean, -1))];
            spec.series.push(m);
        }
        if o.points {
            // deterministic jitter (golden-ratio sequence) so exports repeat
            let pts: Vec<[f64; 2]> =
                vals.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| xy(c + half * 0.6 * (((i as f64 * 0.618_033_988_75).fract()) - 0.5), *v)).collect();
            let mut f = SeriesSpec::line(pts, ink, 0.0);
            f.line = LineKind::None;
            f.marker = Marker::Circle;
            f.size = 1.0;
            f.marker_color = ink;
            spec.series.insert(first, f);
        }
    }
    spec
}

// ------------------------------------------------------------------ contour

/// A full grid of z(x, y): the distinct x and y values and z[j][i] at
/// (x_i, y_j); `None` when the points are not every combination.
pub fn grid(xs: &[f64], ys: &[f64], zs: &[f64]) -> Option<(Vec<f64>, Vec<f64>, Vec<Vec<f64>>)> {
    let n = xs.len().min(ys.len()).min(zs.len());
    let uniq = |v: &[f64]| {
        let mut u: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
        u.sort_by(|a, b| a.total_cmp(b));
        u.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-300));
        u
    };
    let (ux, uy) = (uniq(&xs[..n]), uniq(&ys[..n]));
    if ux.len() < 2 || uy.len() < 2 {
        return None;
    }
    let mut z = vec![vec![f64::NAN; ux.len()]; uy.len()];
    let mut filled = 0;
    let at = |u: &[f64], v: f64| u.iter().position(|w| (w - v).abs() <= 1e-9 * w.abs().max(v.abs()).max(1e-300));
    for k in 0..n {
        if let (Some(i), Some(j)) = (at(&ux, xs[k]), at(&uy, ys[k])) {
            if z[j][i].is_nan() {
                filled += 1;
            }
            z[j][i] = zs[k];
        }
    }
    (filled * 10 >= ux.len() * uy.len() * 9).then_some((ux, uy, z))
}

/// Catmull–Rom interpolation of a grid to `f` times as many intervals.
fn refine(xs: &[f64], ys: &[f64], z: &[Vec<f64>], f: usize) -> (Vec<f64>, Vec<f64>, Vec<Vec<f64>>) {
    if f <= 1 {
        return (xs.to_vec(), ys.to_vec(), z.to_vec());
    }
    let fine = |v: &[f64]| -> Vec<f64> {
        let mut o = Vec::new();
        for w in v.windows(2) {
            for k in 0..f {
                o.push(w[0] + (w[1] - w[0]) * k as f64 / f as f64);
            }
        }
        o.push(*v.last().unwrap());
        o
    };
    let cr = |p: [f64; 4], t: f64| {
        0.5 * (2.0 * p[1] + (-p[0] + p[2]) * t + (2.0 * p[0] - 5.0 * p[1] + 4.0 * p[2] - p[3]) * t * t + (-p[0] + 3.0 * p[1] - 3.0 * p[2] + p[3]) * t * t * t)
    };
    // along one row: values at the fine positions
    let along = |row: &[f64]| -> Vec<f64> {
        let n = row.len();
        let g = |i: isize| row[i.clamp(0, n as isize - 1) as usize];
        let mut o = Vec::new();
        for i in 0..n - 1 {
            for k in 0..f {
                let t = k as f64 / f as f64;
                let p = [
                    if i == 0 { 2.0 * g(0) - g(1) } else { g(i as isize - 1) },
                    g(i as isize),
                    g(i as isize + 1),
                    if i + 2 >= n { 2.0 * g(n as isize - 1) - g(n as isize - 2) } else { g(i as isize + 2) },
                ];
                o.push(if p.iter().all(|v| v.is_finite()) {
                    cr(p, t)
                } else if t == 0.0 {
                    p[1]
                } else {
                    f64::NAN
                });
            }
        }
        o.push(row[n - 1]);
        o
    };
    let rows: Vec<Vec<f64>> = z.iter().map(|r| along(r)).collect();
    let nc = rows[0].len();
    let cols: Vec<Vec<f64>> = (0..nc).map(|i| along(&rows.iter().map(|r| r[i]).collect::<Vec<_>>())).collect();
    let nr = cols[0].len();
    let zz: Vec<Vec<f64>> = (0..nr).map(|j| (0..nc).map(|i| cols[i][j]).collect()).collect();
    (fine(xs), fine(ys), zz)
}

/// Part of a triangle (corners with values) where lo <= z <= hi: a convex
/// polygon, z being linear over the triangle.
fn band(tri: [[f64; 3]; 3], lo: f64, hi: f64) -> Vec<[f64; 2]> {
    let clip = |poly: Vec<[f64; 3]>, keep: &dyn Fn(f64) -> bool, level: f64| -> Vec<[f64; 3]> {
        let mut out = Vec::new();
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (ia, ib) = (keep(a[2]), keep(b[2]));
            if ia {
                out.push(a);
            }
            if ia != ib {
                let t = (level - a[2]) / (b[2] - a[2]);
                out.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]), level]);
            }
        }
        out
    };
    let p = clip(tri.to_vec(), &|z| z >= lo, lo);
    let p = clip(p, &|z| z <= hi, hi);
    p.into_iter().map(|q| [q[0], q[1]]).collect()
}

/// Segments of the level line z = l through a triangle. A side that lies on
/// the level (z constant along a row of the grid) belongs to the triangle
/// above it, so that the two sharing the side do not both draw it.
fn iso(tri: [[f64; 3]; 3], l: f64) -> Option<[[f64; 2]; 2]> {
    for i in 0..3 {
        let (a, b, c) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
        if a[2] == l && b[2] == l {
            return (c[2] > l).then_some([[a[0], a[1]], [b[0], b[1]]]);
        }
    }
    let mut pts = Vec::new();
    for i in 0..3 {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        if (a[2] - l) * (b[2] - l) < 0.0 || (a[2] == l && b[2] != l) {
            let t = (l - a[2]) / (b[2] - a[2]);
            pts.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    (pts.len() >= 2).then(|| [pts[0], pts[1]])
}

/// Join segments that share ends into polylines.
fn join(segs: Vec<[[f64; 2]; 2]>) -> Vec<Vec<[f64; 2]>> {
    // ends agree to 1e-9 of the size of the coordinates (a pressure axis in
    // Pa and a mole fraction alike)
    let size = |k: usize| segs.iter().flatten().map(|p| p[k].abs()).fold(0.0, f64::max).max(1e-300);
    let (sx, sy) = (1e9 / size(0), 1e9 / size(1));
    let key = |p: [f64; 2]| ((p[0] * sx).round() as i64, (p[1] * sy).round() as i64);
    let mut used = vec![false; segs.len()];
    let mut by: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for (i, s) in segs.iter().enumerate() {
        by.entry(key(s[0])).or_default().push(i);
        by.entry(key(s[1])).or_default().push(i);
    }
    let mut out = Vec::new();
    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut line: std::collections::VecDeque<[f64; 2]> = segs[i].iter().copied().collect();
        for front in [false, true] {
            loop {
                let end = if front { line[0] } else { line[line.len() - 1] };
                let next = by.get(&key(end)).and_then(|v| v.iter().copied().find(|j| !used[*j]));
                let Some(j) = next else { break };
                used[j] = true;
                let s = segs[j];
                let other = if key(s[0]) == key(end) { s[1] } else { s[0] };
                if front {
                    line.push_front(other);
                } else {
                    line.push_back(other);
                }
            }
        }
        out.push(line.into_iter().collect());
    }
    out
}

fn contour_spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.contour;
    let cols = crate::plots::columns(def.source, def.table, inp);
    let mut spec = PlotSpec { title: def.title.clone(), legend: false, grid: def.grid, ..Default::default() };
    let (Some(xc), Some(yc), Some(zc)) = (find(&cols, &def.x), find(&cols, &def.y3), find(&cols, &def.z3)) else { return spec };
    spec.x_label = user_or(&def.x_label, &header(xc));
    spec.y_label = user_or(&def.y_label, &header(yc));
    let Some((gx, gy, gz)) = grid(&xc.values, &yc.values, &zc.values) else {
        spec.texts.push(TextSpec::pinned([0.5, 0.5], "x and y do not form a full grid: use a table with two inputs (every x with every y).", HAlign::Center, 0, 0.9));
        return spec;
    };
    let zs: Vec<f64> = gz.iter().flatten().copied().filter(|v| v.is_finite()).collect();
    let (zlo, zhi) = zs.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, v| (a.0.min(*v), a.1.max(*v)));
    let typed: Vec<f64> = o.level_list.split([',', ';', ' ']).filter_map(|t| t.trim().replace(',', ".").parse::<f64>().ok()).collect();
    let levels = if typed.len() >= 2 {
        let mut t = typed;
        t.sort_by(|a, b| a.total_cmp(b));
        t
    } else {
        nice_levels(zlo, zhi, o.levels.max(2))
    };
    let (clo, chi) = (levels[0], *levels.last().unwrap());
    let cb = ColorbarSpec {
        cmap: o.cmap,
        reverse: o.reverse,
        lo: clo,
        hi: if chi > clo { chi } else { clo + 1.0 },
        label: user_or(&o.cbar_label, &header(zc)),
        levels: if o.mode == ContourMode::Heatmap { Vec::new() } else { levels.clone() },
    };
    let zname = zc.name.clone();
    if o.mode == ContourMode::Heatmap {
        let cb = ColorbarSpec { lo: zlo, hi: if zhi > zlo { zhi } else { zlo + 1.0 }, ..cb.clone() };
        let edges = |u: &[f64]| -> Vec<f64> {
            let mut e = vec![u[0] - 0.5 * (u[1] - u[0])];
            e.extend(u.windows(2).map(|w| 0.5 * (w[0] + w[1])));
            e.push(u[u.len() - 1] + 0.5 * (u[u.len() - 1] - u[u.len() - 2]));
            e
        };
        let (ex, ey) = (edges(&gx), edges(&gy));
        for (j, row) in gz.iter().enumerate() {
            for (i, v) in row.iter().enumerate() {
                if !v.is_finite() {
                    continue;
                }
                let c = cb.color(*v);
                let mut p = PatchSpec::rect(ex[i], ey[j], ex[i + 1], ey[j + 1], c);
                p.stroke = Some((0.2, c));
                p.tip = format!("{} = {}\n{} = {}\n{zname} = {}", xc.name, fmt_val(gx[i], -1), yc.name, fmt_val(gy[j], -1), fmt_val(*v, -1));
                spec.patches.push(p);
                if o.cell_values {
                    let lum = 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
                    let mut t = TextSpec::pinned([gx[i], gy[j]], fmt_val(*v, o.decimals), HAlign::Center, 0, 0.7);
                    t.color = Some(if lum < 140.0 { [255, 255, 255] } else { [0, 0, 0] });
                    spec.texts.push(t);
                }
            }
        }
        if o.colorbar {
            spec.colorbar = Some(cb);
        }
        return spec;
    }
    let (fx, fy, fz) = refine(&gx, &gy, &gz, o.refine.clamp(1, 8));
    // two triangles per cell
    let mut tris: Vec<[[f64; 3]; 3]> = Vec::new();
    for j in 0..fy.len() - 1 {
        for i in 0..fx.len() - 1 {
            let c = |a: usize, b: usize| [fx[a], fy[b], fz[b][a]];
            let (p00, p10, p01, p11) = (c(i, j), c(i + 1, j), c(i, j + 1), c(i + 1, j + 1));
            for t in [[p00, p10, p11], [p00, p11, p01]] {
                if t.iter().all(|p| p[2].is_finite()) {
                    tris.push(t);
                }
            }
        }
    }
    if matches!(o.mode, ContourMode::Filled | ContourMode::FilledLines) {
        // values beyond the outer levels fall in the end bands
        let mut lv = levels.clone();
        lv[0] = lv[0].min(zlo);
        let last = lv.len() - 1;
        lv[last] = lv[last].max(zhi);
        for w in 0..lv.len() - 1 {
            let (lo, hi) = (lv[w], lv[w + 1]);
            let c = cb.color(0.5 * (levels[w] + levels[(w + 1).min(levels.len() - 1)]));
            for t in &tris {
                let zmin = t.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
                let zmax = t.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max);
                if zmax < lo || zmin > hi {
                    continue;
                }
                let poly = band(*t, lo, hi);
                if poly.len() >= 3 {
                    let mut p = PatchSpec::filled(poly, c);
                    // a hairline in the fill colour hides the seams between pieces
                    p.stroke = Some((0.5, c));
                    p.tip = format!("{zname}: {} – {}", fmt_val(levels[w], -1), fmt_val(levels[(w + 1).min(levels.len() - 1)], -1));
                    spec.patches.push(p);
                }
            }
        }
    }
    if matches!(o.mode, ContourMode::Lines | ContourMode::FilledLines) {
        let fg = st.ink().fg;
        for l in &levels {
            let segs: Vec<[[f64; 2]; 2]> = tris.iter().filter_map(|t| iso(*t, *l)).collect();
            let color = o.line_color.unwrap_or(if o.mode == ContourMode::Lines { cb.color(*l) } else { fg });
            for pl in join(segs) {
                if pl.len() < 2 {
                    continue;
                }
                let mut s = SeriesSpec::line(pl.clone(), color, o.line_width);
                s.tips = vec![format!("{zname} = {}", fmt_val(*l, -1)); pl.len()];
                if o.labels && pl.len() >= 6 {
                    let mid = pl[pl.len() / 2];
                    let mut t = TextSpec::pinned(mid, fmt_val(*l, o.decimals), HAlign::Center, 0, 0.7);
                    t.color = Some(color);
                    spec.texts.push(t);
                }
                spec.series.push(s);
            }
        }
    }
    if o.points {
        let pts: Vec<[f64; 2]> = gy.iter().flat_map(|y| gx.iter().map(move |x| [*x, *y])).collect();
        let mut s = SeriesSpec::line(pts, [0, 0, 0], 0.0);
        s.line = LineKind::None;
        s.marker = Marker::Plus;
        s.size = 1.5;
        spec.series.push(s);
    }
    if o.colorbar && o.mode != ContourMode::Lines || (o.mode == ContourMode::Lines && o.colorbar && o.line_color.is_none()) {
        spec.colorbar = Some(cb);
    }
    spec
}

// ------------------------------------------------------------------ dispatch

/// The chart as a figure description.
pub fn spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    match def.kind {
        PlotKind::Bar => bar_spec(def, inp, st),
        PlotKind::Waterfall => waterfall_spec(def, inp),
        PlotKind::Pie => pie_spec(def, inp, st),
        PlotKind::Scatter => scatter_spec(def, inp, st),
        PlotKind::Histogram => histogram_spec(def, inp),
        PlotKind::BoxPlot => box_violin_spec(def, inp, false),
        PlotKind::Violin => box_violin_spec(def, inp, true),
        PlotKind::Contour => contour_spec(def, inp, st),
        PlotKind::Sankey => crate::sankey::spec(def, inp, st),
        PlotKind::Composite => crate::pinch::spec(def, inp, st),
        PlotKind::Psychro => crate::psychro::spec(def, inp, st),
        PlotKind::Vle => crate::vle::spec(def, inp, st),
        _ => PlotSpec::default(),
    }
}

// ------------------------------------------------------------------ side panel

fn color_opt(ui: &mut egui::Ui, c: &mut Option<[u8; 3]>, auto: [u8; 3], alpha: Option<&mut f32>) {
    let mut v = c.unwrap_or(auto);
    let r = match alpha {
        Some(a) => crate::colour_ui::edit_srgba(ui, &mut v, a),
        None => crate::colour_ui::edit_srgb(ui, &mut v),
    };
    let r = r.on_hover_text(if c.is_some() { "Colour (right-click: automatic)" } else { "Colour (automatic; pick one to set it)" });
    if r.changed() {
        *c = Some(v);
    }
    if r.secondary_clicked() {
        *c = None;
    }
}

/// Expression field with its value (or the error) next to it.
fn expr_field(ui: &mut egui::Ui, scope: &Scope, e: &mut String, width: f32) {
    ui.add(egui::TextEdit::singleline(e).hint_text("variable or expression").desired_width(width).font(egui::TextStyle::Monospace));
    match scope.eval(e) {
        Ok((v, u)) => {
            ui.label(RichText::new(format!("= {}{}", fmt_val(v, -1), if u.is_empty() || u == "-" { String::new() } else { format!(" {u}") })).small().weak());
        }
        Err(msg) if !e.trim().is_empty() => {
            ui.label(RichText::new("⚠").color(egui::Color32::from_rgb(200, 120, 0))).on_hover_text(msg);
        }
        Err(_) => {}
    }
}

pub fn decimals_ui(ui: &mut egui::Ui, d: &mut i32) {
    ui.add(egui::DragValue::new(d).range(-1..=8).custom_formatter(|v, _| if v < 0.0 { "auto".into() } else { format!("{v}") }))
        .on_hover_text("Decimals of the values (auto: significant figures)");
}

fn cmap_combo(ui: &mut egui::Ui, id: &str, c: &mut Cmap, rev: &mut bool) {
    ui.horizontal(|ui| {
        ui.label("Colour map");
        egui::ComboBox::from_id_salt(id).selected_text(c.label()).show_ui(ui, |ui| {
            for m in Cmap::ALL {
                ui.selectable_value(c, m, m.label());
            }
        });
        ui.checkbox(rev, "reversed");
    });
}

/// Columns of the plot's source, with the data combo and table combo.
fn source_ui(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) -> Vec<Column> {
    egui::ComboBox::from_label("Data").selected_text(def.source.label()).show_ui(ui, |ui| {
        for s in crate::plots::Source::ALL {
            ui.selectable_value(&mut def.source, s, s.label());
        }
    });
    crate::plots::table_combo(ui, def, inp);
    crate::plots::columns(def.source, def.table, inp)
}

fn col_combo(ui: &mut egui::Ui, id: &str, label: &str, v: &mut String, names: &[String], allow_empty: bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        crate::plots::combo(ui, id, v, names, allow_empty);
    });
}

/// Series of columns (bars from a table, distributions): column, colour, name.
fn series_ui(ui: &mut egui::Ui, def: &mut PlotDef, names: &[String], st: &PlotStyle) {
    let mut remove = None;
    for (k, s) in def.series.iter_mut().enumerate() {
        ui.push_id(("ser", k), |ui| {
            ui.horizontal(|ui| {
                crate::plots::combo(ui, "y", &mut s.y, names, false);
                crate::colour_ui::edit_srgba(ui, &mut s.color, &mut s.alpha);
                ui.add(egui::TextEdit::singleline(&mut s.label).hint_text("name").desired_width(70.0));
                if ui.small_button("del").clicked() {
                    remove = Some(k);
                }
            });
        });
    }
    if let Some(k) = remove {
        def.series.remove(k);
    }
    if ui.button("+ series").clicked() && !names.is_empty() {
        let next = names.iter().find(|n| **n != def.x && !def.series.iter().any(|s| &s.y == *n)).cloned().unwrap_or_else(|| names[0].clone());
        def.series.push(Series::styled(&next, def.series.len(), st));
    }
}

/// Items editor: label, expressions, colour and (waterfall) step kind.
fn items_ui(ui: &mut egui::Ui, def: &mut PlotDef, scope: &Scope, st: &PlotStyle, nexpr: usize, steps: bool, explode: bool) {
    let mut remove = None;
    let mut up = None;
    let n = def.ch.items.len();
    let snames: Vec<String> = def.series.iter().enumerate().map(|(k, s)| if s.label.is_empty() { format!("Series {}", k + 1) } else { s.label.clone() }).collect();
    for (i, it) in def.ch.items.iter_mut().enumerate() {
        ui.push_id(("item", i), |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut it.label).hint_text("label").desired_width(110.0));
                color_opt(ui, &mut it.color, st.cat_color(i, n), Some(&mut it.alpha));
                if steps {
                    egui::ComboBox::from_id_salt("step").width(80.0).selected_text(it.step.label()).show_ui(ui, |ui| {
                        for s in Step::ALL {
                            ui.selectable_value(&mut it.step, s, s.label());
                        }
                    });
                }
                if explode {
                    ui.add(egui::DragValue::new(&mut it.explode).range(0.0..=0.5).speed(0.01).prefix("out ")).on_hover_text("Pull the slice out by this fraction of the radius");
                }
                if i > 0 && ui.small_button("up").clicked() {
                    up = Some(i);
                }
                if ui.small_button("del").clicked() {
                    remove = Some(i);
                }
            });
            while it.exprs.len() < nexpr {
                it.exprs.push(String::new());
            }
            for k in 0..nexpr {
                ui.horizontal(|ui| {
                    if nexpr > 1 {
                        ui.label(RichText::new(snames.get(k).cloned().unwrap_or_default()).small());
                    }
                    if !(steps && it.step == Step::Total) {
                        expr_field(ui, scope, &mut it.exprs[k], 150.0);
                    } else {
                        ui.label(RichText::new("running total").small().weak());
                    }
                });
            }
            ui.add_space(2.0);
        });
    }
    if let Some(i) = remove {
        def.ch.items.remove(i);
    }
    if let Some(i) = up {
        def.ch.items.swap(i, i - 1);
    }
    if ui.button("+ item").clicked() {
        def.ch.items.push(Item { label: format!("Item {}", n + 1), exprs: vec![String::new(); nexpr], ..Default::default() });
    }
}

/// Side panel of the chart types of this module and the others built on it.
pub fn side(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, st: &PlotStyle) {
    let scope = Scope::new(inp.analysis, inp.display_units);
    match def.kind {
        PlotKind::Bar => {
            ui.horizontal(|ui| {
                ui.label("Values");
                ui.selectable_value(&mut def.ch.data, DataMode::Values, "typed").on_hover_text("Each bar a variable or an expression of the solution");
                ui.selectable_value(&mut def.ch.data, DataMode::Columns, "table rows").on_hover_text("Each row of a table a category, each series a column");
            });
            if def.ch.data == DataMode::Columns {
                let cols = source_ui(ui, def, inp);
                let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
                col_combo(ui, "bar_x", "Categories from", &mut def.x, &names, true);
                ui.horizontal(|ui| {
                    ui.label("Category prefix");
                    ui.add(egui::TextEdit::singleline(&mut def.ch.bar.cat_prefix).hint_text("e.g. T = ").desired_width(80.0));
                });
                ui.strong("Series (columns)");
                series_ui(ui, def, &names, st);
            } else {
                ui.strong("Series");
                ui.label(RichText::new("No series: one bar per item. Add series for grouped or stacked bars (one value per item and series).").small().weak());
                let mut remove = None;
                for (k, s) in def.series.iter_mut().enumerate() {
                    ui.push_id(("vs", k), |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut s.label).hint_text("series name").desired_width(110.0));
                            crate::colour_ui::edit_srgba(ui, &mut s.color, &mut s.alpha);
                            if ui.small_button("del").clicked() {
                                remove = Some(k);
                            }
                        });
                    });
                }
                if let Some(k) = remove {
                    def.series.remove(k);
                    for it in &mut def.ch.items {
                        if k < it.exprs.len() {
                            it.exprs.remove(k);
                        }
                    }
                }
                if ui.button("+ series").clicked() {
                    let n = def.series.len();
                    let mut s = Series::styled("", n, st);
                    s.label = format!("Series {}", n + 1);
                    def.series.push(s);
                }
                ui.strong("Items (bars)");
                let ne = def.series.len().max(1);
                items_ui(ui, def, &scope, st, ne, false, false);
                ui.checkbox(&mut def.ch.bar.per_bar_colors, "Colour each bar (single series)");
            }
            ui.separator();
            let o = &mut def.ch.bar;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.layout, BarLayout::Grouped, "Grouped");
                ui.selectable_value(&mut o.layout, BarLayout::Stacked, "Stacked");
                ui.selectable_value(&mut o.layout, BarLayout::Percent, "100 %");
            });
            ui.checkbox(&mut o.horizontal, "Horizontal bars");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.width).range(0.1..=1.0).speed(0.01).prefix("width ")).on_hover_text("Width of a bar group (fraction of the spacing)");
                ui.add(egui::DragValue::new(&mut o.gap).range(0.0..=0.8).speed(0.01).prefix("gap ")).on_hover_text("Space between the bars of a group");
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.edge).range(0.0..=3.0).speed(0.05).prefix("outline ").suffix(" pt"));
                crate::colour_ui::edit_srgb(ui, &mut o.edge_color);
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut o.values, "Values");
                egui::ComboBox::from_id_salt("bar_lp").width(80.0).selected_text(format!("{:?}", o.label_pos)).show_ui(ui, |ui| {
                    for p in [LabelPos::Outside, LabelPos::Inside, LabelPos::Center] {
                        ui.selectable_value(&mut o.label_pos, p, format!("{p:?}"));
                    }
                });
                decimals_ui(ui, &mut o.decimals);
            });
            ui.horizontal(|ui| {
                ui.label("Sort");
                ui.selectable_value(&mut o.sort, Sort::None, "none");
                ui.selectable_value(&mut o.sort, Sort::Ascending, "ascending");
                ui.selectable_value(&mut o.sort, Sort::Descending, "descending");
            });
        }
        PlotKind::Waterfall => {
            ui.strong("Steps");
            ui.label(RichText::new("Start sets the total, Add and Subtract change it, Total shows it (as a subtotal or the result).").small().weak());
            items_ui(ui, def, &scope, st, 1, true, false);
            ui.separator();
            let o = &mut def.ch.waterfall;
            ui.horizontal(|ui| {
                ui.label("Colours");
                crate::colour_ui::edit_srgba(ui, &mut o.up, &mut o.alpha[0]).on_hover_text("Increase");
                crate::colour_ui::edit_srgba(ui, &mut o.down, &mut o.alpha[1]).on_hover_text("Decrease");
                crate::colour_ui::edit_srgba(ui, &mut o.total, &mut o.alpha[2]).on_hover_text("Start and totals");
            });
            ui.checkbox(&mut o.connectors, "Connectors between bars");
            ui.horizontal(|ui| {
                ui.checkbox(&mut o.values, "Values");
                decimals_ui(ui, &mut o.decimals);
            });
            ui.checkbox(&mut o.horizontal, "Horizontal");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.width).range(0.1..=1.0).speed(0.01).prefix("width "));
                ui.add(egui::DragValue::new(&mut o.edge).range(0.0..=3.0).speed(0.05).prefix("outline ").suffix(" pt"));
            });
        }
        PlotKind::Pie => {
            ui.horizontal(|ui| {
                ui.label("Values");
                ui.selectable_value(&mut def.ch.data, DataMode::Values, "typed");
                ui.selectable_value(&mut def.ch.data, DataMode::Columns, "a table column");
            });
            if def.ch.data == DataMode::Columns {
                let cols = source_ui(ui, def, inp);
                let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
                col_combo(ui, "pie_x", "Names from", &mut def.x, &names, true);
                if def.series.is_empty() && !names.is_empty() {
                    def.series.push(Series::styled(&names[names.len().min(2) - 1], 0, st));
                }
                if let Some(s) = def.series.first_mut() {
                    col_combo(ui, "pie_y", "Values", &mut s.y, &names, false);
                }
            } else {
                ui.strong("Slices");
                items_ui(ui, def, &scope, st, 1, false, true);
            }
            ui.separator();
            let o = &mut def.ch.pie;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.hole, 0.0, "Pie");
                if ui.selectable_label(o.hole > 0.0, "Donut").clicked() && o.hole == 0.0 {
                    o.hole = 0.5;
                }
                if o.hole > 0.0 {
                    ui.add(egui::DragValue::new(&mut o.hole).range(0.05..=0.9).speed(0.01).prefix("hole "));
                }
            });
            if o.hole > 0.0 {
                ui.horizontal(|ui| {
                    ui.label("Centre text");
                    ui.add(egui::TextEdit::singleline(&mut o.center).hint_text("{total} for the sum").desired_width(130.0));
                });
            }
            egui::ComboBox::from_label("Slice labels").selected_text(o.text.label()).show_ui(ui, |ui| {
                for t in PieText::ALL {
                    ui.selectable_value(&mut o.text, t, t.label());
                }
            });
            ui.horizontal(|ui| {
                ui.selectable_value(&mut o.text_pos, LabelPos::Inside, "inside");
                ui.selectable_value(&mut o.text_pos, LabelPos::Outside, "outside");
                decimals_ui(ui, &mut o.decimals);
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.start).range(-360.0..=360.0).speed(1.0).prefix("start ").suffix("°"));
                ui.checkbox(&mut o.clockwise, "clockwise");
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.min_pct).range(0.0..=20.0).speed(0.1).prefix("hide labels < ").suffix(" %"));
                ui.add(egui::DragValue::new(&mut o.edge).range(0.0..=4.0).speed(0.05).prefix("gap ").suffix(" pt"));
            });
        }
        PlotKind::Scatter => {
            let cols = source_ui(ui, def, inp);
            let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
            if names.is_empty() {
                ui.label(RichText::new("No data yet: run a parametric table, solve a model with arrays, or run an optimisation.").weak());
                return;
            }
            for (f, k) in [(&mut def.x, 0usize), (&mut def.y3, 1)] {
                if f.is_empty() || find(&cols, f).is_none() {
                    *f = names[k.min(names.len() - 1)].clone();
                }
            }
            col_combo(ui, "sc_x", "x", &mut def.x, &names, false);
            col_combo(ui, "sc_y", "y", &mut def.y3, &names, false);
            col_combo(ui, "sc_c", "colour by", &mut def.z3, &names, true);
            let o = &mut def.ch.scatter;
            col_combo(ui, "sc_s", "size by", &mut o.size_by, &names, true);
            cmap_combo(ui, "sc_cmap", &mut o.cmap, &mut o.reverse);
            ui.horizontal(|ui| {
                ui.label("Colour range");
                ui.add(egui::TextEdit::singleline(&mut o.cmin).hint_text("min").desired_width(55.0));
                ui.add(egui::TextEdit::singleline(&mut o.cmax).hint_text("max").desired_width(55.0));
            });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("sc_m").width(70.0).selected_text(format!("{:?}", o.marker)).show_ui(ui, |ui| {
                    for m in [Marker::Circle, Marker::Square, Marker::Diamond, Marker::Up, Marker::Down, Marker::Cross, Marker::Plus] {
                        ui.selectable_value(&mut o.marker, m, format!("{m:?}"));
                    }
                });
                if o.size_by.is_empty() {
                    ui.add(egui::DragValue::new(&mut o.size).range(0.5..=10.0).speed(0.05).prefix("size ").suffix(" pt"));
                } else {
                    ui.add(egui::DragValue::new(&mut o.size_range[0]).range(0.3..=10.0).speed(0.05).prefix("size "));
                    ui.add(egui::DragValue::new(&mut o.size_range[1]).range(0.3..=15.0).speed(0.05).prefix("to ").suffix(" pt"));
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut o.line, "Join the points");
                if o.line {
                    crate::colour_ui::edit_srgb(ui, &mut o.line_color);
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut o.colorbar, "Colour bar");
                ui.add(egui::TextEdit::singleline(&mut o.cbar_label).hint_text("label (auto)").desired_width(110.0));
            });
        }
        PlotKind::Histogram | PlotKind::BoxPlot | PlotKind::Violin => {
            let cols = source_ui(ui, def, inp);
            let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
            ui.strong("Data (columns)");
            series_ui(ui, def, &names, st);
            ui.separator();
            let kind = def.kind;
            let o = &mut def.ch.dist;
            if kind == PlotKind::Histogram {
                egui::ComboBox::from_label("Bins").selected_text(o.bins.label()).show_ui(ui, |ui| {
                    for b in BinRule::ALL {
                        ui.selectable_value(&mut o.bins, b, b.label());
                    }
                });
                match o.bins {
                    BinRule::Count => {
                        ui.add(egui::DragValue::new(&mut o.nbins).range(1..=200).prefix("bins "));
                    }
                    BinRule::Width => {
                        ui.add(egui::DragValue::new(&mut o.bin_width).speed(0.01).prefix("width "));
                    }
                    _ => {}
                }
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut o.norm, Norm::Count, "count");
                    ui.selectable_value(&mut o.norm, Norm::Probability, "fraction");
                    ui.selectable_value(&mut o.norm, Norm::Density, "density");
                    ui.checkbox(&mut o.cumulative, "cumulative");
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut o.layout, HistLayout::Overlay, "overlaid");
                    ui.selectable_value(&mut o.layout, HistLayout::Stacked, "stacked");
                    ui.selectable_value(&mut o.layout, HistLayout::Dodge, "side by side");
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut o.step, "Outline only");
                    ui.add(egui::DragValue::new(&mut o.alpha).range(0.1..=1.0).speed(0.01).prefix("opacity "));
                });
            } else {
                if kind == PlotKind::BoxPlot {
                    egui::ComboBox::from_label("Whiskers").selected_text(format!("{:?}", o.whisker)).show_ui(ui, |ui| {
                        ui.selectable_value(&mut o.whisker, Whisker::Tukey, "Tukey (1.5 IQR)");
                        ui.selectable_value(&mut o.whisker, Whisker::MinMax, "MinMax");
                        ui.selectable_value(&mut o.whisker, Whisker::P5, "P5 (5th–95th percentile)");
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label("Bandwidth");
                        ui.selectable_value(&mut o.bandwidth, Bandwidth::Scott, "Scott");
                        ui.selectable_value(&mut o.bandwidth, Bandwidth::Silverman, "Silverman");
                        ui.add(egui::DragValue::new(&mut o.bw_adjust).range(0.1..=5.0).speed(0.01).prefix("× "));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Inside");
                        ui.selectable_value(&mut o.inner, Inner::Box, "box");
                        ui.selectable_value(&mut o.inner, Inner::Quartiles, "quartiles");
                        ui.selectable_value(&mut o.inner, Inner::None, "none");
                    });
                }
                ui.horizontal(|ui| {
                    ui.checkbox(&mut o.outliers, "Outliers");
                    ui.checkbox(&mut o.mean, "Mean");
                    ui.checkbox(&mut o.points, "All points");
                });
                ui.checkbox(&mut o.horizontal, "Horizontal");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut o.width).range(0.1..=1.0).speed(0.01).prefix("width "));
                    ui.add(egui::DragValue::new(&mut o.alpha).range(0.1..=1.0).speed(0.01).prefix("opacity "));
                });
            }
            ui.add(egui::DragValue::new(&mut o.edge).range(0.0..=3.0).speed(0.05).prefix("outline ").suffix(" pt"));
        }
        PlotKind::Contour => {
            let cols = source_ui(ui, def, inp);
            let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
            if names.is_empty() {
                ui.label(RichText::new("No data yet.").weak());
                return;
            }
            for (f, k) in [(&mut def.x, 0usize), (&mut def.y3, 1), (&mut def.z3, 2)] {
                if f.is_empty() || find(&cols, f).is_none() {
                    *f = names[k.min(names.len() - 1)].clone();
                }
            }
            col_combo(ui, "ct_x", "x", &mut def.x, &names, false);
            col_combo(ui, "ct_y", "y", &mut def.y3, &names, false);
            col_combo(ui, "ct_z", "z", &mut def.z3, &names, false);
            ui.label(RichText::new("x and y must form a full grid: a parametric table with two inputs, every x with every y.").small().weak());
            let o = &mut def.ch.contour;
            egui::ComboBox::from_label("Show").selected_text(o.mode.label()).show_ui(ui, |ui| {
                for m in ContourMode::ALL {
                    ui.selectable_value(&mut o.mode, m, m.label());
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut o.levels).range(2..=50).prefix("levels ≈ "));
                ui.add(egui::TextEdit::singleline(&mut o.level_list).hint_text("or list: 0.4, 0.42, …").desired_width(120.0));
            });
            cmap_combo(ui, "ct_cmap", &mut o.cmap, &mut o.reverse);
            if o.mode != ContourMode::Heatmap {
                ui.horizontal(|ui| {
                    ui.label("Lines");
                    color_opt(ui, &mut o.line_color, st.ink().fg, None);
                    ui.add(egui::DragValue::new(&mut o.line_width).range(0.1..=3.0).speed(0.02).prefix("w ").suffix(" pt"));
                    ui.checkbox(&mut o.labels, "values");
                    decimals_ui(ui, &mut o.decimals);
                });
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut o.refine).range(1..=8).prefix("smoothing × "))
                        .on_hover_text("Interpolate the grid (bicubic, Catmull–Rom) to this many times as many intervals: smoother curves");
                    ui.checkbox(&mut o.points, "computed points");
                });
            } else {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut o.cell_values, "Values in the cells");
                    decimals_ui(ui, &mut o.decimals);
                });
            }
            ui.horizontal(|ui| {
                ui.checkbox(&mut o.colorbar, "Colour bar");
                ui.add(egui::TextEdit::singleline(&mut o.cbar_label).hint_text("label (auto)").desired_width(110.0));
            });
        }
        PlotKind::Sankey => crate::sankey::side(ui, def, &scope, st),
        PlotKind::Composite => crate::pinch::side(ui, def, inp, &scope),
        PlotKind::Psychro => crate::psychro::side(ui, def, inp),
        PlotKind::Vle => crate::vle::side(ui, def, inp),
        _ => {}
    }
}

/// Defaults of a new chart: example items, series or columns.
pub fn init(def: &mut PlotDef, inp: &PlotInputs, st: &PlotStyle) {
    let cols = crate::plots::columns(def.source, def.table, inp);
    let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
    match def.kind {
        PlotKind::Bar | PlotKind::Waterfall | PlotKind::Pie => {
            def.legend = def.kind == PlotKind::Pie;
            if def.kind == PlotKind::Waterfall {
                def.ch.items = vec![
                    Item { step: Step::Start, ..Item::new("Input", "") },
                    Item { step: Step::Subtract, ..Item::new("Loss", "") },
                    Item { step: Step::Total, ..Item::new("Output", "") },
                ];
            } else {
                def.ch.items = vec![Item::new("A", ""), Item::new("B", "")];
            }
        }
        PlotKind::Histogram | PlotKind::BoxPlot | PlotKind::Violin => {
            if let Some(n) = names.iter().find(|n| *n != "i") {
                def.series.push(Series::styled(n, 0, st));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_like_numpy() {
        let s = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(quantile(&s, 0.25), 1.75);
        assert_eq!(quantile(&s, 0.5), 2.5);
        assert_eq!(quantile(&s, 1.0), 4.0);
    }

    #[test]
    fn bins_and_counts() {
        let d: Vec<f64> = (0..100).map(|i| i as f64).collect();
        let o = DistOpts { bins: BinRule::Count, nbins: 4, ..Default::default() };
        let e = bin_edges(&d, &o);
        assert_eq!(e.len(), 5);
        let c = hist_counts(&d, &e);
        assert_eq!(c.iter().sum::<f64>(), 100.0);
        // numpy: [25, 25, 25, 25] for 0..99 in 4 bins
        assert_eq!(c, vec![25.0, 25.0, 25.0, 25.0]);
        // Sturges: ceil(log2 100) + 1 = 8
        let o = DistOpts { bins: BinRule::Sturges, ..Default::default() };
        assert_eq!(bin_edges(&d, &o).len(), 9);
    }

    #[test]
    fn levels_and_bands() {
        assert_eq!(nice_levels(0.0, 1.0, 5), vec![0.0, 0.2, 0.4, 0.6000000000000001, 0.8, 1.0]);
        // a triangle with z = x: the band 0.25..0.75 is a quadrilateral
        let t = [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        let b = band(t, 0.25, 0.75);
        assert_eq!(b.len(), 4);
        assert!(iso(t, 0.5).is_some());
        let g = grid(&[1.0, 2.0, 1.0, 2.0], &[5.0, 5.0, 6.0, 6.0], &[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(g.2, vec![vec![1.0, 2.0], vec![3.0, 4.0]]);
        let (fx, _, fz) = refine(&g.0, &g.1, &g.2, 2);
        assert_eq!(fx.len(), 3);
        assert!((fz[1][1] - 2.5).abs() < 1e-12);
    }

    /// z constant along the rows of the grid, at a level: the line lies on
    /// the sides of the triangles.
    #[test]
    fn level_on_grid_line() {
        let (lo, hi) = ([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]], [[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 2.0, 2.0]]);
        assert_eq!(iso(lo, 1.0), None);
        assert_eq!(iso(hi, 1.0), Some([[0.0, 1.0], [1.0, 1.0]]));
        assert_eq!(iso([[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 0.0]], 1.0), None, "drawn once, by the triangle above");
    }

    #[test]
    fn joins_large_and_small_coordinates() {
        for k in [1e-12, 1.0, 1e7, 1e12] {
            // the shared end differs in the last digits, as interpolated from either side
            let s = vec![[[1.0 * k, 0.1], [2.0 * k, 0.2]], [[2.0 * k * (1.0 + 4e-16), 0.2], [3.0 * k, 0.3]], [[5.0 * k, 0.1], [6.0 * k, 0.1]]];
            assert_eq!(join(s).len(), 2, "{k}");
        }
    }

    #[test]
    fn bins_narrower_than_the_resolution() {
        let o = DistOpts { bins: BinRule::Width, bin_width: 0.0, ..Default::default() };
        assert!(bin_edges(&[300.0, 300.0 + 6e-14], &o).len() < 10);
    }

    /// Powers shown in kW and MW in one chart are drawn in one unit.
    #[test]
    fn mixed_units_share_the_scale() {
        let a = crate::analysis::run(crate::analysis::Request {
            gen: 1,
            text: "W_1 = 500 [kW]\nW_2 = 2 [MW]\nP[1] = 1 [bar]\nP[2] = 500 [kPa]\nT_1 = 300 [K]\nT_2 = 77 [C]\nm_dot = 7200 [kg/h]\n".into(),
            opts: Default::default(),
            solve: true,
            solve_opts: Default::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        });
        let (tables, studies, du) = (Vec::new(), crate::studies_ui::StudiesUi::default(), Default::default());
        let inp = PlotInputs { analysis: &a, tables: &tables, studies: &studies, display_units: &du, unit_prefs: None, script: "", cycle: None };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9 * b.abs(), "{a} != {b}");
        // terms of an expression
        let s = Scope::new(&a, &du);
        near(s.num("W_1 + W_2"), 2500.0);
        near(s.num("T_2 - T_1"), 50.15);
        near(s.num("P[2]/P[1]"), 5.0);
        // a value typed for an axis is read in the unit of the axis
        near(Scope::new(&a, &du).axis(&dfcore::units::Unit::si(dfcore::units::Dim::MASS_FLOW)).num("m_dot"), 2.0);
        // items of a chart
        let mut def = PlotDef::new("p".into(), PlotKind::Pie);
        def.ch.data = DataMode::Values;
        def.ch.items = vec![Item::new("a", "W_1"), Item::new("b", "W_2")];
        let sp = pie_spec(&def, &inp, &PlotStyle::default());
        assert!(sp.patches[1].tip.contains("80.0 %") && sp.patches[1].tip.contains("2000"), "{}", sp.patches[1].tip);
        // elements of an array
        let cols = crate::plots::columns(crate::plots::Source::Arrays, 0, &inp);
        let p = find(&cols, "P").unwrap();
        assert_eq!(p.unit, "bar");
        near(p.values[1], 5.0);
    }

    #[test]
    fn joined_lines() {
        let s = vec![[[0.0, 0.0], [1.0, 0.0]], [[2.0, 0.0], [1.0, 0.0]], [[5.0, 5.0], [6.0, 5.0]]];
        let j = join(s);
        assert_eq!(j.len(), 2);
        assert_eq!(j.iter().map(|l| l.len()).max(), Some(3));
    }
}
