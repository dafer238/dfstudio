//! Phase equilibrium of binary mixtures: T-x-y diagrams at a pressure,
//! P-x-y diagrams at a temperature, and the phase envelope (bubble and dew
//! curves in P-T) of a mixture of fixed composition. Bubble points are
//! flashes at vapour quality 0 and dew points at quality 1 of CoolProp's
//! multi-fluid Helmholtz mixture model (Kunz & Wagner, 2012, GERG-2008,
//! J. Chem. Eng. Data 57, 3032–3091; Bell et al., 2014, Ind. Eng. Chem.
//! Res. 53, 2498–2508), with the composition swept from one pure fluid to
//! the other: the bubble curve is T (or P) against the liquid mole
//! fraction, the dew curve against the vapour's.

use crate::charts::fmt_val;
use crate::expr::Scope;
use crate::figplot::{owned, Lbl, PlotSpec, SeriesSpec, TextSpec};
use crate::plots::{LineKind, Marker, PlotDef, PlotInputs};
use crate::plotstyle::PlotStyle;
use dfcore::props::backend;
use dfcore::units::Dim;
use eframe::egui::{self, RichText};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum VleMode {
    /// T against x, y at a pressure.
    #[default]
    Txy,
    /// P against x, y at a temperature.
    Pxy,
    /// Bubble and dew curves in P-T at a composition.
    Envelope,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VleOpts {
    pub a: String,
    pub b: String,
    pub mode: VleMode,
    /// Pressure (T-x-y), temperature (P-x-y) or mole fraction of the first
    /// fluid (envelope), as an expression in the display units.
    pub at: String,
    pub points: usize,
    pub bubble: [u8; 3],
    pub dew: [u8; 3],
    /// Opacities of the bubble and dew curves.
    pub alpha: [f32; 2],
    /// Envelope: vapour-pressure curves of the pure fluids.
    pub pure: bool,
    /// Points of the model drawn over the diagram: (label, x, y)
    /// expressions in the axes' units.
    pub marks: Vec<(String, String, String)>,
}

impl Default for VleOpts {
    fn default() -> Self {
        VleOpts {
            a: "CO2".into(),
            b: "Propane".into(),
            mode: VleMode::Txy,
            at: String::new(),
            points: 40,
            bubble: [0, 114, 178],
            dew: [213, 94, 0],
            alpha: [1.0; 2],
            pure: true,
            marks: Vec::new(),
        }
    }
}

fn mix(a: &str, b: &str, x: f64) -> String {
    if x >= 1.0 - 1e-12 {
        format!("HEOS::{a}")
    } else if x <= 1e-12 {
        format!("HEOS::{b}")
    } else {
        format!("HEOS::{a}[{x}]&{b}[{}]", 1.0 - x)
    }
}

/// Bubble and dew curves (composition, value) in SI, and the warnings.
pub fn curves(o: &VleOpts, at_si: f64) -> (Vec<[f64; 2]>, Vec<[f64; 2]>, Vec<String>) {
    let (a, b) = (dfcore::props::coolprop_fluid(o.a.trim()), dfcore::props::coolprop_fluid(o.b.trim()));
    let a = a.trim_start_matches("HEOS::").to_string();
    let b = b.trim_start_matches("HEOS::").to_string();
    let n = o.points.clamp(4, 200);
    let (mut bub, mut dew, mut warn) = (Vec::new(), Vec::new(), Vec::new());
    let mut fails = 0;
    let mut first_err = String::new();
    match o.mode {
        VleMode::Txy | VleMode::Pxy => {
            let (out, inp) = if o.mode == VleMode::Txy { ("T", "P") } else { ("P", "T") };
            for k in 0..=n {
                let x = k as f64 / n as f64;
                let f = mix(&a, &b, x);
                for (q, dst) in [(0.0, &mut bub), (1.0, &mut dew)] {
                    match backend::props_si(out, inp, at_si, "Q", q, &f) {
                        Ok(v) => dst.push([x, v]),
                        Err(e) => {
                            fails += 1;
                            if first_err.is_empty() {
                                first_err = e;
                            }
                        }
                    }
                }
            }
        }
        VleMode::Envelope => {
            let z = at_si.clamp(0.0, 1.0);
            let f = mix(&a, &b, z);
            let lim = |name: &str| backend::limits(&format!("HEOS::{name}")).ok();
            let (Some(la), Some(lb)) = (lim(&a), lim(&b)) else {
                return (bub, dew, vec![format!("Unknown fluid '{}' or '{}'", o.a, o.b)]);
            };
            let (t0, t1) = (la.0.max(lb.0).max(0.45 * la.1.min(lb.1)), la.1.max(lb.1) * 1.02);
            for k in 0..=n * 2 {
                let t = t0 + (t1 - t0) * k as f64 / (2 * n) as f64;
                for (q, dst) in [(0.0, &mut bub), (1.0, &mut dew)] {
                    match backend::props_si("P", "T", t, "Q", q, &f) {
                        Ok(v) => dst.push([t, v]),
                        Err(e) => {
                            fails += 1;
                            if first_err.is_empty() {
                                first_err = e;
                            }
                        }
                    }
                }
            }
        }
    }
    if fails > 0 && bub.len() + dew.len() < 4 {
        warn.push(format!("CoolProp could not compute this mixture: {first_err}"));
    } else if fails > 0 {
        warn.push(format!("{fails} points could not be computed (near the critical region or where the flash fails) and are left out."));
    }
    (bub, dew, warn)
}

pub fn spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.vle;
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::PRESSURE, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope { analysis: inp.analysis, display_units: inp.display_units };
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend, grid: def.grid, log_x: def.log_x, log_y: def.log_y, ..Default::default() };
    let v = scope.num(&o.at);
    let at_si = match o.mode {
        VleMode::Txy => pu.to_si(v),
        VleMode::Pxy => tu.to_si(v),
        VleMode::Envelope => v,
    };
    let lab = |s: String| owned(&crate::varname::label_segs(&s));
    let (xl, yl) = match o.mode {
        VleMode::Txy => (format!("x_{0}, y_{0} [-]", o.a.trim()), format!("T [{}]", tu.symbol)),
        VleMode::Pxy => (format!("x_{0}, y_{0} [-]", o.a.trim()), format!("P [{}]", pu.symbol)),
        VleMode::Envelope => (format!("T [{}]", tu.symbol), format!("P [{}]", pu.symbol)),
    };
    spec.x_label = if def.x_label.is_empty() { lab(xl) } else { lab(def.x_label.clone()) };
    spec.y_label = if def.y_label.is_empty() { lab(yl) } else { lab(def.y_label.clone()) };
    if spec.title.is_empty() {
        spec.title = match o.mode {
            VleMode::Txy => format!("{}–{} at P = {} {}", o.a.trim(), o.b.trim(), fmt_val(v, -1), pu.symbol),
            VleMode::Pxy => format!("{}–{} at T = {} {}", o.a.trim(), o.b.trim(), fmt_val(v, -1), tu.symbol),
            VleMode::Envelope => format!("{} {:.3} – {} {:.3}", o.a.trim(), v, o.b.trim(), 1.0 - v),
        };
    }
    if !v.is_finite() {
        return spec;
    }
    let kept = crate::curves::mixture(o, at_si);
    let (bub, dew, warn) = &*kept;
    let conv = |c: &[[f64; 2]]| -> Vec<[f64; 2]> {
        c.iter()
            .map(|p| match o.mode {
                VleMode::Txy => [p[0], tu.from_si(p[1])],
                VleMode::Pxy => [p[0], pu.from_si(p[1])],
                VleMode::Envelope => [tu.from_si(p[0]), pu.from_si(p[1])],
            })
            .collect()
    };
    for (c, color, alpha, name) in [(bub, o.bubble, o.alpha[0], "Bubble curve (liquid)"), (dew, o.dew, o.alpha[1], "Dew curve (vapour)")] {
        let pts = conv(c);
        let mut s = SeriesSpec::line(pts.clone(), color, st.line_pt * 1.3);
        s.alpha = alpha;
        s.label = vec![Lbl::Text(name.into())];
        s.legend = true;
        s.tips = pts.iter().map(|p| format!("{name}\n{}, {}", fmt_val(p[0], -1), fmt_val(p[1], -1))).collect();
        spec.series.push(s);
    }
    if o.mode == VleMode::Envelope && o.pure {
        for (k, f) in [o.a.trim(), o.b.trim()].into_iter().enumerate() {
            let cf = dfcore::props::coolprop_fluid(f);
            if let Ok((tmin, tc, _, _, _)) = backend::limits(&cf) {
                // from the lowest temperature of the mixture's curves, so that
                // a fluid with a low triple point does not stretch the axis
                let lo = bub.iter().chain(dew.iter()).map(|p| p[0]).fold(f64::INFINITY, f64::min);
                let tmin = if lo.is_finite() { tmin.max(lo - 0.1 * (tc - lo).abs()) } else { tmin };
                if tmin >= tc {
                    continue;
                }
                let pts: Vec<[f64; 2]> = (0..=60)
                    .filter_map(|i| {
                        let t = tmin + (tc - tmin) * i as f64 / 60.0;
                        crate::curves::p_sat(&cf, t.min(tc - 1e-3)).map(|p| [tu.from_si(t), pu.from_si(p)])
                    })
                    .collect();
                let mut s = SeriesSpec::line(pts, st.ink().aux, st.line_pt * 0.7);
                s.line = if k == 0 { LineKind::Dashed } else { LineKind::Dotted };
                s.label = vec![Lbl::Text(format!("{f} (pure)"))];
                s.legend = true;
                spec.series.push(s);
            }
        }
    }
    for (label, xe, ye) in &o.marks {
        let (x, y) = (scope.num(xe), scope.num(ye));
        if x.is_finite() && y.is_finite() {
            let mut s = SeriesSpec::line(vec![[x, y]], st.ink().fg, 0.0);
            s.line = LineKind::None;
            s.marker = Marker::Diamond;
            s.size = st.marker_pt * 1.3;
            s.marker_color = st.ink().fg;
            spec.series.push(s);
            spec.texts.push(TextSpec { at: [x, y], text: label.clone(), color: None, above: true, bold: true, rel: 0.85, pin: None });
        }
    }
    spec.notes.extend(warn.iter().cloned());
    spec
}

pub fn side(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::PRESSURE, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope { analysis: inp.analysis, display_units: inp.display_units };
    let o = &mut def.ch.vle;
    ui.horizontal(|ui| {
        ui.label("Fluids");
        ui.add(egui::TextEdit::singleline(&mut o.a).desired_width(80.0));
        ui.label("+");
        ui.add(egui::TextEdit::singleline(&mut o.b).desired_width(80.0));
    });
    ui.horizontal(|ui| {
        ui.selectable_value(&mut o.mode, VleMode::Txy, "T-x-y");
        ui.selectable_value(&mut o.mode, VleMode::Pxy, "P-x-y");
        ui.selectable_value(&mut o.mode, VleMode::Envelope, "P-T envelope");
    });
    let what = match o.mode {
        VleMode::Txy => format!("at P [{}]", pu.symbol),
        VleMode::Pxy => format!("at T [{}]", tu.symbol),
        VleMode::Envelope => format!("mole fraction of {}", o.a.trim()),
    };
    ui.horizontal(|ui| {
        ui.label(what);
        ui.add(egui::TextEdit::singleline(&mut o.at).desired_width(90.0).font(egui::TextStyle::Monospace));
        match scope.eval(&o.at) {
            Ok((v, _)) => ui.label(RichText::new(format!("= {}", fmt_val(v, -1))).small().weak()),
            Err(e) => ui.label(RichText::new("⚠").color(egui::Color32::from_rgb(200, 120, 0))).on_hover_text(e),
        };
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut o.points).range(4..=200).prefix("points "));
        crate::colour_ui::edit_srgba(ui, &mut o.bubble, &mut o.alpha[0]).on_hover_text("Bubble curve");
        crate::colour_ui::edit_srgba(ui, &mut o.dew, &mut o.alpha[1]).on_hover_text("Dew curve");
        if o.mode == VleMode::Envelope {
            ui.checkbox(&mut o.pure, "pure fluids");
        }
    });
    ui.strong("Points of the model");
    let mut remove = None;
    for (i, (l, x, y)) in o.marks.iter_mut().enumerate() {
        ui.push_id(("mk", i), |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(l).hint_text("label").desired_width(40.0));
                ui.add(egui::TextEdit::singleline(x).hint_text("x").desired_width(70.0));
                ui.add(egui::TextEdit::singleline(y).hint_text("y").desired_width(70.0));
                if ui.small_button("del").clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        o.marks.remove(i);
    }
    if ui.button("+ point").clicked() {
        o.marks.push((format!("{}", o.marks.len() + 1), String::new(), String::new()));
    }
    ui.label(
        RichText::new("Mixtures use CoolProp's binary interaction parameters; pairs without them cannot be computed. Points near the mixture's critical region may be missing.")
            .small()
            .weak(),
    );
}
