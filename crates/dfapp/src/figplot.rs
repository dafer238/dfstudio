//! Layout of a 2D plot as a [`Figure`]: axes, ticks, tick labels, grid,
//! series, annotations and legend, drawn with a [`PlotStyle`]. The same
//! layout serves XY plots, property diagrams and the component charts.
//!
//! Ticks follow matplotlib's `MaxNLocator` (Hunter, 2007): the step is the
//! smallest of 1, 2, 2.5, 5 and 10 times a power of ten that needs no more
//! than a number of intervals set by the axis length and the font size;
//! minor ticks divide a step in five (four for steps of 2). Axis limits get
//! 5 % margins, as matplotlib's `axes.xmargin`.

use crate::figure::{Figure, HAlign, Rgb, Stroke};
use crate::plots::{LineKind, Marker};
use crate::plotstyle::{LegendLoc, PlotStyle};
use crate::varname::Seg;

/// A piece of a label: a variable name (typeset), text, or a unit.
#[derive(Clone, Debug, PartialEq)]
pub enum Lbl {
    Name(String),
    Text(String),
    Unit(String),
}

pub fn segs(v: &[Lbl]) -> Vec<Seg<'_>> {
    v.iter()
        .map(|l| match l {
            Lbl::Name(s) => Seg::Name(s),
            Lbl::Text(s) => Seg::Text(s),
            Lbl::Unit(s) => Seg::Unit(s),
        })
        .collect()
}

pub fn owned(v: &[Seg]) -> Vec<Lbl> {
    v.iter()
        .map(|s| match s {
            Seg::Name(t) => Lbl::Name(t.to_string()),
            Seg::Text(t) => Lbl::Text(t.to_string()),
            Seg::Unit(t) => Lbl::Unit(t.to_string()),
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct SeriesSpec {
    pub label: Vec<Lbl>,
    pub pts: Vec<[f64; 2]>,
    pub color: Rgb,
    pub width: f32,
    pub line: LineKind,
    pub marker: Marker,
    pub marker_color: Rgb,
    pub size: f32,
    /// Opacity of the line and the markers (1: opaque).
    pub alpha: f32,
    pub y2: bool,
    /// Listed in the legend.
    pub legend: bool,
    /// Data labels: (index of the point, text).
    pub point_labels: Vec<(usize, String)>,
    /// Colour of each marker (colour-coded scatter); empty: `marker_color`.
    pub point_colors: Vec<Rgb>,
    /// Hover text of each point on screen; empty: the coordinates.
    pub tips: Vec<String>,
}

impl SeriesSpec {
    pub fn line(pts: Vec<[f64; 2]>, color: Rgb, width: f32) -> Self {
        SeriesSpec {
            label: Vec::new(),
            pts,
            color,
            width,
            line: LineKind::Solid,
            marker: Marker::None,
            marker_color: color,
            size: 0.0,
            alpha: 1.0,
            y2: false,
            legend: false,
            point_labels: Vec::new(),
            point_colors: Vec::new(),
            tips: Vec::new(),
        }
    }
}

/// A filled polygon in data coordinates (bars, slices, contour bands,
/// Sankey flows, shaded regions).
#[derive(Clone, Debug, Default)]
pub struct PatchSpec {
    pub pts: Vec<[f64; 2]>,
    pub fill: Option<Rgb>,
    /// Opacity of the fill (1: opaque).
    pub alpha: f32,
    /// Outline: width (pt) and colour.
    pub stroke: Option<(f32, Rgb)>,
    /// Legend entry (empty: none).
    pub label: Vec<Lbl>,
    /// Hover text on screen.
    pub tip: String,
}

impl PatchSpec {
    pub fn filled(pts: Vec<[f64; 2]>, fill: Rgb) -> Self {
        PatchSpec { pts, fill: Some(fill), alpha: 1.0, ..Default::default() }
    }
    /// Axis-aligned rectangle between two corners.
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64, fill: Rgb) -> Self {
        PatchSpec::filled(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]], fill)
    }
}

/// Colour scale next to the plot.
#[derive(Clone, Debug)]
pub struct ColorbarSpec {
    pub cmap: crate::cmap::Cmap,
    pub reverse: bool,
    pub lo: f64,
    pub hi: f64,
    pub label: Vec<Lbl>,
    /// Edges of discrete bands (filled contours); empty: continuous.
    pub levels: Vec<f64>,
}

impl ColorbarSpec {
    pub fn color(&self, v: f64) -> Rgb {
        let t = if self.hi > self.lo { (v - self.lo) / (self.hi - self.lo) } else { 0.5 };
        self.cmap.at(t, self.reverse)
    }
}

/// How a text that is not placed automatically sits on its point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub align: HAlign,
    /// Vertical: -1 the text above the point, 0 centred on it, 1 below.
    pub v: i8,
}

/// A text at a data point.
#[derive(Clone, Debug)]
pub struct TextSpec {
    pub at: [f64; 2],
    pub text: String,
    /// `None`: the text colour of the style.
    pub color: Option<Rgb>,
    /// Above-right of the point (else below-right).
    pub above: bool,
    pub bold: bool,
    /// Size relative to the font size.
    pub rel: f32,
    /// Drawn exactly at the point, aligned so (else placed clear of the
    /// rest, near the point).
    pub pin: Option<Pin>,
}

impl TextSpec {
    /// A text drawn at a point, aligned as given.
    pub fn pinned(at: [f64; 2], text: impl Into<String>, align: HAlign, v: i8, rel: f32) -> Self {
        TextSpec { at, text: text.into(), color: None, above: true, bold: false, rel, pin: Some(Pin { align, v }) }
    }
}

#[derive(Clone, Debug)]
pub struct VLineSpec {
    pub x: f64,
    /// Annotation at data height `y`.
    pub y: f64,
    pub label: String,
    pub color: Rgb,
}

#[derive(Clone, Debug, Default)]
pub struct PlotSpec {
    pub title: String,
    pub x_label: Vec<Lbl>,
    pub y_label: Vec<Lbl>,
    pub y2_label: Vec<Lbl>,
    pub log_x: bool,
    pub log_y: bool,
    pub series: Vec<SeriesSpec>,
    pub texts: Vec<TextSpec>,
    pub vlines: Vec<VLineSpec>,
    /// Bar chart: (category, value, colour).
    pub bars: Vec<(String, f64, Rgb)>,
    pub legend: bool,
    pub grid: bool,
    /// Visible region (x0, x1, y0, y1) in data units; `None`: all the data.
    pub view: Option<[f64; 4]>,
    /// Visible range of the secondary axis with `view`.
    pub view_y2: Option<[f64; 2]>,
    /// Axis limits set by hand (x min, x max, y min, y max, y2 min, y2 max),
    /// in data units; each `None` keeps the automatic (or zoomed) value.
    pub limits: [Option<f64>; 6],
    /// Major tick steps set by hand (x, y, y2); `None`: automatic.
    pub steps: [Option<f64>; 3],
    /// Filled polygons, drawn under the series.
    pub patches: Vec<PatchSpec>,
    /// Categorical axes: the ticks are these labels at these positions.
    pub x_cats: Vec<(f64, String)>,
    pub y_cats: Vec<(f64, String)>,
    pub colorbar: Option<ColorbarSpec>,
    /// No axes: the drawing alone at equal scales (pie, Sankey).
    pub frameless: bool,
    /// Axes (x, y) whose range stops at zero when the data start or end
    /// there (bars, histograms), as matplotlib's sticky edges.
    pub sticky: [bool; 2],
    /// Messages about the data (points that could not be computed...),
    /// shown above the chart in the app and never exported.
    pub notes: Vec<String>,
    /// Texts that can be dragged on screen: (index in `texts`, key given
    /// back with the new position by [`crate::chartview::take_moved`]).
    pub movable: Vec<(usize, String)>,
    /// Legend moved by hand: its top-left corner as fractions of the axes
    /// frame (x from the left, y from the top); `None`: the style's place.
    pub legend_at: Option<[f64; 2]>,
}

/// Apply hand-set limits to a range (in the axis' own scale); a pair that
/// leaves no positive span is ignored.
fn limit(r: Option<(f64, f64)>, lo: Option<f64>, hi: Option<f64>, log: bool) -> Option<(f64, f64)> {
    let lo = lo.map(|v| tx(v, log)).filter(|v| v.is_finite());
    let hi = hi.map(|v| tx(v, log)).filter(|v| v.is_finite());
    let base = r.unwrap_or((0.0, 1.0));
    let (a, b) = (lo.unwrap_or(base.0), hi.unwrap_or(base.1));
    if b > a {
        Some((a, b))
    } else if lo.is_some() && hi.is_some() {
        r
    } else {
        // one side set past the other automatic end: keep a span of the old width
        let span = (base.1 - base.0).abs().max(1e-12);
        match (lo, hi) {
            (Some(a), None) => Some((a, a + span)),
            (None, Some(b)) => Some((b - span, b)),
            _ => r,
        }
    }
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

/// Range of values with 5 % margins (in the axis' own scale).
fn range(vals: impl Iterator<Item = f64>, log: bool) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in vals.map(|v| tx(v, log)).filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if !lo.is_finite() {
        return None;
    }
    if hi - lo < 1e-12 * lo.abs().max(1.0) {
        let d = if lo == 0.0 { 1.0 } else { 0.05 * lo.abs() };
        return Some((lo - d, hi + d));
    }
    let m = 0.05 * (hi - lo);
    Some((lo - m, hi + m))
}

/// A tick label as pieces (text, rise, relative size).
type Pieces = Vec<(String, f32, f32)>;

struct Axis {
    lo: f64,
    hi: f64,
    major: Vec<f64>,
    minor: Vec<f64>,
    labels: Vec<Pieces>,
    /// Common factor ×10ⁿ of the labels.
    offset: Option<Pieces>,
}

fn num(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let s = if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { s.trim_start_matches('-').to_string() } else { s };
    s.replace('-', "\u{2212}")
}

/// Decimals that show every multiple of `step` exactly.
fn decimals(step: f64) -> usize {
    for d in 0..10 {
        let k = step * 10f64.powi(d);
        if (k - k.round()).abs() < 1e-6 * k.abs().max(1.0) {
            return d as usize;
        }
    }
    10
}

fn pow10(n: i32) -> Pieces {
    vec![("10".into(), 0.0, 1.0), (n.to_string().replace('-', "\u{2212}"), 0.42, 0.72)]
}

fn linear_axis(lo: f64, hi: f64, nbins: usize, minor_on: bool) -> Axis {
    let span = hi - lo;
    let raw = span / nbins.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let mut step = 10.0 * mag;
    let mut ndiv = 5;
    for (m, nd) in [(1.0, 5), (2.0, 4), (2.5, 5), (5.0, 5), (10.0, 5)] {
        let s = m * mag;
        let n = ((hi / s).floor() - (lo / s).ceil()) as i64 + 1;
        if n as usize <= nbins + 1 {
            step = s;
            ndiv = nd;
            break;
        }
    }
    stepped_axis(lo, hi, step, ndiv, minor_on)
}

/// Minor divisions of a major step: four for steps of 2 × 10ⁿ, else five.
fn divisions(step: f64) -> usize {
    let m = step / 10f64.powf(step.log10().floor());
    if (m - 2.0).abs() < 1e-6 {
        4
    } else {
        5
    }
}

/// Linear axis with major ticks at the multiples of `step`.
fn stepped_axis(lo: f64, hi: f64, step: f64, ndiv: usize, minor_on: bool) -> Axis {
    let first = (lo / step - 1e-9).ceil() as i64;
    let last = (hi / step + 1e-9).floor() as i64;
    let major: Vec<f64> = (first..=last).map(|k| k as f64 * step).map(|v| if v.abs() < 1e-12 * step { 0.0 } else { v }).collect();
    let mut minor = Vec::new();
    if minor_on {
        let ms = step / ndiv as f64;
        let (a, b) = ((lo / ms).ceil() as i64, (hi / ms).floor() as i64);
        for k in a..=b {
            if k.rem_euclid(ndiv as i64) != 0 {
                minor.push(k as f64 * ms);
            }
        }
    }
    let amax = major.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let (labels, offset) = if amax >= 1e5 || (amax > 0.0 && amax < 1e-3) {
        let e = amax.log10().floor() as i32;
        let f = 10f64.powi(e);
        let d = decimals(step / f);
        (
            major.iter().map(|v| vec![(num(v / f, d), 0.0, 1.0)]).collect(),
            Some({
                let mut p = vec![("×".to_string(), 0.0, 1.0)];
                p.extend(pow10(e));
                p
            }),
        )
    } else {
        let d = decimals(step);
        (major.iter().map(|v| vec![(num(*v, d), 0.0, 1.0)]).collect(), None)
    };
    Axis { lo, hi, major, minor, labels, offset }
}

/// Logarithmic axis (coordinates are log10 of the values).
fn log_axis(lo: f64, hi: f64, nbins: usize, minor_on: bool) -> Axis {
    let (d0, d1) = (lo.floor() as i64, hi.ceil() as i64);
    let decades: Vec<i64> = (d0..=d1).filter(|d| (*d as f64) >= lo - 1e-9 && (*d as f64) <= hi + 1e-9).collect();
    let mut major = Vec::new();
    let mut minor = Vec::new();
    if decades.len() >= 2 {
        let every = ((decades.len() as f64 / nbins.max(1) as f64).ceil() as i64).max(1);
        for d in d0..=d1 {
            let v = d as f64;
            if v >= lo - 1e-9 && v <= hi + 1e-9 && d % every == 0 {
                major.push(v);
            }
            if minor_on && every == 1 {
                for k in 2..=9 {
                    let m = v + (k as f64).log10();
                    if m >= lo && m <= hi {
                        minor.push(m);
                    }
                }
            }
        }
    } else {
        // less than about a decade: 1, 2, 5 (or all digits) as major ticks
        let cands = |ks: &[i32]| -> Vec<f64> {
            let mut v = Vec::new();
            for d in d0..=d1 {
                for k in ks {
                    let m = d as f64 + (*k as f64).log10();
                    if m >= lo - 1e-9 && m <= hi + 1e-9 {
                        v.push(m);
                    }
                }
            }
            v
        };
        major = cands(&[1, 2, 5]);
        if major.len() < 3 {
            major = cands(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        }
        if minor_on {
            minor = cands(&[1, 2, 3, 4, 5, 6, 7, 8, 9]).into_iter().filter(|m| !major.iter().any(|x| (x - m).abs() < 1e-9)).collect();
        }
    }
    let vals: Vec<f64> = major.iter().map(|v| 10f64.powf(*v)).collect();
    let plain = vals.iter().all(|v| (1e-3..=1e4).contains(v));
    let labels = major
        .iter()
        .zip(&vals)
        .map(|(e, v)| {
            if plain {
                let d = if *v >= 1.0 { 0 } else { (-v.log10()).ceil() as usize + decimals(v * 10f64.powf((-v.log10()).ceil())) };
                vec![(num(*v, d.min(6)), 0.0, 1.0)]
            } else if (e - e.round()).abs() < 1e-9 {
                pow10(e.round() as i32)
            } else {
                let n = e.floor() as i32;
                let mut p = vec![(format!("{}×", (v / 10f64.powi(n)).round()), 0.0, 1.0)];
                p.extend(pow10(n));
                p
            }
        })
        .collect();
    Axis { lo, hi, major, minor, labels, offset: None }
}

fn make_axis(r: (f64, f64), log: bool, nbins: usize, minor: bool, step: Option<f64>) -> Axis {
    if log {
        log_axis(r.0, r.1, nbins, minor)
    } else {
        match step.filter(|s| *s > 0.0 && ((r.1 - r.0) / s) <= 60.0) {
            Some(s) => stepped_axis(r.0, r.1, s, divisions(s), minor),
            None => linear_axis(r.0, r.1, nbins, minor),
        }
    }
}

/// Round step (1, 2 or 5 × 10ⁿ) of at least `x`.
fn nice_step(x: f64) -> f64 {
    let e = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|m| m * e).find(|s| *s >= x * (1.0 - 1e-12)).unwrap_or(10.0 * e)
}

/// Secondary axis lined up with the primary one: every primary major tick
/// falls on a round secondary value, and the secondary data `sec` (with
/// `margin` of its span on each side) fit in the frame. `step`: a
/// secondary step set by hand. `None` when the primary axis has fewer than
/// two major ticks or no round step fits.
fn aligned_axis(ay: &Axis, sec: (f64, f64), margin: f64, step: Option<f64>, minor: bool) -> Option<Axis> {
    if ay.major.len() < 2 {
        return None;
    }
    let sp = ay.major[1] - ay.major[0];
    let m0 = ay.major[0];
    let span = (sec.1 - sec.0).abs().max(1e-12 * sec.0.abs().max(1.0));
    let (s0, s1) = (sec.0 - margin * span, sec.1 + margin * span);
    // frame of the primary axis in primary steps, below and above the first tick
    let (below, above) = ((m0 - ay.lo) / sp, (ay.hi - m0) / sp);
    let mut ss = step.filter(|s| *s > 0.0).unwrap_or_else(|| nice_step((s1 - s0) / (below + above)));
    for _ in 0..12 {
        // the first primary tick on the largest multiple of ss that keeps s0 inside
        let z = ((s0 + below * ss) / ss + 1e-9).floor() * ss;
        let (lo2, hi2) = (z - below * ss, z + above * ss);
        if lo2 <= s0 + 1e-9 * ss && hi2 >= s1 - 1e-9 * ss {
            return Some(stepped_axis(lo2, hi2, ss, divisions(ss), minor));
        }
        if step.is_some() {
            return None;
        }
        ss = nice_step(ss * 1.0001);
    }
    None
}

/// Liang–Barsky clipping of a polyline to a rectangle (x0, y0, x1, y1):
/// the visible pieces.
fn clip(pts: &[[f32; 2]], r: [f32; 4]) -> Vec<Vec<[f32; 2]>> {
    let mut out: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        let mut ok = true;
        for (p, q) in [(-dx, a[0] - r[0]), (dx, r[2] - a[0]), (-dy, a[1] - r[1]), (dy, r[3] - a[1])] {
            if p == 0.0 {
                if q < 0.0 {
                    ok = false;
                    break;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
        }
        if !ok || t0 > t1 {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            continue;
        }
        let pa = [a[0] + t0 * dx, a[1] + t0 * dy];
        let pb = [a[0] + t1 * dx, a[1] + t1 * dy];
        if cur.is_empty() || t0 > 0.0 {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            }
            cur = vec![pa];
        }
        cur.push(pb);
        if t1 < 1.0 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// Dash pattern of a line kind (matplotlib's, scaled with the width).
pub fn dash(line: LineKind, width: f32) -> Vec<f32> {
    let w = width.max(0.5);
    match line {
        LineKind::Dashed => vec![3.7 * w, 1.6 * w],
        LineKind::Dotted => vec![1.0 * w, 1.65 * w],
        LineKind::DashDot => vec![6.4 * w, 1.6 * w, 1.0 * w, 1.6 * w],
        _ => Vec::new(),
    }
}

/// Draw a marker of radius `r` at `c`.
pub fn marker(fig: &mut Figure, m: Marker, c: [f32; 2], r: f32, color: Rgb, lw: f32, alpha: f32) {
    let poly = |k: &[[f32; 2]]| k.iter().map(|p| [c[0] + p[0] * r, c[1] + p[1] * r]).collect::<Vec<_>>();
    match m {
        Marker::None => {}
        Marker::Circle => fig.circle_alpha(c, r, None, Some(color), alpha),
        Marker::Square => fig.path_alpha(poly(&[[-0.89, -0.89], [0.89, -0.89], [0.89, 0.89], [-0.89, 0.89]]), true, None, Some(color), alpha),
        Marker::Diamond => fig.path_alpha(poly(&[[0.0, -1.25], [1.0, 0.0], [0.0, 1.25], [-1.0, 0.0]]), true, None, Some(color), alpha),
        Marker::Up => fig.path_alpha(poly(&[[0.0, -1.3], [1.13, 0.65], [-1.13, 0.65]]), true, None, Some(color), alpha),
        Marker::Down => fig.path_alpha(poly(&[[0.0, 1.3], [1.13, -0.65], [-1.13, -0.65]]), true, None, Some(color), alpha),
        Marker::Cross | Marker::Plus => {
            let s = Some(Stroke::solid(lw.max(0.3 * r).max(0.5), color));
            let (a, b) = if m == Marker::Cross { ([[-0.9, -0.9], [0.9, 0.9]], [[-0.9, 0.9], [0.9, -0.9]]) } else { ([[-1.1, 0.0], [1.1, 0.0]], [[0.0, -1.1], [0.0, 1.1]]) };
            fig.path_alpha(poly(&a), false, s.clone(), None, alpha);
            fig.path_alpha(poly(&b), false, s, None, alpha);
        }
    }
}

/// Lay out and draw a plot on a figure of `w` × `h` points.
pub fn render(spec: &PlotSpec, st: &PlotStyle, w: f32, h: f32) -> Figure {
    if spec.frameless {
        return render_frameless(spec, st, w, h);
    }
    let ink = st.ink();
    let mut fig = Figure::new(w, h, st.family, Some(ink.bg));
    let fs = st.font_pt;
    let fg = ink.fg;
    let pad = 0.35 * fs;
    let tick = if st.ticks_in { 0.0 } else { 0.42 * fs };
    let (lx, ly) = (spec.log_x, spec.log_y);
    let bars = !spec.bars.is_empty();
    let has_y2 = spec.series.iter().any(|s| s.y2);
    // categorical x axis: the component bar charts or the chart's categories
    let cats_x: Vec<(f64, String)> = if bars { spec.bars.iter().enumerate().map(|(i, b)| (i as f64, b.0.clone())).collect() } else { spec.x_cats.clone() };
    let catx = !cats_x.is_empty();
    let caty = !spec.y_cats.is_empty();
    let patch_x = || spec.patches.iter().flat_map(|p| p.pts.iter().map(|q| q[0]));
    let patch_y = || spec.patches.iter().flat_map(|p| p.pts.iter().map(|q| q[1]));

    // data ranges
    let xr = match spec.view {
        Some(v) => Some((tx(v[0], lx), tx(v[1], lx))),
        None if bars => Some((-0.6, spec.bars.len() as f64 - 0.4)),
        None => range(spec.series.iter().flat_map(|s| s.pts.iter().map(|p| p[0])).chain(spec.vlines.iter().map(|v| v.x)).chain(patch_x()), lx),
    };
    let xr = if spec.view.is_none() && spec.sticky[0] && !lx { xr.map(|r| sticky(r, patch_x())) } else { xr };
    let xr = limit(xr, spec.limits[0], spec.limits[1], lx).unwrap_or((0.0, 1.0));
    let yr = match spec.view {
        Some(v) => Some((tx(v[2], ly), tx(v[3], ly))),
        None if bars => range(spec.bars.iter().map(|b| b.1).chain([0.0]), ly).map(|(a, b)| (if a < 0.0 { a } else { 0.0 }, b)),
        None => range(spec.series.iter().filter(|s| !s.y2).flat_map(|s| s.pts.iter().map(|p| p[1])).chain(patch_y()), ly),
    };
    let yr = if spec.view.is_none() && spec.sticky[1] && !ly { yr.map(|r| sticky(r, patch_y())) } else { yr };
    let yr = limit(yr, spec.limits[2], spec.limits[3], ly).unwrap_or((0.0, 1.0));
    let y2_data = range(spec.series.iter().filter(|s| s.y2).flat_map(|s| s.pts.iter().map(|p| p[1])), false).map(|(a, b)| {
        // without range()'s margins
        let m = (b - a) / 1.1 * 0.05;
        (a + m, b - m)
    });
    let y2r = if has_y2 {
        let auto = spec.view_y2.map(|v| (v[0], v[1])).or_else(|| range(spec.series.iter().filter(|s| s.y2).flat_map(|s| s.pts.iter().map(|p| p[1])), false));
        limit(auto, spec.limits[4], spec.limits[5], false)
    } else {
        None
    };

    let label_h = fs * 1.15;
    let tick_h = fs * 0.75;
    let fam = st.family;
    let pw = |p: &Pieces| -> f32 { p.iter().map(|(t, _, rel)| crate::figure::text_width(fam, false, t, fs * rel)).sum() };
    let legend_items = legend_entries(spec);
    let fsl = fs * 0.9 * st.legend_scale.clamp(0.3, 4.0);
    // labels and annotations
    let fst = fs * st.label_scale.clamp(0.3, 4.0);
    let handle = 2.0 * fsl;
    let leg_w =
        if legend_items.is_empty() { 0.0 } else { 2.0 * 0.4 * fsl + handle + 0.8 * fsl + legend_items.iter().map(|s| fig.width(&segs(s.label()), fsl, false)).fold(0.0, f32::max) };
    let leg_h = if legend_items.is_empty() { 0.0 } else { 2.0 * 0.4 * fsl + legend_items.len() as f32 * fsl + (legend_items.len() as f32 - 1.0) * 0.5 * fsl };
    let outside = st.legend_loc == LegendLoc::Outside && spec.legend_at.is_none() && !legend_items.is_empty();

    // bar categories: words wrapped to the width of a slot
    let bar_fs = fs * 0.85;
    let slot = (w * 0.8) / cats_x.len().max(1) as f32;
    let bar_lines: Vec<Vec<String>> = cats_x
        .iter()
        .map(|(_, c)| {
            let mut lines: Vec<String> = Vec::new();
            for word in c.split_whitespace() {
                match lines.last_mut() {
                    Some(l) if crate::figure::text_width(fam, false, &format!("{l} {word}"), bar_fs) < slot * 0.95 => {
                        l.push(' ');
                        l.push_str(word);
                    }
                    _ => lines.push(word.to_string()),
                }
            }
            lines
        })
        .collect();
    let bar_extra = bar_lines.iter().map(|l| l.len()).max().unwrap_or(1).saturating_sub(1) as f32 * bar_fs * 1.15;
    let ycat_w = spec.y_cats.iter().map(|(_, c)| crate::figure::text_width(fam, false, c, bar_fs)).fold(0.0, f32::max);
    // colour bar: gap, bar, ticks, tick labels and its label
    let cb_axis = spec.colorbar.as_ref().map(|c| make_axis((c.lo.min(c.hi), c.hi.max(c.lo + 1e-12)), false, 6, false, None));
    let cb_bar = 0.9 * fs;
    let cb_w = match (&spec.colorbar, &cb_axis) {
        (Some(c), Some(a)) => 0.9 * fs + cb_bar + 0.42 * fs + pad + a.labels.iter().map(&pw).fold(0.0, f32::max) + if c.label.is_empty() { 0.0 } else { pad + label_h },
        _ => 0.0,
    };
    // two passes: the tick labels set the margins, the margins the axis lengths
    let (mut l, mut r, mut t, mut b) = (0.15 * w, w - 0.05 * w, 0.06 * h, h - 0.15 * h);
    let mut axes = None;
    for _ in 0..2 {
        let nx = if catx { 1 } else { ((r - l) / (fs * 3.0)).floor().clamp(2.0, 9.0) as usize };
        let ny = ((b - t) / (fs * 2.0)).floor().clamp(2.0, 9.0) as usize;
        let ax = make_axis(xr, lx, nx, st.minor_ticks && !catx, spec.steps[0]);
        let ay = make_axis(yr, ly, ny, st.minor_ticks && !caty, spec.steps[1]);
        // the right axis lines up with the left one (each left major tick on
        // a round right value), as on screen, unless its limits are set by
        // hand or the left axis is logarithmic
        let ay2 = y2r.map(|r2| {
            let aligned = if ly || spec.limits[4].is_some() || spec.limits[5].is_some() {
                None
            } else {
                match spec.view_y2 {
                    Some(v) => aligned_axis(&ay, (v[0].min(v[1]), v[0].max(v[1])), 0.0, spec.steps[2], st.minor_ticks),
                    None => y2_data.and_then(|d| aligned_axis(&ay, d, 0.05, spec.steps[2], st.minor_ticks)),
                }
            };
            aligned.unwrap_or_else(|| make_axis(r2, false, ny, st.minor_ticks, spec.steps[2]))
        });
        let yw = if caty { ycat_w } else { ay.labels.iter().map(&pw).fold(0.0, f32::max) };
        let y2w = ay2.as_ref().map(|a| a.labels.iter().map(&pw).fold(0.0, f32::max)).unwrap_or(0.0);
        let has_ylabel = !spec.y_label.is_empty();
        let has_xlabel = !spec.x_label.is_empty();
        l = pad + if has_ylabel { label_h + pad } else { 0.0 } + yw + pad + tick;
        b = h - (pad + if has_xlabel { label_h + pad * 0.5 } else { 0.0 } + tick_h + pad + tick + fs * 0.25 + bar_extra);
        let last_x = if catx { 0.0 } else { ax.labels.last().map(&pw).unwrap_or(0.0) / 2.0 };
        r = w - if has_y2 { pad + if spec.y2_label.is_empty() { 0.0 } else { label_h + pad } + y2w + pad + tick } else { (pad * 2.0).max(last_x + pad * 0.5) };
        if spec.colorbar.is_some() {
            r -= cb_w - if has_y2 { 0.0 } else { (pad * 2.0).max(last_x + pad * 0.5) - pad };
        }
        if outside {
            r -= leg_w + pad;
        }
        t = pad
            + tick_h * 0.6
            + if spec.title.is_empty() { 0.0 } else { fs * 1.1 * 1.35 }
            + if ay.offset.is_some() || ay2.as_ref().is_some_and(|a| a.offset.is_some()) { fs } else { 0.0 };
        axes = Some((ax, ay, ay2));
    }
    let (ax, ay, ay2) = axes.unwrap();
    let rect = [l, t, r, b];
    let fx = |v: f64| l + ((v - ax.lo) / (ax.hi - ax.lo)) as f32 * (r - l);
    let fy = |v: f64| b - ((v - ay.lo) / (ay.hi - ay.lo)) as f32 * (b - t);
    let fy2 = |v: f64| match &ay2 {
        Some(a) => b - ((v - a.lo) / (a.hi - a.lo)) as f32 * (b - t),
        None => f32::NAN,
    };
    let to_screen = |s: &SeriesSpec| -> Vec<Vec<[f32; 2]>> {
        // break at gaps (NaN, non-positive on log axes)
        let mut parts = vec![Vec::new()];
        for p in &s.pts {
            let x = tx(p[0], lx);
            let y = if s.y2 { p[1] } else { tx(p[1], ly) };
            if x.is_finite() && y.is_finite() {
                parts.last_mut().unwrap().push([fx(x), if s.y2 { fy2(y) } else { fy(y) }]);
            } else if !parts.last().unwrap().is_empty() {
                parts.push(Vec::new());
            }
        }
        parts
    };

    // grid
    if spec.grid {
        let gs = Some(Stroke::solid((st.axes_pt * 0.8).max(0.3), st.grid_rgb()));
        let ga = st.grid_alpha.clamp(0.0, 1.0);
        if ga > 0.0 {
            for v in ax.major.iter().filter(|_| !catx) {
                let x = fx(*v);
                fig.path_alpha(vec![[x, t], [x, b]], false, gs.clone(), None, ga);
            }
            for v in ay.major.iter().filter(|_| !caty) {
                let y = fy(*v);
                fig.path_alpha(vec![[l, y], [r, y]], false, gs.clone(), None, ga);
            }
        }
    }
    // bars
    if bars {
        for (i, (_, v, c)) in spec.bars.iter().enumerate() {
            let (x0, x1) = (fx(i as f64 - 0.32), fx(i as f64 + 0.32));
            let (y0, y1) = (fy(tx(0.0f64.max(if ly { 1e-300 } else { 0.0 }), ly)).min(b), fy(tx(*v, ly)));
            fig.rect(x0, y1.min(y0), x1 - x0, (y0 - y1).abs(), None, Some(st.show(*c)));
        }
    }
    // filled regions under everything else
    for pa in &spec.patches {
        let poly: Vec<[f32; 2]> = pa.pts.iter().map(|p| [fx(tx(p[0], lx)), fy(tx(p[1], ly))]).collect();
        if poly.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
            continue;
        }
        let poly = clip_polygon(&poly, rect);
        if poly.len() >= 3 {
            fig.path_alpha(poly, true, pa.stroke.map(|(w, c)| Stroke::solid(w, st.show(c))), pa.fill.map(|c| st.show(c)), pa.alpha.clamp(0.0, 1.0));
        }
    }
    // reference lines first, then the series in order
    for v in &spec.vlines {
        let x = tx(v.x, lx);
        if x.is_finite() && x >= ax.lo && x <= ax.hi {
            let px = fx(x);
            fig.path(vec![[px, t], [px, b]], false, Some(Stroke { width: 0.8, color: st.show(v.color), dash: dash(LineKind::Dashed, 0.8) }), None);
        }
    }
    for s in &spec.series {
        let color = st.show(s.color);
        if s.line != LineKind::None && s.width > 0.0 {
            for part in to_screen(s) {
                for piece in clip(&part, rect) {
                    fig.path_alpha(piece, false, Some(Stroke { width: s.width, color, dash: dash(s.line, s.width) }), None, s.alpha);
                }
            }
        }
        if s.marker != Marker::None && !s.point_colors.is_empty() {
            for (i, q) in s.pts.iter().enumerate() {
                let (x, y) = (tx(q[0], lx), if s.y2 { q[1] } else { tx(q[1], ly) });
                let p = [fx(x), if s.y2 { fy2(y) } else { fy(y) }];
                if p[0].is_finite() && p[1].is_finite() && p[0] >= l - 0.01 && p[0] <= r + 0.01 && p[1] >= t - 0.01 && p[1] <= b + 0.01 {
                    let c = s.point_colors.get(i).copied().unwrap_or(s.marker_color);
                    marker(&mut fig, s.marker, p, s.size, st.show(c), s.width, s.alpha);
                }
            }
        } else if s.marker != Marker::None {
            for part in to_screen(s) {
                for p in part {
                    if p[0] >= l - 0.01 && p[0] <= r + 0.01 && p[1] >= t - 0.01 && p[1] <= b + 0.01 {
                        marker(&mut fig, s.marker, p, s.size, st.show(s.marker_color), s.width, s.alpha);
                    }
                }
            }
        }
    }
    // legend box, before the labels so that they keep clear of it
    let legend_pos = (!legend_items.is_empty()).then(|| {
        let inset = 0.5 * fsl;
        let (lw, lh) = (leg_w, leg_h);
        if let Some(a) = spec.legend_at.filter(|a| a.iter().all(|v| v.is_finite())) {
            return [l + a[0] as f32 * (r - l), t + a[1] as f32 * (b - t)];
        }
        let corners = [[r - inset - lw, t + inset], [l + inset, t + inset], [l + inset, b - inset - lh], [r - inset - lw, b - inset - lh]];
        if let Some(p) = st.legend_loc.place([l, t, r, b], lw, lh, inset) {
            return p;
        }
        match st.legend_loc {
            LegendLoc::Outside => [r + cb_w + pad + if has_y2 { 0.0 } else { tick }, t],
            _ => {
                // the corner covering the fewest points (vertices of every series)
                let mut pts: Vec<[f32; 2]> = spec.series.iter().flat_map(|s| to_screen(s).into_iter().flatten()).collect();
                pts.extend(spec.patches.iter().flat_map(|pa| pa.pts.iter().map(|p| [fx(tx(p[0], lx)), fy(tx(p[1], ly))])));
                let count = |c: &[f32; 2]| pts.iter().filter(|p| p[0] >= c[0] && p[0] <= c[0] + lw && p[1] >= c[1] && p[1] <= c[1] + lh).count();
                *corners.iter().min_by_key(|c| count(c)).unwrap()
            }
        }
    });

    // annotations: states first, then reference lines, curve labels and data
    // labels, each placed clear of the others, the frame, the legend,
    // markers and curves
    struct Item {
        lab: crate::labels::Label,
        text: String,
        size: f32,
        bold: bool,
        color: Rgb,
    }
    let inside = |p: [f32; 2]| p[0].is_finite() && p[1].is_finite() && p[0] >= l - 0.01 && p[0] <= r + 0.01 && p[1] >= t - 0.01 && p[1] <= b + 0.01;
    let boxed = st.label_boxes;
    let item = |fig: &Figure, anchor: [f32; 2], text: &str, size: f32, bold: bool, clear: f32, above: bool, color: Rgb| {
        let bp = if boxed { 0.25 * size } else { 0.0 };
        let w = fig.width(&crate::varname::label_segs(text), size, bold) + 2.0 * bp;
        Item { lab: crate::labels::Label { anchor, w, h: 0.95 * size + 2.0 * bp, clear, above }, text: text.to_string(), size, bold, color }
    };
    let mut items: Vec<Item> = Vec::new();
    let mut later: Vec<Item> = Vec::new();
    for tsp in spec.texts.iter().filter(|t| t.pin.is_none()) {
        let p = [fx(tx(tsp.at[0], lx)), fy(tx(tsp.at[1], ly))];
        if !inside(p) {
            continue;
        }
        let size = fst * tsp.rel;
        let clear = 0.2 * size + if tsp.bold { st.marker_pt } else { 0.0 };
        let it = item(&fig, p, &tsp.text, size, tsp.bold, clear, tsp.above, tsp.color.map(|c| st.show(c)).unwrap_or(fg));
        if tsp.bold {
            items.push(it);
        } else {
            later.push(it);
        }
    }
    for v in &spec.vlines {
        let p = [fx(tx(v.x, lx)), fy(tx(v.y, ly))];
        if inside(p) && !v.label.is_empty() {
            items.push(item(&fig, p, &v.label, fst * 0.8, false, 0.2 * fs, true, st.show(v.color)));
        }
    }
    items.append(&mut later);
    for s in &spec.series {
        for (i, text) in &s.point_labels {
            let Some(pt) = s.pts.get(*i) else { continue };
            let (x, y) = (tx(pt[0], lx), if s.y2 { pt[1] } else { tx(pt[1], ly) });
            let p = [fx(x), if s.y2 { fy2(y) } else { fy(y) }];
            if inside(p) {
                let clear = 0.15 * fs + if s.marker != Marker::None { s.size } else { 0.0 };
                items.push(item(&fig, p, text, fst * 0.75, false, clear, true, st.show(s.color)));
            }
        }
    }
    if !items.is_empty() {
        let mut scene = crate::labels::Scene { bounds: [l + 1.0, t + 1.0, r - 1.0, b - 1.0], ..Default::default() };
        if let (Some(pos), false) = (legend_pos, outside) {
            scene.boxes.push([pos[0], pos[1], pos[0] + leg_w, pos[1] + leg_h]);
        }
        for s in &spec.series {
            if s.line != LineKind::None && s.width > 0.0 {
                for part in to_screen(s) {
                    for piece in clip(&part, rect) {
                        crate::labels::add_path(&mut scene.segs, &piece, 0.5 * fs);
                    }
                }
            }
            if s.marker != Marker::None {
                for p in to_screen(s).into_iter().flatten().filter(|p| inside(*p)) {
                    scene.dots.push((p, s.size));
                }
            }
        }
        for v in &spec.vlines {
            let x = fx(tx(v.x, lx));
            if x.is_finite() && x >= l && x <= r {
                scene.segs.push([[x, t], [x, b]]);
            }
        }
        let labs: Vec<crate::labels::Label> = items.iter().map(|i| i.lab.clone()).collect();
        let spots = crate::labels::place(&labs, &scene);
        for (it, sp) in items.iter().zip(&spots) {
            let rc = sp.rect;
            if sp.moved && st.label_leaders {
                let (a, z) = crate::labels::leader(&it.lab, rc);
                fig.path(vec![a, z], false, Some(Stroke::solid(0.5, it.color)), None);
            }
            let bp = if boxed {
                fig.rect(rc[0], rc[1], rc[2] - rc[0], rc[3] - rc[1], Some(Stroke::solid(0.4, ink.aux)), Some(ink.bg));
                0.25 * it.size
            } else {
                0.0
            };
            fig.rich([rc[0] + bp, rc[1] + bp + 0.74 * it.size], it.size, &crate::varname::label_segs(&it.text), it.bold, HAlign::Left, it.color);
        }
    }

    // texts at fixed places (values on bars, contour levels)
    for tsp in spec.texts.iter().filter(|t| t.pin.is_some()) {
        let p = [fx(tx(tsp.at[0], lx)), fy(tx(tsp.at[1], ly))];
        if inside(p) {
            pinned_text(&mut fig, p, tsp, fst, tsp.color.map(|c| st.show(c)).unwrap_or(fg));
        }
    }
    // frame and ticks
    let aw = st.axes_pt;
    fig.path(vec![[l, t], [r, t], [r, b], [l, b]], true, Some(Stroke::solid(aw, fg)), None);
    let maj = 0.42 * fs;
    let min = 0.22 * fs;
    let dir = if st.ticks_in { -1.0 } else { 1.0 };
    let ts = Some(Stroke::solid(aw, fg));
    let mirror_x = st.mirror_ticks;
    let mirror_y = st.mirror_ticks && !has_y2;
    let xt = |fig: &mut Figure, vals: &[f64], len: f32| {
        for v in vals {
            let x = fx(*v);
            fig.path(vec![[x, b], [x, b + dir * len]], false, ts.clone(), None);
            if mirror_x {
                fig.path(vec![[x, t], [x, t - dir * len]], false, ts.clone(), None);
            }
        }
    };
    if !catx {
        xt(&mut fig, &ax.major, maj);
        xt(&mut fig, &ax.minor, min);
    }
    let no_y: (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let (ymaj, ymin) = if caty { (&no_y.0, &no_y.1) } else { (&ay.major, &ay.minor) };
    for (vals, len) in [(ymaj, maj), (ymin, min)] {
        for v in vals {
            let y = fy(*v);
            fig.path(vec![[l, y], [l - dir * len, y]], false, ts.clone(), None);
            if mirror_y {
                fig.path(vec![[r, y], [r + dir * len, y]], false, ts.clone(), None);
            }
        }
    }
    if let Some(a2) = &ay2 {
        for (vals, len) in [(&a2.major, maj), (&a2.minor, min)] {
            for v in vals {
                let y = fy2(*v);
                fig.path(vec![[r, y], [r + dir * len, y]], false, ts.clone(), None);
            }
        }
    }
    // tick labels
    let xly = b + tick + pad + tick_h;
    if catx {
        for ((pos, _), lines) in cats_x.iter().zip(&bar_lines) {
            let x = fx(tx(*pos, lx));
            if !(x >= l - 0.5 && x <= r + 0.5) {
                continue;
            }
            for (k, line) in lines.iter().enumerate() {
                fig.rich([x, xly + k as f32 * bar_fs * 1.15], bar_fs, &crate::varname::label_segs(line), false, HAlign::Center, fg);
            }
        }
    } else {
        for (v, p) in ax.major.iter().zip(&ax.labels) {
            fig.pieces([fx(*v), xly], fs, p, HAlign::Center, false, fg);
        }
    }
    if caty {
        for (pos, c) in &spec.y_cats {
            let y = fy(tx(*pos, ly));
            if y >= t - 0.5 && y <= b + 0.5 {
                fig.rich([l - tick - pad, y + bar_fs * 0.35], bar_fs, &crate::varname::label_segs(c), false, HAlign::Right, fg);
            }
        }
    } else {
        for (v, p) in ay.major.iter().zip(&ay.labels) {
            fig.pieces([l - tick - pad, fy(*v) + tick_h * 0.45], fs, p, HAlign::Right, false, fg);
        }
    }
    if let Some(a2) = &ay2 {
        for (v, p) in a2.major.iter().zip(&a2.labels) {
            fig.pieces([r + tick + pad, fy2(*v) + tick_h * 0.45], fs, p, HAlign::Left, false, fg);
        }
        if let Some(o) = &a2.offset {
            fig.pieces([r, t - pad * 0.6], fs * 0.9, o, HAlign::Right, false, fg);
        }
    }
    if let (Some(o), false) = (&ay.offset, caty) {
        fig.pieces([l, t - pad * 0.6], fs * 0.9, o, HAlign::Left, false, fg);
    }
    if let (Some(o), false) = (&ax.offset, catx) {
        fig.pieces([r, xly + tick_h + pad], fs * 0.9, o, HAlign::Right, false, fg);
    }
    // colour bar
    if let (Some(cb), Some(ca)) = (&spec.colorbar, &cb_axis) {
        let x0 = r + if has_y2 { 0.0 } else { tick } + 0.9 * fs;
        let x1 = x0 + cb_bar;
        let fyc = |v: f64| b - ((v - ca.lo) / (ca.hi - ca.lo)) as f32 * (b - t);
        if cb.levels.len() >= 2 {
            for w in cb.levels.windows(2) {
                let (a, z) = (w[0].max(ca.lo), w[1].min(ca.hi));
                if z > a {
                    fig.rect(x0, fyc(z), x1 - x0, fyc(a) - fyc(z), None, Some(cb.color(0.5 * (w[0] + w[1]))));
                }
            }
        } else {
            let n = 96;
            for k in 0..n {
                let (a, z) = (ca.lo + (ca.hi - ca.lo) * k as f64 / n as f64, ca.lo + (ca.hi - ca.lo) * (k + 1) as f64 / n as f64);
                // slices overlap a little so that no seam shows
                fig.rect(x0, fyc(z) - 0.15, x1 - x0, fyc(a) - fyc(z) + 0.3, None, Some(cb.color(0.5 * (a + z))));
            }
        }
        fig.path(vec![[x0, t], [x1, t], [x1, b], [x0, b]], true, Some(Stroke::solid(aw, fg)), None);
        for (v, p) in ca.major.iter().zip(&ca.labels) {
            let y = fyc(*v);
            fig.path(vec![[x1, y], [x1 + maj, y]], false, ts.clone(), None);
            fig.pieces([x1 + maj + pad, y + tick_h * 0.45], fs, p, HAlign::Left, false, fg);
        }
        if let Some(o) = &ca.offset {
            fig.pieces([x1, t - pad * 0.6], fs * 0.9, o, HAlign::Left, false, fg);
        }
        if !cb.label.is_empty() {
            let lw = ca.labels.iter().map(&pw).fold(0.0, f32::max);
            fig.rich_up([x1 + maj + pad + lw + pad + fs * 0.8, (t + b) / 2.0], fs, &segs(&cb.label), HAlign::Center, fg);
        }
    }
    // axis labels and title
    if !spec.x_label.is_empty() {
        fig.rich([(l + r) / 2.0, h - pad - fs * 0.25], fs, &segs(&spec.x_label), false, HAlign::Center, fg);
    }
    if !spec.y_label.is_empty() {
        fig.rich_up([pad + fs * 0.8, (t + b) / 2.0], fs, &segs(&spec.y_label), HAlign::Center, fg);
    }
    if has_y2 && !spec.y2_label.is_empty() {
        // read from top to bottom would need a clockwise turn; matplotlib keeps
        // the label reading upwards on the right too
        let x = r + tick + pad + ay2.as_ref().map(|a| a.labels.iter().map(&pw).fold(0.0, f32::max)).unwrap_or(0.0) + pad + fs * 0.8;
        fig.rich_up([x, (t + b) / 2.0], fs, &segs(&spec.y2_label), HAlign::Center, fg);
    }
    if !spec.title.is_empty() {
        let ty = pad + fs * 1.1 * 0.85;
        fig.rich([(l + r) / 2.0, ty], fs * 1.1, &crate::varname::label_segs(&spec.title), false, HAlign::Center, fg);
    }

    // legend
    if let Some(pos) = legend_pos {
        let (lw, lh) = (leg_w, leg_h);
        let la = st.legend_alpha.clamp(0.0, 1.0);
        if la > 0.0 {
            fig.path_alpha(vec![pos, [pos[0] + lw, pos[1]], [pos[0] + lw, pos[1] + lh], [pos[0], pos[1] + lh]], true, None, Some(st.legend_rgb()), la);
        }
        if st.legend_frame {
            fig.rect(pos[0], pos[1], lw, lh, Some(Stroke::solid(0.5, if st.dark { [90, 90, 90] } else { [204, 204, 204] })), None);
        }
        let bp = 0.4 * fsl;
        for (i, e) in legend_items.iter().enumerate() {
            let cy = pos[1] + bp + fsl * 0.5 + i as f32 * 1.5 * fsl;
            legend_handle(&mut fig, e, pos[0] + bp, handle, cy, fsl, st);
            fig.rich([pos[0] + bp + handle + 0.8 * fsl, cy + 0.35 * fsl], fsl, &segs(e.label()), false, HAlign::Left, fg);
        }
    }
    fig
}

/// A legend entry: a series (line and marker) or a filled region.
pub enum Entry<'a> {
    S(&'a SeriesSpec),
    P(&'a PatchSpec),
}

impl Entry<'_> {
    pub fn label(&self) -> &[Lbl] {
        match self {
            Entry::S(s) => &s.label,
            Entry::P(p) => &p.label,
        }
    }
}

/// Legend entries: filled regions first (the bars, slices or bands a chart
/// is made of), then the series, each with a label.
pub fn legend_entries(spec: &PlotSpec) -> Vec<Entry<'_>> {
    if !spec.legend {
        return Vec::new();
    }
    let mut v: Vec<Entry> = spec.patches.iter().filter(|p| !p.label.is_empty()).map(Entry::P).collect();
    v.extend(spec.series.iter().filter(|s| s.legend && !s.label.is_empty()).map(Entry::S));
    v
}

/// The handle of a legend entry, `handle` wide from `x0`, centred on `cy`.
fn legend_handle(fig: &mut Figure, e: &Entry, x0: f32, handle: f32, cy: f32, fsl: f32, st: &PlotStyle) {
    let x1 = x0 + handle;
    match e {
        Entry::S(s) => {
            if s.line != LineKind::None && s.width > 0.0 {
                fig.path_alpha(vec![[x0, cy], [x1, cy]], false, Some(Stroke { width: s.width, color: st.show(s.color), dash: dash(s.line, s.width) }), None, s.alpha.max(0.25));
            }
            if s.marker != Marker::None {
                let c = s.point_colors.first().copied().unwrap_or(s.marker_color);
                marker(fig, s.marker, [(x0 + x1) / 2.0, cy], s.size, st.show(c), s.width, s.alpha.max(0.25));
            }
        }
        Entry::P(p) => {
            let hh = 0.7 * fsl;
            let (a, z) = (x0 + 0.15 * handle, x1 - 0.15 * handle);
            let pts = vec![[a, cy - hh / 2.0], [z, cy - hh / 2.0], [z, cy + hh / 2.0], [a, cy + hh / 2.0]];
            fig.path_alpha(pts, true, p.stroke.map(|(w, c)| Stroke::solid(w.min(1.0), st.show(c))), p.fill.map(|c| st.show(c)), p.alpha.clamp(0.0, 1.0).max(0.25));
        }
    }
}

/// A text at a fixed place: aligned horizontally as asked, its baseline
/// set so that it sits above, on or below the point.
fn pinned_text(fig: &mut Figure, p: [f32; 2], t: &TextSpec, fs: f32, color: Rgb) {
    let Some(pin) = t.pin else { return };
    let size = fs * t.rel;
    let base = match pin.v {
        i8::MIN..=-1 => p[1] - 0.3 * size,
        0 => p[1] + 0.35 * size,
        _ => p[1] + 0.95 * size,
    };
    let mut y = base;
    for line in t.text.lines() {
        fig.rich([p[0], y], size, &crate::varname::label_segs(line), t.bold, pin.align, color);
        y += 1.15 * size;
    }
}

/// Extent of a pinned text around its point: (left, top, right, bottom) in
/// points, relative to the point.
fn pinned_extent(fig: &Figure, t: &TextSpec, fs: f32) -> [f32; 4] {
    let Some(pin) = t.pin else { return [0.0; 4] };
    let size = fs * t.rel;
    let lines: Vec<&str> = t.text.lines().collect();
    let w = lines.iter().map(|l| fig.width(&crate::varname::label_segs(l), size, t.bold)).fold(0.0, f32::max);
    let hgt = size * (0.95 + 1.15 * (lines.len().max(1) - 1) as f32);
    let (x0, x1) = match pin.align {
        HAlign::Left => (0.0, w),
        HAlign::Center => (-w / 2.0, w / 2.0),
        HAlign::Right => (-w, 0.0),
    };
    let top = match pin.v {
        i8::MIN..=-1 => -0.3 * size - 0.75 * size,
        0 => 0.35 * size - 0.75 * size,
        _ => 0.95 * size - 0.75 * size,
    };
    [x0, top, x1, top + hgt]
}

/// A range that starts (or ends) at zero when the data do, without the
/// margin beyond it: bars and histograms stand on the axis.
fn sticky(r: (f64, f64), data: impl Iterator<Item = f64>) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in data.filter(|v| v.is_finite()) {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let (mut a, mut b) = r;
    if lo == 0.0 {
        a = 0.0;
    }
    if hi == 0.0 {
        b = 0.0;
    }
    (a, b)
}

/// Sutherland–Hodgman clipping of a polygon to a rectangle (x0, y0, x1, y1).
fn clip_polygon(poly: &[[f32; 2]], r: [f32; 4]) -> Vec<[f32; 2]> {
    let inside_all = poly.iter().all(|p| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]);
    if inside_all {
        return poly.to_vec();
    }
    let mut out = poly.to_vec();
    // edges: (axis, bound, keep >=)
    for (axis, bound, ge) in [(0usize, r[0], true), (0, r[2], false), (1, r[1], true), (1, r[3], false)] {
        let input = std::mem::take(&mut out);
        if input.is_empty() {
            break;
        }
        let inside = |p: &[f32; 2]| if ge { p[axis] >= bound } else { p[axis] <= bound };
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let cut = |a: [f32; 2], b: [f32; 2]| {
                let t = (bound - a[axis]) / (b[axis] - a[axis]);
                [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
            };
            match (inside(&a), inside(&b)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cut(a, b)),
                (false, true) => {
                    out.push(cut(a, b));
                    out.push(b);
                }
                (false, false) => {}
            }
        }
    }
    out
}

/// A drawing without axes (pie and donut charts, Sankey diagrams): the
/// shapes at equal scales, fitted with their texts into the figure, the
/// title above and the legend on the right.
fn render_frameless(spec: &PlotSpec, st: &PlotStyle, w: f32, h: f32) -> Figure {
    let ink = st.ink();
    let mut fig = Figure::new(w, h, st.family, Some(ink.bg));
    let fs = st.font_pt;
    let fg = ink.fg;
    let pad = 0.5 * fs;
    let entries = legend_entries(spec);
    let fsl = fs * 0.9 * st.legend_scale.clamp(0.3, 4.0);
    let fst = fs * st.label_scale.clamp(0.3, 4.0);
    let handle = 2.0 * fsl;
    let leg_w = if entries.is_empty() { 0.0 } else { 2.0 * 0.4 * fsl + handle + 0.8 * fsl + entries.iter().map(|e| fig.width(&segs(e.label()), fsl, false)).fold(0.0, f32::max) };
    let leg_h = if entries.is_empty() { 0.0 } else { 2.0 * 0.4 * fsl + entries.len() as f32 * fsl + (entries.len() as f32 - 1.0) * 0.5 * fsl };
    let top = pad + if spec.title.is_empty() { 0.0 } else { fs * 1.1 * 1.4 };
    let area = [pad, top, w - pad - if entries.is_empty() { 0.0 } else { leg_w + pad }, h - pad];
    // data extent
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let pts = spec.patches.iter().flat_map(|p| p.pts.iter()).chain(spec.series.iter().flat_map(|s| s.pts.iter())).chain(spec.texts.iter().map(|t| &t.at));
    for p in pts.filter(|p| p[0].is_finite() && p[1].is_finite()) {
        x0 = x0.min(p[0]);
        x1 = x1.max(p[0]);
        y0 = y0.min(p[1]);
        y1 = y1.max(p[1]);
    }
    if !x0.is_finite() {
        return fig;
    }
    let (bw, bh) = ((x1 - x0).max(1e-12), (y1 - y0).max(1e-12));
    // two passes: the texts' extents (fixed in points) take room from the drawing
    let (mut ml, mut mt, mut mr, mut mb) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let fit = |ml: f32, mt: f32, mr: f32, mb: f32| {
        let (aw, ah) = ((area[2] - area[0] - ml - mr).max(10.0), (area[3] - area[1] - mt - mb).max(10.0));
        let scale = (aw / bw as f32).min(ah / bh as f32);
        let (dw, dh) = (bw as f32 * scale, bh as f32 * scale);
        (scale, [area[0] + ml + (aw - dw) / 2.0, area[1] + mt + (ah - dh) / 2.0])
    };
    for _ in 0..8 {
        let (scale, off) = fit(ml, mt, mr, mb);
        let map = |p: [f64; 2]| [off[0] + (p[0] - x0) as f32 * scale, off[1] + (y1 - p[1]) as f32 * scale];
        let (mut l2, mut t2, mut r2, mut b2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for t in spec.texts.iter().filter(|t| t.pin.is_some()) {
            let e = pinned_extent(&fig, t, fst);
            let p = map(t.at);
            l2 = l2.max(area[0] - (p[0] + e[0]));
            r2 = r2.max(p[0] + e[2] - area[2]);
            t2 = t2.max(area[1] - (p[1] + e[1]));
            b2 = b2.max(p[1] + e[3] - area[3]);
        }
        if l2 <= 0.5 && r2 <= 0.5 && t2 <= 0.5 && b2 <= 0.5 {
            break;
        }
        ml += l2.max(0.0);
        mr += r2.max(0.0);
        mt += t2.max(0.0);
        mb += b2.max(0.0);
    }
    let (scale, off) = fit(ml, mt, mr, mb);
    let map = |p: [f64; 2]| [off[0] + (p[0] - x0) as f32 * scale, off[1] + (y1 - p[1]) as f32 * scale];
    for pa in &spec.patches {
        let poly: Vec<[f32; 2]> = pa.pts.iter().map(|p| map(*p)).collect();
        if poly.len() >= 3 {
            fig.path_alpha(poly, true, pa.stroke.map(|(w, c)| Stroke::solid(w, st.show(c))), pa.fill.map(|c| st.show(c)), pa.alpha.clamp(0.0, 1.0));
        }
    }
    for s in &spec.series {
        let p: Vec<[f32; 2]> = s.pts.iter().filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| map(*p)).collect();
        if s.line != LineKind::None && s.width > 0.0 && p.len() >= 2 {
            fig.path_alpha(p.clone(), false, Some(Stroke { width: s.width, color: st.show(s.color), dash: dash(s.line, s.width) }), None, s.alpha);
        }
        if s.marker != Marker::None {
            for q in p {
                marker(&mut fig, s.marker, q, s.size, st.show(s.marker_color), s.width, s.alpha);
            }
        }
    }
    for t in &spec.texts {
        let p = map(t.at);
        let color = t.color.map(|c| st.show(c)).unwrap_or(fg);
        if t.pin.is_some() {
            pinned_text(&mut fig, p, t, fst, color);
        } else {
            fig.rich([p[0] + 0.2 * fst, p[1] - 0.2 * fst], fst * t.rel, &crate::varname::label_segs(&t.text), t.bold, HAlign::Left, color);
        }
    }
    if !spec.title.is_empty() {
        fig.rich([(area[0] + area[2]) / 2.0, pad + fs * 1.1 * 0.85], fs * 1.1, &crate::varname::label_segs(&spec.title), false, HAlign::Center, fg);
    }
    if !entries.is_empty() {
        let pos = [w - pad - leg_w, ((area[1] + area[3]) / 2.0 - leg_h / 2.0).max(area[1])];
        let la = st.legend_alpha.clamp(0.0, 1.0);
        if la > 0.0 {
            fig.path_alpha(vec![pos, [pos[0] + leg_w, pos[1]], [pos[0] + leg_w, pos[1] + leg_h], [pos[0], pos[1] + leg_h]], true, None, Some(st.legend_rgb()), la);
        }
        if st.legend_frame {
            fig.rect(pos[0], pos[1], leg_w, leg_h, Some(Stroke::solid(0.5, if st.dark { [90, 90, 90] } else { [204, 204, 204] })), None);
        }
        let bp = 0.4 * fsl;
        for (i, e) in entries.iter().enumerate() {
            let cy = pos[1] + bp + fsl * 0.5 + i as f32 * 1.5 * fsl;
            legend_handle(&mut fig, e, pos[0] + bp, handle, cy, fsl, st);
            fig.rich([pos[0] + bp + handle + 0.8 * fsl, cy + 0.35 * fsl], fsl, &segs(e.label()), false, HAlign::Left, fg);
        }
    }
    fig
}

/// Size of a figure in points from millimetres.
pub fn mm_to_pt(mm: f32) -> f32 {
    mm / 25.4 * 72.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_opacity_reaches_the_figure() {
        let mut s = SeriesSpec::line(vec![[0.0, 0.0], [1.0, 1.0], [2.0, 0.5]], [200, 0, 0], 1.0);
        s.marker = Marker::Circle;
        s.size = 2.0;
        s.alpha = 0.4;
        let spec = PlotSpec { series: vec![s], ..Default::default() };
        let fig = render(&spec, &PlotStyle::default(), 240.0, 180.0);
        let svg = crate::figure::to_svg(&fig);
        // the line and every marker are drawn at 40 %
        assert!(svg.matches("opacity=\"0.400\"").count() >= 4, "{svg}");
        let py = crate::chartpy::python("t", &spec, &PlotStyle::default());
        assert!(py.contains("alpha=0.400"), "{py}");
    }

    /// The legend goes to the preset place, or where it was dragged (its
    /// top-left corner as fractions of the axes), at the style's size; a
    /// moved label is drawn at the label size.
    #[test]
    fn legend_place_and_size() {
        let mut s = SeriesSpec::line(vec![[0.0, 0.0], [1.0, 1.0]], [200, 0, 0], 1.0);
        s.label = vec![Lbl::Text("Alpha".into())];
        s.legend = true;
        let mut spec = PlotSpec { series: vec![s], legend: true, ..Default::default() };
        spec.texts.push(TextSpec::pinned([0.5, 0.5], "Note", HAlign::Center, 0, 1.0));
        let text = |fig: &Figure, t: &str| {
            fig.prims
                .iter()
                .find_map(|p| match p {
                    crate::figure::Prim::Text { at, runs, .. } if runs.iter().map(|r| r.text.as_str()).collect::<String>() == t => Some((*at, runs[0].size)),
                    _ => None,
                })
                .unwrap()
        };
        let mut st = PlotStyle::default();
        let at = |spec: &PlotSpec, st: &PlotStyle| text(&render(spec, st, 240.0, 180.0), "Alpha");
        st.legend_loc = LegendLoc::UpperLeft;
        let [xl, yl] = at(&spec, &st).0;
        st.legend_loc = LegendLoc::LowerCenter;
        let [xc, yc] = at(&spec, &st).0;
        st.legend_loc = LegendLoc::CenterRight;
        let [xr, ym] = at(&spec, &st).0;
        assert!(xl < xc && xc < xr, "{xl} {xc} {xr}");
        assert!(yl < ym && ym < yc, "{yl} {ym} {yc}");
        // dragged: the preset no longer applies
        spec.legend_at = Some([0.0, 0.0]);
        let (a0, size1) = at(&spec, &st);
        // at the corner of the axes; the preset keeps a small inset from it
        let inset = xl - a0[0];
        assert!(inset > 0.0 && inset < 6.0 && (yl - a0[1] - inset).abs() < 1e-3, "{a0:?} {xl} {yl}");
        spec.legend_at = Some([0.5, 0.5]);
        let a1 = at(&spec, &st).0;
        assert!(a1[0] > a0[0] + 50.0 && a1[1] > a0[1] + 30.0, "{a0:?} {a1:?}");
        st.legend_scale = 2.0;
        st.label_scale = 1.5;
        let fig = render(&spec, &st, 240.0, 180.0);
        assert!((text(&fig, "Alpha").1 - 2.0 * size1).abs() < 1e-3);
        let st1 = PlotStyle::default();
        assert!((text(&fig, "Note").1 - 1.5 * text(&render(&spec, &st1, 240.0, 180.0), "Note").1).abs() < 1e-3);
    }

    /// A figure exported at a column width has that size: the PDF page in
    /// points, the PNG in pixels at its resolution (with pHYs).
    #[test]
    fn exported_sizes_match_the_width() {
        use crate::figure::{encode, Format};
        let spec = PlotSpec { series: vec![SeriesSpec::line(vec![[0.0, 0.0], [1.0, 1.0]], [0, 0, 0], 1.0)], ..Default::default() };
        let st = PlotStyle::default();
        for mm in [88.9f32, 135.4, 181.9, 90.0, 140.0, 190.0, 89.0, 120.0, 183.0] {
            let (w, h) = (mm_to_pt(mm), mm_to_pt(0.75 * mm));
            let fig = render(&spec, &st, w, h);
            let pdf = String::from_utf8_lossy(&encode(&fig, Format::Pdf, 600.0, "t").unwrap()).to_string();
            assert!(pdf.contains(&format!("/MediaBox [0 0 {w:.2} {h:.2}]")), "{mm} mm");
            let png = encode(&fig, Format::Png, 150.0, "t").unwrap();
            let px = u32::from_be_bytes(png[16..20].try_into().unwrap());
            assert!((px as f32 - mm / 25.4 * 150.0).abs() <= 1.0, "{mm} mm: {px} px");
        }
    }

    #[test]
    fn nice_ticks_like_matplotlib() {
        let a = linear_axis(0.0, 1.0, 5, true);
        assert_eq!(a.major, vec![0.0, 0.2, 0.4, 0.6000000000000001, 0.8, 1.0]);
        let labels: Vec<String> = a.labels.iter().map(|p| p[0].0.clone()).collect();
        assert_eq!(labels, ["0.0", "0.2", "0.4", "0.6", "0.8", "1.0"]);
        let b = linear_axis(-10.0, 190.0, 6, false);
        assert!(b.major.contains(&0.0) && b.major.contains(&150.0));
        assert_eq!(b.labels[0][0].0, "0");
        let c = linear_axis(0.0, 2.0e6, 5, false);
        assert!(c.offset.is_some());
        let lg = log_axis(-1.0, 2.0, 6, true);
        assert_eq!(lg.major, vec![-1.0, 0.0, 1.0, 2.0]);
        assert_eq!(lg.labels[0][0].0, "0.1");
        assert_eq!(lg.minor.len(), 24);
    }

    #[test]
    fn right_axis_lines_up_with_the_left() {
        let ay = linear_axis(0.226, 0.397, 6, true);
        let a2 = aligned_axis(&ay, (241.8, 299.0), 0.05, None, true).unwrap();
        // same frame, a right tick at every left tick, round right values
        assert_eq!(a2.major.len(), ay.major.len());
        let f = |a: &Axis, v: f64| (v - a.lo) / (a.hi - a.lo);
        for (p, q) in ay.major.iter().zip(&a2.major) {
            assert!((f(&ay, *p) - f(&a2, *q)).abs() < 1e-9);
        }
        let step = a2.major[1] - a2.major[0];
        assert!(a2.major.iter().all(|v| ((v / step) - (v / step).round()).abs() < 1e-6));
        assert!(a2.lo <= 241.8 && a2.hi >= 299.0);
        // a step set by hand is kept when it fits
        let a3 = aligned_axis(&ay, (241.8, 299.0), 0.0, Some(20.0), true).unwrap();
        assert!((a3.major[1] - a3.major[0] - 20.0).abs() < 1e-9);
        // fixed steps on a plain axis
        let s = make_axis((0.0, 1.0), false, 5, false, Some(0.25));
        assert_eq!(s.major, vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    }

    #[test]
    fn hand_set_limits() {
        let auto = Some((-0.5, 10.5));
        assert_eq!(limit(auto, Some(0.0), Some(1.0), false), Some((0.0, 1.0)));
        assert_eq!(limit(auto, None, Some(5.0), false), Some((-0.5, 5.0)));
        // an end past the other automatic one keeps the old span
        assert_eq!(limit(auto, Some(20.0), None, false), Some((20.0, 31.0)));
        // an empty span is ignored
        assert_eq!(limit(auto, Some(2.0), Some(1.0), false), auto);
        // log axes take the limits in data units
        assert_eq!(limit(Some((0.0, 3.0)), Some(10.0), Some(1000.0), true), Some((1.0, 3.0)));
    }

    #[test]
    fn clipping_keeps_the_inside() {
        let r = [0.0, 0.0, 10.0, 10.0];
        let p = clip(&[[-5.0, 5.0], [5.0, 5.0], [15.0, 5.0]], r);
        assert_eq!(p, vec![vec![[0.0, 5.0], [5.0, 5.0], [10.0, 5.0]]]);
        let q = clip(&[[5.0, 5.0], [15.0, 5.0], [15.0, 6.0], [5.0, 6.0]], r);
        assert_eq!(q.len(), 2);
    }
}
