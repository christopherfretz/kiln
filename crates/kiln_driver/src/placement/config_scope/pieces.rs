//! Pieces of the only paste product relevant to expansion-to-defined.
//! One bit per (start, end) substring makes union independent of chain length.

const TARGET: &[u8; 7] = b"defined";

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pieces(u64);

impl Pieces {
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
