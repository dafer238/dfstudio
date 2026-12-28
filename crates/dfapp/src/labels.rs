//! Placement of text labels on a plot so that they do not overlap each
//! other, the plot frame, the legend, markers or curves.
//!
//! Greedy search in the order the labels are given (most important
//! first): each label tries positions around its point, in eight
//! directions and at growing distances, and takes the one with the lowest
//! cost. Leaving the plot area is not allowed; covering another label or
//! the legend costs most, then markers, then curves crossing the label,
//! then the distance from the point and a preference for the side the
//! caller asks for. A label that ends up away from its first ring is
//! "moved", and the caller can join it to its point with a leader line.
//! The same placement serves the exported figures and the plots on screen
//! (all in screen-like coordinates: y down).

/// A label to place: its point, size, and the radius around the point
/// to keep free (the marker).
#[derive(Clone, Debug)]
pub struct Label {
    pub anchor: [f32; 2],
    pub w: f32,
    pub h: f32,
    pub clear: f32,
    /// Prefer positions above the point (else below).
    pub above: bool,
}

/// What labels should avoid.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// Labels stay inside (x0, y0, x1, y1).
    pub bounds: [f32; 4],
    /// Areas not to cover (legend).
    pub boxes: Vec<[f32; 4]>,
    /// Curve segments.
    pub segs: Vec<[[f32; 2]; 2]>,
    /// Markers (centre, radius).
    pub dots: Vec<([f32; 2], f32)>,
}

/// Where a label went: its box (x0, y0, x1, y1) and whether it was moved
/// away from its point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub rect: [f32; 4],
    pub moved: bool,
}

/// Directions (dx, dy) in order of preference for a label above its point
/// (y down: dy = -1 is up).
const ABOVE: [(f32, f32); 8] = [(1.0, -1.0), (-1.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (0.0, 1.0)];
const BELOW: [(f32, f32); 8] = [(1.0, 1.0), (-1.0, 1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (0.0, -1.0)];
/// Distances from the point, in label heights beyond the first ring.
const RINGS: [f32; 7] = [0.0, 0.8, 1.6, 2.6, 3.8, 5.5, 8.0];

fn overlap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let w = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let h = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    w * h
}

/// Does the segment p-q cross the rectangle?
fn seg_hits(p: [f32; 2], q: [f32; 2], r: [f32; 4]) -> bool {
    if p[0].max(q[0]) < r[0] || p[0].min(q[0]) > r[2] || p[1].max(q[1]) < r[1] || p[1].min(q[1]) > r[3] {
        return false;
    }
    let inside = |a: [f32; 2]| a[0] >= r[0] && a[0] <= r[2] && a[1] >= r[1] && a[1] <= r[3];
    if inside(p) || inside(q) {
        return true;
    }
    // Liang–Barsky: some part of the segment inside the rectangle
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (pp, qq) in [(-dx, p[0] - r[0]), (dx, r[2] - p[0]), (-dy, p[1] - r[1]), (dy, r[3] - p[1])] {
        if pp == 0.0 {
            if qq < 0.0 {
                return false;
            }
        } else {
            let t = qq / pp;
            if pp < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// Do the segments a-b and c-d cross?
fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let o = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

fn dot_hits(c: [f32; 2], rad: f32, r: [f32; 4]) -> bool {
    let x = c[0].clamp(r[0], r[2]);
    let y = c[1].clamp(r[1], r[3]);
    (x - c[0]).powi(2) + (y - c[1]).powi(2) < rad * rad
}

/// Box of a label at distance `gap` from its point in direction `d`.
fn candidate(l: &Label, d: (f32, f32), gap: f32) -> [f32; 4] {
    // diagonal directions keep the corner at `gap` on both axes
    let x0 = if d.0 > 0.0 {
        l.anchor[0] + gap
    } else if d.0 < 0.0 {
        l.anchor[0] - gap - l.w
    } else {
        l.anchor[0] - l.w / 2.0
    };
    let y0 = if d.1 > 0.0 {
        l.anchor[1] + gap
    } else if d.1 < 0.0 {
        l.anchor[1] - gap - l.h
    } else {
        l.anchor[1] - l.h / 2.0
    };
    [x0, y0, x0 + l.w, y0 + l.h]
}

/// Cost of putting label `l` in the box `r`, from `cost`; `None` as soon as
/// it reaches `limit` (every term adds, so the rest cannot bring it back).
#[allow(clippy::too_many_arguments)]
fn cost(l: &Label, r: [f32; 4], moved: bool, mut cost: f32, limit: f32, placed: &[[f32; 4]], leaders: &[([f32; 2], [f32; 2])], scene: &Scene) -> Option<f32> {
    let area = l.w * l.h;
    for p in placed {
        cost += 1e4 * overlap(r, *p) / area;
    }
    for bx in &scene.boxes {
        cost += 1e4 * overlap(r, *bx) / area;
    }
    if cost >= limit {
        return None;
    }
    for (c, rad) in &scene.dots {
        if dot_hits(*c, *rad, r) {
            cost += 300.0;
        }
    }
    if cost >= limit {
        return None;
    }
    for s in &scene.segs {
        if seg_hits(s[0], s[1], r) {
            cost += 40.0;
            if cost >= limit {
                return None;
            }
        }
    }
    for (a, z) in leaders {
        if seg_hits(*a, *z, r) {
            cost += 200.0;
        }
    }
    if moved {
        // the leader line of a moved label: short, and clear of
        // other labels, leaders, the legend and curves
        let (a, z) = leader(l, r);
        cost += ((z[0] - a[0]).hypot(z[1] - a[1]) / l.h) * 3.0;
        for p in placed.iter().chain(&scene.boxes) {
            if seg_hits(a, z, *p) {
                cost += 200.0;
            }
        }
        for (c, d) in leaders {
            if cross(a, z, *c, *d) {
                cost += 150.0;
            }
        }
        if cost >= limit {
            return None;
        }
        for s in &scene.segs {
            if cross(a, z, s[0], s[1]) {
                cost += 12.0;
                if cost >= limit {
                    return None;
                }
            }
        }
    }
    // (the first candidate is taken whatever its cost)
    (limit == f32::INFINITY || cost < limit).then_some(cost)
}

/// Place every label; the result is in the same order.
pub fn place(labels: &[Label], scene: &Scene) -> Vec<Spot> {
    let mut placed: Vec<[f32; 4]> = Vec::new();
    // leader lines drawn so far: later labels keep off them, and no two cross
    let mut leaders: Vec<([f32; 2], [f32; 2])> = Vec::new();
    let mut out = Vec::with_capacity(labels.len());
    let b = scene.bounds;
    for l in labels {
        let dirs = if l.above { &ABOVE } else { &BELOW };
        let mut best: Option<(f32, [f32; 4], bool)> = None;
        for (ri, ring) in RINGS.iter().enumerate() {
            let gap = l.clear + 0.15 * l.h + ring * l.h;
            for (di, d) in dirs.iter().enumerate() {
                let r = candidate(l, *d, gap);
                if r[0] < b[0] || r[1] < b[1] || r[2] > b[2] || r[3] > b[3] {
                    continue;
                }
                // a candidate already as costly as the best cannot win
                let limit = best.as_ref().map_or(f32::INFINITY, |(c, ..)| *c);
                let base = ri as f32 * 14.0 + di as f32 * 1.5;
                let Some(cost) = cost(l, r, ri > 0, base, limit, &placed, &leaders, scene) else { continue };
                best = Some((cost, r, ri > 0));
            }
            // a free spot on this ring beats anything farther out
            if best.as_ref().is_some_and(|(c, ..)| *c < (ri as f32 + 1.0) * 14.0) {
                break;
            }
        }
        let (rect, moved) = match best {
            Some((_, r, m)) => (r, m),
            None => {
                // larger than the plot area: clamp the first candidate inside
                let r = candidate(l, if l.above { (1.0, -1.0) } else { (1.0, 1.0) }, l.clear);
                let x0 = r[0].min(b[2] - l.w).max(b[0]);
                let y0 = r[1].min(b[3] - l.h).max(b[1]);
                ([x0, y0, x0 + l.w, y0 + l.h], true)
            }
        };
        placed.push(rect);
        if moved {
            leaders.push(leader(l, rect));
        }
        out.push(Spot { rect, moved });
    }
    out
}

/// Add a polyline to the segments to avoid, merging runs of points closer
/// than `step` (curves are drawn with many short pieces).
pub fn add_path(segs: &mut Vec<[[f32; 2]; 2]>, pts: &[[f32; 2]], step: f32) {
    let Some(&first) = pts.first() else { return };
    let mut prev = first;
    for (i, p) in pts.iter().enumerate().skip(1) {
        let far = (p[0] - prev[0]).abs() + (p[1] - prev[1]).abs() >= step;
        if far || i == pts.len() - 1 {
            segs.push([prev, *p]);
            prev = *p;
        }
    }
}

/// End points of a leader line from a label's point (outside its marker)
/// to the nearest point of its box.
pub fn leader(l: &Label, r: [f32; 4]) -> ([f32; 2], [f32; 2]) {
    let q = [l.anchor[0].clamp(r[0], r[2]), l.anchor[1].clamp(r[1], r[3])];
    let (dx, dy) = (q[0] - l.anchor[0], q[1] - l.anchor[1]);
    let d = (dx * dx + dy * dy).sqrt().max(1e-6);
    let s = (l.clear / d).min(1.0);
    ([l.anchor[0] + dx * s, l.anchor[1] + dy * s], q)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(x: f32, y: f32) -> Label {
        Label { anchor: [x, y], w: 10.0, h: 6.0, clear: 2.0, above: true }
    }

    #[test]
    fn labels_stay_inside_and_apart() {
        let scene = Scene { bounds: [0.0, 0.0, 100.0, 100.0], ..Default::default() };
        // two points almost on top of each other, near the top-right corner
        let spots = place(&[lab(95.0, 3.0), lab(96.0, 4.0)], &scene);
        for s in &spots {
            assert!(s.rect[0] >= 0.0 && s.rect[1] >= 0.0 && s.rect[2] <= 100.0 && s.rect[3] <= 100.0, "{s:?}");
        }
        assert_eq!(overlap(spots[0].rect, spots[1].rect), 0.0, "{spots:?}");
    }

    #[test]
    fn a_free_label_stays_by_its_point() {
        let scene = Scene { bounds: [0.0, 0.0, 100.0, 100.0], ..Default::default() };
        let s = place(&[lab(50.0, 50.0)], &scene)[0];
        assert!(!s.moved);
        assert!(s.rect[0] > 50.0 && s.rect[3] < 50.0, "above right: {s:?}");
    }

    #[test]
    fn curves_and_legend_are_avoided() {
        // a curve through the preferred spot and the legend over the other side
        let scene = Scene { bounds: [0.0, 0.0, 100.0, 100.0], boxes: vec![[30.0, 30.0, 49.0, 49.0]], segs: vec![[[50.0, 50.0], [80.0, 20.0]]], dots: vec![([50.0, 50.0], 2.0)] };
        let s = place(&[lab(50.0, 50.0)], &scene)[0];
        assert_eq!(overlap(s.rect, scene.boxes[0]), 0.0);
        assert!(!seg_hits(scene.segs[0][0], scene.segs[0][1], s.rect), "{s:?}");
    }

    /// The search that gives up on a candidate early finds the spots of the
    /// one that costs every candidate in full.
    #[test]
    fn giving_up_early_changes_nothing() {
        let full = |labels: &[Label], scene: &Scene| -> Vec<Spot> {
            let (mut placed, mut leaders, mut out) = (Vec::new(), Vec::new(), Vec::new());
            let b = scene.bounds;
            for l in labels {
                let mut best: Option<(f32, [f32; 4], bool)> = None;
                for (ri, ring) in RINGS.iter().enumerate() {
                    let gap = l.clear + 0.15 * l.h + ring * l.h;
                    for (di, d) in (if l.above { &ABOVE } else { &BELOW }).iter().enumerate() {
                        let r = candidate(l, *d, gap);
                        if r[0] < b[0] || r[1] < b[1] || r[2] > b[2] || r[3] > b[3] {
                            continue;
                        }
                        let c = cost(l, r, ri > 0, ri as f32 * 14.0 + di as f32 * 1.5, f32::INFINITY, &placed, &leaders, scene).unwrap();
                        if best.is_none_or(|(b, ..)| c < b) {
                            best = Some((c, r, ri > 0));
                        }
                    }
                    if best.is_some_and(|(c, ..)| c < (ri as f32 + 1.0) * 14.0) {
                        break;
                    }
                }
                let (_, rect, moved) = best.expect("room for the label");
                placed.push(rect);
                if moved {
                    leaders.push(leader(l, rect));
                }
                out.push(Spot { rect, moved });
            }
            out
        };
        let mut seed = 7u32;
        let mut rnd = |to: f32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / (1 << 24) as f32 * to
        };
        for n in [5, 40, 120] {
            let pts: Vec<[f32; 2]> = (0..n).map(|_| [rnd(400.0), rnd(300.0)]).collect();
            let labels: Vec<Label> = pts.iter().map(|p| Label { anchor: *p, w: 8.0 + rnd(40.0), h: 6.0 + rnd(8.0), clear: 2.0, above: rnd(1.0) > 0.5 }).collect();
            let scene = Scene {
                bounds: [0.0, 0.0, 400.0, 300.0],
                boxes: vec![[300.0, 10.0, 390.0, 60.0]],
                segs: (0..4 * n)
                    .map(|_| {
                        let a = [rnd(400.0), rnd(300.0)];
                        [a, [a[0] + rnd(60.0) - 30.0, a[1] + rnd(60.0) - 30.0]]
                    })
                    .collect(),
                dots: pts.iter().map(|p| (*p, 2.0)).collect(),
            };
            assert_eq!(place(&labels, &scene), full(&labels, &scene), "{n} labels");
        }
    }

    #[test]
    fn leaders_start_outside_the_marker() {
        let l = lab(0.0, 0.0);
        let (a, b) = leader(&l, [10.0, -20.0, 20.0, -14.0]);
        assert!(((a[0] * a[0] + a[1] * a[1]).sqrt() - 2.0).abs() < 1e-4);
        assert_eq!(b, [10.0, -14.0]);
    }
}
