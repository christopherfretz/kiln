//! Over-approximate identifier products of token pastes.
use kiln_source::fx::FxHashSet;

#[derive(Default)]
pub(super) struct Pieces(FxHashSet<Box<str>>);

impl Pieces {
    pub(super) fn insert(&mut self, spelling: &str) {
        self.0.insert(spelling.into());
    }

    #[allow(dead_code, reason = "Used by the shared macro closure")]
    pub(super) fn contains(&self, spelling: &str) -> bool {
        self.0.contains(spelling)
    }

    #[allow(dead_code, reason = "Used by the shared macro closure")]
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

/// Pieces of the paste product relevant to expansion-to-`defined`.
/// One bit per `(start, end)` substring makes union independent of chain length.
const TARGET: &[u8; 7] = b"defined";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct DefinedPieces(u64);

impl DefinedPieces {
    pub(super) fn insert(&mut self, spelling: &str) {
        let n = spelling.len();
        // A single complete spelling is not a paste of two or more pieces.
        if n == 0 || n >= TARGET.len() {
            return;
        }
        for (start, part) in TARGET.windows(n).enumerate() {
            if part == spelling.as_bytes() {
                self.0 |= 1 << (start * 8 + start + n);
            }
        }
    }

    pub(super) fn extend(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub(super) fn can_form_defined(self) -> bool {
        let mut reachable = 1_u64;
        for i in 0..TARGET.len() {
            if reachable & (1 << i) != 0 {
                reachable |= (self.0 >> (8 * i)) & 0xff;
            }
        }
        reachable & (1 << TARGET.len()) != 0
    }
}
