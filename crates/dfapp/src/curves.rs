//! Property curves kept between frames and between solutions.
//!
//! The curves of a diagram (saturation dome, isobars, processes, Widom line,
//! psychrometric lines, mixture envelopes) take many CoolProp flashes, up to
//! hundreds of milliseconds for a diagram, and most of them do not change
//! from one solution to the next: the dome depends on the fluid alone, an
//! isobar on its pressure. Each curve is kept under everything it is computed
//! from, bit by bit, so a kept curve is the one that would be computed again.
//!
//! Curves that are missing are computed in parallel on a few threads of
//! their own, not on rayon's global pool: that one runs the parametric
//! tables, and the window would wait for a row of the table to end.

use crate::components::{Proc, St};
use dfcore::diagrams::{self, Curve, Dome};
use dfcore::props::Key;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

/// A count of the uses, and each value with the use it was last wanted in.
type Uses<K, V> = (u64, HashMap<K, (u64, V)>);
/// Bubble curve, dew curve and warnings.
type Envelope = (Curve, Curve, Vec<String>);

/// Results by key, the least recently used half dropped when full.
pub struct Memo<K, V> {
    cap: usize,
    map: Mutex<Uses<K, V>>,
    #[cfg(test)]
    epoch: std::sync::atomic::AtomicU64,
}

#[cfg(test)]
static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Drop every kept curve (benchmarks).
#[cfg(all(test, feature = "uibench"))]
pub fn forget() {
    EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

impl<K: Eq + Hash + Clone, V: Clone> Memo<K, V> {
    pub fn new(cap: usize) -> Self {
        Memo {
            cap,
            map: Mutex::new((0, HashMap::new())),
            #[cfg(test)]
            epoch: Default::default(),
        }
    }

    #[cfg(test)]
    fn drop_old(&self) {
        let e = EPOCH.load(std::sync::atomic::Ordering::Relaxed);
        if self.epoch.swap(e, std::sync::atomic::Ordering::Relaxed) != e {
            self.map.lock().unwrap().1.clear();
        }
    }

    /// The value of `key`, computed with `f` if it is not kept. The lock is
    /// not held while computing.
    pub fn get(&self, key: K, f: impl FnOnce() -> V) -> V {
        #[cfg(test)]
        self.drop_old();
        {
            let mut g = self.map.lock().unwrap_or_else(|e| e.into_inner());
            g.0 += 1;
            let now = g.0;
            if let Some(e) = g.1.get_mut(&key) {
                e.0 = now;
                return e.1.clone();
            }
        }
        let v = f();
        let mut g = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if g.1.len() >= self.cap {
            let mut used: Vec<u64> = g.1.values().map(|e| e.0).collect();
            used.sort_unstable();
            let mid = used[used.len() / 2];
            g.1.retain(|_, e| e.0 > mid);
        }
        let now = g.0;
        g.1.insert(key, (now, v.clone()));
        v
    }
}

/// `f` of every item, in order, on the threads of the diagrams.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("curves-{i}")).build().ok()
    });
    match pool {
        Some(p) if items.len() > 1 => p.install(|| items.par_iter().map(&f).collect()),
        _ => items.iter().map(f).collect(),
    }
}

/// [`diagrams::dome`], kept.
pub fn dome(fluid: &str, x: Key, y: Key, n: usize) -> Result<Arc<Dome>, String> {
    type K = (String, Key, Key, usize);
    static M: LazyLock<Memo<K, Result<Arc<Dome>, String>>> = LazyLock::new(|| Memo::new(32));
    M.get((fluid.into(), x, y, n), || diagrams::dome(fluid, x, y, n).map(Arc::new))
}

/// [`diagrams::isoline`] of a pressure, kept.
pub fn isobar(fluid: &str, p: f64, x: Key, y: Key, t0: f64, t1: f64, n: usize) -> Arc<Curve> {
    type K = (String, Key, Key, [u64; 3], usize);
    static M: LazyLock<Memo<K, Arc<Curve>>> = LazyLock::new(|| Memo::new(256));
    M.get((fluid.into(), x, y, [p, t0, t1].map(f64::to_bits), n), || Arc::new(diagrams::isoline(fluid, Key::P, p, x, y, t0, t1, n)))
}

/// [`diagrams::isobaric_path`], kept.
pub fn isobaric_path(fluid: &str, p: f64, s0: f64, s1: f64, x: Key, y: Key, n: usize) -> Arc<Curve> {
    type K = (String, Key, Key, [u64; 3], usize);
    static M: LazyLock<Memo<K, Arc<Curve>>> = LazyLock::new(|| Memo::new(1024));
    M.get((fluid.into(), x, y, [p, s0, s1].map(f64::to_bits), n), || Arc::new(diagrams::isobaric_path(fluid, p, s0, s1, x, y, n)))
}

/// The kind of the process between two states and its path
/// ([`crate::components::classify`], [`crate::components::path`]), kept.
pub(crate) fn process(a: &St, b: &St, x: Key, y: Key, n: usize) -> (crate::components::ProcessKind, Arc<Curve>) {
    type K = (Option<String>, Option<String>, Key, Key, [u64; 12], usize);
    static M: LazyLock<Memo<K, (crate::components::ProcessKind, Arc<Curve>)>> = LazyLock::new(|| Memo::new(1024));
    let v = [a.m, a.t, a.p, a.h, a.s, a.h_off, b.m, b.t, b.p, b.h, b.s, b.h_off].map(f64::to_bits);
    M.get((a.fluid.clone(), b.fluid.clone(), x, y, v, n), || {
        let kind = crate::components::classify(a, b);
        let proc_: Proc = kind.proc_();
        (kind, Arc::new(crate::components::path(a, b, x, y, proc_, n)))
    })
}

/// The outline of the supercritical region or the Widom line (`what`) of a
/// fluid up to the (T, P) of `to`, kept.
pub fn region(what: &'static str, fluid: &str, x: Key, y: Key, to: [f64; 2], f: impl FnOnce() -> Curve) -> Arc<Curve> {
    type K = (&'static str, String, Key, Key, [u64; 2]);
    static M: LazyLock<Memo<K, Arc<Curve>>> = LazyLock::new(|| Memo::new(32));
    M.get((what, fluid.into(), x, y, to.map(f64::to_bits)), || Arc::new(f()))
}

/// Bubble and dew curves of a binary mixture ([`crate::vle::curves`]) and
/// the warnings, kept.
pub fn mixture(o: &crate::vle::VleOpts, at_si: f64) -> Arc<Envelope> {
    type K = (String, String, u8, u64, usize);
    static M: LazyLock<Memo<K, Arc<Envelope>>> = LazyLock::new(|| Memo::new(32));
    M.get((o.a.clone(), o.b.clone(), o.mode as u8, at_si.to_bits(), o.points), || Arc::new(crate::vle::curves(o, at_si)))
}

/// Vapour pressure of a fluid at temperature `t` by PropsSI, kept.
pub fn p_sat(fluid: &str, t: f64) -> Option<f64> {
    static M: LazyLock<Memo<(String, u64), Option<f64>>> = LazyLock::new(|| Memo::new(2048));
    M.get((fluid.into(), t.to_bits()), || dfcore::props::backend::props_si("P", "T", t, "Q", 0.0, fluid).ok())
}

/// HAPropsSI (humid air), kept; `None` where it fails.
pub fn humid_air(out: &'static str, i: [(&'static str, f64); 3]) -> Option<f64> {
    type K = ([&'static str; 4], [u64; 3]);
    static M: LazyLock<Memo<K, Option<f64>>> = LazyLock::new(|| Memo::new(32768));
    M.get(([out, i[0].0, i[1].0, i[2].0], i.map(|v| v.1.to_bits())), || dfcore::props::backend::ha_props_si(out, i[0].0, i[0].1, i[1].0, i[1].1, i[2].0, i[2].1).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memo_keeps_the_recent_half() {
        let m: Memo<u32, u32> = Memo::new(8);
        let mut calls = 0;
        for k in 0..8 {
            m.get(k, || {
                calls += 1;
                k * 10
            });
        }
        // used again: among the recent ones when the ninth arrives
        assert_eq!(m.get(0, || unreachable!()), 0);
        m.get(8, || 80);
        assert_eq!(m.get(0, || unreachable!()), 0);
        assert_eq!(m.get(7, || unreachable!()), 70);
        let mut again = false;
        m.get(1, || {
            again = true;
            10
        });
        assert!(again, "the least recently used went");
        assert_eq!(calls, 8);
        assert!(m.map.lock().unwrap().1.len() <= 8);
    }

    /// Kept curves, and curves computed on other threads, are bit by bit
    /// those computed directly.
    #[test]
    fn kept_curves_are_the_computed_ones() {
        let bits = |c: &[[f64; 2]]| c.iter().map(|p| p.map(f64::to_bits)).collect::<Vec<_>>();
        for fluid in ["Water", "CarbonDioxide", "R134a"] {
            let l = dfcore::props::backend::limits(fluid).unwrap();
            let ps: Vec<f64> = [0.05, 0.3, 0.9, 1.4, 2.5].iter().map(|f| f * l.2).collect();
            let direct: Vec<_> = ps.iter().map(|p| bits(&diagrams::isoline(fluid, Key::P, *p, Key::S, Key::T, l.0 + 0.01, l.1 * 1.3, 40))).collect();
            for _ in 0..2 {
                let kept: Vec<_> = par_map(&ps, |p| bits(&isobar(fluid, *p, Key::S, Key::T, l.0 + 0.01, l.1 * 1.3, 40)));
                assert!(direct == kept, "{fluid}");
            }
            let d = diagrams::dome(fluid, Key::H, Key::P, 50).unwrap();
            for _ in 0..2 {
                let k = dome(fluid, Key::H, Key::P, 50).unwrap();
                assert_eq!((bits(&d.liquid), bits(&d.vapor)), (bits(&k.liquid), bits(&k.vapor)));
            }
        }
        assert!(dome("NoSuchFluid", Key::H, Key::P, 50).is_err());
    }
}
