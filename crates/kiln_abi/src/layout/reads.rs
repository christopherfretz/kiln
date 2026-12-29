//! Which classes were laid out, or had a stored layout read, while a
//! recording runs (spec/abi.md §1 "Recorded layout reads"): what the
//! differential of the outcome digest holds against the digest's live rows
//! (docs/VALIDATION.md "Outcome differential").
//!
//! Every [`Layouter`](super::Layouter) starts empty and lays out a class
//! before it says anything about it, so the first read of a class in a
//! session is the place where its record is made; no other place in this
//! crate computes a layout. The reads of `Ast::layouts` note theirs
//! themselves. A client that keeps a layout past its session (the constant
//! evaluator's type table) has to note its later uses. Off, a recording
//! costs one test per class and session.

use std::cell::RefCell;

use kiln_ast::DeclId;
use kiln_source::fx::FxHashMap;

/// A running recording: each class with the entity whose code the first
/// read was for.
#[derive(Debug, Default)]
struct Running {
    reader: Option<DeclId>,
    seen: FxHashMap<DeclId, Option<DeclId>>,
}

thread_local! {
    static READS: RefCell<Option<Running>> = const { RefCell::new(None) };
}

/// A running recording of this thread's layout reads. Dropping it ends the
/// recording.
#[derive(Debug)]
pub struct LayoutReads(());

impl LayoutReads {
    /// Starts a recording on this thread. One that runs already is ended,
    /// and what it noted is lost.
    #[must_use]
    pub fn start() -> Self {
        READS.set(Some(Running::default()));
        Self(())
    }

    /// From now on the reads are for the code of entity `reader`, or of
    /// none. Returns the one before.
    pub fn set_reader(&self, reader: Option<DeclId>) -> Option<DeclId> {
        READS.with_borrow_mut(|r| r.as_mut().and_then(|r| std::mem::replace(&mut r.reader, reader)))
    }

    /// The entity that the reads of this thread are for now.
    #[must_use]
    pub fn reader() -> Option<DeclId> {
        READS.with_borrow(|r| r.as_ref().and_then(|r| r.reader))
    }

    /// The classes read since the start or the last call, in declaration
    /// order; the recording goes on without them. Constant folding files
    /// them under the expression that was folded, and [`Self::note`]s them
    /// for the code that takes its value.
    #[must_use]
    pub fn take() -> Vec<DeclId> {
        let seen = READS
            .with_borrow_mut(|r| r.as_mut().map(|r| std::mem::take(&mut r.seen)))
            .unwrap_or_default();
        let mut all: Vec<_> = seen.into_keys().collect();
        all.sort_unstable();
        all
    }

    /// Notes a read of each of `classes` (first declarations) in the
    /// recording of this thread, if one runs.
    pub fn note(classes: &[DeclId]) {
        classes.iter().for_each(|&c| note(c));
    }

    /// Ends the recording: the classes read, by first declaration and in
    /// declaration order, each with the entity whose code the first read
    /// was for.
    #[must_use]
    pub fn finish(self) -> Vec<(DeclId, Option<DeclId>)> {
        let mut all: Vec<_> = READS.take().unwrap_or_default().seen.into_iter().collect();
        all.sort_unstable();
        all
    }
}

impl Drop for LayoutReads {
    fn drop(&mut self) {
        READS.set(None);
    }
}

/// Notes a read of the layout of class `first` (its first declaration).
pub(crate) fn note(first: DeclId) {
    READS.with_borrow_mut(|r| {
        if let Some(Running { reader, seen }) = r {
            seen.entry(first).or_insert(*reader);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_is_for_the_first_entity_that_made_it() {
        let [a, b, c, f, g] = [5, 3, 4, 1, 2].map(DeclId::new);
        note(a);
        let reads = LayoutReads::start();
        assert_eq!(LayoutReads::reader(), None);
        note(a);
        assert_eq!(reads.set_reader(Some(f)), None);
        LayoutReads::note(&[a, b]);
        assert_eq!(reads.set_reader(Some(g)), Some(f));
        LayoutReads::note(&[b, c]);
        assert_eq!(reads.finish(), [(b, Some(f)), (c, Some(g)), (a, None)]);
        // Nothing runs after the end.
        note(a);
        assert_eq!((LayoutReads::take(), LayoutReads::reader()), (Vec::new(), None));
    }

    #[test]
    fn what_was_taken_is_noted_again_where_it_is_used() {
        let [a, b, f] = [2, 3, 1].map(DeclId::new);
        let reads = LayoutReads::start();
        LayoutReads::note(&[b, a]);
        assert_eq!(LayoutReads::take(), [a, b]);
        assert_eq!(LayoutReads::take(), []);
        reads.set_reader(Some(f));
        note(b);
        assert_eq!(reads.finish(), [(b, Some(f))]);
    }

    #[test]
    fn a_dropped_recording_is_over() {
        drop(LayoutReads::start());
        note(DeclId::new(1));
        assert_eq!(LayoutReads::start().finish(), []);
    }
}
