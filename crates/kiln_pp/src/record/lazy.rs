//! Query indexes built from the record's tables on first use, shareable
//! between threads (spec/pp.md "Thread safety").

use std::ops::Deref;
use std::sync::OnceLock;

/// An index of some of the record's tables, built by the first query that
/// needs it and then shared by every query, on any thread.
/// [`OnceLock::get_or_init`] publishes exactly one build, whatever the
/// race between first queries; a thread that loses the race waits for it
/// and reads the same index. `K` names the tables' state the index was
/// built from (their lengths). Recording grows tables only through
/// `&mut PpRecord` and calls [`LazyIndex::reset`] when it grows one, so a
/// published index always matches its tables.
#[derive(Debug)]
pub(super) struct LazyIndex<K, T> {
    cell: OnceLock<(K, T)>,
}

impl<K, T> Default for LazyIndex<K, T> {
    fn default() -> Self {
        LazyIndex { cell: OnceLock::new() }
    }
}

impl<K: Copy + Eq, T> LazyIndex<K, T> {
    /// The index of the tables at `key`: the published one, built now by
    /// `build` when there is none. A published index of other tables (a
    /// missed `reset`, caught by a debug assertion) is not used: `build`
    /// makes one for this query alone, so the answer is never stale.
    #[inline]
    pub(super) fn get(&self, key: K, build: impl Fn() -> T) -> IndexRef<'_, T> {
        let (k, ix) = self.cell.get_or_init(|| (key, build()));
        if *k == key {
            return IndexRef::Shared(ix);
        }
        debug_assert!(false, "a record index was not reset when its tables grew");
        IndexRef::Own(build())
    }

    /// Drops the published index (its tables are about to change).
    #[inline]
    pub(super) fn reset(&mut self) {
        self.cell.take();
    }

    /// The published index, if one was built.
    pub(super) fn built(&self) -> Option<&T> {
        self.cell.get().map(|(_, ix)| ix)
    }
}

/// An index for one query: the published one, or one built for the query.
pub(super) enum IndexRef<'a, T> {
    Shared(&'a T),
    Own(T),
}

impl<T> Deref for IndexRef<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            IndexRef::Shared(t) => t,
            IndexRef::Own(t) => t,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::LazyIndex;

    /// First uses racing on 8 threads publish exactly one build, which
    /// every thread reads.
    #[test]
    fn one_build_under_a_race() {
        let ix: LazyIndex<usize, Vec<u32>> = LazyIndex::default();
        let builds = AtomicUsize::new(0);
        let start = Barrier::new(8);
        let build = || {
            let n = builds.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(5));
            vec![1, 2, u32::try_from(n).unwrap()]
        };
        let addrs: Vec<usize> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        let r = ix.get(3, build);
                        assert_eq!(*r, [1, 2, 0]);
                        std::ptr::from_ref::<Vec<u32>>(&r).addr()
                    })
                })
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(builds.load(Ordering::Relaxed), 1);
        assert!(addrs.iter().all(|&a| a == addrs[0]));
    }

    /// After `reset`, the next use builds the index of the grown tables.
    #[test]
    fn reset_rebuilds() {
        let mut ix: LazyIndex<usize, usize> = LazyIndex::default();
        assert!(ix.built().is_none());
        assert_eq!(*ix.get(1, || 10), 10);
        assert_eq!(*ix.get(1, || 11), 10);
        ix.reset();
        assert!(ix.built().is_none());
        assert_eq!(*ix.get(2, || 20), 20);
        assert_eq!(ix.built(), Some(&20));
    }
}
