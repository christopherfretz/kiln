//! Reclaiming the code of a failed trial fold's thunk (WP-798;
//! spec/oven.md "Trial folds").
//!
//! A thunk is compiled once per expression and cached ([`Oven::thunks`]),
//! its code, sites, step locations, origins and traps appended to the
//! Oven's flat tables, none of which is ever freed. A trial fold that
//! fails is a one-shot: sema asks once whether an operand folds (the
//! `-Winteger-overflow` scan asks it of every signed `+` operand, WP-458),
//! so a body of N non-constant operands kept N thunks alive for the rest
//! of the translation unit. When the failed thunk is the last thing the
//! tables hold (nothing was compiled or appended after it, at compile or
//! run time), they are cut back to where they stood before it and the
//! cache forgets it: the next fold of the same expression compiles it
//! again.

use kiln_ast::{DeclId, ExprId};

use crate::Oven;

/// Snapshot of [`Oven`] expression-keyed cache extents for scratch expression
/// rollback ([`Oven::forget_expr_range`]; WP-5207).
#[derive(Clone, Copy, Debug)]
pub struct OvenExprMark {
    tables: Option<Tables>,
    thunks_len: usize,
    thunks_at_len: usize,
    lit_exprs_len: usize,
    volatile_exprs_len: usize,
}

/// The lengths of the tables a compilation appends to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) struct Tables {
    code: usize,
    padded: usize,
    sites: usize,
    step_locs: usize,
    origins: usize,
    traps: usize,
    funcs: usize,
    meta_sites: usize,
}

/// The thunk [`Oven::compile_thunk`] compiled last: its index, cache key
/// and the tables just after it.
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct LastThunk {
    idx: u32,
    key: (ExprId, Option<DeclId>, bool),
    after: Tables,
}

impl LastThunk {
    /// Whether its index and table lengths lie within tables of `code`
    /// words and `funcs` functions (`crate::snap`).
    pub(crate) fn fits(&self, code: usize, funcs: usize) -> bool {
        (self.idx as usize) < funcs
            && self.after.code <= code
            && self.after.padded <= code
            && self.after.funcs <= funcs
    }
}

impl Oven {
    /// The current lengths of the code tables.
    pub(crate) fn tables(&self) -> Tables {
        Tables {
            code: self.code.len(),
            padded: self.padded,
            sites: self.sites.len(),
            step_locs: self.step_locs.len(),
            origins: self.origins.len(),
            traps: self.traps.len(),
            funcs: self.funcs.len(),
            meta_sites: self.meta.sites.len(),
        }
    }

    /// Notes that thunk `idx` (cached under `key`, outside a default
    /// argument use) was just compiled.
    pub(crate) fn note_thunk(&mut self, idx: u32, key: (ExprId, Option<DeclId>, bool)) {
        self.last_thunk = Some(LastThunk { idx, key, after: self.tables() });
    }

    /// The start of an outermost trial fold: the tables, for
    /// [`Oven::reclaim_failed`]. `None` inside an evaluation (whose code
    /// is live).
    pub(crate) fn trial_mark(&mut self) -> Option<Tables> {
        if self.ctx_depth != 0 {
            return None;
        }
        self.last_thunk = None;
        Some(self.tables())
    }

    /// After a failed outermost trial fold that began at `before`: when
    /// the fold compiled a fresh thunk, compiled nothing else (no callee
    /// stub, no other unit) and the run appended nothing (no unwind
    /// block, no reflection trap), the tables are cut back to `before`
    /// and the thunk is forgotten. Otherwise nothing changes.
    pub(crate) fn reclaim_failed(&mut self, before: Option<Tables>) {
        let Some(before) = before else { return };
        let Some(t) = self.last_thunk.take() else { return };
        if t.idx as usize != before.funcs
            || t.after.funcs != before.funcs + 1
            || t.after != self.tables()
            || self.ctx_depth != 0
        {
            return;
        }
        // The thunk's entry was emitted over the padding of the unit
        // before it (`kbc::unpad`): restore that padding.
        let window = crate::kbc::WINDOW - 1;
        if before.padded != 0 && before.padded == before.code {
            self.code.truncate(before.code - window);
            crate::kbc::pad(&mut self.code, &mut self.padded);
        } else {
            self.code.truncate(before.code);
            self.padded = before.padded;
        }
        debug_assert_eq!((self.code.len(), self.padded), (before.code, before.padded));
        self.sites.truncate(before.sites);
        self.step_locs.truncate(before.step_locs);
        self.origins.truncate(before.origins);
        self.traps.truncate(before.traps);
        self.funcs.truncate(before.funcs);
        self.meta.sites.truncate(before.meta_sites);
        self.ctor_steps.remove(&t.idx);
        self.exc.forget_func(t.idx);
        self.thunks.remove(&t.key);
    }

    /// Snapshots expression-keyed cache extents before evaluating a scratch
    /// constraint expression ([`Self::forget_expr_range`]; WP-5207).
    pub fn expr_mark(&mut self) -> OvenExprMark {
        OvenExprMark {
            tables: self.trial_mark(),
            thunks_len: self.thunks.len(),
            thunks_at_len: self.thunks_at.len(),
            lit_exprs_len: self.lit_exprs.len(),
            volatile_exprs_len: self.volatile_exprs.len(),
        }
    }

    /// Evicts any cached thunks, literal objects, or volatile markers keyed by
    /// rolled-back expression ids in `first_raw..=last_raw` (and reclaims the
    /// scratch thunk's bytecode when it was the sole unit compiled; WP-5207).
    pub fn forget_expr_range(&mut self, mark: Option<OvenExprMark>, first_raw: u32, last_raw: u32) {
        let in_range = |e: ExprId| e.index() >= first_raw && e.index() <= last_raw;
        if self.last_thunk.is_some_and(|t| in_range(t.key.0)) {
            if let Some(m) = mark {
                self.reclaim_failed(m.tables);
            }
            if self.last_thunk.is_some_and(|t| in_range(t.key.0)) {
                self.last_thunk = None;
            }
        }
        if mark.map_or(!self.volatile_exprs.is_empty(), |m| {
            self.volatile_exprs.len() != m.volatile_exprs_len
        }) {
            for raw in first_raw..=last_raw {
                self.volatile_exprs.remove(&ExprId::new(raw));
            }
        }
        if mark.map_or(!self.lit_exprs.is_empty(), |m| self.lit_exprs.len() != m.lit_exprs_len) {
            for raw in first_raw..=last_raw {
                self.lit_exprs.remove(&ExprId::new(raw));
            }
        }
        if mark.map_or(!self.thunks.is_empty(), |m| self.thunks.len() != m.thunks_len) {
            for raw in first_raw..=last_raw {
                let e = ExprId::new(raw);
                self.thunks.remove(&(e, None, false));
                self.thunks.remove(&(e, None, true));
            }
            if mark.map_or(!self.thunks.is_empty(), |m| self.thunks.len() != m.thunks_len) {
                self.thunks.retain(|&(e, _, _), _| !in_range(e));
            }
        }
        if mark.map_or(!self.thunks_at.is_empty(), |m| self.thunks_at.len() != m.thunks_at_len) {
            self.thunks_at.retain(|&(e, at, _), _| !in_range(e) && !in_range(at));
        }
    }
}
