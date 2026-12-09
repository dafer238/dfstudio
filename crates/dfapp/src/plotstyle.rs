//! Plot styles: journal presets in the manner of SciencePlots (Garrett,
//! 2021, https://github.com/garrettj403/SciencePlots) and colour cycles. A
//! style sets how plots look in the app (colours, line and marker kinds,
//! widths, background, grid) and how they are exported (typeface, font
//! size, ticks, figure size).
//!
//! Figure sizes follow the publishers' artwork guidelines: IEEE one column
//! 3.5 in (88.9 mm), two columns 7.16 in (181.9 mm), no 1.5 columns;
//! Elsevier one column 90 mm, 1.5 columns 140 mm, two columns 190 mm;
//! Nature one column 89 mm, 1.5 columns 120–136 mm, two columns 183 mm
//! (see `export_ui::widths`). Paul Tol's
//! colour schemes (Tol, 2021, "Colour Schemes", SRON/EPS/TN/09-002) and the
//! Okabe & Ito (2008) palette remain distinguishable with colour-vision
//! deficiencies.

use crate::figure::Family;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Preset {
    #[default]
    Ieee,
    Science,
    Nature,
    Elsevier,
    Presentation,
    /// The look of DeltaF Studio 1.5 and earlier.
    Classic,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::Ieee, Preset::Science, Preset::Nature, Preset::Elsevier, Preset::Presentation, Preset::Classic];
    pub fn label(self) -> &'static str {
        match self {
            Preset::Ieee => "IEEE",
            Preset::Science => "Science (SciencePlots)",
            Preset::Nature => "Nature",
            Preset::Elsevier => "Elsevier (Energy, Applied Energy…)",
            Preset::Presentation => "Presentation (slides, posters)",
            Preset::Classic => "Classic DeltaF Studio",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Preset::Ieee => {
                "Times 8 pt, one column 88.9 mm (3.5 in; two columns 181.9 mm, 7.16 in); black, red, blue, green with solid, dashed, dotted and dash-dot lines so curves stay apart in greyscale print"
            }
            Preset::Science => "Serif 9 pt, 88.9 × 66.7 mm; SciencePlots colours; ticks inside on all four sides",
            Preset::Nature => "Sans serif 7 pt, one column 89 mm (1.5 columns 120 to 136 mm, two 183 mm)",
            Preset::Elsevier => "Arial 8 pt, one column 90 mm (1.5 columns 140 mm, two 190 mm); Paul Tol's bright colours",
            Preset::Presentation => "Sans serif 14 pt, thick lines, 160 × 100 mm, grid",
            Preset::Classic => "Okabe–Ito colours, grid, the look of DeltaF Studio 1.5",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Palette {
    #[default]
    Ieee,
    Science,
    Bright,
    Vibrant,
    Muted,
    HighContrast,
    HighVis,
    Retro,
    OkabeIto,
    Grey,
}

impl Palette {
    pub const ALL: [Palette; 10] = [
        Palette::Ieee,
        Palette::Science,
        Palette::Bright,
        Palette::Vibrant,
        Palette::Muted,
        Palette::HighContrast,
        Palette::HighVis,
        Palette::Retro,
        Palette::OkabeIto,
        Palette::Grey,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Palette::Ieee => "IEEE (black, red, blue, green)",
            Palette::Science => "Science",
            Palette::Bright => "Bright (Tol)",
            Palette::Vibrant => "Vibrant (Tol)",
            Palette::Muted => "Muted (Tol)",
            Palette::HighContrast => "High contrast (Tol)",
            Palette::HighVis => "High visibility",
            Palette::Retro => "Retro",
            Palette::OkabeIto => "Okabe–Ito",
            Palette::Grey => "Greyscale",
        }
    }
    pub fn colors(self) -> &'static [[u8; 3]] {
        match self {
            Palette::Ieee => &[[0, 0, 0], [255, 0, 0], [0, 0, 255], [0, 128, 0]],
            Palette::Science => &[[0x0C, 0x5D, 0xA5], [0x00, 0xB9, 0x45], [0xFF, 0x95, 0x00], [0xFF, 0x2C, 0x00], [0x84, 0x5B, 0x97], [0x47, 0x47, 0x47], [0x9E, 0x9E, 0x9E]],
            Palette::Bright => &[[0x44, 0x77, 0xAA], [0xEE, 0x66, 0x77], [0x22, 0x88, 0x33], [0xCC, 0xBB, 0x44], [0x66, 0xCC, 0xEE], [0xAA, 0x33, 0x77], [0xBB, 0xBB, 0xBB]],
            Palette::Vibrant => &[[0xEE, 0x77, 0x33], [0x00, 0x77, 0xBB], [0x33, 0xBB, 0xEE], [0xEE, 0x33, 0x77], [0xCC, 0x33, 0x11], [0x00, 0x99, 0x88], [0xBB, 0xBB, 0xBB]],
            Palette::Muted => &[
                [0xCC, 0x66, 0x77],
                [0x33, 0x22, 0x88],
                [0xDD, 0xCC, 0x77],
                [0x11, 0x77, 0x33],
                [0x88, 0xCC, 0xEE],
                [0x88, 0x22, 0x55],
                [0x44, 0xAA, 0x99],
                [0x99, 0x99, 0x33],
                [0xAA, 0x44, 0x99],
            ],
            Palette::HighContrast => &[[0x00, 0x44, 0x88], [0xDD, 0xAA, 0x33], [0xBB, 0x55, 0x66]],
            Palette::HighVis => &[[0x0D, 0x49, 0xFB], [0xE6, 0x09, 0x1C], [0x26, 0xEB, 0x47], [0x89, 0x36, 0xDF], [0xFE, 0xC3, 0x2D], [0x25, 0xD7, 0xFD]],
            Palette::Retro => &[[0x41, 0x65, 0xC0], [0xE7, 0x70, 0xA2], [0x5A, 0xC3, 0xBE], [0x69, 0x69, 0x69], [0xF7, 0x9A, 0x1E], [0xBA, 0x7D, 0xCD]],
            Palette::OkabeIto => &[[0, 114, 178], [213, 94, 0], [0, 158, 115], [204, 121, 167], [230, 159, 0], [86, 180, 233], [240, 228, 66], [0, 0, 0]],
            Palette::Grey => &[[0, 0, 0], [90, 90, 90], [150, 150, 150], [40, 40, 40], [120, 120, 120]],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum LegendLoc {
    /// The corner with the fewest data points under it.
    #[default]
    Best,
    UpperRight,
    UpperLeft,
    LowerLeft,
    LowerRight,
    /// To the right of the axes.
    Outside,
    /// Midway along an edge of the axes.
    UpperCenter,
    LowerCenter,
    CenterLeft,
    CenterRight,
}

impl LegendLoc {
    pub const ALL: [LegendLoc; 10] = [
        LegendLoc::Best,
        LegendLoc::UpperLeft,
        LegendLoc::UpperCenter,
        LegendLoc::UpperRight,
        LegendLoc::CenterLeft,
        LegendLoc::CenterRight,
        LegendLoc::LowerLeft,
        LegendLoc::LowerCenter,
        LegendLoc::LowerRight,
        LegendLoc::Outside,
    ];
    pub fn label(self) -> &'static str {
        match self {
            LegendLoc::Best => "Best",
            LegendLoc::UpperRight => "Upper right",
            LegendLoc::UpperLeft => "Upper left",
            LegendLoc::LowerLeft => "Lower left",
            LegendLoc::LowerRight => "Lower right",
            LegendLoc::Outside => "Outside, right",
            LegendLoc::UpperCenter => "Upper centre",
            LegendLoc::LowerCenter => "Lower centre",
            LegendLoc::CenterLeft => "Centre left",
            LegendLoc::CenterRight => "Centre right",
        }
    }
    /// Top-left corner of a `w` x `h` legend inside the box `[l, t, r, b]`
    /// (y down), `inset` from its edges; `None` for Best and Outside.
    pub fn place(self, b: [f32; 4], w: f32, h: f32, inset: f32) -> Option<[f32; 2]> {
        let [l, t, r, bot] = b;
        let (x0, xm, x1) = (l + inset, 0.5 * (l + r - w), r - inset - w);
        let (y0, ym, y1) = (t + inset, 0.5 * (t + bot - h), bot - inset - h);
        Some(match self {
            LegendLoc::UpperLeft => [x0, y0],
            LegendLoc::UpperCenter => [xm, y0],
            LegendLoc::UpperRight => [x1, y0],
            LegendLoc::CenterLeft => [x0, ym],
            LegendLoc::CenterRight => [x1, ym],
            LegendLoc::LowerLeft => [x0, y1],
            LegendLoc::LowerCenter => [xm, y1],
            LegendLoc::LowerRight => [x1, y1],
            LegendLoc::Best | LegendLoc::Outside => return None,
        })
    }
    /// matplotlib's `loc` of the legend (`Outside`: anchored at the right of the axes).
    pub fn mpl(self) -> &'static str {
        match self {
            LegendLoc::Best => "best",
            LegendLoc::UpperRight => "upper right",
            LegendLoc::UpperLeft => "upper left",
            LegendLoc::LowerLeft => "lower left",
            LegendLoc::LowerRight => "lower right",
            LegendLoc::UpperCenter => "upper center",
            LegendLoc::LowerCenter => "lower center",
            LegendLoc::CenterLeft => "center left",
            LegendLoc::CenterRight => "center right",
            LegendLoc::Outside => "upper left",
        }
    }
}

/// How plots look, in the app and when exported.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlotStyle {
    /// Preset the style started from (fields may have been changed since).
    pub preset: Preset,
    pub palette: Palette,
    /// New series cycle the line kind (solid, dashed, dotted, dash-dot).
    pub cycle_lines: bool,
    /// New series get markers.
    pub markers: bool,
    /// New series cycle the marker shape.
    pub cycle_markers: bool,
    pub family: Family,
    /// Font size of the exported figure (pt).
    pub font_pt: f32,
    /// Line width of new series (pt).
    pub line_pt: f32,
    /// Marker radius of new series (pt).
    pub marker_pt: f32,
    /// Width of the axes frame and ticks (pt).
    pub axes_pt: f32,
    pub ticks_in: bool,
    pub minor_ticks: bool,
    /// Ticks on the top and right axes too.
    pub mirror_ticks: bool,
    /// Grid of new plots.
    pub grid: bool,
    pub legend_frame: bool,
    pub legend_loc: LegendLoc,
    /// Exported figure size (mm).
    pub width_mm: f32,
    pub height_mm: f32,
    /// Dark background (white text and axes).
    pub dark: bool,
    /// Grid colour; `None`: the light grey (dark grey on dark) of the theme.
    pub grid_color: Option<[u8; 3]>,
    /// Grid opacity (0 to 1).
    pub grid_alpha: f32,
    /// Legend background; `None`: the plot background.
    pub legend_color: Option<[u8; 3]>,
    /// Legend background opacity (0: curves show through, 1: opaque).
    pub legend_alpha: f32,
    /// Labels moved away from their point are joined to it by a thin line.
    pub label_leaders: bool,
    /// Labels on a box with a thin border.
    pub label_boxes: bool,
    /// Size of the legend text, relative to its default (0.9 of the font).
    pub legend_scale: f32,
    /// Size of labels and annotations, relative to their default.
    pub label_scale: f32,
}

impl Default for PlotStyle {
    fn default() -> Self {
        PlotStyle::preset(Preset::default())
    }
}

/// Colours of the background, text and axes, and grid.
pub struct Ink {
    pub bg: [u8; 3],
    pub fg: [u8; 3],
    pub grid: [u8; 3],
    /// Saturation dome, isobars and other reference curves.
    pub aux: [u8; 3],
}

impl PlotStyle {
    pub fn preset(p: Preset) -> Self {
        let base = PlotStyle {
            preset: p,
            palette: Palette::Science,
            cycle_lines: false,
            markers: true,
            cycle_markers: false,
            family: Family::Serif,
            font_pt: 9.0,
            line_pt: 1.0,
            marker_pt: 1.8,
            axes_pt: 0.5,
            ticks_in: true,
            minor_ticks: true,
            mirror_ticks: true,
            grid: false,
            legend_frame: false,
            legend_loc: LegendLoc::Best,
            width_mm: 88.9,
            height_mm: 66.7,
            dark: false,
            grid_color: None,
            grid_alpha: 1.0,
            legend_color: None,
            legend_alpha: 1.0,
            label_leaders: true,
            label_boxes: false,
            legend_scale: 1.0,
            label_scale: 1.0,
        };
        match p {
            Preset::Ieee => PlotStyle { palette: Palette::Ieee, cycle_lines: true, cycle_markers: true, font_pt: 8.0, ..base },
            Preset::Science => base,
            Preset::Nature => PlotStyle { family: Family::Sans, font_pt: 7.0, line_pt: 0.8, marker_pt: 1.5, width_mm: 89.0, height_mm: 66.75, ..base },
            Preset::Elsevier => PlotStyle { palette: Palette::Bright, family: Family::Sans, font_pt: 8.0, width_mm: 90.0, height_mm: 67.5, ..base },
            Preset::Presentation => PlotStyle {
                palette: Palette::Vibrant,
                family: Family::Sans,
                font_pt: 14.0,
                line_pt: 2.0,
                marker_pt: 3.5,
                axes_pt: 1.0,
                ticks_in: false,
                minor_ticks: false,
                mirror_ticks: false,
                grid: true,
                legend_frame: true,
                width_mm: 160.0,
                height_mm: 100.0,
                ..base
            },
            Preset::Classic => PlotStyle {
                palette: Palette::OkabeIto,
                family: Family::Sans,
                font_pt: 9.0,
                line_pt: 1.2,
                marker_pt: 2.0,
                axes_pt: 0.6,
                ticks_in: false,
                minor_ticks: false,
                mirror_ticks: false,
                grid: true,
                legend_frame: true,
                width_mm: 120.0,
                height_mm: 80.0,
                ..base
            },
        }
    }

    pub fn ink(&self) -> Ink {
        if self.dark {
            Ink { bg: [30, 30, 30], fg: [230, 230, 230], grid: [70, 70, 70], aux: [150, 150, 150] }
        } else {
            Ink { bg: [255, 255, 255], fg: [0, 0, 0], grid: [222, 222, 222], aux: [110, 110, 110] }
        }
    }

    /// Grid colour as drawn.
    pub fn grid_rgb(&self) -> [u8; 3] {
        self.grid_color.map(|c| self.show(c)).unwrap_or(self.ink().grid)
    }
    /// Legend background as drawn.
    pub fn legend_rgb(&self) -> [u8; 3] {
        self.legend_color.unwrap_or(self.ink().bg)
    }

    /// A series colour as drawn: black and dark greys turn light on a dark
    /// background.
    pub fn show(&self, c: [u8; 3]) -> [u8; 3] {
        let lum = 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
        if self.dark && lum < 60.0 {
            [235 - c[0] / 4, 235 - c[1] / 4, 235 - c[2] / 4]
        } else {
            c
        }
    }

    /// Colour of the `k`-th series.
    pub fn color(&self, k: usize) -> [u8; 3] {
        let c = self.palette.colors();
        c[k % c.len()]
    }

    /// Colour of category `k` of `n` (pie slices, bars coloured one by one,
    /// Sankey nodes): the palette's while it has `n` colours, otherwise the
    /// eight Okabe–Ito colours, so that no two categories share a colour
    /// in short palettes (IEEE: four).
    pub fn cat_color(&self, k: usize, n: usize) -> [u8; 3] {
        let c = self.palette.colors();
        if n <= c.len() {
            c[k % c.len()]
        } else {
            let o = Palette::OkabeIto.colors();
            o[k % o.len()]
        }
    }
}

/// Points to screen pixels for line widths and marker sizes in the app.
pub const SCREEN_PX_PER_PT: f32 = 1.5;
