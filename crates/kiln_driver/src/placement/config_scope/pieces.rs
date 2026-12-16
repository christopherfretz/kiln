//! Over-approximate identifier products of token pastes in a token fragment.
use kiln_source::fx::FxHashSet;

#[derive(Default, Clone)]
pub(super) struct Pieces(FxHashSet<Box<str>>);

impl Pieces {
    pub(super) fn insert(&mut self, spelling: &str) {
        self.0.insert(spelling.into());
    }

    pub(super) fn contains(&self, spelling: &str) -> bool {
        self.0.contains(spelling)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(AsRef::as_ref)
    }

    /// Word break with at least two non-empty operands. A written target
    /// alone cannot witness an operator assembled by token pasting.
    pub(super) fn can_form(&self, target: &str) -> bool {
        let mut reachable = vec![false; target.len() + 1];
        reachable[0] = true;
        for (i, _) in target.char_indices() {
            if reachable[i] {
                if i > 0 && self.0.contains(&target[i..]) {
                    return true;
                }
                for (j, _) in target.char_indices().filter(|&(j, _)| j > i) {
                    if self.0.contains(&target[i..j]) {
                        reachable[j] = true;
                    }
                }
            }
        }
        false
    }
}

/// Vocabularies freeze when conditional reach completes. Share them with
/// the observed projection and the post-build A7 absence query without
/// copying the strings, and never combine pieces from different tests.
#[derive(Clone, Default)]
pub(super) struct TestSites(std::sync::Arc<Vec<Pieces>>);

impl TestSites {
    pub(super) fn clear(&mut self) {
        self.building().clear();
    }

    pub(super) fn push(&mut self, pieces: Pieces) {
        self.building().push(pieces);
    }

    fn building(&mut self) -> &mut Vec<Pieces> {
        std::sync::Arc::get_mut(&mut self.0).expect("only shared after conditional reach")
    }

    pub(super) fn can_form(&self, spelling: &str) -> bool {
        self.0.iter().any(|pieces| pieces.can_form(spelling))
    }
}
