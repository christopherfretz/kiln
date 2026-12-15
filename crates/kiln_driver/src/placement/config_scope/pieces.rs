//! Over-approximate identifier products of token pastes in a token fragment.
use kiln_source::fx::FxHashSet;

#[derive(Default, Clone)]
pub(super) struct Pieces {
    spellings: FxHashSet<Box<str>>,
    open_prescan: bool,
}

impl Pieces {
    /// A forwarded argument may supply a piece absent from the read lists.
    /// Only the final identifier query needs this upper bound.
    pub(super) fn open_prescan(&mut self) {
        self.open_prescan = true;
    }

    pub(super) fn insert(&mut self, spelling: &str) {
        self.spellings.insert(spelling.into());
    }

    pub(super) fn contains(&self, spelling: &str) -> bool {
        self.spellings.contains(spelling)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.spellings.iter().map(AsRef::as_ref)
    }

    /// Word break with at least two non-empty operands. A written target
    /// alone cannot witness an operator assembled by token pasting.
    pub(super) fn can_form(&self, target: &str) -> bool {
        if self.open_prescan {
            return true;
        }
        let mut reachable = vec![false; target.len() + 1];
        reachable[0] = true;
        for (i, _) in target.char_indices() {
            if reachable[i] {
                if i > 0 && self.spellings.contains(&target[i..]) {
                    return true;
                }
                for (j, _) in target.char_indices().filter(|&(j, _)| j > i) {
                    if self.spellings.contains(&target[i..j]) {
                        reachable[j] = true;
                    }
                }
            }
        }
        false
    }
}

const TARGET: &[u8; 7] = b"defined";

/// One bit per (start, end) substring of `defined`, so union is independent
/// of paste chain length.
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
