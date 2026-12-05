//! The preprocessing record's shadow-preprocessing tables (spec/pp.md
//! "Shadow preprocessing", WP-3906): the divergence of each read and the
//! control of each conditional row. The state that computes them is
//! `crate::shadow`.

use super::{CondIx, PpRecord, RecordFlags};
use crate::options::Havoc;

/// Whether a read may find a different binding or value in a variant
/// (spec/pp.md "Shadow preprocessing"). `None` is a promise: the read
/// finds the same in every variant. A
/// [`RecordFlags::SHADOW_INCOMPLETE`] record makes none: when the flag
/// first turns on, every read made so far is rewritten `Indirect` in one
/// pass, and every later read is stored `Indirect`, however the run ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Divergence {
    /// The same in every variant (always, with shadow preprocessing off).
    #[default]
    None,
    /// The name's binding was made by a volatile `#define` or `#undef`,
    /// and its binding without the volatile files' directives is known.
    Direct,
    /// Every other case in which sameness is not proved.
    Indirect,
}

impl Divergence {
    /// The dump spelling (`""` for `None`).
    pub const fn name(self) -> &'static str {
        match self {
            Divergence::None => "",
            Divergence::Direct => "direct",
            Divergence::Indirect => "indirect",
        }
    }
}

/// Divergence as one byte while building: 0 none, 1 direct, 2 indirect;
/// two are combined with `max`.
pub(crate) const DIV_DIRECT: u8 = 1;
pub(crate) const DIV_INDIRECT: u8 = 2;

/// `Read::bits`: the read diverges (bit 29), and it is `Direct` (bit 28).
pub(super) const READ_DIVERGES: u32 = 1 << 29;
pub(super) const READ_DIRECT: u32 = 1 << 28;

/// The `Read::bits` of divergence byte `d`.
pub(super) const fn read_bits(d: u8) -> u32 {
    match d {
        0 => 0,
        DIV_DIRECT => READ_DIVERGES | READ_DIRECT,
        _ => READ_DIVERGES,
    }
}

/// The divergence `Read::bits` holds.
pub(super) const fn of_bits(bits: u32) -> Divergence {
    if bits & READ_DIVERGES == 0 {
        Divergence::None
    } else if bits & READ_DIRECT != 0 {
        Divergence::Direct
    } else {
        Divergence::Indirect
    }
}

/// What shadow preprocessing ran with ([`PpRecord::shadow`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShadowInfo {
    /// The havoc mode.
    pub havoc: Havoc,
    /// `-D`/`-U` were variant too (reserved: no param roots yet).
    pub params: bool,
    /// What it did.
    pub stats: ShadowStats,
}

/// Counters of shadow preprocessing ([`ShadowInfo::stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShadowStats {
    /// Mentions: lookups, with expansion on, of a name whose binding is
    /// not known to be the same, in stable text.
    pub mentions: u64,
    /// World-unknown events (every binding and stack became unknown).
    pub world_unknowns: u32,
    /// Skips of a group (or an unevaluated `#elif`) of a conditional with
    /// a diverging read.
    pub diverged_skips: u64,
}

/// Conditional row bits ([`RecShadow::rows`]): the row's control was
/// influenced; some row of its conditional up to this one diverges.
pub(crate) const ROW_INFL: u8 = 1;
pub(crate) const ROW_CDIV: u8 = 2;

/// The record's shadow tables, present when shadow preprocessing is on.
/// Not carried by a snapshot: a restore marks the record
/// [`RecordFlags::SHADOW_INCOMPLETE`].
#[derive(Debug, Default)]
pub(crate) struct RecShadow {
    pub(crate) info: ShadowInfo,
    /// The expansions entered by the directive being read whose read
    /// diverges, `(ExpIx, divergence)` in entry order.
    pub(crate) exp_div: Vec<(u32, u8)>,
    /// Per conditional row, `ROW_INFL | ROW_CDIV`.
    pub(crate) rows: Vec<u8>,
    /// The divergence the next `Tested` or `Left` read takes.
    pub(crate) next: u8,
    /// The reads the last conditional row took diverge.
    pub(crate) row_div: bool,
}

impl RecShadow {
    pub(crate) fn new(havoc: Havoc, params: bool) -> RecShadow {
        RecShadow { info: ShadowInfo { havoc, params, ..ShadowInfo::default() }, ..Self::default() }
    }

    /// The divergence of the read of expansion `e`.
    pub(super) fn exp(&self, e: u32) -> u8 {
        self.exp_div.iter().rev().find(|x| x.0 == e).map_or(0, |x| x.1)
    }
}

record_methods! {
    /// Shadow preprocessing is on and could not follow part of the run:
    /// no read's `None` is a promise.
    fn shadow_failed(&self) -> bool {
        self.shadow.is_some() && self.flags.get().contains(RecordFlags::SHADOW_INCOMPLETE)
    }

    /// The divergence of `rd`, a read of this record (spec/pp.md "Shadow
    /// preprocessing"): `Indirect` for every read of a
    /// [`RecordFlags::SHADOW_INCOMPLETE`] record. Always equal to
    /// `rd.divergence()`, whose bits the flag rewrote when it turned on; a
    /// copy of a read taken before that keeps its old answer.
    pub fn divergence(&self, rd: &super::Read) -> Divergence {
        if self.shadow_failed() { Divergence::Indirect } else { rd.divergence() }
    }

    /// `bits`, the divergence bits of a read being made, as stored: every
    /// read diverges once the record is `SHADOW_INCOMPLETE`.
    pub(super) fn fold_div(&self, bits: u32) -> u32 {
        if self.shadow_failed() { READ_DIVERGES } else { bits }
    }

    /// `SHADOW_INCOMPLETE` just turned on (`set_flag`): every read made
    /// so far becomes `Indirect` in one pass, and every later one is
    /// stored so ([`Self::fold_div`]), so `Read::divergence` keeps the
    /// `None` promise however the run ends.
    pub(super) fn shadow_failed_now(&mut self) {
        if self.shadow.is_some() {
            self.s3.fail_closed();
        }
    }

    /// Shadow preprocessing's mode and counters (`None`: it was off).
    pub fn shadow(&self) -> Option<&ShadowInfo> {
        self.shadow.as_deref().map(|s| &s.info)
    }

    /// Whether row `c`'s control was influenced (spec/pp.md "Shadow
    /// preprocessing"): it lies in a group of a conditional with a
    /// diverging read, or in an instance entered by a diverging inclusion
    /// or under influenced control, or in a volatile file. `false` is a
    /// promise that in every variant that reaches the row's conditional,
    /// the row's directive is reached as here. True when shadow
    /// preprocessing is off, and for every row when the record has
    /// [`RecordFlags::SHADOW_INCOMPLETE`].
    pub fn influenced(&self, c: CondIx) -> bool {
        let Some(s) = self.shadow.as_deref() else { return true };
        self.gaps().contains(RecordFlags::SHADOW_INCOMPLETE)
            || s.rows.get(c.index()).is_none_or(|&b| b & ROW_INFL != 0)
    }

    pub(crate) fn shadow_mut(&mut self) -> Option<&mut RecShadow> {
        self.shadow.as_deref_mut()
    }

    /// The shadow bits of conditional row `c` (`None`: no such row; fail
    /// closed).
    pub(crate) fn shadow_row(&self, c: u32) -> Option<u8> {
        self.shadow.as_deref().and_then(|s| s.rows.get(c as usize).copied())
    }

    /// Sets the shadow bits of conditional row `c`, the last pushed.
    pub(crate) fn set_shadow_row(&mut self, c: u32, bits: u8) {
        let n = self.conds.len();
        if let Some(s) = self.shadow.as_deref_mut()
            && (c as usize) < n
        {
            if s.rows.len() < n {
                s.rows.resize(n, ROW_INFL);
            }
            s.rows[c as usize] = bits;
        }
    }

    /// Takes the reads of the last conditional row diverging.
    pub(crate) fn take_row_div(&mut self) -> bool {
        self.shadow.as_deref_mut().is_some_and(|s| std::mem::take(&mut s.row_div))
    }

    /// After a restore: the producer's divergence is dropped (its
    /// classifier is not the consumer's); with shadow on the record is
    /// [`RecordFlags::SHADOW_INCOMPLETE`] and every restored read
    /// `Indirect`, with it off every read `None`; `shadow` is the fresh
    /// record's tables.
    pub(crate) fn restore_shadow(&mut self, shadow: Option<Box<RecShadow>>) {
        self.s3.clear_divergence();
        if let Some(mut s) = shadow {
            s.rows.clear();
            s.rows.resize(self.conds.len(), ROW_INFL);
            s.exp_div.clear();
            self.shadow = Some(s);
            self.set_flag(RecordFlags::SHADOW_INCOMPLETE);
            // Already set by the producer: no transition, so fail closed
            // here.
            self.s3.fail_closed();
        } else {
            self.shadow = None;
            let f = self.flags.get();
            self.flags.set(RecordFlags(f.0 & !RecordFlags::SHADOW_INCOMPLETE.0));
        }
    }

    /// `shadow havoc=<mode>[ params]`, when shadow preprocessing was on.
    pub(super) fn write_shadow(&self, out: &mut String) {
        if let Some(s) = self.shadow() {
            out.push_str("shadow havoc=");
            out.push_str(s.havoc.name());
            if s.params {
                out.push_str(" params");
            }
            out.push('\n');
        }
    }
}
