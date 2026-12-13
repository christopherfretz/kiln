//! Macro invocation ([cpp.replace]): argument collection ([cpp.invoke]),
//! substitution ([cpp.subst]), `#` ([cpp.stringize]), `##`
//! ([cpp.concat]), `__VA_OPT__` ([cpp.subst]/3, P1042R1) and the builtin
//! macros ([cpp.predefined]). A port of clang's `TokenLexer`,
//! `MacroArgs` and `PPMacroExpansion`.

use std::sync::Arc;

use kiln_diag::{Diag, DiagId};
use kiln_lex::{Encoding, Lexer, Punct, Symbol, TokFlags, TokKind, Token};
use kiln_source::{ExpansionKind, Loc, Span};

use crate::builtin::{Builtin, TargetQuery};
use crate::macros::{Flag, MacroDef};
use crate::preprocessor::{Def, Frame, MacroFrame, Preprocessor, eof_tok};
use crate::record::{EntryKind, ExpFlags, RecordFlags};
use crate::tok::{PpFlags, PpTok};

/// Spare `bounds` and `pre` vectors of an [`Args`], kept for reuse.
pub(crate) type ArgVecs = (Vec<usize>, Vec<Option<Vec<PpTok>>>);

/// The actual arguments of one invocation (clang `MacroArgs`).
pub(crate) struct Args {
    /// All argument tokens; each argument ends with an `Eof`.
    pub(crate) toks: Vec<PpTok>,
    /// Start index of each argument, plus one past the end.
    pub(crate) bounds: Vec<usize>,
    /// Pre-expanded arguments (with their terminating `Eof`), by index.
    pub(crate) pre: Vec<Option<Vec<PpTok>>>,
    /// The variadic argument was omitted entirely (`F(a)` for
    /// `F(x, ...)`).
    pub(crate) elided: bool,
    /// Cached `invokedWithVariadicArgument`.
    pub(crate) va_nonempty: Option<bool>,
    /// Error recovery regrouped the arguments ([`Preprocessor::regroup_too_many`]).
    pub(crate) regrouped: bool,
    /// The preprocessing record's index of this invocation (`u32::MAX`:
    /// not recording).
    pub(crate) rec: u32,
    /// The invocation's `(` (spec/pp.md "Fates").
    pub(crate) lparen: Loc,
}

impl Args {
    /// The unexpanded tokens of argument `i` (without the `Eof`).
    pub(crate) fn raw(&self, i: usize) -> &[PpTok] {
        &self.toks[self.bounds[i]..self.bounds[i + 1] - 1]
    }

    /// The `Eof` ending argument `i`.
    fn eof(&self, i: usize) -> PpTok {
        self.toks[self.bounds[i + 1] - 1]
    }
}

/// Is `t` the `__VA_OPT__` identifier?
fn is_va_opt(t: &PpTok, va_opt: Symbol) -> bool {
    t.ident() == Some(va_opt)
}

/// Whether `[cpp.stringize]/2` emits a single space before token `k` (`t`):
/// white space before the first token is deleted; any leading white space or
/// newline before a later token becomes a single space.
fn stringize_space_before(k: usize, t: &PpTok) -> bool {
    k > 0 && (t.has(TokFlags::LEADING_SPACE) || t.has(TokFlags::START_OF_LINE))
}

/// Where the tokens being pasted live (the expansion being built).
pub(crate) struct PasteCx {
    pub(crate) exp_base: Option<Loc>,
    pub(crate) exp: Span,
    pub(crate) name_span: Span,
}

/// clang `VAOptExpansionContext`.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct VaOpt {
    /// Unmatched `(` of the `__VA_OPT__` (empty: not in one).
    parens: u32,
    /// Location of the `__VA_OPT__` token (mapped).
    loc: Option<Loc>,
    prior: usize,
    stringify: bool,
    charify: bool,
    ls_for_stringified: bool,
    begins_placeholder: bool,
    ends_placeholder: bool,
}

impl VaOpt {
    fn in_va_opt(&self) -> bool {
        self.parens > 0
    }
    fn reset(&mut self) {
        *self = VaOpt::default();
    }
    /// A `)`: returns true if it closes the `__VA_OPT__`.
    fn saw_closing_paren(&mut self) -> bool {
        if self.parens > 0 {
            self.parens -= 1;
            return self.parens == 0;
        }
        false
    }
    fn placeholder_before_rparen(&mut self) {
        if self.parens == 1 {
            self.ends_placeholder = true;
        }
    }
}

impl Preprocessor<'_, '_> {
    /// `SourceManager::add_expansion`, tolerating invalid inputs (falls
    /// back to the spelling location).
    pub(crate) fn add_exp(
        &mut self,
        spelling: Loc,
        len: u32,
        exp: Span,
        kind: ExpansionKind,
    ) -> Loc {
        if !spelling.is_valid() {
            return spelling;
        }
        let exp = if exp.is_valid() { exp } else { Span::new(spelling, spelling) };
        // The arms differ only inside `profile::count!`, which expands to nothing
        // without the `profile` feature (clippy 1.95 then sees them as identical).
        #[allow(clippy::match_same_arms)]
        match kind {
            ExpansionKind::Macro { .. } => crate::profile::count!(exp_macro),
            ExpansionKind::MacroArg => crate::profile::count!(exp_macro_arg),
            ExpansionKind::Embed => {}
        }
        let kind = match kind {
            ExpansionKind::Macro { name } if !name.is_valid() => ExpansionKind::Macro { name: exp },
            k => k,
        };
        self.sm.add_expansion(spelling, len, exp, kind).unwrap_or_else(|_| {
            if let Some(r) = self.record.as_deref_mut() {
                r.set_flag(RecordFlags::LOC_SPACE_EXHAUSTED);
            }
            spelling
        })
    }

    /// While recording: the Macro entry `base` (made from `spelling` by
    /// [`Self::add_exp`]) is a `kind` row of expansion `e`.
    pub(crate) fn rec_entry(&mut self, base: Loc, spelling: Loc, kind: EntryKind, e: u32) {
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
            && base != spelling
        {
            r.entry(base, kind, e);
        }
    }

    /// While recording: enters a builtin's expansion (when it makes its
    /// result).
    pub(crate) fn rec_builtin_expansion(
        &mut self,
        def: &Def,
        name: Loc,
        end: Loc,
        parent: u32,
        div: u8,
    ) -> u32 {
        let e = self.rec_expansion(def, name, end, parent, None);
        self.shadow_expansion(def.name, name, e, div);
        e
    }

    /// While recording: the expansion the next name token belongs to (the
    /// top frame's).
    fn rec_parent(&self) -> u32 {
        match self.frames.last() {
            Some(Frame::Macro(m)) => m.rec,
            _ => u32::MAX,
        }
    }

    /// While recording: enters the expansion of `def` named by `name`, with
    /// its arguments (spec/pp.md "Preprocessing record").
    fn rec_expansion(
        &mut self,
        def: &Def,
        name: Loc,
        end: Loc,
        parent: u32,
        args: Option<&mut Args>,
    ) -> u32 {
        let mut flags = 0u8;
        if self.in_directive {
            flags |= ExpFlags::IN_DIRECTIVE.bits();
        }
        if let Some(a) = &args {
            if a.elided {
                flags |= ExpFlags::VA_ELIDED.bits();
            }
            if a.regrouped {
                flags |= ExpFlags::REGROUPED.bits();
            }
        }
        let Some(r) = self.record.as_deref_mut() else { return u32::MAX };
        let e = r.expansion(def, name, end, parent, ExpFlags::from_bits(flags));
        if let Some(a) = args {
            a.rec = e;
            if e != u32::MAX {
                let n = a.bounds.len().saturating_sub(1).saturating_sub(usize::from(a.elided));
                for i in 0..n {
                    let raw = a.raw(i);
                    let hi = raw.last().map_or(a.eof(i).tok.span.lo, |t| t.tok.span.hi);
                    r.arg(raw.iter().map(|t| t.tok.span.lo), hi);
                }
                let commas = (0..n).map(|i| a.eof(i).tok.span.lo).filter(|&l| l != end);
                r.fate_puncts(e, std::iter::once(a.lparen).chain(commas));
            }
        }
        e
    }

    /// The length of a token in bytes.
    pub(crate) fn tok_len(&self, t: &Token) -> u32 {
        self.loc_diff(t.span.lo, t.span.hi).unwrap_or(0)
    }

    /// Defines the builtin macros (clang `RegisterBuiltinMacros`).
    pub(crate) fn define_builtins(&mut self) {
        let c = self.opts.c.is_some();
        for &(n, b) in Builtin::ALL {
            // clang registers `__has_cpp_attribute` in C++ only and
            // `__has_c_attribute` in C only (spec/pp.md "Feature queries in C").
            if (b == Builtin::HasCppAttribute && c) || (b == Builtin::HasCAttribute && !c) {
                continue;
            }
            let name = self.interner.intern(n);
            let def = MacroDef {
                name,
                name_span: Span::INVALID,
                params: Box::new([]),
                function_like: false,
                variadic: false,
                named_variadic: false,
                body: Box::new([]),
                rel: Box::new([]),
                def_start: Loc::INVALID,
                def_len: 0,
                builtin: Some(b),
                enabled: Flag::new(true),
                used: Flag::new(false),
                allow_redef: Flag::new(false),
            };
            let def = Arc::new(def);
            self.record_macro_event(name, Some(&def), Loc::INVALID);
            self.macros.map.insert(name, def);
        }
    }

    /// Emits `pp_disabled_macro_expansion` if enabled.
    fn diag_disabled(&self, span: Span) {
        if self.enabled(DiagId::pp_disabled_macro_expansion) {
            self.emit(Diag::new(DiagId::pp_disabled_macro_expansion, span));
        }
    }

    /// `note: macro 'X' defined here`, if the definition has a location.
    fn note_macro(&self, d: Diag, def: &MacroDef) -> Diag {
        if def.name_span.is_valid() {
            let n = Diag::new(DiagId::note_macro_here, def.name_span)
                .arg(self.interner.as_str(def.name));
            d.with_note(n)
        } else {
            d
        }
    }

    /// An identifier naming a defined macro was lexed (clang
    /// `HandleIdentifier` + `HandleMacroExpandedIdentifier`). Returns the
    /// token to return, or `None` to lex again (an expansion was entered).
    pub(crate) fn handle_identifier(&mut self, mut t: PpTok) -> Option<PpTok> {
        let s = t.ident()?;
        crate::profile::count!(macro_lookup);
        let def: Def = Arc::clone(self.macros.get_rc(s)?);
        self.record_macro_use(s, t.tok.span.lo);
        self.shadow_mention(s, t.tok.span.lo);
        if t.pf.contains(PpFlags::NO_EXPAND) {
            return Some(t);
        }
        if !def.enabled.get() {
            t.pf.insert(PpFlags::NO_EXPAND);
            if self.enabled(DiagId::pp_disabled_macro_expansion)
                && (!def.function_like || self.peek_lparen())
            {
                self.diag_disabled(t.tok.span);
            }
            return Some(t);
        }
        if def.function_like && !self.peek_lparen() {
            if self.rec_scratch_depth > 0 {
                self.rec_scratch_left(t.tok.span.lo, s, Some(&def));
            }
            self.check_live_scope_macro_mention(s, t.tok.span.lo);
            return Some(t);
        }
        self.expand_macro(t, &def)
    }

    /// Clears `sym`'s bit in `bits` if present.
    #[inline]
    fn clear_sym_bit(bits: &mut [u64], sym: Symbol) {
        let idx = sym.index() as usize;
        if let Some(w) = bits.get_mut(idx / 64) {
            *w &= !(1u64 << (idx % 64));
        }
    }

    /// True if `sym`'s bit is set in `bits`.
    #[inline]
    fn sym_bit_set(bits: &[u64], sym: Symbol) -> bool {
        let idx = sym.index() as usize;
        bits.get(idx / 64).is_some_and(|&w| (w >> (idx % 64)) & 1 != 0)
    }

    /// Invalidates cached fallback scope-hazard results for `sym` (WP-5217).
    fn invalidate_tracker_cache(t: &mut crate::record::ScopeMacroTracker, sym: Symbol) {
        Self::clear_sym_bit(&mut t.checked_safe_bits, sym);
        if !t.live_macro_scope_cache.is_empty() {
            t.live_macro_scope_cache.remove(&sym);
        }
        if Self::sym_bit_set(&t.cached_dep_bits, sym) {
            t.live_macro_scope_cache.clear();
            t.cached_dep_bits.clear();
            t.checked_safe_bits.clear();
        }
    }

    /// Updates `live_hazardous_bits` / `live_hazardous_names` for a live
    /// `#define`, `#undef`, or `#pragma pop_macro` on `name`, returning whether
    /// `name`'s previous live definition was scope-hazardous (WP-5217).
    pub(crate) fn update_live_hazardous_macro(
        &mut self,
        name: Symbol,
        new: Option<&MacroDef>,
    ) -> bool {
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return false;
        };
        if t.uninterned_skipped_scope_defs != 0
            && self.interner.len() > t.synced_interner_len as usize
        {
            self.sync_uninterned_scope_macros();
        }
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return false;
        };
        let old_haz = Self::sym_bit_set(&t.live_hazardous_bits, name);
        let new_haz = new.is_some_and(|d| {
            crate::record::quick_def_is_scope_hazardous(
                d,
                self.interner,
                &t.live_hazardous_bits,
                &t.skipped_scope_def_bits,
                &mut t.macro_body_ref_bits,
            )
        });
        Self::invalidate_tracker_cache(t, name);
        let referenced = Self::sym_bit_set(&t.macro_body_ref_bits, name);
        if new_haz {
            let fn_like = new.is_some_and(|d| d.function_like);
            crate::record::set_sym_bit(&mut t.live_hazardous_bits, name);
            t.record_live_hazardous_name(self.interner.as_str(name), fn_like);
            if !old_haz && referenced {
                self.propagate_live_hazardous();
            }
        } else if old_haz {
            Self::clear_sym_bit(&mut t.live_hazardous_bits, name);
            t.remove_live_hazardous_name(self.interner.as_str(name));
            if referenced {
                self.recheck_live_hazardous();
            }
        }
        old_haz
    }

    /// Cold propagation: when a macro referenced inside another live macro's
    /// body becomes scope-hazardous, mark any transitively hazardous live
    /// macros too (WP-5217).
    #[cold]
    fn propagate_live_hazardous(&mut self) {
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return;
        };
        t.live_macro_scope_cache.clear();
        t.cached_dep_bits.clear();
        t.checked_safe_bits.clear();
        let skipped = crate::record::SkippedScopeLookup {
            sym_bits: &t.skipped_scope_def_bits,
            names: &t.skipped_scope_def_names,
        };
        let mut visiting = Vec::new();
        let mut newly_haz: Vec<(Symbol, bool)> = Vec::new();
        for (&sym, def) in &self.macros.map {
            if Self::sym_bit_set(&t.live_hazardous_bits, sym) || def.builtin.is_some() {
                continue;
            }
            if crate::record::macro_def_is_scope_hazardous(
                def,
                &self.macros,
                self.interner,
                skipped,
                &mut t.live_macro_scope_cache,
                Some(&mut t.cached_dep_bits),
                &mut visiting,
            ) {
                newly_haz.push((sym, def.function_like));
            }
        }
        for (sym, fn_like) in newly_haz {
            crate::record::set_sym_bit(&mut t.live_hazardous_bits, sym);
            t.record_live_hazardous_name(self.interner.as_str(sym), fn_like);
        }
    }

    /// Cold recheck: when a previously hazardous macro referenced by others is
    /// undef'd or redefined non-hazardous, re-verify the tiny live-hazardous
    /// set (WP-5217).
    #[cold]
    fn recheck_live_hazardous(&mut self) {
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return;
        };
        t.live_macro_scope_cache.clear();
        t.cached_dep_bits.clear();
        t.checked_safe_bits.clear();
        let names: Vec<Box<str>> = t.live_hazardous_names.keys().cloned().collect();
        let skipped = crate::record::SkippedScopeLookup {
            sym_bits: &t.skipped_scope_def_bits,
            names: &t.skipped_scope_def_names,
        };
        let mut visiting = Vec::new();
        let mut drop_list: Vec<(Symbol, Box<str>)> = Vec::new();
        for name in names {
            let Some(sym) = self.interner.get(&name) else { continue };
            let still_haz = self.macros.get(sym).is_some_and(|def| {
                crate::record::macro_def_is_scope_hazardous(
                    def,
                    &self.macros,
                    self.interner,
                    skipped,
                    &mut t.live_macro_scope_cache,
                    Some(&mut t.cached_dep_bits),
                    &mut visiting,
                )
            });
            if !still_haz {
                drop_list.push((sym, name));
            }
        }
        if !drop_list.is_empty() {
            for (sym, name) in drop_list {
                Self::clear_sym_bit(&mut t.live_hazardous_bits, sym);
                t.live_hazardous_names.remove(&name);
            }
            t.rebuild_haz_first_bytes();
        }
    }

    /// Inserts a conditional macro alteration for interned `sym` without
    /// dropping distinct `(chain, arm, kind)` entries (WP-5217).
    pub(crate) fn insert_cond_macro_sym(
        &mut self,
        sym: Symbol,
        chain: crate::record::CondIx,
        arm: crate::record::CondIx,
        kind: crate::record::CondScopeMacroKind,
        function_like: bool,
    ) {
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return;
        };
        let packed = crate::record::PackedCondMacro::new(chain, arm, kind, function_like);
        match t.cond_macro_entries.entry(sym) {
            std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().push(packed),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(crate::record::CondMacroEntries::new(packed));
            }
        }
        crate::record::set_sym_bit(&mut t.cond_macro_bits, sym);
        if kind == crate::record::CondScopeMacroKind::SkippedScopeDef {
            let was_set = Self::sym_bit_set(&t.skipped_scope_def_bits, sym);
            crate::record::set_sym_bit(&mut t.skipped_scope_def_bits, sym);
            t.record_skipped_scope_def_name(self.interner.as_str(sym), function_like);
            Self::invalidate_tracker_cache(t, sym);
            if !was_set && Self::sym_bit_set(&t.macro_body_ref_bits, sym) {
                self.propagate_live_hazardous();
            }
        }
    }

    /// Inserts a skipped-arm conditional macro alteration without interning
    /// unseen names into `self.interner` (WP-5217).
    pub(crate) fn insert_skipped_cond_macro(&mut self, entry: crate::record::CondScopeMacro) {
        if entry.name.is_empty() || self.scope_tracker.is_none() {
            return;
        }
        if let Some(sym) = self.interner.get(&entry.name) {
            self.insert_cond_macro_sym(
                sym,
                entry.chain,
                entry.arm,
                entry.kind,
                entry.function_like,
            );
            return;
        }
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return;
        };
        if entry.kind == crate::record::CondScopeMacroKind::SkippedScopeDef {
            t.record_skipped_scope_def_name(&entry.name, entry.function_like);
            t.uninterned_skipped_scope_defs = t.uninterned_skipped_scope_defs.saturating_add(1);
        }
        let packed = crate::record::PackedCondMacro::new(
            entry.chain,
            entry.arm,
            entry.kind,
            entry.function_like,
        );
        match t.uninterned_cond_macros.entry(entry.name) {
            std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().push(packed),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(crate::record::CondMacroEntries::new(packed));
            }
        }
    }

    /// Promotes any newly-interned symbols matching `uninterned_cond_macros`
    /// into `cond_macro_entries` and bitsets (WP-5217). Each symbol in
    /// `self.interner` is visited at most once across the translation unit.
    #[cold]
    pub(crate) fn sync_uninterned_scope_macros(&mut self) {
        let len = u32::try_from(self.interner.len()).unwrap_or(u32::MAX);
        let Some(t) = self.scope_tracker.as_deref_mut() else {
            return;
        };
        let start = t.synced_interner_len;
        if start >= len {
            return;
        }
        t.synced_interner_len = len;
        if t.uninterned_cond_macros.is_empty() {
            return;
        }
        let mut need_propagate = false;
        for idx in start..len {
            let sym = Symbol::from_index(idx);
            let s = self.interner.as_str(sym);
            let Some(entries) = t.uninterned_cond_macros.remove(s) else {
                continue;
            };
            let mut has_skipped_def = false;
            entries.for_each(|e| {
                if e.kind() == crate::record::CondScopeMacroKind::SkippedScopeDef {
                    has_skipped_def = true;
                    t.uninterned_skipped_scope_defs =
                        t.uninterned_skipped_scope_defs.saturating_sub(1);
                }
            });
            match t.cond_macro_entries.entry(sym) {
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    o.get_mut().extend_from(entries);
                }
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(entries);
                }
            }
            crate::record::set_sym_bit(&mut t.cond_macro_bits, sym);
            if has_skipped_def {
                let was_set = Self::sym_bit_set(&t.skipped_scope_def_bits, sym);
                crate::record::set_sym_bit(&mut t.skipped_scope_def_bits, sym);
                Self::invalidate_tracker_cache(t, sym);
                if !was_set && Self::sym_bit_set(&t.macro_body_ref_bits, sym) {
                    need_propagate = true;
                }
            }
        }
        if need_propagate {
            self.propagate_live_hazardous();
        }
    }

    /// Flushes non-guard conditional scope-macro entries into
    /// `PpRecord::cond_scope_macros` before writing a PCH snapshot (WP-5217).
    pub(crate) fn flush_cond_scope_macros(&mut self) {
        let (Some(r), Some(t)) = (self.record.as_deref(), self.scope_tracker.as_deref()) else {
            return;
        };
        let mut out = Vec::new();
        for (&sym, entries) in &t.cond_macro_entries {
            let mut name: Option<Box<str>> = None;
            entries.for_each(|e| {
                let chain = e.chain();
                if r.cond(chain).is_guard() {
                    return;
                }
                let n = name.get_or_insert_with(|| self.interner.as_str(sym).into()).clone();
                out.push(crate::record::CondScopeMacro {
                    name: n,
                    chain,
                    arm: e.arm(),
                    kind: e.kind(),
                    function_like: e.function_like(),
                });
            });
        }
        for (name, entries) in &t.uninterned_cond_macros {
            entries.for_each(|e| {
                let chain = e.chain();
                if r.cond(chain).is_guard() {
                    return;
                }
                out.push(crate::record::CondScopeMacro {
                    name: name.clone(),
                    chain,
                    arm: e.arm(),
                    kind: e.kind(),
                    function_like: e.function_like(),
                });
            });
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.set_cond_scope_macros(out);
        }
    }

    /// Rehydrates `Preprocessor`'s symbol-indexed conditional scope-macro
    /// tables and live-hazardous macro set from a restored `PpRecord` and
    /// restored `MacroTable` (WP-5217).
    pub(crate) fn rehydrate_cond_scope_macros(&mut self) {
        let t = self.scope_tracker.get_or_insert_with(Box::default);
        t.clear();
        t.synced_interner_len = u32::try_from(self.interner.len()).unwrap_or(u32::MAX);
        let entries: Vec<crate::record::CondScopeMacro> =
            self.record.as_deref().map(|r| r.cond_scope_macros().to_vec()).unwrap_or_default();
        for entry in entries {
            self.insert_skipped_cond_macro(entry);
        }
        // Rebuild `macro_body_ref_bits`, `live_hazardous_bits`, and
        // `live_hazardous_names` from the restored live macro table.
        let mut any_new_haz = false;
        if let Some(t) = self.scope_tracker.as_deref_mut() {
            let mut direct_haz: Vec<(Symbol, bool)> = Vec::new();
            for (&sym, def) in &self.macros.map {
                if crate::record::quick_def_is_scope_hazardous(
                    def,
                    self.interner,
                    &t.live_hazardous_bits,
                    &t.skipped_scope_def_bits,
                    &mut t.macro_body_ref_bits,
                ) {
                    direct_haz.push((sym, def.function_like));
                }
            }
            for (sym, fn_like) in direct_haz {
                crate::record::set_sym_bit(&mut t.live_hazardous_bits, sym);
                t.record_live_hazardous_name(self.interner.as_str(sym), fn_like);
                any_new_haz = true;
            }
        }
        if any_new_haz {
            self.propagate_live_hazardous();
        }
    }

    /// True if `chain` is currently an open file frame's candidate include
    /// guard (not yet confirmed or disqualified at EOF; WP-5217).
    fn is_open_candidate_guard(frames: &[Frame<'_>], chain: crate::record::CondIx) -> bool {
        let raw = u32::try_from(chain.index()).unwrap_or(u32::MAX);
        frames.iter().any(|frame| match frame {
            Frame::File(f) => f.mi.the_macro.is_some() && f.mi.the_cond == raw,
            Frame::Macro(_) => false,
        })
    }

    /// Records a [`crate::record::ScopeMacroHazard`] when an unexpanded live
    /// identifier matches an object-like `SkippedScopeDef` altered in a
    /// non-guard conditional arm (WP-5217). Two-instruction bitset fast path.
    #[inline]
    pub(crate) fn check_live_scope_macro_mention(&mut self, sym: Symbol, loc: Loc) {
        let Some(t) = self.scope_tracker.as_deref() else {
            return;
        };
        if self.in_directive || self.parsing_if || self.imacros_discard {
            return;
        }
        if t.uninterned_skipped_scope_defs != 0 && sym.index() >= t.synced_interner_len {
            self.sync_uninterned_scope_macros();
            let Some(t) = self.scope_tracker.as_deref() else {
                return;
            };
            if !Self::sym_bit_set(&t.skipped_scope_def_bits, sym) {
                return;
            }
        } else if !Self::sym_bit_set(&t.skipped_scope_def_bits, sym) {
            return;
        }
        self.check_live_scope_macro_mention_slow(sym, loc);
    }

    #[cold]
    fn check_live_scope_macro_mention_slow(&mut self, sym: Symbol, loc: Loc) {
        let (Some(r), Some(t)) = (self.record.as_deref(), self.scope_tracker.as_deref_mut()) else {
            return;
        };
        let frames = &self.frames;
        let mut guaranteed: Option<(crate::record::CondIx, crate::record::CondIx)> = None;
        let mut candidates: Vec<(crate::record::CondIx, crate::record::CondIx)> = Vec::new();
        let mut remove_entry = false;
        if let Some(entries) = t.cond_macro_entries.get_mut(&sym) {
            remove_entry = entries.retain(|e| !r.cond(e.chain()).is_guard());
            if !remove_entry {
                let mut any_skipped_def = false;
                entries.for_each_rev(|e| {
                    if e.kind() != crate::record::CondScopeMacroKind::SkippedScopeDef {
                        return;
                    }
                    any_skipped_def = true;
                    if e.function_like() || guaranteed.is_some() {
                        return;
                    }
                    let chain = e.chain();
                    let arm = e.arm();
                    if !Self::is_open_candidate_guard(frames, chain) {
                        guaranteed = Some((chain, arm));
                    } else if !candidates.iter().any(|c| c.0 == chain) {
                        candidates.push((chain, arm));
                    }
                });
                if !any_skipped_def {
                    Self::clear_sym_bit(&mut t.skipped_scope_def_bits, sym);
                }
            }
        }
        if remove_entry {
            t.cond_macro_entries.remove(&sym);
            Self::clear_sym_bit(&mut t.cond_macro_bits, sym);
            Self::clear_sym_bit(&mut t.skipped_scope_def_bits, sym);
        }
        if let Some((chain, arm)) = guaranteed {
            self.record_scope_macro_hazard(loc, chain, arm);
        } else {
            for (chain, arm) in candidates {
                self.record_scope_macro_hazard(loc, chain, arm);
            }
        }
    }

    /// Records a [`crate::record::ScopeMacroHazard`] when a live macro
    /// expansion (empty or non-empty) has a scope-changing live or skipped
    /// expansion and was altered in any non-guard conditional arm (WP-5217).
    #[inline]
    fn check_live_scope_macro_expansion(&mut self, def: &MacroDef, loc: Loc) {
        let Some(t) = self.scope_tracker.as_deref() else {
            return;
        };
        let sym = def.name;
        if !t.uninterned_cond_macros.is_empty() && sym.index() >= t.synced_interner_len {
            self.sync_uninterned_scope_macros();
            let Some(t) = self.scope_tracker.as_deref() else {
                return;
            };
            if !Self::sym_bit_set(&t.cond_macro_bits, sym)
                || Self::sym_bit_set(&t.checked_safe_bits, sym)
            {
                return;
            }
        } else if !Self::sym_bit_set(&t.cond_macro_bits, sym)
            || Self::sym_bit_set(&t.checked_safe_bits, sym)
        {
            return;
        }
        self.check_live_scope_macro_expansion_slow(sym, loc);
    }

    #[cold]
    fn check_live_scope_macro_expansion_slow(&mut self, sym: Symbol, loc: Loc) {
        let (Some(r), Some(t)) = (self.record.as_deref(), self.scope_tracker.as_deref_mut()) else {
            return;
        };
        let frames = &self.frames;
        let mut has_skipped_scope_def = false;
        let mut guaranteed: Option<(crate::record::CondIx, crate::record::CondIx)> = None;
        let mut candidates: Vec<(crate::record::CondIx, crate::record::CondIx)> = Vec::new();
        let remove_entry = if let Some(entries) = t.cond_macro_entries.get_mut(&sym) {
            let empty = entries.retain(|e| !r.cond(e.chain()).is_guard());
            if !empty {
                entries.for_each_rev(|e| {
                    if e.kind() == crate::record::CondScopeMacroKind::SkippedScopeDef {
                        has_skipped_scope_def = true;
                    }
                    let chain = e.chain();
                    let arm = e.arm();
                    if !Self::is_open_candidate_guard(frames, chain) {
                        if guaranteed.is_none() {
                            guaranteed = Some((chain, arm));
                        }
                    } else if guaranteed.is_none() && !candidates.iter().any(|c| c.0 == chain) {
                        candidates.push((chain, arm));
                    }
                });
            }
            empty
        } else {
            Self::clear_sym_bit(&mut t.cond_macro_bits, sym);
            Self::clear_sym_bit(&mut t.skipped_scope_def_bits, sym);
            return;
        };
        if remove_entry {
            t.cond_macro_entries.remove(&sym);
            Self::clear_sym_bit(&mut t.cond_macro_bits, sym);
            Self::clear_sym_bit(&mut t.skipped_scope_def_bits, sym);
            return;
        }
        if !has_skipped_scope_def {
            Self::clear_sym_bit(&mut t.skipped_scope_def_bits, sym);
            if !Self::sym_bit_set(&t.live_hazardous_bits, sym) {
                crate::record::set_sym_bit(&mut t.checked_safe_bits, sym);
                return;
            }
        }
        if let Some((chain, arm)) = guaranteed {
            self.record_scope_macro_hazard(loc, chain, arm);
        } else {
            for (chain, arm) in candidates {
                self.record_scope_macro_hazard(loc, chain, arm);
            }
        }
    }

    fn record_scope_macro_hazard(
        &mut self,
        loc: Loc,
        chain: crate::record::CondIx,
        arm: crate::record::CondIx,
    ) {
        let use_loc = if loc.is_file() { loc } else { self.sm.expansion_loc(loc) };
        if !use_loc.is_file() {
            return;
        }
        if self.in_predefines() {
            return;
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.push_scope_macro_hazard(crate::record::ScopeMacroHazard { use_loc, chain, arm });
        }
    }

    /// Expands an enabled macro invocation whose name is `t` (clang
    /// `HandleMacroExpandedIdentifier`).
    fn expand_macro(&mut self, t: PpTok, def: &Def) -> Option<PpTok> {
        let full = self.rec_full();
        if full {
            self.rec_scratch_enter();
        }
        let res = self.expand_macro_inner(t, def, full);
        if full {
            self.rec_scratch_leave();
        }
        res
    }

    #[allow(clippy::too_many_lines)]
    fn expand_macro_inner(&mut self, t: PpTok, def: &Def, full: bool) -> Option<PpTok> {
        let parent = if full { self.rec_parent() } else { u32::MAX };
        if let Some(b) = def.builtin {
            self.macro_exp_count = self.macro_exp_count.wrapping_add(1);
            self.macro_history_expansion(t.tok.span, def);
            self.callbacks.macro_expands(&t.tok, def, t.tok.span);
            if full {
                self.rec_builtin = Some((Arc::clone(def), parent));
            }
            return self.expand_builtin(t, b);
        }
        let mut args = None;
        let mut end = t.tok.span.hi;
        let mut end_tok = t.tok.span.lo;
        if def.function_like {
            let old = self.in_args.replace((def.name, t.tok.span));
            let r = self.read_args(&t, def);
            self.in_args = old;
            match r {
                Ok((a, rparen)) => {
                    args = Some(a);
                    end = rparen.hi;
                    end_tok = rparen.lo;
                }
                Err(None) => return Some(t),
                Err(Some(eof)) => return Some(eof),
            }
        }
        self.macro_exp_count = self.macro_exp_count.wrapping_add(1);
        def.used.set(true);
        if self.record.is_some() && !self.in_directive && !self.parsing_if && !self.imacros_discard
        {
            self.check_live_scope_macro_expansion(def, t.tok.span.lo);
        }
        let rec = if full {
            let e = self.rec_expansion(def, t.tok.span.lo, end_tok, parent, args.as_mut());
            self.shadow_expansion(def.name, t.tok.span.lo, e, 0);
            e
        } else {
            u32::MAX
        };
        let range = Span::new(t.tok.span.lo, end);
        self.callbacks.macro_expands(&t.tok, def, range);
        self.macro_history_expansion(t.tok.span, def);
        let sol = t.has(TokFlags::START_OF_LINE);
        let ls = t.has(TokFlags::LEADING_SPACE);
        if def.body.is_empty() {
            if self.record.is_some() {
                self.sm.record_empty_macro(range);
            }
            self.free_args(args);
            self.propagate(sol, ls);
            return None;
        }
        if def.body.len() == 1 && self.is_trivial(def) {
            self.free_args(args);
            let mut r = def.body[0];
            let (lo, hi) = def.rel[0];
            let loc = self.add_exp(
                r.tok.span.lo,
                hi - lo,
                range,
                ExpansionKind::Macro { name: t.tok.span },
            );
            self.rec_entry(loc, r.tok.span.lo, EntryKind::Single, rec);
            r.tok.span = Span::new(loc, loc.with_offset(hi - lo));
            r.set_flag(TokFlags::START_OF_LINE, sol);
            r.set_flag(TokFlags::LEADING_SPACE, ls);
            if let Some(s) = r.ident() {
                self.shadow_mention(s, r.tok.span.lo);
                if let Some(nd) = self.macros.get_rc(s) {
                    if !nd.enabled.get() || Arc::ptr_eq(nd, def) {
                        r.pf.insert(PpFlags::NO_EXPAND);
                        if !Arc::ptr_eq(nd, def) || def.function_like {
                            self.diag_disabled(r.tok.span);
                        }
                    }
                } else {
                    if full {
                        self.rec_scratch_left(r.tok.span.lo, s, None);
                    }
                    self.check_live_scope_macro_mention(s, r.tok.span.lo);
                }
            }
            return Some(r);
        }
        let base = self.add_exp(
            def.def_start,
            def.def_len,
            range,
            ExpansionKind::Macro { name: t.tok.span },
        );
        self.rec_entry(base, def.def_start, EntryKind::Body, rec);
        let exp_base = (base.is_valid() && base != def.def_start).then_some(base);
        let mut toks = self.take_buf();
        toks.extend(def.body.iter().zip(def.rel.iter()).map(|(b, &(lo, hi))| {
            let mut b = *b;
            if let Some(base) = exp_base {
                b.tok.span = Span::new(base.with_offset(lo), base.with_offset(hi));
            }
            b
        }));
        let mut next_gets_space = false;
        if let Some(mut a) = args {
            if !def.params.is_empty() {
                let cx = PasteCx { exp_base, exp: range, name_span: t.tok.span };
                let mut out = self.take_buf();
                let old = std::mem::replace(&mut self.rec_cur, rec);
                next_gets_space = self.expand_args(&toks, &mut out, def, &mut a, &cx);
                self.rec_cur = old;
                if let (Some(v), Some(r)) = (a.va_nonempty, self.record.as_deref_mut()) {
                    r.fate_va_opt(a.rec, v);
                }
                self.give_buf(std::mem::replace(&mut toks, out));
            }
            self.free_args(Some(a));
        }
        def.enabled.set(false);
        if full {
            self.rec_scratch_depth += 1;
        }
        self.frames.push(Frame::Macro(MacroFrame {
            toks,
            idx: 0,
            def: Some(Arc::clone(def)),
            at_sol: sol,
            has_ls: ls,
            next_gets_space,
            exp_base,
            exp: range,
            name_span: t.tok.span,
            no_expand: false,
            rec_scratch: full,
            rec,
        }));
        None
    }

    /// clang `isTrivialSingleTokenExpansion`.
    fn is_trivial(&mut self, def: &MacroDef) -> bool {
        let Some(s) = def.body[0].ident() else { return true };
        if !def.function_like || def.param_index(s).is_none() {
            self.note_header_macro_read(s, true);
        }
        if let Some(nd) = self.macros.get(s)
            && nd.enabled.get()
            && s != def.name
        {
            return false;
        }
        !def.function_like || def.param_index(s).is_none()
    }

    /// Returns argument buffers to the pool.
    fn free_args(&mut self, args: Option<Args>) {
        if let Some(a) = args {
            self.give_buf(a.toks);
            let (mut bounds, mut pre) = (a.bounds, a.pre);
            for p in pre.drain(..).flatten() {
                self.give_buf(p);
            }
            if self.arg_pool.len() < 16 {
                bounds.clear();
                self.arg_pool.push((bounds, pre));
            }
        }
    }

    /// Too many arguments to `def` (at `at`): the error, and clang's
    /// `GenerateNewArgTokens` recovery. Commas of braced lists split the
    /// arguments; parenthesized, they may be what was meant, so when that
    /// gives the right count `toks` and `bounds` are regrouped and the
    /// result is true.
    fn regroup_too_many(
        &mut self,
        name: &PpTok,
        def: &MacroDef,
        at: Span,
        toks: &mut Vec<PpTok>,
        bounds: &mut Vec<usize>,
    ) -> bool {
        let d = Diag::new(DiagId::pp_macro_args_mismatch, at);
        let d = self.note_macro(d.arg(1), def);
        match regroup_braced_args(toks, def.params.len()) {
            Ok(fixed) => {
                let n = Diag::new(DiagId::note_suggest_parens_for_macro, name.tok.span);
                self.emit(d.with_note(n));
                bounds.clear();
                let mut start = 0;
                for (i, t) in fixed.iter().enumerate() {
                    if t.is_eof() {
                        bounds.push(start);
                        start = i + 1;
                    }
                }
                toks.clear();
                toks.extend_from_slice(&fixed);
                true
            }
            Err(init_list) => {
                let d = if init_list {
                    let id = DiagId::note_init_list_at_beginning_of_macro_argument;
                    d.with_note(Diag::new(id, name.tok.span))
                } else {
                    d
                };
                self.emit(d);
                false
            }
        }
    }

    /// Reads the arguments of a function-like macro invocation; the next
    /// token is the `(` (clang `ReadMacroCallArgumentList`). Returns the
    /// arguments and the `)`, or the token to return instead (`None`: the
    /// macro name).
    #[allow(clippy::too_many_lines)]
    fn read_args(&mut self, name: &PpTok, def: &MacroDef) -> Result<(Args, Span), Option<PpTok>> {
        let nparams = def.params.len();
        let mut left = nparams;
        let mut tok = self.lex_unexpanded();
        while tok.kind() == TokKind::Comment {
            tok = self.lex_unexpanded();
        }
        let lparen = tok.tok.span.lo;
        let mut toks = self.take_buf();
        let (mut bounds, mut pre) = self.arg_pool.pop().unwrap_or_default();
        let mut found_elided_comma = false;
        let mut too_many_at: Option<Span> = None;
        let mut actuals = 0usize;
        let mut regrouped = false;
        while !tok.is_punct(Punct::RParen) {
            let arg_start = toks.len();
            let arg_start_span = tok.tok.span;
            let mut parens = 0u32;
            loop {
                tok = self.lex_unexpanded();
                match tok.kind() {
                    TokKind::Eof | TokKind::Eod => {
                        let d = Diag::new(DiagId::pp_unterminated_macro_args, name.tok.span);
                        self.emit(self.note_macro(d, def));
                        self.give_buf(toks);
                        return Err(Some(tok));
                    }
                    TokKind::Punct(Punct::RParen) => {
                        if parens == 0 {
                            if toks
                                .last()
                                .is_some_and(|t| t.pf.contains(PpFlags::COMMA_AFTER_ELIDED))
                            {
                                found_elided_comma = true;
                            }
                            break;
                        }
                        parens -= 1;
                    }
                    TokKind::Punct(Punct::LParen) => parens += 1,
                    TokKind::Punct(Punct::Comma) => {
                        if parens == 0 && (!def.variadic || left > 1) {
                            break;
                        }
                    }
                    TokKind::Comment if !self.opts.keep_macro_comments => continue,
                    TokKind::Identifier(s)
                        if self.macros.get(s).is_some_and(|m| !m.enabled.get()) =>
                    {
                        tok.pf.insert(PpFlags::NO_EXPAND);
                    }
                    _ => {}
                }
                toks.push(tok);
            }
            if toks.is_empty() && tok.is_punct(Punct::RParen) {
                break;
            }
            if !def.variadic && left == 0 && too_many_at.is_none() {
                too_many_at = Some(toks.get(arg_start).map_or(arg_start_span, |t| t.tok.span));
            }
            bounds.push(arg_start);
            toks.push(PpTok::new(eof_tok(Span::empty(tok.tok.span.lo))));
            actuals += 1;
            left = left.saturating_sub(1);
        }
        let mismatch = |pp: &Self, many: u32, at: Span| {
            let d = Diag::new(DiagId::pp_macro_args_mismatch, at).arg(many);
            pp.emit(pp.note_macro(d, def));
        };
        if !def.variadic && actuals > nparams {
            let at = too_many_at.unwrap_or(name.tok.span);
            if !self.regroup_too_many(name, def, at, &mut toks, &mut bounds) {
                self.give_buf(toks);
                return Err(None);
            }
            regrouped = true;
        }
        let mut elided = false;
        if actuals < nparams {
            if actuals == 0 && nparams == 1 {
                elided = def.variadic;
            } else if (found_elided_comma || def.variadic)
                && (actuals + 1 == nparams || (actuals == 0 && nparams == 2))
            {
                elided = true;
            } else {
                mismatch(self, 0, tok.tok.span);
                self.give_buf(toks);
                return Err(None);
            }
            let e = PpTok::new(eof_tok(Span::empty(tok.tok.span.lo)));
            bounds.push(toks.len());
            toks.push(e);
            if actuals == 0 && nparams == 2 {
                bounds.push(toks.len());
                toks.push(e);
            }
        }
        bounds.push(toks.len());
        pre.resize_with(nparams, || None);
        Ok((
            Args { toks, bounds, pre, elided, va_nonempty: None, regrouped, rec: u32::MAX, lparen },
            tok.tok.span,
        ))
    }

    /// Does the argument contain an identifier naming a macro (clang
    /// `ArgNeedsPreexpansion`)?
    fn needs_preexpansion(&mut self, toks: &[PpTok]) -> bool {
        toks.iter().filter_map(PpTok::ident).any(|s| {
            self.note_header_macro_read(s, true);
            self.macros.is_defined(s)
        })
    }

    /// Fully macro-expands argument `i` ([cpp.subst]/1; clang
    /// `getPreExpArgument`), caching the result (ending with `Eof`).
    fn pre_expand(&mut self, a: &mut Args, i: usize) {
        if a.pre[i].is_some() {
            return;
        }
        let mut buf = self.take_buf();
        buf.extend_from_slice(a.raw(i));
        buf.push(a.eof(i));
        let depth = self.frames.len();
        self.push_stream(buf, false);
        if let Some(Frame::Macro(m)) = self.frames.last_mut() {
            // Expansions in the argument are its invocation's children.
            m.rec = a.rec;
        }
        self.arg_preexpand += 1;
        let mut out = self.take_buf();
        loop {
            let t = self.lex();
            out.push(t);
            if t.is_eof() {
                break;
            }
        }
        self.arg_preexpand -= 1;
        while self.frames.len() > depth {
            match self.frames.pop() {
                Some(Frame::Macro(m)) => {
                    if let Some(d) = &m.def {
                        d.enabled.set(true);
                    }
                    let rec_scratch = m.rec_scratch;
                    self.give_buf(m.toks);
                    if rec_scratch {
                        self.rec_scratch_leave();
                    }
                }
                Some(f @ Frame::File(_)) => {
                    self.frames.push(f);
                    break;
                }
                None => break,
            }
        }
        a.pre[i] = Some(out);
    }

    /// clang `invokedWithVariadicArgument`: the variadic argument is
    /// non-empty after pre-expansion.
    fn invoked_with_va(&mut self, def: &MacroDef, a: &mut Args) -> bool {
        if !def.variadic {
            return false;
        }
        if let Some(v) = a.va_nonempty {
            return v;
        }
        let i = def.params.len() - 1;
        self.pre_expand(a, i);
        let v = a.pre[i].as_ref().is_some_and(|p| p.first().is_some_and(|t| !t.is_eof()));
        a.va_nonempty = Some(v);
        v
    }

    /// `token pasting of ',' and __VA_ARGS__ is a GNU extension` at the
    /// macro body token `span` (expansion space) maps back to: clang
    /// reports at the definition's `,` (variadic argument omitted or
    /// empty) or `##` (present), with no macro-expansion notes, once per
    /// expansion.
    fn emit_paste_comma(&self, span: Span) {
        let at = Span { lo: self.sm.spelling_loc(span.lo), hi: self.sm.spelling_loc(span.hi) };
        let at = if at.lo.is_valid() { at } else { span };
        self.emit(Diag::new(DiagId::pp_paste_comma, at).allow_duplicate());
    }

    /// GNU `, ## __VA_ARGS__` with an omitted variadic argument (clang
    /// `MaybeRemoveCommaBeforeVaArgs`, C++ / paste-operator path).
    fn remove_comma_before_va(
        &self,
        out: &mut Vec<PpTok>,
        def: &MacroDef,
        argno: usize,
        ngs: &mut bool,
    ) -> bool {
        if !def.variadic || argno + 1 != def.params.len() {
            return false;
        }
        let Some(c) = out.last().filter(|t| t.is_punct(Punct::Comma)).copied() else {
            return false;
        };
        self.emit_paste_comma(c.tok.span);
        out.pop();
        if out.last().is_some_and(PpTok::is_paste_op) {
            out.pop();
        }
        if let Some(b) = out.last_mut() {
            b.pf.insert(PpFlags::COMMA_AFTER_ELIDED);
        }
        *ngs = false;
        true
    }

    /// Appends argument tokens `src` for the parameter token `param`:
    /// `##` loses its operator meaning and the tokens are given macro-arg
    /// locations. Returns the index of the first appended token.
    fn append_arg(&mut self, out: &mut Vec<PpTok>, src: &[PpTok], param: Span) -> usize {
        let first = out.len();
        out.extend_from_slice(src);
        for t in &mut out[first..] {
            if t.is_punct(Punct::HashHash) {
                t.pf.insert(PpFlags::NOT_PASTE);
            }
        }
        self.relocate(param, &mut out[first..]);
        first
    }

    /// Substitutes the arguments into the replacement list `body` (whose
    /// spans are already in the expansion), writing the result to `out`
    /// (clang `ExpandFunctionArguments`). Returns `NextTokGetsSpace`.
    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    fn expand_args(
        &mut self,
        body: &[PpTok],
        out: &mut Vec<PpTok>,
        def: &MacroDef,
        a: &mut Args,
        cx: &PasteCx,
    ) -> bool {
        let va_opt = self.syms.va_opt;
        let mut ngs = false;
        let mut vc = VaOpt::default();
        let e = body.len();
        let mut i = 0;
        while i < e {
            let cur = body[i];
            if i != 0 && !body[i - 1].is_paste_op() && cur.has(TokFlags::LEADING_SPACE) {
                ngs = true;
            }
            if def.variadic
                && is_va_opt(&cur, va_opt)
                && !vc.in_va_opt()
                && body.get(i + 1).is_some_and(|t| t.is_punct(Punct::LParen))
            {
                let (s, c, ls) = (vc.stringify, vc.charify, vc.ls_for_stringified);
                vc.reset();
                (vc.stringify, vc.charify, vc.ls_for_stringified) = (s, c, ls);
                vc.parens = 1;
                vc.loc = Some(cur.tok.span.lo);
                vc.prior = out.len();
                i += 2;
                continue;
            }
            if vc.in_va_opt() {
                if cur.is_punct(Punct::LParen) {
                    vc.parens += 1;
                }
                if !cur.is_punct(Punct::RParen) || !vc.saw_closing_paren() {
                    if !self.invoked_with_va(def, a) {
                        i += 1;
                        continue;
                    }
                } else {
                    if vc.stringify || vc.charify {
                        self.stringify_va_opt(out, &vc, cur.tok.span, cx);
                    } else if out.len() == vc.prior {
                        if out.last().is_some_and(PpTok::is_paste_op) {
                            out.pop();
                        } else if i + 1 != e && body[i + 1].is_paste_op() {
                            i += 1;
                        }
                    } else {
                        if vc.begins_placeholder && vc.prior > 0 {
                            out.remove(vc.prior - 1);
                        }
                        if vc.ends_placeholder && i + 1 != e && body[i + 1].is_paste_op() {
                            i += 1;
                        }
                    }
                    vc.reset();
                    i += 1;
                    continue;
                }
            }
            if cur.is_punct(Punct::Hash) && i + 1 < e {
                let next = body[i + 1];
                let argno = next.ident().and_then(|s| def.param_index(s));
                if argno.is_none() && def.variadic && is_va_opt(&next, va_opt) {
                    vc.stringify = true;
                    vc.charify = false;
                    vc.ls_for_stringified = ngs;
                    i += 1;
                    continue;
                }
                if let Some(argno) = argno {
                    let span = Span::new(cur.tok.span.lo, next.tok.span.hi);
                    let mut r = self.stringify(a.raw(argno), false, span, cx.name_span);
                    r.pf.insert(PpFlags::STRINGIFIED);
                    if ngs {
                        r.tok.flags.insert(TokFlags::LEADING_SPACE);
                    }
                    out.push(r);
                    i += 2;
                    ngs = false;
                    continue;
                }
            }
            let nonempty_paste_before = out.last().is_some_and(PpTok::is_paste_op);
            let paste_before = i != 0 && body[i - 1].is_paste_op();
            let paste_after = i + 1 != e && body[i + 1].is_paste_op();
            let rparen_after = i + 1 != e && body[i + 1].is_punct(Punct::RParen);
            let Some(argno) = cur.ident().and_then(|s| def.param_index(s)) else {
                let mut c = cur;
                if ngs {
                    c.tok.flags.insert(TokFlags::LEADING_SPACE);
                    ngs = false;
                } else if paste_before && !nonempty_paste_before {
                    c.tok.flags.remove(TokFlags::LEADING_SPACE);
                }
                out.push(c);
                i += 1;
                continue;
            };
            if !paste_before && !paste_after {
                let use_pre = self.needs_preexpansion(a.raw(argno));
                if use_pre {
                    self.pre_expand(a, argno);
                } else {
                    if self.macro_history.is_some() && !self.in_directive {
                        for t in a.raw(argno) {
                            if let Some(s) = t.ident()
                                && !t.pf.contains(PpFlags::NO_EXPAND)
                            {
                                self.macro_history_name(t.tok.span.lo, s);
                            }
                        }
                    }
                    if self.rec_scratch_depth > 0 {
                        for t in a.raw(argno) {
                            if let Some(s) = t.ident()
                                && !t.pf.contains(PpFlags::NO_EXPAND)
                            {
                                self.rec_scratch_left(t.tok.span.lo, s, None);
                            }
                        }
                    }
                }
                let src: &[PpTok] = match &a.pre[argno] {
                    Some(p) if use_pre => &p[..p.len() - 1],
                    _ => a.raw(argno),
                };
                if src.is_empty() {
                    if nonempty_paste_before {
                        vc.begins_placeholder = true;
                    } else if rparen_after {
                        vc.placeholder_before_rparen();
                    }
                } else {
                    let first = self.append_arg(out, src, cur.tok.span);
                    out[first].set_flag(TokFlags::LEADING_SPACE, ngs);
                    out[first].set_flag(TokFlags::START_OF_LINE, false);
                    ngs = false;
                }
                i += 1;
                continue;
            }
            let raw = a.raw(argno);
            if !raw.is_empty() {
                let mut pseudo = false;
                if nonempty_paste_before
                    && out.len() >= 2
                    && out[out.len() - 2].is_punct(Punct::Comma)
                    && argno + 1 == def.params.len()
                    && def.variadic
                {
                    pseudo = true;
                    if let Some(op) = out.pop() {
                        self.emit_paste_comma(op.tok.span);
                    }
                }
                let first = self.append_arg(out, raw, cur.tok.span);
                if !pseudo {
                    out[first].set_flag(TokFlags::START_OF_LINE, false);
                    out[first].set_flag(TokFlags::LEADING_SPACE, ngs);
                }
                ngs = false;
                i += 1;
                continue;
            }
            if paste_after {
                i += 2;
                continue;
            }
            if rparen_after && !nonempty_paste_before {
                vc.placeholder_before_rparen();
            }
            if nonempty_paste_before {
                if !vc.in_va_opt() || out.len() > vc.prior {
                    out.pop();
                } else {
                    vc.begins_placeholder = true;
                }
            }
            if a.elided {
                self.remove_comma_before_va(out, def, argno, &mut ngs);
            }
            i += 1;
        }
        ngs
    }

    /// `#__VA_OPT__(...)` (clang `stringifyVAOPTContents`): pastes the
    /// contents, then replaces them with their stringification.
    fn stringify_va_opt(&mut self, out: &mut Vec<PpTok>, vc: &VaOpt, close: Span, cx: &PasteCx) {
        let prior = vc.prior.min(out.len());
        let toks: Vec<PpTok> = out[prior..].to_vec();
        let n = toks.len();
        let mut cat = self.take_buf();
        let mut k = 0;
        while k < n {
            if toks[k].is_paste_op() && k > 0 {
                let lhs = toks[k - 1];
                let r = self.paste(&toks, &mut k, lhs, cx);
                if let Some(b) = cat.last_mut() {
                    *b = r;
                }
                if k == n {
                    break;
                }
            }
            cat.push(toks[k]);
            k += 1;
        }
        let lo = vc.loc.unwrap_or(close.lo);
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
        {
            r.ops_clear();
            for t in cat.iter().take_while(|t| !t.is_eof()) {
                r.op(t.tok.span.lo);
            }
        }
        let mut r = self.stringify(&cat, vc.charify, Span::new(lo, close.hi), cx.name_span);
        if let Some(rec) = self.record.as_deref_mut()
            && rec.is_full()
        {
            rec.made_ops(r.tok.span.lo, false, true);
        }
        self.give_buf(cat);
        if vc.ls_for_stringified {
            r.tok.flags.insert(TokFlags::LEADING_SPACE);
        }
        r.pf.insert(PpFlags::STRINGIFIED);
        out.truncate(prior);
        out.push(r);
    }

    /// Gives argument tokens macro-arg locations expanded at the parameter
    /// token `param` (clang `updateLocForMacroArgTokens`): runs of nearby
    /// tokens of one entry share one source-manager entry.
    fn relocate(&mut self, param: Span, toks: &mut [PpTok]) {
        crate::profile::time!(t_relocate_ns);
        let mut b = 0;
        while b < toks.len() {
            let begin = toks[b].tok.span.lo;
            if !begin.is_valid() {
                b += 1;
                continue;
            }
            if toks.len() - b == 1 {
                let t = &mut toks[b];
                let len = self.tok_len(&t.tok);
                let l = self.add_exp(begin, len, param, ExpansionKind::MacroArg);
                t.tok.span = Span::new(l, l.with_offset(len));
                return;
            }
            let entry = self.entry_of(begin);
            let mut end = b + 1;
            let mut last = begin;
            let mut total = 0u32;
            while end < toks.len() {
                let l = toks[end].tok.span.lo;
                if !l.is_valid() || self.entry_of(l) != entry {
                    break;
                }
                match self.loc_diff(last, l) {
                    Some(d) if d <= 50 => total += d,
                    _ => break,
                }
                last = l;
                end += 1;
            }
            let len = total + self.tok_len(&toks[end - 1].tok);
            crate::profile::count!(relocate_runs);
            let base = self.add_exp(begin, len, param, ExpansionKind::MacroArg);
            if base != begin {
                let mut off = 0u32;
                let mut prev = begin;
                for t in &mut toks[b..end] {
                    off += self.loc_diff(prev, t.tok.span.lo).unwrap_or(0);
                    prev = t.tok.span.lo;
                    let l = self.tok_len(&t.tok);
                    t.tok.span = Span::new(base.with_offset(off), base.with_offset(off + l));
                }
            }
            b = end;
        }
    }

    /// Walks `loc` up its expansion chain until it is in the entry of
    /// `target` (clang `getImmediateExpansionRange` loop in
    /// `pasteTokens`).
    fn walk_to_entry(&self, mut loc: Loc, target: Option<Loc>) -> Option<Loc> {
        let target = target?;
        loop {
            if self.entry_of(loc) == Some(target) {
                return Some(loc);
            }
            loc = self.sm.expansion_info(loc)?.expansion.lo;
        }
    }

    /// Pastes `lhs` with the tokens after the `##` at `s[*idx]`, repeatedly
    /// while another `##` follows (clang `pasteTokens`). On return `*idx`
    /// is the index of the first token not consumed.
    pub(crate) fn paste(
        &mut self,
        s: &[PpTok],
        idx: &mut usize,
        mut lhs: PpTok,
        cx: &PasteCx,
    ) -> PpTok {
        let start = lhs.tok.span.lo;
        // The builtin-macro literal table: the first operand that is (or
        // was pasted from) a builtin's result (WP-2821).
        let mut mark = None;
        let mut shifted = self.is_position_literal(start);
        let mut buf = std::mem::take(&mut self.paste_buf);
        // While recording: the operands' locations before pasting.
        let mut invalid = false;
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
        {
            r.ops_clear();
            r.op(start);
        }
        loop {
            let op = s[*idx].tok.span;
            if s[*idx].is_paste_op() {
                *idx += 1;
            }
            let Some(rhs) = s.get(*idx).copied() else { break };
            buf.clear();
            buf.push_str(&self.spelling(&lhs.tok));
            buf.push_str(&self.spelling(&rhs.tok));
            let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
            let mut res = None;
            if let Some((file, base)) = self.scratch_loc(&buf) {
                let span = Span::new(base, base.with_offset(len));
                if lhs.ident().is_some() && rhs.ident().is_some() && !buf.contains('\\') {
                    let kind = TokKind::Identifier(self.interner.intern(&buf));
                    res = Some(Token { kind, span, flags: TokFlags::empty() });
                } else {
                    let mut o = self.lex_opts;
                    o.keep_comments = false;
                    let mut lx = Lexer::new_in_range(self.sm, self.interner, file, 0..len, base, o);
                    let t = lx.next();
                    if t.kind != TokKind::Eof && lx.offset() == len {
                        res = Some(t);
                    }
                }
            }
            if let Some(r) = self.record.as_deref_mut()
                && r.is_full()
            {
                r.op(rhs.tok.span.lo);
            }
            if self.builtin_lits.is_some() && mark.is_none() {
                mark = [start, rhs.tok.span.lo]
                    .into_iter()
                    .find(|&l| self.builtin_literal_of(l).is_some());
            }
            shifted |= self.is_position_literal(rhs.tok.span.lo);
            let Some(t) = res else {
                invalid = true;
                let l = self.add_exp(op.lo, 2, cx.exp, ExpansionKind::Macro { name: cx.name_span });
                self.rec_entry(l, op.lo, EntryKind::InvalidPaste, self.rec_cur);
                self.emit(
                    Diag::new(DiagId::pp_paste_invalid_token, Span::new(l, l.with_offset(2)))
                        .arg(&buf),
                );
                break;
            };
            let mut r = PpTok::new(t);
            if r.is_punct(Punct::HashHash) {
                r.pf.insert(PpFlags::NOT_PASTE);
            }
            r.set_flag(TokFlags::START_OF_LINE, lhs.has(TokFlags::START_OF_LINE));
            r.set_flag(TokFlags::LEADING_SPACE, lhs.has(TokFlags::LEADING_SPACE));
            r.tok.flags.remove(TokFlags::NEEDS_CLEANING);
            *idx += 1;
            lhs = r;
            if !s.get(*idx).is_some_and(PpTok::is_paste_op) {
                break;
            }
        }
        self.paste_buf = buf;
        let end = s[(*idx).max(1) - 1].tok.span.lo;
        let target = cx.exp_base.and_then(|b| self.entry_of(b));
        let lo = self.walk_to_entry(start, target).unwrap_or(cx.exp.lo);
        let hi = self.walk_to_entry(end, target).unwrap_or(cx.exp.hi);
        let len = self.tok_len(&lhs.tok);
        let l = self.add_exp(
            lhs.tok.span.lo,
            len,
            Span::new(lo, hi),
            ExpansionKind::Macro { name: cx.name_span },
        );
        self.rec_entry(l, lhs.tok.span.lo, EntryKind::Paste, self.rec_cur);
        if let Some(r) = self.record.as_deref_mut()
            && r.is_full()
        {
            r.made_ops(l, invalid, false);
        }
        if let Some(m) = mark {
            self.inherit_builtin_literal(l, &[m]);
        }
        lhs.tok.span = Span::new(l, l.with_offset(len));
        if shifted {
            self.note_position_paste(lhs.tok.span);
        }
        if let Some(name) = lhs.ident() {
            self.macro_history_name(l, name);
        }
        lhs
    }

    /// Pastes the token `t` just read from the top macro frame with what
    /// follows (the frame's index is at the `##`).
    pub(crate) fn paste_in_frame(&mut self, t: PpTok) -> PpTok {
        let Some(Frame::Macro(m)) = self.frames.last_mut() else { return t };
        let toks = std::mem::take(&mut m.toks);
        let mut idx = m.idx;
        let cx = PasteCx { exp_base: m.exp_base, exp: m.exp, name_span: m.name_span };
        let old = std::mem::replace(&mut self.rec_cur, m.rec);
        let r = self.paste(&toks, &mut idx, t, &cx);
        self.rec_cur = old;
        if let Some(Frame::Macro(m)) = self.frames.last_mut() {
            m.toks = toks;
            m.idx = idx;
        }
        r
    }

    /// `#` applied to `toks` (clang `MacroArgs::StringifyArgument`). The
    /// result is spelled in a scratch buffer and expanded at `span`.
    pub(crate) fn stringify(
        &mut self,
        toks: &[PpTok],
        charify: bool,
        span: Span,
        name: Span,
    ) -> PpTok {
        let quote = if charify { '\'' } else { '"' };
        let mut s = String::with_capacity(16);
        s.push(quote);
        for (k, t) in toks.iter().enumerate() {
            if t.is_eof() {
                break;
            }
            if stringize_space_before(k, t) {
                s.push(' ');
            }
            let sp = self.spelling(&t.tok);
            if matches!(
                t.kind(),
                TokKind::StringLit(_) | TokKind::RawStringLit(_) | TokKind::CharLit(_)
            ) {
                escape_into(&mut s, &sp);
            } else {
                s.push_str(&sp);
            }
        }
        if s.len() > 1 && s.ends_with('\\') {
            let n = s.len() - s.trim_end_matches('\\').len();
            if n % 2 == 1 {
                if let Some(last) = toks.iter().rev().find(|t| !t.is_eof()) {
                    self.emit(Diag::new(DiagId::pp_invalid_string_literal, last.tok.span));
                }
                s.pop();
            }
        }
        s.push(quote);
        let kind = if charify {
            TokKind::CharLit(Encoding::Ordinary)
        } else {
            TokKind::StringLit(Encoding::Ordinary)
        };
        let r = self.scratch_tok(&s, kind, span, name, EntryKind::Stringize);
        if let Some(rec) = self.record.as_deref_mut()
            && rec.is_full()
        {
            rec.stringize_spaces(
                r.span.lo,
                toks.iter()
                    .take_while(|t| !t.is_eof())
                    .enumerate()
                    .map(|(k, t)| stringize_space_before(k, t)),
            );
        }
        if self.builtin_lits.is_some() && r.span.lo != span.lo {
            let ops: Vec<Loc> =
                toks.iter().take_while(|t| !t.is_eof()).map(|t| t.tok.span.lo).collect();
            self.inherit_builtin_literal(r.span.lo, &ops);
        }
        if self.macro_history.is_some()
            && toks
                .iter()
                .take_while(|t| !t.is_eof())
                .any(|t| self.is_position_literal(t.tok.span.lo))
        {
            self.note_position_literal(r.span.lo);
        }
        PpTok::new(r)
    }

    /// A token spelled `text` in a scratch buffer, expanded at `exp`; `rec`
    /// is what made it, for the preprocessing record.
    pub(crate) fn scratch_tok(
        &mut self,
        text: &str,
        kind: TokKind,
        exp: Span,
        name: Span,
        rec: EntryKind,
    ) -> Token {
        let len = u32::try_from(text.len()).unwrap_or(u32::MAX);
        let span = match self.scratch_loc(text) {
            Some((_, s)) => {
                let l = self.add_exp(s, len, exp, ExpansionKind::Macro { name });
                let e = if rec == EntryKind::HeaderName { u32::MAX } else { self.rec_cur };
                self.rec_entry(l, s, rec, e);
                Span::new(l, l.with_offset(len))
            }
            None => exp,
        };
        Token { kind, span, flags: TokFlags::empty() }
    }

    /// The value of concatenated ordinary string literals (lossy UTF-8),
    /// or `None` if one is malformed.
    pub(crate) fn string_value(&self, toks: &[Token]) -> Option<String> {
        let mut bytes = Vec::new();
        for t in toks {
            let sp = self.spelling(t);
            let lit =
                kiln_lex::literal::decode_string(&sp, kiln_lex::literal::LiteralOptions::default());
            if lit.has_error {
                return None;
            }
            bytes.extend(lit.units.iter().map(|u| u8::try_from(u).unwrap_or(b'?')));
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// The uses of the parameters in `def`'s replacement list, as
/// `(parameter, use)` in body order (spec/pp.md "Preprocessing record").
/// The rules are [`Preprocessor::expand_args`]'s: an operand of `#` is
/// stringized (even if also adjacent to `##`), a parameter next to a `##`
/// paste operator is substituted unexpanded (including inside
/// `#__VA_OPT__( )`), any other parameter inside `#__VA_OPT__( )` is
/// classified as stringized (substituted pre-expanded before stringizing),
/// and every other parameter is substituted pre-expanded.
pub(crate) fn param_uses(def: &MacroDef, va_opt: Symbol) -> Vec<(u32, crate::record::Use)> {
    use crate::record::{ParamUse, Use};
    let body = &def.body;
    let e = body.len();
    let mut out = Vec::new();
    // Unmatched `(` of the open `__VA_OPT__` (0: none), and whether it is
    // stringized.
    let mut va_parens = 0u32;
    let mut va_str = false;
    let mut pending_str = false;
    let mut i = 0;
    while i < e {
        let cur = &body[i];
        if def.variadic
            && va_parens == 0
            && is_va_opt(cur, va_opt)
            && body.get(i + 1).is_some_and(|t| t.is_punct(Punct::LParen))
        {
            va_parens = 1;
            va_str = std::mem::take(&mut pending_str);
            i += 2;
            continue;
        }
        pending_str = false;
        if va_parens > 0 {
            if cur.is_punct(Punct::LParen) {
                va_parens += 1;
            } else if cur.is_punct(Punct::RParen) {
                va_parens -= 1;
                if va_parens == 0 {
                    va_str = false;
                    i += 1;
                    continue;
                }
            }
        }
        let in_va_opt = va_parens > 0;
        if cur.is_punct(Punct::Hash) && i + 1 < e {
            let next = &body[i + 1];
            if let Some(p) = next.ident().and_then(|s| def.param_index(s)) {
                let tok = u32::try_from(i + 1).unwrap_or(u32::MAX);
                let p = u32::try_from(p).unwrap_or(u32::MAX);
                out.push((p, Use { tok, kind: ParamUse::Stringized, in_va_opt }));
                i += 2;
                continue;
            }
            if def.variadic && is_va_opt(next, va_opt) {
                pending_str = true;
                i += 1;
                continue;
            }
        }
        if let Some(p) = cur.ident().and_then(|s| def.param_index(s)) {
            let paste = (i != 0 && body[i - 1].is_paste_op())
                || body.get(i + 1).is_some_and(PpTok::is_paste_op);
            let kind = if paste {
                ParamUse::PasteOperand
            } else if va_str {
                ParamUse::Stringized
            } else {
                ParamUse::Plain
            };
            let tok = u32::try_from(i).unwrap_or(u32::MAX);
            out.push((u32::try_from(p).unwrap_or(u32::MAX), Use { tok, kind, in_va_opt }));
        }
        i += 1;
    }
    out
}

/// Appends `s` with `\` and `"` escaped and newlines turned into `\n`
/// (clang `Lexer::Stringify`).
pub(crate) fn escape_into(out: &mut String, s: &str) {
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' | '\r' => {
                if let Some(&n) = it.peek()
                    && (n == '\n' || n == '\r')
                    && n != c
                {
                    it.next();
                }
                out.push_str("\\n");
            }
            _ => out.push(c),
        }
    }
}

/// What the operand of a feature-like builtin evaluated to.
struct OpResult {
    value: u32,
    /// The token after the operand was already lexed (clang
    /// `HasLexedNextToken`).
    next: Option<PpTok>,
}

impl Preprocessor<'_, '_> {
    /// The value of `__LINE__` at `lo`: the presumed line of the end of
    /// the outermost expansion range. A token spelled after a line splice
    /// is on the line after it (clang `AdvanceToTokenCharacter(Loc, 0)`).
    fn line_of(&self, lo: Loc) -> u32 {
        let mut lo = lo;
        if let Some((f, start)) = self.sm.offset_of(lo) {
            let mut off = start;
            let b = self.sm.text(f).as_bytes();
            while b.get(off as usize) == Some(&b'\\') {
                let mut i = off as usize + 1;
                while matches!(b.get(i), Some(b' ' | b'\t' | b'\x0b' | b'\x0c')) {
                    i += 1;
                }
                match b.get(i) {
                    Some(b'\r') if b.get(i + 1) == Some(&b'\n') => i += 2,
                    Some(b'\n') if b.get(i + 1) == Some(&b'\r') => i += 2,
                    Some(b'\n' | b'\r') => i += 1,
                    _ => break,
                }
                off = u32::try_from(i).unwrap_or(off);
            }
            // Same inclusion range as `lo`.
            lo = lo.with_offset(off - start);
        }
        let hi = self.sm.expansion_span(lo).hi;
        self.sm.presumed_line_col(hi).map_or(1, |p| p.line)
    }

    /// Expands builtin macro `b` named by `t` (clang `ExpandBuiltinMacro`).
    #[allow(clippy::too_many_lines)]
    pub(crate) fn expand_builtin(&mut self, t: PpTok, b: Builtin) -> Option<PpTok> {
        use std::fmt::Write as _;
        // Header-unit input evidence (spec/modules.md §11.6) covers changes
        // between runs as well as position changes within a TU.
        if matches!(
            b,
            Builtin::Date
                | Builtin::Time
                | Builtin::Timestamp
                | Builtin::BaseFile
                | Builtin::File
                | Builtin::FileName
                | Builtin::Line
                | Builtin::IncludeLevel
                | Builtin::Counter
        ) {
            self.note_varying_header_input();
        }
        // Recording: entered when the result is made (operands may expand
        // other macros first).
        let pending = self.rec_builtin.take();
        let seq0 = self.shadow_seq();
        let name_span = t.tok.span;
        let mut text = String::new();
        let mut guard_atom: Option<crate::preprocessor::IncludeGuardAtom> = None;
        let mut kind = TokKind::PpNumber;
        // The token whose location the result takes (clang reuses `Tok`).
        let mut at = t.tok.span;
        // While recording: a query's value (its row is made with its
        // expansion).
        let mut query = None;
        if pending.is_some()
            && !matches!(
                b,
                Builtin::Pragma
                    | Builtin::Line
                    | Builtin::File
                    | Builtin::BaseFile
                    | Builtin::FileName
                    | Builtin::Date
                    | Builtin::Time
                    | Builtin::Timestamp
                    | Builtin::IncludeLevel
                    | Builtin::Counter
                    | Builtin::FltEvalMethod
            )
            && let Some(r) = self.record.as_deref_mut()
        {
            r.query_begin();
        }
        // Rule C-pp: classify every builtin exhaustively before entering the
        // per-builtin arm; every non-`Constant` builtin is recorded centrally
        // with its expanded-value digest once `text` is produced.
        let pos_kind = crate::ObservedBuiltinMacroKind::from_position_class(b.position_class());
        match b {
            Builtin::Pragma => return self.handle_pragma_op(t, pending),
            Builtin::Line => {
                let _ = write!(text, "{}", self.line_of(t.tok.span.lo));
            }
            Builtin::File | Builtin::BaseFile | Builtin::FileName => {
                if b != Builtin::BaseFile && self.in_header_unit() {
                    use kiln_source::SourcePathUse;
                    let observed = if b == Builtin::FileName {
                        SourcePathUse::FileNameMacro
                    } else {
                        SourcePathUse::FileMacro
                    };
                    self.sm.note_source_path_use(t.tok.span.lo, observed);
                }
                kind = TokKind::StringLit(Encoding::Ordinary);
                let name: Option<String> = if b == Builtin::BaseFile {
                    self.main_file.map(|f| self.sm.remap_macro_path(self.sm.file_name(f)))
                } else {
                    self.sm
                        .builtin_presumed_line_col(t.tok.span.lo)
                        .map(|p| self.sm.remap_macro_path(p.file_name))
                };
                if let Some(mut n) = name {
                    if b == Builtin::FileName
                        && let Some(i) = n.rfind('/')
                    {
                        n.drain(..=i);
                    }
                    text.push('"');
                    escape_into(&mut text, &n);
                    text.push('"');
                }
            }
            Builtin::Date | Builtin::Time => {
                self.emit(Diag::new(DiagId::pp_date_time, t.tok.span));
                kind = TokKind::StringLit(Encoding::Ordinary);
                let (d, tm) = self.date_time_strings();
                text.push('"');
                text.push_str(if b == Builtin::Date { &d } else { &tm });
                text.push('"');
            }
            Builtin::Timestamp => {
                self.emit(Diag::new(DiagId::pp_date_time, t.tok.span));
                kind = TokKind::StringLit(Encoding::Ordinary);
                let ts = self.opts.timestamp.clone().or_else(|| self.file_timestamp());
                let spelled = ts.as_deref().unwrap_or("??? ??? ?? ??:??:?? ????");
                if let Some(file) = self.cur_file_ref().map(|fr| fr.file)
                    && !self.timestamp_expansions.iter().any(|(f, s)| *f == file && s == spelled)
                {
                    self.timestamp_expansions.push((file, spelled.to_owned()));
                }
                let _ = write!(text, "\"{spelled}\"");
            }
            Builtin::IncludeLevel => {
                let _ = write!(text, "{}", self.include_depth);
            }
            Builtin::Counter => {
                let _ = write!(text, "{}", self.counter);
                self.counter = self.counter.wrapping_add(1);
                self.shadow_counter();
                self.rec_volatile(t.tok.span.lo, false);
            }
            Builtin::FltEvalMethod => {
                let _ = write!(text, "{}", self.features.flt_eval_method());
                // The value the pragma changed is the TU's, so a use in
                // its scope is ill-formed (clang
                // `err_illegal_use_of_flt_eval_macro`).
                if let Some(l) = self.fp_eval_pragma {
                    let n = Diag::new(DiagId::note_pragma_entered_here, Span::empty(l));
                    let d = Diag::new(DiagId::pp_flt_eval_macro_in_pragma_scope, t.tok.span);
                    self.emit(d.with_note(n));
                }
            }
            Builtin::HasInclude | Builtin::HasIncludeNext => {
                match self.eval_has_include(t, b == Builtin::HasIncludeNext) {
                    Ok((v, rparen, atom)) => {
                        let _ = write!(text, "{}", u32::from(v));
                        query = Some(u32::from(v));
                        at = rparen;
                        guard_atom = atom;
                    }
                    Err(r) => return Some(r),
                }
            }
            Builtin::HasEmbed => match self.eval_has_embed(t) {
                Ok((v, rparen)) => {
                    let _ = write!(text, "{v}");
                    query = Some(v);
                    at = rparen;
                }
                Err(r) => return Some(r),
            },
            _ => {
                let expand = matches!(
                    b,
                    Builtin::HasAttribute
                        | Builtin::HasCppAttribute
                        | Builtin::HasCAttribute
                        | Builtin::HasDeclspecAttribute
                );
                match self.eval_feature_like(&t, b, expand) {
                    Ok((v, rparen)) => {
                        let _ = write!(text, "{v}");
                        if v > 1 {
                            text.push('L');
                        }
                        query = Some(v);
                        at = rparen;
                    }
                    Err(r) => return Some(r),
                }
            }
        }
        if let Some(pk) = pos_kind {
            let digest = crate::preprocessor::fnv1a_64(text.as_bytes());
            self.record_builtin_use(t.tok.span.lo, pk, digest);
        }
        let old = self.rec_cur;
        if let Some((def, parent)) = pending {
            let div = self.shadow_builtin(b, seq0);
            self.rec_cur = self.rec_builtin_expansion(&def, t.tok.span.lo, at.lo, parent, div);
            if let (Some(v), Some(r)) = (query, self.record.as_deref_mut()) {
                r.query_end(self.rec_cur, v);
            }
        }
        let mut r = PpTok::new(self.scratch_tok(&text, kind, at, name_span, EntryKind::Builtin));
        self.rec_cur = old;
        if let Some(atom) = guard_atom
            && r.tok.span.lo.is_macro()
            && r.tok.span.lo != at.lo
        {
            self.register_if_guard_atom(r.tok.span.lo, atom);
        }
        if b.is_position_sensitive() {
            self.note_position_literal(r.tok.span.lo);
        }
        // The builtin-macro literal table (WP-2821): the builtins whose
        // value is a property of the place, order or time of the
        // expansion, or of the target; not the feature queries.
        if r.tok.span.lo.is_macro()
            && r.tok.span.lo != at.lo
            && matches!(
                b,
                Builtin::Line
                    | Builtin::File
                    | Builtin::BaseFile
                    | Builtin::FileName
                    | Builtin::Date
                    | Builtin::Time
                    | Builtin::Timestamp
                    | Builtin::IncludeLevel
                    | Builtin::Counter
                    | Builtin::FltEvalMethod
            )
            && let Some(lits) = self.builtin_lits.as_deref_mut()
        {
            lits.insert(r.tok.span.lo, b);
        }
        r.set_flag(TokFlags::START_OF_LINE, t.has(TokFlags::START_OF_LINE));
        r.set_flag(TokFlags::LEADING_SPACE, t.has(TokFlags::LEADING_SPACE));
        Some(r)
    }

    /// `__DATE__` / `__TIME__` spellings, computed once.
    /// `__TIMESTAMP__` without a fixed spelling (clang
    /// `ExpandBuiltinMacro`): the modification time of the file being
    /// lexed (the innermost file frame, also inside a macro expansion), in
    /// local time, as `%a %b %e %T %Y`. A buffer that is no file on disk
    /// (standard input, a client's in-memory buffer) has time 0, as
    /// clang's virtual file entries; `None` (no file frame, or a file
    /// whose time cannot be read) is clang's `??? ...` (WP-2331).
    fn file_timestamp(&mut self) -> Option<String> {
        let file = self.cur_file_ref()?.file;
        let secs = if self.sm.is_virtual(file) {
            0
        } else {
            let path = self.sm.work_dir().join_str(self.sm.file_name(file)).into_owned();
            let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
            match mtime.duration_since(std::time::UNIX_EPOCH) {
                Ok(d) => i64::try_from(d.as_secs()).ok()?,
                Err(e) => -i64::try_from(e.duration().as_secs()).ok()?,
            }
        };
        let tz = self.opts.tz.clone();
        let zone =
            self.time_zone.get_or_insert_with(|| crate::localtime::TimeZone::load(tz.as_deref()));
        Some(crate::builtin::timestamp(secs.saturating_add(i64::from(zone.offset_at(secs)))))
    }

    fn date_time_strings(&mut self) -> (String, String) {
        if self.date_time.is_none() {
            let dt = self.opts.reproducible_time.clone().unwrap_or_else(|| {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                crate::builtin::date_time(secs)
            });
            self.date_time = Some(dt);
        }
        self.date_time.clone().unwrap_or_default()
    }

    /// clang `EvaluateFeatureLikeBuiltinMacro`: parses `( operand )` after
    /// `t`. `Ok((value, span of the closing token))`, or `Err(token)` to
    /// return instead (the `Eof` / `Eod` that ended the invocation).
    fn eval_feature_like(
        &mut self,
        t: &PpTok,
        b: Builtin,
        expand: bool,
    ) -> Result<(u32, Span), PpTok> {
        let name = b.name();
        let lp = self.lex_unexpanded();
        if !lp.is_punct(Punct::LParen) {
            self.emit(
                Diag::new(DiagId::pp_expected_after, lp.tok.span)
                    .arg(format!("'{name}'"))
                    .arg("'('"),
            );
            if lp.is_eod_or_eof() {
                return Err(lp);
            }
            return Ok((0, lp.tok.span));
        }
        let _ = t;
        let mut depth = 1u32;
        let mut result: Option<(u32, PpTok)> = None;
        let mut quiet = false;
        let mut pending: Option<PpTok> = None;
        loop {
            let tok = match pending.take() {
                Some(p) => p,
                None if expand => self.lex(),
                None => self.lex_unexpanded(),
            };
            if tok.is_eod_or_eof() {
                self.emit(Diag::new(DiagId::pp_unterminated_macro_args, tok.tok.span));
                return Err(tok);
            }
            if tok.is_punct(Punct::Comma) {
                if !quiet {
                    self.emit(Diag::new(DiagId::pp_macro_args_mismatch, tok.tok.span).arg(1));
                    quiet = true;
                }
                continue;
            }
            if tok.is_punct(Punct::LParen) {
                depth += 1;
                if result.is_none() {
                    if !quiet {
                        self.emit(Diag::new(DiagId::pp_nested_paren, tok.tok.span).arg(name));
                        quiet = true;
                    }
                    continue;
                }
            } else if tok.is_punct(Punct::RParen) {
                depth -= 1;
                if depth > 0 {
                    continue;
                }
                return Ok(if let Some((v, _)) = result {
                    (v, tok.tok.span)
                } else {
                    if !quiet {
                        self.emit(Diag::new(DiagId::pp_macro_args_mismatch, tok.tok.span).arg(0));
                    }
                    (0, tok.tok.span)
                });
            } else if result.is_none() {
                let r = self.feature_op(b, tok);
                result = Some((r.value, tok));
                pending = r.next;
                continue;
            }
            // A token after the operand: diagnose the missing `)`.
            if !quiet {
                let last = result.map_or(tok, |(_, t)| t);
                let what = match last.ident() {
                    Some(s) => format!("'{}'", self.interner.as_str(s)),
                    None => format!("'{}'", self.spelling(&last.tok)),
                };
                self.emit(
                    Diag::new(DiagId::pp_expected_after, tok.tok.span)
                        .arg(what)
                        .arg("')'")
                        .range(last.tok.span)
                        .with_note(Diag::new(DiagId::note_matching, lp.tok.span).arg("'('")),
                );
                quiet = true;
            }
        }
    }

    /// `__has_cpp_attribute` / `__has_c_attribute`: the value and the token
    /// read past the operand, if any (`operand` is filled while recording).
    fn has_attribute_op(
        &mut self,
        b: Builtin,
        tok: PpTok,
        operand: &mut Option<(String, Span)>,
    ) -> (u32, Option<PpTok>) {
        let rec = self.rec_full();
        let mut next = None;
        let v = if let Some(first) = self.feature_ident(&tok) {
            let colons = self.lex_unexpanded();
            let (scope, attr, last) = if colons.is_punct(Punct::ColonColon) {
                let n = self.lex();
                (Some(first), self.feature_ident(&n), n.tok.span)
            } else {
                next = Some(colons);
                (None, Some(first), tok.tok.span)
            };
            match attr {
                Some(a) => {
                    let scope = scope.map(|s| self.interner.as_str(s));
                    let a = self.interner.as_str(a);
                    if rec {
                        let t = match scope {
                            Some(s) => format!("{s}::{a}"),
                            None => a.to_owned(),
                        };
                        *operand = Some((t, Span::new(tok.tok.span.lo, last.hi)));
                    }
                    if b == Builtin::HasCAttribute {
                        self.features.has_c_attribute(scope, a)
                    } else {
                        self.features.has_cpp_attribute(scope, a)
                    }
                }
                None => 0,
            }
        } else {
            0
        };
        (v, next)
    }

    /// The operand evaluation of one feature-like builtin, starting at
    /// `tok` (the lambdas passed to `EvaluateFeatureLikeBuiltinMacro`).
    fn feature_op(&mut self, b: Builtin, tok: PpTok) -> OpResult {
        let mut next = None;
        // While recording: the operand's text and last token.
        let rec = self.rec_full();
        let mut operand: Option<(String, Span)> = None;
        let value = match b {
            Builtin::IsIdentifier => {
                if rec {
                    operand = Some((self.spelling(&tok.tok).into_owned(), tok.tok.span));
                }
                let id =
                    tok.ident().is_some_and(|s| !self.features.is_keyword(self.interner.as_str(s)));
                u32::from(id)
            }
            Builtin::HasWarning => {
                let (v, n) = self.has_warning(tok, &mut operand);
                next = n;
                u32::from(v)
            }
            Builtin::HasCppAttribute | Builtin::HasCAttribute => {
                let (v, n) = self.has_attribute_op(b, tok, &mut operand);
                next = n;
                v
            }
            Builtin::BuildingModule => {
                match tok.ident() {
                    None => {
                        self.emit(Diag::new(DiagId::pp_expected_id_building_module, tok.tok.span));
                    }
                    Some(s) if rec => {
                        operand = Some((self.interner.as_str(s).to_owned(), tok.tok.span));
                    }
                    Some(_) => {}
                }
                0
            }
            _ => match self.feature_ident(&tok) {
                None => 0,
                Some(s) => {
                    let n = self.interner.as_str(s);
                    if rec {
                        operand = Some((n.to_owned(), tok.tok.span));
                    }
                    let f = &*self.features;
                    match b {
                        Builtin::HasFeature => u32::from(f.has_feature(n)),
                        Builtin::HasExtension => u32::from(f.has_extension(n)),
                        Builtin::HasBuiltin => f.has_builtin(n),
                        Builtin::HasConstexprBuiltin => u32::from(f.has_constexpr_builtin(n)),
                        Builtin::HasAttribute => f.has_attribute(n),
                        Builtin::HasDeclspecAttribute => u32::from(f.has_declspec_attribute(n)),
                        Builtin::IsTargetArch => u32::from(f.is_target(TargetQuery::Arch, n)),
                        Builtin::IsTargetVendor => u32::from(f.is_target(TargetQuery::Vendor, n)),
                        Builtin::IsTargetOs => u32::from(f.is_target(TargetQuery::Os, n)),
                        Builtin::IsTargetEnvironment => {
                            u32::from(f.is_target(TargetQuery::Environment, n))
                        }
                        Builtin::IsTargetVariantOs => {
                            u32::from(f.is_target(TargetQuery::VariantOs, n))
                        }
                        Builtin::IsTargetVariantEnvironment => {
                            u32::from(f.is_target(TargetQuery::VariantEnvironment, n))
                        }
                        _ => 0,
                    }
                }
            },
        };
        if let Some((text, span)) = operand {
            let lo = self.rec_file_span(Span::new(span.lo, span.lo)).lo;
            let hi = self.rec_file_span(Span::new(span.hi, span.hi)).hi;
            if let Some(r) = self.record.as_deref_mut() {
                r.query_operand(&text, Span::new(lo, hi));
            }
        }
        OpResult { value, next }
    }

    /// clang `ExpectFeatureIdentifierInfo`.
    fn feature_ident(&self, t: &PpTok) -> Option<Symbol> {
        let s = t.ident();
        if s.is_none() {
            self.emit(Diag::new(DiagId::pp_feature_check_malformed, t.tok.span));
        }
        s
    }

    /// `__has_warning("-Wname")`: `(value, token lexed after the
    /// strings)` (clang `FinishLexStringLiteral` without expansion).
    fn has_warning(
        &mut self,
        first: PpTok,
        operand: &mut Option<(String, Span)>,
    ) -> (bool, Option<PpTok>) {
        let is_str = |t: &PpTok| {
            matches!(
                t.kind(),
                TokKind::StringLit(Encoding::Ordinary) | TokKind::RawStringLit(Encoding::Ordinary)
            )
        };
        if !is_str(&first) {
            self.emit(
                Diag::new(DiagId::pp_expected_string_literal, first.tok.span)
                    .arg("'__has_warning'"),
            );
            return (false, None);
        }
        let mut toks = Vec::new();
        let mut cur = first;
        while is_str(&cur) {
            if cur.has(TokFlags::UD_SUFFIX) {
                self.emit(Diag::new(DiagId::pp_string_udl, cur.tok.span));
            }
            toks.push(cur.tok);
            cur = self.lex_unexpanded();
        }
        let Some(name) = self.string_value(&toks) else { return (false, Some(cur)) };
        if self.rec_full() {
            let hi = toks.last().map_or(first.tok.span.hi, |t| t.span.hi);
            *operand = Some((name.clone(), Span::new(first.tok.span.lo, hi)));
        }
        if name.len() < 3 || !name.starts_with("-W") {
            self.emit(Diag::new(DiagId::pp_has_warning_invalid_option, first.tok.span));
            return (false, Some(cur));
        }
        (kiln_diag::Group::is_known_name(&name[2..]), Some(cur))
    }
}

/// clang `GenerateNewArgTokens`: the arguments `toks` (each ending with
/// an `Eof`) regrouped so that a separator inside braces is a comma
/// again, each argument that absorbed one wrapped in empty-span
/// parentheses. `Ok` when that gives `nparams` arguments and at least one
/// was wrapped; `Err(true)` when a wrapped argument would start with `{`
/// (parentheses cannot help it).
fn regroup_braced_args(toks: &[PpTok], nparams: usize) -> Result<Vec<PpTok>, bool> {
    let mut stack = Vec::new();
    for t in toks {
        match t.kind() {
            TokKind::Punct(p @ (Punct::LParen | Punct::LBrace)) => stack.push(p),
            TokKind::Punct(Punct::RParen) if stack.pop() != Some(Punct::LParen) => {
                return Err(false);
            }
            TokKind::Punct(Punct::RBrace) if stack.pop() != Some(Punct::LBrace) => {
                return Err(false);
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(false);
    }
    let punct = |p: Punct, at: Loc| {
        PpTok::new(Token {
            kind: TokKind::Punct(p),
            span: Span::empty(at),
            flags: TokFlags::empty(),
        })
    };
    let (mut out, mut braces, mut start, mut absorbed) = (Vec::new(), 0u32, 0, false);
    let (mut args, mut wrapped, mut init_list) = (0, false, false);
    let mut cur: Vec<PpTok> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.kind() {
            TokKind::Punct(Punct::LBrace) => braces += 1,
            TokKind::Punct(Punct::RBrace) => braces -= 1,
            TokKind::Eof if braces != 0 => {
                // The separator was a comma (its `Eof` is at the comma).
                let lo = t.tok.span.lo;
                let mut c = punct(Punct::Comma, lo);
                c.tok.span = Span::new(lo, lo.with_offset(1));
                cur.push(c);
                absorbed = true;
                continue;
            }
            TokKind::Eof => {
                args += 1;
                if absorbed {
                    init_list |= toks[start].is_punct(Punct::LBrace);
                    let end = cur.last().map_or(t.tok.span.lo, |l| l.tok.span.hi);
                    out.push(punct(Punct::LParen, toks[start].tok.span.lo));
                    out.append(&mut cur);
                    out.push(punct(Punct::RParen, end));
                    wrapped = true;
                } else {
                    out.append(&mut cur);
                }
                out.push(*t);
                start = i + 1;
                absorbed = false;
                continue;
            }
            _ => {}
        }
        cur.push(*t);
    }
    match (wrapped, init_list) {
        (_, true) => Err(true),
        (true, false) if args == nparams => Ok(out),
        _ => Err(false),
    }
}
