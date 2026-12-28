//! Composite curves and the grand composite curve of pinch analysis
//! (Linnhoff & Hindmarsh, 1983, Chem. Eng. Sci. 38(5) 745–763; Kemp,
//! *Pinch Analysis and Process Integration*, 2nd ed., 2007, ch. 2–4).
//!
//! Each stream is a hot stream (it is cooled) or a cold one (it is heated),
//! given either by two states of the model (fluid, mass flow and the T, P,
//! h arrays: its temperature follows the real enthalpy, with P linear in h,
//! so that the strongly varying heat capacity of a supercritical fluid or a
//! phase change is followed) or by inlet and outlet temperatures and a duty
//! (constant heat capacity flow rate, the textbook stream).
//!
//! Targets come from the problem table (heat cascade): hot temperatures
//! are shifted down and cold ones up by ΔT_min/2; in each interval of
//! shifted temperature the hot streams give and the cold ones take heat;
//! the cascade of the surpluses from the top, made non-negative by the
//! minimum hot utility Q_H,min, gives the pinch where it is zero and the
//! minimum cold utility Q_C,min at the bottom. The cold composite is then
//! drawn shifted by Q_C,min, so that the curves are ΔT_min apart at the
//! pinch.
//!
//! The exchanger chain view needs no streams: it draws the heat exchangers
//! of the cycle diagram side by side on one duty axis, each in its own
//! interval with its own hot and cold profiles (those of its T-Q chart), so
//! that no line joins two different exchangers.

use crate::charts::fmt_val;
use crate::components::{HxProfile, St};
use crate::expr::Scope;
use crate::figplot::{owned, Lbl, PatchSpec, PlotSpec, SeriesSpec, TextSpec, VLineSpec};
use crate::figure::HAlign;
use crate::plots::{LineKind, Marker, PlotDef, PlotInputs};
use crate::plotstyle::PlotStyle;
use dfcore::props::Key;
use dfcore::units::Dim;
use eframe::egui::{self, RichText};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum StreamMode {
    /// Between two states of the model's arrays (real fluid).
    #[default]
    States,
    /// Inlet and outlet temperatures and a duty (constant heat capacity).
    Linear,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Stream {
    pub name: String,
    pub on: bool,
    pub mode: StreamMode,
    /// Fluid (CoolProp name; empty: the script's main fluid).
    pub fluid: String,
    /// Inlet and outlet state numbers (array indices).
    pub from: i64,
    pub to: i64,
    /// Mass flow (kg/s) as an expression; empty: the model's m array.
    pub m: String,
    /// Linear streams: inlet and outlet temperatures and duty, in the
    /// display units of the chart's axes.
    pub t_in: String,
    pub t_out: String,
    pub q: String,
}

impl Default for Stream {
    fn default() -> Self {
        Stream {
            name: String::new(),
            on: true,
            mode: StreamMode::States,
            fluid: String::new(),
            from: 1,
            to: 2,
            m: String::new(),
            t_in: String::new(),
            t_out: String::new(),
            q: String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum View {
    #[default]
    Composite,
    Grand,
    /// Each stream on its own (T against its duty), no targeting.
    Streams,
    /// The heat exchangers of the cycle diagram, each in its own duty
    /// interval with its own hot and cold profiles.
    Chain,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ChainOrder {
    /// By the duty-weighted mean temperature of the cold side, coldest
    /// first (cooler, recuperators, then the heaters).
    #[default]
    ColdSide,
    /// As the exchangers are listed in the cycle diagram.
    Diagram,
    /// As arranged by hand in the side panel (`chain_custom`); exchangers
    /// not in that list follow, by cold-side temperature.
    Custom,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CompositeOpts {
    pub streams: Vec<Stream>,
    /// Minimum approach temperature difference (expression, in the
    /// temperature-difference unit of the axis).
    pub dt_min: String,
    pub view: View,
    pub hot: [u8; 3],
    pub cold: [u8; 3],
    /// Opacities of the hot and cold curves.
    pub alpha: [f32; 2],
    /// Shade the heat recovered between the curves.
    pub shade: bool,
    pub show_pinch: bool,
    /// Q_H,min, Q_C,min and the recovered heat as texts.
    pub targets: bool,
    /// Shifted temperatures (T ∓ ΔT_min/2) on the composite curves.
    pub shifted: bool,
    pub decimals: i32,
    /// Exchanger chain: order (and the hand-set one, component ids),
    /// exchangers left out (component ids), names above the intervals,
    /// separators between them, and the minimum approach of each exchanger.
    pub chain_order: ChainOrder,
    pub chain_custom: Vec<u32>,
    pub chain_off: Vec<u32>,
    pub chain_names: bool,
    pub chain_sep: bool,
    pub chain_pinch: bool,
    /// Names and minimum-approach labels moved by hand, by key (`hx<id>`,
    /// `dt<id>`): (position across the exchanger's duty interval, 0 to 1;
    /// temperature in K). Others are placed automatically.
    pub chain_at: std::collections::BTreeMap<String, [f64; 2]>,
}

impl Default for CompositeOpts {
    fn default() -> Self {
        CompositeOpts {
            streams: Vec::new(),
            dt_min: "10".into(),
            view: View::Composite,
            hot: [213, 94, 0],
            cold: [0, 114, 178],
            alpha: [1.0; 2],
            shade: true,
            show_pinch: true,
            targets: true,
            shifted: false,
            decimals: -1,
            chain_order: ChainOrder::ColdSide,
            chain_custom: Vec::new(),
            chain_off: Vec::new(),
            chain_names: true,
            chain_sep: true,
            chain_pinch: false,
            chain_at: Default::default(),
        }
    }
}

/// A stream as H(T): points (T [K], H [W]) with T increasing, H from 0.
#[derive(Clone, Debug)]
pub struct Curve {
    pub hot: bool,
    pub name: String,
    pub pts: Vec<[f64; 2]>,
}

impl Curve {
    /// Heat content between the lowest temperature and `t` (clamped).
    fn h_at(&self, t: f64) -> f64 {
        let p = &self.pts;
        if p.is_empty() {
            return 0.0;
        }
        if t <= p[0][0] {
            return 0.0;
        }
        if t >= p[p.len() - 1][0] {
            return p[p.len() - 1][1];
        }
        let k = p.partition_point(|q| q[0] <= t).max(1);
        let (a, b) = (p[k - 1], p[k]);
        if b[0] <= a[0] {
            b[1]
        } else {
            a[1] + (b[1] - a[1]) * (t - a[0]) / (b[0] - a[0])
        }
    }
}

/// H(T) of a stream between two real states, n intervals of enthalpy.
pub fn curve_states(name: &str, a: &St, b: &St, m: f64, n: usize) -> Option<Curve> {
    if !(m.is_finite() && m > 0.0 && a.h.is_finite() && b.h.is_finite() && (b.h - a.h).abs() > 0.0) {
        return None;
    }
    let hot = b.h < a.h;
    let mut pts = Vec::with_capacity(n + 1);
    for k in 0..=n {
        let f = k as f64 / n as f64;
        let h = a.h + (b.h - a.h) * f;
        let p = a.p + (b.p - a.p) * f;
        let t = match a.at_ph(p, h, &[Key::T]) {
            Some(r) => r[0],
            None => a.t + (b.t - a.t) * f,
        };
        if !t.is_finite() {
            return None;
        }
        pts.push([t, m * (h - a.h).abs()]);
    }
    // from the cold end, H growing with T
    if hot {
        let q = pts[n][1];
        pts.reverse();
        for p in &mut pts {
            p[1] = q - p[1];
        }
    }
    make_monotone(&mut pts);
    Some(Curve { hot, name: name.into(), pts })
}

/// H(T) of a constant heat-capacity stream.
pub fn curve_linear(name: &str, t_in: f64, t_out: f64, q: f64) -> Option<Curve> {
    if !(t_in.is_finite() && t_out.is_finite() && q.is_finite() && q.abs() > 0.0) || t_in == t_out {
        return None;
    }
    let hot = t_out < t_in;
    let (lo, hi) = (t_in.min(t_out), t_in.max(t_out));
    Some(Curve { hot, name: name.into(), pts: vec![[lo, 0.0], [hi, q.abs()]] })
}

/// Temperatures strictly increasing (a phase change at constant T gets a
/// tiny slope), so that H(T) is a function.
fn make_monotone(pts: &mut [[f64; 2]]) {
    for k in 1..pts.len() {
        if pts[k][0] <= pts[k - 1][0] {
            pts[k][0] = pts[k - 1][0] + 1e-6;
        }
    }
}

/// Sum of the curves of one kind: (T, H) at every temperature where any
/// of them changes slope.
pub fn composite(curves: &[&Curve]) -> Vec<[f64; 2]> {
    let mut ts: Vec<f64> = curves.iter().flat_map(|c| c.pts.iter().map(|p| p[0])).collect();
    ts.sort_by(|a, b| a.total_cmp(b));
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    ts.into_iter().map(|t| [t, curves.iter().map(|c| c.h_at(t)).sum()]).collect()
}

/// Closest approach of the hot composite and the cold composite moved
/// right by `q_off`, both as (T, Q) in SI with Q rising: (Q, T_hot, T_cold)
/// where T_hot − T_cold is least over the heat both share. It is the pinch
/// when the cascade has one, and otherwise (a threshold problem) the
/// point that limits the heat recovery.
pub fn closest_approach(hot: &[[f64; 2]], cold: &[[f64; 2]], q_off: f64) -> Option<(f64, f64, f64)> {
    if hot.len() < 2 || cold.len() < 2 {
        return None;
    }
    let t_at = |c: &[[f64; 2]], off: f64, q: f64| {
        let k = c.partition_point(|p| p[1] + off <= q).clamp(1, c.len() - 1);
        let (a, b) = (c[k - 1], c[k]);
        if b[1] > a[1] {
            a[0] + (b[0] - a[0]) * (q - a[1] - off) / (b[1] - a[1])
        } else {
            b[0]
        }
    };
    let (lo, hi) = (hot[0][1].max(cold[0][1] + q_off), hot[hot.len() - 1][1].min(cold[cold.len() - 1][1] + q_off));
    if hi <= lo {
        return None;
    }
    // the difference is piecewise linear: its least value is at a breakpoint
    let mut qs: Vec<f64> = hot.iter().map(|p| p[1]).chain(cold.iter().map(|p| p[1] + q_off)).filter(|q| *q >= lo && *q <= hi).collect();
    qs.extend([lo, hi]);
    qs.into_iter().map(|q| (q, t_at(hot, 0.0, q), t_at(cold, q_off, q))).filter(|x| x.1.is_finite() && x.2.is_finite()).min_by(|a, b| (a.1 - a.2).total_cmp(&(b.1 - b.2)))
}

/// Problem-table results.
#[derive(Clone, Debug, Default)]
pub struct Targets {
    pub qh: f64,
    pub qc: f64,
    /// Shifted pinch temperature (NaN when there is no pinch: a threshold
    /// problem).
    pub pinch: f64,
    /// Grand composite: (shifted T, net heat flow), from the top.
    pub gcc: Vec<[f64; 2]>,
}

/// Heat cascade over the shifted temperature intervals.
pub fn targets(curves: &[Curve], dt: f64) -> Targets {
    let shift = |c: &Curve| if c.hot { -dt / 2.0 } else { dt / 2.0 };
    let mut ts: Vec<f64> = curves.iter().flat_map(|c| c.pts.iter().map(move |p| p[0] + shift(c))).collect();
    ts.sort_by(|a, b| b.total_cmp(a));
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    if ts.len() < 2 {
        return Targets { qh: 0.0, qc: 0.0, pinch: f64::NAN, gcc: Vec::new() };
    }
    // heat in each stream between two shifted temperatures
    let hs = |c: &Curve, ts: f64| c.h_at(ts - shift(c));
    let mut cascade = vec![0.0];
    for w in ts.windows(2) {
        let (hi, lo) = (w[0], w[1]);
        let surplus: f64 = curves.iter().map(|c| (hs(c, hi) - hs(c, lo)) * if c.hot { 1.0 } else { -1.0 }).sum();
        let last = *cascade.last().unwrap();
        cascade.push(last + surplus);
    }
    let scale = curves.iter().map(|c| c.pts.last().map(|p| p[1]).unwrap_or(0.0)).fold(0.0, f64::max).max(1e-12);
    // round-off of the cascade (1e-13 of the duties) is zero
    let snap = |v: f64| if v.abs() <= 1e-9 * scale { 0.0 } else { v };
    let min = cascade.iter().copied().fold(f64::INFINITY, f64::min);
    let qh = snap((-min).max(0.0));
    let flows: Vec<f64> = cascade.iter().map(|r| snap(r + qh)).collect();
    let qc = *flows.last().unwrap();
    let pinch = ts.iter().zip(&flows).filter(|(_, f)| f.abs() <= 1e-9 * scale).map(|(t, _)| *t).find(|t| *t < ts[0] && *t > ts[ts.len() - 1]).unwrap_or(f64::NAN);
    Targets { qh, qc, pinch, gcc: ts.iter().zip(&flows).map(|(t, f)| [*t, *f]).collect() }
}

/// The exchangers of the chain in drawing order, each with the duty at
/// which its interval starts (W): those in `off` are left out; `custom` is
/// the hand-set order of [`ChainOrder::Custom`].
pub fn chain(mut hx: Vec<HxProfile>, order: ChainOrder, off: &[u32], custom: &[u32]) -> Vec<(HxProfile, f64)> {
    hx.retain(|h| !off.contains(&h.id));
    match order {
        ChainOrder::ColdSide => hx.sort_by(|a, b| a.mean_cold().total_cmp(&b.mean_cold())),
        ChainOrder::Diagram => {}
        ChainOrder::Custom => {
            let rank = |h: &HxProfile| custom.iter().position(|id| *id == h.id).unwrap_or(usize::MAX);
            hx.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.mean_cold().total_cmp(&b.mean_cold())));
        }
    }
    let mut q0 = 0.0;
    hx.into_iter()
        .map(|h| {
            let start = q0;
            q0 += h.duty();
            (h, start)
        })
        .collect()
}

/// Duty intervals of each exchanger's profile in the chain (the phase-change
/// points are added); fewer than the 400 of an exchanger's own T-Q chart, for
/// a plant of several exchangers is computed at once.
const CHAIN_STEPS: usize = 200;

type Profiles = std::sync::Arc<(Vec<HxProfile>, Vec<(u32, String)>)>;

/// Hash of the solution, the script and the given value (as JSON).
fn sig(inp: &PlotInputs, more: &impl serde::Serialize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    inp.analysis.gen.hash(&mut h);
    inp.script.hash(&mut h);
    serde_json::to_string(more).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Small cache of results that call CoolProp: a style, colour or option
/// change redraws the chart without computing them again.
fn cached<T: Clone>(cache: &std::sync::Mutex<Vec<(u64, T)>>, key: u64, make: impl FnOnce() -> T) -> T {
    if let Some(v) = cache.lock().ok().and_then(|c| c.iter().find(|e| e.0 == key).map(|e| e.1.clone())) {
        return v;
    }
    let v = make();
    if let Ok(mut c) = cache.lock() {
        if c.len() >= 8 {
            c.remove(0);
        }
        c.push((key, v.clone()));
    }
    v
}

/// The T-Q profiles of the diagram's exchangers (computed once per
/// solution and diagram).
fn profiles(d: &crate::cycle::CycleDiagram, inp: &PlotInputs) -> Profiles {
    static CACHE: std::sync::Mutex<Vec<(u64, Profiles)>> = std::sync::Mutex::new(Vec::new());
    let key = sig(inp, &(&d.comps, &d.links));
    cached(&CACHE, key, || std::sync::Arc::new(crate::components::hx_profiles(d, &cycle_inputs(inp), CHAIN_STEPS)))
}

/// Every exchanger of the diagram, in the chain's order (the ones left out
/// included, those that cannot be drawn last): (id, label).
fn chain_list(o: &CompositeOpts, inp: &PlotInputs) -> Vec<(u32, String)> {
    let Some(d) = inp.cycle else { return Vec::new() };
    let all = || d.comps.iter().filter(|c| c.kind.base() == crate::cycle::Kind::HeatExchanger).map(|c| (c.id, c.label.clone())).collect();
    if inp.analysis.solution.is_none() {
        return all();
    }
    let p = profiles(d, inp);
    let mut v: Vec<(u32, String)> = chain(p.0.clone(), o.chain_order, &[], &o.chain_custom).into_iter().map(|(h, _)| (h.id, h.label)).collect();
    v.extend(p.1.iter().cloned());
    v
}

/// Exchanger id of a chain label's key: `hx<id>` (name) or `dt<id>`
/// (minimum approach).
fn chain_id(key: &str) -> Option<u32> {
    key.strip_prefix("hx").or_else(|| key.strip_prefix("dt")).and_then(|k| k.parse().ok())
}

/// Whether a dragged label is one of the exchanger chain's.
pub fn is_chain_key(key: &str) -> bool {
    chain_id(key).is_some()
}

/// A chain label dragged on screen to `at` (axis units): kept as its
/// position across the exchanger's interval and its temperature.
pub fn move_name(def: &mut PlotDef, inp: &PlotInputs, key: &str, at: [f64; 2]) {
    let (Some(id), Some(d)) = (chain_id(key), inp.cycle) else { return };
    let o = &mut def.ch.composite;
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::POWER, crate::units_ui::Kind::Plain, &m.unit_system);
    let p = profiles(d, inp);
    if let Some((h, q0)) = chain(p.0.clone(), o.chain_order, &o.chain_off, &o.chain_custom).into_iter().find(|(h, _)| h.id == id) {
        let (q, t) = (pu.to_si(at[0]), tu.to_si(at[1]));
        if h.duty() > 0.0 && q.is_finite() && t.is_finite() {
            o.chain_at.insert(key.to_string(), [(q - q0) / h.duty(), t]);
        }
    }
}

fn cycle_inputs<'a>(inp: &'a PlotInputs<'a>) -> crate::cycle::CycleInputs<'a> {
    crate::cycle::CycleInputs { analysis: inp.analysis, display_units: inp.display_units, unit_prefs: inp.unit_prefs, script: inp.script }
}

/// The streams' curves and the warnings, shared by the cache.
type Curves = std::sync::Arc<(Vec<Curve>, Vec<String>)>;

/// [`curves`], computed once per solution, stream list and units.
fn curves_cached(o: &CompositeOpts, inp: &PlotInputs) -> (Vec<Curve>, Vec<String>) {
    static CACHE: std::sync::Mutex<Vec<(u64, Curves)>> = std::sync::Mutex::new(Vec::new());
    let mut du: Vec<(&String, &String)> = inp.display_units.iter().collect();
    du.sort();
    let key = sig(inp, &(&o.streams, du, inp.unit_prefs));
    let v = cached(&CACHE, key, || std::sync::Arc::new(curves(o, inp)));
    (v.0.clone(), v.1.clone())
}

/// The streams' curves in SI (K, W) and the warnings.
pub fn curves(o: &CompositeOpts, inp: &PlotInputs) -> (Vec<Curve>, Vec<String>) {
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::POWER, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope::new(inp.analysis, inp.display_units).axis(&tu).axis(&pu).axis(&dfcore::units::Unit::si(Dim::MASS_FLOW));
    let ci = cycle_inputs(inp);
    let b = crate::components::bases(&ci);
    let mut out = Vec::new();
    let mut warn = Vec::new();
    for (i, s) in o.streams.iter().enumerate().filter(|(_, s)| s.on) {
        let name = if s.name.is_empty() { format!("Stream {}", i + 1) } else { s.name.clone() };
        let c = match s.mode {
            StreamMode::States => {
                let fluid = if s.fluid.trim().is_empty() { crate::plots::detect_fluid(inp.script) } else { Some(s.fluid.trim().to_string()) };
                let st = |k: i64| crate::components::state(&ci, &b, k, fluid.clone().map(|f| (f, true)));
                let (a, z) = (st(s.from), st(s.to));
                let mf = if s.m.trim().is_empty() {
                    if a.m.is_finite() {
                        a.m
                    } else {
                        z.m
                    }
                } else {
                    scope.num(&s.m)
                };
                curve_states(&name, &a, &z, mf, 60)
            }
            StreamMode::Linear => curve_linear(&name, tu.to_si(scope.num(&s.t_in)), tu.to_si(scope.num(&s.t_out)), pu.to_si(scope.num(&s.q))),
        };
        match c {
            Some(c) => out.push(c),
            None => warn.push(format!("{name}: cannot be computed (check its states, mass flow or values).")),
        }
    }
    (out, warn)
}

pub fn spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.composite;
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let du = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::TempDiff, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::POWER, crate::units_ui::Kind::Plain, &m.unit_system);
    let scope = Scope::new(inp.analysis, inp.display_units).axis(&du);
    let mut spec = PlotSpec { title: def.title.clone(), legend: def.legend, grid: def.grid, ..Default::default() };
    let (cs, warn) = if o.view == View::Chain { (Vec::new(), Vec::new()) } else { curves_cached(o, inp) };
    spec.notes.extend(warn);
    let dt = du.to_si(scope.num(&o.dt_min)).max(0.0);
    let dt = if dt.is_finite() { dt } else { 0.0 };
    let tl = |s: &str| owned(&crate::varname::label_segs(&format!("{s} [{}]", tu.symbol)));
    let ql = |s: &str| owned(&crate::varname::label_segs(&format!("{s} [{}]", pu.symbol)));
    let tx = |t: f64| tu.from_si(t);
    let qx = |q: f64| pu.from_si(q);
    let us = format!(" {}", pu.symbol);
    let (tsym, dsym) = (crate::varname::unit_shown(&tu.symbol), crate::varname::unit_shown(&du.symbol));
    match o.view {
        View::Streams => {
            spec.x_label = if def.x_label.is_empty() { ql("Q_dot") } else { owned(&crate::varname::label_segs(&def.x_label)) };
            spec.y_label = if def.y_label.is_empty() { tl("T") } else { owned(&crate::varname::label_segs(&def.y_label)) };
            for (k, c) in cs.iter().enumerate() {
                let mut s = SeriesSpec::line(c.pts.iter().map(|p| [qx(p[1]), tx(p[0])]).collect(), st.color(k), st.line_pt * 1.2);
                s.label = vec![Lbl::Text(format!("{} ({})", c.name, if c.hot { "hot" } else { "cold" }))];
                s.legend = true;
                spec.series.push(s);
            }
        }
        View::Chain => chain_spec(&mut spec, def, inp, st),
        View::Composite => {
            let hot: Vec<&Curve> = cs.iter().filter(|c| c.hot).collect();
            let cold: Vec<&Curve> = cs.iter().filter(|c| !c.hot).collect();
            let tg = targets(&cs, dt);
            let (hs, ct) = (if o.shifted { -dt / 2.0 } else { 0.0 }, if o.shifted { dt / 2.0 } else { 0.0 });
            let hc: Vec<[f64; 2]> = composite(&hot).into_iter().map(|p| [qx(p[1]), tx(p[0] + hs)]).collect();
            let cc: Vec<[f64; 2]> = composite(&cold).into_iter().map(|p| [qx(p[1] + tg.qc), tx(p[0] + ct)]).collect();
            spec.x_label = if def.x_label.is_empty() { ql("Q_dot") } else { owned(&crate::varname::label_segs(&def.x_label)) };
            spec.y_label = if def.y_label.is_empty() { tl(if o.shifted { "T*" } else { "T" }) } else { owned(&crate::varname::label_segs(&def.y_label)) };
            // heat recovered: between the curves where both exist
            if o.shade && hc.len() >= 2 && cc.len() >= 2 {
                let (a, b) = (hc[0][0].max(cc[0][0]), hc[hc.len() - 1][0].min(cc[cc.len() - 1][0]));
                if b > a {
                    let interp = |c: &[[f64; 2]], q: f64| {
                        let k = c.partition_point(|p| p[0] <= q).clamp(1, c.len() - 1);
                        let (p, r) = (c[k - 1], c[k]);
                        if r[0] > p[0] {
                            p[1] + (r[1] - p[1]) * (q - p[0]) / (r[0] - p[0])
                        } else {
                            r[1]
                        }
                    };
                    let n = 80;
                    let qs: Vec<f64> = (0..=n).map(|k| a + (b - a) * k as f64 / n as f64).collect();
                    let mut poly: Vec<[f64; 2]> = qs.iter().map(|q| [*q, interp(&hc, *q)]).collect();
                    poly.extend(qs.iter().rev().map(|q| [*q, interp(&cc, *q)]));
                    let mut p = PatchSpec::filled(poly, [150, 150, 150]);
                    p.alpha = 0.18;
                    p.tip = format!("Heat recovered\n{}{us}", fmt_val(qx(b - a).max(b - a), o.decimals));
                    p.label = vec![Lbl::Text("Heat recovery".into())];
                    spec.patches.push(p);
                }
            }
            let mut h = SeriesSpec::line(hc.clone(), o.hot, st.line_pt * 1.4);
            h.alpha = o.alpha[0];
            h.label = vec![Lbl::Text("Hot composite".into())];
            h.legend = true;
            h.tips = hc.iter().map(|p| format!("Hot composite\nT = {} {tsym}\nQ̇ = {}{us}", fmt_val(p[1], -1), fmt_val(p[0], -1))).collect();
            let mut c = SeriesSpec::line(cc.clone(), o.cold, st.line_pt * 1.4);
            c.alpha = o.alpha[1];
            c.label = vec![Lbl::Text("Cold composite".into())];
            c.legend = true;
            c.tips = cc.iter().map(|p| format!("Cold composite\nT = {} {tsym}\nQ̇ = {}{us}", fmt_val(p[1], -1), fmt_val(p[0], -1))).collect();
            spec.series.push(h);
            spec.series.push(c);
            if o.show_pinch {
                // the pinch, or where a threshold problem's curves come closest,
                // measured on the curves as drawn
                if let Some((q, th, tc)) = closest_approach(&composite(&hot), &composite(&cold), tg.qc) {
                    let (yh, yc) = (tx(th + hs), tx(tc + ct));
                    let name = if tg.pinch.is_finite() { "Pinch" } else { "Closest approach" };
                    let mut s = SeriesSpec::line(vec![[qx(q), yh], [qx(q), yc]], st.ink().fg, st.line_pt);
                    s.line = LineKind::Dashed;
                    s.marker = Marker::Circle;
                    s.size = st.marker_pt;
                    s.marker_color = st.ink().fg;
                    s.tips = vec![
                        format!("{name}\nhot {} {}, cold {} {}\nΔT = {} {}", fmt_val(tx(th), -1), tsym, fmt_val(tx(tc), -1), tsym, fmt_val(du.from_si(th - tc), -1), dsym);
                        2
                    ];
                    spec.series.push(s);
                    let text = if tg.pinch.is_finite() {
                        format!("  pinch, ΔT = {} {dsym}", fmt_val(du.from_si(th - tc), -1))
                    } else {
                        format!("  closest approach, ΔT = {} {dsym}\n  (threshold problem: no pinch)", fmt_val(du.from_si(th - tc), -1))
                    };
                    spec.texts.push(TextSpec::pinned([qx(q), 0.5 * (yh + yc)], text, HAlign::Left, 0, 0.8));
                }
            }
            if o.targets && hc.len() >= 2 && cc.len() >= 2 {
                let top = hc.iter().chain(&cc).map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
                let bot = hc.iter().chain(&cc).map(|p| p[1]).fold(f64::INFINITY, f64::min);
                let text = format!(
                    "Q_H,min = {}{us}\nQ_C,min = {}{us}\nrecovered {}{us}",
                    fmt_val(qx(tg.qh), o.decimals),
                    fmt_val(qx(tg.qc), o.decimals),
                    fmt_val(qx(composite(&hot).last().map(|p| p[1]).unwrap_or(0.0) - tg.qc), o.decimals)
                );
                let x = hc[0][0].min(cc[0][0]);
                let _ = bot;
                spec.texts.push(TextSpec::pinned([x, top], text, HAlign::Left, 1, 0.8));
            }
        }
        View::Grand => {
            let tg = targets(&cs, dt);
            spec.x_label = if def.x_label.is_empty() { ql("Net heat flow Q_dot") } else { owned(&crate::varname::label_segs(&def.x_label)) };
            spec.y_label = if def.y_label.is_empty() { tl("Shifted temperature T*") } else { owned(&crate::varname::label_segs(&def.y_label)) };
            let pts: Vec<[f64; 2]> = tg.gcc.iter().map(|p| [qx(p[1]), tx(p[0])]).collect();
            let mut s = SeriesSpec::line(pts.clone(), st.color(0), st.line_pt * 1.4);
            s.label = vec![Lbl::Text("Grand composite curve".into())];
            s.legend = true;
            s.tips = pts.iter().map(|p| format!("T* = {} {tsym}\nQ̇ = {}{us}", fmt_val(p[1], -1), fmt_val(p[0], -1))).collect();
            spec.series.push(s);
            spec.vlines.push(VLineSpec { x: 0.0, y: f64::NAN, label: String::new(), color: [150, 150, 150] });
            if o.targets {
                if let (Some(f), Some(l)) = (pts.first(), pts.last()) {
                    spec.texts.push(TextSpec::pinned(*f, format!(" Q_H,min = {}{us}", fmt_val(f[0], o.decimals)), HAlign::Left, 0, 0.8));
                    spec.texts.push(TextSpec::pinned(*l, format!(" Q_C,min = {}{us}", fmt_val(l[0], o.decimals)), HAlign::Left, 0, 0.8));
                }
            }
            if o.show_pinch {
                // where the cascade is least: the pinch (zero), or the end a
                // threshold problem reaches zero at
                let at = if tg.pinch.is_finite() { tg.gcc.iter().find(|p| p[0] == tg.pinch) } else { tg.gcc.iter().min_by(|a, b| a[1].total_cmp(&b[1])) };
                if let Some(p) = at {
                    let mut m = SeriesSpec::line(vec![[qx(p[1]), tx(p[0])]], st.ink().fg, 0.0);
                    m.line = LineKind::None;
                    m.marker = Marker::Circle;
                    m.size = st.marker_pt * 1.2;
                    m.marker_color = st.ink().fg;
                    spec.series.push(m);
                    let text = if tg.pinch.is_finite() {
                        format!(" pinch, T* = {} {tsym}", fmt_val(tx(p[0]), -1))
                    } else {
                        format!(" no pinch (threshold problem)\n least at T* = {} {tsym}", fmt_val(tx(p[0]), -1))
                    };
                    spec.texts.push(TextSpec::pinned([qx(p[1]), tx(p[0])], text, HAlign::Left, 0, 0.8));
                }
            }
        }
    }
    spec
}

/// The exchanger chain: every heat exchanger of the cycle diagram in its
/// own interval of the duty axis, with its hot and cold profiles.
fn chain_spec(spec: &mut PlotSpec, def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) {
    let o = &def.ch.composite;
    let m = &inp.analysis.model;
    let tu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::Plain, &m.unit_system);
    let du = crate::units_ui::dim_unit(inp.unit_prefs, Dim::TEMP, crate::units_ui::Kind::TempDiff, &m.unit_system);
    let pu = crate::units_ui::dim_unit(inp.unit_prefs, Dim::POWER, crate::units_ui::Kind::Plain, &m.unit_system);
    let (tx, qx) = (|t: f64| tu.from_si(t), |q: f64| pu.from_si(q));
    let us = format!(" {}", pu.symbol);
    let (tsym, dsym) = (crate::varname::unit_shown(&tu.symbol), crate::varname::unit_shown(&du.symbol));
    spec.x_label = if def.x_label.is_empty() { owned(&crate::varname::label_segs(&format!("Q_dot [{}]", pu.symbol))) } else { owned(&crate::varname::label_segs(&def.x_label)) };
    spec.y_label = if def.y_label.is_empty() { owned(&crate::varname::label_segs(&format!("T [{}]", tu.symbol))) } else { owned(&crate::varname::label_segs(&def.y_label)) };
    let Some(d) = inp.cycle else {
        spec.notes.push("The exchanger chain needs the project's cycle diagram.".into());
        return;
    };
    if inp.analysis.solution.is_none() {
        spec.notes.push("Solve the model to see the exchanger chain.".into());
        return;
    }
    let p = profiles(d, inp);
    let (hx, skipped) = (p.0.clone(), &p.1);
    for (_, l) in skipped.iter().filter(|(id, _)| !o.chain_off.contains(id)) {
        spec.notes.push(format!("{l}: not drawn (connect its four streams with state numbers; the hot side must cool and the cold side heat)."));
    }
    let n_all = hx.len() + skipped.len();
    let ch = chain(hx, o.chain_order, &o.chain_off, &o.chain_custom);
    if ch.is_empty() {
        if n_all == 0 {
            spec.notes.push("No heat exchanger to draw: add heat exchangers to the cycle diagram (Cycle tab) and connect their four streams.".into());
        } else if skipped.iter().all(|(id, _)| o.chain_off.contains(id)) {
            spec.notes.push("Every heat exchanger is left out (Exchangers, in the side panel).".into());
        }
        return;
    }
    let lw = st.line_pt * 1.4;
    for (k, (h, q0)) in ch.iter().enumerate() {
        let q = h.duty();
        let pts = |hot: bool| -> Vec<[f64; 2]> { h.pr.iter().map(|p| [qx(q0 + p.0), tx(if hot { p.1 } else { p.2 })]).collect() };
        for hot in [true, false] {
            let p = pts(hot);
            let side = if hot { "hot" } else { "cold" };
            let mut s = SeriesSpec::line(p.clone(), if hot { o.hot } else { o.cold }, lw);
            s.alpha = o.alpha[if hot { 0 } else { 1 }];
            if k == 0 {
                s.label = vec![Lbl::Text(if hot { "Hot side" } else { "Cold side" }.into())];
                s.legend = true;
            }
            s.tips =
                h.pr.iter()
                    .zip(&p)
                    .map(|(r, xy)| format!("{}, {side} side\nT = {} {tsym}\nQ̇ = {}{us} of {}{us}", h.label, fmt_val(xy[1], -1), fmt_val(qx(r.0), -1), fmt_val(qx(q), -1)))
                    .collect();
            spec.series.push(s);
        }
        if o.chain_sep && k > 0 {
            spec.vlines.push(VLineSpec { x: qx(*q0), y: f64::NAN, label: String::new(), color: [150, 150, 150] });
        }
        // a label moved by hand sits centred where it was put; the others
        // are placed automatically near their point, clear of the curves
        let label = |spec: &mut PlotSpec, key: String, auto: [f64; 2], above: bool, text: String| {
            let t = match o.chain_at.get(&key) {
                Some(&[f, t]) if f.is_finite() && t.is_finite() => TextSpec::pinned([qx(q0 + f * q), tx(t)], text, HAlign::Center, 0, 0.85),
                _ => TextSpec { at: [qx(auto[0]), tx(auto[1])], text, color: None, above, bold: false, rel: 0.85, pin: None },
            };
            spec.movable.push((spec.texts.len(), key));
            spec.texts.push(t);
        };
        if o.chain_names {
            let top = h.pr.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
            label(spec, format!("hx{}", h.id), [q0 + 0.5 * q, top], true, h.label.clone());
        }
        if o.chain_pinch {
            if let Some(j) = (0..h.pr.len()).min_by(|a, b| (h.pr[*a].1 - h.pr[*a].2).total_cmp(&(h.pr[*b].1 - h.pr[*b].2))) {
                let (qj, th, tc) = h.pr[j];
                let mut s = SeriesSpec::line(vec![[qx(q0 + qj), tx(th)], [qx(q0 + qj), tx(tc)]], st.ink().fg, st.line_pt);
                s.line = LineKind::Dashed;
                s.marker = Marker::Circle;
                s.size = st.marker_pt;
                s.marker_color = st.ink().fg;
                s.tips = vec![format!("{}: minimum approach\nΔT = {} {dsym}", h.label, fmt_val(du.from_si(th - tc), -1)); 2];
                spec.series.push(s);
                let text = format!("ΔT = {} {dsym}", fmt_val(du.from_si(th - tc), o.decimals));
                label(spec, format!("dt{}", h.id), [q0 + qj, 0.5 * (th + tc)], false, text);
            }
        }
    }
}

pub fn side(ui: &mut egui::Ui, def: &mut PlotDef, inp: &PlotInputs, scope: &Scope) {
    let o = &mut def.ch.composite;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut o.view, View::Composite, "Composite curves");
        ui.selectable_value(&mut o.view, View::Grand, "Grand composite");
        ui.selectable_value(&mut o.view, View::Streams, "Streams");
        ui.selectable_value(&mut o.view, View::Chain, "Exchanger chain")
            .on_hover_text("The heat exchangers of the cycle diagram, each in its own duty interval with its own hot and cold profiles");
    });
    if o.view == View::Chain {
        chain_side(ui, o, inp);
        return;
    }
    ui.horizontal(|ui| {
        ui.label("ΔT_min");
        ui.add(egui::TextEdit::singleline(&mut o.dt_min).desired_width(90.0).font(egui::TextStyle::Monospace));
        let v = scope.eval(&o.dt_min).map(|r| r.0);
        match v {
            Ok(v) => ui.label(RichText::new(format!("= {}", fmt_val(v, -1))).small().weak()),
            Err(e) => ui.label(RichText::new("⚠").color(egui::Color32::from_rgb(200, 120, 0))).on_hover_text(e),
        };
    });
    ui.strong("Streams");
    ui.label(
        RichText::new("A stream between two states follows the fluid's real T(h); a linear one has a constant heat capacity. Hot or cold is found from the temperatures.")
            .small()
            .weak(),
    );
    let mut remove = None;
    for (i, s) in o.streams.iter_mut().enumerate() {
        ui.push_id(("stream", i), |ui| {
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.on, "");
                ui.add(egui::TextEdit::singleline(&mut s.name).hint_text("name").desired_width(90.0));
                ui.selectable_value(&mut s.mode, StreamMode::States, "states");
                ui.selectable_value(&mut s.mode, StreamMode::Linear, "linear");
                if ui.small_button("del").clicked() {
                    remove = Some(i);
                }
            });
            match s.mode {
                StreamMode::States => {
                    ui.horizontal(|ui| {
                        ui.label("state");
                        ui.add(egui::DragValue::new(&mut s.from).range(0..=999));
                        ui.label("to");
                        ui.add(egui::DragValue::new(&mut s.to).range(0..=999));
                        ui.add(egui::TextEdit::singleline(&mut s.fluid).hint_text("fluid (auto)").desired_width(70.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("m [kg/s]");
                        ui.add(egui::TextEdit::singleline(&mut s.m).hint_text("m array").desired_width(90.0).font(egui::TextStyle::Monospace));
                    });
                }
                StreamMode::Linear => {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut s.t_in).hint_text("T in").desired_width(60.0));
                        ui.label("to");
                        ui.add(egui::TextEdit::singleline(&mut s.t_out).hint_text("T out").desired_width(60.0));
                        ui.add(egui::TextEdit::singleline(&mut s.q).hint_text("duty").desired_width(70.0));
                    });
                }
            }
        });
    }
    if let Some(i) = remove {
        o.streams.remove(i);
    }
    if ui.button("+ stream").clicked() {
        let n = o.streams.len();
        let last = o.streams.last().map(|s| s.to).unwrap_or(1);
        o.streams.push(Stream { name: format!("Stream {}", n + 1), from: last, to: last + 1, ..Default::default() });
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Colours");
        crate::colour_ui::edit_srgba(ui, &mut o.hot, &mut o.alpha[0]).on_hover_text("Hot composite");
        crate::colour_ui::edit_srgba(ui, &mut o.cold, &mut o.alpha[1]).on_hover_text("Cold composite");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.shade, "Shade recovery");
        ui.checkbox(&mut o.show_pinch, "Pinch");
        ui.checkbox(&mut o.targets, "Targets");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.shifted, "Shifted temperatures");
        crate::charts::decimals_ui(ui, &mut o.decimals);
    });
}

fn chain_side(ui: &mut egui::Ui, o: &mut CompositeOpts, inp: &PlotInputs) {
    ui.label(
        RichText::new("Every heat exchanger of the cycle diagram (Cycle tab) with its four streams connected, side by side on one duty axis; the profiles are those of each exchanger's T-Q chart.")
            .small()
            .weak(),
    );
    ui.horizontal_wrapped(|ui| {
        ui.label("Order");
        ui.selectable_value(&mut o.chain_order, ChainOrder::ColdSide, "cold-side temperature")
            .on_hover_text("Coldest first, by the duty-weighted mean temperature of each exchanger's cold side");
        ui.selectable_value(&mut o.chain_order, ChainOrder::Diagram, "as in the diagram");
        ui.selectable_value(&mut o.chain_order, ChainOrder::Custom, "custom").on_hover_text("As arranged with the arrows below");
    });
    ui.strong("Exchangers");
    ui.label(RichText::new("In drawing order. The arrows move an exchanger (custom order); the box leaves it out.").small().weak());
    let ids = chain_list(o, inp);
    if ids.is_empty() {
        ui.label(RichText::new("The cycle diagram has no heat exchanger.").small().weak());
    }
    let mut swap = None;
    let n = ids.len();
    for (k, (id, label)) in ids.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.add_enabled(k > 0, egui::Button::new("⏶").small()).on_hover_text("Move up (earlier on the duty axis)").clicked() {
                swap = Some((k, k - 1));
            }
            if ui.add_enabled(k + 1 < n, egui::Button::new("⏷").small()).on_hover_text("Move down (later on the duty axis)").clicked() {
                swap = Some((k, k + 1));
            }
            let mut on = !o.chain_off.contains(id);
            if ui.checkbox(&mut on, if label.is_empty() { format!("#{id}") } else { label.clone() }).changed() {
                if on {
                    o.chain_off.retain(|x| x != id);
                } else {
                    o.chain_off.push(*id);
                }
            }
        });
    }
    if let Some((a, b)) = swap {
        let mut v: Vec<u32> = ids.iter().map(|x| x.0).collect();
        v.swap(a, b);
        o.chain_custom = v;
        o.chain_order = ChainOrder::Custom;
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Colours");
        crate::colour_ui::edit_srgba(ui, &mut o.hot, &mut o.alpha[0]).on_hover_text("Hot side");
        crate::colour_ui::edit_srgba(ui, &mut o.cold, &mut o.alpha[1]).on_hover_text("Cold side");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.chain_names, "Names");
        ui.checkbox(&mut o.chain_sep, "Separators");
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.chain_pinch, "Minimum approach").on_hover_text("Each exchanger's smallest hot-cold temperature difference, marked and labelled with its value");
        if o.chain_pinch {
            crate::charts::decimals_ui(ui, &mut o.decimals);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four streams (CP in kW/K): cold 20→180 °C CP 20, hot 250→40 °C CP 15,
    /// cold 140→230 °C CP 30, hot 200→80 °C CP 25, ΔT_min = 10 K. Problem
    /// table by hand: surpluses 150, -600, 100, -400, 1400, -200, -200 kW
    /// in the shifted intervals 245/235/195/185/145/75/35/25 °C; the cascade
    /// is lowest (-750) at 145 °C, so Q_H,min = 750 kW, Q_C,min = 1000 kW and
    /// the pinch is at 145 °C shifted (150 °C hot, 140 °C cold). This is the
    /// four-stream example of Kemp (2007), Pinch Analysis and Process
    /// Integration, 2nd ed., ch. 2 (7.5 MW / 10 MW in its units).
    #[test]
    fn four_stream_problem() {
        let k = |c: f64| c + 273.15;
        let cs = vec![
            curve_linear("1 cold", k(20.0), k(180.0), 20.0 * 160.0).unwrap(),
            curve_linear("2 hot", k(250.0), k(40.0), 15.0 * 210.0).unwrap(),
            curve_linear("3 cold", k(140.0), k(230.0), 30.0 * 90.0).unwrap(),
            curve_linear("4 hot", k(200.0), k(80.0), 25.0 * 120.0).unwrap(),
        ];
        let t = targets(&cs, 10.0);
        assert!((t.qh - 750.0).abs() < 1e-6, "{}", t.qh);
        assert!((t.qc - 1000.0).abs() < 1e-6, "{}", t.qc);
        assert!((t.pinch - k(145.0)).abs() < 1e-9, "{}", t.pinch);
        // the composites placed as drawn come closest at the pinch, ΔT_min apart
        let hot: Vec<&Curve> = cs.iter().filter(|c| c.hot).collect();
        let cold: Vec<&Curve> = cs.iter().filter(|c| !c.hot).collect();
        let (_, th, tc) = closest_approach(&composite(&hot), &composite(&cold), t.qc).unwrap();
        assert!((th - k(150.0)).abs() < 1e-6 && (tc - k(140.0)).abs() < 1e-6, "{th} {tc}");
    }

    /// A linear exchanger profile: cold side from `c0` to `c1` K, hot side
    /// 20 K above, duty `q` W.
    fn hx(id: u32, label: &str, c0: f64, c1: f64, q: f64) -> HxProfile {
        HxProfile { id, label: label.into(), pr: (0..=4).map(|j| j as f64 / 4.0).map(|f| (q * f, c0 + 20.0 + (c1 - c0) * f, c0 + (c1 - c0) * f)).collect() }
    }

    /// Chain order (coldest cold side first, or the diagram's) and the
    /// cumulative duty at which each interval starts.
    #[test]
    fn chain_order_and_offsets() {
        let hxs = vec![hx(1, "PHX", 700.0, 1000.0, 100.0), hx(2, "WCC", 290.0, 300.0, 50.0), hx(3, "RHX", 350.0, 650.0, 80.0)];
        assert!((hxs[2].mean_cold() - 500.0).abs() < 1e-9);
        let ids = |c: &[(HxProfile, f64)]| c.iter().map(|(h, q0)| (h.id, *q0)).collect::<Vec<_>>();
        assert_eq!(ids(&chain(hxs.clone(), ChainOrder::ColdSide, &[], &[])), vec![(2, 0.0), (3, 50.0), (1, 130.0)]);
        assert_eq!(ids(&chain(hxs.clone(), ChainOrder::Diagram, &[], &[])), vec![(1, 0.0), (2, 100.0), (3, 150.0)]);
        assert_eq!(ids(&chain(hxs.clone(), ChainOrder::ColdSide, &[3], &[])), vec![(2, 0.0), (1, 50.0)]);
        // by hand: the listed ones first, in that order, the rest by cold side
        assert_eq!(ids(&chain(hxs.clone(), ChainOrder::Custom, &[], &[1, 2, 3])), vec![(1, 0.0), (2, 100.0), (3, 150.0)]);
        assert_eq!(ids(&chain(hxs.clone(), ChainOrder::Custom, &[], &[3])), vec![(3, 0.0), (2, 80.0), (1, 130.0)]);
        assert_eq!(ids(&chain(hxs, ChainOrder::Custom, &[2], &[])), vec![(3, 0.0), (1, 80.0)]);
    }

    /// The chain of the recuperated Brayton example: the recuperator's hot
    /// and cold profiles, its duty that of its own T-Q chart, the hot side
    /// above the cold one everywhere.
    #[test]
    fn chain_of_recuperated_brayton() {
        use crate::analysis::{run, Request};
        use crate::plots::{PlotInputs, PlotKind, PlotsState};
        let t = crate::templates::ALL.iter().find(|t| t.name == "Recuperated Brayton").unwrap();
        let s = crate::app::Settings { text: t.script.to_string(), cycle: (t.diagram)(), ..Default::default() };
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
        let studies = crate::studies_ui::StudiesUi::default();
        let inp = PlotInputs { analysis: &a, tables: &s.tables, studies: &studies, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text, cycle: Some(&s.cycle) };
        let mut def = crate::plots::PlotsUi::new_plot(PlotKind::Composite, &PlotsState::default(), &inp);
        def.ch.composite.view = View::Chain;
        def.ch.composite.chain_pinch = true;
        let st = PlotStyle::default();
        let id = s.cycle.comps.iter().find(|c| c.label == "Recuperator").unwrap().id;
        let spec = spec(&def, &inp, &st);
        assert!(spec.notes.is_empty(), "{:?}", spec.notes);
        // hot, cold and the minimum-approach marker of the one exchanger
        assert_eq!(spec.series.len(), 3);
        assert!(spec.vlines.is_empty());
        // the name and the ΔT label, both placed automatically and movable
        assert_eq!(spec.texts.len(), 2);
        assert_eq!(spec.texts[0].text, "Recuperator");
        assert!(spec.texts[0].pin.is_none() && spec.texts[1].pin.is_none());
        let (h, c) = (&spec.series[0].pts, &spec.series[1].pts);
        assert_eq!(h.len(), c.len());
        assert!(h.iter().zip(c).all(|(h, c)| h[0] == c[0] && h[1] > c[1]));
        // the marker spans the smallest difference of the profiles
        let dt = h.iter().zip(c).map(|(h, c)| h[1] - c[1]).fold(f64::INFINITY, f64::min);
        let mk = &spec.series[2].pts;
        assert!((mk[0][1] - mk[1][1] - dt).abs() < 1e-9 * dt.max(1.0), "{mk:?} {dt}");
        assert!(spec.texts[1].text.starts_with("ΔT = "), "{}", spec.texts[1].text);
        let keys: Vec<&str> = spec.movable.iter().map(|m| m.1.as_str()).collect();
        assert_eq!(keys, [format!("hx{id}"), format!("dt{id}")]);
        // the number follows the decimals set for the plot
        def.ch.composite.decimals = 2;
        let s2 = super::spec(&def, &inp, &st);
        let num = s2.texts[1].text.trim_start_matches("ΔT = ").split(' ').next().unwrap().to_string();
        assert_eq!(num.split('.').nth(1).map(str::len), Some(2), "{}", s2.texts[1].text);
        def.ch.composite.decimals = -1;
        let cinp = crate::cycle::CycleInputs { analysis: &a, display_units: &du, unit_prefs: Some(&s.unit_prefs), script: &s.text };
        let r = crate::components::report(&s.cycle, &cinp, id, Default::default());
        let tq = r.charts.iter().find(|c| c.title.starts_with("T-Q")).unwrap();
        let q = tq.lines[0].pts.last().unwrap()[0];
        assert!(q > 0.0 && (h.last().unwrap()[0] - q).abs() <= 1e-9 * q, "{} {q}", h.last().unwrap()[0]);
        // the name dragged to a point stays centred there, kept as a
        // fraction of the interval and a temperature
        let key = &spec.movable[0].1;
        let at = [0.25 * h.last().unwrap()[0], 300.0];
        crate::pinch::move_name(&mut def, &inp, key, at);
        let f = def.ch.composite.chain_at[&format!("hx{id}")];
        assert!((f[0] - 0.25).abs() < 1e-9, "{f:?}");
        let spec = super::spec(&def, &inp, &st);
        assert!(spec.texts[0].pin.is_some_and(|p| p.v == 0 && p.align == HAlign::Center));
        assert!((spec.texts[0].at[0] - at[0]).abs() < 1e-9 * at[0] && (spec.texts[0].at[1] - at[1]).abs() < 1e-9, "{:?}", spec.texts[0].at);
        // leaving the exchanger out leaves nothing to draw, and says so
        def.ch.composite.chain_off = vec![id];
        let spec = super::spec(&def, &inp, &st);
        assert!(spec.series.is_empty() && spec.notes.len() == 1 && spec.notes[0].starts_with("Every heat exchanger"), "{:?}", spec.notes);
    }
}
