//! Figure export window: format, size, resolution and plot style, with a
//! live preview of the exported result (the figure rasterised exactly as a
//! PNG would be), and Save / Copy.

use crate::clipboard;
use crate::figure::{Family, Figure, Format};
use crate::plotstyle::{LegendLoc, Palette, PlotStyle, Preset};
use eframe::egui::{self, RichText};

pub const COPY_HINT: &str = if clipboard::VECTOR {
    "Copy to the clipboard as a vector drawing (EMF and SVG) and as an image, with the export settings: paste into Word, PowerPoint, Inkscape…"
} else {
    "Copy to the clipboard as an image, with the export settings"
};

/// What a figure's buttons ask for.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Request {
    #[default]
    /// Open the export window.
    Dialog,
    /// Copy with the last settings.
    Copy,
}

/// The figure being exported.
#[derive(Clone, PartialEq, Debug)]
pub enum Target {
    /// Plot of the Plots tab (index).
    Plot(usize),
    /// The cycle diagram.
    Cycle,
    /// A chart of a component's report (component id, chart key).
    Chart(u32, String),
}

impl Target {
    fn is_plot_like(&self) -> bool {
        !matches!(self, Target::Cycle)
    }
}

/// Export settings kept between exports.
#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportOpts {
    pub format: Format,
    /// Resolution of PNG, JPEG and copied images (dots per inch).
    pub dpi: f32,
    /// Plots: the region shown on screen instead of all the data.
    pub zoomed: bool,
    /// Scale of an exported cycle diagram (1: as on the canvas at 100 %).
    pub diagram_scale: f32,
    /// Folder of the last export.
    pub dir: Option<std::path::PathBuf>,
    /// Axis limits set by hand, by figure name: x min, x max, y min, y max,
    /// right y min, right y max (`None`: automatic).
    pub limits: std::collections::BTreeMap<String, Limits>,
    /// Major tick steps set by hand, by figure name: x, y, right y.
    pub steps: std::collections::BTreeMap<String, [Option<f64>; 3]>,
    /// SVG text as editable text instead of glyph outlines.
    pub svg_text: bool,
}

/// Hand-set axis limits of a figure (see [`ExportOpts::limits`]).
pub type Limits = [Option<f64>; 6];

/// A limit as typed: empty for automatic; "," or "." as the decimal sign.
fn parse_limit(s: &str) -> Result<Option<f64>, ()> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    t.replace(',', ".").replace('\u{2212}', "-").parse::<f64>().map(Some).map_err(|_| ())
}

impl Default for ExportOpts {
    fn default() -> Self {
        ExportOpts { format: Format::Pdf, dpi: 600.0, zoomed: false, diagram_scale: 1.0, dir: None, limits: Default::default(), steps: Default::default(), svg_text: false }
    }
}

/// What the window asks the application to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    None,
    /// Apply a preset to the style and every plot.
    Preset(Preset),
    /// An aspect of the style changed: apply it to every series.
    Restyle(crate::plots::StylePart),
    /// Scale the cycle diagram so that the figure is this wide (mm).
    DiagramWidth(f32),
    /// The plot drops its own style for the shared one.
    SharedStyle,
    /// The plot's style becomes the shared style of every plot.
    AllPlots,
}

/// Plot settings shown in the window (per plot, not part of the style).
pub struct PlotFlags {
    pub grid: bool,
    pub legend: bool,
}

pub struct ExportWindow {
    pub target: Target,
    pub name: String,
    pub open: bool,
    tex: Option<egui::TextureHandle>,
    shown: Option<(Figure, f32)>,
    msg: String,
    /// The plot has a right y axis (shows its limits).
    pub y2: bool,
    /// Limits as typed (`None`: not read from the settings yet).
    lim_text: Option<[String; 9]>,
    /// The plot has a style of its own (set by the caller).
    pub own_style: bool,
    /// The window edits the shared style (View > Plot style > Customize),
    /// not the plot's own.
    pub shared: bool,
}

impl ExportWindow {
    pub fn new(target: Target, name: String) -> Self {
        ExportWindow { target, name, open: true, tex: None, shown: None, msg: String::new(), y2: false, lim_text: None, own_style: false, shared: false }
    }
}

/// File-name stem from a figure name.
pub fn stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.trim_matches('_').is_empty() {
        "figure".into()
    } else {
        s
    }
}

/// Ask for a file and write the figure in `format` (or the format of the
/// extension typed). Returns the status message.
pub fn save(fig: &Figure, name: &str, format: Format, opts: &mut ExportOpts) -> Option<String> {
    let mut dlg = rfd::FileDialog::new().add_filter(format.label(), &[format.ext()]).set_file_name(format!("{}.{}", stem(name), format.ext()));
    if let Some(d) = &opts.dir {
        dlg = dlg.set_directory(d);
    }
    let path = dlg.save_file()?;
    let fmt = path.extension().and_then(|e| e.to_str()).and_then(Format::from_ext).unwrap_or(format);
    opts.dir = path.parent().map(|p| p.to_path_buf());
    Some(match crate::figure::encode(fig, fmt, opts.dpi, name).and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string())) {
        Ok(()) => format!("Saved {}", path.display()),
        Err(e) => format!("Could not save {}: {e}", path.display()),
    })
}

/// IEEE figure widths: one column 3.5 in, two columns 7.16 in (IEEE Author
/// Center, "Resolution and Size"); IEEE defines no 1.5-column width, so
/// the one offered is midway between the two.
const IEEE_1: f32 = 3.5 * 25.4;
const IEEE_2: f32 = 7.16 * 25.4;

/// Size buttons of the style's publisher: (label, width in mm, note).
/// Elsevier "Artwork sizing": 90, 140 and 190 mm; Nature "Final
/// submission": 89 mm, 120–136 mm (1.5 columns, where necessary) and 183
/// mm; IEEE as above (the SciencePlots preset is sized as IEEE).
fn widths(p: Preset) -> &'static [(&'static str, f32, &'static str)] {
    match p {
        Preset::Ieee | Preset::Science => &[
            ("1 column", IEEE_1, "IEEE one column, 3.5 in"),
            ("1.5 columns", 0.5 * (IEEE_1 + IEEE_2), "IEEE defines only one and two columns: this is midway (5.33 in), for a figure set across the page"),
            ("2 columns", IEEE_2, "IEEE two columns (page width), 7.16 in"),
        ],
        Preset::Nature => &[
            ("1 column", 89.0, "Nature single column"),
            ("1.5 columns", 120.0, "Nature column-and-a-half, where necessary (120 to 136 mm)"),
            ("2 columns", 183.0, "Nature double column"),
        ],
        Preset::Elsevier => {
            &[("1 column", 90.0, "Elsevier single column"), ("1.5 columns", 140.0, "Elsevier 1.5 column"), ("2 columns", 190.0, "Elsevier double column (full width)")]
        }
        Preset::Presentation => &[("Half slide", 160.0, ""), ("Full slide", 300.0, "")],
        Preset::Classic => &[("Small", 90.0, ""), ("Medium", 120.0, ""), ("Large", 180.0, "")],
    }
}

/// Show the window. `fig` is the figure with the current settings (built by
/// the caller every frame); `flags` the plot's grid and legend.
pub fn show(ctx: &egui::Context, w: &mut ExportWindow, fig: Option<&Figure>, opts: &mut ExportOpts, style: &mut PlotStyle, flags: Option<&mut PlotFlags>) -> Action {
    let mut action = Action::None;
    let mut open = w.open;
    let title = format!("Export figure: {}", w.name);
    egui::Window::new(title).id(egui::Id::NULL.with("export_window")).open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
        egui::Panel::left("export_opts").resizable(false).exact_size(330.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                action = controls(ui, w, opts, style, flags);
                ui.separator();
                ui.horizontal(|ui| {
                    let ok = fig.is_some();
                    if ui.add_enabled(ok, egui::Button::new(RichText::new(format!("Save as {}…", opts.format.ext().to_uppercase())).strong())).clicked() {
                        if let Some(m) = fig.and_then(|f| save(f, &w.name, opts.format, opts)) {
                            w.msg = m;
                        }
                    }
                    if ui.add_enabled(ok, egui::Button::new("Copy")).on_hover_text(COPY_HINT).clicked() {
                        if let Some(f) = fig {
                            w.msg = clipboard::copy(ctx, f, opts.dpi, true).map(|s| s.to_string()).unwrap_or_else(|e| format!("Could not copy: {e}"));
                        }
                    }
                    if clipboard::VECTOR && ui.add_enabled(ok, egui::Button::new("Copy as image")).clicked() {
                        if let Some(f) = fig {
                            w.msg = clipboard::copy(ctx, f, opts.dpi, false).map(|s| s.to_string()).unwrap_or_else(|e| format!("Could not copy: {e}"));
                        }
                    }
                });
                if !w.msg.is_empty() {
                    ui.label(RichText::new(&w.msg).weak());
                }
            });
        });
        egui::CentralPanel::default().show(ui, |ui| preview(ui, w, fig));
    });
    w.open = open;
    action
}

fn controls(ui: &mut egui::Ui, w: &mut ExportWindow, opts: &mut ExportOpts, style: &mut PlotStyle, flags: Option<&mut PlotFlags>) -> Action {
    let mut action = Action::None;
    egui::Grid::new("export_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Format");
        egui::ComboBox::from_id_salt("exp_fmt").width(190.0).selected_text(opts.format.label()).show_ui(ui, |ui| {
            for f in Format::ALL {
                ui.selectable_value(&mut opts.format, f, f.label());
            }
        });
        ui.end_row();
        if opts.format == Format::Svg {
            ui.label("");
            ui.checkbox(&mut opts.svg_text, "Editable text").on_hover_text(
                "Off (default): text as shapes, the same in every program. On: text that Inkscape or Illustrator can edit, shown in the fonts installed where the file is opened (Times New Roman or Arial, else a substitute, which can change sizes and placement)",
            );
            ui.end_row();
        }
        ui.label("Resolution");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut opts.dpi).range(72.0..=1200.0).speed(5.0).suffix(" dpi"));
            for d in [300.0, 600.0] {
                if ui.small_button(format!("{d:.0}")).clicked() {
                    opts.dpi = d;
                }
            }
        })
        .response
        .on_hover_text("PNG, JPEG and copied images. Journals ask for 300 dpi (photos) to 600–1000 dpi (line art); vector formats have no resolution.");
        ui.end_row();
        if w.target.is_plot_like() {
            ui.label("Size");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut style.width_mm).range(30.0..=400.0).speed(0.5).suffix(" mm"));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut style.height_mm).range(20.0..=400.0).speed(0.5).suffix(" mm"));
            });
            ui.end_row();
            ui.label("");
            ui.horizontal_wrapped(|ui| {
                for (label, mm, note) in widths(style.preset) {
                    let sep = if note.is_empty() { "" } else { ": " };
                    if ui.small_button(*label).on_hover_text(format!("{mm:.1} mm wide, height 3/4 of the width{sep}{note}")).clicked() {
                        style.width_mm = *mm;
                        style.height_mm = (mm * 0.75 * 10.0).round() / 10.0;
                    }
                }
            });
            ui.end_row();
        } else {
            ui.label("Scale");
            let mut pct = opts.diagram_scale * 100.0;
            if ui
                .add(egui::DragValue::new(&mut pct).range(20.0..=400.0).speed(1.0).suffix(" %"))
                .on_hover_text(
                    "100 %: text at the sizes of the canvas (component labels 8 pt). The size follows the diagram; a vector figure can also be scaled where it is placed",
                )
                .changed()
            {
                opts.diagram_scale = pct / 100.0;
            }
            ui.end_row();
            // the column widths of the style's journal: the scale that
            // makes the figure that wide (text scales with it)
            ui.label("");
            ui.horizontal_wrapped(|ui| {
                for (label, mm, note) in widths(style.preset) {
                    let sep = if note.is_empty() { "" } else { ": " };
                    if ui.small_button(*label).on_hover_text(format!("Scale the diagram to {mm:.1} mm wide{sep}{note}")).clicked() {
                        action = Action::DiagramWidth(*mm);
                    }
                }
            });
            ui.end_row();
        }
        if matches!(w.target, Target::Plot(_)) {
            ui.label("Region");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut opts.zoomed, false, "All data");
                ui.selectable_value(&mut opts.zoomed, true, "As zoomed on screen");
            });
            ui.end_row();
        }
        if w.target.is_plot_like() {
            limit_rows(ui, w, opts);
        }
    });
    if !w.target.is_plot_like() {
        return action;
    }
    ui.add_space(4.0);
    if matches!(w.target, Target::Plot(_)) && !w.shared {
        ui.horizontal(|ui| {
            ui.strong("Style of this plot");
            if ui
                .add_enabled(w.own_style, egui::Button::new("Use shared").small())
                .on_hover_text("Drop this plot's own style: it follows View > Plot style again, like the other plots")
                .clicked()
            {
                action = Action::SharedStyle;
            }
            if ui
                .small_button("Apply to all plots")
                .on_hover_text("Make this style the shared one (View > Plot style) and use it in every plot, dropping their own styles")
                .clicked()
            {
                action = Action::AllPlots;
            }
        });
        ui.label(
            RichText::new(if w.own_style {
                "Its own: changes here apply to this plot only, on screen and exported."
            } else {
                "Shared (View > Plot style) until you change something here: then this plot keeps its own copy, and the other plots are left as they are."
            })
            .small()
            .weak(),
        );
    } else {
        ui.strong("Style");
        ui.label(RichText::new("Shared by the plots without a style of their own (View > Plot style).").small().weak());
    }
    egui::Grid::new("style_grid").num_columns(2).spacing([8.0, 5.0]).show(ui, |ui| {
        ui.label("Preset");
        egui::ComboBox::from_id_salt("exp_preset")
            .width(190.0)
            .selected_text(style.preset.label())
            .show_ui(ui, |ui| {
                for p in Preset::ALL {
                    if ui.selectable_label(style.preset == p, p.label()).on_hover_text(p.hint()).clicked() {
                        action = Action::Preset(p);
                    }
                }
            })
            .response
            .on_hover_text(if matches!(w.target, Target::Plot(_)) && !w.shared {
                "Applies the preset's size, fonts, colours, lines and markers to this plot and its series"
            } else {
                "Applies the preset's colours, lines and markers to every series of the plots that use the shared style"
            });
        ui.end_row();
        ui.label("Colours");
        egui::ComboBox::from_id_salt("exp_pal").width(190.0).selected_text(style.palette.label()).show_ui(ui, |ui| {
            for p in Palette::ALL {
                if ui.selectable_value(&mut style.palette, p, p.label()).clicked() {
                    action = Action::Restyle(crate::plots::StylePart::Colours);
                }
            }
        });
        ui.end_row();
        ui.label("Series");
        ui.horizontal(|ui| {
            if ui.checkbox(&mut style.cycle_lines, "cycle lines").on_hover_text("Solid, dashed, dotted, dash-dot: tells series apart in greyscale").changed() {
                action = Action::Restyle(crate::plots::StylePart::Lines);
            }
            if ui.checkbox(&mut style.cycle_markers, "cycle markers").changed() {
                action = Action::Restyle(crate::plots::StylePart::Markers);
            }
        });
        ui.end_row();
        ui.label("Typeface");
        egui::ComboBox::from_id_salt("exp_font").width(190.0).selected_text(style.family.label()).show_ui(ui, |ui| {
            for f in [Family::Serif, Family::Sans] {
                ui.selectable_value(&mut style.family, f, f.label());
            }
        });
        ui.end_row();
        ui.label("Font size");
        ui.add(egui::DragValue::new(&mut style.font_pt).range(5.0..=28.0).speed(0.1).suffix(" pt"));
        ui.end_row();
        ui.label("Lines");
        ui.horizontal(|ui| {
            if ui.add(egui::DragValue::new(&mut style.line_pt).range(0.25..=6.0).speed(0.05).prefix("series ").suffix(" pt")).changed() {
                action = Action::Restyle(crate::plots::StylePart::Widths);
            }
            ui.add(egui::DragValue::new(&mut style.axes_pt).range(0.25..=3.0).speed(0.05).prefix("axes ").suffix(" pt"));
        });
        ui.end_row();
        ui.label("Markers");
        ui.horizontal(|ui| {
            if ui.checkbox(&mut style.markers, "").changed() {
                action = Action::Restyle(crate::plots::StylePart::Markers);
            }
            if ui.add_enabled(style.markers, egui::DragValue::new(&mut style.marker_pt).range(0.5..=8.0).speed(0.05).prefix("radius ").suffix(" pt")).changed() {
                action = Action::Restyle(crate::plots::StylePart::MarkerSize);
            }
        });
        ui.end_row();
        ui.label("Ticks");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut style.ticks_in, true, "in");
            ui.selectable_value(&mut style.ticks_in, false, "out");
            ui.checkbox(&mut style.minor_ticks, "minor");
            ui.checkbox(&mut style.mirror_ticks, "all sides");
        });
        ui.end_row();
        ui.label("Legend");
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("exp_leg").width(110.0).selected_text(style.legend_loc.label()).show_ui(ui, |ui| {
                for l in LegendLoc::ALL {
                    // choosing a place also brings back legends dragged by hand
                    if ui.selectable_value(&mut style.legend_loc, l, l.label()).clicked() {
                        action = Action::Restyle(crate::plots::StylePart::LegendPlace);
                    }
                }
            });
            ui.checkbox(&mut style.legend_frame, "frame");
        });
        ui.end_row();
        ui.label("Legend size");
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = 80.0;
            ui.add(egui::Slider::new(&mut style.legend_scale, 0.5..=2.0).fixed_decimals(2).suffix("×")).on_hover_text("Size of the legend text, relative to the default");
        });
        ui.end_row();
        ui.label("Legend box");
        ui.horizontal(|ui| {
            let bg = style.ink().bg;
            colour_or_auto(ui, &mut style.legend_color, bg, "Background colour of the legend (auto: the figure background)");
            ui.spacing_mut().slider_width = 80.0;
            ui.add(egui::Slider::new(&mut style.legend_alpha, 0.0..=1.0).fixed_decimals(2)).on_hover_text("0: transparent, the curves show through; 1: opaque");
        });
        ui.end_row();
        ui.label("Grid");
        ui.horizontal(|ui| {
            let gc = style.ink().grid;
            colour_or_auto(ui, &mut style.grid_color, gc, "Colour of the grid lines (auto: light grey)");
            ui.spacing_mut().slider_width = 80.0;
            ui.add(egui::Slider::new(&mut style.grid_alpha, 0.0..=1.0).fixed_decimals(2));
        });
        ui.end_row();
        ui.label("Labels");
        ui.horizontal(|ui| {
            ui.checkbox(&mut style.label_leaders, "leader lines")
                .on_hover_text("A thin line from a label moved away from its point (to dodge other labels, curves or the frame) back to the point");
            ui.checkbox(&mut style.label_boxes, "boxes").on_hover_text("Labels on a filled box with a thin border, to read them over curves and the grid");
        });
        ui.end_row();
        ui.label("Label size");
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = 80.0;
            ui.add(egui::Slider::new(&mut style.label_scale, 0.5..=2.0).fixed_decimals(2).suffix("×"))
                .on_hover_text("Size of labels, names and annotations (data labels, state numbers, values), relative to the default");
        });
        ui.end_row();
        ui.label("Background");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut style.dark, false, "white");
            ui.selectable_value(&mut style.dark, true, "dark");
        });
        ui.end_row();
        if let Some(f) = flags {
            ui.label("This plot");
            ui.horizontal(|ui| {
                ui.checkbox(&mut f.grid, "grid");
                ui.checkbox(&mut f.legend, "legend");
            });
            ui.end_row();
        }
    });
    action
}

/// A colour button with an "auto" check: unchecked, `c` is `None` and the
/// button shows `auto` greyed out.
fn colour_or_auto(ui: &mut egui::Ui, c: &mut Option<[u8; 3]>, auto: [u8; 3], hint: &str) {
    let mut on = c.is_none();
    if ui.checkbox(&mut on, "auto").on_hover_text(hint).changed() {
        *c = if on { None } else { Some(auto) };
    }
    let mut v = c.unwrap_or(auto);
    if ui.add_enabled_ui(!on, |ui| crate::colour_ui::edit_srgb(ui, &mut v)).inner.changed() {
        *c = Some(v);
    }
}

/// Rows of axis limits: min and max of each axis, empty for automatic.
fn limit_rows(ui: &mut egui::Ui, w: &mut ExportWindow, opts: &mut ExportOpts) {
    let cur = opts.limits.get(&w.name).copied().unwrap_or_default();
    let cur_steps = opts.steps.get(&w.name).copied().unwrap_or_default();
    let show = |v: Option<f64>| v.map(|x| format!("{x}")).unwrap_or_default();
    let text = w.lim_text.get_or_insert_with(|| std::array::from_fn(|i| if i < 6 { show(cur[i]) } else { show(cur_steps[i - 6]) }));
    let (mut lim, mut steps) = (cur, cur_steps);
    let axes: &[(&str, usize)] = if w.y2 { &[("x axis", 0), ("y axis", 1), ("Right y axis", 2)] } else { &[("x axis", 0), ("y axis", 1)] };
    for (name, a) in axes {
        ui.label(*name).on_hover_text(
            "From, to and major tick step. Empty: automatic (all the data or the zoomed region, and round steps). Each value can be set alone; \",\" or \".\" as the decimal sign. The step applies to linear axes.",
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (j, hint, width) in [(2 * a, "auto", 58.0), (2 * a + 1, "auto", 58.0), (6 + a, "auto", 50.0)] {
                if j == 2 * a + 1 {
                    ui.label("to");
                } else if j == 6 + a {
                    ui.label("step");
                }
                let ok = parse_limit(&text[j]);
                let mut te = egui::TextEdit::singleline(&mut text[j]).hint_text(hint).desired_width(width);
                if ok.is_err() {
                    te = te.text_color(egui::Color32::from_rgb(220, 60, 60));
                }
                ui.add(te);
                if let Ok(v) = parse_limit(&text[j]) {
                    if j < 6 {
                        lim[j] = v;
                    } else {
                        // a step must be positive
                        steps[j - 6] = v.map(f64::abs).filter(|s| *s > 0.0);
                    }
                }
            }
        });
        ui.end_row();
    }
    if lim.iter().chain(&steps).any(Option::is_some) {
        ui.label("");
        if ui.small_button("All automatic").clicked() {
            lim = [None; 6];
            steps = [None; 3];
            *text = Default::default();
        }
        ui.end_row();
    }
    if lim != cur {
        if lim.iter().all(Option::is_none) {
            opts.limits.remove(&w.name);
        } else {
            opts.limits.insert(w.name.clone(), lim);
        }
    }
    if steps != cur_steps {
        if steps.iter().all(Option::is_none) {
            opts.steps.remove(&w.name);
        } else {
            opts.steps.insert(w.name.clone(), steps);
        }
    }
}

fn preview(ui: &mut egui::Ui, w: &mut ExportWindow, fig: Option<&Figure>) {
    let Some(fig) = fig else {
        ui.centered_and_justified(|ui| ui.label("Nothing to export yet."));
        return;
    };
    // a fixed-size box: the window grows to its content, so the preview must
    // not size itself from the space it is given
    let avail = egui::vec2(620.0, 470.0);
    ui.set_min_size(avail + egui::vec2(16.0, 40.0));
    let s = (avail.x / fig.w).min(avail.y / fig.h).clamp(0.2, 4.0);
    let ppp = ui.ctx().pixels_per_point();
    let changed = w.shown.as_ref().is_none_or(|(f, k)| f != fig || (k - s).abs() > 1e-3);
    if changed || w.tex.is_none() {
        if let Some(r) = crate::figure::rasterize(fig, s * ppp) {
            let img = egui::ColorImage::from_rgba_unmultiplied([r.width as usize, r.height as usize], &r.rgba);
            match &mut w.tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => w.tex = Some(ui.ctx().load_texture("export_preview", img, egui::TextureOptions::LINEAR)),
            }
        }
        w.shown = Some((fig.clone(), s));
    }
    ui.label(
        RichText::new(format!(
            "{:.1} × {:.1} mm · preview at {:.0} % of the printed size",
            fig.w / 72.0 * 25.4,
            fig.h / 72.0 * 25.4,
            // a screen shows about 96 points per inch, a figure has 72
            s * 72.0 / 96.0 * 100.0
        ))
        .small()
        .weak(),
    );
    ui.add_space(4.0);
    if let Some(t) = &w.tex {
        let size = egui::vec2(fig.w * s, fig.h * s);
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(size + egui::vec2(8.0, 8.0), egui::Sense::hover());
            ui.painter().rect_filled(rect.translate(egui::vec2(2.0, 2.0)), 2.0, egui::Color32::from_black_alpha(60));
            ui.painter().image(t.id(), rect.shrink(4.0), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::parse_limit;

    /// Every journal preset offers one, one and a half and two columns, at
    /// the publishers' widths.
    #[test]
    fn column_widths() {
        use crate::plotstyle::Preset;
        let mm = |p: Preset| super::widths(p).iter().map(|w| (w.0, (w.1 * 10.0).round() / 10.0)).collect::<Vec<_>>();
        assert_eq!(mm(Preset::Ieee), [("1 column", 88.9), ("1.5 columns", 135.4), ("2 columns", 181.9)]);
        assert_eq!(mm(Preset::Science), mm(Preset::Ieee));
        assert_eq!(mm(Preset::Nature), [("1 column", 89.0), ("1.5 columns", 120.0), ("2 columns", 183.0)]);
        assert_eq!(mm(Preset::Elsevier), [("1 column", 90.0), ("1.5 columns", 140.0), ("2 columns", 190.0)]);
        // each preset starts at its one-column width
        for p in [Preset::Ieee, Preset::Science, Preset::Nature, Preset::Elsevier] {
            assert!((crate::plotstyle::PlotStyle::preset(p).width_mm - super::widths(p)[0].1).abs() < 0.05, "{p:?}");
        }
    }

    #[test]
    fn limits_as_typed() {
        assert_eq!(parse_limit(""), Ok(None));
        assert_eq!(parse_limit(" auto "), Ok(None));
        assert_eq!(parse_limit("0,5"), Ok(Some(0.5)));
        assert_eq!(parse_limit("-1000"), Ok(Some(-1000.0)));
        assert_eq!(parse_limit("1e3"), Ok(Some(1000.0)));
        assert!(parse_limit("abc").is_err());
    }
}
