//! Vector figures for export: a display list of paths, circles and text
//! built once from a plot, a component chart or the cycle diagram, and
//! written out by small backends:
//!
//! * SVG 1.1 (W3C, 2011), the reference for every other format;
//! * PDF (ISO 32000-1:2008) through [`crate::pdf`], text in the standard
//!   Helvetica / Times fonts;
//! * EMF, the Windows enhanced metafile ([MS-EMF], Microsoft, 2024): the
//!   vector format Word, PowerPoint and Visio paste from the clipboard;
//! * PNG and JPEG, rasterised from the SVG by resvg at the chosen
//!   resolution, with the resolution stored in the file (PNG `pHYs`, JFIF
//!   density) so office programs place the image at its physical size.
//!
//! Coordinates are points (1/72 in) from the top-left corner. Text is laid
//! out once with the metrics of the bundled Liberation fonts, which are
//! metric-compatible with Arial/Helvetica (Sans) and Times New Roman
//! (Serif), so every backend places each piece of text at the same spot.

use crate::varname::{self, Accent, Seg};
use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

pub type Rgb = [u8; 3];

/// Typeface of a figure's text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Family {
    /// Arial / Helvetica (Liberation Sans).
    #[default]
    Sans,
    /// Times New Roman / Times (Liberation Serif).
    Serif,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::Sans => "Sans serif (Arial, Helvetica)",
            Family::Serif => "Serif (Times New Roman)",
        }
    }
    /// Font list of an SVG `font-family` attribute: the common system fonts
    /// first (Office, Inkscape, browsers), then the bundled one.
    fn svg(self) -> &'static str {
        match self {
            Family::Sans => "Arial, Helvetica, 'Liberation Sans', sans-serif",
            Family::Serif => "'Times New Roman', Times, 'Liberation Serif', serif",
        }
    }
    /// Face name of the Windows font used in EMF.
    fn gdi(self) -> &'static str {
        match self {
            Family::Sans => "Arial",
            Family::Serif => "Times New Roman",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub color: Rgb,
    /// Dash pattern (on, off, ...) in points; empty: solid.
    pub dash: Vec<f32>,
}

impl Stroke {
    pub fn solid(width: f32, color: Rgb) -> Self {
        Stroke { width, color, dash: Vec::new() }
    }
}

/// A piece of text of one size at an offset along the baseline (`dx`) and
/// above it (`rise`), in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub dx: f32,
    pub rise: f32,
    pub size: f32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Path {
        pts: Vec<[f32; 2]>,
        closed: bool,
        stroke: Option<Stroke>,
        fill: Option<Rgb>,
        /// Opacity of stroke and fill (1: opaque).
        alpha: f32,
    },
    Circle {
        c: [f32; 2],
        r: f32,
        stroke: Option<Stroke>,
        fill: Option<Rgb>,
        /// Opacity of stroke and fill (1: opaque).
        alpha: f32,
    },
    /// Text whose baseline starts at `at`; `rot`: turned 90° anticlockwise
    /// (read from bottom to top, as a y-axis label).
    Text { at: [f32; 2], rot: bool, runs: Vec<Run>, family: Family, bold: bool, color: Rgb },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub w: f32,
    pub h: f32,
    /// Background; `None`: transparent.
    pub bg: Option<Rgb>,
    pub family: Family,
    pub prims: Vec<Prim>,
    /// SVG: text as editable `<text>` (shown in the fonts installed where it
    /// is opened) instead of glyph outlines (the same everywhere).
    pub svg_text: bool,
}

// ------------------------------------------------------------------ fonts

static SANS: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");
static SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Bold.ttf");
static SERIF: &[u8] = include_bytes!("../assets/fonts/LiberationSerif-Regular.ttf");
static SERIF_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSerif-Bold.ttf");

fn faces() -> &'static [ttf_parser::Face<'static>; 4] {
    static F: OnceLock<[ttf_parser::Face<'static>; 4]> = OnceLock::new();
    F.get_or_init(|| {
        let f = |d: &'static [u8]| ttf_parser::Face::parse(d, 0).expect("bundled font");
        [f(SANS), f(SANS_BOLD), f(SERIF), f(SERIF_BOLD)]
    })
}

fn face(family: Family, bold: bool) -> &'static ttf_parser::Face<'static> {
    &faces()[match (family, bold) {
        (Family::Sans, false) => 0,
        (Family::Sans, true) => 1,
        (Family::Serif, false) => 2,
        (Family::Serif, true) => 3,
    }]
}

/// Advance width of `s` at `size` points.
pub fn text_width(family: Family, bold: bool, s: &str, size: f32) -> f32 {
    let face = face(family, bold);
    let upem = face.units_per_em() as f32;
    let w: f32 = s.chars().filter(|c| !combining(*c)).map(|c| face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).map(|a| a as f32 / upem).unwrap_or(0.5)).sum();
    w * size
}

/// A combining diacritical mark (`Q\u{307}` = Q̇), drawn over the glyph
/// before it, taking no room of its own.
fn combining(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x20D0..=0x20FF)
}

/// A piece of a glyph outline in figure coordinates (points, y down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    M([f32; 2]),
    L([f32; 2]),
    /// Quadratic Bézier: control point, end point.
    Q([f32; 2], [f32; 2]),
    Z,
}

/// Collects a glyph's outline, mapped by `map` from font units.
struct Outline<'a, F: Fn(f32, f32) -> [f32; 2]> {
    out: &'a mut Vec<Cmd>,
    map: F,
}

impl<F: Fn(f32, f32) -> [f32; 2]> ttf_parser::OutlineBuilder for Outline<'_, F> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.out.push(Cmd::M((self.map)(x, y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.out.push(Cmd::L((self.map)(x, y)));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.out.push(Cmd::Q((self.map)(x1, y1), (self.map)(x, y)));
    }
    fn curve_to(&mut self, _x1: f32, _y1: f32, _x2: f32, _y2: f32, x: f32, y: f32) {
        // TrueType (the bundled fonts) has quadratic outlines only
        self.out.push(Cmd::L((self.map)(x, y)));
    }
    fn close(&mut self) {
        self.out.push(Cmd::Z);
    }
}

/// Outlines of the glyphs of a text, laid out as every backend lays it out
/// (advance widths of the bundled fonts, no kerning), so that text drawn as
/// shapes looks the same everywhere, with or without the fonts installed.
pub fn text_outline(at: [f32; 2], rot: bool, runs: &[Run], family: Family, bold: bool) -> Vec<Cmd> {
    let face = face(family, bold);
    let upem = face.units_per_em() as f32;
    let mut out = Vec::new();
    for r in runs {
        let k = r.size / upem;
        let mut u = r.dx;
        // the last glyph drawn and its pen: a combining mark goes over it
        let mut base: Option<(ttf_parser::GlyphId, f32)> = None;
        for ch in r.text.chars() {
            let Some(g) = face.glyph_index(ch) else {
                if !combining(ch) {
                    u += 0.5 * r.size;
                }
                continue;
            };
            let (mut pen, mut rise) = (u, r.rise);
            if combining(ch) {
                // centred over the base glyph, clear of its top (the font's
                // marks sit at lowercase height: a capital lifts them)
                let Some((bg, bpen)) = base else { continue };
                if let (Some(b), Some(m)) = (face.glyph_bounding_box(bg), face.glyph_bounding_box(g)) {
                    let mid = |r: ttf_parser::Rect| (r.x_min as f32 + r.x_max as f32) / 2.0;
                    pen = bpen + (mid(b) - mid(m)) * k;
                    let gap = 0.06 * upem;
                    rise += (b.y_max as f32 + gap - m.y_min as f32).max(0.0) * k;
                } else {
                    pen = bpen;
                }
            } else {
                base = Some((g, u));
            }
            // along the baseline x, up y; turned text reads upwards
            let map = |gx: f32, gy: f32| {
                let (x, y) = (pen + gx * k, rise + gy * k);
                if rot {
                    [at[0] - y, at[1] - x]
                } else {
                    [at[0] + x, at[1] - y]
                }
            };
            face.outline_glyph(g, &mut Outline { out: &mut out, map });
            if combining(ch) {
                continue;
            }
            u += face.glyph_hor_advance(g).map(|a| a as f32 * k).unwrap_or(0.5 * r.size);
        }
    }
    out
}

/// SVG path data of an outline, appended to `d`.
fn svg_path_data(d: &mut String, cmds: &[Cmd]) {
    for c in cmds {
        let _ = match c {
            Cmd::M(p) => write!(d, "M{} {}", f2(p[0]), f2(p[1])),
            Cmd::L(p) => write!(d, "L{} {}", f2(p[0]), f2(p[1])),
            Cmd::Q(c, p) => write!(d, "Q{} {} {} {}", f2(c[0]), f2(c[1]), f2(p[0]), f2(p[1])),
            Cmd::Z => write!(d, "Z"),
        };
    }
}

/// Font database of the rasteriser: the bundled fonts only, so a PNG looks
/// the same on every computer.
fn fontdb() -> Arc<resvg::usvg::fontdb::Database> {
    static DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        for f in [SANS, SANS_BOLD, SERIF, SERIF_BOLD] {
            db.load_font_data(f.to_vec());
        }
        db.set_sans_serif_family("Liberation Sans");
        db.set_serif_family("Liberation Serif");
        Arc::new(db)
    })
    .clone()
}

// ------------------------------------------------------------------ numbers

/// A coordinate written with `D` decimals, the same text as `{:.D}`. The
/// files hold one for every point and glyph: this skips the general
/// formatter. A single has 24 significant bits, so its product with 100 or
/// 1000 is exact as a double, and the one rounding is that of the formatter
/// (half to even).
pub(crate) struct Dec<const D: u32>(pub f32);

pub(crate) fn f2(v: f32) -> Dec<2> {
    Dec(v)
}
pub(crate) fn f3(v: f32) -> Dec<3> {
    Dec(v)
}

impl<const D: u32> std::fmt::Display for Dec<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        const { assert!(D >= 1 && D <= 3) };
        let v = self.0;
        if !(v.abs() < 1e9) {
            return write!(f, "{v:.*}", D as usize);
        }
        let mut n = (v.abs() as f64 * 10f64.powi(D as i32)).round_ties_even() as u64;
        let mut b = [0u8; 16];
        let mut i = b.len();
        let mut k = 0;
        while n > 0 || k <= D {
            i -= 1;
            b[i] = b'0' + (n % 10) as u8;
            n /= 10;
            k += 1;
            if k == D {
                i -= 1;
                b[i] = b'.';
            }
        }
        if v.is_sign_negative() {
            i -= 1;
            b[i] = b'-';
        }
        f.write_str(std::str::from_utf8(&b[i..]).unwrap_or_default())
    }
}

// ------------------------------------------------------------------ building

impl Figure {
    /// Extent of what is drawn: (min, max) corners, strokes and text
    /// included; `None` for an empty figure.
    pub fn content_bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        let mut lo = [f32::MAX; 2];
        let mut hi = [f32::MIN; 2];
        let mut add = |x0: f32, y0: f32, x1: f32, y1: f32| {
            lo = [lo[0].min(x0), lo[1].min(y0)];
            hi = [hi[0].max(x1), hi[1].max(y1)];
        };
        for p in &self.prims {
            match p {
                Prim::Path { pts, stroke, .. } => {
                    let h = stroke.as_ref().map_or(0.0, |s| s.width / 2.0);
                    for q in pts {
                        add(q[0] - h, q[1] - h, q[0] + h, q[1] + h);
                    }
                }
                Prim::Circle { c, r, stroke, .. } => {
                    let r = r + stroke.as_ref().map_or(0.0, |s| s.width / 2.0);
                    add(c[0] - r, c[1] - r, c[0] + r, c[1] + r);
                }
                Prim::Text { at, rot, runs, family, bold, .. } => {
                    for r in runs {
                        // along the baseline: dx .. dx + width; across it:
                        // ascender (0.9) above and descender (0.25) below
                        let (a, b) = (r.dx, r.dx + text_width(*family, *bold, &r.text, r.size));
                        let (up, down) = (r.rise + 0.9 * r.size, r.rise - 0.25 * r.size);
                        if *rot {
                            add(at[0] - up, at[1] - b, at[0] - down, at[1] - a);
                        } else {
                            add(at[0] + a, at[1] - up, at[0] + b, at[1] - down);
                        }
                    }
                }
            }
        }
        (lo[0] <= hi[0]).then_some((lo, hi))
    }

    /// Move everything drawn by (dx, dy); the page size is kept.
    pub fn shift(&mut self, dx: f32, dy: f32) {
        for p in &mut self.prims {
            match p {
                Prim::Path { pts, .. } => pts.iter_mut().for_each(|q| *q = [q[0] + dx, q[1] + dy]),
                Prim::Circle { c, .. } => *c = [c[0] + dx, c[1] + dy],
                Prim::Text { at, .. } => *at = [at[0] + dx, at[1] + dy],
            }
        }
    }

    /// Shrink the page to what is drawn plus `margin` on every side.
    pub fn crop(&mut self, margin: f32) {
        let Some((lo, hi)) = self.content_bounds() else { return };
        self.shift(margin - lo[0], margin - lo[1]);
        self.w = hi[0] - lo[0] + 2.0 * margin;
        self.h = hi[1] - lo[1] + 2.0 * margin;
    }

    pub fn new(w: f32, h: f32, family: Family, bg: Option<Rgb>) -> Self {
        Figure { w, h, bg, family, prims: Vec::new(), svg_text: false }
    }

    pub fn path(&mut self, pts: Vec<[f32; 2]>, closed: bool, stroke: Option<Stroke>, fill: Option<Rgb>) {
        if pts.len() >= 2 && (stroke.is_some() || fill.is_some()) {
            self.prims.push(Prim::Path { pts, closed, stroke, fill, alpha: 1.0 });
        }
    }
    /// A path drawn with opacity `alpha` (0 to 1).
    pub fn path_alpha(&mut self, pts: Vec<[f32; 2]>, closed: bool, stroke: Option<Stroke>, fill: Option<Rgb>, alpha: f32) {
        if pts.len() >= 2 && (stroke.is_some() || fill.is_some()) && alpha > 0.0 {
            self.prims.push(Prim::Path { pts, closed, stroke, fill, alpha: alpha.min(1.0) });
        }
    }
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgb) {
        self.path(vec![a, b], false, Some(Stroke::solid(width, color)), None);
    }
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, stroke: Option<Stroke>, fill: Option<Rgb>) {
        self.path(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]], true, stroke, fill);
    }
    pub fn circle(&mut self, c: [f32; 2], r: f32, stroke: Option<Stroke>, fill: Option<Rgb>) {
        if stroke.is_some() || fill.is_some() {
            self.prims.push(Prim::Circle { c, r, stroke, fill, alpha: 1.0 });
        }
    }
    /// A circle drawn with opacity `alpha` (0 to 1).
    pub fn circle_alpha(&mut self, c: [f32; 2], r: f32, stroke: Option<Stroke>, fill: Option<Rgb>, alpha: f32) {
        if (stroke.is_some() || fill.is_some()) && alpha > 0.0 {
            self.prims.push(Prim::Circle { c, r, stroke, fill, alpha: alpha.min(1.0) });
        }
    }

    /// Width of a line of segments (variable names typeset as on screen).
    pub fn width(&self, segs: &[Seg], size: f32, bold: bool) -> f32 {
        let fam = self.family;
        varname::typeset(segs, size, varname::Fmt::now(), &|t, s| text_width(fam, bold, t, s)).width
    }

    /// Text with variable names typeset, its baseline at `at`, aligned
    /// horizontally as `align` says. Returns its width.
    pub fn rich(&mut self, at: [f32; 2], size: f32, segs: &[Seg], bold: bool, align: HAlign, color: Rgb) -> f32 {
        let fam = self.family;
        let ts = varname::typeset(segs, size, varname::Fmt::now(), &|t, s| text_width(fam, bold, t, s));
        self.place(at, ts, bold, align, false, color)
    }
    /// [`Figure::rich`] turned 90° anticlockwise; `align` is along the text
    /// (centre: centred on `at`), `at.x` is the baseline.
    pub fn rich_up(&mut self, at: [f32; 2], size: f32, segs: &[Seg], align: HAlign, color: Rgb) -> f32 {
        let fam = self.family;
        let ts = varname::typeset(segs, size, varname::Fmt::now(), &|t, s| text_width(fam, false, t, s));
        self.place(at, ts, false, align, true, color)
    }
    /// Text made of pieces (text, rise and size as fractions of `size`),
    /// e.g. a power of ten with its exponent raised.
    pub fn pieces(&mut self, at: [f32; 2], size: f32, pieces: &[(String, f32, f32)], align: HAlign, rot: bool, color: Rgb) -> f32 {
        let ts = self.pieces_typeset(size, pieces);
        self.place(at, ts, false, align, rot, color)
    }
    fn pieces_typeset(&self, size: f32, pieces: &[(String, f32, f32)]) -> varname::Typeset {
        let mut ts = varname::Typeset::default();
        let mut x = 0.0;
        for (t, rise, rel) in pieces {
            let s = size * rel;
            ts.runs.push(varname::Run { text: t.clone(), x, rise: rise * size, size: s });
            x += text_width(self.family, false, t, s);
        }
        ts.width = x;
        ts
    }

    /// Place laid-out text (horizontal).
    pub fn place_typeset(&mut self, at: [f32; 2], ts: varname::Typeset, bold: bool, align: HAlign, color: Rgb) -> f32 {
        self.place(at, ts, bold, align, false, color)
    }

    fn place(&mut self, at: [f32; 2], ts: varname::Typeset, bold: bool, align: HAlign, rot: bool, color: Rgb) -> f32 {
        let off = match align {
            HAlign::Left => 0.0,
            HAlign::Center => ts.width / 2.0,
            HAlign::Right => ts.width,
        };
        // local (u along the baseline, v up) to figure coordinates
        let o = if rot { [at[0], at[1] + off] } else { [at[0] - off, at[1]] };
        let map = move |u: f32, v: f32| if rot { [o[0] - v, o[1] - u] } else { [o[0] + u, o[1] - v] };
        let runs: Vec<Run> = ts.runs.iter().filter(|r| !r.text.is_empty()).map(|r| Run { dx: r.x, rise: r.rise, size: r.size, text: r.text.clone() }).collect();
        if !runs.is_empty() {
            self.prims.push(Prim::Text { at: o, rot, runs, family: self.family, bold, color });
        }
        for m in &ts.marks {
            let s = m.size;
            let mid = (m.x0 + m.x1) / 2.0;
            let v = m.y;
            let w = 0.06 * s;
            let st = Some(Stroke::solid(w, color));
            match m.accent {
                Accent::Dot => self.circle(map(mid, v + 0.07 * s), 0.06 * s, None, Some(color)),
                Accent::DDot => {
                    for du in [-0.13, 0.13] {
                        self.circle(map(mid + du * s, v + 0.07 * s), 0.055 * s, None, Some(color));
                    }
                }
                Accent::Bar => self.path(vec![map(m.x0 + 0.04 * s, v + 0.04 * s), map(m.x1 - 0.04 * s, v + 0.04 * s)], false, st, None),
                Accent::Hat => self.path(vec![map(mid - 0.17 * s, v), map(mid, v + 0.15 * s), map(mid + 0.17 * s, v)], false, st, None),
                Accent::Tilde => {
                    let pts = (0..=12)
                        .map(|i| {
                            let t = i as f32 / 12.0;
                            map(mid - 0.2 * s + 0.4 * s * t, v + 0.07 * s + 0.05 * s * (t * std::f32::consts::TAU).sin())
                        })
                        .collect();
                    self.path(pts, false, st, None);
                }
                Accent::Vec => {
                    let (a, b) = (m.x0, m.x1.max(m.x0 + 0.4 * s));
                    let y = v + 0.07 * s;
                    self.path(vec![map(a, y), map(b, y)], false, st.clone(), None);
                    self.path(vec![map(b - 0.13 * s, y + 0.08 * s), map(b, y), map(b - 0.13 * s, y - 0.08 * s)], false, st, None);
                }
            }
        }
        ts.width
    }
}

// ------------------------------------------------------------------ SVG

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

fn svg_paint(s: &mut String, stroke: &Option<Stroke>, fill: &Option<Rgb>) {
    let _ = write!(s, " fill=\"{}\"", fill.map(hex).unwrap_or_else(|| "none".into()));
    if let Some(st) = stroke {
        let _ = write!(s, " stroke=\"{}\" stroke-width=\"{:.3}\" stroke-linejoin=\"round\"", hex(st.color), st.width);
        if !st.dash.is_empty() {
            let d: Vec<String> = st.dash.iter().map(|x| format!("{x:.2}")).collect();
            let _ = write!(s, " stroke-dasharray=\"{}\"", d.join(" "));
        }
    }
}

/// The figure as an SVG document (sizes in points).
pub fn to_svg(fig: &Figure) -> String {
    svg_doc(fig, fig.svg_text, fig.bg)
}

fn svg_doc(fig: &Figure, editable: bool, bg: Option<Rgb>) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(s, "<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"{:.2}pt\" height=\"{:.2}pt\" viewBox=\"0 0 {:.2} {:.2}\">", fig.w, fig.h, fig.w, fig.h);
    let _ = writeln!(s, "<!-- DeltaF Studio -->");
    if let Some(bg) = bg {
        let _ = writeln!(s, "<rect x=\"0\" y=\"0\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>", fig.w, fig.h, hex(bg));
    }
    for p in &fig.prims {
        match p {
            Prim::Path { pts, closed, stroke, fill, alpha } => {
                s.push_str("<path d=\"");
                for (i, q) in pts.iter().enumerate() {
                    let _ = write!(s, "{}{} {}", if i == 0 { "M" } else { " L" }, f2(q[0]), f2(q[1]));
                }
                s.push_str(if *closed { " Z\"" } else { "\"" });
                if *alpha < 1.0 {
                    let _ = write!(s, " opacity=\"{alpha:.3}\"");
                }
                svg_paint(&mut s, stroke, fill);
                s.push_str("/>\n");
            }
            Prim::Circle { c, r, stroke, fill, alpha } => {
                let _ = write!(s, "<circle cx=\"{}\" cy=\"{}\" r=\"{}\"", f2(c[0]), f2(c[1]), f3(*r));
                if *alpha < 1.0 {
                    let _ = write!(s, " opacity=\"{alpha:.3}\"");
                }
                svg_paint(&mut s, stroke, fill);
                s.push_str("/>\n");
            }
            Prim::Text { at, rot, runs, family, bold, color } if !editable => {
                s.push_str("<path d=\"");
                svg_path_data(&mut s, &text_outline(*at, *rot, runs, *family, *bold));
                let _ = writeln!(s, "\" fill=\"{}\"/>", hex(*color));
            }
            Prim::Text { at, rot, runs, family, bold, color } => {
                let _ = write!(
                    s,
                    "<text xml:space=\"preserve\" font-family=\"{}\"{} fill=\"{}\" transform=\"translate({:.2} {:.2}){}\">",
                    family.svg(),
                    if *bold { " font-weight=\"bold\"" } else { "" },
                    hex(*color),
                    at[0],
                    at[1],
                    if *rot { " rotate(-90)" } else { "" }
                );
                for r in runs {
                    let _ = write!(s, "<tspan x=\"{:.2}\" y=\"{:.2}\" font-size=\"{:.2}\">{}</tspan>", r.dx, -r.rise, r.size, xml(&r.text));
                }
                s.push_str("</text>\n");
            }
        }
    }
    s.push_str("</svg>\n");
    s
}

// ------------------------------------------------------------------ raster

/// RGBA pixels (not premultiplied), `px_per_pt` pixels per point.
pub struct Raster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn rasterize(fig: &Figure, px_per_pt: f32) -> Option<Raster> {
    // the background is filled below, faster than as a shape
    let svg = svg_doc(fig, false, None);
    let opt = resvg::usvg::Options { fontdb: fontdb(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).ok()?;
    drop(svg);
    let (w, h) = (((fig.w * px_per_pt).round() as u32).max(1), ((fig.h * px_per_pt).round() as u32).max(1));
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h)?;
    if let Some([r, g, b]) = fig.bg {
        pm.fill(resvg::tiny_skia::Color::from_rgba8(r, g, b, 255));
    }
    // usvg sizes the document in CSS pixels (1 pt = 4/3 px): scale from its size
    let (sx, sy) = (w as f32 / tree.size().width(), h as f32 / tree.size().height());
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(sx, sy), &mut pm.as_mut());
    if fig.bg.is_none() {
        // straight alpha, in place (nothing to do on an opaque background)
        for i in 0..pm.pixels().len() {
            let c = pm.pixels()[i].demultiply();
            pm.data_mut()[4 * i..4 * i + 4].copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
    }
    Some(Raster { width: w, height: h, rgba: pm.take() })
}

/// PNG at `dpi`, with the resolution stored so the image is placed at its
/// physical size.
pub fn to_png(fig: &Figure, dpi: f32) -> Result<Vec<u8>, String> {
    let r = rasterize(fig, dpi / 72.0).ok_or("could not rasterise the figure")?;
    png_bytes(&r, dpi)
}

/// Rows of an image are encoded in bands of about this many bytes, on all
/// cores.
const BAND: usize = dfcore::deflate::BAND;

pub fn png_bytes(r: &Raster, dpi: f32) -> Result<Vec<u8>, String> {
    let err = |e: png::EncodingError| e.to_string();
    let z = zlib_rows(&r.rgba, r.width as usize * 4);
    let mut out = Vec::with_capacity(z.len() + 256);
    let mut enc = png::Encoder::new(&mut out, r.width, r.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let ppm = (dpi / 0.0254).round() as u32;
    enc.set_pixel_dims(Some(png::PixelDimensions { xppu: ppm, yppu: ppm, unit: png::Unit::Meter }));
    let mut w = enc.write_header().map_err(err)?;
    for c in z.chunks(1 << 30) {
        w.write_chunk(png::chunk::IDAT, c).map_err(err)?;
    }
    w.finish().map_err(err)?;
    Ok(out)
}

/// The rows of an image as the zlib stream of a PNG, unfiltered (what
/// compresses line art best).
fn zlib_rows(data: &[u8], stride: usize) -> Vec<u8> {
    let bands: Vec<&[u8]> = data.chunks(stride * (BAND / stride).max(1)).collect();
    dfcore::deflate::zlib_bands(&bands, |b| {
        let mut raw = Vec::with_capacity(b.len() + b.len() / stride);
        for row in b.chunks(stride) {
            raw.push(0); // filter type: none
            raw.extend_from_slice(row);
        }
        raw.into()
    })
}

/// Rows `y0..y0 + h` of a raster as an opaque image, composed on white.
struct Rows<'a> {
    r: &'a Raster,
    y0: u32,
    h: u32,
}

impl image::GenericImageView for Rows<'_> {
    type Pixel = image::Rgb<u8>;
    fn dimensions(&self) -> (u32, u32) {
        (self.r.width, self.h)
    }
    fn get_pixel(&self, x: u32, y: u32) -> image::Rgb<u8> {
        let i = ((self.y0 + y) as usize * self.r.width as usize + x as usize) * 4;
        let p = &self.r.rgba[i..i + 4];
        if p[3] == 255 {
            return image::Rgb([p[0], p[1], p[2]]);
        }
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    }
}

/// JPEG at `dpi` (quality 95); transparency is composed on white.
pub fn to_jpeg(fig: &Figure, dpi: f32) -> Result<Vec<u8>, String> {
    let r = rasterize(fig, dpi / 72.0).ok_or("could not rasterise the figure")?;
    jpeg_bytes(&r, dpi)
}

/// The image is encoded in bands on all cores, each as a JPEG of its own,
/// and their data joined into one scan with a restart marker between bands
/// (ITU-T T.81, B.2.1 and F.1.2.1): the pixels are those of a single pass.
fn jpeg_bytes(r: &Raster, dpi: f32) -> Result<Vec<u8>, String> {
    let encode = |y0: u32, h: u32| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95);
        enc.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(dpi.round().clamp(1.0, 65535.0) as u16));
        enc.encode_image(&Rows { r, y0, h }).map_err(|e| e.to_string())?;
        Ok(out)
    };
    // bands of whole 8 x 8 blocks; the restart interval counts blocks in 16 bits
    let across = (r.width as usize).div_ceil(8);
    let rows = (BAND / 4 / 64 / across).clamp(1, (65535 / across).max(1));
    let band = rows as u32 * 8;
    if r.height <= band || r.height > 65535 || r.width > 65535 {
        return encode(0, r.height);
    }
    let starts: Vec<u32> = (0..r.height).step_by(band as usize).collect();
    let parts = dfcore::par::map(&starts, |&y| encode(y, band.min(r.height - y)));
    let parts = parts.into_iter().collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::with_capacity(parts.iter().map(Vec::len).sum());
    for (i, p) in parts.iter().enumerate() {
        let (sof, sos, data) = jpeg_layout(p).ok_or("could not encode the figure")?;
        if i == 0 {
            // the headers of the first band, with the height of the image
            // and the restart interval
            let at = out.len();
            out.extend_from_slice(&p[..sos]);
            out[at + sof + 5..at + sof + 7].copy_from_slice(&(r.height as u16).to_be_bytes());
            out.extend_from_slice(&[0xFF, 0xDD, 0, 4]);
            out.extend_from_slice(&((across * rows) as u16).to_be_bytes());
            out.extend_from_slice(&p[sos..data]);
        } else {
            out.extend_from_slice(&[0xFF, 0xD0 + ((i - 1) % 8) as u8]);
        }
        out.extend_from_slice(&p[data..p.len() - 2]);
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

/// Offsets of the frame header (SOF0) and scan header (SOS) markers of a
/// baseline JPEG, and of the data that follows them up to the end marker.
fn jpeg_layout(b: &[u8]) -> Option<(usize, usize, usize)> {
    let mut i = 2;
    let mut sof = None;
    loop {
        let (m, n) = (*b.get(i + 1)?, u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]) as usize);
        match m {
            0xC0 => sof = Some(i),
            0xDA => return (b.ends_with(&[0xFF, 0xD9]) && i + 4 + n <= b.len()).then_some((sof?, i, i + 2 + n)),
            _ => {}
        }
        i += 2 + n;
    }
}

// ------------------------------------------------------------------ PDF

/// The figure as a one-page PDF of its own size.
pub fn to_pdf(fig: &Figure, title: &str) -> Vec<u8> {
    let mut pdf = crate::pdf::Pdf::new(fig.w, fig.h, title);
    let page = pdf.page();
    draw_pdf(fig, page, [0.0, 0.0], 1.0);
    pdf.finish()
}

/// `c` at opacity `alpha` over the background `bg` (white without one).
fn blend(c: Rgb, bg: Option<Rgb>, alpha: f32) -> Rgb {
    if alpha >= 1.0 {
        return c;
    }
    let b = bg.unwrap_or([255, 255, 255]);
    std::array::from_fn(|i| (c[i] as f32 * alpha + b[i] as f32 * (1.0 - alpha)).round() as u8)
}

/// Draw the figure on a PDF page with its top-left corner at `origin`,
/// scaled by `scale` (used to place figures in reports).
pub fn draw_pdf(fig: &Figure, page: &mut crate::pdf::Page, origin: [f32; 2], scale: f32) {
    let page_h = page.flip(0.0);
    let tf = |p: [f32; 2]| [origin[0] + p[0] * scale, page_h - (origin[1] + p[1] * scale)];
    let col = |c: Rgb| format!("{:.3} {:.3} {:.3}", c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
    let ops = page.ops_mut();
    if let Some(bg) = fig.bg {
        let (a, b) = (tf([0.0, fig.h]), tf([fig.w, 0.0]));
        let _ = writeln!(ops, "{} rg {:.2} {:.2} {:.2} {:.2} re f", col(bg), a[0], a[1], b[0] - a[0], b[1] - a[1]);
    }
    let stroke_ops = |ops: &mut String, st: &Stroke| {
        let _ = write!(ops, "{:.3} w 0 J 1 j {} RG ", st.width * scale, col(st.color));
        if !st.dash.is_empty() {
            let d: Vec<String> = st.dash.iter().map(|x| format!("{:.2}", x * scale)).collect();
            let _ = write!(ops, "[{}] 0 d ", d.join(" "));
        }
    };
    let mut symbol = false;
    let mut uses_alpha = false;
    for p in &fig.prims {
        match p {
            Prim::Path { pts, closed, stroke, fill, alpha } => {
                ops.push_str("q ");
                if *alpha < 1.0 {
                    let _ = write!(ops, "/{} gs ", crate::pdf::alpha_state(*alpha));
                    uses_alpha = true;
                }
                if let Some(st) = stroke {
                    stroke_ops(ops, st);
                }
                if let Some(f) = fill {
                    let _ = write!(ops, "{} rg ", col(*f));
                }
                for (i, q) in pts.iter().enumerate() {
                    let q = tf(*q);
                    let _ = write!(ops, "{} {} {} ", f2(q[0]), f2(q[1]), if i == 0 { "m" } else { "l" });
                }
                let op = match (stroke.is_some(), fill.is_some(), *closed) {
                    (true, true, _) => "b",
                    (true, false, true) => "s",
                    (true, false, false) => "S",
                    _ => "f",
                };
                let _ = writeln!(ops, "{op} Q");
            }
            Prim::Circle { c, r, stroke, fill, alpha } => {
                let k = 0.552_284_8 * r * scale;
                let r = r * scale;
                let [x, y] = tf(*c);
                ops.push_str("q ");
                if *alpha < 1.0 {
                    let _ = write!(ops, "/{} gs ", crate::pdf::alpha_state(*alpha));
                    uses_alpha = true;
                }
                if let Some(st) = stroke {
                    stroke_ops(ops, st);
                }
                if let Some(f) = fill {
                    let _ = write!(ops, "{} rg ", col(*f));
                }
                let _ = write!(
                    ops,
                    "{x1} {y0} m {x1} {yp} {xp} {y1} {x0} {y1} c {xm} {y1} {x2} {yp} {x2} {y0} c {x2} {ym} {xm} {y2} {x0} {y2} c {xp} {y2} {x1} {ym} {x1} {y0} c ",
                    x0 = f2(x),
                    x1 = f2(x + r),
                    x2 = f2(x - r),
                    xp = f2(x + k),
                    xm = f2(x - k),
                    y0 = f2(y),
                    y1 = f2(y + r),
                    y2 = f2(y - r),
                    yp = f2(y + k),
                    ym = f2(y - k),
                );
                let op = match (stroke.is_some(), fill.is_some()) {
                    (true, true) => "b",
                    (true, false) => "s",
                    _ => "f",
                };
                let _ = writeln!(ops, "{op} Q");
            }
            Prim::Text { at, rot, runs, family, bold, color } => {
                let font = match (family, bold) {
                    (Family::Sans, false) => "F1",
                    (Family::Sans, true) => "F2",
                    (Family::Serif, false) => "F4",
                    (Family::Serif, true) => "F5",
                };
                // the glyphs as filled shapes (the same in every reader,
                // whatever fonts it has), then the text invisibly over them
                // (render mode 3) so that it can be searched and copied
                let _ = write!(ops, "q {} rg ", col(*color));
                let mut cur = [0.0f32; 2];
                let mut start = [0.0f32; 2];
                let mut any = false;
                for c in text_outline(*at, *rot, runs, *family, *bold) {
                    any = true;
                    match c {
                        Cmd::M(p) => {
                            let q = tf(p);
                            let _ = write!(ops, "{} {} m ", f2(q[0]), f2(q[1]));
                            (cur, start) = (q, q);
                        }
                        Cmd::L(p) => {
                            let q = tf(p);
                            let _ = write!(ops, "{} {} l ", f2(q[0]), f2(q[1]));
                            cur = q;
                        }
                        Cmd::Q(c, p) => {
                            // quadratic to cubic: controls 2/3 of the way to c
                            let (c, q) = (tf(c), tf(p));
                            let c1 = [cur[0] + 2.0 / 3.0 * (c[0] - cur[0]), cur[1] + 2.0 / 3.0 * (c[1] - cur[1])];
                            let c2 = [q[0] + 2.0 / 3.0 * (c[0] - q[0]), q[1] + 2.0 / 3.0 * (c[1] - q[1])];
                            let _ = write!(ops, "{} {} {} {} {} {} c ", f2(c1[0]), f2(c1[1]), f2(c2[0]), f2(c2[1]), f2(q[0]), f2(q[1]));
                            cur = q;
                        }
                        Cmd::Z => {
                            ops.push_str("h ");
                            cur = start;
                        }
                    }
                }
                if any {
                    ops.push_str("f\n");
                }
                ops.push_str("BT 3 Tr ");
                for r in runs {
                    // chunks in one font: Greek letters in Symbol
                    let mut u = r.dx;
                    let mut chunk = String::new();
                    let mut chunk_sym = false;
                    let flush = |ops: &mut String, chunk: &mut String, sym: bool, u: &mut f32| {
                        if chunk.is_empty() {
                            return;
                        }
                        let (x, y) = if *rot { (at[0] - r.rise, at[1] - *u) } else { (at[0] + *u, at[1] - r.rise) };
                        let q = tf([x, y]);
                        let m = if *rot { "0 1 -1 0" } else { "1 0 0 1" };
                        let lit = if sym { crate::pdf::symbol_string(chunk) } else { crate::pdf::win_ansi_string(chunk) };
                        let _ = write!(ops, "/{} {:.2} Tf {m} {:.2} {:.2} Tm {lit} Tj ", if sym { "F3" } else { font }, r.size * scale, q[0], q[1]);
                        *u += text_width(*family, *bold, chunk, r.size);
                        chunk.clear();
                    };
                    for ch in r.text.chars() {
                        let sym = crate::pdf::is_symbol(ch);
                        symbol |= sym;
                        if sym != chunk_sym {
                            flush(ops, &mut chunk, chunk_sym, &mut u);
                            chunk_sym = sym;
                        }
                        chunk.push(ch);
                    }
                    flush(ops, &mut chunk, chunk_sym, &mut u);
                }
                ops.push_str("ET Q\n");
            }
        }
    }
    page.uses(symbol, uses_alpha);
}

// ------------------------------------------------------------------ EMF

/// Little-endian record writer of an enhanced metafile.
struct Emf {
    out: Vec<u8>,
    records: u32,
    /// Logical units per point (twentieths of a point).
    k: f32,
}

const NULL_BRUSH: u32 = 0x8000_0005;
const NULL_PEN: u32 = 0x8000_0008;

impl Emf {
    fn rec(&mut self, kind: u32, body: &[u8]) {
        let size = 8 + body.len() as u32;
        debug_assert!(size.is_multiple_of(4));
        self.out.extend_from_slice(&kind.to_le_bytes());
        self.out.extend_from_slice(&size.to_le_bytes());
        self.out.extend_from_slice(body);
        self.records += 1;
    }
    fn u(&self, v: f32) -> i32 {
        (v * self.k).round() as i32
    }
    fn colorref(c: Rgb) -> u32 {
        c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16
    }
    fn select(&mut self, h: u32) {
        self.rec(37, &h.to_le_bytes());
    }
    fn delete(&mut self, h: u32) {
        self.rec(40, &h.to_le_bytes());
    }
    /// Pen (object 1) and brush (object 2) for a shape, selected.
    fn paint(&mut self, stroke: &Option<Stroke>, fill: &Option<Rgb>) {
        match stroke {
            Some(st) => {
                let mut b = Vec::new();
                for v in [1u32, 0, 0, 0, 0] {
                    b.extend_from_slice(&v.to_le_bytes()); // ihPen, offBmi, cbBmi, offBits, cbBits
                }
                // PS_GEOMETRIC | PS_ENDCAP_FLAT | PS_JOIN_ROUND | (PS_USERSTYLE or PS_SOLID)
                let style: u32 = 0x0001_0000 | 0x200 | if st.dash.is_empty() { 0 } else { 7 };
                let w = (st.width * self.k).round().max(1.0) as u32;
                for v in [style, w, 0, Self::colorref(st.color), 0, st.dash.len() as u32] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                for d in &st.dash {
                    b.extend_from_slice(&((d * self.k).round().max(1.0) as u32).to_le_bytes());
                }
                self.rec(95, &b);
                self.select(1);
            }
            None => self.select(NULL_PEN),
        }
        match fill {
            Some(c) => {
                let mut b = Vec::new();
                for v in [2u32, 0, Self::colorref(*c), 0] {
                    b.extend_from_slice(&v.to_le_bytes());
                }
                self.rec(39, &b);
                self.select(2);
            }
            None => self.select(NULL_BRUSH),
        }
    }
    fn unpaint(&mut self, stroke: &Option<Stroke>, fill: &Option<Rgb>) {
        self.select(NULL_PEN);
        self.select(NULL_BRUSH);
        if stroke.is_some() {
            self.delete(1);
        }
        if fill.is_some() {
            self.delete(2);
        }
    }
    fn rect_bytes(b: &mut Vec<u8>, r: [i32; 4]) {
        for v in r {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// The "on" pieces of a polyline under a dash pattern (on, off, ...).
fn dashes(pts: &[[f32; 2]], pattern: &[f32]) -> Vec<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let (mut k, mut left) = (0usize, pattern[0].max(0.01));
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let mut t = 0.0;
        while len - t > 1e-6 {
            let step = left.min(len - t);
            let p = |u: f32| [a[0] + (b[0] - a[0]) * u / len, a[1] + (b[1] - a[1]) * u / len];
            if k % 2 == 0 {
                if cur.is_empty() {
                    cur.push(p(t));
                }
                cur.push(p(t + step));
            }
            t += step;
            left -= step;
            if left <= 1e-6 {
                if k % 2 == 0 && cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
                k += 1;
                left = pattern[k % pattern.len()].max(0.01);
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// The figure as an enhanced metafile: logical units of 1/20 pt (twips),
/// the reference device sized so that one device unit is one twip.
pub fn to_emf(fig: &Figure) -> Vec<u8> {
    let k = 20.0;
    let mut e = Emf { out: Vec::new(), records: 0, k };
    let (wd, hd) = ((fig.w * k).round() as i32, (fig.h * k).round() as i32);
    let mm = |pt: f32| pt * 25.4 / 72.0;
    // header, completed at the end
    let mut h = Vec::new();
    Emf::rect_bytes(&mut h, [0, 0, wd - 1, hd - 1]); // Bounds (device units)
    Emf::rect_bytes(&mut h, [0, 0, (mm(fig.w) * 100.0).round() as i32, (mm(fig.h) * 100.0).round() as i32]); // Frame (0.01 mm)
    h.extend_from_slice(&0x464D_4520u32.to_le_bytes()); // " EMF"
    h.extend_from_slice(&0x0001_0000u32.to_le_bytes());
    h.extend_from_slice(&0u32.to_le_bytes()); // Bytes (later)
    h.extend_from_slice(&0u32.to_le_bytes()); // Records (later)
    h.extend_from_slice(&4u16.to_le_bytes()); // Handles: 0 and three objects
    h.extend_from_slice(&0u16.to_le_bytes());
    for v in [0u32, 0, 0] {
        h.extend_from_slice(&v.to_le_bytes()); // nDescription, offDescription, nPalEntries
    }
    for v in [wd, hd, mm(fig.w).round().max(1.0) as i32, mm(fig.h).round().max(1.0) as i32] {
        h.extend_from_slice(&v.to_le_bytes()); // Device (px), Millimeters
    }
    for v in [0u32, 0, 0] {
        h.extend_from_slice(&v.to_le_bytes()); // cbPixelFormat, offPixelFormat, bOpenGL
    }
    for v in [(mm(fig.w) * 1000.0).round() as u32, (mm(fig.h) * 1000.0).round() as u32] {
        h.extend_from_slice(&v.to_le_bytes()); // Micrometers
    }
    e.rec(1, &h);
    e.rec(18, &1u32.to_le_bytes()); // SETBKMODE TRANSPARENT
    e.rec(19, &2u32.to_le_bytes()); // SETPOLYFILLMODE WINDING
    e.rec(22, &24u32.to_le_bytes()); // SETTEXTALIGN TA_BASELINE | TA_LEFT
    if let Some(bg) = fig.bg {
        let (s, f) = (None, Some(bg));
        e.paint(&s, &f);
        let mut b = Vec::new();
        Emf::rect_bytes(&mut b, [0, 0, wd, hd]);
        e.rec(43, &b); // RECTANGLE
        e.unpaint(&s, &f);
    }
    for p in &fig.prims {
        match p {
            Prim::Path { pts, closed, stroke: Some(st), fill: None, alpha } if !st.dash.is_empty() => {
                // dashes as separate solid strokes: readers differ on user pen styles
                let solid = Some(Stroke::solid(st.width, blend(st.color, fig.bg, *alpha)));
                let mut pts = pts.clone();
                if *closed {
                    pts.push(pts[0]);
                }
                for d in dashes(&pts, &st.dash) {
                    let ip: Vec<[i32; 2]> = d.iter().map(|q| [e.u(q[0]), e.u(q[1])]).collect();
                    let mut b = Vec::new();
                    Emf::rect_bytes(&mut b, [0, 0, wd, hd]);
                    b.extend_from_slice(&(ip.len() as u32).to_le_bytes());
                    for q in &ip {
                        b.extend_from_slice(&q[0].to_le_bytes());
                        b.extend_from_slice(&q[1].to_le_bytes());
                    }
                    e.paint(&solid, &None);
                    e.rec(4, &b);
                    e.unpaint(&solid, &None);
                }
            }
            Prim::Path { pts, closed, stroke, fill, alpha } => {
                // EMF has no opacity: the colour is mixed with the background
                let stroke = &stroke.as_ref().map(|st| Stroke { color: blend(st.color, fig.bg, *alpha), ..st.clone() });
                let fill = &fill.map(|f| blend(f, fig.bg, *alpha));
                let ip: Vec<[i32; 2]> = pts.iter().map(|q| [e.u(q[0]), e.u(q[1])]).collect();
                let (x0, x1) = (ip.iter().map(|q| q[0]).min().unwrap_or(0), ip.iter().map(|q| q[0]).max().unwrap_or(0));
                let (y0, y1) = (ip.iter().map(|q| q[1]).min().unwrap_or(0), ip.iter().map(|q| q[1]).max().unwrap_or(0));
                let mut b = Vec::new();
                Emf::rect_bytes(&mut b, [x0, y0, x1, y1]);
                b.extend_from_slice(&(ip.len() as u32).to_le_bytes());
                for q in &ip {
                    b.extend_from_slice(&q[0].to_le_bytes());
                    b.extend_from_slice(&q[1].to_le_bytes());
                }
                e.paint(stroke, fill);
                // POLYGON closes and fills; POLYLINE strokes an open line
                e.rec(if *closed || fill.is_some() { 3 } else { 4 }, &b);
                e.unpaint(stroke, fill);
            }
            Prim::Circle { c, r, stroke, fill, alpha } => {
                let stroke = &stroke.as_ref().map(|st| Stroke { color: blend(st.color, fig.bg, *alpha), ..st.clone() });
                let fill = &fill.map(|f| blend(f, fig.bg, *alpha));
                let mut b = Vec::new();
                Emf::rect_bytes(&mut b, [e.u(c[0] - r), e.u(c[1] - r), e.u(c[0] + r), e.u(c[1] + r)]);
                e.paint(stroke, fill);
                e.rec(42, &b); // ELLIPSE
                e.unpaint(stroke, fill);
            }
            Prim::Text { at, rot, runs, family, bold, color } => {
                e.rec(24, &Emf::colorref(*color).to_le_bytes()); // SETTEXTCOLOR
                for r in runs {
                    // EXTCREATEFONTINDIRECTW (object 3) with a LogFont
                    let mut b = Vec::new();
                    b.extend_from_slice(&3u32.to_le_bytes());
                    let esc: i32 = if *rot { 900 } else { 0 };
                    for v in [-(r.size * k).round() as i32, 0, esc, esc, if *bold { 700 } else { 400 }] {
                        b.extend_from_slice(&v.to_le_bytes());
                    }
                    // italic, underline, strike-out, charset (DEFAULT), out precision
                    // (TT), clip precision, quality (ANTIALIASED), pitch and family
                    b.extend_from_slice(&[0, 0, 0, 1, 4, 0, 4, 0]);
                    let mut face = [0u16; 32];
                    for (i, c) in family.gdi().encode_utf16().take(31).enumerate() {
                        face[i] = c;
                    }
                    for c in face {
                        b.extend_from_slice(&c.to_le_bytes());
                    }
                    e.rec(82, &b);
                    e.select(3);
                    let (x, y) = if *rot { (at[0] - r.rise, at[1] - r.dx) } else { (at[0] + r.dx, at[1] - r.rise) };
                    let utf16: Vec<u16> = r.text.encode_utf16().collect();
                    let n = utf16.len() as u32;
                    let str_bytes = (2 * n).div_ceil(4) * 4;
                    let off_string = 76u32;
                    let off_dx = off_string + str_bytes;
                    let mut b = Vec::new();
                    let (px, py) = (e.u(x), e.u(y));
                    Emf::rect_bytes(&mut b, [px, py, px, py]); // Bounds (ignored)
                    b.extend_from_slice(&1u32.to_le_bytes()); // GM_COMPATIBLE
                    b.extend_from_slice(&0f32.to_le_bytes());
                    b.extend_from_slice(&0f32.to_le_bytes());
                    b.extend_from_slice(&px.to_le_bytes());
                    b.extend_from_slice(&py.to_le_bytes());
                    b.extend_from_slice(&n.to_le_bytes());
                    b.extend_from_slice(&off_string.to_le_bytes());
                    b.extend_from_slice(&0u32.to_le_bytes()); // options
                    Emf::rect_bytes(&mut b, [0, 0, -1, -1]);
                    b.extend_from_slice(&off_dx.to_le_bytes());
                    for c in &utf16 {
                        b.extend_from_slice(&c.to_le_bytes());
                    }
                    while b.len() + 8 < off_dx as usize {
                        b.push(0);
                    }
                    // advance of every UTF-16 unit, accumulated so rounding does not drift
                    let mut acc = 0.0f32;
                    let mut prev = 0i32;
                    for ch in r.text.chars() {
                        acc += text_width(*family, *bold, &ch.to_string(), r.size) * k;
                        let now = acc.round() as i32;
                        b.extend_from_slice(&((now - prev).max(0) as u32).to_le_bytes());
                        prev = now;
                        if ch.len_utf16() == 2 {
                            b.extend_from_slice(&0u32.to_le_bytes());
                        }
                    }
                    e.rec(84, &b);
                    e.select(0x8000_000D); // SYSTEM_FONT
                    e.delete(3);
                }
            }
        }
    }
    e.rec(14, &[0, 0, 0, 0, 16, 0, 0, 0, 20, 0, 0, 0]); // EOF
    let bytes = e.out.len() as u32;
    let records = e.records;
    e.out[48..52].copy_from_slice(&bytes.to_le_bytes());
    e.out[52..56].copy_from_slice(&records.to_le_bytes());
    e.out
}

// ------------------------------------------------------------------ formats

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Format {
    #[default]
    Svg,
    Pdf,
    Emf,
    Png,
    Jpeg,
}

impl Format {
    pub const ALL: [Format; 5] = [Format::Svg, Format::Pdf, Format::Emf, Format::Png, Format::Jpeg];
    pub fn ext(self) -> &'static str {
        match self {
            Format::Svg => "svg",
            Format::Pdf => "pdf",
            Format::Emf => "emf",
            Format::Png => "png",
            Format::Jpeg => "jpg",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Format::Svg => "SVG (vector)",
            Format::Pdf => "PDF (vector)",
            Format::Emf => "EMF (vector, Word/PowerPoint)",
            Format::Png => "PNG (image)",
            Format::Jpeg => "JPEG (image)",
        }
    }
    pub fn from_ext(e: &str) -> Option<Format> {
        Some(match e.to_ascii_lowercase().as_str() {
            "svg" => Format::Svg,
            "pdf" => Format::Pdf,
            "emf" => Format::Emf,
            "png" => Format::Png,
            "jpg" | "jpeg" => Format::Jpeg,
            _ => return None,
        })
    }
}

/// Encode the figure in a format.
pub fn encode(fig: &Figure, format: Format, dpi: f32, title: &str) -> Result<Vec<u8>, String> {
    Ok(match format {
        Format::Svg => to_svg(fig).into_bytes(),
        Format::Pdf => to_pdf(fig, title),
        Format::Emf => to_emf(fig),
        Format::Png => to_png(fig, dpi)?,
        Format::Jpeg => to_jpeg(fig, dpi)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers written the short way read as the standard formatter writes
    /// them: ties, signs, carries, and values it is not made for.
    #[test]
    fn numbers_as_the_standard_formatter() {
        let check = |v: f32| {
            assert_eq!(f2(v).to_string(), format!("{v:.2}"), "{v:e}");
            assert_eq!(f3(v).to_string(), format!("{v:.3}"), "{v:e}");
        };
        for v in [0.0, -0.0, 0.004, -0.004, 0.005, 0.125, 0.375, -0.125, 0.0625, 0.9995, 9.995, 99.995, 1e9, 9.999e8, 1e20, f32::MAX, f32::MIN_POSITIVE] {
            check(v);
            check(-v);
        }
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            check(v);
        }
        // exact ties
        for k in -4000..4000 {
            check(k as f32 / 16.0);
        }
        // every kind of bit pattern, and the range of coordinates
        let mut x = 1u32;
        for _ in 0..200_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            check(f32::from_bits(x));
            check((x >> 8) as f32 / 16_777_216.0 * 2000.0 - 500.0);
        }
    }

    /// A raster of noise and flat areas, with some transparency.
    fn test_raster(width: u32, height: u32, alpha: bool) -> Raster {
        let mut x = 7u32;
        let mut rgba = Vec::new();
        for y in 0..height {
            for _ in 0..width {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let c = if y / 50 % 2 == 0 { x.to_be_bytes() } else { [200, 30, 90, 255] };
                rgba.extend([c[0], c[1], c[2], if alpha { c[3] } else { 255 }]);
            }
        }
        Raster { width, height, rgba }
    }

    /// PNG data packed in bands reads back as the same pixels.
    #[test]
    fn png_pixels_are_kept() {
        for (w, h) in [(1, 1), (3, 2), (700, 1500), (3000, 97), (400_000, 3)] {
            let r = test_raster(w, h, true);
            let b = png_bytes(&r, 600.0).unwrap();
            let img = image::load_from_memory_with_format(&b, image::ImageFormat::Png).unwrap().into_rgba8();
            assert_eq!(img.dimensions(), (w, h));
            assert!(img.as_raw() == &r.rgba, "{w} x {h}");
        }
    }

    /// A JPEG joined from bands has the pixels of one encoded in one pass.
    #[test]
    fn jpeg_pixels_are_those_of_one_pass() {
        for (w, h, alpha) in [(1, 1, false), (17, 9, true), (700, 1501, true), (3000, 1000, false), (8, 60_000, false), (40_000, 40, false)] {
            let r = test_raster(w, h, alpha);
            let mut whole = Vec::new();
            let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut whole, 95);
            e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(600));
            e.encode_image(&Rows { r: &r, y0: 0, h }).unwrap();
            let b = jpeg_bytes(&r, 600.0).unwrap();
            let read = |b: &[u8]| image::load_from_memory_with_format(b, image::ImageFormat::Jpeg).unwrap().into_rgb8();
            assert!(read(&b) == read(&whole), "{w} x {h}");
            assert_eq!(b[..20], whole[..20], "same resolution header");
        }
    }

    fn sample() -> Figure {
        let mut f = Figure::new(200.0, 120.0, Family::Serif, Some([255, 255, 255]));
        f.path(vec![[10.0, 100.0], [100.0, 20.0], [190.0, 60.0]], false, Some(Stroke { width: 1.0, color: [0, 0, 0], dash: vec![3.0, 2.0] }), None);
        f.circle([100.0, 20.0], 2.0, None, Some([200, 0, 0]));
        f.rich([100.0, 115.0], 8.0, &[Seg::Name("eta_th"), Seg::Text(" [-]")], false, HAlign::Center, [0, 0, 0]);
        f.rich_up([10.0, 60.0], 8.0, &[Seg::Text("T [°C]")], HAlign::Center, [0, 0, 0]);
        f
    }

    /// A combining accent (`Q\u{307}`) takes no room and sits centred
    /// over its letter, above the letter's top.
    #[test]
    fn combining_accent_over_letter() {
        let run = |t: &str| vec![Run { text: t.into(), rise: 0.0, size: 10.0, dx: 0.0 }];
        let bounds = |c: &[Cmd]| {
            c.iter()
                .filter_map(|c| match c {
                    Cmd::M(p) | Cmd::L(p) | Cmd::Q(_, p) => Some(*p),
                    Cmd::Z => None,
                })
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
        };
        for fam in [Family::Serif, Family::Sans] {
            assert_eq!(text_width(fam, false, "Q\u{307}", 10.0), text_width(fam, false, "Q", 10.0));
            let q = text_outline([0.0, 0.0], false, &run("Q"), fam, false);
            let all = text_outline([0.0, 0.0], false, &run("Q\u{307}"), fam, false);
            assert!(all.len() > q.len(), "the font draws the dot");
            let (ql, qh) = bounds(&q);
            let (dl, dh) = bounds(&all[q.len()..]);
            let (qm, dm) = ((ql[0] + qh[0]) / 2.0, (dl[0] + dh[0]) / 2.0);
            assert!((qm - dm).abs() < 0.3, "{fam:?}: centred, {qm} vs {dm}");
            assert!(dh[1] < ql[1], "{fam:?}: above the letter (y down)");
        }
    }

    #[test]
    fn metrics_follow_the_fonts() {
        // Liberation Sans is metric-compatible with Helvetica: "0" is 556/1000 em
        assert!((text_width(Family::Sans, false, "0", 10.0) - 5.56).abs() < 0.02);
        assert!(text_width(Family::Serif, false, "mmm", 10.0) > text_width(Family::Serif, false, "iii", 10.0));
    }

    #[test]
    fn crop_keeps_what_is_drawn() {
        let mut f = Figure::new(500.0, 400.0, Family::Sans, None);
        f.circle([100.0, 200.0], 10.0, None, Some([0, 0, 0]));
        f.circle([300.0, 250.0], 10.0, None, Some([0, 0, 0]));
        f.crop(5.0);
        assert!((f.w - 230.0).abs() < 1e-3 && (f.h - 80.0).abs() < 1e-3, "{} x {}", f.w, f.h);
        let Prim::Circle { c, .. } = &f.prims[0] else { panic!() };
        assert!((c[0] - 15.0).abs() < 1e-3 && (c[1] - 15.0).abs() < 1e-3);
    }

    #[test]
    fn every_format_encodes() {
        let f = sample();
        let svg = to_svg(&f);
        // text as glyph outlines by default, as editable text on request
        assert!(svg.contains("<svg") && svg.contains("stroke-dasharray") && !svg.contains("<text") && svg.contains("Q"));
        let mut ft = f.clone();
        ft.svg_text = true;
        assert!(to_svg(&ft).contains("rotate(-90)"));
        let pdf = to_pdf(&f, "t");
        let s = crate::pdf::inflated(&pdf);
        // glyphs filled as shapes, and the text invisible over them
        assert!(pdf.starts_with(b"%PDF") && s.contains("/F4 8.00 Tf") && s.contains("3 Tr") && s.contains(" c "));
        let emf = to_emf(&f);
        assert_eq!(u32::from_le_bytes(emf[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(emf[48..52].try_into().unwrap()) as usize, emf.len());
        assert_eq!(&emf[40..44], b" EMF");
        let png = to_png(&f, 150.0).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let jpg = to_jpeg(&f, 150.0).unwrap();
        assert_eq!(&jpg[0..2], &[0xFF, 0xD8]);
        let r = rasterize(&f, 1.0).unwrap();
        // some dark pixels: the text and the line were drawn
        assert!(r.rgba.chunks(4).filter(|p| p[0] < 100).count() > 50);
        if let Ok(dir) = std::env::var("DF_FIG_OUT") {
            for fmt in Format::ALL {
                std::fs::write(format!("{dir}/sample.{}", fmt.ext()), encode(&f, fmt, 300.0, "sample").unwrap()).unwrap();
            }
        }
    }
}
