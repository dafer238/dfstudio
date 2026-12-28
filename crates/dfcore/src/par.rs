//! Work split over the processor's cores for short jobs (compressing,
//! encoding, component results).
//!
//! The threads are the call's own, not those of the rayon pool: a study
//! running in the background can keep that pool busy for a long time, and
//! an export would wait for it.

use std::sync::atomic::{AtomicUsize, Ordering};

/// `f` of every item, in the order of the items. One thread per core at
/// most, the calling thread among them; a single item (or core) is done on
/// the calling thread. A panic in `f` goes on in the caller.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = std::thread::available_parallelism().map_or(1, |n| n.get()).min(items.len());
    if n <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while let Some((i, t)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, items.get(i)?))) {
            done.push((i, f(t)));
        }
        done
    };
    let mut all: Vec<(usize, R)> = std::thread::scope(|s| {
        // a thread that cannot be started leaves its share to the others
        let others: Vec<_> = (1..n).filter_map(|_| std::thread::Builder::new().spawn_scoped(s, work).ok()).collect();
        let mut all = work();
        for t in others {
            all.extend(t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
        }
        all
    });
    all.sort_unstable_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn keeps_the_order() {
        let v: Vec<usize> = (0..1000).collect();
        assert_eq!(super::map(&v, |x| x * 2), v.iter().map(|x| x * 2).collect::<Vec<_>>());
        assert_eq!(super::map(&[] as &[u8], |x| *x), Vec::<u8>::new());
        assert_eq!(super::map(&[7], |x| *x), [7]);
    }

    #[test]
    fn panics_reach_the_caller() {
        let r = std::panic::catch_unwind(|| super::map(&[1, 2, 3, 4], |x| assert_ne!(*x, 3)));
        assert!(r.is_err());
    }
}
