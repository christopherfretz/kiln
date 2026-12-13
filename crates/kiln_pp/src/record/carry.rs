//! Stage 4 of the preprocessing record (spec/pp.md "Preprocessing
//! record", WP-2113): its carriage in a PCH snapshot, and what an import
//! adds to it (the definitions a header unit exports, the module images).
//!
//! The record is not one of the preprocessor's snapshot fields: the
//! driver writes it after every root ([`Preprocessor::snap_put_record`]),
//! in the same stream, so its definitions are the macro table's own
//! `Arc`s, and only when the producer recorded; with recording off the
//! snapshot has no byte of it. The consumer reads it before it enters its
//! main file ([`Preprocessor::snap_restore_record`]) and goes on recording
//! into it.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use kiln_snap::{Reader, SnapError, Writer};
use kiln_source::{FileId, Loc, SourceManager};

use super::{
    DefEnd, DefIx, IX_MASK, ImageUnit, IncKind, IncOutcome, NONE, PpRecord, Provenance,
    RecordFlags, RestoredWhy, ScopeNeutrality, SkippedIncOperandKind, SkippedIncResolution,
    SkippedMacroKind, ptr,
};
use crate::Preprocessor;
use crate::macros::MacroDef;
use crate::options::PpRecordScope;

/// What a snapshot restore did with the preprocessing record
/// ([`Preprocessor::snap_restore_record`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordCarry {
    /// The prefix's record was restored: this translation unit's record
    /// goes on from it, as if the prefix had been read here, fate logs
    /// included (WP-5043): a carried `Full` record is complete. (When the PCH
    /// carried a [`PpRecordScope::Full`] record and the consumer asked for
    /// [`PpRecordScope::Structure`], the restored record is narrowed to
    /// `Structure` and stays complete.)
    Restored,
    /// Recording is on but the snapshot carries no record (the PCH was
    /// built with recording off): the prefix is not recorded, and the
    /// record is [`RecordFlags::RESTORED`] ([`RestoredWhy::NOT_CARRIED`]).
    NotCarried,
    /// Recording is on in [`PpRecordScope::Full`] scope, but the snapshot
    /// carries a [`PpRecordScope::Structure`] record (which lacks the
    /// prefix's macro tables): the prefix is not restored into the full
    /// record, and the record stays [`RecordFlags::RESTORED`]
    /// ([`RestoredWhy::STRUCTURE_PREFIX`]).
    NarrowerScope,
    /// Recording is off: the snapshot's record, if any, was skipped.
    Off,
}

record_methods! {
    /// `exported` (a header unit's definition as its importers see it,
    /// after the preprocessor-state record's round trip) is `recorded`,
    /// the definition the record saw made in the unit: expansions, reads
    /// and `#undef`s of it in the importer name the unit's row.
    pub(crate) fn alias(&mut self, exported: &Arc<MacroDef>, recorded: &Arc<MacroDef>) {
        debug_assert!(self.is_full(), "alias called on a Structure record");
        if !self.is_full() || Arc::ptr_eq(exported, recorded) || self.knows(exported) {
            return;
        }
        let Some(&d) = self.by_ptr.get(&ptr(recorded)) else { return };
        self.by_ptr.insert(ptr(exported), d);
        self.aliases.push((Arc::clone(exported), d));
    }

    /// Drops the macro and stage-3 tables of a restored `Full` record so it
    /// serves a [`PpRecordScope::Structure`] consumer with no retained macro
    /// memory.
    fn narrow_to_structure(&mut self) {
        self.scope = PpRecordScope::Structure;
        self.defs = Vec::new();
        self.exps = Vec::new();
        self.args = Vec::new();
        self.arg_toks = Vec::new();
        self.params = Vec::new();
        self.entries = Vec::new();
        self.undefs = Vec::new();
        self.skipped_macros = Vec::new();
        self.by_ptr = kiln_source::fx::FxHashMap::default();
        self.aliases = Vec::new();
        self.pending_params = Vec::new();
        self.pending_end = Loc::INVALID;
        for x in &mut self.incs {
            x.name_exp = NONE;
            x.provenance = Provenance::EMPTY;
            if let IncOutcome::SkippedGuard { def } = &mut x.outcome {
                *def = None;
            }
        }
        self.s3.narrow_to_structure();
        self.fates = super::fates::FateLog::default();
        self.counter_at = Vec::new();
        self.dir_bytes = Vec::new();
        self.written.reset();
        self.arg_pos.take();
    }

    /// The unit of module `module`, imported at `at`, was built from its
    /// declaration image, whose locations are in `files`.
    pub(crate) fn image(&mut self, module: &str, at: Loc, files: &[FileId]) {
        self.set_flag(RecordFlags::IMPORTED);
        let image = self.images.len();
        self.image_by_file.extend(files.iter().map(|&file| (file, image)));
        self.images.push(ImageUnit { module: module.into(), at, files: files.into() });
    }

    /// The pointer, image file and `push_macro` indexes of a decoded record.
    fn rebuild_indexes(&mut self) {
        self.by_ptr.clear();
        for (i, d) in self.defs.iter().enumerate() {
            self.by_ptr.insert(ptr(&d.def), DefIx(i as u32));
        }
        for (a, d) in &self.aliases {
            self.by_ptr.insert(ptr(a), *d);
        }
        self.s3.rebuild_push_stacks();
        self.image_by_file.clear();
        for (i, image) in self.images.iter().enumerate() {
            self.image_by_file.extend(image.files.iter().map(|&file| (file, i)));
        }
        self.reset_scope_indexes();
    }

    /// The named causes match `RESTORED` (WP-5043), and the carried fate
    /// logs hold against the restored source manager (`FateLog::check`).
    fn check_restored_and_fates(&self, sm: &SourceManager) -> Result<(), &'static str> {
        let why = self.why();
        if !why.known() || why.is_empty() == self.flags.get().contains(RecordFlags::RESTORED) {
            return Err("the restored causes mismatch the RESTORED flag");
        }
        self.fates.check(self.exps.len(), sm)
    }

    fn check_structure_empty(&self) -> Result<(), &'static str> {
        if self.scope == PpRecordScope::Structure
            && (!self.defs.is_empty()
                || !self.exps.is_empty()
                || !self.args.is_empty()
                || !self.arg_toks.is_empty()
                || !self.params.is_empty()
                || !self.entries.is_empty()
                || !self.undefs.is_empty()
                || !self.skipped_macros.is_empty()
                || !self.aliases.is_empty()
                || !self.dir_bytes.is_empty()
                || !self.counter_at.is_empty()
                || !self.fates.is_empty()
                || self.incs.iter().any(|x| !x.provenance.is_empty())
                || !self.s3.is_structure_clean())
        {
            return Err("a structure-scoped record carries macro tables");
        }
        Ok(())
    }

    fn check_inclusions(&self, file: &dyn Fn(FileId) -> bool) -> Result<(), &'static str> {
        if self.dir_bytes.iter().any(|&(lo, hi)| !lo.is_file() || !hi.is_file() || lo > hi) {
            return Err("directive bytes not a file range");
        }
        if self.counter_at.iter().any(|l| !l.is_file())
            || self.counter_at.windows(2).any(|w| w[0] >= w[1])
        {
            return Err("__COUNTER__ locations not sorted file locations");
        }
        let (nd, ne, nc, ni) =
            (self.defs.len(), self.exps.len(), self.conds.len(), self.incs.len());
        let opt = |v: u32, n: usize| v == NONE || (v as usize) < n;
        for i in &self.incs {
            let guard = match (self.scope, i.outcome) {
                (PpRecordScope::Full, IncOutcome::SkippedGuard { def: Some(def) }) => {
                    def.index() >= nd
                }
                (PpRecordScope::Full, IncOutcome::SkippedGuard { def: None })
                | (PpRecordScope::Structure, IncOutcome::SkippedGuard { def: Some(_) }) => true,
                _ => false,
            };
            if guard
                || !opt(i.name_exp, ne)
                || !opt(i.parent, ni)
                || !i.provenance.is_valid()
                || i.file.is_some_and(|f| !file(f))
            {
                return Err("an inclusion row out of range");
            }
        }
        for s in &self.skipped_inclusions {
            let kind_ok = matches!(
                s.kind,
                IncKind::Include | IncKind::IncludeNext | IncKind::Import | IncKind::Embed
            );
            let res_ok = match s.resolution {
                SkippedIncResolution::Found(f) => file(f),
                SkippedIncResolution::NotFound | SkippedIncResolution::Unresolved => true,
            };
            let guard_ok = !s.guarded_by_has_include
                || (s.operand_kind == SkippedIncOperandKind::HeaderName
                    && matches!(s.kind, IncKind::Include | IncKind::IncludeNext));
            if !kind_ok || !opt(s.cond, nc) || !opt(s.parent, ni) || !res_ok || !guard_ok {
                return Err("a skipped inclusion row out of range");
            }
        }
        Ok(())
    }

    fn check_conds(&self) -> Result<(), &'static str> {
        let nc = self.conds.len();
        let masked = |v: u32| v & IX_MASK == IX_MASK || ((v & IX_MASK) as usize) < nc;
        for c in &self.conds {
            if !masked(c.opener) || !masked(c.next) {
                return Err("a conditional's links out of range");
            }
        }
        if self.cond_scope_non_neutral.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err("the conditional scope-neutrality table is not strictly sorted");
        }
        for &(c, n) in &self.cond_scope_non_neutral {
            if (c as usize) >= nc
                || n == ScopeNeutrality::Neutral
                || !self.conds[c as usize].is_skipped_arm()
            {
                return Err("a conditional scope-neutrality row is invalid or out of range");
            }
        }
        for m in &self.cond_scope_macros {
            if m.name.is_empty()
                || m.chain.index() >= nc
                || m.arm.index() >= nc
                || !self.conds[m.chain.index()].kind().is_opener()
            {
                return Err("a conditional scope-macro row is invalid or out of range");
            }
        }
        for h in &self.scope_macro_hazards {
            if !h.use_loc.is_file()
                || h.chain.index() >= nc
                || h.arm.index() >= nc
                || !self.conds[h.chain.index()].kind().is_opener()
            {
                return Err("a scope-macro hazard row is invalid or out of range");
            }
        }
        Ok(())
    }

    /// The invariants the record's readers rely on without a check, for a
    /// decoded record: every index in range, every sorted table sorted,
    /// every start within its table and in order. `file` and `sym` say
    /// whether a file id is allocated and a symbol interned; `def` checks a
    /// definition the macro table does not hold. The named causes and the
    /// fate logs are [`Self::check_restored_and_fates`]'s.
    fn check(
        &self,
        file: &dyn Fn(FileId) -> bool,
        sym: &dyn Fn(kiln_lex::Symbol) -> bool,
        def: &dyn Fn(&MacroDef) -> bool,
    ) -> Result<(), &'static str> {
        let (nd, ne, nc, ni, nl) = (
            self.defs.len(),
            self.exps.len(),
            self.conds.len(),
            self.incs.len(),
            self.line_directives.len(),
        );
        let below = |v: u32, n: usize| (v as usize) < n;
        let masked = |v: u32, n: usize| v & IX_MASK == IX_MASK || below(v & IX_MASK, n);
        if ne >= IX_MASK as usize
            || nc >= IX_MASK as usize
            || ni >= IX_MASK as usize
            || nl >= IX_MASK as usize
            || self.skipped_inclusions.len() >= IX_MASK as usize
            || self.skipped_macros.len() >= IX_MASK as usize
        {
            return Err("a table past its index space");
        }
        self.check_structure_empty()?;
        if self.scope == PpRecordScope::Full && self.s3.cond_prov.len() != nc {
            return Err("the conditional provenance table length mismatches conds");
        }
        let mut params = 0usize;
        for d in &self.defs {
            if !def(&d.def) || !d.provenance.is_valid() {
                return Err("a recorded definition is inconsistent");
            }
            let p = d.params as usize;
            let n = d.def.params.len();
            if p != params || p + n > self.params.len() {
                return Err("a definition's parameters out of range");
            }
            params = p + n;
            if matches!(d.ended, DefEnd::Replaced(r) if r.index() >= nd) {
                return Err("a definition replaced by one out of range");
            }
        }
        if self.aliases.iter().any(|(a, d)| d.index() >= nd || !def(a)) {
            return Err("an alias out of range");
        }
        let mut args = 0usize;
        for (e, x) in self.exps.iter().enumerate() {
            let parent = x.parent & IX_MASK;
            if x.def.index() >= nd || (parent != IX_MASK && parent as usize >= e) {
                return Err("an expansion's definition or parent out of range");
            }
            let a = x.args as usize;
            if a < args || a > self.args.len() {
                return Err("an expansion's arguments out of order");
            }
            args = a;
        }
        let mut toks = 0usize;
        for a in &self.args {
            let t = a.tok_start as usize;
            if t < toks || t > self.arg_toks.len() {
                return Err("an argument's tokens out of order");
            }
            toks = t;
        }
        let sorted = |v: &[(Loc, u32)]| v.windows(2).all(|w| w[0].0 < w[1].0);
        if !sorted(&self.entries) || !self.entries.iter().all(|&(_, v)| masked(v, ne)) {
            return Err("the entry rows are not sorted or name an expansion out of range");
        }
        for u in &self.undefs {
            if !sym(u.name) || !u.provenance.is_valid() || u.ended.is_some_and(|d| d.index() >= nd)
            {
                return Err("an #undef row out of range");
            }
        }
        let opt = |v: u32, n: usize| v == NONE || (v as usize) < n;
        for sm in &self.skipped_macros {
            if sm.name.as_deref().is_some_and(str::is_empty)
                || !opt(sm.cond, nc)
                || !opt(sm.parent, ni)
                || (sm.kind == SkippedMacroKind::Undef && sm.function_like)
            {
                return Err("a skipped macro row out of range");
            }
        }
        self.check_conds()?;
        self.check_inclusions(file)?;
        let res_sorted = self.resources.windows(2).all(|w| w[0].0 < w[1].0);
        if !res_sorted || !self.resources.iter().all(|r| below(r.0, ni)) {
            return Err("the resources are not sorted or out of range");
        }
        let bases_sorted = self.inc_bases.windows(2).all(|w| w[0].0 <= w[1].0);
        if !bases_sorted || !self.inc_bases.iter().all(|&(_, i)| below(i, ni)) {
            return Err("the instance index is not sorted or out of range");
        }
        let files = self
            .main_file
            .iter()
            .chain(self.prefix_main_files.iter())
            .chain(self.predef_tail.iter().map(|t| &t.0));
        let image_files = self.images.iter().flat_map(|m| m.files.iter());
        if !files.chain(image_files).all(|&f| file(f)) || !sym(self.va_opt) {
            return Err("a file id or symbol of the record is not allocated");
        }
        self.s3.check(nd, ne, nc, ni, nl, sym, file)
    }
}

impl Preprocessor<'_, '_> {
    /// Writes the preprocessing record for a snapshot (spec/pp.md
    /// "Preprocessing record", stage 4), after every root of the
    /// snapshot and in the same stream; nothing when recording is off.
    pub fn snap_put_record(&self, w: &mut Writer) {
        if let Some(r) = self.record.as_deref() {
            w.put(r);
        }
    }

    /// Reads what [`Self::snap_put_record`] wrote: the rest of `r`, after
    /// every root has been restored and before the main file is entered
    /// ([`Self::enter_next_main_file`]). With recording on, the prefix's
    /// record replaces the fresh one, with its fate logs; when the snapshot
    /// has none the record stays [`RecordFlags::RESTORED`]. With recording
    /// off the bytes are skipped.
    ///
    /// # Errors
    /// A corrupt record ([`SnapError`], never a panic), or a main file
    /// already entered (`ErrorKind::Invalid`).
    pub fn snap_restore_record(&mut self, r: &mut Reader<'_>) -> Result<RecordCarry, SnapError> {
        if !self.frames.is_empty() {
            return Err(r.invalid::<PpRecord>("the main file is entered"));
        }
        let Some(fresh) = self.record.as_deref() else {
            // In pieces: a streaming reader holds what one read asks for.
            while r.remaining() > 0 {
                r.skip(r.remaining().min(1 << 16))?;
            }
            return Ok(RecordCarry::Off);
        };
        let want_scope = fresh.scope;
        if r.remaining() == 0 {
            fresh.set_restored(RestoredWhy::NOT_CARRIED);
            return Ok(RecordCarry::NotCarried);
        }
        let mut rec: PpRecord = r.get().map_err(|e| e.within("PpRecord"))?;
        let nsym = self.interner.len();
        let nfile = self.sm.file_count();
        let file = |f: FileId| f.index() < nfile;
        let sym = |s: kiln_lex::Symbol| (s.index() as usize) < nsym;
        let def = |m: &MacroDef| self.def_consistent(m);
        if let Err(why) =
            rec.check(&file, &sym, &def).and_then(|()| rec.check_restored_and_fates(self.sm))
        {
            return Err(r.invalid::<PpRecord>(why));
        }
        match (rec.scope, want_scope) {
            (PpRecordScope::Structure, PpRecordScope::Full) => {
                if let Some(fresh) = self.record.as_deref() {
                    // Carried, but narrower: not `not-carried` (set
                    // pending this read, `Preprocessor::snap_restore`).
                    fresh.restored_why.fetch_and(!RestoredWhy::NOT_CARRIED.0, Ordering::Relaxed);
                    fresh.set_restored(RestoredWhy::STRUCTURE_PREFIX);
                }
                return Ok(RecordCarry::NarrowerScope);
            }
            (PpRecordScope::Full, PpRecordScope::Structure) => {
                rec.narrow_to_structure();
            }
            (PpRecordScope::Full, PpRecordScope::Full)
            | (PpRecordScope::Structure, PpRecordScope::Structure) => {}
        }
        // The prefix's fate logs came with it (WP-5043): its runs were
        // received when the PCH was built.
        rec.fates.restored_from_snapshot();
        rec.rebuild_indexes();
        rec.restore_shadow(self.record.as_deref_mut().and_then(|r| r.shadow.take()));
        self.record = Some(Box::new(rec));
        self.rehydrate_cond_scope_macros();
        Ok(RecordCarry::Restored)
    }
}
