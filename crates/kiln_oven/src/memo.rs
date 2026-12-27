//! The memoization cache (spec/oven.md "Memoization"): a bounded LRU of
//! the results of calls to pure functions with scalar arguments and a
//! scalar result, keyed by `(function, arguments)`.
//!
//! An entry records what the call cost (steps, calls, bytes, relative
//! peak memory and address space, and depth), so a hit charges exactly what executing the
//! call would have: every counter, and every budget decision, is the same
//! whether the cache is warm or cold. The table is allocated once; a full
//! cache evicts its least recently used entry, so steady-state use
//! allocates nothing. A call that ran a heap operation or a nested
//! evaluation is not cached (`vm::Oven::finish_memo`).

use kiln_source::fx::FxHashMap;

/// Most arguments a memoized function may take.
pub(crate) const MAX_ARGS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub(crate) struct MemoKey {
    /// The function's number; the top three bits are the evaluation context
    /// (`RunState`'s `const_context`, plain and `keep_notes`). Its name is in
    /// the schema hash, which tells a reader that compares it
    /// (`Oven::SNAP_SCHEMA_HASH`) from entries made without the third bit.
    pub func_ctx: u32,
    pub args: [u128; MAX_ARGS],
}

/// Bit in [`MemoVal::proof_flags`] recording that the entry was produced during
/// a checked evaluation (`RunState::checking == true`) and its low 4 bits hold
/// the exact [`crate::FoldFlags`] relied on by the call (WP-3772).
pub(crate) const MEMO_VERIFIED: u8 = 0x80;

/// A call recorded with indirect-call observation active that reached no
/// function-pointer call (WP-5084).
pub(crate) const MEMO_NO_INDIRECT: u8 = 0x40;

/// What a call produced and cost.
#[derive(Clone, Copy, Debug, Default, kiln_snap::Snap)]
pub(crate) struct MemoVal {
    pub result: u128,
    pub steps: u64,
    pub calls: u64,
    pub bytes: u64,
    /// Peak live bytes above the live bytes at the call.
    pub peak: u64,
    /// Peak address space above the address space at the call.
    pub arena: u64,
    /// Deepest nesting below the call (1: the call itself).
    pub depth: u32,
    /// Low 4 bits: [`crate::FoldFlags`] relied on by the call; bit 6:
    /// [`MEMO_NO_INDIRECT`]; bit 7: [`MEMO_VERIFIED`].
    pub proof_flags: u8,
}

impl MemoVal {
    #[inline]
    pub fn flags(self) -> crate::FoldFlags {
        crate::FoldFlags::from_bits(self.proof_flags)
    }
}

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
struct Entry {
    key: MemoKey,
    val: MemoVal,
    prev: u32,
    next: u32,
}

#[derive(Debug, kiln_snap::Snap)]
pub(crate) struct Memo {
    cap: usize,
    map: FxHashMap<MemoKey, u32>,
    entries: Vec<Entry>,
    /// Most recently used.
    head: u32,
    /// Least recently used.
    tail: u32,
    pub hits: u64,
    pub misses: u64,
}

impl Memo {
    pub fn new(cap: usize) -> Self {
        Memo {
            cap,
            map: FxHashMap::default(),
            entries: Vec::new(),
            head: NONE,
            tail: NONE,
            hits: 0,
            misses: 0,
        }
    }

    /// Heap bytes held (see `Oven::footprint`).
    pub fn footprint(&self) -> usize {
        self.map.capacity() * (size_of::<(MemoKey, u32)>() + 1)
            + self.entries.capacity() * size_of::<Entry>()
    }

    pub fn enabled(&self) -> bool {
        self.cap > 0
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// How many results are cached.
    pub fn entries(&self) -> usize {
        self.map.len()
    }

    /// Drops every cached result and the buffers holding them; how many
    /// were dropped (spec/eval-session.md §5).
    pub fn clear(&mut self) -> usize {
        let n = self.map.len();
        self.map = FxHashMap::default();
        self.entries = Vec::new();
        self.head = NONE;
        self.tail = NONE;
        n
    }

    fn unlink(&mut self, i: u32) {
        let Entry { prev, next, .. } = self.entries[i as usize];
        if prev == NONE {
            self.head = next;
        } else {
            self.entries[prev as usize].next = next;
        }
        if next == NONE {
            self.tail = prev;
        } else {
            self.entries[next as usize].prev = prev;
        }
    }

    fn push_front(&mut self, i: u32) {
        self.entries[i as usize].prev = NONE;
        self.entries[i as usize].next = self.head;
        if self.head != NONE {
            self.entries[self.head as usize].prev = i;
        }
        self.head = i;
        if self.tail == NONE {
            self.tail = i;
        }
    }

    /// The invariants of a decoded memo (`crate::snap`): `cap` is the
    /// consumer's, every entry is mapped once by its key, the recency
    /// list links every entry once, and every key names a function below
    /// `nfuncs`.
    pub(crate) fn check_restored(&self, cap: usize, nfuncs: usize) -> Result<(), &'static str> {
        let n = self.entries.len();
        if self.cap != cap {
            return Err("memo capacity differs from the configured one");
        }
        if n > cap || self.map.len() != n {
            return Err("memo table sizes inconsistent");
        }
        for (k, &i) in &self.map {
            if self.entries.get(i as usize).is_none_or(|e| e.key != *k) {
                return Err("memo map names the wrong entry");
            }
        }
        // The key's top three bits are the evaluation context (vm.rs).
        if self.entries.iter().any(|e| (e.key.func_ctx & !(7 << 29)) as usize >= nfuncs) {
            return Err("memo entry of an unknown function");
        }
        let (mut i, mut prev, mut seen) = (self.head, NONE, 0usize);
        while i != NONE {
            let Some(e) = self.entries.get(i as usize) else {
                return Err("memo recency list out of range");
            };
            if e.prev != prev || seen >= n {
                return Err("memo recency list inconsistent");
            }
            (prev, i, seen) = (i, e.next, seen + 1);
        }
        if seen != n || self.tail != prev {
            return Err("memo recency list does not link every entry");
        }
        Ok(())
    }

    pub fn get(&mut self, key: &MemoKey) -> Option<MemoVal> {
        let Some(&i) = self.map.get(key) else {
            self.misses += 1;
            return None;
        };
        self.hits += 1;
        if self.head != i {
            self.unlink(i);
            self.push_front(i);
        }
        Some(self.entries[i as usize].val)
    }

    /// As [`Memo::get`], but ignores entries without the proof bits the
    /// current evaluation needs. The caller re-evaluates to obtain them.
    #[inline]
    pub fn get_checked(&mut self, key: &MemoKey, required: u8) -> Option<MemoVal> {
        if required == 0 {
            return self.get(key);
        }
        let Some(&i) = self.map.get(key) else {
            self.misses += 1;
            return None;
        };
        let val = self.entries[i as usize].val;
        if val.proof_flags & required != required {
            self.misses += 1;
            return None;
        }
        self.hits += 1;
        if self.head != i {
            self.unlink(i);
            self.push_front(i);
        }
        Some(val)
    }

    pub fn insert(&mut self, key: MemoKey, val: MemoVal) {
        if self.cap == 0 {
            return;
        }
        if self.map.capacity() < self.cap {
            self.map.reserve(self.cap);
            self.entries.reserve_exact(self.cap);
        }
        if let Some(&i) = self.map.get(&key) {
            self.entries[i as usize].val = val;
            return;
        }
        let i = if self.entries.len() < self.cap {
            let i = self.entries.len() as u32;
            self.entries.push(Entry { key, val, prev: NONE, next: NONE });
            i
        } else {
            let i = self.tail;
            self.unlink(i);
            let old = self.entries[i as usize].key;
            self.map.remove(&old);
            self.entries[i as usize] = Entry { key, val, prev: NONE, next: NONE };
            i
        };
        self.map.insert(key, i);
        self.push_front(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(n: u128) -> MemoKey {
        MemoKey { func_ctx: 0, args: [n, 0, 0, 0] }
    }

    // spec/oven.md "Memoization": the cache is a bounded LRU.
    #[test]
    fn lru_evicts_least_recent() {
        let mut m = Memo::new(2);
        m.insert(k(1), MemoVal { result: 1, ..MemoVal::default() });
        m.insert(k(2), MemoVal { result: 2, ..MemoVal::default() });
        assert_eq!(m.get(&k(1)).map(|v| v.result), Some(1));
        m.insert(k(3), MemoVal { result: 3, ..MemoVal::default() });
        assert!(m.get(&k(2)).is_none());
        assert_eq!(m.get(&k(1)).map(|v| v.result), Some(1));
        assert_eq!(m.get(&k(3)).map(|v| v.result), Some(3));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn an_observed_call_requires_its_own_memo_proof() {
        let mut m = Memo::new(1);
        m.insert(k(1), MemoVal { result: 1, proof_flags: MEMO_VERIFIED, ..MemoVal::default() });
        assert!(m.get_checked(&k(1), MEMO_VERIFIED).is_some());
        assert!(m.get_checked(&k(1), MEMO_NO_INDIRECT).is_none());
        let both = MEMO_VERIFIED | MEMO_NO_INDIRECT;
        m.insert(k(1), MemoVal { result: 1, proof_flags: both, ..MemoVal::default() });
        assert!(m.get_checked(&k(1), both).is_some());
    }
}
