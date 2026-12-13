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

/// Transient Class J rollback state for composite-key [`Oven`] tables
/// (`thunks`, `thunks_at`, `frame.stubs`; never serialized; WP-5207).
#[derive(Debug, Default)]
pub(crate) struct OvenScratchRollback {
    pub(crate) depth: u32,
    pub(crate) floor: Option<u32>,
    pub(crate) thunks_journal: Vec<(ExprId, Option<DeclId>, bool)>,
    pub(crate) thunks_at_journal: Vec<(ExprId, ExprId, bool)>,
    pub(crate) frame_stubs_journal: Vec<(ExprId, crate::frame::FrameHow)>,
}

impl OvenScratchRollback {
    pub(crate) fn clear(&mut self) {
        self.depth = 0;
        self.floor = None;
        self.thunks_journal.clear();
        self.thunks_at_journal.clear();
        self.frame_stubs_journal.clear();
    }
}

/// Evicts journaled keys matching `evict_if` from `journal[start..]` in
/// `O(journal.len() - start)` time, compacting surviving entries in place.
fn evict_journal<K: Copy>(journal: &mut Vec<K>, start: usize, mut evict_if: impl FnMut(K) -> bool) {
    let start = start.min(journal.len());
    let mut write = start;
    for read in start..journal.len() {
        let key = journal[read];
        if !evict_if(key) {
            journal[write] = key;
            write += 1;
        }
    }
    journal.truncate(write);
}

/// Snapshot of [`Oven`] expression-keyed cache extents for scratch expression
/// rollback ([`Oven::forget_expr_range`]; WP-5207).
#[derive(Debug)]
pub struct OvenExprMark {
    tables: Option<Tables>,
    thunks_journal_len: usize,
    thunks_at_journal_len: usize,
    frame_stubs_journal_len: usize,
    lit_exprs_len: usize,
    volatile_exprs_len: usize,
    srcloc_root: Option<ExprId>,
    label_diffs_len: usize,
    subst_binds_len: usize,
    virt_labels_len: usize,
    sites_len: usize,
    origins_len: usize,
    meta_sites_len: usize,
    globals_len: usize,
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

    /// Opens a scratch-expression window and snapshots cache extents for
    /// [`Self::forget_expr_range`] (WP-5207). Every call must be paired with
    /// [`Self::exit_scratch`].
    pub fn enter_scratch(&mut self, expr_limit: u32) -> OvenExprMark {
        if self.scratch_rollback.depth == 0 {
            self.scratch_rollback.floor = Some(expr_limit);
        }
        self.scratch_rollback.depth += 1;
        OvenExprMark {
            tables: self.trial_mark(),
            thunks_journal_len: self.scratch_rollback.thunks_journal.len(),
            thunks_at_journal_len: self.scratch_rollback.thunks_at_journal.len(),
            frame_stubs_journal_len: self.scratch_rollback.frame_stubs_journal.len(),
            lit_exprs_len: self.lit_exprs.len(),
            volatile_exprs_len: self.volatile_exprs.len(),
            srcloc_root: self.srcloc_root,
            label_diffs_len: self.label_diffs.len(),
            subst_binds_len: self.subst_binds.len(),
            virt_labels_len: self.virt.labels_len(),
            sites_len: self.sites.len(),
            origins_len: self.origins.len(),
            meta_sites_len: self.meta.sites.len(),
            globals_len: self.globals.len(),
        }
    }

    /// Closes a scratch-expression window opened by [`Self::enter_scratch`],
    /// clearing the Class J journals when the outermost window closes
    /// (WP-5207).
    pub fn exit_scratch(&mut self) {
        debug_assert!(self.scratch_rollback.depth > 0);
        self.scratch_rollback.depth = self.scratch_rollback.depth.saturating_sub(1);
        if self.scratch_rollback.depth == 0 {
            self.scratch_rollback.clear();
        }
    }

    /// True if rolling back expressions above `expr_limit` cannot dangle any
    /// persistent Oven state recorded since `mark` (WP-5207).
    pub fn can_rollback_exprs(&self, mark: Option<&OvenExprMark>, expr_limit: u32) -> bool {
        let Some(m) = mark else { return false };
        if self.srcloc_root != m.srcloc_root
            || self.srcloc_root.is_some_and(|e| e.index() > expr_limit)
            || self.label_diffs.len() != m.label_diffs_len
            || self.subst_binds.len() != m.subst_binds_len
            || self.virt.labels_len() != m.virt_labels_len
            || self.meta.sites.len() != m.meta_sites_len
        {
            return false;
        }
        for g in &self.globals[m.globals_len..] {
            if let crate::compile::GKind::Str(_, _, Some(e)) = g.kind
                && e.index() > expr_limit
            {
                return false;
            }
        }
        true
    }

    /// Evicts any cached thunks, literal objects, frame stubs, volatile
    /// markers, or dead site/origin annotations keyed by rolled-back
    /// expression ids in `first_raw..=last_raw` using O(window) Class J
    /// journals and per-id removals (and reclaims the scratch thunk's bytecode
    /// when it was the sole unit compiled; WP-5207).
    #[allow(clippy::needless_pass_by_value, reason = "consumes one-shot non-Copy rollback mark")]
    pub fn forget_expr_range(&mut self, mark: OvenExprMark, first_raw: u32, last_raw: u32) {
        let in_range = |e: ExprId| e.index() >= first_raw && e.index() <= last_raw;
        if self.last_thunk.is_some_and(|t| in_range(t.key.0)) {
            self.reclaim_failed(mark.tables);
            if self.last_thunk.is_some_and(|t| in_range(t.key.0)) {
                self.last_thunk = None;
            }
        }
        if self.volatile_exprs.len() != mark.volatile_exprs_len {
            for raw in first_raw..=last_raw {
                self.volatile_exprs.remove(&ExprId::new(raw));
            }
        }
        if self.lit_exprs.len() != mark.lit_exprs_len {
            for raw in first_raw..=last_raw {
                self.lit_exprs.remove(&ExprId::new(raw));
            }
        }
        // Class J eviction: walk only the journal tails since `mark`, keeping
        // any entry whose ids are outside `first_raw..=last_raw` (e.g. still
        // live in an enclosing scratch window).
        evict_journal(&mut self.scratch_rollback.thunks_journal, mark.thunks_journal_len, |key| {
            let dead = in_range(key.0);
            if dead {
                self.thunks.remove(&key);
            }
            dead
        });
        evict_journal(
            &mut self.scratch_rollback.thunks_at_journal,
            mark.thunks_at_journal_len,
            |key| {
                let dead = in_range(key.0) || in_range(key.1);
                if dead {
                    self.thunks_at.remove(&key);
                }
                dead
            },
        );
        evict_journal(
            &mut self.scratch_rollback.frame_stubs_journal,
            mark.frame_stubs_journal_len,
            |key| {
                let dead = in_range(key.0);
                if dead {
                    self.frame.remove_stub(&key);
                }
                dead
            },
        );
        let s_start = mark.sites_len.min(self.sites.len());
        for s in &mut self.sites[s_start..] {
            if s.e.is_some_and(in_range) {
                s.e = None;
            }
        }
        let o_start = mark.origins_len.min(self.origins.len());
        for o in &mut self.origins[o_start..] {
            match *o {
                crate::mem::Origin::Temp(e)
                | crate::mem::Origin::Heap(e, _)
                | crate::mem::Origin::Label(e)
                    if in_range(e) =>
                {
                    *o = crate::mem::Origin::None;
                }
                crate::mem::Origin::Str(s, Some(e)) if in_range(e) => {
                    *o = crate::mem::Origin::Str(s, None);
                }
                _ => {}
            }
        }
    }

    /// Asserts no [`Oven`] table retains a rolled-back [`ExprId`] above
    /// `limit` (WP-5207). Exhaustive over every `Oven` field.
    #[cfg(debug_assertions)]
    #[allow(clippy::too_many_lines, reason = "exhaustive field destructuring audit")]
    pub fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            budget: _,
            backtrace_limit: _,
            inlining: _,
            clang_compat: _,
            host: _,
            cxx_year: _,
            checking_next: _,
            has_unverified_vars: _,
            last_rejected: _,
            type_rej_cache: _,
            cev_warn_next: _,
            ub_check_next: _,
            inject_depth: _,
            injected: _,
            contracts_off_next: _,
            contract_violated: _,
            potential_next: _,
            plain_next: _,
            void_next: _,
            addr_next: _,
            unchecked_next: _,
            types: _,
            code: _,
            padded: _,
            sites,
            step_locs: _,
            origins,
            traps: _,
            inl: _,
            funcs: _,
            func_map: _,
            base_funcs: _,
            ctor_steps: _,
            volatile_decls: _,
            volatile_exprs,
            thunks,
            thunks_at,
            srcloc_root,
            last_thunk,
            globals,
            bound_obj: _,
            global_map: _,
            provisional: _,
            provisional_objs: _,
            fold_float_ub: _,
            addr_int: _,
            fold_leaks: _,
            fold_c_static: _,
            addr_int_disps: _,
            synth: _,
            label_diffs,
            label_diff_cells: _,
            lit_exprs,
            thawed: _,
            lets: _,
            unknowns: _,
            let_pending: _,
            msg_chars: _,
            subst_binds,
            frame,
            mem: _,
            umemo: _,
            udesig: _,
            cdtors: _,
            regs: _,
            stack: _,
            cleanups: _,
            exc: _,
            memo: _,
            stats: _,
            run: _,
            scratch: _,
            mp: _,
            virt,
            ctx_depth: _,
            inner: _,
            meta,
            refl_seen: _,
            dms: _,
            hooks: _,
            step_stop: _,
            sess: _,
            scratch_rollback,
        } = self;
        for &e in volatile_exprs {
            assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::volatile_exprs");
        }
        for &(e, _, _) in thunks.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::thunks");
        }
        for &(e, at, _) in thunks_at.keys() {
            assert!(
                e.index() <= limit && at.index() <= limit,
                "dangling ExprId ({e:?}, {at:?}) > {limit} in Oven::thunks_at"
            );
        }
        if let Some(e) = *srcloc_root {
            assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::srcloc_root");
        }
        if let Some(t) = *last_thunk {
            assert!(
                t.key.0.index() <= limit,
                "dangling ExprId {:?} > {limit} in Oven::last_thunk",
                t.key.0
            );
        }
        for &(a, b) in label_diffs {
            assert!(
                a.index() <= limit && b.index() <= limit,
                "dangling ExprId ({a:?}, {b:?}) > {limit} in Oven::label_diffs"
            );
        }
        for &e in lit_exprs.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::lit_exprs");
        }
        for &(_, e) in subst_binds {
            assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::subst_binds");
        }
        for s in sites {
            if let Some(e) = s.e {
                assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::sites");
            }
        }
        for o in origins {
            match *o {
                crate::mem::Origin::Temp(e)
                | crate::mem::Origin::Heap(e, _)
                | crate::mem::Origin::Label(e)
                | crate::mem::Origin::Str(_, Some(e)) => {
                    assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::origins");
                }
                _ => {}
            }
        }
        for g in globals {
            if let crate::compile::GKind::Str(_, _, Some(e)) = g.kind {
                assert!(e.index() <= limit, "dangling ExprId {e:?} > {limit} in Oven::globals");
            }
        }
        for m in &meta.sites {
            assert!(
                m.e.index() <= limit,
                "dangling ExprId {:?} > {limit} in Oven::meta.sites",
                m.e
            );
        }
        frame.assert_no_dangling_expr_ids(limit);
        virt.assert_no_dangling_expr_ids(limit);
        for &(e, _, _) in &scratch_rollback.thunks_journal {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in Oven::scratch_rollback.thunks_journal"
            );
        }
        for &(e, at, _) in &scratch_rollback.thunks_at_journal {
            assert!(
                e.index() <= limit && at.index() <= limit,
                "dangling ExprId ({e:?}, {at:?}) > {limit} in Oven::scratch_rollback.thunks_at_journal"
            );
        }
        for &(e, _) in &scratch_rollback.frame_stubs_journal {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in Oven::scratch_rollback.frame_stubs_journal"
            );
        }
    }
}
