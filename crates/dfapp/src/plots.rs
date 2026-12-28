//! Plots tab: 2D XY plots of tables and arrays, thermodynamic property
//! diagrams (T-s, P-h, P-v, h-s, T-h) with the saturation dome and the cycle
//! states, and 3D surface / scatter plots. Every plot can be exported as a
//! self-contained Python (matplotlib) script for publication-quality output.

use crate::analysis::Analysis;
use crate::curves;
use crate::editor::fmt_num;
use crate::figplot::{owned, Lbl, PatchSpec, PlotSpec, SeriesSpec, TextSpec};
use crate::plotstyle::{PlotStyle, SCREEN_PX_PER_PT};
use crate::studies_ui::{conv, to_shared, ParamTable, StudiesUi};
use crate::varname::{self, Seg};
use dfcore::props::{backend, coolprop_fluid, Key, PROPERTY_FUNCTIONS};
use eframe::egui::{self, Color32, Pos2, RichText, Stroke, Vec2};
use egui_plot::{AxisHints, GridMark, HPlacement, HoverPosition, Line, LineStyle, MarkerShape, Plot, PlotPoint, PlotUi, Points, Polygon, VLine};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::sync::Arc;

// ------------------------------------------------------------------ definitions

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum PlotKind {
    XY,
    Property,
    Surface,
    Bar,
    Waterfall,
    Pie,
    Scatter,
    Histogram,
    BoxPlot,
    Violin,
    Contour,
    Sankey,
    /// Composite curves (pinch analysis).
    Composite,
    Psychro,
    /// Phase equilibrium of binary mixtures.
    Vle,
}

impl PlotKind {
    /// Entries of the new-plot menu, by section.
    pub const MENU: [(&'static str, &'static [PlotKind]); 4] = [
        ("Charts", &[PlotKind::XY, PlotKind::Bar, PlotKind::Waterfall, PlotKind::Pie, PlotKind::Scatter]),
        ("Distributions", &[PlotKind::Histogram, PlotKind::BoxPlot, PlotKind::Violin]),
        ("Maps and flows", &[PlotKind::Contour, PlotKind::Surface, PlotKind::Sankey]),
        ("Thermodynamics", &[PlotKind::Property, PlotKind::Composite, PlotKind::Vle, PlotKind::Psychro]),
    ];
    pub fn label(self) -> &'static str {
        match self {
            PlotKind::XY => "XY plot",
            PlotKind::Property => "Property diagram (T-s, P-h, P-T…)",
            PlotKind::Surface => "3D surface / scatter",
            PlotKind::Bar => "Bar chart",
            PlotKind::Waterfall => "Waterfall (cascade)",
            PlotKind::Pie => "Pie / donut",
            PlotKind::Scatter => "Scatter coloured by a variable",
            PlotKind::Histogram => "Histogram",
            PlotKind::BoxPlot => "Box plot",
            PlotKind::Violin => "Violin plot",
            PlotKind::Contour => "Contour map / heat map",
            PlotKind::Sankey => "Sankey / Grassmann diagram",
            PlotKind::Composite => "Composite curves (T-Q, pinch)",
            PlotKind::Psychro => "Psychrometric chart",
            PlotKind::Vle => "Mixture phase diagram (T-x-y, P-x-y)",
        }
    }
    /// Short tag in the list of plots.
    fn tag(self) -> &'static str {
        match self {
            PlotKind::XY => "XY",
            PlotKind::Property => "",
            PlotKind::Surface => "3D",
            PlotKind::Bar => "bars",
            PlotKind::Waterfall => "waterfall",
            PlotKind::Pie => "pie",
            PlotKind::Scatter => "scatter",
            PlotKind::Histogram => "histogram",
            PlotKind::BoxPlot => "box",
            PlotKind::Violin => "violin",
            PlotKind::Contour => "contour",
            PlotKind::Sankey => "Sankey",
            PlotKind::Composite => "T-Q",
            PlotKind::Psychro => "psychro",
            PlotKind::Vle => "VLE",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            PlotKind::XY => "Lines and markers of table columns or arrays, with a right axis",
            PlotKind::Property => "Saturation dome, isobars and the cycle's states and processes; P-T with the supercritical region and the Widom line",
            PlotKind::Surface => "z over an x-y grid, rotatable",
            PlotKind::Bar => "Grouped, stacked or 100 % bars of typed values or table rows",
            PlotKind::Waterfall => "A total built step by step: inputs, losses, result",
            PlotKind::Pie => "Shares of a total",
            PlotKind::Scatter => "y against x, the colour (and size) set by other columns",
            PlotKind::Histogram => "Distribution of one or more columns",
            PlotKind::BoxPlot => "Quartiles, whiskers and outliers of columns",
            PlotKind::Violin => "Density of columns (kernel estimate)",
            PlotKind::Contour => "z over a two-input table as contours or cells",
            PlotKind::Sankey => "Flows between nodes as bands (energy, exergy, mass, cost…)",
            PlotKind::Composite => "Hot and cold composite curves, grand composite, pinch targets, and the chain of the cycle's heat exchangers",
            PlotKind::Psychro => "Humidity ratio against temperature with RH, wet-bulb, enthalpy and volume lines (CoolProp humid air)",
            PlotKind::Vle => "Bubble and dew curves of a binary mixture (CoolProp)",
        }
    }
    /// Drawn by [`crate::charts`] and [`crate::chartview`].
    pub fn is_chart(self) -> bool {
        !matches!(self, PlotKind::XY | PlotKind::Property | PlotKind::Surface)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Source {
    Parametric,
    Arrays,
    OptHistory,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Parametric, Source::Arrays, Source::OptHistory];
    pub fn label(self) -> &'static str {
        match self {
            Source::Parametric => "Parametric table",
            Source::Arrays => "Arrays (by index)",
            Source::OptHistory => "Optimisation history",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum LineKind {
    Solid,
    Dashed,
    Dotted,
    None,
    DashDot,
}

impl LineKind {
    const ALL: [LineKind; 5] = [LineKind::Solid, LineKind::Dashed, LineKind::Dotted, LineKind::DashDot, LineKind::None];
    /// Line cycle of the journal styles (matplotlib's '-', '--', ':', '-.').
    pub const CYCLE: [LineKind; 4] = [LineKind::Solid, LineKind::Dashed, LineKind::Dotted, LineKind::DashDot];
    fn egui(self) -> LineStyle {
        // egui_plot has no dash-dot: a short dash stands for it on screen
        match self {
            LineKind::Dashed => LineStyle::Dashed { length: 8.0 },
            LineKind::Dotted => LineStyle::Dotted { spacing: 5.0 },
            LineKind::DashDot => LineStyle::Dashed { length: 3.0 },
            _ => LineStyle::Solid,
        }
    }
    fn py(self) -> &'static str {
        match self {
            LineKind::Solid => "-",
            LineKind::Dashed => "--",
            LineKind::Dotted => ":",
            LineKind::DashDot => "-.",
            LineKind::None => "none",
        }
    }
    fn label(self) -> &'static str {
        match self {
            LineKind::Solid => "Solid",
            LineKind::Dashed => "Dashed",
            LineKind::Dotted => "Dotted",
            LineKind::DashDot => "Dash-dot",
            LineKind::None => "None",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Marker {
    None,
    Circle,
    Square,
    Diamond,
    Up,
    Down,
    Cross,
    Plus,
}

impl Marker {
    /// Marker cycle of the journal styles.
    pub const CYCLE: [Marker; 7] = [Marker::Circle, Marker::Square, Marker::Up, Marker::Diamond, Marker::Down, Marker::Cross, Marker::Plus];
    const ALL: [Marker; 8] = [Marker::None, Marker::Circle, Marker::Square, Marker::Diamond, Marker::Up, Marker::Down, Marker::Cross, Marker::Plus];
    fn egui(self) -> Option<MarkerShape> {
        Some(match self {
            Marker::None => return None,
            Marker::Circle => MarkerShape::Circle,
            Marker::Square => MarkerShape::Square,
            Marker::Diamond => MarkerShape::Diamond,
            Marker::Up => MarkerShape::Up,
            Marker::Down => MarkerShape::Down,
            Marker::Cross => MarkerShape::Cross,
            Marker::Plus => MarkerShape::Plus,
        })
    }
    fn py(self) -> &'static str {
        match self {
            Marker::None => "None",
            Marker::Circle => "'o'",
            Marker::Square => "'s'",
            Marker::Diamond => "'D'",
            Marker::Up => "'^'",
            Marker::Down => "'v'",
            Marker::Cross => "'x'",
            Marker::Plus => "'+'",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Diagram {
    Ts,
    Ph,
    Pv,
    Hs,
    Th,
    /// Phase diagram: the vapour-pressure curve up to the critical point.
    Pt,
}

impl Diagram {
    const ALL: [Diagram; 6] = [Diagram::Ts, Diagram::Ph, Diagram::Pv, Diagram::Hs, Diagram::Th, Diagram::Pt];
    fn label(self) -> &'static str {
        match self {
            Diagram::Ts => "T-s",
            Diagram::Ph => "P-h",
            Diagram::Pv => "P-v",
            Diagram::Hs => "h-s (Mollier)",
            Diagram::Th => "T-h",
            Diagram::Pt => "P-T (phase diagram)",
        }
    }
    /// (x, y) properties.
    fn axes(self) -> (Key, Key) {
        match self {
            Diagram::Ts => (Key::S, Key::T),
            Diagram::Ph => (Key::H, Key::P),
            Diagram::Pv => (Key::V, Key::P),
            Diagram::Hs => (Key::S, Key::H),
            Diagram::Th => (Key::H, Key::T),
            Diagram::Pt => (Key::T, Key::P),
        }
    }
    /// Conventional logarithmic axes (x, y).
    pub(crate) fn default_log(self) -> (bool, bool) {
        match self {
            Diagram::Ph => (false, true),
            Diagram::Pv => (true, true),
            Diagram::Pt => (false, true),
            _ => (false, false),
        }
    }
}

fn key_name(k: Key) -> &'static str {
    match k {
        Key::T => "T",
        Key::P => "P",
        Key::H => "h",
        Key::S => "s",
        Key::V => "v",
        _ => "?",
    }
}

/// An aspect of the plot style that the series take on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StylePart {
    Colours,
    /// Line kinds (solid, or cycling).
    Lines,
    Widths,
    /// Marker shapes, or none.
    Markers,
    MarkerSize,
    /// The legend's place: legends dragged by hand go back to it.
    LegendPlace,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Series {
    pub y: String,
    pub label: String,
    /// Line colour (also the markers' when `marker_color` is unset).
    pub color: [u8; 3],
    /// Marker colour, when different from the line's (absent in files
    /// before 0.3.0).
    #[serde(default)]
    pub marker_color: Option<[u8; 3]>,
    pub width: f32,
    pub line: LineKind,
    pub marker: Marker,
    pub size: f32,
    /// Plot against the secondary (right) y axis.
    #[serde(default)]
    pub y2: bool,
    /// Value labels at the points (off in files before 1.6).
    #[serde(default)]
    pub data_labels: DataLabels,
    /// Points labelled with `DataLabels::Selected`: 1-based numbers and
    /// ranges, such as "1, 3, 5-8".
    #[serde(default)]
    pub label_points: String,
    /// Opacity of the line and markers, bars, boxes or areas (1: opaque;
    /// absent before 1.9).
    #[serde(default = "crate::colour_ui::opaque")]
    pub alpha: f32,
}

/// Which points of a series show their value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DataLabels {
    #[default]
    Off,
    All,
    Selected,
}

impl DataLabels {
    pub const ALL: [DataLabels; 3] = [DataLabels::Off, DataLabels::All, DataLabels::Selected];
    pub fn label(self) -> &'static str {
        match self {
            DataLabels::Off => "No values",
            DataLabels::All => "All values",
            DataLabels::Selected => "Values at",
        }
    }
}

/// Indices (0-based) of the points named in a list such as "1, 3, 5-8"
/// (1-based, ranges inclusive); unreadable parts are skipped.
pub fn parse_points(s: &str, n: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in s.split([',', ';', ' ']).map(str::trim).filter(|p| !p.is_empty()) {
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<usize>().ok(), b.trim().parse::<usize>().ok()),
            None => {
                let v = part.parse::<usize>().ok();
                (v, v)
            }
        };
        if let (Some(a), Some(b)) = (a, b) {
            for k in a.min(b)..=a.max(b).min(n) {
                if k >= 1 && !out.contains(&(k - 1)) {
                    out.push(k - 1);
                }
            }
        }
    }
    out.sort_unstable();
    out
}

impl Series {
    /// The `k`-th series of a plot in the default style.
    pub(crate) fn new(y: &str, k: usize) -> Self {
        Series::styled(y, k, &PlotStyle::default())
    }
    /// The `k`-th series of a plot: colour, line kind, marker and widths
    /// from the style's cycles.
    pub(crate) fn styled(y: &str, k: usize, st: &PlotStyle) -> Self {
        let mut s = Series {
            y: y.into(),
            label: String::new(),
            color: [0, 0, 0],
            marker_color: None,
            width: 1.0,
            line: LineKind::Solid,
            marker: Marker::Circle,
            size: 2.0,
            y2: false,
            data_labels: DataLabels::Off,
            label_points: String::new(),
            alpha: 1.0,
        };
        s.restyle(k, st);
        s
    }
    /// Take the look of the `k`-th series of a style.
    pub(crate) fn restyle(&mut self, k: usize, st: &PlotStyle) {
        for part in [StylePart::Colours, StylePart::Lines, StylePart::Widths, StylePart::Markers, StylePart::MarkerSize] {
            self.restyle_part(k, st, part);
        }
        if self.line == LineKind::None {
            self.line = if st.cycle_lines { LineKind::CYCLE[k % LineKind::CYCLE.len()] } else { LineKind::Solid };
        }
    }
    /// Take one aspect of the look of the `k`-th series of a style, keeping
    /// the rest (a colour set by hand stays when only the markers change).
    pub(crate) fn restyle_part(&mut self, k: usize, st: &PlotStyle, part: StylePart) {
        match part {
            StylePart::Colours => {
                self.color = st.color(k);
                self.marker_color = None;
            }
            // a series drawn without a line keeps it so
            StylePart::Lines if self.line != LineKind::None => {
                self.line = if st.cycle_lines { LineKind::CYCLE[k % LineKind::CYCLE.len()] } else { LineKind::Solid };
            }
            StylePart::Lines => {}
            StylePart::Widths => self.width = st.line_pt,
            StylePart::Markers => {
                self.marker = match (st.markers, st.cycle_markers) {
                    (false, _) => Marker::None,
                    (true, false) => Marker::Circle,
                    (true, true) => Marker::CYCLE[k % Marker::CYCLE.len()],
                };
            }
            StylePart::MarkerSize => self.size = st.marker_pt,
            StylePart::LegendPlace => {}
        }
    }
    /// Data labels of the series: (index, value as shown).
    pub(crate) fn point_labels(&self, ys: &[f64]) -> Vec<(usize, String)> {
        let idx: Vec<usize> = match self.data_labels {
            DataLabels::Off => return Vec::new(),
            DataLabels::All => (0..ys.len()).collect(),
            DataLabels::Selected => parse_points(&self.label_points, ys.len()),
        };
        idx.into_iter().filter(|i| ys[*i].is_finite()).map(|i| (i, crate::numfmt::fmt(ys[i]))).collect()
    }
    fn color32(&self) -> Color32 {
        Color32::from_rgb(self.color[0], self.color[1], self.color[2])
    }
    /// Colour of the markers.
    fn marker_rgb(&self) -> [u8; 3] {
        self.marker_color.unwrap_or(self.color)
    }
    fn marker32(&self) -> Color32 {
        let [r, g, b] = self.marker_rgb();
        Color32::from_rgb(r, g, b)
    }
    /// Colour that stands for the series (legend, hover): the line's, or the
    /// markers' when there is no line.
    fn key32(&self) -> Color32 {
        if self.line == LineKind::None {
            self.marker32()
        } else {
            self.color32()
        }
    }
}

/// Colour of the isobars of property diagrams.
const ISOBAR: [u8; 3] = [120, 150, 190];

fn lbl_parts(parts: &[(String, Part)]) -> Vec<Lbl> {
    parts
        .iter()
        .map(|(t, k)| match k {
            Part::Text => Lbl::Text(t.clone()),
            Part::Name => Lbl::Name(t.clone()),
            Part::Unit => Lbl::Unit(t.clone()),
        })
        .collect()
}

/// The user's label as written, else the automatic one.
fn user_or(user: &str, auto: Vec<Lbl>) -> Vec<Lbl> {
    if user.is_empty() {
        auto
    } else {
        owned(&varname::label_segs(user))
    }
}

/// Automatic label of a y axis from its columns: the single column's header,
/// or the names separated by spaces followed by the unit when they share it
/// (`W_net W_c [kW]`), else each name with its unit (`eta_th [-] W_net [MW]`).
fn axis_label(cols: &[&Column]) -> String {
    axis_parts(cols).into_iter().map(|p| p.0).collect()
}

/// Kind of a piece of an axis label.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Text,
    Name,
    Unit,
}

/// [`axis_label`] in pieces.
fn axis_parts(cols: &[&Column]) -> Vec<(String, Part)> {
    let unit = |c: &Column| if c.unit == "-" { String::new() } else { c.unit.clone() };
    let bracket = |u: &str| vec![(" [".to_string(), Part::Text), (u.to_string(), Part::Unit), ("]".to_string(), Part::Text)];
    let with_unit = |name: &str, u: &str| {
        let mut v = vec![(name.to_string(), Part::Name)];
        if !u.is_empty() {
            v.extend(bracket(u));
        }
        v
    };
    match cols {
        [] => Vec::new(),
        [one] => with_unit(&one.name, if one.unit == "-" { "" } else { &one.unit }),
        _ => {
            let shared = cols.iter().all(|c| unit(c) == unit(cols[0]));
            let mut out = Vec::new();
            if shared {
                for (i, c) in cols.iter().enumerate() {
                    if i > 0 {
                        out.push((" ".to_string(), Part::Text));
                    }
                    out.push((c.name.clone(), Part::Name));
                }
                let u = unit(cols[0]);
                if !u.is_empty() {
                    out.extend(bracket(&u));
                }
            } else {
                // dimensionless columns get "[-]" so no unit reads as another's
                for (i, c) in cols.iter().enumerate() {
                    if i > 0 {
                        out.push((" ".to_string(), Part::Text));
                    }
                    out.extend(with_unit(&c.name, if c.unit.is_empty() || c.unit == "-" { "-" } else { &c.unit }));
                }
            }
            out
        }
    }
}

/// An axis label: the user's text as is, or the automatic one with the
/// variable names typeset (see [`crate::varname`]).
fn axis_text(ctx: &egui::Context, user: &str, auto: &[(String, Part)]) -> egui::WidgetText {
    if !user.is_empty() {
        return varname::widget_text(ctx, &varname::label_segs(user), egui::TextStyle::Body.resolve(&ctx.global_style()));
    }
    let segs: Vec<Seg> = auto
        .iter()
        .map(|(t, k)| match k {
            Part::Text => Seg::Text(t),
            Part::Name => Seg::Name(t),
            Part::Unit => Seg::Unit(t),
        })
        .collect();
    varname::widget_text(ctx, &segs, egui::TextStyle::Body.resolve(&ctx.global_style()))
}

/// Property-diagram state mapping: array bases holding T, P, h, s, v.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct StateMap {
    pub t: String,
    pub p: String,
    pub h: String,
    pub s: String,
    pub v: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PlotDef {
    pub name: String,
    pub kind: PlotKind,
    pub source: Source,
    /// Parametric table read when `source` is Parametric (index).
    #[serde(default)]
    pub table: usize,
    pub x: String,
    pub series: Vec<Series>,
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    /// Label of the secondary y axis (empty: automatic).
    #[serde(default)]
    pub y2_label: String,
    pub legend: bool,
    pub grid: bool,
    pub log_x: bool,
    pub log_y: bool,
    // property diagram
    pub fluid: String,
    pub diagram: Diagram,
    pub map: StateMap,
    /// State order, e.g. `1,2,3,4,1; 5,6` (empty: ascending, closed).
    pub order: String,
    pub isobars: bool,
    /// Pressure labels on the isobars (absent in files before 1.6: on).
    #[serde(default = "crate::app::yes")]
    pub isobar_labels: bool,
    /// State numbers.
    pub labels: bool,
    /// Labels of the computed processes (`1-2 compression, eta_s = 0.85`);
    /// before 1.6 they followed `labels`.
    #[serde(default = "crate::app::yes")]
    pub process_labels: bool,
    /// Join consecutive states by the physical process (heat transfer,
    /// compression, expansion, throttling) instead of straight lines.
    #[serde(default)]
    pub processes: bool,
    // 3D
    pub y3: String,
    pub z3: String,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Property diagrams: the Widom (pseudo-critical) line, where c_p peaks
    /// along each supercritical isobar (absent before 1.8).
    #[serde(default)]
    pub widom: bool,
    /// Property diagrams: the supercritical region shaded.
    #[serde(default)]
    pub supercritical: bool,
    /// Options of the other chart types (absent before 1.8).
    #[serde(default)]
    pub ch: crate::charts::ChartOpts,
    /// Legend dragged on screen: its top-left corner as fractions of the
    /// axes frame (x from the left, y from the top); `None`: the style's
    /// place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_at: Option<[f64; 2]>,
    /// Labels dragged on screen, by key: the centre of the label in axis
    /// units. Others are placed automatically.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub text_at: std::collections::BTreeMap<String, [f64; 2]>,
    /// What can no longer be changed on the plot (the Lock menu).
    #[serde(default, skip_serializing_if = "PlotLock::is_open")]
    pub lock: PlotLock,
    /// The plot's own style, set in its export window (size, fonts, label
    /// sizes...); `None`: the shared style of View > Plot style (absent
    /// in older files).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<PlotStyle>,
}

/// Locks of a plot, set in the Lock menu by its Export and Copy buttons:
/// what they lock can no longer be changed by hand, while exporting and
/// copying stay available.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlotLock {
    /// Dragging the legend and the labels (and resetting them).
    pub labels: bool,
    /// Moving the view: dragging and scrolling (turning a 3D plot).
    pub pan: bool,
    /// Zooming: Ctrl + scroll or pinch, box zoom, dragging an axis (a 3D
    /// plot's scroll).
    pub zoom: bool,
    /// The plot's data and settings: its side panel, the plot options of the
    /// export window, series hidden from the legend, the series' look taken
    /// from a style preset, deleting the plot.
    pub data: bool,
}

impl PlotLock {
    pub const ALL: PlotLock = PlotLock { labels: true, pan: true, zoom: true, data: true };
    /// Nothing locked.
    pub fn is_open(&self) -> bool {
        *self == PlotLock::default()
    }
    pub fn is_all(&self) -> bool {
        *self == PlotLock::ALL
    }
    /// The plot's view with panning and zooming switched off as locked
    /// (double-click resets the view only while either is free).
    pub(crate) fn view<'a>(&self, mut p: Plot<'a>) -> Plot<'a> {
        if self.pan {
            p = p.allow_drag(false).allow_scroll(false);
        }
        if self.zoom {
            p = p.allow_zoom(false).allow_boxed_zoom(false).allow_axis_zoom_drag(false);
        }
        if self.pan && self.zoom {
            p = p.allow_double_click_reset(false);
        }
        p
    }
    /// The Lock menu: lock everything or each part.
    pub(crate) fn menu(&mut self, ui: &mut egui::Ui) {
        let (icon, text) = if self.is_all() {
            ("lock", "Locked")
        } else if self.is_open() {
            ("unlock", "Lock")
        } else {
            ("lock", "Partly locked")
        };
        let button = egui::Button::image_and_text(crate::icons::image(ui, icon, 14.0), text);
        let cfg = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        egui::containers::menu::MenuButton::from_button(button)
            .config(cfg)
            .ui(ui, |ui| {
                ui.set_min_width(230.0);
                let mut all = self.is_all();
                if ui.checkbox(&mut all, RichText::new("Lock all").strong()).on_hover_text("Nothing can be changed on this plot; it can still be exported and copied").changed() {
                    *self = if all { PlotLock::ALL } else { PlotLock::default() };
                }
                ui.separator();
                ui.checkbox(&mut self.labels, "Labels and legend").on_hover_text("They can no longer be dragged or reset");
                ui.checkbox(&mut self.pan, "Pan").on_hover_text("Dragging and scrolling no longer move the view (or turn a 3D plot)");
                ui.checkbox(&mut self.zoom, "Zoom").on_hover_text("Ctrl + scroll, pinch, box zoom and dragging an axis no longer zoom; with pan also locked, double-click no longer resets the view");
                ui.checkbox(&mut self.data, "Data and settings")
                    .on_hover_text("The plot's side panel, its options in the export window and hiding series from the legend are locked, a style preset keeps its series' look, and it cannot be deleted");
            })
            .0
            .on_hover_text("Lock the plot so that it is not changed by mistake; exporting and copying stay available");
    }
}

impl PlotDef {
    pub(crate) fn new(name: String, kind: PlotKind) -> Self {
        PlotDef {
            name,
            kind,
            source: Source::Parametric,
            table: 0,
            x: String::new(),
            series: Vec::new(),
            title: String::new(),
            x_label: String::new(),
            y_label: String::new(),
            y2_label: String::new(),
            legend: true,
            grid: true,
            log_x: false,
            log_y: false,
            fluid: String::new(),
            diagram: Diagram::Ts,
            map: StateMap::default(),
            order: String::new(),
            isobars: true,
            isobar_labels: true,
            labels: true,
            process_labels: true,
            processes: false,
            y3: String::new(),
            z3: String::new(),
            yaw: 0.6,
            pitch: 0.45,
            zoom: 1.0,
            widom: false,
            supercritical: false,
            ch: Default::default(),
            legend_at: None,
            text_at: Default::default(),
            lock: PlotLock::default(),
            style: None,
        }
    }
    /// The style the plot is drawn and exported in: its own, else `shared`.
    pub fn style_or<'a>(&'a self, shared: &'a PlotStyle) -> &'a PlotStyle {
        self.style.as_ref().unwrap_or(shared)
    }
    /// Give every series the look of its place in `st`'s cycles.
    pub fn restyle_all(&mut self, st: &PlotStyle) {
        for (k, s) in self.series.iter_mut().enumerate() {
            s.restyle(k, st);
        }
    }
    /// Whether a label was moved by hand.
    pub fn labels_moved(&self) -> bool {
        !self.text_at.is_empty() || !self.ch.composite.chain_at.is_empty()
    }
    /// Put every label back in its automatic place (the legend goes back
    /// to its place when one is chosen in the style).
    pub fn reset_labels(&mut self) {
        self.text_at.clear();
        self.ch.composite.chain_at.clear();
    }
    /// A label or the legend dragged on screen to `at` (see
    /// [`crate::chartview::take_moved`]).
    pub fn apply_move(&mut self, inp: &PlotInputs, key: &str, at: [f64; 2]) {
        if key == crate::chartview::LEGEND_KEY {
            self.legend_at = Some(at);
        } else if self.kind == PlotKind::Composite && crate::pinch::is_chain_key(key) {
            crate::pinch::move_name(self, inp, key, at);
        } else {
            self.text_at.insert(key.to_string(), at);
        }
    }
}

/// The legend and the labels moved by hand, on a chart's description:
/// every text can be dragged (key `t<index>` unless the chart gave one).
pub(crate) fn apply_moved(spec: &mut PlotSpec, def: &PlotDef) {
    spec.legend_at = def.legend_at;
    for i in 0..spec.texts.len() {
        let key = match spec.movable.iter().find(|m| m.0 == i) {
            Some(m) => m.1.clone(),
            None => {
                let k = format!("t{i}");
                spec.movable.push((i, k.clone()));
                k
            }
        };
        if let Some(at) = def.text_at.get(&key).filter(|a| a.iter().all(|v| v.is_finite())) {
            let t = &mut spec.texts[i];
            t.at = *at;
            t.pin = Some(crate::figplot::Pin { align: crate::figure::HAlign::Center, v: 0 });
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PlotsState {
    pub plots: Vec<PlotDef>,
    pub sel: usize,
    /// How the plots look and are exported (absent before 1.6).
    #[serde(default)]
    pub style: PlotStyle,
}

impl PlotsState {
    /// Apply a style to every plot: each series takes the look of its
    /// place in the style's cycles (and, with `grid`, plots its grid).
    /// Apply one changed aspect of the style to every series.
    pub fn apply_part(&mut self, part: StylePart) {
        let st = self.style.clone();
        // a plot with its own style keeps it
        for p in self.plots.iter_mut().filter(|p| p.style.is_none()) {
            if part == StylePart::LegendPlace {
                if !p.lock.labels {
                    p.legend_at = None;
                }
                continue;
            }
            if p.lock.data {
                continue;
            }
            for (k, s) in p.series.iter_mut().enumerate() {
                s.restyle_part(k, &st, part);
            }
        }
    }

    pub fn apply_style(&mut self, st: PlotStyle, grid: bool) {
        for p in self.plots.iter_mut().filter(|p| !p.lock.data && p.style.is_none()) {
            p.restyle_all(&st);
            if grid {
                p.grid = st.grid;
            }
        }
        self.style = st;
    }
}

// ------------------------------------------------------------------ data

/// A named column of values (display units).
#[derive(Clone)]
pub struct Column {
    pub name: String,
    pub unit: String,
    pub values: Vec<f64>,
}

impl Column {
    fn header(&self) -> String {
        if self.unit.is_empty() || self.unit == "-" {
            self.name.clone()
        } else {
            format!("{} [{}]", self.name, self.unit)
        }
    }
}

/// Everything a plot may read.
pub struct PlotInputs<'a> {
    pub analysis: &'a Analysis,
    /// Parametric tables of the project.
    pub tables: &'a [ParamTable],
    pub studies: &'a StudiesUi,
    pub display_units: &'a HashMap<String, String>,
    /// Units of the quantities that are no variable (property-plot axes);
    /// `None`: the model units.
    pub unit_prefs: Option<&'a crate::units_ui::UnitPrefs>,
    pub script: &'a str,
    /// Cycle diagram of the project (the heat exchangers of the T-Q chain).
    pub cycle: Option<&'a crate::cycle::CycleDiagram>,
}

pub(crate) fn columns(src: Source, table: usize, inp: &PlotInputs) -> Vec<Column> {
    let m = &inp.analysis.model;
    let du = inp.display_units;
    let unit_of = |name: &str| m.var(name).map(|v| conv(m, du, v).1.symbol).unwrap_or_default();
    match src {
        Source::Parametric => {
            let Some(t) = inp.tables.get(table).or(inp.tables.first()) else {
                return Vec::new();
            };
            let mut cols = Vec::new();
            for (k, n) in t.inputs.iter().enumerate() {
                let values = t.cells.iter().map(|r| r.get(k).and_then(|c| c.trim().parse::<f64>().ok()).unwrap_or(f64::NAN)).collect();
                cols.push(Column { name: n.clone(), unit: unit_of(n), values });
            }
            for (j, n) in t.outputs.iter().enumerate() {
                let values = (0..t.rows()).map(|r| t.results.get(r).and_then(|x| x.as_ref()).and_then(|x| x.get(j).copied()).unwrap_or(f64::NAN)).collect();
                cols.push(Column { name: n.clone(), unit: unit_of(n), values });
            }
            cols
        }
        Source::Arrays => {
            let Some(sol) = &inp.analysis.solution else {
                return Vec::new();
            };
            let mut idx: Vec<i64> = m.vars.iter().filter(|v| v.index.len() == 1).map(|v| v.index[0]).collect();
            idx.sort_unstable();
            idx.dedup();
            let mut bases: Vec<(String, String)> = Vec::new();
            for v in &m.vars {
                if v.index.len() == 1 && !bases.iter().any(|b| b.0 == v.base) {
                    bases.push((v.base.clone(), v.display.split('[').next().unwrap_or("").to_string()));
                }
            }
            let mut cols = vec![Column { name: "i".into(), unit: String::new(), values: idx.iter().map(|&k| k as f64).collect() }];
            for (b, disp) in bases {
                let mut unit = String::new();
                let values = idx
                    .iter()
                    .map(|k| {
                        let Some(v) = m.var(&format!("{b}[{k}]")) else {
                            return f64::NAN;
                        };
                        if !sol.known[v as usize] {
                            return f64::NAN;
                        }
                        // every element in the unit of the first
                        let (mu, d) = conv(m, du, v);
                        if unit.is_empty() {
                            unit = d.symbol.clone();
                        }
                        to_shared(m, mu.convert(sol.x[v as usize], &d), &d.symbol, &unit)
                    })
                    .collect();
                cols.push(Column { name: disp, unit, values });
            }
            cols
        }
        Source::OptHistory => {
            let Some(r) = &inp.studies.opt_result else {
                return Vec::new();
            };
            vec![
                Column { name: "evaluation".into(), unit: String::new(), values: (1..=r.history.len()).map(|k| k as f64).collect() },
                Column { name: "best objective".into(), unit: String::new(), values: r.history.clone() },
            ]
        }
    }
}

fn find<'a>(cols: &'a [Column], name: &str) -> Option<&'a Column> {
    cols.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

/// The script in point form with its comments blanked: what a search for
/// calls reads, so that a commented-out line does not count.
pub(crate) fn code_of(script: &str) -> String {
    use dfcore::locale::{detect, to_us, Separators};
    let mut s = if detect(script) == Separators::Comma { to_us(script) } else { script.to_string() };
    let spans: Vec<_> = dfcore::lexer::lex(&s).comments.iter().map(|c| (c.span.start, c.span.end)).collect();
    for (a, b) in spans {
        if s.is_char_boundary(a) && s.is_char_boundary(b) && a < b {
            s.replace_range(a..b, &" ".repeat(b - a));
        }
    }
    s
}

/// First fluid named in a property call of the script, e.g. `h(Water, ...)`.
pub fn detect_fluid(script: &str) -> Option<String> {
    let script = &code_of(script);
    // ASCII only: the positions found are used in `script`
    let low = script.to_ascii_lowercase();
    let mut best: Option<(usize, String)> = None;
    for (f, _) in PROPERTY_FUNCTIONS {
        let pat = format!("{f}(");
        let mut from = 0;
        while let Some(p) = low[from..].find(&pat) {
            let at = from + p;
            from = at + pat.len();
            // whole-word match only
            if at > 0 && (low.as_bytes()[at - 1].is_ascii_alphanumeric() || low.as_bytes()[at - 1] == b'_') {
                continue;
            }
            let arg = script[from..].split([',', ')']).next().unwrap_or("").trim().trim_matches(['\'', '"', '$']).to_string();
            if !arg.is_empty() && !arg.contains('=') && best.as_ref().is_none_or(|b| at < b.0) {
                best = Some((at, arg));
            }
            break;
        }
    }
    best.map(|b| b.1)
}

// ------------------------------------------------------------------ property diagrams

/// Curves of a property diagram, in display units (not log-transformed).
#[derive(Default)]
pub struct PropData {
    x_unit: String,
    y_unit: String,
    liquid: Vec<[f64; 2]>,
    vapor: Vec<[f64; 2]>,
    critical: Option<[f64; 2]>,
    isobars: Vec<(String, Vec<[f64; 2]>)>,
    paths: Vec<Vec<[f64; 2]>>,
    /// With computed processes: a label at the middle of each segment.
    process_labels: Vec<([f64; 2], String)>,
    states: Vec<(i64, [f64; 2])>,
    /// The Widom line (c_p maximum along supercritical isobars).
    widom: Vec<[f64; 2]>,
    /// Outline of the supercritical region (T > T_c and P > P_c).
    supercritical: Vec<[f64; 2]>,
    warnings: Vec<String>,
}

/// Fill of the supercritical region and colour of the Widom line.
const SUPERCRIT: [u8; 3] = [235, 150, 60];
const WIDOM: [u8; 3] = [190, 60, 50];

fn pick5(st: &[f64; 5], key: Key) -> f64 {
    match key {
        Key::T => st[0],
        Key::P => st[1],
        Key::H => st[2],
        Key::S => st[3],
        _ => st[4],
    }
}

/// Temperature of the c_p maximum on the isobar `p` (SI), searched between
/// T_c and `t_hi`: a grid search refined by golden sections.
fn cp_peak(fluid: &str, p: f64, tc: f64, t_hi: f64) -> Option<f64> {
    let cp = |t: f64| backend::state_point(fluid, [Key::P, Key::T], [p, t], &[Key::Cp]).ok().map(|r| r[0]).filter(|c| c.is_finite());
    let n = 120;
    let (mut best, mut bt) = (f64::MIN, f64::NAN);
    let dt = (t_hi - tc) / n as f64;
    for i in 0..=n {
        let t = tc + 1e-3 + i as f64 * dt;
        if let Some(c) = cp(t) {
            if c > best {
                best = c;
                bt = t;
            }
        }
    }
    if !bt.is_finite() || bt >= t_hi - dt {
        // the maximum lies at the end of the range: no peak in it
        return None;
    }
    let (mut a, mut b) = ((bt - dt).max(tc + 1e-3), bt + dt);
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..40 {
        let (c, d) = (b - g * (b - a), a + g * (b - a));
        if cp(c).unwrap_or(f64::MIN) > cp(d).unwrap_or(f64::MIN) {
            b = d;
        } else {
            a = c;
        }
    }
    Some(0.5 * (a + b))
}

/// The Widom line and the supercritical region of a pure fluid, in the SI
/// (T, P) of their points, up to `t_hi` and `p_hi`.
fn supercritical_curves(def: &PlotDef, fluid: &str, xk: Key, yk: Key, t_hi: f64, p_hi: f64, out: &mut PropData, to_disp: &dyn Fn(&[f64; 2]) -> [f64; 2]) {
    if !def.widom && !def.supercritical {
        return;
    }
    let Ok((_, tc, pc, tmax, pmax)) = backend::limits(fluid) else {
        return;
    };
    if !(tc.is_finite() && pc.is_finite() && tc > 0.0 && pc > 0.0) {
        out.warnings.push("Supercritical region: the fluid has no critical point.".into());
        return;
    }
    let t_hi = t_hi.min(tmax).max(tc * 1.05);
    let p_hi = p_hi.min(pmax).max(pc * 1.2);
    let at = |t: f64, p: f64| -> Option<[f64; 2]> {
        if xk == Key::T && yk == Key::P {
            return Some([t, p]);
        }
        let r = backend::state_point(fluid, [Key::P, Key::T], [p, t], &[Key::T, Key::P, Key::H, Key::S, Key::V]).ok()?;
        let st = [r[0], r[1], r[2], r[3], r[4]];
        st.iter().all(|v| v.is_finite()).then(|| [pick5(&st, xk), pick5(&st, yk)])
    };
    let n = 60;
    let lin = |a: f64, b: f64, i: usize| a + (b - a) * i as f64 / n as f64;
    let geo = |a: f64, b: f64, i: usize| a * (b / a).powf(i as f64 / n as f64);
    if def.supercritical {
        // T_c up to p_hi, p_hi across to t_hi, t_hi down to P_c, P_c back to T_c
        let (t0, p0) = (tc * (1.0 + 1e-5), pc * (1.0 + 1e-5));
        let poly = curves::region("supercritical", fluid, xk, yk, [t_hi, p_hi], || {
            let mut edge: Vec<[f64; 2]> = Vec::new();
            edge.extend((0..=n).map(|i| [t0, geo(p0, p_hi, i)]));
            edge.extend((1..=n).map(|i| [lin(t0, t_hi, i), p_hi]));
            edge.extend((1..=n).map(|i| [t_hi, geo(p_hi, p0, i)]));
            edge.extend((1..n).map(|i| [lin(t_hi, t0, i), p0]));
            curves::par_map(&edge, |e| at(e[0], e[1])).into_iter().flatten().collect()
        });
        out.supercritical = poly.iter().map(to_disp).collect();
    }
    if def.widom {
        // the c_p maximum fades out a few times P_c above the critical point
        let p_top = p_hi.min(3.0 * pc);
        let t_top = (2.0 * tc).min(tmax);
        let line = curves::region("widom", fluid, xk, yk, [t_top, p_top], || {
            let ps: Vec<f64> = (0..=n).map(|i| geo(pc * 1.002, p_top, i)).collect();
            curves::par_map(&ps, |&p| cp_peak(fluid, p, tc, t_top).and_then(|t| at(t, p))).into_iter().flatten().collect()
        });
        out.widom = line.iter().map(to_disp).collect();
        if out.widom.len() < 2 {
            out.warnings.push("Widom line: no c_p maximum found above the critical pressure.".into());
            out.widom.clear();
        }
    }
}

/// SI state of one array index: (T, P, h, s, v).
fn state_si(fluid: &str, known: &[(Key, f64)]) -> Option<[f64; 5]> {
    let get = |k: Key| known.iter().find(|(kk, _)| *kk == k).map(|x| x.1);
    let pairs = [(Key::P, Key::H), (Key::P, Key::S), (Key::T, Key::S), (Key::H, Key::S), (Key::P, Key::V), (Key::T, Key::V), (Key::P, Key::T)];
    for (a, b) in pairs {
        let (Some(va), Some(vb)) = (get(a), get(b)) else {
            continue;
        };
        // CoolProp takes density, not specific volume, as an input
        let (ka, va) = if a == Key::V { (Key::D, 1.0 / va) } else { (a, va) };
        let (kb, vb) = if b == Key::V { (Key::D, 1.0 / vb) } else { (b, vb) };
        if let Ok(r) = backend::state_point(fluid, [ka, kb], [va, vb], &[Key::T, Key::P, Key::H, Key::S, Key::V]) {
            if r.iter().all(|x| x.is_finite()) {
                return Some([r[0], r[1], r[2], r[3], r[4]]);
            }
        }
    }
    None
}

pub(crate) fn parse_order(order: &str, available: &[i64]) -> Vec<Vec<i64>> {
    let chains: Vec<Vec<i64>> =
        order.split([';', '\n']).map(|c| c.split([',', '-', ' ', '>']).filter_map(|t| t.trim().parse::<i64>().ok()).collect::<Vec<_>>()).filter(|c| c.len() >= 2).collect();
    if !chains.is_empty() {
        return chains;
    }
    let mut c = available.to_vec();
    if c.len() >= 3 {
        c.push(c[0]);
    }
    if c.len() >= 2 {
        vec![c]
    } else {
        vec![]
    }
}

fn compute_property(def: &PlotDef, inp: &PlotInputs) -> PropData {
    let m = &inp.analysis.model;
    let mut out = PropData::default();
    let fluid = coolprop_fluid(&def.fluid);
    let (xk, yk) = def.diagram.axes();
    // axes in the display units of the quantities (model units with no preferences)
    let shown = |d| crate::units_ui::dim_unit(inp.unit_prefs, d, crate::units_ui::Kind::Plain, &m.unit_system);
    let xu = shown(xk.dim());
    let yu = shown(yk.dim());
    out.x_unit = xu.symbol.clone();
    out.y_unit = yu.symbol.clone();
    let to_disp = |c: &[f64; 2]| [xu.from_si(c[0]), yu.from_si(c[1])];

    if let Err(e) = backend::check_fluid(&fluid) {
        out.warnings.push(format!("Fluid '{}': {e}", def.fluid));
        return out;
    }
    match curves::dome(&fluid, xk, yk, 90) {
        Ok(d) => {
            out.liquid = d.liquid.iter().map(to_disp).collect();
            out.vapor = d.vapor.iter().map(to_disp).collect();
            out.critical = d.critical.as_ref().map(to_disp);
        }
        Err(e) => out.warnings.push(format!("Saturation dome: {e}")),
    }

    // states from arrays (model units -> SI)
    let crit = backend::limits(&fluid).map(|l| (l.1, l.2)).unwrap_or((f64::NAN, f64::NAN));
    let Some(sol) = &inp.analysis.solution else {
        out.warnings.push("No solution: solve the model to overlay states.".into());
        supercritical_curves(def, &fluid, xk, yk, crit.0 * 1.5, crit.1 * 3.0, &mut out, &to_disp);
        return out;
    };
    let mut idx: Vec<i64> = m.vars.iter().filter(|v| v.index.len() == 1).map(|v| v.index[0]).collect();
    idx.sort_unstable();
    idx.dedup();
    let mapped = [(Key::T, &def.map.t), (Key::P, &def.map.p), (Key::H, &def.map.h), (Key::S, &def.map.s), (Key::V, &def.map.v)];
    let mut states: HashMap<i64, [f64; 5]> = HashMap::new();
    let mut avail = Vec::new();
    let mut mappable: Vec<(i64, Vec<(Key, f64)>)> = Vec::new();
    for &k in &idx {
        let mut known = Vec::new();
        for (key, base) in mapped {
            if base.is_empty() {
                continue;
            }
            if let Some(v) = m.var(&format!("{base}[{k}]")) {
                if sol.known[v as usize] {
                    known.push((key, m.unit_system.unit_for(key.dim()).to_si(sol.x[v as usize])));
                }
            }
        }
        if known.len() < 2 {
            continue;
        }
        mappable.push((k, known));
    }
    let evaluated = curves::par_map(&mappable, |(_, known)| state_si(&fluid, known));
    for ((k, _), st) in mappable.into_iter().zip(evaluated) {
        match st {
            Some(st) => {
                states.insert(k, st);
                avail.push(k);
            }
            None => out.warnings.push(format!("State {k}: could not evaluate from the mapped arrays.")),
        }
    }
    let pick = |st: &[f64; 5], key: Key| match key {
        Key::T => st[0],
        Key::P => st[1],
        Key::H => st[2],
        Key::S => st[3],
        _ => st[4],
    };
    let xy = |st: &[f64; 5]| [pick(st, xk), pick(st, yk)];
    out.states = avail.iter().map(|k| (*k, to_disp(&xy(&states[k])))).collect();

    // isobars through the distinct state pressures
    if def.isobars && !states.is_empty() {
        let (tmin, _, _, tmax, _) = backend::limits(&fluid).unwrap_or((250.0, 0.0, 0.0, 1000.0, 0.0));
        let thi = states.values().map(|s| s[0]).fold(f64::MIN, f64::max);
        let t1 = (thi * 1.12).min(tmax);
        let mut ps: Vec<f64> = states.values().map(|s| s[1]).collect();
        ps.sort_by(|a, b| a.total_cmp(b));
        let mut distinct: Vec<f64> = Vec::new();
        for p in ps {
            if distinct.last().is_none_or(|q| (p - q).abs() > 0.01 * p.abs().max(q.abs())) {
                distinct.push(p);
            }
        }
        let pu = shown(Key::P.dim());
        distinct.truncate(12);
        let lines = curves::par_map(&distinct, |p| curves::isobar(&fluid, *p, xk, yk, tmin + 0.01, t1, 90));
        for (p, c) in distinct.into_iter().zip(lines) {
            out.isobars.push((format!("{} {}", crate::charts::auto_num(pu.from_si(p)), pu.symbol), c.iter().map(to_disp).collect()));
        }
    }

    // supercritical region and Widom line, to just past the cycle's states
    let t_top = states.values().map(|s| s[0]).fold(crit.0 * 1.5, f64::max) * 1.12;
    let p_top = states.values().map(|s| s[1]).fold(crit.1 * 1.5, f64::max) * 1.3;
    supercritical_curves(def, &fluid, xk, yk, t_top, p_top, &mut out, &to_disp);

    // process paths: isobaric when the pressures agree within 0.5 %, else straight
    let chains = parse_order(&def.order, &avail);
    // the physical processes between consecutive states (components.rs)
    let steps: Vec<(i64, i64)> = if def.processes { chains.iter().flat_map(|c| c.windows(2).map(|w| (w[0], w[1]))).collect() } else { Vec::new() };
    let mut processes = curves::par_map(&steps, |&(i, j)| {
        let st = |k: i64| {
            let x = states.get(&k)?;
            Some(crate::components::St { k, fluid: Some(fluid.clone()), m: f64::NAN, t: x[0], p: x[1], h: x[2], s: x[3], h_off: 0.0 })
        };
        Some(curves::process(&st(i)?, &st(j)?, xk, yk, 60))
    })
    .into_iter();
    for chain in chains {
        let mut path: Vec<[f64; 2]> = Vec::new();
        for w in chain.windows(2) {
            let process = processes.next().flatten();
            let (Some(a), Some(b)) = (states.get(&w[0]), states.get(&w[1])) else {
                out.warnings.push(format!("Path {}→{}: state not available.", w[0], w[1]));
                continue;
            };
            if let Some((kind, c)) = process {
                let straight = [xy(a), xy(b)];
                let c: &[[f64; 2]] = if c.len() < 2 {
                    out.warnings.push(format!("Process {}→{}: could not be computed; drawn as a straight line.", w[0], w[1]));
                    &straight
                } else {
                    &c
                };
                let mid = to_disp(&c[c.len() / 2]);
                out.process_labels.push((mid, format!("{}-{} {}", w[0], w[1], kind.label(b[2] - a[2]))));
                path.extend(c.iter().map(to_disp));
                continue;
            }
            let seg: Vec<[f64; 2]> = if (a[1] - b[1]).abs() <= 0.005 * a[1].abs().max(b[1].abs()) {
                let c = curves::isobaric_path(&fluid, 0.5 * (a[1] + b[1]), a[3], b[3], xk, yk, 50);
                if c.len() < 2 {
                    vec![xy(a), xy(b)]
                } else {
                    c.to_vec()
                }
            } else {
                vec![xy(a), xy(b)]
            };
            path.extend(seg.iter().map(to_disp));
        }
        if path.len() >= 2 {
            out.paths.push(path);
        }
    }
    out
}

fn auto_map(inp: &PlotInputs) -> StateMap {
    let m = &inp.analysis.model;
    let bases: Vec<&str> = m.vars.iter().filter(|v| v.index.len() == 1).map(|v| v.base.as_str()).collect();
    let pick = |cands: &[&str]| cands.iter().find(|c| bases.contains(c)).map(|s| s.to_string()).unwrap_or_default();
    StateMap { t: pick(&["t", "temp"]), p: pick(&["p", "pres"]), h: pick(&["h", "enth"]), s: pick(&["s", "entr"]), v: pick(&["v", "vol"]) }
}

// ------------------------------------------------------------------ UI

#[derive(Default)]
pub struct PlotsUi {
    cache: HashMap<String, Arc<PropData>>,
    message: String,
    /// Visible region of each plot (by name) at the last frame, in data
    /// units: (x0, x1, y0, y1) and the secondary axis' range.
    views: HashMap<String, ([f64; 4], Option<[f64; 2]>)>,
    /// Export or copy asked for by the buttons above the plot.
    pub request: Option<crate::export_ui::Request>,
    /// Charts built from their definition and inputs, by plot name.
    charts: HashMap<String, (String, Arc<PlotSpec>)>,
    /// The same before the hand-moved legend and labels are applied.
    chart_base: HashMap<String, (String, Arc<PlotSpec>)>,
}

fn c32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn tx(v: f64, log: bool) -> f64 {
    if log {
        if v > 0.0 {
            v.log10()
        } else {
            f64::NAN
        }
    } else {
        v
    }
}

fn pts(c: &[[f64; 2]], lx: bool, ly: bool) -> Vec<[f64; 2]> {
    c.iter().map(|p| [tx(p[0], lx), tx(p[1], ly)]).filter(|p| p[0].is_finite() && p[1].is_finite()).collect()
}

/// Why a plot of a parametric table has nothing to draw: no table, an
/// empty table, or a table not run since it was created or changed (a
/// `.df` project keeps the results of the last run; a `.dfs` script does
/// not).
fn parametric_hint(def: &PlotDef, inp: &PlotInputs) -> Option<&'static str> {
    if !uses_parametric(def) {
        return None;
    }
    let Some(t) = inp.tables.get(def.table).or(inp.tables.first()) else {
        return Some("No parametric table yet. Add one in Analysis > Parametric table, then press Run table to compute it.");
    };
    if t.rows() == 0 {
        return Some("The parametric table has no rows. Fill it in Analysis > Parametric table, then press Run table.");
    }
    if t.results.is_empty() {
        return Some("The parametric table has no results yet: it has not been run since it was created or changed. Press Run table in Analysis > Parametric table: the plot and its results appear here once it is computed.");
    }
    if t.results.iter().all(|r| r.is_none()) {
        return Some("No row of the parametric table converged. Check the inputs in Analysis > Parametric table and run it again.");
    }
    None
}

/// The plot draws columns of a parametric table.
pub fn uses_parametric(def: &PlotDef) -> bool {
    def.source == Source::Parametric && reads_columns(def)
}

/// The plot reads table columns (else typed values or the solution).
fn reads_columns(def: &PlotDef) -> bool {
    use crate::charts::DataMode;
    match def.kind {
        PlotKind::XY | PlotKind::Surface | PlotKind::Scatter | PlotKind::Histogram | PlotKind::BoxPlot | PlotKind::Violin | PlotKind::Contour => true,
        PlotKind::Bar | PlotKind::Pie => def.ch.data == DataMode::Columns,
        _ => false,
    }
}

/// Fingerprint of everything a chart may read besides its definition and
/// the solution: the tables' results, the optimisation history and units.
fn inputs_sig(inp: &PlotInputs) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for t in inp.tables {
        t.inputs.hash(&mut h);
        t.outputs.hash(&mut h);
        t.cells.hash(&mut h);
        for r in &t.results {
            match r {
                Some(v) => v.iter().for_each(|x| x.to_bits().hash(&mut h)),
                None => 0u8.hash(&mut h),
            }
        }
    }
    if let Some(r) = &inp.studies.opt_result {
        r.history.iter().for_each(|x| x.to_bits().hash(&mut h));
    }
    let mut du: Vec<(&String, &String)> = inp.display_units.iter().collect();
    du.sort();
    du.hash(&mut h);
    serde_json::to_string(&inp.unit_prefs).unwrap_or_default().hash(&mut h);
    if let Some(d) = inp.cycle {
        // the components and streams, not the view (pan, zoom)
        serde_json::to_string(&(&d.comps, &d.links)).unwrap_or_default().hash(&mut h);
    }
    h.finish()
}

/// Which parametric table a plot reads, when there are several.
pub(crate) fn table_combo(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
    if def.source != Source::Parametric || inp.tables.len() < 2 {
        return;
    }
    let name = |k: usize| inp.tables.get(k).map(|t| t.title(k)).unwrap_or_default();
    egui::ComboBox::from_label("Table").selected_text(name(def.table)).show_ui(ui, |ui| {
        for k in 0..inp.tables.len() {
            ui.selectable_value(&mut def.table, k, name(k));
        }
    });
}

/// Hover position, prefixed with the item name when near a data point.
fn hover(h: &HoverPosition) -> (String, PlotPoint) {
    match h {
        HoverPosition::NearDataPoint { plot_name, position, .. } => (if plot_name.is_empty() { String::new() } else { format!("{plot_name}\n") }, *position),
        HoverPosition::Elsewhere { position } => (String::new(), *position),
    }
}

fn axis_fmt(log: bool) -> impl Fn(GridMark, &RangeInclusive<f64>) -> String {
    move |g: GridMark, r: &RangeInclusive<f64>| {
        if log {
            // decades always; 2 and 5 within a few decades; every mark when
            // less than about a decade is visible
            let span = r.end() - r.start();
            let v = 10f64.powf(g.value);
            let mant = v / 10f64.powf(g.value.floor());
            let near = |k: f64| (mant - k).abs() < 1e-6 * k;
            let show = g.step_size >= 1.0 || span < 1.2 || (span < 3.5 && (near(2.0) || near(5.0)));
            if show {
                fmt_num(round_sig(v, 6))
            } else {
                String::new()
            }
        } else {
            fmt_num(g.value)
        }
    }
}

fn round_sig(v: f64, n: i32) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let p = 10f64.powi(n - 1 - v.abs().log10().floor() as i32);
    (v * p).round() / p
}

/// Grid of a logarithmic axis (coordinates are log10 of the values): lines
/// at every decade, at 2..9 times each decade, and at 1.1, 1.2, ... when
/// less than a decade is visible, so the lines crowd towards the next decade
/// as on log paper. The step size tells egui_plot how strong each line is.
fn log_grid(input: egui_plot::GridInput) -> Vec<GridMark> {
    let (lo, hi) = input.bounds;
    if !(lo.is_finite() && hi.is_finite()) || hi <= lo {
        return Vec::new();
    }
    let span = hi - lo;
    let d0 = lo.floor() as i64;
    let d1 = hi.ceil() as i64;
    // very wide ranges: decades only, every n-th
    let every = ((span / 40.0).ceil() as i64).max(1);
    let mut out = Vec::new();
    for d in d0..=d1 {
        if d % every == 0 {
            out.push(GridMark { value: d as f64, step_size: every as f64 });
        }
        if span > 12.0 {
            continue;
        }
        for k in 2..=9 {
            let v = d as f64 + (k as f64).log10();
            if v >= lo && v <= hi {
                out.push(GridMark { value: v, step_size: 0.1 });
            }
        }
        if span < 1.2 {
            for k in 11..100 {
                if k % 10 == 0 {
                    continue;
                }
                let v = d as f64 + (k as f64 / 10.0).log10();
                if v >= lo && v <= hi {
                    out.push(GridMark { value: v, step_size: 0.01 });
                }
            }
        }
    }
    out
}

/// Logarithmic grid spacer on the axes that use a log scale.
fn with_log_grids(mut p: Plot<'_>, lx: bool, ly: bool) -> Plot<'_> {
    if lx {
        p = p.x_grid_spacer(log_grid);
    }
    if ly {
        p = p.y_grid_spacer(log_grid);
    }
    p
}

pub(crate) fn combo(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut String, options: &[String], allow_empty: bool) -> bool {
    let before = value.clone();
    egui::ComboBox::from_id_salt(id).width(150.0).selected_text(if value.is_empty() { "—".to_string() } else { value.clone() }).show_ui(ui, |ui| {
        if allow_empty {
            ui.selectable_value(value, String::new(), "—");
        }
        for o in options {
            ui.selectable_value(value, o.clone(), o);
        }
    });
    *value != before
}

impl PlotsUi {
    pub fn show(&mut self, ui: &mut egui::Ui, st: &mut PlotsState, inp: &PlotInputs) {
        if crate::sidebar::keys(ui).0 {
            crate::sidebar::toggle(ui, "plots_side");
        }
        crate::sidebar::panel(ui, "plots_side", crate::sidebar::Side::Left, 320.0, |ui| {
            crate::sidebar::header(ui, "plots_side", crate::sidebar::Side::Left, |ui| Self::add_buttons(ui, st, inp));
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| self.side(ui, st, inp));
        });
        let PlotsState { plots, sel, style } = st;
        let Some(def) = plots.get_mut(*sel) else {
            ui.centered_and_justified(|ui| ui.label("Add a plot with the buttons on the left."));
            return;
        };
        let own = def.style.clone();
        let style: &PlotStyle = own.as_ref().unwrap_or(style);
        // a panel of its own gives the plot a margin from the side panel's
        // divider: egui_plot draws the y-axis label a quarter of a line
        // outside the plot rectangle, onto the divider when there is none
        egui::CentralPanel::default().show(ui, |ui| {
            if def.kind != PlotKind::Property {
                if let Some(hint) = parametric_hint(def, inp) {
                    ui.centered_and_justified(|ui| ui.label(RichText::new(hint).weak()));
                    return;
                }
            }
            ui.horizontal(|ui| {
                if def.kind != PlotKind::Surface {
                    if crate::icons::button(ui, "download", "Export…").on_hover_text("Export as SVG, PDF, EMF, PNG or JPEG, with a preview of the result").clicked() {
                        self.request = Some(crate::export_ui::Request::Dialog);
                    }
                    if crate::icons::button(ui, "copy", "Copy").on_hover_text(crate::export_ui::COPY_HINT).clicked() {
                        self.request = Some(crate::export_ui::Request::Copy);
                    }
                }
                def.lock.menu(ui);
                if own.is_some() {
                    ui.label(RichText::new(format!("Style: {} (this plot's own)", style.preset.label())).weak().small())
                        .on_hover_text("Set in this plot's export window; View > Plot style changes the other plots");
                } else {
                    ui.label(RichText::new(format!("Style: {}", style.preset.label())).weak().small()).on_hover_text("View > Plot style");
                }
            });
            // the plot on the style's background, with matching text and axes
            let ink = style.ink();
            let bg = Color32::from_rgb(ink.bg[0], ink.bg[1], ink.bg[2]);
            ui.painter().rect_filled(ui.available_rect_before_wrap(), 4.0, bg);
            ui.scope(|ui| {
                let mut v = if style.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
                v.extreme_bg_color = bg;
                v.panel_fill = bg;
                v.window_fill = bg;
                ui.style_mut().visuals = v;
                // padding inside the background: egui_plot draws the axis
                // labels a little outside the plot rectangle
                egui::Frame::NONE.inner_margin(egui::Margin { left: 14, right: 14, top: 8, bottom: 10 }).show(ui, |ui| match def.kind {
                    PlotKind::XY => self.xy(ui, def, inp, style),
                    PlotKind::Property => self.property(ui, def, inp, style),
                    PlotKind::Surface => self.surface(ui, def, inp),
                    _ => self.chart(ui, def, inp, style),
                });
            });
        });
    }

    /// New-plot menu (first row of the sidebar): every plot type, by section.
    fn add_buttons(ui: &mut egui::Ui, st: &mut PlotsState, inp: &PlotInputs) {
        ui.menu_button(RichText::new("+ New plot…").strong(), |ui| {
            ui.set_min_width(280.0);
            for (k, (section, kinds)) in PlotKind::MENU.iter().enumerate() {
                if k > 0 {
                    ui.separator();
                }
                ui.label(RichText::new(*section).small().weak());
                for kind in kinds.iter() {
                    if ui.button(kind.label()).on_hover_text(kind.hint()).clicked() {
                        let d = Self::new_plot(*kind, st, inp);
                        st.plots.push(d);
                        st.sel = st.plots.len() - 1;
                        ui.close();
                    }
                }
            }
        });
    }

    /// A new plot of a kind, with defaults that fit the project.
    pub(crate) fn new_plot(kind: PlotKind, st: &PlotsState, inp: &PlotInputs) -> PlotDef {
        let n = st.plots.len() + 1;
        let name = match kind {
            PlotKind::XY => format!("Plot {n}"),
            PlotKind::Property => format!("Diagram {n}"),
            PlotKind::Surface => format!("Surface {n}"),
            k => {
                let t = k.tag().split_whitespace().next().unwrap_or("Chart").replace("VLE", "Mixture").replace("psychro", "Psychrometric");
                let mut c = t.chars();
                let t = c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default();
                format!("{t} {n}")
            }
        };
        let mut d = PlotDef::new(name, kind);
        d.grid = st.style.grid;
        let no_rows = inp.tables.iter().all(|t| t.rows() == 0);
        match kind {
            PlotKind::XY | PlotKind::Scatter | PlotKind::Histogram | PlotKind::BoxPlot | PlotKind::Violin if no_rows => d.source = Source::Arrays,
            PlotKind::Property => {
                d.fluid = detect_fluid(inp.script).unwrap_or_else(|| "Water".into());
                d.map = auto_map(inp);
            }
            PlotKind::Vle => {
                let m = &inp.analysis.model;
                let pu = crate::units_ui::dim_unit(inp.unit_prefs, dfcore::units::Dim::PRESSURE, crate::units_ui::Kind::Plain, &m.unit_system);
                d.ch.vle.at = fmt_num(pu.from_si(5.0e6));
            }
            PlotKind::Psychro => {
                d.legend = false;
                d.title = "Psychrometric chart".into();
            }
            PlotKind::Composite => {
                d.title = String::new();
            }
            _ => {}
        }
        if kind.is_chart() {
            crate::charts::init(&mut d, inp, &st.style);
        }
        d
    }

    fn side(&mut self, ui: &mut egui::Ui, st: &mut PlotsState, inp: &PlotInputs) {
        let mut remove = None;
        let mut dup = None;
        for (i, p) in st.plots.iter().enumerate() {
            ui.horizontal(|ui| {
                let kind = match p.kind {
                    PlotKind::Property => p.diagram.label(),
                    k => k.tag(),
                };
                ui.selectable_value(&mut st.sel, i, format!("{}  ({kind})", p.name));
                if ui.small_button("copy").on_hover_text("Duplicate").clicked() {
                    dup = Some(i);
                }
                if ui
                    .add_enabled(!p.lock.data, egui::Button::new("del").small())
                    .on_hover_text("Delete")
                    .on_disabled_hover_text("Locked: unlock its data and settings (Lock menu above the plot) to delete it")
                    .clicked()
                {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = dup {
            let mut d = st.plots[i].clone();
            d.name += " (copy)";
            // a copy is made to be changed
            d.lock = PlotLock::default();
            st.plots.insert(i + 1, d);
            st.sel = i + 1;
        }
        if let Some(i) = remove {
            st.plots.remove(i);
            st.sel = st.sel.min(st.plots.len().saturating_sub(1));
        }
        let Some(def) = st.plots.get_mut(st.sel) else {
            return;
        };
        let style = def.style_or(&st.style).clone();
        ui.separator();
        if def.lock.data {
            ui.label(RichText::new("Data and settings locked (Lock menu above the plot).").small().weak());
        }
        self.plot_settings(ui, def, inp, &style);
        if !self.message.is_empty() {
            ui.label(RichText::new(&self.message).weak());
        }
    }

    /// The selected plot's settings, greyed out as they are locked.
    fn plot_settings(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, style: &PlotStyle) {
        let lock = def.lock;
        ui.add_enabled_ui(!lock.data, |ui| Self::common_settings(ui, def));
        if def.kind != PlotKind::Surface {
            ui.horizontal_wrapped(|ui| {
                let hint = if lock.labels { "Labels and legend locked." } else { "Drag the legend or a label on the plot to move it." };
                ui.label(RichText::new(hint).small().weak());
                if ui
                    .add_enabled(def.labels_moved() && !lock.labels, egui::Button::new("Reset labels").small())
                    .on_hover_text("Put every label and name back in its automatic place (the legend: choose its place in the style)")
                    .clicked()
                {
                    def.reset_labels();
                }
            });
        }
        ui.separator();
        ui.add_enabled_ui(!lock.data, |ui| match def.kind {
            PlotKind::XY => self.xy_side(ui, def, inp, style),
            PlotKind::Property => self.property_side(ui, def, inp),
            PlotKind::Surface => self.surface_side(ui, def, inp),
            _ => crate::charts::side(ui, def, inp, style),
        });
    }

    /// Name, title, axis labels, grid, legend and log axes.
    fn common_settings(ui: &mut egui::Ui, def: &mut PlotDef) {
        egui::Grid::new("plot_common").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut def.name);
            ui.end_row();
            ui.label("Title");
            ui.text_edit_singleline(&mut def.title);
            ui.end_row();
            if !matches!(def.kind, PlotKind::Pie | PlotKind::Sankey) {
                ui.label("x label");
                ui.add(egui::TextEdit::singleline(&mut def.x_label).hint_text("auto"));
                ui.end_row();
                ui.label("y label");
                ui.add(egui::TextEdit::singleline(&mut def.y_label).hint_text("auto"));
                ui.end_row();
            }
            if def.kind == PlotKind::XY && def.series.iter().any(|s| s.y2) {
                ui.label("y2 label");
                ui.add(egui::TextEdit::singleline(&mut def.y2_label).hint_text("auto (right axis)"));
                ui.end_row();
            }
        });
        ui.horizontal_wrapped(|ui| match def.kind {
            PlotKind::Surface => {}
            PlotKind::Pie | PlotKind::Sankey => {
                ui.checkbox(&mut def.legend, "Legend");
            }
            PlotKind::Bar | PlotKind::Waterfall | PlotKind::BoxPlot | PlotKind::Violin | PlotKind::Contour | PlotKind::Psychro | PlotKind::Composite => {
                ui.checkbox(&mut def.grid, "Grid");
                ui.checkbox(&mut def.legend, "Legend");
            }
            _ => {
                ui.checkbox(&mut def.grid, "Grid");
                ui.checkbox(&mut def.legend, "Legend");
                ui.checkbox(&mut def.log_x, "log x");
                ui.checkbox(&mut def.log_y, "log y");
            }
        });
    }

    // ---------------------------------------------------------- XY

    fn xy_side(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, style: &PlotStyle) {
        egui::ComboBox::from_label("Data").selected_text(def.source.label()).show_ui(ui, |ui| {
            for s in Source::ALL {
                ui.selectable_value(&mut def.source, s, s.label());
            }
        });
        table_combo(ui, def, inp);
        let cols = columns(def.source, def.table, inp);
        let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
        if names.is_empty() {
            ui.label(RichText::new("No data yet: run a parametric table, solve a model with arrays, or run an optimisation.").weak());
            return;
        }
        if def.x.is_empty() || find(&cols, &def.x).is_none() {
            def.x = names[0].clone();
        }
        ui.horizontal(|ui| {
            ui.label("x");
            combo(ui, "xy_x", &mut def.x, &names, false);
        });
        ui.strong("Series");
        let mut remove = None;
        for (k, s) in def.series.iter_mut().enumerate() {
            ui.push_id(k, |ui| {
                ui.horizontal(|ui| {
                    combo(ui, "y", &mut s.y, &names, false);
                    if ui.small_button("del").clicked() {
                        remove = Some(k);
                    }
                });
                ui.horizontal(|ui| {
                    crate::colour_ui::edit_srgba(ui, &mut s.color, &mut s.alpha).on_hover_text("Line colour and opacity (also the markers')");
                    egui::ComboBox::from_id_salt("line").width(70.0).selected_text(s.line.label()).show_ui(ui, |ui| {
                        for l in LineKind::ALL {
                            ui.selectable_value(&mut s.line, l, l.label());
                        }
                    });
                    ui.add(egui::DragValue::new(&mut s.width).range(0.25..=6.0).speed(0.05).prefix("w ").suffix(" pt")).on_hover_text("Line width in points (as exported)");
                });
                ui.horizontal(|ui| {
                    let mut mc = s.marker_rgb();
                    let r = crate::colour_ui::edit_srgb(ui, &mut mc).on_hover_text(if s.marker_color.is_some() {
                        "Marker colour (right-click: same as the line)"
                    } else {
                        "Marker colour (now the line's)"
                    });
                    if r.changed() {
                        s.marker_color = Some(mc);
                    }
                    if r.secondary_clicked() {
                        s.marker_color = None;
                    }
                    egui::ComboBox::from_id_salt("marker").width(70.0).selected_text(format!("{:?}", s.marker)).show_ui(ui, |ui| {
                        for mk in Marker::ALL {
                            ui.selectable_value(&mut s.marker, mk, format!("{mk:?}"));
                        }
                    });
                    ui.add(egui::DragValue::new(&mut s.size).range(0.5..=10.0).speed(0.05).prefix("size ").suffix(" pt")).on_hover_text("Marker radius in points (as exported)");
                    ui.add(egui::TextEdit::singleline(&mut s.label).hint_text("legend").desired_width(80.0));
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut s.y2, "Right y axis").on_hover_text("Plot this series against a secondary y axis (e.g. efficiencies next to powers)");
                    egui::ComboBox::from_id_salt("dlabels")
                        .width(80.0)
                        .selected_text(s.data_labels.label())
                        .show_ui(ui, |ui| {
                            for d in DataLabels::ALL {
                                ui.selectable_value(&mut s.data_labels, d, d.label());
                            }
                        })
                        .response
                        .on_hover_text("Show the y value next to the points (placed clear of other labels, curves and the legend)");
                    if s.data_labels == DataLabels::Selected {
                        ui.add(egui::TextEdit::singleline(&mut s.label_points).hint_text("1, 3, 5-8").desired_width(70.0))
                            .on_hover_text("Point numbers (1 = first row) and ranges");
                    }
                });
                ui.add_space(4.0);
            });
        }
        if let Some(k) = remove {
            def.series.remove(k);
        }
        if ui.button("+ series").clicked() {
            let next = names.iter().find(|n| **n != def.x && !def.series.iter().any(|s| &s.y == *n)).cloned().unwrap_or_else(|| names[0].clone());
            def.series.push(Series::styled(&next, def.series.len(), style));
        }
    }

    fn xy(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, style: &PlotStyle) {
        let cols = columns(def.source, def.table, inp);
        let xc = find(&cols, &def.x);
        let (lx, ly) = (def.log_x, def.log_y);
        let x_label = if def.x_label.is_empty() { xc.map(|c| c.header()).unwrap_or_default() } else { def.x_label.clone() };
        let ctx = ui.ctx().clone();
        let x_text = axis_text(&ctx, &def.x_label, &xc.map(|c| axis_parts(&[c])).unwrap_or_default());
        let y_label = axis_text(&ctx, &def.y_label, &axis_parts(&axis_cols(def, &cols, false)));
        if !def.title.is_empty() {
            ui.vertical_centered(|ui| ui.heading(&def.title));
        }
        // secondary axis: its data are mapped linearly onto the primary
        // coordinates, y_plot = a + b*y, with a nice-number frame so that the
        // primary grid lines fall on round secondary values
        let range = |sec: bool, log: bool| -> Option<(f64, f64)> {
            let v: Vec<f64> = def
                .series
                .iter()
                .filter(|s| s.y2 == sec)
                .filter_map(|s| find(&cols, &s.y))
                .flat_map(|c| c.values.iter().map(|y| if log { y.log10() } else { *y }))
                .filter(|y| y.is_finite())
                .collect();
            if v.is_empty() {
                None
            } else {
                Some((v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max)))
            }
        };
        let (a2, b2) = match range(true, false) {
            Some(sr) => y2_map(range(false, ly), sr),
            None => (0.0, 1.0),
        };
        let has_y2 = def.series.iter().any(|s| s.y2);
        let y2_names: Vec<String> = def.series.iter().filter(|s| s.y2).filter_map(|s| find(&cols, &s.y).map(|c| series_name(s, c, true))).collect();
        let y2_label = axis_text(&ctx, &def.y2_label, &axis_parts(&axis_cols(def, &cols, true)));
        let x_name = x_label.split(" [").next().unwrap_or("x").to_string();
        // the hover read-out replaces egui_plot's coordinate label
        let mut plot = Plot::new(("xy", def.name.as_str())).x_axis_label(x_text).show_grid(def.grid).x_axis_formatter(axis_fmt(lx)).show_x(false).show_y(false);
        plot = with_log_grids(plot, lx, ly);
        if has_y2 {
            let right = move |g: GridMark, _r: &RangeInclusive<f64>| {
                let st = g.step_size / b2;
                let v = (g.value - a2) / b2;
                fmt_num(if st > 0.0 { (v / st).round() * st } else { v })
            };
            plot = plot
                .custom_y_axes(vec![AxisHints::new_y().label(y_label).formatter(axis_fmt(ly)), AxisHints::new_y().label(y2_label).formatter(right).placement(HPlacement::Right)]);
        } else {
            plot = plot.y_axis_label(y_label).y_axis_formatter(axis_fmt(ly));
        }
        // the plot draws its own legend (typeset names, placed by the style
        // or dragged, sized; click an entry to hide its series)
        let own_legend = def.legend;
        let hidden_id = ui.scope_id().with(("xy_hidden", def.name.as_str()));
        let hidden: std::collections::HashSet<String> = if own_legend { ui.data(|d| d.get_temp(hidden_id)).unwrap_or_default() } else { Default::default() };
        plot = def.lock.view(screen_style(ui, plot, style));
        let mut labs: Vec<ScreenLabel> = Vec::new();
        let mut scene = ScreenScene::default();
        plot = plot.label_formatter(move |h| {
            let (name, p) = hover(h);
            let on_y2 = y2_names.iter().any(|n| name.trim_end() == n);
            let x = if lx { 10f64.powf(p.x) } else { p.x };
            let y = if on_y2 {
                (p.y - a2) / b2
            } else if ly {
                10f64.powf(p.y)
            } else {
                p.y
            };
            Some(format!("{name}{}, {}", fmt_num(x), fmt_num(y)))
        });
        let r = plot.show(ui, |pu| {
            let xc = xc?;
            let mut hov: Vec<(String, Color32, Vec<[f64; 2]>, bool)> = Vec::new();
            for (k, s) in def.series.iter().enumerate() {
                let Some(yc) = find(&cols, &s.y) else {
                    continue;
                };
                let raw: Vec<[f64; 2]> = xc.values.iter().zip(&yc.values).map(|(x, y)| [*x, if s.y2 { a2 + b2 * *y } else { *y }]).collect();
                let p = pts(&raw, lx, ly && !s.y2);
                let name = series_name(s, yc, has_y2);
                if hidden.contains(&name) {
                    continue;
                }
                let a = s.alpha.clamp(0.0, 1.0);
                let (lc, mc) = (c32(style.show(s.color)).gamma_multiply(a), c32(style.show(s.marker_rgb())).gamma_multiply(a));
                if s.line != LineKind::None {
                    pu.line(Line::new(name.clone(), p.clone()).allow_band(false).color(lc).width(s.width * SCREEN_PX_PER_PT).style(s.line.egui()));
                }
                if let Some(shape) = s.marker.egui() {
                    pu.points(Points::new(name.clone(), p.clone()).shape(shape).radius(s.size * SCREEN_PX_PER_PT).color(mc).filled(true));
                    scene.dots.extend(p.iter().map(|q| (*q, s.size * SCREEN_PX_PER_PT)));
                }
                if s.line != LineKind::None {
                    scene.curves.push(p.clone());
                }
                let r = if s.marker.egui().is_some() { s.size * SCREEN_PX_PER_PT } else { 0.0 };
                for (i, text) in s.point_labels(&yc.values) {
                    let at = [tx(raw[i][0], lx), if s.y2 { raw[i][1] } else { tx(raw[i][1], ly) }];
                    if at[0].is_finite() && at[1].is_finite() {
                        labs.push(ScreenLabel { key: point_key(k, i), at, text, color: lc, small: true, clear: r + 2.0, above: true });
                    }
                }
                hov.push((name, if s.line == LineKind::None { mc } else { lc }, p, s.y2));
            }
            let series: Vec<HoverSeries> = hov.iter().map(|h| (h.0.clone(), h.1, h.2.as_slice())).collect();
            let (x, _, rows) = hover_readout(pu, &series, &[])?;
            // back to data values (log axes, secondary axis)
            let rows: Vec<(String, Color32, String)> = rows
                .into_iter()
                .map(|(n, c, y)| {
                    let y2 = hov.iter().any(|h| h.0 == n && h.3);
                    let v = if y2 {
                        (y - a2) / b2
                    } else if ly {
                        10f64.powf(y)
                    } else {
                        y
                    };
                    (n, c, fmt_num(v))
                })
                .collect();
            Some((fmt_num(if lx { 10f64.powf(x) } else { x }), rows))
        });
        let frame = *r.transform.frame();
        let bd = r.transform.bounds();
        let back = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
        self.views.insert(
            def.name.clone(),
            ([back(bd.min()[0], lx), back(bd.max()[0], lx), back(bd.min()[1], ly), back(bd.max()[1], ly)], has_y2.then(|| [(bd.min()[1] - a2) / b2, (bd.max()[1] - a2) / b2])),
        );
        if let Some((x, rows)) = r.inner {
            if r.response.hovered() {
                hover_tooltip(r.response, format!("{} = {x}", x_name), &rows);
            }
        }
        let names: Vec<String> = if def.legend { def.series.iter().filter_map(|s| find(&cols, &s.y).map(|yc| series_name(s, yc, has_y2))).collect() } else { Vec::new() };
        scene.legend = own_legend_rect(ui, frame, &names, style, def.legend_at);
        let drag = !def.lock.labels;
        draw_labels(ui, &r.transform, style, &labs, &scene, &def.name, &def.text_at, (lx, ly), drag);
        if own_legend {
            let entries: Vec<(String, &Series)> = def.series.iter().filter_map(|s| find(&cols, &s.y).map(|yc| (series_name(s, yc, has_y2), s))).collect();
            if let Some(name) = legend(ui, frame, &entries, &hidden, style, def.legend_at).filter(|_| !def.lock.data) {
                let mut h = hidden;
                if !h.remove(&name) {
                    h.insert(name);
                }
                ui.data_mut(|d| d.insert_temp(hidden_id, h));
            }
            if let Some(bx) = scene.legend.filter(|_| drag) {
                crate::chartview::drag_legend(ui, &def.name, frame, bx);
            }
        }
        if let Some((key, at)) = crate::chartview::take_moved(ui, &def.name) {
            def.apply_move(inp, &key, at);
        }
    }

    // ---------------------------------------------------------- property diagram

    fn property_side(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
        ui.horizontal(|ui| {
            ui.label("Fluid");
            ui.add(egui::TextEdit::singleline(&mut def.fluid).desired_width(140.0));
            if ui.small_button("detect").on_hover_text("First fluid used in a property call of the script").clicked() {
                if let Some(f) = detect_fluid(inp.script) {
                    def.fluid = f;
                }
            }
        });
        let before = def.diagram;
        egui::ComboBox::from_label("Diagram").selected_text(def.diagram.label()).show_ui(ui, |ui| {
            for d in Diagram::ALL {
                ui.selectable_value(&mut def.diagram, d, d.label());
            }
        });
        if before != def.diagram {
            (def.log_x, def.log_y) = def.diagram.default_log();
        }
        ui.strong("States (arrays)");
        let m = &inp.analysis.model;
        let mut bases: Vec<String> = Vec::new();
        for v in &m.vars {
            if v.index.len() == 1 && !bases.contains(&v.base) {
                bases.push(v.base.clone());
            }
        }
        egui::Grid::new("statemap").num_columns(2).show(ui, |ui| {
            for (label, field) in [("T", &mut def.map.t), ("P", &mut def.map.p), ("h", &mut def.map.h), ("s", &mut def.map.s), ("v", &mut def.map.v)] {
                ui.label(label);
                combo(ui, ("map", label), field, &bases, true);
                ui.end_row();
            }
        });
        if ui.small_button("Auto-map").on_hover_text("Map arrays named T, P, h, s, v").clicked() {
            def.map = auto_map(inp);
        }
        ui.label(RichText::new("Any two known properties define a state (P-h, P-s, T-s, h-s, P-v, T-v or P-T).").small().weak());
        ui.horizontal(|ui| {
            ui.label("Order");
            ui.add(egui::TextEdit::singleline(&mut def.order).hint_text("1,2,3,4,1; 5,6").desired_width(150.0));
        });
        ui.checkbox(&mut def.processes, "Compute processes").on_hover_text(
            "Join consecutive states by the process they describe, found from the two states: heat transfer along the isobar \
             (or with the pressure varying linearly with h between the inlet and outlet isobars when there is a pressure loss), \
             compression and expansion at the constant polytropic efficiency that ends at the outlet state (its isentropic \
             efficiency is shown), and throttling at constant h.",
        );
        let hint = if def.processes {
            "Each segment follows its process: heat transfer, compression, expansion or throttling (labelled with its isentropic efficiency)."
        } else {
            "Consecutive states at equal pressure are joined along the isobar; others by a straight line."
        };
        ui.label(RichText::new(hint).small().weak());
        ui.checkbox(&mut def.isobars, "Isobars through the states");
        ui.add_enabled_ui(def.isobars, |ui| {
            ui.indent("isobar_labels", |ui| ui.checkbox(&mut def.isobar_labels, "Isobar labels").on_hover_text("The pressure of each isobar at its end"));
        });
        ui.checkbox(&mut def.labels, "State numbers");
        ui.checkbox(&mut def.widom, "Widom line (pseudo-critical)")
            .on_hover_text("Where c_p peaks along each supercritical isobar: the crossover between liquid-like and gas-like fluid (Simeoni et al., 2010, Nature Physics 6, 503)");
        ui.checkbox(&mut def.supercritical, "Supercritical region").on_hover_text("Shade T > T_c and P > P_c");
        ui.add_enabled(def.processes, egui::Checkbox::new(&mut def.process_labels, "Process labels"))
            .on_hover_text("The kind of each computed process and its isentropic efficiency (with Compute processes)");
    }

    fn prop_data(&mut self, def: &PlotDef, inp: &PlotInputs) -> Arc<PropData> {
        // the axis units depend on the unit preferences
        let (xk, yk) = def.diagram.axes();
        let shown = |d| crate::units_ui::dim_unit(inp.unit_prefs, d, crate::units_ui::Kind::Plain, &inp.analysis.model.unit_system).symbol;
        let key = format!(
            "{}|{}|{}|{}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            inp.analysis.gen,
            def.widom,
            def.supercritical,
            def.fluid,
            def.diagram,
            def.map.t,
            def.map.p,
            def.map.h,
            def.map.s,
            def.map.v,
            def.order,
            def.isobars,
            def.processes,
            shown(xk.dim()),
            shown(yk.dim()),
            shown(Key::P.dim())
        );
        if let Some(d) = self.cache.get(&key) {
            return d.clone();
        }
        if self.cache.len() > 24 {
            self.cache.clear();
        }
        let d = Arc::new(compute_property(def, inp));
        self.cache.insert(key, d.clone());
        d
    }

    fn property(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, style: &PlotStyle) {
        let data = self.prop_data(def, inp);
        let (xk, yk) = def.diagram.axes();
        let (lx, ly) = (def.log_x, def.log_y);
        for w in &data.warnings {
            ui.label(RichText::new(w).color(Color32::from_rgb(200, 120, 0)).small());
        }
        let title = if def.title.is_empty() { format!("{} — {}", def.diagram.label(), def.fluid) } else { def.title.clone() };
        ui.vertical_centered(|ui| ui.heading(title));
        let xl = if def.x_label.is_empty() { format!("{} [{}]", key_name(xk), data.x_unit) } else { def.x_label.clone() };
        let yl = if def.y_label.is_empty() { format!("{} [{}]", key_name(yk), data.y_unit) } else { def.y_label.clone() };
        let body = egui::TextStyle::Body.resolve(ui.style());
        let auto = |_user: &str, l: String| varname::widget_text(ui.ctx(), &varname::label_segs(&l), body.clone());
        let (xl, yl) = (auto(&def.x_label, xl), auto(&def.y_label, yl));
        let mut plot = Plot::new(("prop", def.name.as_str())).x_axis_label(xl).y_axis_label(yl).show_grid(def.grid).x_axis_formatter(axis_fmt(lx)).y_axis_formatter(axis_fmt(ly));
        plot = with_log_grids(plot, lx, ly);
        plot = def.lock.view(screen_style(ui, plot, style));
        // the legend of the exported figure, drawn over the plot (placed by
        // the style or dragged, sized)
        let legend_spec = def.legend.then(|| PlotSpec { legend_at: def.legend_at, ..self.property_spec(def, inp, style) });
        // labels: drawn over the plot once its frame is known, placed clear
        // of each other, the legend, markers and curves
        let cyc = c32(style.show(style.color(0)));
        let mut labs: Vec<ScreenLabel> = Vec::new();
        let mut scene = ScreenScene::default();
        let state_r = if style.markers { style.marker_pt * 1.4 * SCREEN_PX_PER_PT } else { 0.0 };
        if def.labels {
            let strong = ui.visuals().strong_text_color();
            for (k, s) in &data.states {
                labs.push(ScreenLabel {
                    key: format!("s{k}"),
                    at: [tx(s[0], lx), tx(s[1], ly)],
                    text: k.to_string(),
                    color: strong,
                    small: false,
                    clear: state_r + 3.0,
                    above: true,
                });
            }
        }
        for (j, (label, c)) in data.isobars.iter().enumerate().filter(|_| def.isobar_labels) {
            if let Some(last) = pts(c, lx, ly).last() {
                labs.push(ScreenLabel { key: format!("i{j}"), at: *last, text: label.clone(), color: c32(ISOBAR), small: true, clear: 2.0, above: true });
            }
        }
        if def.process_labels {
            for (j, (m, t)) in data.process_labels.iter().enumerate() {
                labs.push(ScreenLabel { key: format!("r{j}"), at: [tx(m[0], lx), tx(m[1], ly)], text: t.clone(), color: cyc, small: true, clear: 2.0, above: false });
            }
        }
        scene.curves.push(pts(&data.liquid, lx, ly));
        scene.curves.push(pts(&data.vapor, lx, ly));
        scene.curves.extend(data.isobars.iter().map(|(_, c)| pts(c, lx, ly)));
        scene.curves.extend(data.paths.iter().map(|p| pts(p, lx, ly)));
        if !data.widom.is_empty() {
            scene.curves.push(pts(&data.widom, lx, ly));
        }
        scene.dots.extend(pts(&data.states.iter().map(|s| s.1).collect::<Vec<_>>(), lx, ly).into_iter().map(|p| (p, state_r)));
        if let Some(c) = data.critical {
            scene.dots.extend(pts(&[c], lx, ly).into_iter().map(|p| (p, 3.5)));
        }
        let (xs, ys) = (key_name(xk), key_name(yk));
        plot = plot.label_formatter(move |h| {
            let (name, p) = hover(h);
            let (x, y) = (if lx { 10f64.powf(p.x) } else { p.x }, if ly { 10f64.powf(p.y) } else { p.y });
            Some(format!("{name}{xs} = {}\n{ys} = {}", fmt_num(x), fmt_num(y)))
        });
        let plot = plot.show_x(false).show_y(false);
        let r = plot.show(ui, |pu| {
            let dome = c32(style.ink().aux);
            pu.line(Line::new("Saturated liquid", pts(&data.liquid, lx, ly)).color(dome).width(1.6));
            pu.line(Line::new("Saturated vapour", pts(&data.vapor, lx, ly)).color(dome).width(1.6));
            if let Some(c) = data.critical {
                pu.points(Points::new("Critical point", pts(&[c], lx, ly)).shape(MarkerShape::Diamond).radius(3.5).color(dome).filled(true));
            }
            for (label, c) in data.isobars.iter() {
                let p = pts(c, lx, ly);
                let col = c32(ISOBAR);
                pu.line(Line::new(format!("P = {label}"), p).color(col).width(0.9).style(LineStyle::Dashed { length: 6.0 }));
            }
            // the region itself is painted over the frame afterwards (egui_plot
            // fills only convex polygons); this zero-area item gives its legend key
            if let Some(c) = pts(&data.supercritical, lx, ly).first() {
                pu.polygon(Polygon::new("Supercritical region", vec![*c, *c, *c]).fill_color(c32(SUPERCRIT).gamma_multiply(0.35)).stroke(egui::Stroke::NONE));
            }
            if !data.widom.is_empty() {
                pu.line(Line::new("Widom line", pts(&data.widom, lx, ly)).color(c32(WIDOM)).width(style.line_pt * SCREEN_PX_PER_PT).style(LineKind::DashDot.egui()));
            }
            let cyc_w = style.line_pt * 1.2 * SCREEN_PX_PER_PT;
            for (k, p) in data.paths.iter().enumerate() {
                pu.line(Line::new(if k == 0 { "Cycle".to_string() } else { format!("Path {}", k + 1) }, pts(p, lx, ly)).color(cyc).width(cyc_w).style(if style.cycle_lines {
                    LineKind::CYCLE[k % LineKind::CYCLE.len()].egui()
                } else {
                    LineStyle::Solid
                }));
            }
            let sp: Vec<[f64; 2]> = pts(&data.states.iter().map(|s| s.1).collect::<Vec<_>>(), lx, ly);
            if style.markers {
                pu.points(Points::new("States", sp).shape(MarkerShape::Circle).radius(state_r).color(cyc).filled(true));
            }
            // hover read-out: computed cycle paths only (no dome or isobars),
            // snapping to the state points
            let hs: Vec<(String, Color32, Vec<[f64; 2]>)> =
                data.paths.iter().enumerate().map(|(k, p)| (if k == 0 { "Cycle".to_string() } else { format!("Path {}", k + 1) }, cyc, pts(p, lx, ly))).collect();
            let keys: Vec<f64> = data.states.iter().map(|s| tx(s.1[0], lx)).collect();
            let series: Vec<HoverSeries> = hs.iter().map(|h| (h.0.clone(), h.1, h.2.as_slice())).collect();
            let (x, snapped, rows) = hover_readout(pu, &series, &keys)?;
            let state = if snapped { data.states.iter().find(|s| tx(s.1[0], lx) == x).map(|s| s.0.clone()) } else { None };
            let back = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
            let xs = fmt_num(back(x, lx));
            let head = match state {
                Some(k) => format!("State {k}: {} = {xs}  ({})", key_name(xk), key_name(yk)),
                None => format!("{} = {xs}  ({})", key_name(xk), key_name(yk)),
            };
            Some((head, rows.into_iter().map(|(n, c, y)| (n, c, fmt_num(back(y, ly)))).collect::<Vec<_>>()))
        });
        let bd = r.transform.bounds();
        let back = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
        self.views.insert(def.name.clone(), ([back(bd.min()[0], lx), back(bd.max()[0], lx), back(bd.min()[1], ly), back(bd.max()[1], ly)], None));
        if data.supercritical.len() >= 3 {
            let poly: Vec<egui::Pos2> = pts(&data.supercritical, lx, ly).iter().map(|p| r.transform.position_from_point(&PlotPoint::new(p[0], p[1]))).collect();
            crate::chartview::fill_polygon(&ui.painter().with_clip_rect(*r.transform.frame()), &poly, c32(SUPERCRIT).gamma_multiply(0.16));
        }
        let frame = *r.transform.frame();
        if let Some(sp) = &legend_spec {
            scene.legend = crate::chartview::legend(ui, &ui.painter_at(frame), frame, sp, style);
            if let Some(bx) = scene.legend.filter(|_| !def.lock.labels) {
                crate::chartview::drag_legend(ui, &def.name, frame, bx);
            }
        }
        draw_labels(ui, &r.transform, style, &labs, &scene, &def.name, &def.text_at, (lx, ly), !def.lock.labels);
        if let Some((head, rows)) = r.inner {
            if r.response.hovered() {
                hover_tooltip(r.response, head, &rows);
            }
        }
        if let Some((key, at)) = crate::chartview::take_moved(ui, &def.name) {
            def.apply_move(inp, &key, at);
        }
    }

    // ---------------------------------------------------------- 3D

    fn surface_side(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
        egui::ComboBox::from_label("Data").selected_text(def.source.label()).show_ui(ui, |ui| {
            for s in [Source::Parametric, Source::Arrays] {
                ui.selectable_value(&mut def.source, s, s.label());
            }
        });
        table_combo(ui, def, inp);
        let cols = columns(def.source, def.table, inp);
        let names: Vec<String> = cols.iter().map(|c| c.name.clone()).collect();
        if names.is_empty() {
            ui.label(RichText::new("No data yet.").weak());
            return;
        }
        for (label, field, k) in [("x", &mut def.x, 0usize), ("y", &mut def.y3, 1), ("z", &mut def.z3, 2)] {
            if field.is_empty() || find(&cols, field).is_none() {
                *field = names[k.min(names.len() - 1)].clone();
            }
            ui.horizontal(|ui| {
                ui.label(label);
                combo(ui, ("s3", label), field, &names, false);
            });
        }
        ui.label(
            RichText::new("A full x × y grid (e.g. a two-input parametric table) is drawn as a surface; other data as a scatter. Drag to rotate, scroll to zoom.").small().weak(),
        );
        if ui.button("Reset view").clicked() {
            (def.yaw, def.pitch, def.zoom) = (0.6, 0.45, 1.0);
        }
    }

    fn surface(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
        let cols = columns(def.source, def.table, inp);
        let (Some(xc), Some(yc), Some(zc)) = (find(&cols, &def.x), find(&cols, &def.y3), find(&cols, &def.z3)) else {
            ui.label("Choose x, y and z.");
            return;
        };
        let data: Vec<[f64; 3]> = (0..xc.values.len().min(yc.values.len()).min(zc.values.len()))
            .map(|i| [xc.values[i], yc.values[i], zc.values[i]])
            .filter(|p| p.iter().all(|v| v.is_finite()))
            .collect();
        if !def.title.is_empty() {
            ui.vertical_centered(|ui| ui.heading(&def.title));
        }
        let labels = [if def.x_label.is_empty() { xc.header() } else { def.x_label.clone() }, if def.y_label.is_empty() { yc.header() } else { def.y_label.clone() }, zc.header()];
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        if resp.dragged() && !def.lock.pan {
            let d = resp.drag_delta();
            def.yaw += d.x * 0.01;
            def.pitch = (def.pitch + d.y * 0.01).clamp(-1.5, 1.5);
        }
        if resp.hovered() && !def.lock.zoom {
            let s = ui.input(|i| i.smooth_scroll_delta.y);
            if s != 0.0 {
                def.zoom = (def.zoom * (1.0 + s * 0.002)).clamp(0.2, 5.0);
            }
        }
        draw3d(ui.painter_at(rect), rect, &data, &labels, def, ui.visuals().text_color());
    }

    // ---------------------------------------------------------- other charts

    /// The chart's description, rebuilt only when its definition, the
    /// solution, the tables, the units or the style change (charts that
    /// call CoolProp are costly to build every frame).
    fn chart_spec(&mut self, def: &PlotDef, inp: &PlotInputs, style: &PlotStyle) -> Arc<PlotSpec> {
        // the chart without the hand-moved legend and labels, so that a drag
        // only moves them
        let mut bare = def.clone();
        bare.legend_at = None;
        bare.text_at.clear();
        bare.lock = PlotLock::default();
        let base_key =
            format!("{}|{}|{}|{}", inp.analysis.gen, serde_json::to_string(&bare).unwrap_or_default(), serde_json::to_string(style).unwrap_or_default(), inputs_sig(inp));
        let key = format!("{base_key}|{}", serde_json::to_string(&(&def.legend_at, &def.text_at)).unwrap_or_default());
        if let Some((k, s)) = self.charts.get(&def.name) {
            if *k == key {
                return s.clone();
            }
        }
        let base = match self.chart_base.get(&def.name) {
            Some((k, s)) if *k == base_key => s.clone(),
            _ => {
                let s = Arc::new(crate::charts::spec(def, inp, style));
                if self.chart_base.len() > 64 {
                    self.chart_base.clear();
                }
                self.chart_base.insert(def.name.clone(), (base_key, s.clone()));
                s
            }
        };
        let mut spec = (*base).clone();
        apply_moved(&mut spec, def);
        let s = Arc::new(spec);
        if self.charts.len() > 64 {
            self.charts.clear();
        }
        self.charts.insert(def.name.clone(), (key, s.clone()));
        s
    }

    fn chart(&mut self, ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, style: &PlotStyle) {
        let spec = self.chart_spec(def, inp, style);
        if let Some(v) = crate::chartview::show(ui, &def.name, &spec, style, def.lock) {
            self.views.insert(def.name.clone(), (v, None));
        }
        if let Some((key, at)) = crate::chartview::take_moved(ui, &def.name) {
            def.apply_move(inp, &key, at);
        }
    }

    // ---------------------------------------------------------- figure export

    /// The plot as a figure description for export; `zoomed`: the region
    /// shown on screen, else all the data. `None` for 3D plots.
    pub fn spec(&mut self, def: &PlotDef, inp: &PlotInputs, style: &PlotStyle, zoomed: bool) -> Option<PlotSpec> {
        let mut spec = match def.kind {
            PlotKind::XY => self.xy_spec(def, inp),
            PlotKind::Property => self.property_spec(def, inp, style),
            PlotKind::Surface => return None,
            _ => (*self.chart_spec(def, inp, style)).clone(),
        };
        if zoomed && !spec.frameless {
            if let Some((v, v2)) = self.views.get(&def.name) {
                spec.view = Some(*v);
                spec.view_y2 = *v2;
            }
        }
        Some(spec)
    }

    fn xy_spec(&self, def: &PlotDef, inp: &PlotInputs) -> PlotSpec {
        let cols = columns(def.source, def.table, inp);
        let xc = find(&cols, &def.x);
        let has_y2 = def.series.iter().any(|s| s.y2);
        let mut spec = PlotSpec { title: def.title.clone(), log_x: def.log_x, log_y: def.log_y, legend: def.legend, grid: def.grid, ..Default::default() };
        spec.x_label = user_or(&def.x_label, xc.map(|c| lbl_parts(&axis_parts(&[c]))).unwrap_or_default());
        spec.y_label = user_or(&def.y_label, lbl_parts(&axis_parts(&axis_cols(def, &cols, false))));
        if has_y2 {
            spec.y2_label = user_or(&def.y2_label, lbl_parts(&axis_parts(&axis_cols(def, &cols, true))));
        }
        let Some(xc) = xc else { return spec };
        for (k, s) in def.series.iter().enumerate() {
            let Some(yc) = find(&cols, &s.y) else { continue };
            let name = series_name(s, yc, has_y2);
            spec.series.push(SeriesSpec {
                label: owned(&varname::label_segs(&name)),
                pts: xc.values.iter().zip(&yc.values).map(|(x, y)| [*x, *y]).collect(),
                color: s.color,
                width: s.width,
                line: s.line,
                marker: s.marker,
                marker_color: s.marker_rgb(),
                size: s.size,
                alpha: s.alpha,
                y2: s.y2,
                legend: true,
                point_labels: Vec::new(),
                point_colors: Vec::new(),
                tips: Vec::new(),
            });
            // data labels: those dragged by hand become texts at their place
            let k_spec = spec.series.len() - 1;
            for (i, text) in s.point_labels(&yc.values) {
                let key = point_key(k, i);
                if def.text_at.contains_key(&key) {
                    spec.movable.push((spec.texts.len(), key));
                    spec.texts.push(TextSpec { at: [f64::NAN; 2], text, color: Some(s.color), above: true, bold: false, rel: 0.75, pin: None });
                } else {
                    spec.series[k_spec].point_labels.push((i, text));
                }
            }
        }
        apply_moved(&mut spec, def);
        spec
    }

    fn property_spec(&mut self, def: &PlotDef, inp: &PlotInputs, style: &PlotStyle) -> PlotSpec {
        let data = self.prop_data(def, inp);
        let (xk, yk) = def.diagram.axes();
        let ink = style.ink();
        let mut spec = PlotSpec { title: def.title.clone(), log_x: def.log_x, log_y: def.log_y, legend: def.legend, grid: def.grid, ..Default::default() };
        let auto =
            |user: &str, k: Key, unit: &str| if user.is_empty() { owned(&varname::head_segs(&format!("{} [{unit}]", key_name(k)))) } else { owned(&varname::label_segs(user)) };
        spec.x_label = auto(&def.x_label, xk, &data.x_unit);
        spec.y_label = auto(&def.y_label, yk, &data.y_unit);
        let dome_w = (style.line_pt * 0.8).max(0.5);
        let mut liq = SeriesSpec::line(data.liquid.clone(), ink.aux, dome_w);
        liq.label = vec![Lbl::Text("Saturation curve".into())];
        liq.legend = true;
        spec.series.push(liq);
        spec.series.push(SeriesSpec::line(data.vapor.clone(), ink.aux, dome_w));
        if let Some(c) = data.critical {
            let mut cp = SeriesSpec::line(vec![c], ink.aux, 0.0);
            cp.line = LineKind::None;
            cp.marker = Marker::Diamond;
            cp.size = style.marker_pt;
            spec.series.push(cp);
        }
        if data.supercritical.len() >= 3 {
            let mut p = PatchSpec::filled(data.supercritical.clone(), SUPERCRIT);
            p.alpha = 0.22;
            p.label = vec![Lbl::Text("Supercritical region".into())];
            spec.patches.push(p);
        }
        if !data.widom.is_empty() {
            let mut w = SeriesSpec::line(data.widom.clone(), WIDOM, style.line_pt);
            w.line = LineKind::DashDot;
            w.label = vec![Lbl::Text("Widom line".into())];
            w.legend = true;
            spec.series.push(w);
        }
        for (j, (label, c)) in data.isobars.iter().enumerate() {
            let mut s = SeriesSpec::line(c.clone(), ISOBAR, (style.line_pt * 0.6).max(0.4));
            s.line = LineKind::Dashed;
            spec.series.push(s);
            let finite = |p: &&[f64; 2]| tx(p[0], def.log_x).is_finite() && tx(p[1], def.log_y).is_finite();
            if let Some(last) = c.iter().rev().find(finite).filter(|_| def.isobar_labels) {
                spec.movable.push((spec.texts.len(), format!("i{j}")));
                spec.texts.push(TextSpec { at: *last, text: label.clone(), color: Some(ISOBAR), above: true, bold: false, rel: 0.75, pin: None });
            }
        }
        let cyc = style.color(0);
        for (k, p) in data.paths.iter().enumerate() {
            let mut s = SeriesSpec::line(p.clone(), cyc, style.line_pt * 1.2);
            // further paths (a second loop) in other line kinds with "cycle lines"
            if style.cycle_lines {
                s.line = LineKind::CYCLE[k % LineKind::CYCLE.len()];
            }
            if k == 0 {
                s.label = vec![Lbl::Text("Cycle".into())];
                s.legend = true;
            }
            spec.series.push(s);
        }
        let mut st = SeriesSpec::line(data.states.iter().map(|s| s.1).collect(), cyc, 0.0);
        st.line = LineKind::None;
        st.marker = if style.markers { Marker::Circle } else { Marker::None };
        st.size = style.marker_pt * 1.4;
        spec.series.push(st);
        if def.process_labels {
            for (j, (m, t)) in data.process_labels.iter().enumerate() {
                spec.movable.push((spec.texts.len(), format!("r{j}")));
                spec.texts.push(TextSpec { at: *m, text: t.clone(), color: Some(cyc), above: false, bold: false, rel: 0.75, pin: None });
            }
        }
        if def.labels {
            for (k, s) in &data.states {
                spec.movable.push((spec.texts.len(), format!("s{k}")));
                spec.texts.push(TextSpec { at: *s, text: k.to_string(), color: None, above: true, bold: true, rel: 0.9, pin: None });
            }
        }
        apply_moved(&mut spec, def);
        spec
    }

    // ---------------------------------------------------------- Python export

    pub fn python(&mut self, def: &PlotDef, inp: &PlotInputs, style: &PlotStyle) -> String {
        if def.kind.is_chart() {
            let spec = self.chart_spec(def, inp, style);
            return crate::chartpy::python(&def.name, &spec, style);
        }
        let mut s = String::new();
        let _ = writeln!(s, "# Generated by DeltaF Studio: plot '{}'", def.name);
        s += &py_header(style);
        let q = |t: &str| format!("tex({})", py_str(t));
        match def.kind {
            PlotKind::XY => {
                let cols = columns(def.source, def.table, inp);
                s += "fig, ax = plt.subplots(figsize=FIGSIZE)\n";
                let xc = find(&cols, &def.x);
                let has_y2 = def.series.iter().any(|s| s.y2);
                if has_y2 {
                    s += "ax2 = ax.twinx()\n";
                }
                if let Some(xc) = xc {
                    let _ = writeln!(s, "x = np.array({})", py_list(&xc.values));
                    for (k, se) in def.series.iter().enumerate() {
                        let Some(yc) = find(&cols, &se.y) else {
                            continue;
                        };
                        let label = if se.label.is_empty() { yc.header() } else { se.label.clone() };
                        let _ = writeln!(s, "y{k} = np.array({})", py_list(&yc.values));
                        let _ = writeln!(
                            s,
                            "{}.plot(x, y{k}, color='{}', mfc='{m}', mec='{m}', lw={}, ls='{}', marker={}, ms={}{a}, label={})",
                            if se.y2 { "ax2" } else { "ax" },
                            hex(se.color),
                            se.width,
                            se.line.py(),
                            se.marker.py(),
                            2.0 * se.size,
                            q(&label),
                            m = hex(se.marker_rgb()),
                            a = if se.alpha < 1.0 { format!(", alpha={:.3}", se.alpha.max(0.0)) } else { String::new() },
                        );
                    }
                    let xl = if def.x_label.is_empty() { xc.header() } else { def.x_label.clone() };
                    let _ = writeln!(s, "ax.set_xlabel({})", q(&xl));
                }
                let yl = if def.y_label.is_empty() { axis_label(&axis_cols(def, &cols, false)) } else { def.y_label.clone() };
                if !yl.is_empty() {
                    let _ = writeln!(s, "ax.set_ylabel({})", q(&yl));
                }
                if has_y2 {
                    let yl = if def.y2_label.is_empty() { axis_label(&axis_cols(def, &cols, true)) } else { def.y2_label.clone() };
                    if !yl.is_empty() {
                        let _ = writeln!(s, "ax2.set_ylabel({})", q(&yl));
                    }
                    // one legend for both axes
                    let mut d2 = def.clone();
                    d2.legend = false;
                    if def.legend {
                        s += "h1, l1 = ax.get_legend_handles_labels()\nh2, l2 = ax2.get_legend_handles_labels()\n";
                        s += &py_legend(style, def.legend_at, "h1 + h2, l1 + l2", false);
                    }
                    axes_common(&mut s, &d2, style, q);
                } else {
                    axes_common(&mut s, def, style, q);
                }
            }
            PlotKind::Property => {
                let d = self.prop_data(def, inp);
                let (xk, yk) = def.diagram.axes();
                s += "fig, ax = plt.subplots(figsize=FIGSIZE)\n";
                let _ = writeln!(s, "liq = np.array({})\nvap = np.array({})", py_pts(&d.liquid), py_pts(&d.vapor));
                s += "ax.plot(liq[:, 0], liq[:, 1], color='0.35', lw=1.4, label='Saturated liquid')\n";
                s += "ax.plot(vap[:, 0], vap[:, 1], color='0.35', lw=1.4, label='Saturated vapour')\n";
                if let Some(c) = d.critical {
                    let _ = writeln!(s, "ax.plot([{}], [{}], 'D', color='0.35', ms=5)", c[0], c[1]);
                }
                if d.supercritical.len() >= 3 {
                    let _ = writeln!(s, "sc = np.array({})", py_pts(&d.supercritical));
                    s += "ax.fill(sc[:, 0], sc[:, 1], color='#eb963c', alpha=0.22, lw=0, label='Supercritical region', zorder=0)\n";
                }
                if !d.widom.is_empty() {
                    let _ = writeln!(s, "widom = np.array({})", py_pts(&d.widom));
                    s += "ax.plot(widom[:, 0], widom[:, 1], color='#be3c32', lw=1.2, ls='-.', label='Widom line')\n";
                }
                for (k, (label, c)) in d.isobars.iter().enumerate() {
                    if c.len() < 2 {
                        continue;
                    }
                    let _ = writeln!(s, "iso{k} = np.array({})", py_pts(c));
                    let _ = writeln!(s, "ax.plot(iso{k}[:, 0], iso{k}[:, 1], color='#7896be', lw=0.8, ls='--')");
                    let _ = writeln!(s, "ax.annotate({}, iso{k}[-1], fontsize={}, color='#7896be')", q(label), py_size(8.0, style.label_scale));
                }
                for (k, p) in d.paths.iter().enumerate() {
                    let _ = writeln!(s, "path{k} = np.array({})", py_pts(p));
                    let _ = writeln!(s, "ax.plot(path{k}[:, 0], path{k}[:, 1], color='#d55e00', lw=2{})", if k == 0 { ", label='Cycle'" } else { "" });
                }
                if !d.states.is_empty() {
                    let _ = writeln!(s, "states = {{{}}}", d.states.iter().map(|(k, p)| format!("{k}: ({}, {})", p[0], p[1])).collect::<Vec<_>>().join(", "));
                    s += "for k, (sx, sy) in states.items():\n    ax.plot(sx, sy, 'o', color='#d55e00', ms=6)\n";
                    if def.labels {
                        let _ = writeln!(s, "    ax.annotate(f' {{k}}', (sx, sy), fontsize={}, fontweight='bold')", py_size(10.0, style.label_scale));
                    }
                }
                let xl = if def.x_label.is_empty() { format!("{} [{}]", key_name(xk), d.x_unit) } else { def.x_label.clone() };
                let yl = if def.y_label.is_empty() { format!("{} [{}]", key_name(yk), d.y_unit) } else { def.y_label.clone() };
                let _ = writeln!(s, "ax.set_xlabel({})\nax.set_ylabel({})", q(&xl), q(&yl));
                let mut d2 = def.clone();
                if d2.title.is_empty() {
                    d2.title = format!("{} — {}", def.diagram.label(), def.fluid);
                }
                axes_common(&mut s, &d2, style, q);
            }
            PlotKind::Surface => {
                let cols = columns(def.source, def.table, inp);
                let (Some(xc), Some(yc), Some(zc)) = (find(&cols, &def.x), find(&cols, &def.y3), find(&cols, &def.z3)) else {
                    return s + "# x, y or z column missing\n";
                };
                let _ = writeln!(s, "x = np.array({})\ny = np.array({})\nz = np.array({})", py_list(&xc.values), py_list(&yc.values), py_list(&zc.values));
                s += "fig = plt.figure(figsize=(FIGSIZE[0], FIGSIZE[0]*0.85))\nax = fig.add_subplot(projection='3d')\nok = np.isfinite(x) & np.isfinite(y) & np.isfinite(z)\n";
                s += "ux, uy = np.unique(x[ok]), np.unique(y[ok])\n";
                s += "if ux.size * uy.size == ok.sum() and ux.size > 1 and uy.size > 1:\n";
                s += "    order = np.lexsort((x[ok], y[ok]))\n";
                s += "    Z = z[ok][order].reshape(uy.size, ux.size)\n";
                s += "    X, Y = np.meshgrid(ux, uy)\n";
                s += "    surf = ax.plot_surface(X, Y, Z, cmap='viridis', edgecolor='k', linewidth=0.3)\n";
                s += "else:\n    surf = ax.scatter(x[ok], y[ok], z[ok], c=z[ok], cmap='viridis')\n";
                s += "fig.colorbar(surf, ax=ax, shrink=0.6)\n";
                let xl = if def.x_label.is_empty() { xc.header() } else { def.x_label.clone() };
                let yl = if def.y_label.is_empty() { yc.header() } else { def.y_label.clone() };
                let _ = writeln!(s, "ax.set_xlabel({})\nax.set_ylabel({})\nax.set_zlabel({})", q(&xl), q(&yl), q(&zc.header()));
                let _ = writeln!(s, "ax.view_init(elev={:.1}, azim={:.1})", def.pitch.to_degrees(), -90.0 + def.yaw.to_degrees());
                if !def.title.is_empty() {
                    let _ = writeln!(s, "ax.set_title({})", q(&def.title));
                }
                s += "plt.tight_layout()\nplt.show()\n";
            }
            _ => {}
        }
        s
    }
}

/// Legend name of an XY series; secondary-axis series are marked.
/// Columns of the series on the left (`y2` false) or right axis, each once.
fn axis_cols<'c>(def: &PlotDef, cols: &'c [Column], y2: bool) -> Vec<&'c Column> {
    let mut out: Vec<&Column> = Vec::new();
    for c in def.series.iter().filter(|s| s.y2 == y2).filter_map(|s| find(cols, &s.y)) {
        if !out.iter().any(|o| o.name == c.name) {
            out.push(c);
        }
    }
    out
}

/// `#rrggbb` of a colour, for matplotlib.
fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn series_name(s: &Series, c: &Column, mark: bool) -> String {
    let n = if s.label.is_empty() { c.header() } else { s.label.clone() };
    if mark && s.y2 {
        format!("{n} (right axis)")
    } else {
        n
    }
}

/// Round step 1, 2 or 5 × 10^k not smaller than `x`.
fn nice_step(x: f64) -> f64 {
    let e = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * e).find(|s| *s >= x * (1.0 - 1e-12)).unwrap_or(10.0 * e)
}

/// Linear map `y_plot = a + b*y` that places the secondary data range `sec`
/// over the primary range `prim` (both `(min, max)`, primary in plot
/// coordinates). Both axes get a frame of the same number of round steps, so
/// that every primary grid line corresponds to a round secondary value.
fn y2_map(prim: Option<(f64, f64)>, sec: (f64, f64)) -> (f64, f64) {
    let widen = |(lo, hi): (f64, f64)| {
        if hi - lo > 1e-12 * (lo.abs() + hi.abs()).max(1e-300) {
            (lo, hi)
        } else {
            let d = (lo.abs() * 0.1).max(1.0);
            (lo - d, hi + d)
        }
    };
    let (s0, s1) = widen(sec);
    let Some(prim) = prim else { return (0.0, 1.0) };
    let (p0, p1) = widen(prim);
    let n = 5.0;
    let sp = nice_step((p1 - p0) / n);
    let pz = (p0 / sp).floor() * sp;
    let np = ((p1 - pz) / sp - 1e-9).ceil().max(1.0);
    let mut ss = nice_step((s1 - s0) / np);
    let mut sz = (s0 / ss).floor() * ss;
    for _ in 0..8 {
        if sz + np * ss >= s1 - 1e-9 * ss {
            break;
        }
        ss = nice_step(ss * 1.0001);
        sz = (s0 / ss).floor() * ss;
    }
    let b = sp / ss;
    (pz - sz * b, b)
}

/// Start of every exported script: SciencePlots style (Garrett, 2021,
/// https://github.com/garrettj403/SciencePlots) when installed, with LaTeX
/// text only when a LaTeX installation is found; `tex()` escapes the
/// characters LaTeX treats specially in labels.
/// A Python string literal: quotes, backslashes and control characters
/// escaped, any other character (Greek, combining accents) kept as is,
/// which Python 3 source (UTF-8) accepts. Rust's `{:?}` writes some
/// characters as `\u{307}`, which Python does not read.
pub(crate) fn py_str(t: &str) -> String {
    let mut o = String::with_capacity(t.len() + 2);
    o.push('"');
    for c in t.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\x{:02x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub(crate) fn py_header(st: &PlotStyle) -> String {
    use crate::plotstyle::Preset;
    let styles = match st.preset {
        Preset::Ieee => "['science', 'ieee']",
        Preset::Nature => "['science', 'nature']",
        Preset::Presentation => "['science', 'notebook']",
        _ => "['science']",
    };
    let mut h = format!(
        "# Plot style of DeltaF Studio: {} (SciencePlots styles {styles})\nSTYLES = {styles}\n# Figure size in inches ({:.1} x {:.1} mm)\nFIGSIZE = ({:.3}, {:.3})\n",
        st.preset.label(),
        st.width_mm,
        st.height_mm,
        st.width_mm / 25.4,
        st.height_mm / 25.4
    );
    h += PY_HEADER;
    h
}

const PY_HEADER: &str = r#"import shutil
import numpy as np
import matplotlib.pyplot as plt

try:
    import scienceplots  # noqa: F401  (pip install SciencePlots)
    plt.style.use(STYLES if shutil.which('latex') else STYLES + ['no-latex'])
except ImportError:
    print('SciencePlots is not installed (pip install SciencePlots): using the matplotlib style')

USETEX = plt.rcParams['text.usetex']


_TEX = {'\\': r'\textbackslash{}', '_': r'\_', '%': r'\%', '&': r'\&', '#': r'\#', '$': r'\$',
        '^': r'\^{}', '~': r'\~{}', '{': r'\{', '}': r'\}',
        '\u2014': '---', '\u2013': '--', '\u00b0': r'$^\circ$'}


def tex(s):
    """Escape text for LaTeX when matplotlib renders text with LaTeX."""
    return ''.join(_TEX.get(c, c) for c in s) if USETEX else s


nan = np.nan
"#;

/// `ax.legend(...)` where the style puts the legend (or where it was dragged to,
/// `at` = top-left corner as fractions of the axes from the left and the top) and
/// at the style's legend size. `handles` are leading arguments, if any; a frameless
/// chart keeps its legend at the right of the drawing.
pub(crate) fn py_legend(st: &PlotStyle, at: Option<[f64; 2]>, handles: &str, frameless: bool) -> String {
    use crate::plotstyle::LegendLoc;
    let mut a: Vec<String> = Vec::new();
    if !handles.is_empty() {
        a.push(handles.into());
    }
    let corner = |a: &mut Vec<String>, x: f64, y: f64| {
        a.push("loc='upper left'".into());
        a.push(format!("bbox_to_anchor=({x:.4}, {y:.4})"));
        a.push("borderaxespad=0".into());
    };
    match (at, st.legend_loc) {
        _ if frameless => {
            a.push("loc='center left'".into());
            a.push("bbox_to_anchor=(1.0, 0.5)".into());
        }
        (Some([x, y]), _) => corner(&mut a, x, 1.0 - y),
        (None, LegendLoc::Best) => {}
        (None, LegendLoc::Outside) => corner(&mut a, 1.02, 1.0),
        (None, l) => a.push(format!("loc='{}'", l.mpl())),
    }
    let mut s = String::new();
    if (st.legend_scale - 1.0).abs() > 1e-3 {
        s += "from matplotlib.font_manager import FontProperties\n";
        a.push(format!("fontsize=FontProperties(size=plt.rcParams['legend.fontsize']).get_size_in_points() * {}", st.legend_scale));
    }
    let _ = writeln!(s, "ax.legend({})", a.join(", "));
    s
}

/// A font size of `pt` points times the style's label size, for a script.
pub(crate) fn py_size(pt: f32, scale: f32) -> String {
    let v = format!("{:.2}", pt * scale);
    v.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn axes_common(s: &mut String, def: &PlotDef, style: &PlotStyle, q: impl Fn(&str) -> String) {
    if !def.title.is_empty() {
        let _ = writeln!(s, "ax.set_title({})", q(&def.title));
    }
    if def.log_x {
        *s += "ax.set_xscale('log')\n";
    }
    if def.log_y {
        *s += "ax.set_yscale('log')\n";
    }
    if def.grid {
        *s += "ax.grid(True, which='major', alpha=0.35)\n";
        if def.log_x || def.log_y {
            *s += "ax.grid(True, which='minor', alpha=0.12)\n";
        }
    }
    if def.legend {
        *s += &py_legend(style, def.legend_at, "", false);
    }
    *s += "plt.tight_layout()\n# plt.savefig('figure.pdf')\nplt.show()\n";
}

fn py_num(v: f64) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "nan".into()
    }
}

fn py_list(v: &[f64]) -> String {
    format!("[{}]", v.iter().map(|x| py_num(*x)).collect::<Vec<_>>().join(", "))
}

fn py_pts(c: &[[f64; 2]]) -> String {
    if c.is_empty() {
        return "np.empty((0, 2))".into();
    }
    format!("[{}]", c.iter().map(|p| format!("[{}, {}]", py_num(p[0]), py_num(p[1]))).collect::<Vec<_>>().join(", "))
}

// ------------------------------------------------------------------ 3D painter

/// Viridis colour map (van der Walt & Smith 2015), piecewise-linear.
fn viridis(t: f32) -> Color32 {
    const C: [[f32; 3]; 5] = [[68.0, 1.0, 84.0], [59.0, 82.0, 139.0], [33.0, 145.0, 140.0], [94.0, 201.0, 98.0], [253.0, 231.0, 37.0]];
    let t = t.clamp(0.0, 1.0) * 4.0;
    let i = (t.floor() as usize).min(3);
    let f = t - i as f32;
    let c = |k: usize| (C[i][k] + (C[i + 1][k] - C[i][k]) * f) as u8;
    Color32::from_rgb(c(0), c(1), c(2))
}

pub(crate) fn nice_ticks(lo: f64, hi: f64) -> Vec<f64> {
    if !(hi > lo) {
        return vec![lo];
    }
    let raw = (hi - lo) / 4.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(raw);
    let mut t = (lo / step).ceil() * step;
    let mut v = Vec::new();
    // a range of a few units in the last place: the step no longer changes `t`
    while t <= hi + 1e-9 * step && t + step > t {
        v.push(t);
        t += step;
    }
    if v.is_empty() {
        v.push(lo);
    }
    v
}

fn draw3d(painter: egui::Painter, rect: egui::Rect, data: &[[f64; 3]], labels: &[String; 3], def: &PlotDef, text: Color32) {
    if data.is_empty() {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "No finite data", egui::FontId::proportional(14.0), text);
        return;
    }
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for p in data {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    for k in 0..3 {
        if hi[k] - lo[k] < 1e-300 {
            hi[k] = lo[k] + 1.0;
        }
    }
    let norm = |p: [f64; 3]| -> [f32; 3] { std::array::from_fn(|k| (2.0 * (p[k] - lo[k]) / (hi[k] - lo[k]) - 1.0) as f32) };
    let (sy, cy, sp, cp) = (def.yaw.sin(), def.yaw.cos(), def.pitch.sin(), def.pitch.cos());
    let scale = rect.width().min(rect.height()) * 0.28 * def.zoom;
    let center = rect.center() + Vec2::new(-30.0, 10.0);
    // returns (screen position, depth: larger = farther)
    let proj = |q: [f32; 3]| -> (Pos2, f32) {
        let x1 = q[0] * cy - q[1] * sy;
        let y1 = q[0] * sy + q[1] * cy;
        let up = q[2] * cp + y1 * sp;
        let depth = y1 * cp - q[2] * sp;
        (center + Vec2::new(x1 * scale, -up * scale), depth)
    };
    let font = egui::FontId::proportional(11.0);
    let axis_col = text.gamma_multiply(0.6);

    // bounding box: draw the back faces' edges first (grid), front edges later
    let corners: Vec<[f32; 3]> = (0..8).map(|i| [if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 }]).collect();
    for i in 0..8usize {
        for b in [1usize, 2, 4] {
            let j = i | b;
            if j != i {
                let (a, _) = proj(corners[i]);
                let (c, _) = proj(corners[j]);
                painter.line_segment([a, c], Stroke::new(0.7, axis_col.gamma_multiply(0.6)));
            }
        }
    }
    let zc = |z: f64| viridis(((z - lo[2]) / (hi[2] - lo[2])) as f32);
    // grid detection
    let uniq = |k: usize| {
        let mut v: Vec<f64> = data.iter().map(|p| p[k]).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * (a.abs() + b.abs() + 1e-300));
        v
    };
    let (ux, uy) = (uniq(0), uniq(1));
    let pos = |v: &[f64], x: f64| v.iter().position(|u| (u - x).abs() <= 1e-9 * (u.abs() + x.abs() + 1e-300));
    let mut grid: Vec<Vec<Option<f64>>> = vec![vec![None; ux.len()]; uy.len()];
    let mut filled = 0;
    for p in data {
        if let (Some(i), Some(j)) = (pos(&ux, p[0]), pos(&uy, p[1])) {
            if grid[j][i].is_none() {
                filled += 1;
            }
            grid[j][i] = Some(p[2]);
        }
    }
    if ux.len() >= 2 && uy.len() >= 2 && filled == ux.len() * uy.len() {
        let mut quads: Vec<(f32, [Pos2; 4], Color32)> = Vec::new();
        for j in 0..uy.len() - 1 {
            for i in 0..ux.len() - 1 {
                let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let mut ps = [Pos2::ZERO; 4];
                let mut depth = 0.0;
                let mut zm = 0.0;
                for (n, (a, b)) in c.iter().enumerate() {
                    let z = grid[*b][*a].unwrap();
                    let (p, d) = proj(norm([ux[*a], uy[*b], z]));
                    ps[n] = p;
                    depth += d / 4.0;
                    zm += z / 4.0;
                }
                quads.push((depth, ps, zc(zm)));
            }
        }
        // painter's algorithm: far to near
        quads.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, ps, col) in quads {
            painter.add(egui::Shape::convex_polygon(ps.to_vec(), col.gamma_multiply(0.92), Stroke::new(0.5, Color32::from_black_alpha(140))));
        }
    } else {
        let mut ps: Vec<(f32, Pos2, Color32)> = data
            .iter()
            .map(|p| {
                let (s, d) = proj(norm(*p));
                (d, s, zc(p[2]))
            })
            .collect();
        ps.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, p, c) in ps {
            painter.circle(p, 4.0, c, Stroke::new(0.6, Color32::from_black_alpha(160)));
        }
    }
    // axis ticks along three edges, offset outwards from the box so that
    // labels of edges sharing a corner do not overlap
    // x and y on the nearest bottom edges, z on the left-most vertical edge
    let near = |a: [f32; 3], b: [f32; 3]| if proj(a).1 <= proj(b).1 { a } else { b };
    let ex = near([0.0, -1.0, -1.0], [0.0, 1.0, -1.0]);
    let ey = near([-1.0, 0.0, -1.0], [1.0, 0.0, -1.0]);
    let ez = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0], [1.0, 1.0, 0.0f32]].into_iter().min_by(|a, b| proj(*a).0.x.total_cmp(&proj(*b).0.x)).unwrap();
    let edges: [([f32; 3], usize); 3] = [(ex, 0), (ey, 1), (ez, 2)];
    for (base, k) in edges {
        let outward = |q: [f32; 3], f: f32| {
            let mut o = q;
            for (j, c) in o.iter_mut().enumerate() {
                if j != k {
                    *c += f * base[j];
                }
            }
            proj(o).0 - proj(q).0
        };
        for t in nice_ticks(lo[k], hi[k]) {
            let mut q = base;
            q[k] = (2.0 * (t - lo[k]) / (hi[k] - lo[k]) - 1.0) as f32;
            let (p, _) = proj(q);
            painter.line_segment([p, p + outward(q, 0.04)], Stroke::new(1.0, axis_col));
            painter.text(p + outward(q, 0.13), egui::Align2::CENTER_CENTER, fmt_num(t), font.clone(), axis_col);
        }
        let mut q = base;
        q[k] = 0.0;
        varname::paint(&painter, proj(q).0 + outward(q, 0.32), egui::Align2::CENTER_CENTER, &varname::head_segs(&labels[k]), egui::FontId::proportional(12.5), text);
    }
    // colour bar
    let bar = egui::Rect::from_min_size(egui::pos2(rect.right() - 110.0, rect.top() + 40.0), Vec2::new(14.0, rect.height() * 0.5));
    let n = 32;
    for k in 0..n {
        let t0 = k as f32 / n as f32;
        let r = egui::Rect::from_min_max(egui::pos2(bar.left(), bar.bottom() - bar.height() * (t0 + 1.0 / n as f32)), egui::pos2(bar.right(), bar.bottom() - bar.height() * t0));
        painter.rect_filled(r, 0.0, viridis(t0 + 0.5 / n as f32));
    }
    painter.text(bar.right_top() + Vec2::new(4.0, 0.0), egui::Align2::LEFT_CENTER, fmt_num(hi[2]), font.clone(), text);
    painter.text(bar.right_bottom() + Vec2::new(4.0, 0.0), egui::Align2::LEFT_CENTER, fmt_num(lo[2]), font, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{run, Request};

    /// A plot with its own style keeps it when the shared style changes,
    /// saves it with the project, and files without it read as shared.
    #[test]
    fn own_plot_style() {
        let mut st = PlotsState::default();
        let mut a = PlotDef::new("A".into(), PlotKind::XY);
        a.series.push(Series::new("x", 0));
        let mut b = a.clone();
        b.name = "B".into();
        let mut own = PlotStyle::preset(crate::plotstyle::Preset::Nature);
        own.label_scale = 1.7;
        own.line_pt = 2.5;
        b.style = Some(own.clone());
        b.restyle_all(&own);
        st.plots = vec![a, b];
        let mut shared = PlotStyle::preset(crate::plotstyle::Preset::Ieee);
        shared.label_scale = 0.6;
        shared.line_pt = 0.75;
        st.apply_style(shared.clone(), true);
        st.style.line_pt = 1.25;
        st.apply_part(StylePart::Widths);
        assert_eq!(st.plots[0].style_or(&st.style).label_scale, 0.6);
        assert_eq!(st.plots[0].series[0].width, 1.25);
        assert_eq!(st.plots[1].style_or(&st.style), &own);
        assert_eq!(st.plots[1].series[0].width, 2.5);
        let json = serde_json::to_string(&st.plots).unwrap();
        let back: Vec<PlotDef> = serde_json::from_str(&json).unwrap();
        assert!(back[0].style.is_none());
        assert_eq!(back[1].style.as_ref(), Some(&own));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(v[0].get("style").is_none(), "nothing written for a shared-style plot");
    }

    fn rankine() -> Analysis {
        run(Request {
            gen: 1,
            text: include_str!("../../../examples/rankine.dfs").into(),
            opts: dfcore::CompileOptions::default(),
            solve: true,
            solve_opts: dfcore::SolveOptions::default(),
            warm: None,
            fallback: None,
            init: Default::default(),
        })
    }

    /// A parametric plot without results says why and how to get them.
    #[test]
    fn parametric_hint_until_run() {
        let a = rankine();
        let studies = StudiesUi::default();
        let du = HashMap::new();
        let hint = |tables: &[ParamTable], def: &PlotDef| {
            let inp = PlotInputs { analysis: &a, tables, studies: &studies, display_units: &du, unit_prefs: None, script: "", cycle: None };
            parametric_hint(def, &inp)
        };
        let mut def = PlotDef::new("xy".into(), PlotKind::XY);
        assert!(hint(&[], &def).is_some_and(|h| h.contains("No parametric table")));
        let mut t = ParamTable { inputs: vec!["x".into()], outputs: vec!["y".into()], ..Default::default() };
        assert!(hint(std::slice::from_ref(&t), &def).is_some_and(|h| h.contains("no rows")));
        t.cells = vec![vec!["1".into()], vec!["2".into()]];
        assert!(hint(std::slice::from_ref(&t), &def).is_some_and(|h| h.contains("Run table")));
        t.results = vec![None, None];
        assert!(hint(std::slice::from_ref(&t), &def).is_some_and(|h| h.contains("converged")));
        t.results = vec![Some(vec![3.0]), None];
        assert_eq!(hint(std::slice::from_ref(&t), &def), None);
        // other data sources never get the hint
        def.source = Source::Arrays;
        assert_eq!(hint(&[], &def), None);
    }

    #[test]
    fn fluid_search_reads_code_only() {
        // decimal-comma script, a commented-out call, a character whose lower
        // case has another length (the Kelvin sign), a longer name
        let s = "// h = enthalpy(R134a; P=1; T=2)\n\"\u{212A}\u{212A}\u{212A}\"\nh = enthalpy(Water; P=1,5 [bar]; T=300 [K])\n";
        assert_eq!(detect_fluid(s).as_deref(), Some("Water"));
        assert_eq!(crate::components::main_fluid(s).as_deref(), Some("Water"));
        assert_eq!(detect_fluid("y = my_enthalpy(Air, 2)\nT_\u{212A} = 1\nh = enthalpy(CO2, P=1, T=2)").as_deref(), Some("CO2"));
        let st = crate::components::state_fluids("h[2] = enthalpy(Water; P=1,5; T=T[2])", &["t".into()]);
        assert_eq!(st.get(&2).map(String::as_str), Some("Water"));
    }

    #[test]
    fn ticks_of_a_range_of_round_off() {
        // two results equal but for the last digit
        assert!(nice_ticks(300.0, 300.0 + 6e-14).len() < 10);
        assert_eq!(nice_ticks(0.0, 4.0), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
    }

    /// Builds every plot kind from the Rankine example and checks the
    /// generated Python. With `DF_PY_OUT=<dir>` the scripts are written there
    /// so that they can be run with matplotlib.
    #[test]
    fn plots_and_python_export() {
        let a = rankine();
        assert!(a.solution.as_ref().is_some_and(|s| s.converged));
        let table = ParamTable::default();
        let studies = StudiesUi::default();
        let du = HashMap::new();
        let script = include_str!("../../../examples/rankine.dfs");
        let inp = PlotInputs { analysis: &a, tables: std::slice::from_ref(&table), studies: &studies, display_units: &du, unit_prefs: None, script, cycle: None };
        assert_eq!(detect_fluid(script).as_deref(), Some("Water"));
        let mut ui = PlotsUi::default();

        let mut xy = PlotDef::new("xy".into(), PlotKind::XY);
        xy.source = Source::Arrays;
        xy.x = "i".into();
        xy.series.push(Series::new("h", 0));
        // black dashed line with red square markers
        let mut hs = Series::new("h_s", 1);
        (hs.color, hs.marker_color, hs.line, hs.marker) = ([0, 0, 0], Some([255, 0, 0]), LineKind::Dashed, Marker::Square);
        xy.series.push(hs);
        let py = ui.python(&xy, &inp, &PlotStyle::default());
        assert!(py.contains("color='#000000', mfc='#ff0000', mec='#ff0000'"), "{py}");
        assert!(py.contains("ax.set_ylabel(tex(\"h h_s [kJ/kg]\"))"), "{py}");
        let cols = columns(Source::Arrays, 0, &inp);
        let h = find(&cols, "h").unwrap();
        assert_eq!(h.unit, "kJ/kg");
        assert!((h.values[2] - 3450.4).abs() < 0.5, "h[3] = {}", h.values[2]);

        let mut ts = PlotDef::new("ts".into(), PlotKind::Property);
        ts.fluid = "Water".into();
        ts.map = auto_map(&inp);
        assert_eq!(ts.map.p, "p");
        let d = compute_property(&ts, &inp);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        assert_eq!(d.states.len(), 4);
        assert_eq!(d.isobars.len(), 2);
        assert_eq!(d.paths.len(), 1);
        // T-s in engineering units: T3 = 550 C, s3 = 6.52 kJ/kg-K
        let s3 = d.states.iter().find(|s| s.0 == 3).unwrap().1;
        assert!((s3[1] - 550.0).abs() < 1e-6 && (s3[0] - 6.523).abs() < 1e-2, "{s3:?}");
        let c = d.critical.unwrap();
        assert!((c[1] - 373.946).abs() < 0.05, "critical {c:?}");

        // computed processes: pump and turbine with the model's efficiencies,
        // boiler and condenser along their isobars
        let mut tp = ts.clone();
        tp.processes = true;
        let d = compute_property(&tp, &inp);
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let labels: Vec<&str> = d.process_labels.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(labels, ["1-2 compression, eta_s = 0.850", "2-3 heating", "3-4 expansion, eta_s = 0.880", "4-1 cooling"]);
        assert!(d.paths[0].len() > 200);
        // the boiler path is the isobar: T rises monotonically from T2 to 550 C
        let s2 = d.states.iter().find(|s| s.0 == 2).unwrap().1;
        let boiler: Vec<&[f64; 2]> = d.paths[0].iter().filter(|p| p[0] >= s2[0] - 1e-9 && p[0] <= s3[0] + 1e-9 && p[1] >= s2[1] - 1e-6).collect();
        assert!(boiler.windows(2).all(|w| w[1][1] >= w[0][1] - 1e-6));

        let mut ph = ts.clone();
        ph.name = "ph".into();
        ph.diagram = Diagram::Ph;
        (ph.log_x, ph.log_y) = Diagram::Ph.default_log();

        for dg in [Diagram::Pv, Diagram::Hs, Diagram::Th] {
            let mut d2 = ts.clone();
            d2.diagram = dg;
            let r = compute_property(&d2, &inp);
            assert!(r.warnings.is_empty() && r.states.len() == 4 && r.liquid.len() > 50, "{dg:?}: {:?}", r.warnings);
        }

        let mut s3d = PlotDef::new("surface".into(), PlotKind::Surface);
        s3d.source = Source::Arrays;
        s3d.x = "s".into();
        s3d.y3 = "h".into();
        s3d.z3 = "T".into();

        for def in [&xy, &ts, &ph, &s3d] {
            let py = ui.python(def, &inp, &PlotStyle::default());
            assert!(py.contains("plt.show()") && !py.contains("NaN"), "{py}");
            if let Ok(dir) = std::env::var("DF_PY_OUT") {
                std::fs::write(format!("{dir}/{}.py", def.name), py).unwrap();
            }
        }
    }
}

#[cfg(test)]
mod moved_tests {
    use super::*;
    use crate::figplot::{PlotSpec, TextSpec};
    use crate::plotstyle::LegendLoc;

    /// A label moved by hand sits centred where it was put; the others keep
    /// their automatic place and get a key to be moved by.
    #[test]
    fn moved_labels_and_legend() {
        let text = |x: f64| TextSpec { at: [x, 1.0], text: "a".into(), color: None, above: true, bold: false, rel: 1.0, pin: None };
        let mut spec = PlotSpec { texts: vec![text(1.0), text(2.0)], ..Default::default() };
        spec.movable.push((1, "named".into()));
        let mut def = PlotDef::new("p".into(), PlotKind::XY);
        assert!(!def.labels_moved());
        def.text_at.insert("named".into(), [5.0, 6.0]);
        def.legend_at = Some([0.25, 0.75]);
        assert!(def.labels_moved());
        apply_moved(&mut spec, &def);
        assert_eq!(spec.legend_at, Some([0.25, 0.75]));
        assert!(spec.movable.contains(&(0, "t0".into())));
        assert!(spec.texts[0].pin.is_none() && spec.texts[0].at == [1.0, 1.0]);
        assert_eq!(spec.texts[1].at, [5.0, 6.0]);
        assert!(spec.texts[1].pin.is_some_and(|p| p.v == 0 && p.align == crate::figure::HAlign::Center));
        // the legend keeps its dragged place; the labels go back
        def.reset_labels();
        assert!(!def.labels_moved() && def.legend_at.is_some());
        // nothing moved: nothing extra in the project file
        def.legend_at = None;
        let j = serde_json::to_string(&def).unwrap();
        assert!(!j.contains("text_at") && !j.contains("legend_at"), "{j}");
    }

    /// Locks are saved with the plot (nothing when open), and a style
    /// applied to every plot leaves what is locked as it is.
    #[test]
    fn locked_plots_keep_their_look() {
        let mut a = PlotDef::new("a".into(), PlotKind::XY);
        a.series = vec![Series::new("y", 0)];
        a.legend_at = Some([0.2, 0.3]);
        let j = serde_json::to_string(&a).unwrap();
        assert!(!j.contains("\"lock\""), "{j}");
        let mut b = a.clone();
        b.name = "b".into();
        b.lock = PlotLock::ALL;
        let j = serde_json::to_string(&b).unwrap();
        let back: PlotDef = serde_json::from_str(&j).unwrap();
        assert!(back.lock.is_all());
        let mut c = a.clone();
        c.name = "c".into();
        c.lock.labels = true;
        let mut st = PlotsState { plots: vec![a, b, c], ..Default::default() };
        let before: Vec<_> = st.plots.iter().map(|p| p.series[0].color).collect();
        let mut style = PlotStyle::preset(crate::plotstyle::Preset::Classic);
        style.grid = !st.plots[0].grid;
        assert_ne!(before[1], style.color(0));
        st.apply_style(style.clone(), true);
        st.apply_part(StylePart::LegendPlace);
        // open: restyled, legend back at the style's place
        assert_eq!(st.plots[0].series[0].color, style.color(0));
        assert_eq!(st.plots[0].grid, style.grid);
        assert!(st.plots[0].legend_at.is_none());
        // all locked: series, grid and the dragged legend kept
        assert_eq!(st.plots[1].series[0].color, before[1]);
        assert_ne!(st.plots[1].grid, style.grid);
        assert_eq!(st.plots[1].legend_at, Some([0.2, 0.3]));
        // labels locked only: restyled, the dragged legend kept
        assert_eq!(st.plots[2].series[0].color, style.color(0));
        assert_eq!(st.plots[2].legend_at, Some([0.2, 0.3]));
    }

    #[test]
    fn legend_presets() {
        let b = [0.0, 0.0, 100.0, 50.0];
        let at = |l: LegendLoc| l.place(b, 20.0, 10.0, 2.0);
        assert_eq!(at(LegendLoc::UpperLeft), Some([2.0, 2.0]));
        assert_eq!(at(LegendLoc::UpperCenter), Some([40.0, 2.0]));
        assert_eq!(at(LegendLoc::CenterRight), Some([78.0, 20.0]));
        assert_eq!(at(LegendLoc::LowerCenter), Some([40.0, 38.0]));
        assert_eq!(at(LegendLoc::Best), None);
        assert_eq!(at(LegendLoc::Outside), None);
    }

    /// Scripts put the legend where the figure has it, at its size.
    #[test]
    fn python_legend() {
        let mut st = PlotStyle { legend_loc: LegendLoc::Best, ..Default::default() };
        assert_eq!(py_legend(&st, None, "", false), "ax.legend()\n");
        st.legend_loc = LegendLoc::LowerCenter;
        assert_eq!(py_legend(&st, None, "h, l", false), "ax.legend(h, l, loc='lower center')\n");
        assert_eq!(py_legend(&st, Some([0.1, 0.25]), "", false), "ax.legend(loc='upper left', bbox_to_anchor=(0.1000, 0.7500), borderaxespad=0)\n");
        st.legend_loc = LegendLoc::Outside;
        assert!(py_legend(&st, None, "", false).contains("bbox_to_anchor=(1.0200, 1.0000)"));
        assert!(py_legend(&st, None, "", true).contains("loc='center left', bbox_to_anchor=(1.0, 0.5)"));
        st.legend_scale = 1.5;
        let s = py_legend(&st, None, "", false);
        assert!(s.starts_with("from matplotlib.font_manager import FontProperties\n") && s.contains("get_size_in_points() * 1.5)"), "{s}");
        assert_eq!(py_size(8.0, 1.25), "10");
        assert_eq!(py_size(0.85, 1.0), "0.85");
    }
}

#[cfg(test)]
mod y2_tests {
    use super::*;

    #[test]
    fn point_lists() {
        assert_eq!(parse_points("1, 3, 5-7", 10), vec![0, 2, 4, 5, 6]);
        assert_eq!(parse_points("8-6; 2 2 x 40", 9), vec![1, 5, 6, 7]);
        assert!(parse_points("", 5).is_empty());
    }

    #[test]
    fn axis_labels() {
        let c = |n: &str, u: &str| Column { name: n.into(), unit: u.into(), values: Vec::new() };
        let (w, q, eta) = (c("W_net", "kW"), c("Q_in", "kW"), c("eta_th", "-"));
        assert_eq!(axis_label(&[]), "");
        assert_eq!(axis_label(&[&w]), "W_net [kW]");
        assert_eq!(axis_label(&[&w, &q]), "W_net Q_in [kW]");
        assert_eq!(axis_label(&[&eta, &w]), "eta_th [-] W_net [kW]");
        assert_eq!(axis_label(&[&eta, &c("x", "")]), "eta_th x");
    }

    /// Series written before separate marker colours use the line colour.
    #[test]
    fn old_series_marker_colour() {
        let s: Series = serde_json::from_str(r#"{"y":"h","label":"","color":[1,2,3],"width":1.0,"line":"Solid","marker":"Circle","size":3.0}"#).unwrap();
        assert_eq!(s.marker_color, None);
        assert_eq!(s.marker_rgb(), [1, 2, 3]);
    }

    #[test]
    fn secondary_axis_map() {
        // power 0..1200 kW on the left, efficiency 0.31..0.42 on the right
        let (a, b) = y2_map(Some((0.0, 1200.0)), (0.31, 0.42));
        let f = |y: f64| a + b * y;
        // the secondary data lie inside the primary frame
        assert!(f(0.31) >= -1e-9 && f(0.42) <= 1400.0 + 1e-9, "{} {}", f(0.31), f(0.42));
        // primary grid lines (multiples of 200) fall on round secondary values
        for k in 0..=7 {
            let s = (200.0 * k as f64 - a) / b;
            let r = (s * 100.0).round() / 100.0;
            assert!((s - r).abs() < 1e-9, "{s}");
        }
        assert_eq!(nice_step(0.03), 0.05);
        assert_eq!(nice_step(200.0), 200.0);
        // constant secondary series and missing primary do not blow up
        let (a, b) = y2_map(Some((0.0, 10.0)), (0.5, 0.5));
        assert!(a.is_finite() && b.is_finite() && b > 0.0);
        assert_eq!(y2_map(None, (0.0, 1.0)), (0.0, 1.0));
    }
}

/// A series for the hover read-out: name, colour and points in plot
/// coordinates.
pub type HoverSeries<'a> = (String, Color32, &'a [[f64; 2]]);

/// Values of every series at the hovered x (plot coordinates). The x snaps
/// to a computed point when the pointer is near one: first to a key point
/// (`keys`, e.g. state points) or a series end within 10 px, otherwise to
/// any vertex within 6 px; between vertices the value is interpolated on the
/// segment that spans x. Draws a vertical guide and a marker on each series.
/// Returns (x, snapped, [(name, colour, y)]).
pub fn hover_readout(pu: &mut PlotUi, series: &[HoverSeries], keys: &[f64]) -> Option<(f64, bool, Vec<(String, Color32, f64)>)> {
    if !pu.response().contains_pointer() {
        return None;
    }
    let p = pu.pointer_coordinate()?;
    let b = pu.plot_bounds();
    let (x0, x1) = (b.min()[0].min(b.max()[0]), b.min()[0].max(b.max()[0]));
    if !(p.x >= x0 && p.x <= x1) {
        return None;
    }
    let px = pu.transform().dpos_dvalue_x().abs().max(1e-12);
    let near = |cands: &mut dyn Iterator<Item = f64>, lim: f64| -> Option<f64> {
        cands.filter(|c| c.is_finite() && ((c - p.x).abs() * px) <= lim).min_by(|a, c| (a - p.x).abs().total_cmp(&(c - p.x).abs()))
    };
    let ends = series.iter().filter(|s| !s.0.is_empty()).flat_map(|s| s.2.first().into_iter().chain(s.2.last()).map(|q| q[0]));
    let snap = near(&mut keys.iter().copied().chain(ends), 10.0).or_else(|| near(&mut series.iter().filter(|s| !s.0.is_empty()).flat_map(|s| s.2.iter().map(|q| q[0])), 6.0));
    let x = snap.unwrap_or(p.x);
    let tol = 6.0 / px;
    let mut rows = Vec::new();
    let mut marks = Vec::new();
    for (name, col, pts) in series {
        if name.is_empty() || pts.is_empty() {
            continue;
        }
        // every crossing of the vertical line x (a closed cycle has two)
        let mut ys: Vec<f64> = Vec::new();
        let mut push = |y: f64, span: f64| {
            if y.is_finite() && !ys.iter().any(|v| (v - y).abs() <= 1e-6 * span.max(y.abs()).max(1e-12)) {
                ys.push(y);
            }
        };
        for (k, w) in pts.windows(2).enumerate() {
            let (a, c) = (w[0], w[1]);
            let span = (c[1] - a[1]).abs();
            if a[0] == x {
                push(a[1], span);
            }
            if k + 2 == pts.len() && c[0] == x {
                push(c[1], span);
            }
            if (a[0] - x) * (c[0] - x) < 0.0 {
                push(a[1] + (c[1] - a[1]) * (x - a[0]) / (c[0] - a[0]), span);
            }
        }
        if pts.len() == 1 && pts[0][0] == x {
            push(pts[0][1], 0.0);
        }
        if ys.is_empty() {
            if let Some(q) = pts.iter().filter(|q| (q[0] - x).abs() <= tol).min_by(|a, c| (a[0] - x).abs().total_cmp(&(c[0] - x).abs())) {
                ys.push(q[1]);
            }
        }
        ys.sort_by(|a, b| b.total_cmp(a));
        let n = ys.len();
        for (k, y) in ys.into_iter().enumerate().take(4) {
            rows.push((if n > 1 { format!("{name} ({})", k + 1) } else { name.clone() }, *col, y));
            marks.push(([x, y], *col));
        }
    }
    if rows.is_empty() {
        return None;
    }
    let snapped = snap.is_some();
    pu.vline(VLine::new("", x).color(Color32::from_gray(140)).width(if snapped { 1.2 } else { 0.8 }).style(LineStyle::dashed_dense()));
    for (m, c) in marks {
        pu.points(Points::new("", vec![m]).radius(if snapped { 5.0 } else { 4.0 }).color(c).filled(true));
    }
    Some((x, snapped, rows))
}

/// Legend of an x-y plot with typeset names, in the top-right corner of the
/// plot frame like egui_plot's; returns the series clicked (to hide or show).
/// Grid colour and opacity of the plot style on screen (egui_plot's own
/// grid colour when the style keeps the default).
fn screen_style<'a>(ui: &egui::Ui, plot: Plot<'a>, style: &PlotStyle) -> Plot<'a> {
    if style.grid_color.is_none() && style.grid_alpha >= 1.0 {
        return plot;
    }
    let base = style.grid_color.map(|c| c32(style.show(c))).unwrap_or_else(|| ui.visuals().text_color());
    plot.grid_color(base.gamma_multiply(style.grid_alpha.clamp(0.0, 1.0)))
}

/// A label on a plot on screen, at a point in plot coordinates (after the
/// log transform).
struct ScreenLabel {
    /// Key of the label in [`PlotDef::text_at`] (where it was dragged).
    key: String,
    at: [f64; 2],
    text: String,
    color: Color32,
    small: bool,
    /// Pixels around the point to keep free (its marker).
    clear: f32,
    above: bool,
}

/// What on-screen labels should avoid, in plot coordinates.
#[derive(Default)]
struct ScreenScene {
    curves: Vec<Vec<[f64; 2]>>,
    /// Markers: point and radius in pixels.
    dots: Vec<([f64; 2], f32)>,
    /// The legend, in screen coordinates.
    legend: Option<egui::Rect>,
}

/// Draw labels over a plot, placed as in the exported figures
/// ([`crate::labels`]): clear of each other, the frame, the legend,
/// markers and curves, with leader lines and boxes as the style asks. A
/// label dragged before (in `moved`, data units) sits centred where it was
/// put; with `drag`, every label can be dragged (plot `id`, log axes
/// `logs`).
#[allow(clippy::too_many_arguments)]
fn draw_labels(
    ui: &egui::Ui,
    t: &egui_plot::PlotTransform,
    style: &PlotStyle,
    labels: &[ScreenLabel],
    scene: &ScreenScene,
    id: &str,
    moved: &std::collections::BTreeMap<String, [f64; 2]>,
    logs: (bool, bool),
    drag: bool,
) {
    if labels.is_empty() {
        return;
    }
    let frame = *t.frame();
    let painter = ui.painter_at(frame);
    let scr = |p: [f64; 2]| {
        let q = t.position_from_point(&PlotPoint::new(p[0], p[1]));
        [q.x, q.y]
    };
    let lg = |v: f64, log: bool| if log { v.log10() } else { v };
    let bp = if style.label_boxes { 3.0 } else { 0.0 };
    let scale = style.label_scale.clamp(0.3, 4.0);
    let mut items = Vec::new();
    // labels put by hand: (rect, shape, colour, key)
    let mut fixed = Vec::new();
    for l in labels {
        let mut font = if l.small { egui::TextStyle::Small } else { egui::TextStyle::Body }.resolve(ui.style());
        font.size *= scale;
        let g = varname::shape(&painter, &varname::label_segs(&l.text), &font, l.color);
        if let Some(m) = moved.get(&l.key).filter(|m| m.iter().all(|v| v.is_finite())) {
            let c = scr([lg(m[0], logs.0), lg(m[1], logs.1)]);
            let r = egui::Rect::from_center_size(Pos2::new(c[0], c[1]), g.size + Vec2::splat(2.0 * bp));
            if r.center().x.is_finite() && r.center().y.is_finite() {
                fixed.push((r, g, l.color, l.key.as_str()));
            }
            continue;
        }
        let a = scr(l.at);
        if !frame.contains(Pos2::new(a[0], a[1])) {
            continue;
        }
        let lab = crate::labels::Label { anchor: a, w: g.size.x + 2.0 * bp, h: g.size.y + 2.0 * bp, clear: l.clear, above: l.above };
        items.push((lab, g, l.color, l.key.as_str()));
    }
    let mut sc = crate::labels::Scene { bounds: [frame.min.x + 2.0, frame.min.y + 2.0, frame.max.x - 2.0, frame.max.y - 2.0], ..Default::default() };
    if let Some(r) = scene.legend {
        sc.boxes.push([r.min.x, r.min.y, r.max.x, r.max.y]);
    }
    for (r, ..) in &fixed {
        sc.boxes.push([r.min.x, r.min.y, r.max.x, r.max.y]);
    }
    for c in &scene.curves {
        let p: Vec<[f32; 2]> = c.iter().map(|p| scr(*p)).collect();
        crate::labels::add_path(&mut sc.segs, &p, 5.0);
    }
    for (p, r) in &scene.dots {
        sc.dots.push((scr(*p), *r));
    }
    let labs: Vec<crate::labels::Label> = items.iter().map(|i| i.0.clone()).collect();
    let spots = crate::labels::place(&labs, &sc);
    let v = ui.visuals();
    let mut drawn = Vec::new();
    for ((lab, g, color, key), sp) in items.into_iter().zip(spots) {
        let r = egui::Rect::from_min_max(Pos2::new(sp.rect[0], sp.rect[1]), Pos2::new(sp.rect[2], sp.rect[3]));
        if sp.moved && style.label_leaders {
            let (a, z) = crate::labels::leader(&lab, sp.rect);
            painter.line_segment([Pos2::new(a[0], a[1]), Pos2::new(z[0], z[1])], Stroke::new(0.8, color));
        }
        drawn.push((r, g, color, key));
    }
    drawn.extend(fixed);
    for (r, g, color, key) in drawn {
        if style.label_boxes {
            painter.rect(r, 2.0, v.extreme_bg_color, Stroke::new(0.6, v.weak_text_color()), egui::StrokeKind::Inside);
        }
        g.paint(&painter, r.min + Vec2::splat(bp), color);
        if drag {
            crate::chartview::drag_text(ui, id, key, r, t, logs.0, logs.1);
        }
    }
}

/// Key of the label of point `i` of series `k` of an x-y plot.
fn point_key(k: usize, i: usize) -> String {
    format!("p{k}:{i}")
}

/// Font of the legend of an x-y plot (the style's legend size).
fn legend_font(ui: &egui::Ui, style: &PlotStyle) -> egui::FontId {
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    font.size *= style.legend_scale.clamp(0.3, 4.0);
    font
}

/// Box of the typeset legend drawn by [`legend`]: where the style puts it
/// or where it was dragged (`at`).
fn own_legend_rect(ui: &egui::Ui, frame: egui::Rect, names: &[String], style: &PlotStyle, at: Option<[f64; 2]>) -> Option<egui::Rect> {
    if names.is_empty() {
        return None;
    }
    let font = legend_font(ui, style);
    let painter = ui.painter_at(frame);
    let shaped: Vec<varname::Shaped> = names.iter().map(|n| varname::shape(&painter, &varname::label_segs(n), &font, Color32::PLACEHOLDER)).collect();
    let icon = font.size;
    let (pad, gap) = (6.0, 4.0);
    let rh = shaped.iter().map(|s| s.size.y).fold(icon, f32::max);
    let w = shaped.iter().map(|s| s.size.x).fold(0.0, f32::max) + icon + gap + 2.0 * pad;
    let h = rh * names.len() as f32 + 2.0 * pad;
    Some(egui::Rect::from_min_size(crate::chartview::legend_corner(frame, at, style.legend_loc, w, h), egui::vec2(w, h)))
}

fn legend(
    ui: &mut egui::Ui,
    frame: egui::Rect,
    entries: &[(String, &Series)],
    hidden: &std::collections::HashSet<String>,
    style: &PlotStyle,
    at: Option<[f64; 2]>,
) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let font = legend_font(ui, style);
    let painter = ui.painter_at(frame);
    let shaped: Vec<varname::Shaped> = entries.iter().map(|(n, _)| varname::shape(&painter, &varname::label_segs(n), &font, Color32::PLACEHOLDER)).collect();
    let icon = font.size;
    let (pad, gap) = (6.0, 4.0);
    let rh = shaped.iter().map(|s| s.size.y).fold(icon, f32::max);
    let w = shaped.iter().map(|s| s.size.x).fold(0.0, f32::max) + icon + gap + 2.0 * pad;
    let names: Vec<String> = entries.iter().map(|e| e.0.clone()).collect();
    let bx = own_legend_rect(ui, frame, &names, style, at)?;
    let v = ui.visuals();
    painter.rect(bx, 4.0, v.extreme_bg_color.gamma_multiply(0.8), egui::Stroke::new(1.0, v.weak_text_color().gamma_multiply(0.5)), egui::StrokeKind::Inside);
    let mut clicked = None;
    for (i, ((name, s), sh)) in entries.iter().zip(&shaped).enumerate() {
        let row = egui::Rect::from_min_size(egui::Pos2::new(bx.min.x + pad, bx.min.y + pad + rh * i as f32), egui::vec2(w - 2.0 * pad, rh));
        let resp = ui.interact(row, ui.scope_id().with(("legend_entry", name.as_str())), egui::Sense::click());
        let off = hidden.contains(name);
        let tc = if resp.hovered() { v.strong_text_color() } else { v.text_color() };
        let (tc, kc) = if off { (v.weak_text_color(), v.weak_text_color()) } else { (tc, s.key32()) };
        let c = egui::Pos2::new(row.min.x + icon / 2.0, row.center().y);
        if off {
            painter.circle_stroke(c, icon * 0.3, egui::Stroke::new(1.0, kc));
        } else {
            painter.circle_filled(c, icon * 0.3, kc);
        }
        sh.paint(&painter, egui::Pos2::new(row.min.x + icon + gap, row.center().y - sh.size.y / 2.0), tc);
        if resp.clicked() {
            clicked = Some(name.clone());
        }
    }
    clicked
}

/// Tooltip for a hover read-out; `fx`/`fy` format x and a series value.
pub fn hover_tooltip(resp: egui::Response, x: String, rows: &[(String, Color32, String)]) {
    resp.on_hover_ui_at_pointer(|ui| {
        let sc = ui.visuals().strong_text_color();
        varname::line_label(ui, &varname::line_segs(&x), RichText::new(&x).strong(), Some(sc));
        egui::Grid::new("hover_rows").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            for (n, c, v) in rows {
                varname::line_label(ui, &varname::head_segs(n), RichText::new(n).color(*c), Some(*c));
                ui.label(RichText::new(v).monospace());
                ui.end_row();
            }
        });
    });
}

#[cfg(test)]
mod log_axis_tests {
    use super::*;

    fn input(lo: f64, hi: f64) -> egui_plot::GridInput {
        egui_plot::GridInput { bounds: (lo, hi), base_step_size: 0.001 }
    }

    #[test]
    fn decades_and_crowding_minor_lines() {
        // 0.1 .. 100: decades at -1, 0, 1, 2 and 2..9 in between
        let g = log_grid(input(-1.0, 2.0));
        let majors: Vec<f64> = g.iter().filter(|m| m.step_size >= 1.0).map(|m| m.value).collect();
        assert_eq!(majors, vec![-1.0, 0.0, 1.0, 2.0]);
        let mut minors: Vec<f64> = g.iter().filter(|m| m.step_size < 1.0 && m.value > 0.0 && m.value < 1.0).map(|m| 10f64.powf(m.value)).collect();
        minors.sort_by(f64::total_cmp);
        assert_eq!(minors.len(), 8);
        for (k, v) in minors.iter().enumerate() {
            assert!((v - (k + 2) as f64).abs() < 1e-9);
        }
        // gaps shrink towards the next decade (log paper)
        let pos: Vec<f64> = minors.iter().map(|v| v.log10()).collect();
        assert!(pos.windows(3).all(|w| w[2] - w[1] < w[1] - w[0]));
        // labels: decades only over three decades
        let f = axis_fmt(true);
        let r = -1.0..=2.0;
        assert_eq!(f(GridMark { value: 1.0, step_size: 1.0 }, &r), "10");
        assert_eq!(f(GridMark { value: 3f64.log10(), step_size: 0.1 }, &r), "");
        // zoomed in: finer lines and every label
        let g = log_grid(input(0.0, 0.5));
        assert!(g.iter().any(|m| m.step_size == 0.01));
        assert_eq!(f(GridMark { value: 2f64.log10(), step_size: 0.1 }, &(0.0..=0.5)), "2");
    }
}
