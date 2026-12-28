//! Psychrometric chart: humidity ratio against dry-bulb temperature at a
//! pressure, with the saturation curve and lines of constant relative
//! humidity, wet-bulb temperature, enthalpy and specific volume (ASHRAE
//! Handbook—Fundamentals, 2021, ch. 1), from CoolProp's humid-air model
//! (Wetzel & Herrmann's real-gas mixture after Herrmann, Kretzschmar &
//! Gatley, 2009, ASHRAE RP-1485; HAPropsSI). States of the model (arrays of
//! T and one of w, RH or h) are drawn over it, joined in the given order.

use crate::charts::fmt_val;
use crate::curves::humid_air as ha;
use crate::expr::Scope;
use crate::figplot::{owned, Lbl, PlotSpec, SeriesSpec, TextSpec};
use crate::figure::HAlign;
use crate::plots::{LineKind, Marker, PlotDef, PlotInputs};
use crate::plotstyle::PlotStyle;
use dfcore::units::Dim;
use eframe::egui::{self, RichText};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PsychroOpts {
    /// Pressure as an expression in the display unit of pressure (empty:
    /// standard atmosphere, 101.325 kPa).
    pub pressure: String,
    /// Dry-bulb range (K).
    pub t_range: [f64; 2],
    /// Largest humidity ratio (kg/kg).
    pub w_max: f64,
    /// Humidity ratio in g/kg (else kg/kg).
    pub g_per_kg: bool,
    pub rh: bool,
    /// Relative-humidity step (%).
    pub rh_step: f64,
    pub wet_bulb: bool,
    /// Wet-bulb step (K).
    pub wb_step: f64,
    pub enthalpy: bool,
    /// Enthalpy step (kJ/kg dry air).
    pub h_step: f64,
    pub volume: bool,
    /// Specific-volume step (m³/kg dry air).
    pub v_step: f64,
    pub labels: bool,
    /// Array bases of the states: T, and one of w, RH and h; P (else the
    /// chart's pressure).
    pub map_t: String,
    pub map_w: String,
    pub map_rh: String,
    pub map_h: String,
    pub map_p: String,
    /// State order (e.g. "19,20"); empty: every state, in order.
    pub order: String,
    pub state_color: [u8; 3],
    /// Opacity of the process lines and states.
    pub state_alpha: f32,
}

impl Default for PsychroOpts {
    fn default() -> Self {
        PsychroOpts {
            pressure: String::new(),
            t_range: [263.15, 323.15],
            w_max: 0.030,
            g_per_kg: true,
            rh: true,
            rh_step: 10.0,
            wet_bulb: true,
            wb_step: 5.0,
            enthalpy: true,
            h_step: 10.0,
            volume: false,
            v_step: 0.02,
            labels: true,
            map_t: String::new(),
            map_w: String::new(),
            map_rh: String::new(),
            map_h: String::new(),
            map_p: String::new(),
            order: String::new(),
            state_color: [213, 94, 0],
            state_alpha: 1.0,
        }
    }
}

/// Liang–Barsky clipping of a polyline to [x0, x1] × [y0, y1].
fn clip(pts: &[[f64; 2]], r: [f64; 4]) -> Vec<Vec<[f64; 2]>> {
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut cur: Vec<[f64; 2]> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if !(a.iter().chain(&b).all(|v| v.is_finite())) {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            continue;
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (mut t0, mut t1) = (0.0, 1.0);
        let mut ok = true;
        for (p, q) in [(-dx, a[0] - r[0]), (dx, r[1] - a[0]), (-dy, a[1] - r[2]), (dy, r[3] - a[1])] {
            if p == 0.0 {
                if q < 0.0 {
                    ok = false;
                    break;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    t0 = f64::max(t0, t);
                } else {
                    t1 = f64::min(t1, t);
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

/// Values from `a` to `b` at multiples of `step`.
fn multiples(a: f64, b: f64, step: f64) -> Vec<f64> {
    if !(step > 0.0) || !(b > a) {
        return Vec::new();
    }
    let mut v = Vec::new();
    let mut k = (a / step).ceil();
    while k * step <= b + 1e-9 && v.len() < 200 {
        v.push(k * step);
        k += 1.0;
    }
    v
}

pub fn spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.psychro;
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::PRESSURE, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope { analysis: inp.analysis, display_units: inp.display_units };
    let p = if o.pressure.trim().is_empty() { 101_325.0 } else { pu.to_si(scope.num(&o.pressure)) };
    let wk = if o.g_per_kg { 1000.0 } else { 1.0 };
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend, grid: def.grid, ..Default::default() };
    spec.x_label = if def.x_label.is_empty() {
        owned(&crate::varname::label_segs(&format!("Dry-bulb temperature T [{}]", tu.symbol)))
    } else {
        owned(&crate::varname::label_segs(&def.x_label))
    };
    spec.y_label = if def.y_label.is_empty() {
        vec![
            Lbl::Text("Humidity ratio ".into()),
            Lbl::Name("w".into()),
            Lbl::Text(" [".into()),
            Lbl::Unit(if o.g_per_kg { "g/kg".into() } else { "kg/kg".into() }),
            Lbl::Text("]".into()),
        ]
    } else {
        owned(&crate::varname::label_segs(&def.y_label))
    };
    if !(p.is_finite() && p > 0.0) {
        return spec;
    }
    let (t0, t1) = (o.t_range[0].min(o.t_range[1]), o.t_range[0].max(o.t_range[1]));
    let rect = [t0, t1, 0.0, o.w_max.max(1e-4)];
    let disp = |c: &[[f64; 2]]| -> Vec<[f64; 2]> { c.iter().map(|q| [tu.from_si(q[0]), q[1] * wk]).collect() };
    let ws = |t: f64, r: f64| ha("W", [("T", t), ("P", p), ("R", r)]).unwrap_or(f64::NAN);
    let n = 80;
    let tg: Vec<f64> = (0..=n).map(|k| t0 + (t1 - t0) * k as f64 / n as f64).collect();
    let aux = st.ink().aux;
    let thin = (st.line_pt * 0.45).max(0.3);
    let lab_c = [110, 110, 110];
    // saturation
    let sat: Vec<[f64; 2]> = tg.iter().map(|t| [*t, ws(*t, 1.0)]).collect();
    for part in clip(&sat, rect) {
        let mut s = SeriesSpec::line(disp(&part), st.ink().fg, st.line_pt * 1.2);
        s.label = vec![Lbl::Text("Saturation".into())];
        s.legend = spec.series.is_empty();
        spec.series.push(s);
    }
    let fsz = 0.65;
    if o.rh {
        for rh in multiples(o.rh_step.max(1.0), 99.9, o.rh_step.max(1.0)) {
            let c: Vec<[f64; 2]> = tg.iter().map(|t| [*t, ws(*t, rh / 100.0)]).collect();
            let parts = clip(&c, rect);
            for part in &parts {
                spec.series.push(SeriesSpec::line(disp(part), aux, thin));
            }
            if let (Some(last), true) = (parts.last().and_then(|p| p.last()), o.labels) {
                let d = disp(&[*last])[0];
                let mut t = TextSpec::pinned(d, format!("{rh:.0} %"), HAlign::Right, -1, fsz);
                t.color = Some(lab_c);
                spec.texts.push(t);
            }
        }
    }
    let line_set = |spec: &mut PlotSpec, curves: Vec<(String, Vec<[f64; 2]>)>, dash: LineKind, color: [u8; 3], at_start: bool| {
        for (label, c) in curves {
            let parts = clip(&c, rect);
            for part in &parts {
                let mut s = SeriesSpec::line(disp(part), color, thin);
                s.line = dash;
                spec.series.push(s);
            }
            if o.labels {
                let end = if at_start { parts.first().and_then(|p| p.first()) } else { parts.last().and_then(|p| p.last()) };
                if let Some(e) = end {
                    let d = disp(&[*e])[0];
                    let mut t = TextSpec::pinned(d, label, if at_start { HAlign::Right } else { HAlign::Left }, if at_start { -1 } else { 1 }, fsz);
                    t.color = Some(color);
                    spec.texts.push(t);
                }
            }
        }
    };
    if o.wet_bulb {
        let mut cs = Vec::new();
        for twb in multiples(t0, t1, o.wb_step.max(0.5)) {
            let w_top = ws(twb, 1.0);
            if !w_top.is_finite() {
                continue;
            }
            let c: Vec<[f64; 2]> = (0..=10).map(|k| w_top * (1.0 - k as f64 / 10.0)).filter_map(|w| ha("T", [("B", twb), ("P", p), ("W", w)]).map(|t| [t, w])).collect();
            cs.push((format!("{} {}", fmt_val(tu.from_si(twb), 0), crate::varname::unit_shown(&tu.symbol)), c));
        }
        line_set(&mut spec, cs, LineKind::Dashed, [0, 114, 178], true);
    }
    if o.enthalpy {
        let mut cs = Vec::new();
        let hmin = ha("H", [("T", t0), ("P", p), ("W", 0.0)]).unwrap_or(0.0);
        let hmax = ha("H", [("T", t1), ("P", p), ("R", 1.0)]).unwrap_or(0.0);
        for h in multiples(hmin / 1000.0, hmax / 1000.0, o.h_step.max(1.0)) {
            let hs = h * 1000.0;
            let Some(ts) = ha("T", [("H", hs), ("P", p), ("R", 1.0)]) else { continue };
            let w_top = ws(ts, 1.0);
            let c: Vec<[f64; 2]> = (0..=10).map(|k| w_top * k as f64 / 10.0).filter_map(|w| ha("T", [("H", hs), ("P", p), ("W", w)]).map(|t| [t, w])).collect();
            cs.push((format!("{h:.0} kJ/kg"), c));
        }
        line_set(&mut spec, cs, LineKind::Dotted, [0, 158, 115], true);
    }
    if o.volume {
        let mut cs = Vec::new();
        let vmin = ha("V", [("T", t0), ("P", p), ("W", 0.0)]).unwrap_or(0.0);
        let vmax = ha("V", [("T", t1), ("P", p), ("R", 1.0)]).unwrap_or(0.0);
        for v in multiples(vmin, vmax, o.v_step.max(0.001)) {
            let Some(ts) = ha("T", [("V", v), ("P", p), ("R", 1.0)]) else { continue };
            let w_top = ws(ts, 1.0);
            let c: Vec<[f64; 2]> = (0..=10).map(|k| w_top * k as f64 / 10.0).filter_map(|w| ha("T", [("V", v), ("P", p), ("W", w)]).map(|t| [t, w])).collect();
            cs.push((format!("{v:.2} m³/kg"), c));
        }
        line_set(&mut spec, cs, LineKind::DashDot, [204, 121, 167], false);
    }
    // states of the model
    if let Some(sol) = &inp.analysis.solution {
        if !o.map_t.is_empty() {
            let get = |base: &str, k: i64, dim: Dim| -> Option<f64> {
                if base.is_empty() {
                    return None;
                }
                let v = m.var(&format!("{base}[{k}]"))?;
                sol.known[v as usize].then(|| m.unit_system.unit_for(dim).to_si(sol.x[v as usize]))
            };
            let mut idx: Vec<i64> = m.vars.iter().filter(|v| v.index.len() == 1 && v.base.eq_ignore_ascii_case(&o.map_t)).map(|v| v.index[0]).collect();
            idx.sort_unstable();
            idx.dedup();
            let mut states: Vec<(i64, [f64; 2])> = Vec::new();
            for k in idx {
                let Some(t) = get(&o.map_t, k, Dim::TEMP) else { continue };
                let pk = get(&o.map_p, k, Dim::PRESSURE).unwrap_or(p);
                let w = if let Some(w) = get(&o.map_w, k, Dim::NONE) {
                    Some(w)
                } else if let Some(r) = get(&o.map_rh, k, Dim::NONE) {
                    ha("W", [("T", t), ("P", pk), ("R", r)])
                } else if let Some(h) = get(&o.map_h, k, Dim::SPEC_ENERGY) {
                    ha("W", [("T", t), ("P", pk), ("H", h)])
                } else {
                    None
                };
                if let Some(w) = w.filter(|w| w.is_finite()) {
                    states.push((k, [t, w]));
                }
            }
            let avail: Vec<i64> = states.iter().map(|s| s.0).collect();
            let chains = if o.order.trim().is_empty() {
                if avail.len() >= 2 {
                    vec![avail.clone()]
                } else {
                    Vec::new()
                }
            } else {
                crate::plots::parse_order(&o.order, &avail)
            };
            // with a state order, only the states it names are air states
            // (other arrays of the same name may hold other fluids)
            let named: Vec<i64> = o.order.split([';', '\n', ',', '-', ' ', '>']).filter_map(|t| t.trim().parse::<i64>().ok()).collect();
            if !named.is_empty() {
                states.retain(|s| named.contains(&s.0));
            }
            for (ci, ch) in chains.iter().enumerate() {
                let pts: Vec<[f64; 2]> = ch.iter().filter_map(|k| states.iter().find(|s| s.0 == *k)).map(|s| s.1).collect();
                let mut s = SeriesSpec::line(disp(&pts), o.state_color, st.line_pt * 1.3);
                s.alpha = o.state_alpha;
                if ci == 0 {
                    s.label = vec![Lbl::Text("Process".into())];
                    s.legend = true;
                }
                spec.series.push(s);
            }
            let mut dots = SeriesSpec::line(disp(&states.iter().map(|s| s.1).collect::<Vec<_>>()), o.state_color, 0.0);
            dots.line = LineKind::None;
            dots.marker = Marker::Circle;
            dots.size = st.marker_pt * 1.3;
            dots.marker_color = o.state_color;
            dots.alpha = o.state_alpha;
            dots.tips = states
                .iter()
                .map(|(k, q)| {
                    let rh = ha("R", [("T", q[0]), ("P", p), ("W", q[1])]).unwrap_or(f64::NAN);
                    format!(
                        "State {k}\nT = {} {}\nw = {} {}\nRH = {} %",
                        fmt_val(tu.from_si(q[0]), -1),
                        tu.symbol,
                        fmt_val(q[1] * wk, -1),
                        if o.g_per_kg { "g/kg" } else { "kg/kg" },
                        fmt_val(100.0 * rh, 1)
                    )
                })
                .collect();
            spec.series.push(dots);
            for (k, q) in &states {
                spec.texts.push(TextSpec { at: disp(&[*q])[0], text: k.to_string(), color: None, above: true, bold: true, rel: 0.9, pin: None });
            }
        }
    }
    spec.limits = [Some(tu.from_si(t0)), Some(tu.from_si(t1)), Some(0.0), Some(o.w_max * wk), None, None];
    spec
}

pub fn side(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs) {
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::PRESSURE, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope { analysis: inp.analysis, display_units: inp.display_units };
    let o = &mut def.ch.psychro;
    ui.horizontal(|ui| {
        ui.label(format!("Pressure [{}]", pu.symbol));
        ui.add(egui::TextEdit::singleline(&mut o.pressure).hint_text("101.325 kPa").desired_width(80.0).font(egui::TextStyle::Monospace));
        if let Ok((v, _)) = scope.eval(&o.pressure) {
            ui.label(RichText::new(format!("= {}", fmt_val(v, -1))).small().weak());
        }
    });
    ui.horizontal(|ui| {
        ui.label(format!("T [{}]", tu.symbol));
        let mut a = tu.from_si(o.t_range[0]);
        let mut b = tu.from_si(o.t_range[1]);
        if ui.add(egui::DragValue::new(&mut a).speed(0.5)).changed() {
            o.t_range[0] = tu.to_si(a);
        }
        ui.label("to");
        if ui.add(egui::DragValue::new(&mut b).speed(0.5)).changed() {
            o.t_range[1] = tu.to_si(b);
        }
    });
    ui.horizontal(|ui| {
        let k = if o.g_per_kg { 1000.0 } else { 1.0 };
        let mut w = o.w_max * k;
        if ui.add(egui::DragValue::new(&mut w).speed(0.1 / k.max(1.0) * k / 100.0).prefix("w max ")).changed() {
            o.w_max = (w / k).max(1e-4);
        }
        ui.selectable_value(&mut o.g_per_kg, true, "g/kg");
        ui.selectable_value(&mut o.g_per_kg, false, "kg/kg");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.rh, "RH every");
        ui.add(egui::DragValue::new(&mut o.rh_step).range(1.0..=50.0).suffix(" %"));
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.wet_bulb, "Wet bulb every");
        ui.add(egui::DragValue::new(&mut o.wb_step).range(0.5..=20.0).suffix(" K"));
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.enthalpy, "Enthalpy every");
        ui.add(egui::DragValue::new(&mut o.h_step).range(1.0..=100.0).suffix(" kJ/kg"));
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.volume, "Volume every");
        ui.add(egui::DragValue::new(&mut o.v_step).range(0.005..=0.2).speed(0.001).suffix(" m³/kg"));
    });
    ui.checkbox(&mut o.labels, "Line labels");
    ui.separator();
    ui.strong("States (arrays)");
    let mut bases: Vec<String> = Vec::new();
    for v in &m.vars {
        if v.index.len() == 1 && !bases.contains(&v.base) {
            bases.push(v.base.clone());
        }
    }
    egui::Grid::new("psy_map").num_columns(2).show(ui, |ui| {
        for (label, field) in [("T", &mut o.map_t), ("w", &mut o.map_w), ("RH", &mut o.map_rh), ("h", &mut o.map_h), ("P", &mut o.map_p)] {
            ui.label(label);
            crate::plots::combo(ui, ("psy", label), field, &bases, true);
            ui.end_row();
        }
    });
    ui.label(RichText::new("T and one of w, RH (0–1) or h (per kg of dry air) define a state; P defaults to the chart's.").small().weak());
    ui.horizontal(|ui| {
        ui.label("Order");
        ui.add(egui::TextEdit::singleline(&mut o.order).hint_text("19,20").desired_width(100.0));
        crate::colour_ui::edit_srgba(ui, &mut o.state_color, &mut o.state_alpha);
    });
}
