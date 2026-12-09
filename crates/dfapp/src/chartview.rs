//! On-screen view of a chart described by a [`PlotSpec`]: the same
//! description the export renders ([`crate::figplot::render`]), drawn over
//! an egui_plot frame that gives the axes, the grid, zoom and pan. Filled
//! shapes are triangulated (ear clipping, Eberly 2002) so that concave ones
//! (Sankey bands, donut slices, violins) fill correctly; hovering a shape or
//! a point shows its value.

use crate::figplot::{legend_entries, ColorbarSpec, Entry, Lbl, PlotSpec};
use crate::figure::HAlign;
use crate::plots::{LineKind, Marker};
use crate::plotstyle::{PlotStyle, SCREEN_PX_PER_PT};
use crate::varname::{self, Seg};
use eframe::egui::{self, Color32, Pos2, Stroke};
use egui_plot::{GridMark, Plot, PlotPoint};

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

fn segs(v: &[Lbl]) -> Vec<Seg<'_>> {
    crate::figplot::segs(v)
}

/// Twice the signed area of a polygon (positive: counter-clockwise in a
/// y-up frame).
fn area2(p: &[Pos2]) -> f32 {
    let n = p.len();
    (0..n).map(|i| p[i].x * p[(i + 1) % n].y - p[(i + 1) % n].x * p[i].y).sum()
}

/// Triangles (index triples) of a simple polygon by ear clipping.
pub fn triangulate(poly: &[Pos2]) -> Vec<u32> {
    let mut idx: Vec<usize> = Vec::with_capacity(poly.len());
    for (i, p) in poly.iter().enumerate() {
        if idx.last().is_none_or(|&j| poly[j].distance(*p) > 1e-3) {
            idx.push(i);
        }
    }
    if idx.len() >= 2 && poly[idx[0]].distance(poly[*idx.last().unwrap()]) <= 1e-3 {
        idx.pop();
    }
    let mut out = Vec::new();
    if idx.len() < 3 {
        return out;
    }
    let pts: Vec<Pos2> = idx.iter().map(|&i| poly[i]).collect();
    let ccw = area2(&pts) > 0.0;
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let convex = |a: Pos2, b: Pos2, c: Pos2| if ccw { cross(a, b, c) > 1e-6 } else { cross(a, b, c) < -1e-6 };
    let inside = |p: Pos2, a: Pos2, b: Pos2, c: Pos2| {
        let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
        let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        !(neg && pos)
    };
    let mut v: Vec<usize> = (0..pts.len()).collect();
    let mut guard = 0;
    while v.len() > 3 && guard < 10 * pts.len() {
        guard += 1;
        let n = v.len();
        let mut cut = None;
        for k in 0..n {
            let (ia, ib, ic) = (v[(k + n - 1) % n], v[k], v[(k + 1) % n]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if !convex(a, b, c) {
                continue;
            }
            if v.iter().any(|&j| j != ia && j != ib && j != ic && inside(pts[j], a, b, c)) {
                continue;
            }
            cut = Some(k);
            break;
        }
        match cut {
            Some(k) => {
                let n = v.len();
                out.extend([idx[v[(k + n - 1) % n]] as u32, idx[v[k]] as u32, idx[v[(k + 1) % n]] as u32]);
                v.remove(k);
            }
            None => {
                // degenerate (self-touching) outline: fan the rest
                for k in 1..v.len() - 1 {
                    out.extend([idx[v[0]] as u32, idx[v[k]] as u32, idx[v[k + 1]] as u32]);
                }
                return out;
            }
        }
    }
    if v.len() == 3 {
        out.extend([idx[v[0]] as u32, idx[v[1]] as u32, idx[v[2]] as u32]);
    }
    out
}

/// Even-odd point-in-polygon test.
fn contains(poly: &[Pos2], p: Pos2) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

pub(crate) fn fill_polygon(painter: &egui::Painter, poly: &[Pos2], color: Color32) {
    let tris = triangulate(poly);
    if tris.is_empty() {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for p in poly {
        mesh.colored_vertex(*p, color);
    }
    mesh.indices = tris;
    painter.add(egui::Shape::mesh(mesh));
}

fn line(painter: &egui::Painter, pts: Vec<Pos2>, w: f32, color: Color32, kind: LineKind) {
    if pts.len() < 2 {
        return;
    }
    let st = Stroke::new(w, color);
    match kind {
        LineKind::None => {}
        LineKind::Solid => {
            painter.add(egui::Shape::line(pts, st));
        }
        LineKind::Dashed => {
            painter.extend(egui::Shape::dashed_line(&pts, st, 3.7 * w.max(1.0), 1.6 * w.max(1.0) + 1.0));
        }
        LineKind::Dotted => {
            painter.extend(egui::Shape::dotted_line(&pts, color, 1.65 * w.max(1.0) + 1.5, w.max(0.8) / 2.0 + 0.3));
        }
        LineKind::DashDot => {
            painter.extend(egui::Shape::dashed_line_with_offset(&pts, st, &[6.4 * w.max(1.0), 1.0 * w.max(1.0) + 0.5], &[1.6 * w.max(1.0) + 1.0, 1.6 * w.max(1.0) + 1.0], 0.0));
        }
    }
}

fn marker(painter: &egui::Painter, m: Marker, c: Pos2, r: f32, color: Color32) {
    let poly = |k: &[[f32; 2]]| k.iter().map(|p| Pos2::new(c.x + p[0] * r, c.y + p[1] * r)).collect::<Vec<_>>();
    match m {
        Marker::None => {}
        Marker::Circle => {
            painter.circle_filled(c, r, color);
        }
        Marker::Square => {
            painter.add(egui::Shape::convex_polygon(poly(&[[-0.89, -0.89], [0.89, -0.89], [0.89, 0.89], [-0.89, 0.89]]), color, Stroke::NONE));
        }
        Marker::Diamond => {
            painter.add(egui::Shape::convex_polygon(poly(&[[0.0, -1.25], [1.0, 0.0], [0.0, 1.25], [-1.0, 0.0]]), color, Stroke::NONE));
        }
        Marker::Up => {
            painter.add(egui::Shape::convex_polygon(poly(&[[0.0, -1.3], [1.13, 0.65], [-1.13, 0.65]]), color, Stroke::NONE));
        }
        Marker::Down => {
            painter.add(egui::Shape::convex_polygon(poly(&[[0.0, 1.3], [1.13, -0.65], [-1.13, -0.65]]), color, Stroke::NONE));
        }
        Marker::Cross | Marker::Plus => {
            let s = Stroke::new((0.3 * r).max(1.0), color);
            let (a, b) = if m == Marker::Cross { ([[-0.9, -0.9], [0.9, 0.9]], [[-0.9, 0.9], [0.9, -0.9]]) } else { ([[-1.1, 0.0], [1.1, 0.0]], [[0.0, -1.1], [0.0, 1.1]]) };
            let (pa, pb) = (poly(&a), poly(&b));
            painter.line_segment([pa[0], pa[1]], s);
            painter.line_segment([pb[0], pb[1]], s);
        }
    };
}

fn align2(h: HAlign, v: i8) -> egui::Align2 {
    let hx = match h {
        HAlign::Left => egui::Align::Min,
        HAlign::Center => egui::Align::Center,
        HAlign::Right => egui::Align::Max,
    };
    let vy = match v {
        i8::MIN..=-1 => egui::Align::Max,
        0 => egui::Align::Center,
        _ => egui::Align::Min,
    };
    egui::Align2([hx, vy])
}

/// Bounds (x0, x1, y0, y1) of the drawing in plot coordinates.
fn bounds(spec: &PlotSpec) -> Option<[f64; 4]> {
    let (lx, ly) = (spec.log_x, spec.log_y);
    let mut b = [f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY];
    let mut add = |p: [f64; 2]| {
        let (x, y) = (tx(p[0], lx), tx(p[1], ly));
        if x.is_finite() && y.is_finite() {
            b[0] = b[0].min(x);
            b[1] = b[1].max(x);
            b[2] = b[2].min(y);
            b[3] = b[3].max(y);
        }
    };
    for p in spec.patches.iter().flat_map(|p| p.pts.iter()) {
        add(*p);
    }
    for s in spec.series.iter().filter(|s| !s.y2) {
        for p in &s.pts {
            add(*p);
        }
    }
    if spec.frameless {
        for t in &spec.texts {
            add(t.at);
        }
    }
    b[0].is_finite().then_some(b)
}

/// Draw a chart, with pan, zoom and dragging the labels and the legend as
/// `lock` allows; returns the visible region (x0, x1, y0, y1) in data units,
/// for the export of the zoomed view.
pub fn show(ui: &mut egui::Ui, id: &str, spec: &PlotSpec, style: &PlotStyle, lock: crate::plots::PlotLock) -> Option<[f64; 4]> {
    if !spec.title.is_empty() {
        // titles are prose ("Energy flows [kW]"), not variable names
        ui.vertical_centered(|ui| ui.heading(&spec.title));
    }
    for n in &spec.notes {
        ui.label(egui::RichText::new(n).color(Color32::from_rgb(200, 120, 0)).small());
    }
    let Some(b) = bounds(spec) else {
        ui.centered_and_justified(|ui| ui.label(egui::RichText::new("Nothing to draw yet: choose the data in the panel on the left.").weak()));
        return None;
    };
    let avail = ui.available_rect_before_wrap();
    let cb_w = if spec.colorbar.is_some() { 96.0 } else { 0.0 };
    let plot_rect = egui::Rect::from_min_max(avail.min, Pos2::new(avail.max.x - cb_w, avail.max.y));
    let (lx, ly) = (spec.log_x, spec.log_y);
    let frameless = spec.frameless;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let ctx = ui.ctx().clone();
    let r = ui
        .scope_builder(egui::UiBuilder::new().max_rect(plot_rect), |ui| {
            let mut plot = Plot::new(("chart", id)).show_x(false).show_y(false).allow_double_click_reset(true);
            if frameless {
                let (dx, dy) = ((b[1] - b[0]).max(1e-9) * 0.12, (b[3] - b[2]).max(1e-9) * 0.12);
                plot = plot.show_axes(false).show_grid(false).data_aspect(1.0).include_x(b[0] - dx).include_x(b[1] + dx).include_y(b[2] - dy).include_y(b[3] + dy);
            } else {
                let catx = !spec.x_cats.is_empty();
                let caty = !spec.y_cats.is_empty();
                plot = plot.show_grid([spec.grid && !catx, spec.grid && !caty]).include_x(b[0]).include_x(b[1]).include_y(b[2]).include_y(b[3]);
                if !spec.x_label.is_empty() {
                    plot = plot.x_axis_label(varname::widget_text(&ctx, &segs(&spec.x_label), body.clone()));
                }
                if !spec.y_label.is_empty() {
                    plot = plot.y_axis_label(varname::widget_text(&ctx, &segs(&spec.y_label), body.clone()));
                }
                if spec.sticky[1] && b[2] >= 0.0 && !ly {
                    plot = plot.include_y(0.0);
                }
                if spec.sticky[0] && b[0] >= 0.0 && !lx {
                    plot = plot.include_x(0.0);
                }
                if catx {
                    let cats = spec.x_cats.clone();
                    let step = min_gap(&cats);
                    let c2 = cats.clone();
                    plot = plot
                        .x_grid_spacer(move |_| cats.iter().map(|c| GridMark { value: c.0, step_size: step }).collect())
                        // a blank keeps the axis' height: the categories are painted below,
                        // typeset like the figure export (eta_net -> η with subscript)
                        .x_axis_formatter(move |m, _| if c2.iter().any(|c| (c.0 - m.value).abs() < 1e-9) { " ".into() } else { String::new() });
                } else {
                    plot = plot.x_axis_formatter(fmt(lx));
                }
                if caty {
                    let cats = spec.y_cats.clone();
                    let step = min_gap(&cats);
                    let c2 = cats.clone();
                    plot = plot
                        .y_grid_spacer(move |_| cats.iter().map(|c| GridMark { value: c.0, step_size: step }).collect())
                        .y_axis_formatter(move |m, _| c2.iter().find(|c| (c.0 - m.value).abs() < 1e-9).map(|c| c.1.clone()).unwrap_or_default());
                } else {
                    plot = plot.y_axis_formatter(fmt(ly));
                }
                if style.grid_color.is_some() || style.grid_alpha < 1.0 {
                    let base = style.grid_color.map(|c| c32(style.show(c))).unwrap_or_else(|| ui.visuals().text_color());
                    plot = plot.grid_color(base.gamma_multiply(style.grid_alpha.clamp(0.0, 1.0)));
                }
            }
            lock.view(plot).show(ui, |pu| pu.pointer_coordinate())
        })
        .inner;
    let t = r.transform;
    let frame = *t.frame();
    let painter = ui.painter_at(frame);
    let scr = |p: [f64; 2], y2: bool| -> Pos2 {
        let y = if y2 { p[1] } else { tx(p[1], ly) };
        t.position_from_point(&PlotPoint::new(tx(p[0], lx), y))
    };
    let ok = |p: &Pos2| p.x.is_finite() && p.y.is_finite();
    if !spec.x_cats.is_empty() {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let col = ui.visuals().text_color();
        for (pos, c) in &spec.x_cats {
            let x = t.position_from_point(&PlotPoint::new(tx(*pos, lx), t.bounds().min()[1])).x;
            if x >= frame.left() - 0.5 && x <= frame.right() + 0.5 {
                varname::paint(ui.painter(), Pos2::new(x, frame.bottom() + 4.0), egui::Align2::CENTER_TOP, &varname::label_segs(c), font.clone(), col);
            }
        }
    }

    // shapes, then lines and markers, then texts
    let mut hits: Vec<(Vec<Pos2>, String)> = Vec::new();
    for pa in &spec.patches {
        let poly: Vec<Pos2> = pa.pts.iter().map(|p| scr(*p, false)).collect();
        if poly.len() < 3 || !poly.iter().all(ok) {
            continue;
        }
        if let Some(f) = pa.fill {
            let c = c32(style.show(f)).gamma_multiply(pa.alpha.clamp(0.0, 1.0));
            fill_polygon(&painter, &poly, c);
        }
        if let Some((w, c)) = pa.stroke {
            let mut closed = poly.clone();
            closed.push(poly[0]);
            painter.add(egui::Shape::line(closed, Stroke::new((w * SCREEN_PX_PER_PT).max(0.5), c32(style.show(c)))));
        }
        if !pa.tip.is_empty() {
            hits.push((poly, pa.tip.clone()));
        }
    }
    for v in &spec.vlines {
        let x = tx(v.x, lx);
        if x.is_finite() {
            let p0 = t.position_from_point(&PlotPoint::new(x, t.bounds().min()[1]));
            let p1 = t.position_from_point(&PlotPoint::new(x, t.bounds().max()[1]));
            line(&painter, vec![p0, p1], 1.0, c32(style.show(v.color)), LineKind::Dashed);
        }
    }
    let mut points: Vec<(Pos2, String)> = Vec::new();
    for s in &spec.series {
        let pts: Vec<Pos2> = s.pts.iter().map(|p| scr(*p, s.y2)).collect();
        if s.line != LineKind::None && s.width > 0.0 {
            // break at gaps
            let mut part: Vec<Pos2> = Vec::new();
            for p in &pts {
                if ok(p) {
                    part.push(*p);
                } else if !part.is_empty() {
                    line(&painter, std::mem::take(&mut part), s.width * SCREEN_PX_PER_PT, c32(style.show(s.color)).gamma_multiply(s.alpha.clamp(0.0, 1.0)), s.line);
                }
            }
            line(&painter, part, s.width * SCREEN_PX_PER_PT, c32(style.show(s.color)).gamma_multiply(s.alpha.clamp(0.0, 1.0)), s.line);
        }
        if s.marker != Marker::None {
            for (i, p) in pts.iter().enumerate().filter(|(_, p)| ok(p) && frame.expand(4.0).contains(**p)) {
                let c = s.point_colors.get(i).copied().unwrap_or(s.marker_color);
                marker(&painter, s.marker, *p, s.size * SCREEN_PX_PER_PT, c32(style.show(c)).gamma_multiply(s.alpha.clamp(0.0, 1.0)));
            }
        }
        let name = varname::concat(&segs(&s.label));
        for (i, p) in pts.iter().enumerate().filter(|(_, p)| ok(p)) {
            let tip = match s.tips.get(i) {
                Some(t) => t.clone(),
                None if !name.is_empty() => format!("{name}\n{}, {}", crate::numfmt::fmt(s.pts[i][0]), crate::numfmt::fmt(s.pts[i][1])),
                None => continue,
            };
            points.push((*p, tip));
        }
    }
    let fs_px = body.size * style.label_scale.clamp(0.3, 4.0);
    // screen rectangles of the texts that can be dragged
    let mut drag_rects: Vec<(egui::Rect, &str)> = Vec::new();
    for (ti, tsp) in spec.texts.iter().enumerate() {
        let p = scr(tsp.at, false);
        if !ok(&p) || !frame.contains(p) {
            continue;
        }
        let key = spec.movable.iter().find(|m| m.0 == ti).map(|m| m.1.as_str());
        let color = tsp.color.map(|c| c32(style.show(c))).unwrap_or_else(|| ui.visuals().strong_text_color());
        let font = egui::FontId::proportional(fs_px * tsp.rel);
        match tsp.pin {
            Some(pin) => {
                let lines: Vec<&str> = tsp.text.lines().collect();
                let lh = fs_px * tsp.rel * 1.2;
                let n = lines.len() as f32;
                let y0 = match pin.v {
                    i8::MIN..=-1 => p.y - 2.0 - (n - 1.0) * lh,
                    0 => p.y - (n - 1.0) * lh / 2.0,
                    _ => p.y + 2.0,
                };
                let mut rect = egui::Rect::NOTHING;
                for (k, l) in lines.iter().enumerate() {
                    rect = rect.union(varname::paint(&painter, Pos2::new(p.x, y0 + k as f32 * lh), align2(pin.align, pin.v), &varname::label_segs(l), font.clone(), color));
                }
                if let Some(key) = key {
                    drag_rects.push((rect, key));
                }
            }
            None => {
                let off = if tsp.above { -4.0 } else { 4.0 };
                let rect = varname::paint(
                    &painter,
                    Pos2::new(p.x + 4.0, p.y + off),
                    if tsp.above { egui::Align2::LEFT_BOTTOM } else { egui::Align2::LEFT_TOP },
                    &varname::label_segs(&tsp.text),
                    font,
                    color,
                );
                if let Some(key) = key {
                    drag_rects.push((rect, key));
                }
            }
        }
    }
    // a dragged text: its new centre in data units, for the caller
    for (rect, key) in drag_rects.into_iter().filter(|_| !lock.labels) {
        drag_text(ui, id, key, rect, &t, lx, ly);
    }
    if let Some(bx) = legend(ui, &painter, frame, spec, style) {
        // the legend of a chart with axes can be dragged
        if !frameless && !lock.labels {
            drag_legend(ui, id, frame, bx);
        }
    }
    if let Some(cb) = &spec.colorbar {
        let rect = egui::Rect::from_min_max(Pos2::new(plot_rect.max.x + 8.0, frame.min.y), Pos2::new(avail.max.x, frame.max.y));
        colorbar(ui, rect, cb);
    }

    // hover: the point under the pointer, else the shape
    if let Some(hp) = r.response.hover_pos() {
        let near = points.iter().map(|(p, t)| (p.distance(hp), t)).filter(|(d, _)| *d <= 8.0).min_by(|a, b| a.0.total_cmp(&b.0));
        let tip = match near {
            Some((_, t)) => Some(t.clone()),
            None => hits.iter().rev().find(|(poly, _)| contains(poly, hp)).map(|h| h.1.clone()),
        };
        if let Some(tip) = tip {
            r.response.clone().on_hover_ui_at_pointer(|ui| {
                for (k, l) in tip.lines().enumerate() {
                    let rich = if k == 0 { egui::RichText::new(l).strong() } else { egui::RichText::new(l) };
                    varname::line_label(ui, &varname::line_segs(l), rich, None);
                }
            });
        }
    }
    let bd = t.bounds();
    let back = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
    Some([back(bd.min()[0], lx), back(bd.max()[0], lx), back(bd.min()[1], ly), back(bd.max()[1], ly)])
}

fn moved_id(id: &str) -> egui::Id {
    egui::Id::NULL.with(("chart_text_moved", id))
}

fn grab_cursor(ui: &egui::Ui, resp: &egui::Response) {
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
    }
}

/// Let the label drawn in `rect` on plot `id` be dragged; its new centre,
/// in data units (log axes undone), is given back by [`take_moved`]. The
/// widget is registered after the plot, so it takes the drag from the pan.
pub(crate) fn drag_text(ui: &egui::Ui, id: &str, key: &str, rect: egui::Rect, t: &egui_plot::PlotTransform, lx: bool, ly: bool) {
    let resp = ui.interact(rect.expand(2.0), egui::Id::NULL.with(("chart_text", id, key)), egui::Sense::drag());
    grab_cursor(ui, &resp);
    if resp.dragged() && resp.drag_delta() != egui::Vec2::ZERO {
        let v = t.value_from_position(rect.center() + resp.drag_delta());
        let back = |v: f64, log: bool| if log { 10f64.powf(v) } else { v };
        let at = [back(v.x, lx), back(v.y, ly)];
        if at.iter().all(|v| v.is_finite()) {
            ui.ctx().data_mut(|d| d.insert_temp(moved_id(id), (key.to_string(), at)));
        }
    }
}

/// Let the legend drawn in `bx` on plot `id` be dragged; its new top-left
/// corner, as fractions of the frame, is given back by [`take_moved`] with
/// [`LEGEND_KEY`].
pub(crate) fn drag_legend(ui: &egui::Ui, id: &str, frame: egui::Rect, bx: egui::Rect) {
    let resp = ui.interact(bx, egui::Id::NULL.with(("chart_legend", id)), egui::Sense::drag());
    grab_cursor(ui, &resp);
    if resp.dragged() && resp.drag_delta() != egui::Vec2::ZERO {
        let p = bx.min + resp.drag_delta();
        let at = [((p.x - frame.min.x) / frame.width()) as f64, ((p.y - frame.min.y) / frame.height()) as f64];
        ui.ctx().data_mut(|d| d.insert_temp(moved_id(id), (LEGEND_KEY.to_string(), at)));
    }
}

/// The text of chart `id` dragged in this frame: its key and the new
/// position of its centre, in data units.
pub fn take_moved(ui: &egui::Ui, id: &str) -> Option<(String, [f64; 2])> {
    ui.ctx().data_mut(|d| d.remove_temp::<(String, [f64; 2])>(moved_id(id)))
}

fn min_gap(c: &[(f64, String)]) -> f64 {
    let mut v: Vec<f64> = c.iter().map(|c| c.0).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    v.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 1e-12).fold(f64::INFINITY, f64::min).min(1.0).max(1e-6)
}

fn fmt(log: bool) -> impl Fn(GridMark, &std::ops::RangeInclusive<f64>) -> String {
    move |m, _| {
        if log {
            crate::numfmt::fmt(10f64.powf(m.value))
        } else {
            let s = m.step_size.abs().max(1e-300);
            let d = (-(s.log10().floor())).max(0.0) as usize;
            let v = if m.value.abs() < 1e-12 * s { 0.0 } else { m.value };
            if v.abs() >= 1e6 || (v != 0.0 && v.abs() < 1e-4) {
                format!("{v:.2e}")
            } else {
                format!("{v:.d$}")
            }
        }
    }
}

/// Key given by [`take_moved`] for the legend (its position: fractions of
/// the frame).
pub const LEGEND_KEY: &str = "legend";

/// Top-left corner of a `w` x `h` legend in `frame`: where it was dragged,
/// else where the style puts it (Best and Outside: the upper right corner).
pub fn legend_corner(frame: egui::Rect, at: Option<[f64; 2]>, loc: crate::plotstyle::LegendLoc, w: f32, h: f32) -> Pos2 {
    if let Some(a) = at.filter(|a| a.iter().all(|v| v.is_finite())) {
        return Pos2::new(frame.min.x + a[0] as f32 * frame.width(), frame.min.y + a[1] as f32 * frame.height());
    }
    let p = loc.place([frame.min.x, frame.min.y, frame.max.x, frame.max.y], w, h, 6.0).unwrap_or([frame.max.x - w - 6.0, frame.min.y + 6.0]);
    Pos2::new(p[0], p[1])
}

/// Legend with the swatches of the shapes and series, where the style or
/// a drag puts it (inside the frame); returns its box.
pub(crate) fn legend(ui: &egui::Ui, painter: &egui::Painter, frame: egui::Rect, spec: &PlotSpec, style: &PlotStyle) -> Option<egui::Rect> {
    let entries = legend_entries(spec);
    if entries.is_empty() {
        return None;
    }
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    font.size *= style.legend_scale.clamp(0.3, 4.0);
    let shaped: Vec<varname::Shaped> = entries.iter().map(|e| varname::shape(painter, &segs(e.label()), &font, Color32::PLACEHOLDER)).collect();
    let icon = font.size * 1.6;
    let (pad, gap) = (6.0, 6.0);
    let rh = shaped.iter().map(|s| s.size.y).fold(font.size, f32::max) + 2.0;
    let w = shaped.iter().map(|s| s.size.x).fold(0.0, f32::max) + icon + gap + 2.0 * pad;
    let h = rh * entries.len() as f32 + 2.0 * pad;
    let min = legend_corner(frame, spec.legend_at, style.legend_loc, w, h);
    let bx = egui::Rect::from_min_size(min, egui::vec2(w, h));
    let v = ui.visuals();
    painter.rect(
        bx,
        4.0,
        v.extreme_bg_color.gamma_multiply(style.legend_alpha.clamp(0.0, 1.0)),
        Stroke::new(1.0, v.weak_text_color().gamma_multiply(0.5)),
        egui::StrokeKind::Inside,
    );
    for (i, (e, sh)) in entries.iter().zip(&shaped).enumerate() {
        let cy = bx.min.y + pad + rh * (i as f32 + 0.5);
        let (x0, x1) = (bx.min.x + pad, bx.min.x + pad + icon);
        match e {
            Entry::S(s) => {
                if s.line != LineKind::None && s.width > 0.0 {
                    line(
                        painter,
                        vec![Pos2::new(x0, cy), Pos2::new(x1, cy)],
                        s.width * SCREEN_PX_PER_PT,
                        c32(style.show(s.color)).gamma_multiply(s.alpha.clamp(0.25, 1.0)),
                        s.line,
                    );
                }
                if s.marker != Marker::None {
                    let c = s.point_colors.first().copied().unwrap_or(s.marker_color);
                    marker(painter, s.marker, Pos2::new((x0 + x1) / 2.0, cy), (s.size * SCREEN_PX_PER_PT).min(6.0), c32(style.show(c)).gamma_multiply(s.alpha.clamp(0.25, 1.0)));
                }
            }
            Entry::P(p) => {
                let r = egui::Rect::from_min_max(Pos2::new(x0 + 2.0, cy - font.size * 0.35), Pos2::new(x1 - 2.0, cy + font.size * 0.35));
                if let Some(f) = p.fill {
                    painter.rect_filled(r, 1.0, c32(style.show(f)).gamma_multiply(p.alpha.clamp(0.25, 1.0)));
                }
                if let Some((_, c)) = p.stroke {
                    painter.rect_stroke(r, 1.0, Stroke::new(1.0, c32(style.show(c))), egui::StrokeKind::Inside);
                }
            }
        }
        sh.paint(painter, Pos2::new(x1 + gap, cy - sh.size.y / 2.0), v.text_color());
    }
    Some(bx)
}

fn colorbar(ui: &egui::Ui, rect: egui::Rect, cb: &ColorbarSpec) {
    let painter = ui.painter_at(rect.expand(2.0));
    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(16.0, rect.height()));
    let (lo, hi) = (cb.lo.min(cb.hi), cb.hi.max(cb.lo + 1e-12));
    let fy = |v: f64| bar.max.y - ((v - lo) / (hi - lo)) as f32 * bar.height();
    if cb.levels.len() >= 2 {
        for w in cb.levels.windows(2) {
            let (a, z) = (w[0].max(lo), w[1].min(hi));
            if z > a {
                painter.rect_filled(egui::Rect::from_min_max(Pos2::new(bar.min.x, fy(z)), Pos2::new(bar.max.x, fy(a))), 0.0, c32(cb.color(0.5 * (w[0] + w[1]))));
            }
        }
    } else {
        let n = 64;
        for k in 0..n {
            let (a, z) = (lo + (hi - lo) * k as f64 / n as f64, lo + (hi - lo) * (k + 1) as f64 / n as f64);
            painter.rect_filled(egui::Rect::from_min_max(Pos2::new(bar.min.x, fy(z) - 0.5), Pos2::new(bar.max.x, fy(a))), 0.0, c32(cb.color(0.5 * (a + z))));
        }
    }
    let v = ui.visuals();
    painter.rect_stroke(bar, 0.0, Stroke::new(1.0, v.text_color()), egui::StrokeKind::Inside);
    let font = egui::TextStyle::Small.resolve(ui.style());
    let ticks = crate::plots::nice_ticks(lo, hi);
    for tv in ticks {
        let y = fy(tv);
        painter.line_segment([Pos2::new(bar.max.x, y), Pos2::new(bar.max.x + 4.0, y)], Stroke::new(1.0, v.text_color()));
        painter.text(Pos2::new(bar.max.x + 6.0, y), egui::Align2::LEFT_CENTER, crate::charts::auto_num(tv), font.clone(), v.text_color());
    }
    if !cb.label.is_empty() {
        let g = varname::galley(&painter, &segs(&cb.label), &egui::TextStyle::Body.resolve(ui.style()));
        let pos = Pos2::new(rect.max.x - g.size().y - 2.0, rect.center().y + g.size().x / 2.0);
        painter.add(egui::epaint::TextShape::new(pos, g, v.text_color()).with_angle(-std::f32::consts::FRAC_PI_2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ear_clipping_concave() {
        // an L shape: 4 triangles' worth of area, none outside
        let l = [Pos2::new(0.0, 0.0), Pos2::new(2.0, 0.0), Pos2::new(2.0, 1.0), Pos2::new(1.0, 1.0), Pos2::new(1.0, 2.0), Pos2::new(0.0, 2.0)];
        let t = triangulate(&l);
        assert_eq!(t.len(), 12);
        let area: f32 = t.chunks(3).map(|c| area2(&[l[c[0] as usize], l[c[1] as usize], l[c[2] as usize]]).abs() / 2.0).sum();
        assert!((area - 3.0).abs() < 1e-4);
        assert!(contains(&l, Pos2::new(0.5, 1.5)));
        assert!(!contains(&l, Pos2::new(1.5, 1.5)));
    }
}
