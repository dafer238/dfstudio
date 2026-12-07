//! Sankey and Grassmann diagrams: flows between nodes drawn as bands whose
//! width is proportional to the flow (Schmidt, 2008, J. Ind. Ecol. 12(1)
//! 82–94). A Grassmann diagram is the exergy form (Szargut, Morris &
//! Steward, 1988; Bejan, Tsatsaronis & Moran, 1996, §3.5): exergy
//! destroyed inside a component leaves it as a band that narrows to a
//! point, exergy lost to the surroundings as an arrow.
//!
//! The flows are any values: variables or expressions of the solution
//! (energy, exergy, mass, cost...). The layout places each node in the
//! column of its longest path from a source, sinks in the last column
//! (Sugiyama, Tagawa & Toda, 1981), orders flows at each node by the height
//! of their other end, and relaxes the node heights towards the weighted
//! mean of their neighbours, as d3-sankey does (Bostock, 2012). Flows that
//! go back to an earlier column (recirculation) are routed under the
//! diagram.

use crate::charts::fmt_val;
use crate::expr::Scope;
use crate::figplot::{PatchSpec, PlotSpec, TextSpec};
use crate::figure::HAlign;
use crate::plots::{PlotDef, PlotInputs};
use crate::plotstyle::PlotStyle;
use eframe::egui::{self, RichText};
use std::collections::HashMap;

/// How a flow ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum End {
    /// In its target node.
    #[default]
    Node,
    /// An arrow turning down out of the diagram (a loss to the surroundings).
    Arrow,
    /// A band turning down and narrowing to a point (destroyed, as exergy
    /// destruction).
    Wedge,
    /// An arrow out to the right (a product, such as the net power).
    Out,
}

impl End {
    const ALL: [End; 4] = [End::Node, End::Out, End::Arrow, End::Wedge];
    fn label(self) -> &'static str {
        match self {
            End::Node => "node",
            End::Out => "output (arrow right)",
            End::Arrow => "loss (arrow down)",
            End::Wedge => "destroyed (wedge)",
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Flow {
    pub from: String,
    pub to: String,
    pub expr: String,
    /// Text on the band (empty: none).
    pub label: String,
    pub color: Option<[u8; 3]>,
    /// Opacity of the band; `None`: the chart's band opacity.
    pub alpha: Option<f32>,
    pub end: End,
}

impl Flow {
    pub fn new(from: &str, to: &str, expr: &str) -> Self {
        Flow { from: from.into(), to: to.into(), expr: expr.into(), ..Default::default() }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct NodeStyle {
    pub name: String,
    pub color: Option<[u8; 3]>,
    /// Opacity of the node; `None`: opaque.
    pub alpha: Option<f32>,
    /// Column set by hand (counted from 0); `None`: automatic.
    pub column: Option<u32>,
    /// Text shown for the node (empty: its name).
    pub label: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ColorBy {
    #[default]
    Source,
    Target,
    /// One colour for every band.
    Single,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SankeyOpts {
    pub flows: Vec<Flow>,
    pub nodes: Vec<NodeStyle>,
    /// Grassmann look: one colour, thin nodes.
    pub grassmann: bool,
    pub color_by: ColorBy,
    pub band_color: [u8; 3],
    /// Opacity of the bands.
    pub alpha: f32,
    /// Node width as a fraction of the column spacing.
    pub node_width: f32,
    /// Space between nodes of a column, as a fraction of the height.
    pub gap: f32,
    /// Width / height of the drawing.
    pub aspect: f32,
    /// Curvature of the bands (0: straight, 1: S-shaped).
    pub curvature: f32,
    pub values: bool,
    /// Values as a percentage of the total input.
    pub percent: bool,
    pub decimals: i32,
    /// Unit shown after the values (empty: the variables').
    pub unit: String,
    /// Labels of the flows on the bands.
    pub flow_labels: bool,
    /// Iterations of the height relaxation.
    pub relax: usize,
    /// Sinks in the last column.
    pub justify: bool,
}

impl Default for SankeyOpts {
    fn default() -> Self {
        SankeyOpts {
            flows: Vec::new(),
            nodes: Vec::new(),
            grassmann: false,
            color_by: ColorBy::Source,
            band_color: [0, 114, 178],
            alpha: 0.55,
            node_width: 0.08,
            gap: 0.06,
            aspect: 1.8,
            curvature: 0.5,
            values: true,
            percent: false,
            decimals: -1,
            unit: String::new(),
            flow_labels: false,
            relax: 6,
            justify: true,
        }
    }
}

struct Node {
    name: String,
    col: usize,
    value: f64,
    y0: f64,
    y1: f64,
    inflow: f64,
    outflow: f64,
}

/// Cubic Bézier from a to b with horizontal tangents.
fn bezier(a: [f64; 2], b: [f64; 2], c: f64, n: usize) -> Vec<[f64; 2]> {
    let dx = (b[0] - a[0]) * c;
    let (p1, p2) = ([a[0] + dx, a[1]], [b[0] - dx, b[1]]);
    (0..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            [w[0] * a[0] + w[1] * p1[0] + w[2] * p2[0] + w[3] * b[0], w[0] * a[1] + w[1] * p1[1] + w[2] * p2[1] + w[3] * b[1]]
        })
        .collect()
}

/// A band of width `w(t)` (t from 0 to 1 along it) around a centre line.
fn ribbon(c: &[[f64; 2]], w: impl Fn(f64) -> f64) -> Vec<[f64; 2]> {
    let n = c.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (c[i.saturating_sub(1)], c[(i + 1).min(n - 1)]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1e-12);
        let (nx, ny) = (-dy / l, dx / l);
        let h = 0.5 * w(i as f64 / (n - 1).max(1) as f64);
        left.push([c[i][0] + nx * h, c[i][1] + ny * h]);
        right.push([c[i][0] - nx * h, c[i][1] - ny * h]);
    }
    right.reverse();
    left.extend(right);
    left
}

/// Quarter circle from angle a0 to a1 (radians) around a centre.
fn arc(cx: f64, cy: f64, r: f64, a0: f64, a1: f64, n: usize) -> Vec<[f64; 2]> {
    (0..=n).map(|k| a0 + (a1 - a0) * k as f64 / n as f64).map(|a| [cx + r * a.cos(), cy + r * a.sin()]).collect()
}

pub fn spec(def: &PlotDef, inp: &PlotInputs, st: &PlotStyle) -> PlotSpec {
    let o = &def.ch.sankey;
    let mut spec = PlotSpec { title: def.title.clone(), legend: false, frameless: true, ..Default::default() };
    let scope = Scope { analysis: inp.analysis, display_units: inp.display_units };
    // values
    let mut unit = o.unit.clone();
    let flows: Vec<(usize, f64)> = o
        .flows
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let (v, u) = scope.eval(&f.expr).ok()?;
            if unit.is_empty() {
                unit = u;
            }
            (v.is_finite() && v.abs() > 0.0 && !f.from.trim().is_empty()).then_some((i, v.abs()))
        })
        .collect();
    if flows.is_empty() {
        return spec;
    }
    // nodes in order of appearance
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut nodes: Vec<Node> = Vec::new();
    let mut add = |n: &str, nodes: &mut Vec<Node>| -> usize {
        *index.entry(n.trim().to_string()).or_insert_with(|| {
            nodes.push(Node { name: n.trim().to_string(), col: 0, value: 0.0, y0: 0.0, y1: 0.0, inflow: 0.0, outflow: 0.0 });
            nodes.len() - 1
        })
    };
    // (flow index, source node, target node or none, value)
    let mut edges: Vec<(usize, usize, Option<usize>, f64)> = Vec::new();
    for &(i, v) in &flows {
        let f = &o.flows[i];
        let a = add(&f.from, &mut nodes);
        let b = (f.end == End::Node && !f.to.trim().is_empty()).then(|| add(&f.to, &mut nodes));
        edges.push((i, a, b, v));
    }
    let nn = nodes.len();
    for &(_, a, b, v) in &edges {
        nodes[a].outflow += v;
        if let Some(b) = b {
            nodes[b].inflow += v;
        }
    }
    for n in &mut nodes {
        n.value = n.inflow.max(n.outflow);
    }
    // back edges (recirculation) by depth-first search from the sources
    let mut back = vec![false; edges.len()];
    {
        let mut state = vec![0u8; nn];
        fn dfs(u: usize, edges: &[(usize, usize, Option<usize>, f64)], state: &mut [u8], back: &mut [bool]) {
            state[u] = 1;
            for (k, e) in edges.iter().enumerate() {
                if e.1 != u {
                    continue;
                }
                if let Some(v) = e.2 {
                    match state[v] {
                        0 => dfs(v, edges, state, back),
                        1 => back[k] = true,
                        _ => {}
                    }
                }
            }
            state[u] = 2;
        }
        let mut order: Vec<usize> = (0..nn).filter(|&u| nodes[u].inflow == 0.0).collect();
        order.extend(0..nn);
        for u in order {
            if state[u] == 0 {
                dfs(u, &edges, &mut state, &mut back);
            }
        }
    }
    // columns: longest path from a source over forward edges
    let style_of = |name: &str| o.nodes.iter().find(|n| n.name.trim() == name);
    let mut col = vec![0usize; nn];
    for _ in 0..nn {
        let mut changed = false;
        for (k, e) in edges.iter().enumerate() {
            if let (Some(b), false) = (e.2, back[k]) {
                if col[b] < col[e.1] + 1 {
                    col[b] = col[e.1] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let ncol = col.iter().copied().max().unwrap_or(0) + 1;
    if o.justify {
        for u in 0..nn {
            let has_out = edges.iter().enumerate().any(|(k, e)| e.1 == u && e.2.is_some() && !back[k]);
            if !has_out && nodes[u].inflow > 0.0 && edges.iter().all(|e| e.1 != u || e.2.is_none()) {
                col[u] = ncol - 1;
            }
        }
    }
    for (u, n) in nodes.iter_mut().enumerate() {
        n.col = style_of(&n.name).and_then(|s| s.column).map(|c| c as usize).unwrap_or(col[u]);
    }
    // with the final columns (some set by hand), a flow into the same or an
    // earlier column is recirculation, routed under the diagram
    for (kk, e) in edges.iter().enumerate() {
        if let Some(b) = e.2 {
            back[kk] = nodes[b].col <= nodes[e.1].col;
        }
    }
    let ncol = nodes.iter().map(|n| n.col).max().unwrap_or(0) + 1;
    // vertical scale: the fullest column fills the height
    let h = 1.0f64;
    let gap = (o.gap.clamp(0.0, 0.5) as f64) * h;
    let mut k = f64::INFINITY;
    for c in 0..ncol {
        let members: Vec<&Node> = nodes.iter().filter(|n| n.col == c).collect();
        let sum: f64 = members.iter().map(|n| n.value).sum();
        if sum > 0.0 {
            k = k.min((h - gap * (members.len() as f64 - 1.0)).max(0.1 * h) / sum);
        }
    }
    if !k.is_finite() {
        return spec;
    }
    let spacing = if ncol > 1 { o.aspect.max(0.3) as f64 * h / (ncol - 1) as f64 } else { 1.0 };
    let nw = (o.node_width.clamp(0.005, 0.5) as f64) * spacing * if o.grassmann { 0.4 } else { 1.0 };
    // initial heights: stacked from the top in order of appearance
    for c in 0..ncol {
        let mut y = h;
        for n in nodes.iter_mut().filter(|n| n.col == c) {
            n.y1 = y;
            n.y0 = y - n.value * k;
            y = n.y0 - gap;
        }
    }
    let center = |n: &Node| 0.5 * (n.y0 + n.y1);
    let resolve = |nodes: &mut Vec<Node>, c: usize| {
        let mut ids: Vec<usize> = (0..nodes.len()).filter(|&u| nodes[u].col == c).collect();
        ids.sort_by(|a, b| center(&nodes[*b]).total_cmp(&center(&nodes[*a])));
        // push down from the top, then up from the bottom
        let mut y = h;
        for &u in &ids {
            let hh = nodes[u].y1 - nodes[u].y0;
            if nodes[u].y1 > y {
                nodes[u].y1 = y;
                nodes[u].y0 = y - hh;
            }
            y = nodes[u].y0 - gap;
        }
        let mut y = 0.0;
        for &u in ids.iter().rev() {
            let hh = nodes[u].y1 - nodes[u].y0;
            if nodes[u].y0 < y {
                nodes[u].y0 = y;
                nodes[u].y1 = y + hh;
            }
            y = nodes[u].y1 + gap;
        }
    };
    for it in 0..o.relax {
        let alpha = 0.99f64.powi(it as i32) * 0.8;
        let fwd = it % 2 == 0;
        let cols: Vec<usize> = if fwd { (1..ncol).collect() } else { (0..ncol.saturating_sub(1)).rev().collect() };
        for c in cols {
            for u in 0..nn {
                if nodes[u].col != c {
                    continue;
                }
                let (mut sw, mut sy) = (0.0, 0.0);
                for (kk, e) in edges.iter().enumerate() {
                    if back[kk] {
                        continue;
                    }
                    let other = if fwd { (e.2 == Some(u)).then_some(e.1) } else { (e.1 == u).then_some(e.2).flatten() };
                    if let Some(w) = other {
                        sw += e.3;
                        sy += e.3 * center(&nodes[w]);
                    }
                }
                if sw > 0.0 {
                    let dy = (sy / sw - center(&nodes[u])) * alpha;
                    nodes[u].y0 += dy;
                    nodes[u].y1 += dy;
                }
            }
            resolve(&mut nodes, c);
        }
    }
    // flow slots at each node: outgoing ordered by the target's height,
    // arrows and wedges at the bottom; incoming by the source's height
    let mut out_off = vec![0.0f64; nn];
    let mut in_off = vec![0.0f64; nn];
    let mut order: Vec<usize> = (0..edges.len()).collect();
    // forward flows by their target's height, then outputs to the right,
    // then losses turning down, then recirculation (innermost of the bends)
    let tgt_y = |kk: usize| {
        let e = &edges[kk];
        match (e.2, back[kk]) {
            (Some(b), false) => center(&nodes[b]),
            (Some(_), true) => -3e9,
            _ if o.flows[e.0].end == End::Out => -1e9,
            _ => -2e9,
        }
    };
    order.sort_by(|a, b| tgt_y(*b).total_cmp(&tgt_y(*a)));
    let mut src_slot = vec![(0.0, 0.0); edges.len()];
    for &kk in &order {
        let e = &edges[kk];
        let n = &nodes[e.1];
        // the outflows fill the node from the top (centred when they are less)
        let pad = 0.5 * (n.value - n.outflow) * k;
        let y1 = n.y1 - pad - out_off[e.1];
        src_slot[kk] = (y1 - e.3 * k, y1);
        out_off[e.1] += e.3 * k;
    }
    let mut order_in: Vec<usize> = (0..edges.len()).filter(|kk| edges[*kk].2.is_some()).collect();
    order_in.sort_by(|a, b| {
        let ya = if back[*a] { -1e9 } else { center(&nodes[edges[*a].1]) };
        let yb = if back[*b] { -1e9 } else { center(&nodes[edges[*b].1]) };
        yb.total_cmp(&ya)
    });
    let mut dst_slot = vec![(0.0, 0.0); edges.len()];
    for &kk in &order_in {
        let e = &edges[kk];
        let b = e.2.unwrap();
        let n = &nodes[b];
        let pad = 0.5 * (n.value - n.inflow) * k;
        let y1 = n.y1 - pad - in_off[b];
        dst_slot[kk] = (y1 - e.3 * k, y1);
        in_off[b] += e.3 * k;
    }
    // colours
    let node_color = |u: usize| -> [u8; 3] {
        if o.grassmann {
            return style_of(&nodes[u].name).and_then(|s| s.color).unwrap_or([60, 60, 60]);
        }
        style_of(&nodes[u].name).and_then(|s| s.color).unwrap_or(st.cat_color(u, nodes.len()))
    };
    let total_in: f64 = nodes.iter().filter(|n| n.inflow == 0.0).map(|n| n.outflow).sum();
    let us = if unit.is_empty() || unit == "-" { String::new() } else { format!(" {unit}") };
    let val = |v: f64| if o.percent && total_in > 0.0 { format!("{} %", fmt_val(100.0 * v / total_in, o.decimals)) } else { format!("{}{us}", fmt_val(v, o.decimals)) };
    let curv = o.curvature.clamp(0.0, 1.0) as f64;
    // bands turning down (losses, destruction, recirculation) bend around
    // one centre per node, so that they nest without crossing
    let r0 = 0.025 * h;
    let turns_down = |kk: usize| back[kk] || (edges[kk].2.is_none() && o.flows[edges[kk].0].end != End::Out);
    let mut bend_y = vec![f64::INFINITY; nn];
    for kk in (0..edges.len()).filter(|kk| turns_down(*kk)) {
        let u = edges[kk].1;
        bend_y[u] = bend_y[u].min(src_slot[kk].0 - r0);
    }
    // column positions: each gap at least the spacing, and wide enough for
    // the bands turning down after a column and the recirculation rising
    // before the next
    let mut need_out = vec![0.0f64; ncol];
    let mut need_in = vec![0.0f64; ncol];
    for (kk, e) in edges.iter().enumerate() {
        let w = e.3 * k;
        if turns_down(kk) {
            let c = nodes[e.1].col;
            need_out[c] = need_out[c].max(0.5 * (src_slot[kk].0 + src_slot[kk].1) - bend_y[e.1] + 0.7 * w);
        }
        if let (Some(b), true) = (e.2, back[kk]) {
            let c = nodes[b].col;
            need_in[c] = need_in[c].max(w + 0.04 * h + 0.02 * h);
        }
    }
    let mut xs = vec![0.0f64; ncol];
    for c in 1..ncol {
        let gap_c = (spacing - nw).max(need_out[c - 1] + need_in[c] + 0.06 * h);
        xs[c] = xs[c - 1] + nw + gap_c;
    }
    // a recirculation into the first column rises left of it
    let x_shift = need_in[0];
    let xcol = |c: usize| x_shift + xs[c];
    // exits: depth levels so that their labels (below the tips) do not overlap
    let low = nodes.iter().map(|n| n.y0).fold(f64::INFINITY, f64::min);
    let char_w = 0.034 * h;
    let step = 0.17 * h;
    let mut exits: Vec<(usize, f64)> = (0..edges.len())
        .filter(|kk| edges[*kk].2.is_none() && o.flows[edges[*kk].0].end != End::Out)
        .map(|kk| (kk, xcol(nodes[edges[kk].1].col) + nw + (0.5 * (src_slot[kk].0 + src_slot[kk].1) - bend_y[edges[kk].1])))
        .collect();
    exits.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut level_end: Vec<f64> = Vec::new();
    let mut level = vec![0usize; edges.len()];
    for &(kk, xv) in &exits {
        let f = &o.flows[edges[kk].0];
        let name = if f.to.trim().is_empty() { "out" } else { f.to.trim() };
        let chars = name.chars().count().max(if o.values { val(edges[kk].3).chars().count() } else { 0 }) as f64;
        let half = 0.5 * chars * char_w + 0.01 * h;
        let (x0, x1) = (xv - half, xv + half);
        let l = level_end.iter().position(|e| *e < x0).unwrap_or(level_end.len());
        if l == level_end.len() {
            level_end.push(x1);
        } else {
            level_end[l] = x1;
        }
        level[kk] = l;
    }
    let tip_top = low - 0.08 * h;
    let floor = tip_top - step * level_end.len() as f64 - 0.02 * h;
    let mut loops = 0usize;
    for (kk, e) in edges.iter().enumerate() {
        let f = &o.flows[e.0];
        let color = f.color.unwrap_or(match (o.grassmann, o.color_by) {
            (true, _) | (_, ColorBy::Single) => o.band_color,
            (_, ColorBy::Source) => node_color(e.1),
            (_, ColorBy::Target) => e.2.map(node_color).unwrap_or(node_color(e.1)),
        });
        let w = e.3 * k;
        let (s0, s1) = src_slot[kk];
        let ys = 0.5 * (s0 + s1);
        let x1 = xcol(nodes[e.1].col) + nw;
        let name_to = if f.to.trim().is_empty() { "out".to_string() } else { f.to.trim().to_string() };
        let tip = format!("{} → {}\n{}", nodes[e.1].name, name_to, val(e.3));
        let label_at: Option<[f64; 2]>;
        // down bend around the node's centre, as a centre line
        let cy = bend_y[e.1];
        let rr = ys - cy;
        let bend = || arc(x1, cy, rr, std::f64::consts::FRAC_PI_2, 0.0, 12);
        let poly = match (e.2, back[kk], f.end) {
            (Some(b), false, _) => {
                let (t0, t1) = dst_slot[kk];
                let x2 = xcol(nodes[b].col);
                let top = bezier([x1, s1], [x2, t1], curv, 32);
                let mut bot = bezier([x1, s0], [x2, t0], curv, 32);
                label_at = Some([0.5 * (x1 + x2), 0.5 * (top[16][1] + bot[16][1])]);
                bot.reverse();
                let mut p = top;
                p.extend(bot);
                p
            }
            (Some(b), true, _) => {
                // recirculation: down past the exits, back, and up into the target
                let (t0, t1) = dst_slot[kk];
                let x2 = xcol(nodes[b].col);
                loops += 1;
                let yb = floor - 0.05 * h * (loops - 1) as f64 - w / 2.0;
                let r2 = w / 2.0 + 0.02 * h;
                let rt = w / 2.0 + 0.04 * h;
                let yt = 0.5 * (t0 + t1);
                let xd = x1 + rr;
                let mut c = bend();
                c.push([xd, yb + r2]);
                c.extend(arc(xd - r2, yb + r2, r2, 0.0, -std::f64::consts::FRAC_PI_2, 8));
                c.push([x2 - rt + r2, yb]);
                c.extend(arc(x2 - rt + r2, yb + r2, r2, -std::f64::consts::FRAC_PI_2, -std::f64::consts::PI, 8));
                c.push([x2 - rt, yt - rt]);
                c.extend(arc(x2, yt - rt, rt, -std::f64::consts::PI, -1.5 * std::f64::consts::PI, 8));
                c.push([x2, yt]);
                label_at = Some([0.5 * (xd + x2), yb]);
                ribbon(&c, |_| w)
            }
            (None, _, End::Out) => {
                // an arrow out to the right, its head in proportion to the band
                let head = (0.45 * w).clamp(0.03 * h, 0.12 * h);
                let len = (0.3 * spacing).max(head * 1.8);
                let x2 = x1 + len;
                label_at = Some([x2, ys]);
                vec![[x1, s1], [x2 - head, s1], [x2 - head, s1 + 0.2 * w], [x2, ys], [x2 - head, s0 - 0.2 * w], [x2 - head, s0], [x1, s0]]
            }
            (None, _, end) => {
                // a loss turning down to an arrowhead, or destruction
                // narrowing to a point, ending at its label level
                let xd = x1 + rr;
                let tip_y = tip_top - step * level[kk] as f64;
                let head = if end == End::Wedge { 0.0 } else { (0.45 * w).clamp(0.025 * h, 0.1 * h) };
                let mut c = bend();
                let na = c.len();
                let bottom = (tip_y + head).min(cy - 1e-6);
                c.push([xd, bottom]);
                label_at = Some([xd, tip_y]);
                let n = c.len();
                if end == End::Wedge {
                    // full width round the bend, then narrowing to the tip
                    let (vlen, alen) = ((cy - bottom).max(1e-9), rr * std::f64::consts::FRAC_PI_2);
                    let frac = alen / (alen + vlen);
                    ribbon(&c, |t| if t <= frac || n <= na { w } else { w * (1.0 - (t - frac) / (1.0 - frac)).max(0.0) })
                } else {
                    let mut p = ribbon(&c, |_| w);
                    // the ribbon's +x side comes first: insert the head at the end
                    let at = c.len();
                    p.splice(at..at, [[xd + 0.5 * w + 0.2 * w, bottom], [xd, tip_y], [xd - 0.5 * w - 0.2 * w, bottom]]);
                    p
                }
            }
        };
        let mut p = PatchSpec::filled(poly, color);
        p.alpha = f.alpha.unwrap_or(o.alpha);
        p.tip = tip;
        spec.patches.push(p);
        // texts of the exits: their name and value
        if let Some(at) = label_at {
            let t = if o.values { format!("{name_to}\n{}", val(e.3)) } else { name_to.clone() };
            match (e.2, f.end) {
                (None, End::Out) => spec.texts.push(TextSpec::pinned([at[0] + 0.015 * spacing, at[1]], t, HAlign::Left, 0, 0.8)),
                (None, _) => spec.texts.push(TextSpec::pinned([at[0], at[1] - 0.01 * h], t, HAlign::Center, 1, 0.75)),
                _ => {}
            }
            if o.flow_labels && !f.label.is_empty() {
                let mut t = TextSpec::pinned(at, f.label.clone(), HAlign::Center, 0, 0.7);
                t.color = Some(st.ink().fg);
                spec.texts.push(t);
            }
        }
    }
    for (u, n) in nodes.iter().enumerate() {
        let x = xcol(n.col);
        let mut p = PatchSpec::rect(x, n.y0, x + nw, n.y1, node_color(u));
        p.alpha = style_of(&n.name).and_then(|s| s.alpha).unwrap_or(1.0);
        p.tip = format!("{}\nin {}\nout {}", n.name, val(n.inflow), val(n.outflow));
        spec.patches.push(p);
        let shown = style_of(&n.name).map(|s| s.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| n.name.clone());
        let text = if o.values { format!("{shown}\n{}", val(n.value)) } else { shown };
        let mid = 0.5 * (n.y0 + n.y1);
        let t = if n.col == 0 && ncol > 1 {
            TextSpec::pinned([x - 0.02 * spacing, mid], text, HAlign::Right, 0, 0.85)
        } else if n.col == ncol - 1 && !edges.iter().any(|e| e.1 == u && e.2.is_none() && o.flows[e.0].end == End::Out) {
            TextSpec::pinned([x + nw + 0.02 * spacing, mid], text, HAlign::Left, 0, 0.85)
        } else {
            TextSpec::pinned([x + nw / 2.0, n.y1 + 0.01 * h], text, HAlign::Center, -1, 0.85)
        };
        spec.texts.push(t);
    }
    spec
}

/// Names of the nodes of the flows, in order of appearance.
fn node_names(o: &SankeyOpts) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for f in &o.flows {
        let ends = if f.end == End::Node { vec![f.from.trim(), f.to.trim()] } else { vec![f.from.trim()] };
        for n in ends {
            if !n.is_empty() && !v.iter().any(|x| x == n) {
                v.push(n.to_string());
            }
        }
    }
    v
}

pub fn side(ui: &mut egui::Ui, def: &mut PlotDef, scope: &Scope, st: &PlotStyle) {
    let o = &mut def.ch.sankey;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut o.grassmann, false, "Sankey");
        ui.selectable_value(&mut o.grassmann, true, "Grassmann")
            .on_hover_text("Exergy look: one colour, thin nodes; set the destroyed exergy's flows to end as destroyed (wedge) and the losses as loss (arrow down)");
    });
    ui.strong("Flows");
    ui.label(RichText::new("from, to and value (a variable or an expression). A flow that ends as an arrow or destroyed needs no node.").small().weak());
    let mut remove = None;
    let mut up = None;
    for (i, f) in o.flows.iter_mut().enumerate() {
        ui.push_id(("flow", i), |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.from).hint_text("from").desired_width(80.0));
                ui.label("to");
                ui.add(egui::TextEdit::singleline(&mut f.to).hint_text(if f.end == End::Node { "to" } else { "name" }).desired_width(80.0));
                let mut c = f.color.unwrap_or(o.band_color);
                let mut a = f.alpha.unwrap_or(o.alpha);
                let r = crate::colour_ui::edit_srgba(ui, &mut c, &mut a).on_hover_text("Band colour and opacity (right-click: automatic)");
                if r.changed() {
                    f.color = Some(c);
                    f.alpha = (a != o.alpha).then_some(a);
                }
                if r.secondary_clicked() {
                    f.color = None;
                    f.alpha = None;
                }
                if i > 0 && ui.small_button("up").clicked() {
                    up = Some(i);
                }
                if ui.small_button("del").clicked() {
                    remove = Some(i);
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut f.expr).hint_text("value").desired_width(150.0).font(egui::TextStyle::Monospace));
                match scope.eval(&f.expr) {
                    Ok((v, u)) => {
                        ui.label(RichText::new(format!("= {}{}", fmt_val(v, -1), if u.is_empty() || u == "-" { String::new() } else { format!(" {u}") })).small().weak());
                    }
                    Err(e) if !f.expr.trim().is_empty() => {
                        ui.label(RichText::new("⚠").color(egui::Color32::from_rgb(200, 120, 0))).on_hover_text(e);
                    }
                    Err(_) => {}
                }
            });
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("end").width(110.0).selected_text(f.end.label()).show_ui(ui, |ui| {
                    for e in End::ALL {
                        ui.selectable_value(&mut f.end, e, e.label());
                    }
                });
                ui.add(egui::TextEdit::singleline(&mut f.label).hint_text("band text").desired_width(90.0));
            });
            ui.add_space(3.0);
        });
    }
    if let Some(i) = remove {
        o.flows.remove(i);
    }
    if let Some(i) = up {
        o.flows.swap(i, i - 1);
    }
    if ui.button("+ flow").clicked() {
        let from = o.flows.last().map(|f| f.to.clone()).unwrap_or_else(|| "A".into());
        o.flows.push(Flow::new(&from, "", ""));
    }
    // node styles for every node named
    let names = node_names(o);
    o.nodes.retain(|n| names.contains(&n.name));
    for n in &names {
        if !o.nodes.iter().any(|s| &s.name == n) {
            o.nodes.push(NodeStyle { name: n.clone(), ..Default::default() });
        }
    }
    egui::CollapsingHeader::new("Nodes").default_open(false).show(ui, |ui| {
        let n_nodes = o.nodes.len();
        for (i, n) in o.nodes.iter_mut().enumerate() {
            ui.push_id(("node", i), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&n.name).strong());
                    let mut c = n.color.unwrap_or(st.cat_color(i, n_nodes));
                    let mut a = n.alpha.unwrap_or(1.0);
                    let r = crate::colour_ui::edit_srgba(ui, &mut c, &mut a).on_hover_text("Node colour and opacity (right-click: automatic)");
                    if r.changed() {
                        n.color = Some(c);
                        n.alpha = (a < 1.0).then_some(a);
                    }
                    if r.secondary_clicked() {
                        n.color = None;
                        n.alpha = None;
                    }
                    let mut auto = n.column.is_none();
                    if ui.checkbox(&mut auto, "auto column").changed() {
                        n.column = if auto { None } else { Some(0) };
                    }
                    if let Some(c) = &mut n.column {
                        ui.add(egui::DragValue::new(c).range(0..=30));
                    }
                });
                ui.add(egui::TextEdit::singleline(&mut n.label).hint_text("shown as (default: the name)").desired_width(160.0));
            });
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Bands");
        if !o.grassmann {
            ui.selectable_value(&mut o.color_by, ColorBy::Source, "from");
            ui.selectable_value(&mut o.color_by, ColorBy::Target, "to");
            ui.selectable_value(&mut o.color_by, ColorBy::Single, "one colour");
        }
        if o.grassmann || o.color_by == ColorBy::Single {
            crate::colour_ui::edit_srgba(ui, &mut o.band_color, &mut o.alpha);
        }
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut o.alpha).range(0.1..=1.0).speed(0.01).prefix("opacity "));
        ui.add(egui::DragValue::new(&mut o.curvature).range(0.0..=1.0).speed(0.01).prefix("curvature "));
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut o.node_width).range(0.01..=0.4).speed(0.005).prefix("node width "));
        ui.add(egui::DragValue::new(&mut o.gap).range(0.0..=0.4).speed(0.005).prefix("gap "));
    });
    ui.horizontal(|ui| {
        ui.add(egui::DragValue::new(&mut o.aspect).range(0.5..=5.0).speed(0.02).prefix("width/height "));
        ui.add(egui::DragValue::new(&mut o.relax).range(0..=30).prefix("relax "));
    });
    ui.checkbox(&mut o.justify, "Final nodes in the last column");
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.values, "Values");
        ui.checkbox(&mut o.percent, "as % of the input");
        crate::charts::decimals_ui(ui, &mut o.decimals);
    });
    ui.horizontal(|ui| {
        ui.label("Unit");
        ui.add(egui::TextEdit::singleline(&mut o.unit).hint_text("the variables'").desired_width(70.0));
        ui.checkbox(&mut o.flow_labels, "band texts");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ribbon_has_constant_width() {
        let c = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
        let r = ribbon(&c, |_| 0.5);
        assert_eq!(r.len(), 6);
        assert!((r[0][1] - 0.25).abs() < 1e-12 && (r[5][1] + 0.25).abs() < 1e-12);
        let b = bezier([0.0, 0.0], [1.0, 1.0], 0.5, 10);
        assert_eq!(b[0], [0.0, 0.0]);
        assert!((b[10][0] - 1.0).abs() < 1e-12 && (b[5][1] - 0.5).abs() < 1e-12);
    }
}
