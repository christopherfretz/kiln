//! The hash of the tokens a namespace-scope declaration is written with
//! (spec/modules.md §6, WP-5893).
//!
//! The position and the length of a declaration do not say what its
//! tokens are: a macro, or an `#if` inside it, may differ between two
//! units. The tokens after macro expansion are hashed as the parser
//! passes them ([`TextLog`]).

use std::hash::{Hash, Hasher};

use kiln_ast::names::DeclName;
use kiln_lex::{TokKind, Token};
use kiln_source::SourceManager;
use kiln_source::fx::FxHasher;

use crate::text_names::{NameEnv, NameScan};

/// An odd multiplier: the hash of a run of tokens is a polynomial in it,
/// so a run's hash follows from the running sums at its two ends.
const MULT: u64 = 0xff51_afd7_ed55_8ccd;

/// The running hash of the token stream.
#[derive(Debug)]
pub(crate) struct TextLog {
    /// The tokens before this index are in `sum`.
    upto: usize,
    sum: u64,
    /// The names in them, as far as one of the open marks needs them.
    scan: NameScan,
    /// The marks whose names are still to be asked for.
    pub(crate) open: u32,
}

/// A place in the token stream: the running hash before it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TextMark {
    sum: u64,
    names: usize,
}

impl TextLog {
    /// A log that starts at token `pos`.
    pub(crate) fn at(pos: usize) -> Self {
        TextLog { upto: pos, sum: 0, scan: NameScan::default(), open: 0 }
    }

    /// Whether token `i` is not hashed yet.
    pub(crate) fn before(&self, i: usize) -> bool {
        self.upto < i
    }

    /// Hashes on to token `to`; `toks` is the window from token `base`.
    pub(crate) fn advance(&mut self, to: usize, base: usize, toks: &[Token], env: NameEnv<'_>) {
        let Some(run) = self
            .upto
            .checked_sub(base)
            .and_then(|a| toks.get(a..to.saturating_sub(base).min(toks.len())))
        else {
            return;
        };
        let mut sum = self.sum;
        for t in run {
            sum = add(sum, t, env.sm);
            self.scan.token(t, env);
        }
        self.sum = sum;
        self.upto += run.len();
    }

    pub(crate) fn mark(&mut self) -> TextMark {
        if self.open == 0 {
            self.scan.names.clear();
        }
        TextMark { sum: self.sum, names: self.scan.names.len() }
    }

    /// The names since `m`.
    pub(crate) fn names_since(&self, m: TextMark) -> Vec<(DeclName, bool)> {
        self.scan.names.get(m.names..).unwrap_or_default().to_vec()
    }

    /// The names of `toks`, which begin a declaration after the last token
    /// hashed.
    pub(crate) fn names_of(&mut self, toks: &[Token], env: NameEnv<'_>) -> Vec<(DeclName, bool)> {
        let mut scan = NameScan::default();
        std::mem::swap(&mut scan.asking, &mut self.scan.asking);
        for t in toks {
            scan.token(t, env);
        }
        self.scan.asking = scan.asking;
        scan.names
    }

    /// Token `to` is reached over a run whose hash is `text` and
    /// whose names are `names`, which began at the last one hashed.
    pub(crate) fn pass(&mut self, to: usize, text: u64, names: &[(DeclName, bool)]) {
        let n = u32::try_from(to - self.upto).unwrap_or(u32::MAX);
        self.sum = self.sum.wrapping_mul(MULT.wrapping_pow(n)).wrapping_add(text);
        self.upto = to;
        self.scan.restart();
        self.scan.names.extend_from_slice(names);
    }
}

/// The hash of the `n` tokens between two places.
pub(crate) fn text_between(a: TextMark, b: TextMark, n: u32) -> u64 {
    b.sum.wrapping_sub(a.sum.wrapping_mul(MULT.wrapping_pow(n)))
}

/// The hash of `toks`, equal to [`text_between`] their ends.
pub(crate) fn text_of(toks: &[Token], sm: &SourceManager) -> u64 {
    toks.iter().fold(0, |sum, t| add(sum, t, sm))
}

/// One token more. A token counts with its kind and its spelling (a
/// literal's prefix and suffix are part of it), never with its place.
fn add(sum: u64, t: &Token, sm: &SourceManager) -> u64 {
    let v = match t.kind {
        TokKind::Identifier(s) => 0x1_0000_0000 | u64::from(s.index()),
        TokKind::Punct(p) => 0x2_0000_0000 | p as u64,
        k => {
            let mut h = FxHasher::default();
            std::mem::discriminant(&k).hash(&mut h);
            sm.span_text(t.span).unwrap_or("").hash(&mut h);
            h.finish()
        }
    };
    let v = v.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    sum.wrapping_mul(MULT).wrapping_add(v ^ (v >> 29))
}
