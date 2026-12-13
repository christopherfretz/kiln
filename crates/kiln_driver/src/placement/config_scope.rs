//! Query-time configuration-scope analysis for namespace placement
//! (spec/ast.md §4.3.1 step 7, WP-5217).
//!
//! Instead of tracking scope hazards incrementally during preprocessing, this
//! module lexes the finished unit's read files lazily on the first placement
//! query using `kiln_lex::Lexer` with the unit's `LexOptions` and a private
//! `Interner` (never mutating `ast.symbols()`), and caches the result beside
//! [`PlacementIndex`].

use kiln_ast::ns_placement::{PlacementIndex, PlacementScope};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{
    Interner, LexMode, LexOptions, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token,
};
use kiln_pp::{CondIx, CondKind, CondOutcome, IncKind, IncOutcome, PpRecord};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use super::{PlacementReason, condition_stack};

/// A witnessing conditional `(chain_opener, offending_arm)`.
type CondWitness = (CondIx, CondIx);

/// Maps an optional conditional witness to the appropriate refusal reason.
fn reason_for(witness: Option<CondWitness>) -> PlacementReason {
    witness.map_or(PlacementReason::UnknownText, |(chain, arm)| {
        PlacementReason::ConditionalArmChangesScope { chain, arm }
    })
}

/// A configuration-scope hazard active for every query strictly after `at`.
#[derive(Clone, Copy, Debug)]
struct Hazard {
    at: Loc,
    witness: Option<CondWitness>,
}

/// A macro mention recorded in an instance's running text (for R4 / H3).
#[derive(Clone, Copy, Debug)]
struct MentionRecord {
    lo: Loc,
    unstable: bool,
    witness: Option<CondWitness>,
}

/// A directive location recorded in an instance (for R4 / H1).
#[derive(Clone, Copy, Debug)]
struct DirLoc {
    hash: Loc,
    witness: Option<CondWitness>,
}

/// A conditional directive row matched to `PpRecord::conds()` (for R4 / H2).
#[derive(Clone, Copy, Debug)]
struct CondRowRecord {
    hash: Loc,
    cond_ix: CondIx,
}

/// A closed conditional chain span `(opener_hash, endif_hash)` in an instance.
#[derive(Clone, Copy, Debug)]
struct ClosedChain {
    opener_hash: Loc,
    endif_hash: Loc,
}

/// An entered non-TU-system `#include` in an instance (for R3 / H4).
#[derive(Clone, Copy, Debug)]
struct EnteredChild {
    hash: Loc,
    child_base: Loc,
}

/// Effect of a stable non-paste macro on the declaration-boundary state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BoundaryEffect {
    /// Expands to nothing (preserves the preceding boundary state).
    Transparent,
    /// Ends in `;` or `}` (establishes a declaration boundary).
    EndsAtBoundary,
    /// Any other expansion (clears the declaration-boundary state).
    #[default]
    NonBoundary,
}

/// Canonical token for `#define` equality comparison.
#[derive(Clone, PartialEq, Eq)]
enum CanonTok {
    Ident(Symbol),
    Punct(Punct),
    Other(String),
}

/// Canonical representation of one `#define` directive.
#[derive(Clone, PartialEq, Eq)]
struct CanonDef {
    func_like: bool,
    variadic: bool,
    params: Vec<Symbol>,
    tokens: Vec<CanonTok>,
}

/// Whole-unit properties of a macro name `n` across all read files.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct NameEntry {
    has_def: bool,
    any_func_like: bool,
    all_func_like: bool,
    /// True if any definition in `D(n)` is function-like or can transitively
    /// expand to a function-like macro (e.g. `#define FN ID` or `F(1)(...)`).
    may_expand_to_func_like: bool,
    first_canon: Option<CanonDef>,
    hot: bool,
    unstable: bool,
    unstable_witness: Option<CondWitness>,
    has_paste: bool,
    body_refs: Vec<Symbol>,
    /// Macro names referenced by `push_macro`/`pop_macro` string literals in
    /// this macro's replacement list (for attaching conditional witnesses).
    pragma_targets: Vec<Symbol>,
    /// Exact `(delta, min_prefix)` for stable, non-paste, object-like macros.
    fixed_braces: Option<(i32, i32)>,
    /// Declaration-boundary effect for stable, non-paste macros.
    boundary_effect: BoundaryEffect,
}

/// Whole-unit macro name table built from all read files (live and skipped).
struct NameTable {
    entries: FxHashMap<Symbol, NameEntry>,
    all_unstable: bool,
    all_unstable_witness: Option<CondWitness>,
    pasted_hot_and_unstable: bool,
    pasted_witness: Option<CondWitness>,
}

impl NameTable {
    fn new() -> Self {
        Self {
            entries: FxHashMap::default(),
            all_unstable: false,
            all_unstable_witness: None,
            pasted_hot_and_unstable: false,
            pasted_witness: None,
        }
    }

    fn mark_all_unstable(&mut self, witness: Option<CondWitness>) {
        self.all_unstable = true;
        if self.all_unstable_witness.is_none() {
            self.all_unstable_witness = witness;
        }
    }

    fn mark_unstable(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.unstable = true;
        if e.unstable_witness.is_none() {
            e.unstable_witness = witness;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_define(
        &mut self,
        name: Symbol,
        canon: CanonDef,
        raw_hot: bool,
        has_paste: bool,
        body_refs: Vec<Symbol>,
        pragma_targets: Vec<Symbol>,
        unstable_def: bool,
        witness: Option<CondWitness>,
    ) {
        let e = self.entries.entry(name).or_default();
        if e.has_def {
            e.any_func_like |= canon.func_like;
            e.all_func_like &= canon.func_like;
            e.may_expand_to_func_like |= canon.func_like;
            if e.first_canon.as_ref().is_some_and(|first| *first != canon) {
                e.unstable = true;
                if e.unstable_witness.is_none() {
                    e.unstable_witness = witness;
                }
            }
        } else {
            e.has_def = true;
            e.any_func_like = canon.func_like;
            e.all_func_like = canon.func_like;
            e.may_expand_to_func_like = canon.func_like;
            e.first_canon = Some(canon);
        }
        e.hot |= raw_hot;
        e.has_paste |= has_paste;
        if unstable_def {
            e.unstable = true;
            if e.unstable_witness.is_none() {
                e.unstable_witness = witness;
            }
        }
        for r in body_refs {
            if !e.body_refs.contains(&r) {
                e.body_refs.push(r);
            }
        }
        for t in pragma_targets {
            if !e.pragma_targets.contains(&t) {
                e.pragma_targets.push(t);
            }
        }
    }

    /// Runs the fixpoint closure for `hot*`, `unstable*`, `has_paste*`,
    /// `BoundaryEffect`, fixed brace effects, and the live paste set `P`.
    fn finalize(&mut self, interner: &Interner, ast_interner: &Interner, pasted: &[Symbol]) {
        let syms: Vec<Symbol> = self.entries.keys().copied().collect();
        if self.all_unstable {
            for &sym in &syms {
                let e = self.entries.get_mut(&sym).expect("key exists");
                e.unstable = true;
                if e.unstable_witness.is_none() {
                    e.unstable_witness = self.all_unstable_witness;
                }
            }
        }

        // Fixpoint closure over `body_refs`.
        loop {
            let mut changed = false;
            for &sym in &syms {
                let refs = self.entries[&sym].body_refs.clone();
                let mut add_hot = false;
                let mut add_paste = false;
                let mut add_func = false;
                let mut add_unstable = false;
                let mut add_witness = None;
                for r in refs {
                    if let Some(re) = self.entries.get(&r) {
                        add_hot |= re.hot;
                        add_paste |= re.has_paste;
                        add_func |= re.may_expand_to_func_like;
                        if re.unstable {
                            add_unstable = true;
                            if add_witness.is_none() {
                                add_witness = re.unstable_witness;
                            }
                        }
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if add_hot && !e.hot {
                    e.hot = true;
                    changed = true;
                }
                if add_paste && !e.has_paste {
                    e.has_paste = true;
                    changed = true;
                }
                if add_func && !e.may_expand_to_func_like {
                    e.may_expand_to_func_like = true;
                    changed = true;
                }
                if add_unstable && !e.unstable {
                    e.unstable = true;
                    if e.unstable_witness.is_none() {
                        e.unstable_witness = add_witness;
                    }
                    changed = true;
                } else if e.unstable && e.unstable_witness.is_none() && add_witness.is_some() {
                    e.unstable_witness = add_witness;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Compute `BoundaryEffect` for stable, non-paste macros.
        for &sym in &syms {
            let eff = self.compute_boundary_effect(interner, sym, &mut FxHashSet::default());
            if let Some(e) = self.entries.get_mut(&sym) {
                e.boundary_effect = eff;
            }
        }

        // Compute exact `(delta, min_prefix)` for stable, non-paste, object-like macros.
        for &sym in &syms {
            let fb = self.compute_fixed_braces(sym, &mut FxHashSet::default());
            if let Some(e) = self.entries.get_mut(&sym) {
                e.fixed_braces = fb;
            }
        }

        // Check the live `##` paste set `P`.
        for &p in pasted {
            let text = ast_interner.as_str(p);
            let local = interner.intern(text);
            if let Some(e) = self.entries.get(&local)
                && e.hot
                && e.unstable
            {
                self.pasted_hot_and_unstable = true;
                if self.pasted_witness.is_none() {
                    self.pasted_witness = e.unstable_witness;
                }
            }
        }
    }

    fn compute_boundary_effect(
        &self,
        interner: &Interner,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> BoundaryEffect {
        let Some(e) = self.entries.get(&sym) else {
            return BoundaryEffect::NonBoundary;
        };
        if !e.has_def || e.unstable || e.has_paste {
            return BoundaryEffect::NonBoundary;
        }
        let Some(def) = &e.first_canon else {
            return BoundaryEffect::NonBoundary;
        };
        if !visiting.insert(sym) {
            return BoundaryEffect::NonBoundary;
        }
        let mut saw_non_transparent = false;
        let mut at_boundary = false;
        let mut k = 0usize;
        while k < def.tokens.len() {
            // `_Pragma("...")` with a known scope-free pragma produces zero C++ tokens.
            if let [
                CanonTok::Ident(id),
                CanonTok::Punct(Punct::LParen),
                CanonTok::Other(lit),
                CanonTok::Punct(Punct::RParen),
                ..,
            ] = &def.tokens[k..]
                && interner.as_str(*id) == "_Pragma"
                && decode_cleaned_string_literal(lit).is_some_and(|d| is_inert_u_pragma_decoded(&d))
            {
                k += 4;
                continue;
            }
            match &def.tokens[k] {
                CanonTok::Punct(Punct::Semi | Punct::RBrace | Punct::LBrace) => {
                    saw_non_transparent = true;
                    at_boundary = true;
                }
                CanonTok::Ident(id) if !def.params.contains(id) => {
                    if self.entries.get(id).is_some_and(|ce| ce.has_def) {
                        match self.compute_boundary_effect(interner, *id, visiting) {
                            BoundaryEffect::Transparent => {}
                            BoundaryEffect::EndsAtBoundary => {
                                saw_non_transparent = true;
                                at_boundary = true;
                            }
                            BoundaryEffect::NonBoundary => {
                                saw_non_transparent = true;
                                at_boundary = false;
                            }
                        }
                    } else {
                        saw_non_transparent = true;
                        at_boundary = false;
                    }
                }
                _ => {
                    saw_non_transparent = true;
                    at_boundary = false;
                }
            }
            k += 1;
        }
        visiting.remove(&sym);
        if !saw_non_transparent {
            BoundaryEffect::Transparent
        } else if at_boundary {
            BoundaryEffect::EndsAtBoundary
        } else {
            BoundaryEffect::NonBoundary
        }
    }

    fn compute_fixed_braces(
        &self,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> Option<(i32, i32)> {
        let e = self.entries.get(&sym)?;
        if !e.has_def || e.any_func_like || e.unstable || e.has_paste {
            return None;
        }
        let def = e.first_canon.as_ref()?;
        if !visiting.insert(sym) {
            return None;
        }
        let mut delta = 0i32;
        let mut min_d = 0i32;
        for tok in &def.tokens {
            match tok {
                CanonTok::Punct(Punct::LBrace) => delta += 1,
                CanonTok::Punct(Punct::RBrace) => {
                    delta -= 1;
                    min_d = min_d.min(delta);
                }
                CanonTok::Ident(id) if self.entries.get(id).is_some_and(|ce| ce.has_def) => {
                    let Some((cd, cm)) = self.compute_fixed_braces(*id, visiting) else {
                        visiting.remove(&sym);
                        return None;
                    };
                    min_d = min_d.min(delta + cm);
                    delta += cd;
                }
                _ => {}
            }
        }
        visiting.remove(&sym);
        Some((delta, min_d))
    }

    fn is_unstable(&self, sym: Symbol) -> bool {
        self.all_unstable || self.entries.get(&sym).is_some_and(|e| e.unstable)
    }

    fn unstable_witness(&self, sym: Symbol) -> Option<CondWitness> {
        self.entries.get(&sym).and_then(|e| e.unstable_witness).or(self.all_unstable_witness)
    }
}

/// Kind of inclusion directive encountered during raw lexing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IncDirKind {
    Include,
    IncludeNext,
    Import,
    Embed,
}

/// Token/directive events collected during Pass 1 for a single user instance.
enum ScanEvent {
    Cond { hash: Loc, cond_ix: CondIx },
    Include { hash: Loc, kind: IncDirKind, is_header_name: bool, operand_idents: Vec<Symbol> },
    InertDir { hash: Loc },
    NonInertDir { hash: Loc },
    Ident { span: Span, sym: Symbol },
    Punct { punct: Punct },
    StringTok { pragma_inert: bool },
    OtherTok,
    LexError { at: Loc },
}

/// Temporary Pass-1 scan output for one user file instance.
struct RawInstance {
    base: Loc,
    row_mismatch: bool,
    events: Vec<ScanEvent>,
}

/// Finalized query-time facts for one user file instance.
struct InstanceScan {
    /// True if `pp.conds()` rows did not match re-lexed conditional directives.
    row_mismatch: bool,
    /// R1 + R2 + R3 hazards, sorted by `at` (strictly before `query_at`).
    hazards: Vec<Hazard>,
    /// All directive locations in source order (for H1).
    dirs: Vec<DirLoc>,
    /// Conditional rows in source order with their `boundary_ok` bits (for H2).
    cond_rows: Vec<CondRowRecord>,
    /// Fast lookup from `CondIx` to `boundary_ok` (for H2 chain walks).
    cond_boundary: FxHashMap<CondIx, bool>,
    /// Closed conditional chains `(opener_hash, endif_hash)` in this instance.
    closed_chains: Vec<ClosedChain>,
    /// All macro mentions in running text in source order (for H3).
    mentions: Vec<MentionRecord>,
    /// Entered non-TU-system child inclusions in source order (for H4).
    entered_children: Vec<EnteredChild>,
    /// Whether this instance's effective last running-text token is a
    /// declaration boundary (`;`, `}`, `EndsAtBoundary`, or none).
    ends_at_boundary: bool,
    /// Top-level raw brace balance (for live `#include` inside a conditional arm).
    top_brace_depth: i32,
    top_brace_min: i32,
    /// True if top-level live text had any `Hot` mention without a fixed brace delta.
    has_opaque_top_hot: bool,
}

impl InstanceScan {
    fn first_hazard_before(&self, at: Loc) -> Option<PlacementReason> {
        if self.row_mismatch {
            return Some(PlacementReason::UnknownText);
        }
        self.hazards.first().filter(|h| h.at < at).map(|h| reason_for(h.witness))
    }

    fn first_hazard_any(&self) -> Option<Hazard> {
        if self.row_mismatch {
            return Some(Hazard { at: Loc::INVALID, witness: None });
        }
        self.hazards.first().copied()
    }

    fn is_inside_closed_chain_in(&self, loc: Loc, g_lo: Loc, g_hi: Loc) -> bool {
        self.closed_chains.iter().any(|c| {
            g_lo <= c.opener_hash
                && c.opener_hash < loc
                && loc < c.endif_hash
                && c.endif_hash < g_hi
        })
    }
}

/// One file instance queued for Pass-1 lexing.
struct ScanTarget {
    file: FileId,
    base: Loc,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_tested: Vec<Symbol>,
}

/// Lazily built, cached configuration-scope index for a finished unit.
pub(crate) struct ConfigScopeIndex {
    /// True when the unit imported a BMI / module image whose macro text is
    /// not present in source buffers (R3 fail-closed).
    has_bmi_image: bool,
    /// Finalized per-instance scans keyed by instance base `Loc`.
    instances: FxHashMap<Loc, InstanceScan>,
    /// Instance bases skipped as TU-scope system headers (A2).
    tu_system_instances: FxHashSet<Loc>,
}

impl ConfigScopeIndex {
    #[allow(clippy::too_many_lines)]
    fn build(ast: &Ast, sm: &SourceManager, pp: &PpRecord, index: &PlacementIndex) -> Self {
        let Some(opts) = ast.placement_lex_options else {
            return Self {
                has_bmi_image: true,
                instances: FxHashMap::default(),
                tu_system_instances: FxHashSet::default(),
            };
        };

        let has_bmi_image = !pp.images().is_empty();

        // Pre-bucket `pp.conds()` by instance base `Loc`.
        let mut conds_by_base: FxHashMap<Loc, Vec<CondIx>> = FxHashMap::default();
        for (i, row) in pp.conds().iter().enumerate() {
            if let Some((b, _)) = sm.entry_bounds(row.hash) {
                conds_by_base.entry(b).or_default().push(CondIx::from_index(i));
            }
        }

        // Map `#include` directive expansion `#` Loc -> index in `pp.incs()`.
        let mut inc_by_hash: FxHashMap<Loc, usize> = FxHashMap::default();
        for (i, inc) in pp.incs().iter().enumerate() {
            if inc.kind != IncKind::CommandLine && inc.kind != IncKind::HeaderImport {
                inc_by_hash.entry(sm.expansion_loc(inc.hash)).or_insert(i);
            }
        }

        // Track prefix main files and command-line `-include` bases.
        let prefix_set: FxHashSet<Loc> =
            pp.prefix_main_files().iter().map(|&f| sm.loc(f, 0)).collect();
        let mut cmdline_bases: FxHashSet<Loc> = FxHashSet::default();
        for inc in pp.incs() {
            if inc.kind == IncKind::CommandLine
                && let IncOutcome::Entered { base } = inc.outcome
            {
                cmdline_bases.insert(base);
            }
        }

        let interner = Interner::new();
        let mut table = NameTable::new();

        // Pass 1a: lex `<built-in>` virtual buffers (A3: all defs/undefs unstable).
        for file in sm.file_ids() {
            if sm.is_virtual(file) && sm.file_name(file) == "<built-in>" {
                lex_builtin_buffer(sm, &interner, file, opts, &mut table);
            }
        }

        // Collect all user and TU-scope system-header instances to lex in Pass 1b.
        let mut to_scan: Vec<ScanTarget> = Vec::new();
        let mut sys_to_scan: Vec<ScanTarget> = Vec::new();
        let mut seen_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut tu_system_instances: FxHashSet<Loc> = FxHashSet::default();

        if let Some(main) = pp.main_file() {
            let base = sm.loc(main, 0);
            if seen_bases.insert(base) {
                to_scan.push(ScanTarget {
                    file: main,
                    base,
                    in_prefix: false,
                    enclosing_non_guard: None,
                    enclosing_tested: Vec::new(),
                });
            }
        }
        for &pf in pp.prefix_main_files() {
            let base = sm.loc(pf, 0);
            if sm.is_in_system_header(base) {
                if tu_system_instances.insert(base) {
                    sys_to_scan.push(ScanTarget {
                        file: pf,
                        base,
                        in_prefix: true,
                        enclosing_non_guard: None,
                        enclosing_tested: Vec::new(),
                    });
                }
            } else if seen_bases.insert(base) {
                to_scan.push(ScanTarget {
                    file: pf,
                    base,
                    in_prefix: true,
                    enclosing_non_guard: None,
                    enclosing_tested: Vec::new(),
                });
            }
        }
        for inc in pp.incs() {
            if inc.kind == IncKind::Embed {
                continue;
            }
            let (Some(file), IncOutcome::Entered { base }) = (inc.file, inc.outcome) else {
                continue;
            };
            let in_prefix =
                is_in_prefix_chain(sm, index, &prefix_set, &cmdline_bases, inc.kind, base);
            let (enclosing_non_guard, enclosing_tested) =
                enclosing_non_guard_on_include_stack(sm, pp, index, &interner, opts, base);
            if is_tu_system_header(sm, index, inc.kind, inc.hash, base) {
                if tu_system_instances.insert(base) {
                    sys_to_scan.push(ScanTarget {
                        file,
                        base,
                        in_prefix,
                        enclosing_non_guard,
                        enclosing_tested,
                    });
                }
                continue;
            }
            if !seen_bases.insert(base) {
                continue;
            }
            to_scan.push(ScanTarget {
                file,
                base,
                in_prefix,
                enclosing_non_guard,
                enclosing_tested,
            });
        }

        // Pass 1b (system): read TU-scope system-header `#define`/`#undef`/
        // `push_macro`/`pop_macro` directives into `NameTable` (without R1
        // arm checks; A2 still trusts their internal balance).
        for t in sys_to_scan {
            let expected = conds_by_base.get(&t.base).map_or(&[][..], Vec::as_slice);
            lex_system_header_into_table(
                sm,
                pp,
                &interner,
                t.file,
                t.base,
                opts,
                t.in_prefix,
                t.enclosing_non_guard,
                &t.enclosing_tested,
                expected,
                &mut table,
            );
        }

        // Pass 1b (user): lex every user instance, cross-check `pp.conds()`, populate NameTable.
        let mut raw_instances: Vec<RawInstance> = Vec::with_capacity(to_scan.len());
        for t in to_scan {
            let expected = conds_by_base.get(&t.base).map_or(&[][..], Vec::as_slice);
            let raw = lex_user_instance(
                sm,
                pp,
                &interner,
                t.file,
                t.base,
                opts,
                t.in_prefix,
                t.enclosing_non_guard,
                &t.enclosing_tested,
                expected,
                &mut table,
            );
            raw_instances.push(raw);
        }

        // Propagate conditional witnesses for macros whose bodies contain
        // `push_macro`/`pop_macro` strings when mentioned inside a conditional arm.
        attach_pragma_macro_witnesses(pp, &raw_instances, &mut table);

        // Fixpoint closure + live paste set `P`.
        table.finalize(&interner, ast.symbols(), pp.pasted_idents());

        // Pass 2: finalize instances in DESCENDING `base` order so every
        // entered child inclusion is already finalized when its parent runs.
        raw_instances.sort_unstable_by_key(|b| std::cmp::Reverse(b.base));
        let mut instances: FxHashMap<Loc, InstanceScan> = FxHashMap::default();
        let pragma_op_sym = interner.intern("_Pragma");
        for raw in &raw_instances {
            let base = raw.base;
            let scan = analyze_instance(
                sm,
                pp,
                index,
                &table,
                pragma_op_sym,
                &inc_by_hash,
                &tu_system_instances,
                &instances,
                raw,
            );
            instances.insert(base, scan);
        }

        // Fail closed on any live macro expansion in a user instance whose name
        // has no read definition in `NameTable` (unclosed definition set).
        add_unclosed_live_expansion_hazards(
            sm,
            &interner,
            opts,
            &table,
            &tu_system_instances,
            &mut instances,
        );

        Self { has_bmi_image, instances, tu_system_instances }
    }
}

/// Entry point called from `placement_admissible_with_base` after `check_gap`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_config_scope(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    opening: DeclId,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    check_includers: bool,
) -> Result<(), PlacementReason> {
    let cs = index.config_scope(|| ConfigScopeIndex::build(ast, sm, pp, index));
    if cs.has_bmi_image {
        return Err(PlacementReason::UnknownText);
    }

    // R1 + R2 + R3 for `[base, at)` in the queried instance.
    check_instance_before(cs, base, at)?;

    // R4 for `at` itself: gap `G = [at_gap_lo, at)`.
    check_gap_r4(pp, cs, base, at_gap_lo, at)?;

    // R4 for every enclosing namespace opening `O` of `at`.
    check_enclosing_openings_r4(ast, sm, pp, index, cs, opening)?;

    if !check_includers {
        return Ok(());
    }

    // Walk up the includer chain to the translation-unit root.
    let mut cur_base = base;
    while let Some(inc) = index.sources.entries.get(&cur_base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur_base) else {
            break;
        };
        let is_builtin = sm
            .offset_of(parent_base)
            .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>");
        if is_builtin {
            break;
        }
        check_instance_before(cs, parent_base, hash)?;
        // R4 for the `#include` site on the includer path.
        let prev_sib = index.neighbours(ast.tu, parent_base, hash).0;
        let g_lo = prev_sib.map_or(parent_base, |m| m.span.hi);
        check_gap_r4(pp, cs, parent_base, g_lo, hash)?;
        cur_base = parent_base;
    }

    // Check prior main files replaced by `enter_next_main_file` (PCH snapshot
    // prefix files) and `-include` command-line forced headers entered before
    // the current root file.
    for &prefix_file in pp.prefix_main_files() {
        let Some(len) = sm.file_len(prefix_file) else { continue };
        let pbase = sm.loc(prefix_file, 0);
        if pbase == cur_base || cs.tu_system_instances.contains(&pbase) {
            continue;
        }
        check_prefix_instance(cs, pbase, pbase.with_offset(len))?;
    }
    for inc in pp.incs() {
        if inc.kind != IncKind::CommandLine {
            continue;
        }
        let (Some(cmd_file), IncOutcome::Entered { base: cmd_base }) = (inc.file, inc.outcome)
        else {
            continue;
        };
        if cmd_base == cur_base {
            break;
        }
        if cs.tu_system_instances.contains(&cmd_base) {
            continue;
        }
        let Some(len) = sm.file_len(cmd_file) else { continue };
        check_prefix_instance(cs, cmd_base, cmd_base.with_offset(len))?;
    }

    Ok(())
}

fn check_prefix_instance(
    cs: &ConfigScopeIndex,
    base: Loc,
    end: Loc,
) -> Result<(), PlacementReason> {
    check_instance_before(cs, base, end)?;
    if !cs.tu_system_instances.contains(&base)
        && let Some(inst) = cs.instances.get(&base)
        && !inst.ends_at_boundary
    {
        return Err(PlacementReason::UnknownText);
    }
    Ok(())
}

fn check_instance_before(cs: &ConfigScopeIndex, base: Loc, at: Loc) -> Result<(), PlacementReason> {
    if cs.tu_system_instances.contains(&base) {
        return Ok(());
    }
    let Some(inst) = cs.instances.get(&base) else {
        return Err(PlacementReason::UnknownText);
    };
    if let Some(err) = inst.first_hazard_before(at) {
        return Err(err);
    }
    Ok(())
}

/// R4 (H1–H4) for every enclosing namespace opening `O` of `at`.
fn check_enclosing_openings_r4(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opening: DeclId,
) -> Result<(), PlacementReason> {
    let mut cur = opening;
    while cur != ast.tu {
        let Some(def) = ast.decl_extents.namespace_def(ast, cur) else {
            break;
        };
        if def.component_index > 0 {
            cur = def.first_decl;
            continue;
        }
        let Some(ext) = ast.decl_extents.get(cur) else {
            return Err(PlacementReason::UnknownText);
        };
        let head_lo = opening_edge(sm, ext.full.lo, false);
        let lbrace_lo = opening_edge(sm, def.lbrace, false);
        let lbrace_hi = opening_edge(sm, def.lbrace, true);
        let Some((o_base, _)) = sm.entry_bounds(head_lo) else {
            return Err(PlacementReason::UnknownText);
        };
        if sm.same_entry_distance(head_lo, lbrace_lo).is_none() {
            return Err(PlacementReason::OpeningSpansFiles);
        }
        let Some(inst) = cs.instances.get(&o_base) else {
            return Err(PlacementReason::UnknownText);
        };
        if inst.row_mismatch {
            return Err(PlacementReason::UnknownText);
        }

        // H1: no directive between `O`'s first token and its `{`.
        let d_start = inst.dirs.partition_point(|d| d.hash < head_lo);
        if let Some(d) = inst.dirs.get(d_start)
            && d.hash < lbrace_lo
        {
            return Err(reason_for(d.witness));
        }

        // Compute `G = [g_lo, g_hi)` for opening `O`.
        let parent_body_lo = match index.scope_at(head_lo) {
            Some(PlacementScope::Namespace(_, pbody)) => pbody.lo,
            Some(PlacementScope::LinkageOrExport) => {
                return Err(PlacementReason::InsideLinkageOrExport);
            }
            Some(PlacementScope::SpansFiles) => return Err(PlacementReason::OpeningSpansFiles),
            None => o_base,
        };
        let prev_sib = index
            .neighbours(def.parent, o_base, head_lo)
            .0
            .filter(|m| m.decl != cur && m.span.hi <= head_lo);
        let g_lo = prev_sib.map_or(parent_body_lo, |m| m.span.hi).max(o_base);
        // When `{` itself came from a macro invocation (e.g. `BEGIN_V`),
        // extend `g_hi` past the invocation so H3 inspects that mention too.
        let g_hi = if def.lbrace.is_macro() { lbrace_hi } else { lbrace_lo };
        check_gap_r4(pp, cs, o_base, g_lo, g_hi)?;

        cur = def.parent;
    }
    Ok(())
}

/// Checks R4 rules H2, H3, and H4 on gap `[g_lo, g_hi)` within instance `base`.
fn check_gap_r4(
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    base: Loc,
    g_lo: Loc,
    g_hi: Loc,
) -> Result<(), PlacementReason> {
    if cs.tu_system_instances.contains(&base) {
        return Ok(());
    }
    let Some(inst) = cs.instances.get(&base) else {
        return Err(PlacementReason::UnknownText);
    };
    if inst.row_mismatch {
        return Err(PlacementReason::UnknownText);
    }
    if g_hi <= g_lo {
        return Ok(());
    }

    // H2: every conditional chain with a directive in `G` has ALL its
    // conditional directives before `g_hi` at a declaration boundary.
    let c_start = inst.cond_rows.partition_point(|r| r.hash < g_lo);
    let mut checked_chains: FxHashSet<CondIx> = FxHashSet::default();
    for r in &inst.cond_rows[c_start..] {
        if r.hash >= g_hi {
            break;
        }
        let chain = pp.cond(r.cond_ix).opener().unwrap_or(r.cond_ix);
        if !checked_chains.insert(chain) {
            continue;
        }
        let mut cur = Some(chain);
        while let Some(c) = cur {
            let crow = pp.cond(c);
            if crow.hash >= g_hi {
                break;
            }
            if !inst.cond_boundary.get(&c).copied().unwrap_or(false) {
                return Err(PlacementReason::ConditionalArmChangesScope { chain, arm: c });
            }
            cur = crow.next();
        }
    }

    // H3: every mention in `G` not inside a chain closed within `G` is stable.
    let m_start = inst.mentions.partition_point(|m| m.lo < g_lo);
    for m in &inst.mentions[m_start..] {
        if m.lo >= g_hi {
            break;
        }
        if m.unstable && !inst.is_inside_closed_chain_in(m.lo, g_lo, g_hi) {
            return Err(reason_for(m.witness));
        }
    }

    // H4: every entered user `#include` in `G` (outside a closed chain in `G`)
    // must end at a declaration boundary (`;`, `}`, `EndsAtBoundary`, or empty).
    let i_start = inst.entered_children.partition_point(|ch| ch.hash < g_lo);
    for ch in &inst.entered_children[i_start..] {
        if ch.hash >= g_hi {
            break;
        }
        if inst.is_inside_closed_chain_in(ch.hash, g_lo, g_hi) {
            continue;
        }
        let Some(child) = cs.instances.get(&ch.child_base) else {
            return Err(PlacementReason::UnknownText);
        };
        if !child.ends_at_boundary {
            return Err(PlacementReason::UnknownText);
        }
    }

    Ok(())
}

fn opening_edge(sm: &SourceManager, at: Loc, end: bool) -> Loc {
    if at.is_macro() {
        let span = sm.expansion_span(at);
        if end { span.hi } else { span.lo }
    } else {
        at
    }
}

/// Returns true iff an entered inclusion is a system header entered at TU scope
/// (Assumption A2).
fn is_tu_system_header(
    sm: &SourceManager,
    index: &PlacementIndex,
    kind: IncKind,
    inc_hash: Loc,
    base: Loc,
) -> bool {
    if !sm.is_in_system_header(base) {
        return false;
    }
    if kind == IncKind::CommandLine {
        return true;
    }
    let mut site = sm.expansion_loc(inc_hash);
    loop {
        if index.lexical_opening_at(site).is_some() {
            return false;
        }
        let Some((parent_base, _)) = sm.entry_bounds(site) else {
            return true;
        };
        let Some(parent_inc) = index.sources.entries.get(&parent_base) else {
            return true;
        };
        site = sm.expansion_loc(parent_inc.lo);
    }
}

/// Returns true iff `base` is a `-include` / PCH prefix file or included from one.
fn is_in_prefix_chain(
    sm: &SourceManager,
    index: &PlacementIndex,
    prefix_set: &FxHashSet<Loc>,
    cmdline_bases: &FxHashSet<Loc>,
    kind: IncKind,
    mut base: Loc,
) -> bool {
    if kind == IncKind::CommandLine || prefix_set.contains(&base) || cmdline_bases.contains(&base) {
        return true;
    }
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        if prefix_set.contains(&parent_base) || cmdline_bases.contains(&parent_base) {
            return true;
        }
        base = parent_base;
    }
    false
}

/// Walks the entire includer chain above `base` and returns:
/// - the innermost enclosing non-guard conditional `(chain, arm)` if any, and
/// - every macro name whose definedness was tested by any enclosing non-guard
///   conditional on the include stack (for overridable-default detection).
fn enclosing_non_guard_on_include_stack(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    interner: &Interner,
    opts: LexOptions,
    mut base: Loc,
) -> (Option<CondWitness>, Vec<Symbol>) {
    let mut witness = None;
    let mut tested = Vec::new();
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        for c in condition_stack(sm, pp, parent_base, hash) {
            if let Some(opener) = pp.cond(c).opener()
                && !pp.cond(opener).is_guard()
            {
                if witness.is_none() {
                    witness = Some((opener, c));
                }
                // Walk chain from `opener` through `c` to collect tested names.
                let mut cur = Some(opener);
                while let Some(arm) = cur {
                    let crow = pp.cond(arm);
                    collect_tested_names_from_span(
                        sm,
                        interner,
                        opts,
                        crow.kind(),
                        crow.condition(),
                        &mut tested,
                    );
                    if arm == c {
                        break;
                    }
                    cur = crow.next();
                }
            }
        }
        base = parent_base;
    }
    (witness, tested)
}

fn collect_tested_names_from_span(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    ck: CondKind,
    cond_span: Span,
    out: &mut Vec<Symbol>,
) {
    if !cond_span.is_valid() || cond_span.lo >= cond_span.hi {
        return;
    }
    let (Some((file, lo)), Some((_, hi))) =
        (sm.offset_of(cond_span.lo), sm.offset_of(cond_span.hi))
    else {
        return;
    };
    let Some((base, _)) = sm.entry_bounds(cond_span.lo) else { return };
    let mut lexer = Lexer::new_in_range(sm, interner, file, lo..hi, base, opts);
    lexer.set_in_directive(true);
    for sym in scan_cond_tested_names(&mut lexer, interner, ck) {
        if !out.contains(&sym) {
            out.push(sym);
        }
    }
}

/// Active Pass-1 conditional frame tracking guard status and tested macro names.
struct Pass1CondFrame {
    chain: CondIx,
    cur_arm: CondIx,
    is_guard: bool,
    tested_names: Vec<Symbol>,
}

fn current_non_guard_witness(
    stack: &[Pass1CondFrame],
    outer: Option<CondWitness>,
) -> Option<CondWitness> {
    stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm)).or(outer)
}

fn overridable_default_witness(
    stack: &[Pass1CondFrame],
    outer: Option<CondWitness>,
    outer_tested: &[Symbol],
    name: Symbol,
) -> Option<CondWitness> {
    if let Some(f) = stack.iter().rev().find(|f| !f.is_guard && f.tested_names.contains(&name)) {
        return Some((f.chain, f.cur_arm));
    }
    if outer_tested.contains(&name) {
        return outer;
    }
    None
}

/// Pass 1b (system): stream a TU-scope system header into `NameTable`
/// (collecting `#define`, `#undef`, `#pragma push_macro`/`pop_macro`, and
/// `_Pragma` strings with conditional tagging, without allocating `ScanEvent`s
/// or running R1 arm checks).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn lex_system_header_into_table(
    sm: &SourceManager,
    pp: &PpRecord,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_tested: &[Symbol],
    expected_conds: &[CondIx],
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut cond_cursor = 0usize;
    let mut cond_stack: Vec<Pass1CondFrame> = Vec::new();

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            let hash = tok.span.lo;
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            if let TokKind::Identifier(id) = dir_tok.kind {
                let kw = interner.as_str(id);
                if let Some(ck) = parse_cond_kind(kw) {
                    let tested = scan_cond_tested_names(&mut lexer, interner, ck);
                    if let Some(&cix) = expected_conds.get(cond_cursor)
                        && pp.cond(cix).hash == hash
                        && pp.cond(cix).kind() == ck
                    {
                        cond_cursor += 1;
                        update_pass1_cond_stack(pp, cix, ck, tested, &mut cond_stack);
                    }
                } else {
                    match kw {
                        "define" => {
                            let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                            let _ = parse_define_into_table(
                                sm,
                                interner,
                                &mut lexer,
                                opts,
                                table,
                                in_prefix || ng.is_some(),
                                ng,
                                &cond_stack,
                                enclosing_non_guard,
                                enclosing_tested,
                            );
                        }
                        "undef" => {
                            let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                            let target = lexer.next();
                            if let TokKind::Identifier(sym) = target.kind {
                                table.mark_unstable(sym, ng);
                            }
                            consume_to_eod(&mut lexer, target.kind);
                        }
                        "pragma" => {
                            let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                            let _ =
                                scan_pragma_directive(sm, interner, &mut lexer, opts, table, ng);
                        }
                        "error" | "warning" => {
                            consume_to_eod(&mut lexer, dir_tok.kind);
                            let _ = lexer.take_diagnostics();
                        }
                        _ => consume_to_eod(&mut lexer, dir_tok.kind),
                    }
                }
            } else {
                consume_to_eod(&mut lexer, dir_tok.kind);
            }
            lexer.set_in_directive(false);
            continue;
        }
        match tok.kind {
            TokKind::Identifier(sym) => {
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                    table.mark_all_unstable(ng);
                }
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                inspect_string_for_pragma_macro(sm, interner, tok, opts, table, ng, None);
            }
            _ => {}
        }
    }
}

/// Pass 1a: lex a `<built-in>` virtual buffer, marking every `#define` and
/// `#undef` unstable (Assumption A3).
fn lex_builtin_buffer(
    sm: &SourceManager,
    interner: &Interner,
    file: FileId,
    opts: LexOptions,
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let base = sm.loc(file, 0);
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            let name_tok = lexer.next();
            if let TokKind::Identifier(id) = name_tok.kind {
                match interner.as_str(id) {
                    "define" => {
                        parse_define_into_table(
                            sm,
                            interner,
                            &mut lexer,
                            opts,
                            table,
                            true,
                            None,
                            &[],
                            None,
                            &[],
                        );
                    }
                    "undef" => {
                        let target = lexer.next();
                        if let TokKind::Identifier(sym) = target.kind {
                            table.mark_unstable(sym, None);
                        }
                        consume_to_eod(&mut lexer, target.kind);
                    }
                    "pragma" => {
                        scan_pragma_directive(sm, interner, &mut lexer, opts, table, None);
                    }
                    _ => consume_to_eod(&mut lexer, name_tok.kind),
                }
            } else {
                consume_to_eod(&mut lexer, name_tok.kind);
            }
            lexer.set_in_directive(false);
        }
    }
}

/// Pass 1b: lex a user file instance, cross-check every conditional directive
/// against `expected_conds`, populate `NameTable`, and collect `ScanEvent`s.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn lex_user_instance(
    sm: &SourceManager,
    pp: &PpRecord,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_tested: &[Symbol],
    expected_conds: &[CondIx],
    table: &mut NameTable,
) -> RawInstance {
    let Some(len) = sm.file_len(file) else {
        return RawInstance { base, row_mismatch: true, events: Vec::new() };
    };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut events = Vec::new();
    let mut cond_cursor = 0usize;
    let mut row_mismatch = false;
    // Active conditional stack for tagging `#define`/`#undef`/`#pragma` instability.
    let mut cond_stack: Vec<Pass1CondFrame> = Vec::new();

    loop {
        let tok = lexer.next();
        drain_lex_errors(&mut lexer, &mut events);
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            let hash = tok.span.lo;
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            match dir_tok.kind {
                TokKind::Eod | TokKind::Eof => {
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::PpNumber => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::Identifier(id) => {
                    let kw = interner.as_str(id);
                    if let Some(ck) = parse_cond_kind(kw) {
                        let tested = scan_cond_tested_names(&mut lexer, interner, ck);
                        if let Some(&cix) = expected_conds.get(cond_cursor)
                            && pp.cond(cix).hash == hash
                            && pp.cond(cix).kind() == ck
                        {
                            cond_cursor += 1;
                            update_pass1_cond_stack(pp, cix, ck, tested, &mut cond_stack);
                            events.push(ScanEvent::Cond { hash, cond_ix: cix });
                        } else {
                            row_mismatch = true;
                        }
                    } else {
                        match kw {
                            "define" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let ok = parse_define_into_table(
                                    sm,
                                    interner,
                                    &mut lexer,
                                    opts,
                                    table,
                                    in_prefix || ng.is_some(),
                                    ng,
                                    &cond_stack,
                                    enclosing_non_guard,
                                    enclosing_tested,
                                );
                                if ok {
                                    events.push(ScanEvent::InertDir { hash });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "undef" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let target = lexer.next();
                                if let TokKind::Identifier(sym) = target.kind {
                                    table.mark_unstable(sym, ng);
                                }
                                consume_to_eod(&mut lexer, target.kind);
                                events.push(ScanEvent::InertDir { hash });
                            }
                            "include" | "include_next" | "import" | "embed" => {
                                let ik = match kw {
                                    "include" => IncDirKind::Include,
                                    "include_next" => IncDirKind::IncludeNext,
                                    "import" => IncDirKind::Import,
                                    _ => IncDirKind::Embed,
                                };
                                let (is_header_name, operand_idents) =
                                    scan_include_operand(&mut lexer);
                                events.push(ScanEvent::Include {
                                    hash,
                                    kind: ik,
                                    is_header_name,
                                    operand_idents,
                                });
                            }
                            "pragma" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let inert = scan_pragma_directive(
                                    sm, interner, &mut lexer, opts, table, ng,
                                );
                                if inert {
                                    events.push(ScanEvent::InertDir { hash });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "error" | "warning" => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                // Discard lex diagnostics produced by free-form
                                // `#error`/`#warning` prose (e.g. apostrophes).
                                let _ = lexer.take_diagnostics();
                                events.push(ScanEvent::InertDir { hash });
                            }
                            "line" => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::InertDir { hash });
                            }
                            _ => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::NonInertDir { hash });
                            }
                        }
                    }
                }
                _ => {
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::NonInertDir { hash });
                }
            }
            lexer.set_in_directive(false);
            drain_lex_errors(&mut lexer, &mut events);
            continue;
        }

        // Running-text token.
        match tok.kind {
            TokKind::Identifier(sym) => {
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                    table.mark_all_unstable(ng);
                }
                events.push(ScanEvent::Ident { span: tok.span, sym });
            }
            TokKind::Punct(punct) => {
                events.push(ScanEvent::Punct { punct });
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                inspect_string_for_pragma_macro(sm, interner, tok, opts, table, ng, None);
                let pragma_inert = decode_simple_string_literal(sm, tok, opts)
                    .is_some_and(|d| is_inert_u_pragma_decoded(&d));
                events.push(ScanEvent::StringTok { pragma_inert });
            }
            TokKind::Unknown => {
                events.push(ScanEvent::LexError { at: tok.span.lo });
            }
            _ => {
                events.push(ScanEvent::OtherTok);
            }
        }
    }

    if cond_cursor != expected_conds.len() {
        row_mismatch = true;
    }

    RawInstance { base, row_mismatch, events }
}

/// Attaches a conditional witness to any macro targeted by a `push_macro` /
/// `pop_macro` string literal inside a macro body (e.g. `#define DO_POP
/// _Pragma("pop_macro(\"BEGIN_V\")")`) when that macro is mentioned inside a
/// non-guard conditional arm.
fn attach_pragma_macro_witnesses(pp: &PpRecord, raws: &[RawInstance], table: &mut NameTable) {
    let has_any = table.entries.values().any(|e| !e.pragma_targets.is_empty());
    if !has_any {
        return;
    }
    for raw in raws {
        let mut stack: Vec<Pass1CondFrame> = Vec::new();
        for ev in &raw.events {
            match *ev {
                ScanEvent::Cond { cond_ix, .. } => {
                    let ck = pp.cond(cond_ix).kind();
                    update_pass1_cond_stack(pp, cond_ix, ck, Vec::new(), &mut stack);
                }
                ScanEvent::Ident { sym, .. } => {
                    if let Some(f) = stack.iter().rev().find(|f| !f.is_guard)
                        && let Some(targets) = table
                            .entries
                            .get(&sym)
                            .filter(|e| !e.pragma_targets.is_empty())
                            .map(|e| e.pragma_targets.clone())
                    {
                        for t in targets {
                            table.mark_unstable(t, Some((f.chain, f.cur_arm)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Scans a conditional directive's condition tokens to EOD and returns every
/// macro name whose definedness is tested (`#ifndef N`, `#elifndef N`,
/// `#ifdef N`, `#elifdef N`, or `defined(N)` / `defined N` inside `#if`/`#elif`).
fn scan_cond_tested_names(lexer: &mut Lexer<'_>, interner: &Interner, ck: CondKind) -> Vec<Symbol> {
    let mut out = Vec::new();
    match ck {
        CondKind::Ifdef | CondKind::Ifndef | CondKind::Elifdef | CondKind::Elifndef => {
            let t = lexer.next();
            if let TokKind::Identifier(sym) = t.kind {
                out.push(sym);
            }
            consume_to_eod(lexer, t.kind);
        }
        CondKind::If | CondKind::Elif => loop {
            let t = lexer.next();
            match t.kind {
                TokKind::Eod | TokKind::Eof => break,
                TokKind::Identifier(id) if interner.as_str(id) == "defined" => {
                    let next = lexer.next();
                    match next.kind {
                        TokKind::Identifier(sym) => {
                            if !out.contains(&sym) {
                                out.push(sym);
                            }
                        }
                        TokKind::Punct(Punct::LParen) => {
                            let inner = lexer.next();
                            if let TokKind::Identifier(sym) = inner.kind
                                && !out.contains(&sym)
                            {
                                out.push(sym);
                            }
                            if matches!(inner.kind, TokKind::Eod | TokKind::Eof) {
                                break;
                            }
                        }
                        TokKind::Eod | TokKind::Eof => break,
                        _ => {}
                    }
                }
                _ => {}
            }
        },
        CondKind::Else | CondKind::Endif => {
            consume_to_eod(lexer, TokKind::Other('#'));
        }
    }
    out
}

fn update_pass1_cond_stack(
    pp: &PpRecord,
    cix: CondIx,
    ck: CondKind,
    tested: Vec<Symbol>,
    stack: &mut Vec<Pass1CondFrame>,
) {
    match ck {
        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
            let is_guard = pp.cond(cix).is_guard();
            stack.push(Pass1CondFrame { chain: cix, cur_arm: cix, is_guard, tested_names: tested });
        }
        CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef => {
            if let Some(top) = stack.last_mut() {
                top.cur_arm = cix;
                for sym in tested {
                    if !top.tested_names.contains(&sym) {
                        top.tested_names.push(sym);
                    }
                }
            }
        }
        CondKind::Else => {
            if let Some(top) = stack.last_mut() {
                top.cur_arm = cix;
            }
        }
        CondKind::Endif => {
            let _ = stack.pop();
        }
    }
}

fn parse_cond_kind(kw: &str) -> Option<CondKind> {
    match kw {
        "if" => Some(CondKind::If),
        "ifdef" => Some(CondKind::Ifdef),
        "ifndef" => Some(CondKind::Ifndef),
        "elif" => Some(CondKind::Elif),
        "elifdef" => Some(CondKind::Elifdef),
        "elifndef" => Some(CondKind::Elifndef),
        "else" => Some(CondKind::Else),
        "endif" => Some(CondKind::Endif),
        _ => None,
    }
}

fn drain_lex_errors(lexer: &mut Lexer<'_>, events: &mut Vec<ScanEvent>) {
    for diag in lexer.take_diagnostics() {
        if diag.kind.severity() == LexSeverity::Error {
            events.push(ScanEvent::LexError { at: diag.span.lo });
        }
    }
}

fn consume_to_eod(lexer: &mut Lexer<'_>, last: TokKind) {
    if matches!(last, TokKind::Eod | TokKind::Eof) {
        return;
    }
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
    }
}

fn scan_include_operand(lexer: &mut Lexer<'_>) -> (bool, Vec<Symbol>) {
    lexer.set_mode(LexMode::HeaderName);
    let first = lexer.next();
    lexer.set_mode(LexMode::Normal);
    if matches!(first.kind, TokKind::Eod | TokKind::Eof) {
        return (false, Vec::new());
    }
    if first.kind == TokKind::HeaderName {
        consume_to_eod(lexer, first.kind);
        return (true, Vec::new());
    }
    let mut idents = Vec::new();
    let mut cur = first;
    loop {
        if let TokKind::Identifier(sym) = cur.kind {
            idents.push(sym);
        }
        if matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        cur = lexer.next();
    }
    (false, idents)
}

/// Parses a `#define` line (after `define`) into `NameTable`.
/// Returns `true` if well-formed enough to be treated as an inert `#define`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn parse_define_into_table(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    unstable_def: bool,
    witness: Option<CondWitness>,
    cond_stack: &[Pass1CondFrame],
    outer_witness: Option<CondWitness>,
    outer_tested: &[Symbol],
) -> bool {
    let name_tok = lexer.next();
    let TokKind::Identifier(name) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return false;
    };
    let ov_witness = overridable_default_witness(cond_stack, outer_witness, outer_tested, name);
    let unstable_def = unstable_def || ov_witness.is_some();
    let witness = ov_witness.or(witness);

    let mut cur = lexer.next();
    let mut func_like = false;
    let mut variadic = false;
    let mut params: Vec<Symbol> = Vec::new();

    if cur.kind == TokKind::Punct(Punct::LParen) && !cur.flags.contains(TokFlags::LEADING_SPACE) {
        func_like = true;
        let mut closed = false;
        loop {
            let p = lexer.next();
            match p.kind {
                TokKind::Punct(Punct::RParen) => {
                    closed = true;
                    break;
                }
                TokKind::Identifier(psym) => {
                    params.push(psym);
                }
                TokKind::Punct(Punct::Ellipsis) => {
                    variadic = true;
                }
                TokKind::Eod | TokKind::Eof => {
                    break;
                }
                _ => {}
            }
        }
        if !closed {
            return false;
        }
        cur = lexer.next();
    }

    let mut tokens: Vec<CanonTok> = Vec::new();
    let mut body_refs: Vec<Symbol> = Vec::new();
    let mut pragma_targets: Vec<Symbol> = Vec::new();
    let mut brace_depth = 0i32;
    let mut brace_min = 0i32;
    let mut has_paste = false;

    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
        match cur.kind {
            TokKind::Identifier(sym) => {
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    table.mark_all_unstable(witness);
                }
                if !params.contains(&sym) && !body_refs.contains(&sym) {
                    body_refs.push(sym);
                }
                tokens.push(CanonTok::Ident(sym));
            }
            TokKind::Punct(p) => {
                match p {
                    Punct::LBrace => brace_depth += 1,
                    Punct::RBrace => {
                        brace_depth -= 1;
                        brace_min = brace_min.min(brace_depth);
                    }
                    Punct::HashHash => has_paste = true,
                    _ => {}
                }
                tokens.push(CanonTok::Punct(p));
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                inspect_string_for_pragma_macro(
                    sm,
                    interner,
                    cur,
                    opts,
                    table,
                    witness,
                    Some(&mut pragma_targets),
                );
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
            _ => {
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
        }
        cur = lexer.next();
    }

    let raw_hot = brace_depth != 0 || brace_min < 0 || has_paste || ov_witness.is_some();
    let canon = CanonDef { func_like, variadic, params, tokens };
    table.record_define(
        name,
        canon,
        raw_hot,
        has_paste,
        body_refs,
        pragma_targets,
        unstable_def,
        witness,
    );
    true
}

/// Scans a `#pragma` line (after `pragma`). Updates `NameTable` for
/// `push_macro`/`pop_macro` and returns `true` iff the pragma is known to be
/// scope-free (for R1 arm inertness).
fn scan_pragma_directive(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
) -> bool {
    let mut toks: Vec<Token> = Vec::new();
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        toks.push(t);
    }
    let Some(first) = toks.first() else {
        return true; // empty `#pragma`
    };
    let TokKind::Identifier(first_id) = first.kind else {
        return false;
    };
    let first_str = interner.as_str(first_id);
    if matches!(first_str, "push_macro" | "pop_macro") {
        // Expect `push_macro ( "NAME" )` (one or more adjacent string literals).
        let parsed = parse_pragma_macro_tokens(sm, &toks[1..], opts);
        if let Some(name) = parsed {
            let sym = interner.intern(&name);
            table.mark_unstable(sym, witness);
        } else {
            table.mark_all_unstable(witness);
        }
        return true;
    }

    // Check whether any remaining token is `push_macro`/`pop_macro` in an
    // unexpected pragma position (e.g. `#pragma clang push_macro(...)`).
    for &t in &toks[1..] {
        if let TokKind::Identifier(id) = t.kind
            && matches!(interner.as_str(id), "push_macro" | "pop_macro")
        {
            table.mark_all_unstable(witness);
        } else if matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            inspect_string_for_pragma_macro(sm, interner, t, opts, table, witness, None);
        }
    }

    let second_str = toks.get(1).and_then(|t| match t.kind {
        TokKind::Identifier(id) => Some(interner.as_str(id)),
        _ => None,
    });
    is_known_scope_free_pragma(first_str, second_str)
}

fn is_known_scope_free_pragma(first: &str, second: Option<&str>) -> bool {
    match first {
        "once" | "warning" | "diagnostic" | "pack" | "message" | "region" | "endregion"
        | "comment" | "STDC" | "ident" | "mark" | "hdrstop" | "system_header" | "intrinsic"
        | "function" | "optimize" | "section" | "init_seg" | "data_seg" | "code_seg"
        | "const_seg" | "bss_seg" | "vtordisp" | "float_control" | "fp_contract"
        | "fenv_access" | "include_alias" | "detect_mismatch" | "deprecated" | "unroll"
        | "nounroll" | "ivdep" => true,
        "GCC" => matches!(
            second,
            Some(
                "diagnostic"
                    | "warning"
                    | "error"
                    | "system_header"
                    | "dependency"
                    | "poison"
                    | "ivdep"
                    | "unroll"
                    | "novector"
                    | "optimize"
                    | "target"
            )
        ),
        "clang" => matches!(
            second,
            Some(
                "diagnostic"
                    | "loop"
                    | "fp"
                    | "optimize"
                    | "section"
                    | "builtin"
                    | "final"
                    | "deprecated"
                    | "denormal_fpenv"
                    | "system_header"
            )
        ),
        _ => false,
    }
}

/// Parses `( "NAME" )` after `#pragma push_macro` / `#pragma pop_macro`.
fn parse_pragma_macro_tokens(
    sm: &SourceManager,
    rest: &[Token],
    opts: LexOptions,
) -> Option<String> {
    if rest.len() < 3 {
        return None;
    }
    if rest.first()?.kind != TokKind::Punct(Punct::LParen)
        || rest.last()?.kind != TokKind::Punct(Punct::RParen)
    {
        return None;
    }
    let mut name = String::new();
    for &t in &rest[1..rest.len() - 1] {
        if !matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            return None;
        }
        let s = decode_simple_string_literal(sm, t, opts)?;
        name.push_str(&s);
    }
    (!name.is_empty()).then_some(name)
}

/// Inspects a string or raw-string literal for `push_macro`/`pop_macro`
/// (e.g. `_Pragma("pop_macro(\"FOO\")")`).
fn inspect_string_for_pragma_macro(
    sm: &SourceManager,
    interner: &Interner,
    tok: Token,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
    out_targets: Option<&mut Vec<Symbol>>,
) {
    let Some(raw) = sm.span_text(tok.span) else { return };
    // Fast path: 99.9%+ of string literals cannot possibly name `push_macro`
    // or `pop_macro` (even across escapes or line splices).
    let maybe_macro = raw.contains("macro")
        || raw.contains("\\x")
        || raw.contains("\\u")
        || raw.contains("\\U")
        || raw.contains("\\0")
        || raw.contains("\\1")
        || (raw.contains("push") && raw.contains('\\'))
        || (raw.contains("pop") && raw.contains('\\'));
    if !maybe_macro {
        return;
    }
    let Some(decoded) = decode_simple_string_literal(sm, tok, opts) else {
        // Unparseable string literal that might contain push/pop_macro: fail closed.
        if raw.contains("push") || raw.contains("pop") || raw.contains("macro") {
            table.mark_all_unstable(witness);
        }
        return;
    };
    if !decoded.contains("push_macro") && !decoded.contains("pop_macro") {
        return;
    }
    if let Some(name) = parse_pragma_string_macro_name(&decoded) {
        let sym = interner.intern(&name);
        table.mark_unstable(sym, witness);
        if let Some(targets) = out_targets
            && !targets.contains(&sym)
        {
            targets.push(sym);
        }
    } else {
        table.mark_all_unstable(witness);
    }
}

/// Returns true iff a decoded `_Pragma(...)` string names `push_macro`,
/// `pop_macro`, or a known scope-free pragma.
fn is_inert_u_pragma_decoded(decoded: &str) -> bool {
    fn word(src: &str) -> (&str, &str) {
        let end = src
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
            .unwrap_or(src.len());
        (&src[..end], src[end..].trim_start())
    }
    let s = decoded.trim();
    if s.is_empty() {
        return true;
    }
    let (first, rest) = word(s);
    if matches!(first, "push_macro" | "pop_macro") {
        return true;
    }
    let (second, _) = word(rest);
    is_known_scope_free_pragma(first, (!second.is_empty()).then_some(second))
}

/// Decodes a cleaned string or raw-string literal (as stored in `CanonTok::Other`).
fn decode_cleaned_string_literal(cleaned: &str) -> Option<String> {
    let quote = cleaned.find('"')?;
    let prefix = &cleaned[..quote];
    if prefix.ends_with('R') {
        let after_quote = &cleaned[quote + 1..];
        let open_paren = after_quote.find('(')?;
        let delim = &after_quote[..open_paren];
        let close_pat = format!("){delim}\"");
        let body_and_rest = &after_quote[open_paren + 1..];
        let close_pos = body_and_rest.rfind(&close_pat)?;
        Some(body_and_rest[..close_pos].to_owned())
    } else {
        let last_q = cleaned.rfind('"')?;
        if last_q <= quote {
            return None;
        }
        unescape_c_string(&cleaned[quote + 1..last_q])
    }
}

/// Decodes a C++ string literal or raw-string literal to its character payload.
fn decode_simple_string_literal(
    sm: &SourceManager,
    tok: Token,
    opts: LexOptions,
) -> Option<String> {
    let raw = sm.span_text(tok.span)?;
    let cleaned = kiln_lex::clean(raw, tok.kind, opts.trigraphs);
    match tok.kind {
        TokKind::RawStringLit(_) | TokKind::StringLit(_) => decode_cleaned_string_literal(&cleaned),
        _ => None,
    }
}

/// Minimal C/C++ string escape decoder sufficient for `_Pragma` / `#pragma` strings.
fn unescape_c_string(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let esc = chars.next()?;
        match esc {
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '\\' => out.push('\\'),
            '?' => out.push('?'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0B'),
            'f' => out.push('\x0C'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'x' => {
                let mut val = 0u32;
                let mut any = false;
                while let Some(&h) = chars.peek() {
                    let Some(d) = h.to_digit(16) else { break };
                    any = true;
                    val = val.checked_mul(16)?.checked_add(d)?;
                    chars.next();
                }
                if !any {
                    return None;
                }
                out.push(char::from_u32(val)?);
            }
            '0'..='7' => {
                let mut val = esc.to_digit(8)?;
                for _ in 0..2 {
                    if let Some(&o) = chars.peek()
                        && let Some(d) = o.to_digit(8)
                    {
                        val = val * 8 + d;
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push(char::from_u32(val)?);
            }
            'u' | 'U' => {
                let n = if esc == 'u' { 4 } else { 8 };
                let mut val = 0u32;
                for _ in 0..n {
                    val = val * 16 + chars.next()?.to_digit(16)?;
                }
                out.push(char::from_u32(val)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Parses a `_Pragma` payload of the form `push_macro("NAME")` or
/// `pop_macro("NAME")` (ignoring surrounding whitespace). Returns `None` for
/// any other form so the caller fails closed (`all_unstable = true`).
fn parse_pragma_string_macro_name(decoded: &str) -> Option<String> {
    let s = decoded.trim();
    let rest = s.strip_prefix("push_macro").or_else(|| s.strip_prefix("pop_macro"))?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    // Scan the inner quoted string literal up to its unescaped closing `"`.
    let mut inner = String::new();
    let mut chars = rest.chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            closed = true;
            break;
        }
        if c == '\\' {
            inner.push(c);
            inner.push(chars.next()?);
        } else {
            inner.push(c);
        }
    }
    if !closed {
        return None;
    }
    let tail = chars.as_str().trim_start();
    let tail = tail.strip_prefix(')')?.trim();
    if !tail.is_empty() {
        return None;
    }
    let name = unescape_c_string(&inner)?;
    (!name.is_empty()).then_some(name)
}

/// Per-frame conditional state maintained during Pass 2.
#[allow(clippy::struct_excessive_bools)]
struct CondFrame {
    chain: CondIx,
    cur_arm: CondIx,
    chain_lo: Loc,
    is_guard: bool,
    arm_is_live: bool,
    brace_depth: i32,
    brace_min: i32,
    used_live_fixed_macro: bool,
    non_inert_witness: Option<CondWitness>,
    entry_boundary: bool,
    all_arms_boundary: bool,
    has_else: bool,
}

/// Pass 2: analyze one user instance (after all its entered children have been
/// finalized) to produce hazards, H1–H4 tables, and top-level balance.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn analyze_instance(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    table: &NameTable,
    pragma_op_sym: Symbol,
    inc_by_hash: &FxHashMap<Loc, usize>,
    tu_system_instances: &FxHashSet<Loc>,
    done_children: &FxHashMap<Loc, InstanceScan>,
    raw: &RawInstance,
) -> InstanceScan {
    if raw.row_mismatch {
        return InstanceScan {
            row_mismatch: true,
            hazards: Vec::new(),
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            ends_at_boundary: false,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
        };
    }

    let mut hazards: Vec<Hazard> = Vec::new();
    let mut dirs: Vec<DirLoc> = Vec::new();
    let mut cond_rows: Vec<CondRowRecord> = Vec::new();
    let mut cond_boundary: FxHashMap<CondIx, bool> = FxHashMap::default();
    let mut closed_chains: Vec<ClosedChain> = Vec::new();
    let mut mentions: Vec<MentionRecord> = Vec::new();
    let mut entered_children: Vec<EnteredChild> = Vec::new();

    let mut cond_stack: Vec<CondFrame> = Vec::new();
    let mut at_boundary = true;
    let mut top_brace_depth = 0i32;
    let mut top_brace_min = 0i32;
    let mut has_opaque_top_hot = false;

    let events = &raw.events;
    let mut i = 0usize;
    while i < events.len() {
        let all_live = cond_stack.iter().all(|f| f.arm_is_live);
        match &events[i] {
            &ScanEvent::Cond { hash, cond_ix } => {
                let crow = pp.cond(cond_ix);
                let ck = crow.kind();
                let opener = crow.opener().unwrap_or(cond_ix);
                dirs.push(DirLoc { hash, witness: Some((opener, cond_ix)) });
                cond_rows.push(CondRowRecord { hash, cond_ix });
                cond_boundary.insert(cond_ix, at_boundary);

                match ck {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        let is_guard = crow.is_guard();
                        let arm_is_live = crow.outcome() == CondOutcome::Taken;
                        cond_stack.push(CondFrame {
                            chain: cond_ix,
                            cur_arm: cond_ix,
                            chain_lo: hash,
                            is_guard,
                            arm_is_live,
                            brace_depth: 0,
                            brace_min: 0,
                            used_live_fixed_macro: false,
                            non_inert_witness: None,
                            entry_boundary: at_boundary,
                            all_arms_boundary: true,
                            has_else: false,
                        });
                    }
                    CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
                        if let Some(frame) = cond_stack.last_mut() {
                            finish_arm_check(sm, pp, index, frame);
                            frame.all_arms_boundary &= at_boundary;
                            if ck == CondKind::Else {
                                frame.has_else = true;
                            }
                            frame.cur_arm = cond_ix;
                            frame.arm_is_live = crow.outcome() == CondOutcome::Taken;
                            frame.brace_depth = 0;
                            frame.brace_min = 0;
                            frame.used_live_fixed_macro = false;
                            at_boundary = frame.entry_boundary;
                        } else {
                            // Stray `#elif`/`#else`: fail closed.
                            hazards.push(Hazard { at: hash, witness: Some((opener, cond_ix)) });
                            at_boundary = false;
                        }
                    }
                    CondKind::Endif => {
                        if let Some(mut frame) = cond_stack.pop() {
                            finish_arm_check(sm, pp, index, &mut frame);
                            closed_chains.push(ClosedChain {
                                opener_hash: frame.chain_lo,
                                endif_hash: hash,
                            });
                            if !frame.is_guard
                                && let Some(w) = frame.non_inert_witness
                            {
                                hazards.push(Hazard { at: hash, witness: Some(w) });
                                if let Some(outer) =
                                    cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                {
                                    outer.non_inert_witness.get_or_insert(w);
                                }
                            }
                            at_boundary = frame.all_arms_boundary
                                && at_boundary
                                && (frame.has_else || frame.entry_boundary);
                        } else {
                            // Stray `#endif`: fail closed.
                            hazards.push(Hazard { at: hash, witness: Some((opener, cond_ix)) });
                            at_boundary = false;
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::Include { hash, kind, is_header_name, operand_idents } => {
                let hash = *hash;
                let kind = *kind;
                let is_header_name = *is_header_name;
                dirs.push(DirLoc { hash, witness: None });

                if !all_live {
                    // R1: any skipped `#include`/`#include_next`/`#import`/`#embed` is non-inert.
                    mark_innermost_non_guard_non_inert(&mut cond_stack);
                    at_boundary = false;
                    i += 1;
                    continue;
                }

                // R3: macro-form operand must be all stable.
                if !is_header_name {
                    for &sym in operand_idents {
                        if table.is_unstable(sym) {
                            let w = table.unstable_witness(sym);
                            hazards.push(Hazard { at: hash, witness: w });
                            mark_innermost_non_guard_non_inert(&mut cond_stack);
                        }
                    }
                }

                if kind == IncDirKind::Embed {
                    mark_innermost_non_guard_non_inert(&mut cond_stack);
                    at_boundary = false;
                    i += 1;
                    continue;
                }

                let Some(&inc_idx) = inc_by_hash.get(&hash) else {
                    hazards.push(Hazard { at: hash, witness: None });
                    mark_innermost_non_guard_non_inert(&mut cond_stack);
                    at_boundary = false;
                    i += 1;
                    continue;
                };
                match pp.incs()[inc_idx].outcome {
                    IncOutcome::Entered { base: child_base } => {
                        if tu_system_instances.contains(&child_base) {
                            // A2: TU-scope system header is balanced and hazard-free.
                            at_boundary = true;
                        } else if let Some(child) = done_children.get(&child_base) {
                            entered_children.push(EnteredChild { hash, child_base });
                            if let Some(h) = child.first_hazard_any() {
                                hazards.push(Hazard { at: hash, witness: h.witness });
                                mark_innermost_non_guard_non_inert(&mut cond_stack);
                            }
                            if child.top_brace_depth != 0
                                || child.top_brace_min < 0
                                || child.has_opaque_top_hot
                            {
                                mark_innermost_non_guard_non_inert(&mut cond_stack);
                            }
                            if let Some(frame) = cond_stack.last_mut()
                                && !frame.is_guard
                            {
                                frame.brace_min =
                                    frame.brace_min.min(frame.brace_depth + child.top_brace_min);
                                frame.brace_depth += child.top_brace_depth;
                            } else {
                                top_brace_min =
                                    top_brace_min.min(top_brace_depth + child.top_brace_min);
                                top_brace_depth += child.top_brace_depth;
                            }
                            at_boundary = child.ends_at_boundary;
                        } else {
                            hazards.push(Hazard { at: hash, witness: None });
                            mark_innermost_non_guard_non_inert(&mut cond_stack);
                            at_boundary = false;
                        }
                    }
                    IncOutcome::SkippedOnce | IncOutcome::SkippedGuard { .. } => {
                        // Expands to nothing; `at_boundary` unchanged.
                    }
                    IncOutcome::Imported
                    | IncOutcome::NotFound
                    | IncOutcome::DepthLimit
                    | IncOutcome::AfterDepthLimit
                    | IncOutcome::Malformed
                    | IncOutcome::Embedded => {
                        hazards.push(Hazard { at: hash, witness: None });
                        mark_innermost_non_guard_non_inert(&mut cond_stack);
                        at_boundary = false;
                    }
                }
                i += 1;
            }
            &ScanEvent::InertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                i += 1;
            }
            &ScanEvent::NonInertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                mark_innermost_non_guard_non_inert(&mut cond_stack);
                i += 1;
            }
            &ScanEvent::LexError { at } => {
                if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                    frame.non_inert_witness.get_or_insert((frame.chain, frame.cur_arm));
                } else if all_live {
                    hazards.push(Hazard { at, witness: None });
                }
                at_boundary = false;
                i += 1;
            }
            &ScanEvent::Punct { punct } => {
                match punct {
                    Punct::LBrace => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth += 1;
                        } else if all_live {
                            top_brace_depth += 1;
                        }
                        at_boundary = true;
                    }
                    Punct::RBrace => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth -= 1;
                            frame.brace_min = frame.brace_min.min(frame.brace_depth);
                        } else if all_live {
                            top_brace_depth -= 1;
                            top_brace_min = top_brace_min.min(top_brace_depth);
                        }
                        at_boundary = true;
                    }
                    Punct::Semi => {
                        at_boundary = true;
                    }
                    _ => {
                        at_boundary = false;
                    }
                }
                i += 1;
            }
            &ScanEvent::StringTok { .. } | &ScanEvent::OtherTok => {
                at_boundary = false;
                i += 1;
            }
            &ScanEvent::Ident { span, sym } => {
                // `_Pragma("...")` is a preprocessing operator producing zero
                // C++ tokens; preserve `at_boundary` and check arm inertness.
                if sym == pragma_op_sym
                    && let [
                        ScanEvent::Punct { punct: Punct::LParen },
                        ScanEvent::StringTok { pragma_inert },
                        ScanEvent::Punct { punct: Punct::RParen },
                        ..,
                    ] = &events[i + 1..]
                {
                    dirs.push(DirLoc { hash: span.lo, witness: None });
                    if !*pragma_inert {
                        mark_innermost_non_guard_non_inert(&mut cond_stack);
                    }
                    i += 4;
                    continue;
                }

                let Some(entry) = table.entries.get(&sym).filter(|e| e.has_def) else {
                    at_boundary = false;
                    i += 1;
                    continue;
                };

                let next_is_lparen =
                    matches!(events.get(i + 1), Some(ScanEvent::Punct { punct: Punct::LParen }));
                let next_is_other_running_tok = matches!(
                    events.get(i + 1),
                    Some(
                        ScanEvent::Ident { .. }
                            | ScanEvent::StringTok { .. }
                            | ScanEvent::OtherTok
                            | ScanEvent::Punct { .. }
                    )
                ) && !next_is_lparen;

                // An all-function-like macro not followed by `(` (and followed
                // by a concrete non-`(` running token) is not invoked.
                if entry.all_func_like && next_is_other_running_tok {
                    at_boundary = false;
                    i += 1;
                    continue;
                }

                let mut is_hot = entry.hot;
                let mut is_unstable = entry.unstable || table.all_unstable;
                let mut witness = entry.unstable_witness.or(table.all_unstable_witness);
                if entry.has_paste && table.pasted_hot_and_unstable {
                    is_unstable = true;
                    if witness.is_none() {
                        witness = table.pasted_witness;
                    }
                }

                let mut next_i = i + 1;
                if entry.may_expand_to_func_like {
                    while matches!(
                        events.get(next_i),
                        Some(ScanEvent::Punct { punct: Punct::LParen })
                    ) {
                        let arg_scan = scan_macro_args(events, next_i, table);
                        next_i = arg_scan.end_i;
                        if arg_scan.unbalanced_braces
                            || arg_scan.has_hot_ident
                            || arg_scan.has_dir_or_cond
                            || arg_scan.unclosed
                        {
                            is_hot = true;
                        }
                        if arg_scan.has_unstable_ident
                            || arg_scan.has_dir_or_cond
                            || arg_scan.unclosed
                        {
                            is_unstable = true;
                            if witness.is_none() {
                                witness = arg_scan.unstable_witness;
                            }
                        }
                        if arg_scan.unclosed || arg_scan.has_dir_or_cond {
                            break;
                        }
                    }
                }

                mentions.push(MentionRecord { lo: span.lo, unstable: is_unstable, witness });

                // R1: check `Hot` mention inside any non-guard conditional arm.
                if is_hot
                    && let Some(frame) = cond_stack.last_mut()
                    && !frame.is_guard
                {
                    if all_live
                        && !is_unstable
                        && !entry.any_func_like
                        && !entry.has_paste
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        frame.brace_min = frame.brace_min.min(frame.brace_depth + m);
                        frame.brace_depth += d;
                        frame.used_live_fixed_macro = true;
                    } else {
                        frame.non_inert_witness.get_or_insert((frame.chain, frame.cur_arm));
                    }
                } else if all_live {
                    if !is_unstable
                        && !entry.any_func_like
                        && !entry.has_paste
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        top_brace_min = top_brace_min.min(top_brace_depth + m);
                        top_brace_depth += d;
                    } else if is_hot {
                        has_opaque_top_hot = true;
                    }
                }

                // R2: shared-text `Hot && Unstable` mention (live text).
                if all_live && is_hot && is_unstable {
                    let w = witness.or_else(|| {
                        cond_stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm))
                    });
                    hazards.push(Hazard { at: span.lo, witness: w });
                }

                // Update declaration-boundary state.
                if !is_unstable && !entry.has_paste {
                    match entry.boundary_effect {
                        BoundaryEffect::Transparent => {}
                        BoundaryEffect::EndsAtBoundary => at_boundary = true,
                        BoundaryEffect::NonBoundary => at_boundary = false,
                    }
                } else {
                    at_boundary = false;
                }

                i = next_i;
            }
        }
    }

    // Unterminated conditional chains are non-inert at their opener.
    for frame in cond_stack {
        hazards.push(Hazard { at: frame.chain_lo, witness: Some((frame.chain, frame.cur_arm)) });
    }

    hazards.sort_unstable_by_key(|h| h.at);

    InstanceScan {
        row_mismatch: false,
        hazards,
        dirs,
        cond_rows,
        cond_boundary,
        closed_chains,
        mentions,
        entered_children,
        ends_at_boundary: at_boundary,
        top_brace_depth,
        top_brace_min,
        has_opaque_top_hot,
    }
}

fn finish_arm_check(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    frame: &mut CondFrame,
) {
    if frame.is_guard {
        return;
    }
    if frame.brace_depth != 0 || frame.brace_min < 0 {
        frame.non_inert_witness.get_or_insert((frame.chain, frame.cur_arm));
    }
    if frame.used_live_fixed_macro {
        let same_scope = pp
            .group(sm, frame.cur_arm)
            .is_some_and(|g| index.lexical_opening_at(g.lo) == index.lexical_opening_at(g.hi));
        if !same_scope {
            frame.non_inert_witness.get_or_insert((frame.chain, frame.cur_arm));
        }
    }
}

fn mark_innermost_non_guard_non_inert(cond_stack: &mut [CondFrame]) {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        frame.non_inert_witness.get_or_insert((frame.chain, frame.cur_arm));
    }
}

#[allow(clippy::struct_excessive_bools)]
struct ArgScanResult {
    end_i: usize,
    unbalanced_braces: bool,
    has_hot_ident: bool,
    has_unstable_ident: bool,
    unstable_witness: Option<CondWitness>,
    has_dir_or_cond: bool,
    unclosed: bool,
}

/// Scans a balanced `(...)` argument list starting at `lparen_i` without ever
/// consuming a directive or conditional event.
fn scan_macro_args(events: &[ScanEvent], lparen_i: usize, table: &NameTable) -> ArgScanResult {
    let mut paren_depth = 0u32;
    let mut arg_brace_depth = 0i32;
    let mut arg_brace_min = 0i32;
    let mut unbalanced_braces = false;
    let mut has_hot_ident = false;
    let mut has_unstable_ident = false;
    let mut unstable_witness = None;
    let mut has_dir_or_cond = false;

    let mut j = lparen_i;
    while j < events.len() {
        match &events[j] {
            ScanEvent::Cond { .. }
            | ScanEvent::Include { .. }
            | ScanEvent::InertDir { .. }
            | ScanEvent::NonInertDir { .. } => {
                // Stop BEFORE the directive so Pass 2 never drops it.
                has_dir_or_cond = true;
                return ArgScanResult {
                    end_i: j,
                    unbalanced_braces,
                    has_hot_ident,
                    has_unstable_ident,
                    unstable_witness,
                    has_dir_or_cond,
                    unclosed: true,
                };
            }
            ScanEvent::Punct { punct, .. } => match punct {
                Punct::LParen => paren_depth += 1,
                Punct::RParen => {
                    paren_depth -= 1;
                    if paren_depth == 0 {
                        if arg_brace_depth != 0 || arg_brace_min < 0 {
                            unbalanced_braces = true;
                        }
                        return ArgScanResult {
                            end_i: j + 1,
                            unbalanced_braces,
                            has_hot_ident,
                            has_unstable_ident,
                            unstable_witness,
                            has_dir_or_cond,
                            unclosed: false,
                        };
                    }
                }
                Punct::Comma if paren_depth == 1 => {
                    if arg_brace_depth != 0 || arg_brace_min < 0 {
                        unbalanced_braces = true;
                    }
                    arg_brace_depth = 0;
                    arg_brace_min = 0;
                }
                Punct::LBrace => arg_brace_depth += 1,
                Punct::RBrace => {
                    arg_brace_depth -= 1;
                    arg_brace_min = arg_brace_min.min(arg_brace_depth);
                }
                _ => {}
            },
            &ScanEvent::Ident { sym, .. } => {
                if let Some(e) = table.entries.get(&sym) {
                    if e.hot {
                        has_hot_ident = true;
                    }
                    if e.unstable {
                        has_unstable_ident = true;
                        if unstable_witness.is_none() {
                            unstable_witness = e.unstable_witness;
                        }
                    }
                }
            }
            ScanEvent::LexError { .. } => {
                has_dir_or_cond = true;
            }
            ScanEvent::StringTok { .. } | ScanEvent::OtherTok => {}
        }
        j += 1;
    }

    ArgScanResult {
        end_i: j,
        unbalanced_braces,
        has_hot_ident,
        has_unstable_ident,
        unstable_witness,
        has_dir_or_cond,
        unclosed: true,
    }
}

/// Fails closed on any live macro expansion (non-empty or empty) in a user
/// instance whose macro name has no read definition in `NameTable` (i.e. its
/// definition set is not closed in the read text), except fixed compiler
/// dynamic builtins that always expand to integers or string literals.
fn add_unclosed_live_expansion_hazards(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    tu_system_instances: &FxHashSet<Loc>,
    instances: &mut FxHashMap<Loc, InstanceScan>,
) {
    let mut dirty_bases: FxHashSet<Loc> = FxHashSet::default();

    for entry in sm.expansion_entries(0) {
        let ExpansionKind::Macro { name } = entry.info.kind else {
            continue;
        };
        let exp_lo = sm.expansion_loc(entry.info.base);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let sp_lo = sm.spelling_loc(name.lo);
        let sp_hi = sm.spelling_loc(name.hi);
        let name_known = sm
            .same_entry_distance(sp_lo, sp_hi)
            .and_then(|_| sm.span_text(Span::new(sp_lo, sp_hi)))
            .is_some_and(|raw| {
                let cleaned_owned;
                let s = if raw.contains('\\') || (opts.trigraphs && raw.contains("??")) {
                    cleaned_owned = kiln_lex::clean(raw, TokKind::Other('a'), opts.trigraphs);
                    cleaned_owned.as_str()
                } else {
                    raw
                };
                if is_fixed_builtin_macro(s) {
                    return true;
                }
                let sym = interner.intern(s);
                table.entries.get(&sym).is_some_and(|e| e.has_def)
            });
        if !name_known {
            inst.hazards.push(Hazard { at: exp_lo, witness: None });
            dirty_bases.insert(inst_base);
        }
    }

    for raw in sm.empty_macro_invocations() {
        let exp_lo = sm.expansion_loc(raw.lo);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let name_known = sm.offset_of(exp_lo).and_then(|(f, off)| {
            let len = sm.file_len(f)?;
            let mut lx = Lexer::new_in_range(sm, interner, f, off..len, inst_base, opts);
            match lx.next().kind {
                TokKind::Identifier(sym) => {
                    let s = interner.as_str(sym);
                    Some(
                        is_fixed_builtin_macro(s)
                            || table.entries.get(&sym).is_some_and(|e| e.has_def),
                    )
                }
                _ => Some(false),
            }
        });
        if name_known != Some(true) {
            inst.hazards.push(Hazard { at: exp_lo, witness: None });
            dirty_bases.insert(inst_base);
        }
    }

    for base in dirty_bases {
        if let Some(inst) = instances.get_mut(&base) {
            inst.hazards.sort_unstable_by_key(|h| h.at);
        }
    }
}

/// Fixed compiler dynamic builtin macros (`kiln_pp::builtin`) that always
/// expand to integer or string literals rather than braces or scope heads.
fn is_fixed_builtin_macro(name: &str) -> bool {
    matches!(
        name,
        "_Pragma"
            | "__LINE__"
            | "__FILE__"
            | "__DATE__"
            | "__TIME__"
            | "__COUNTER__"
            | "__FLT_EVAL_METHOD__"
            | "__has_cpp_attribute"
            | "__has_c_attribute"
            | "__BASE_FILE__"
            | "__INCLUDE_LEVEL__"
            | "__TIMESTAMP__"
            | "__FILE_NAME__"
            | "__has_feature"
            | "__has_extension"
            | "__has_builtin"
            | "__has_constexpr_builtin"
            | "__has_attribute"
            | "__has_declspec_attribute"
            | "__has_embed"
            | "__has_include"
            | "__has_include_next"
            | "__has_warning"
            | "__is_identifier"
            | "__is_target_arch"
            | "__is_target_vendor"
            | "__is_target_os"
            | "__is_target_environment"
            | "__is_target_variant_os"
            | "__is_target_variant_environment"
            | "__building_module"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::Std;
    use kiln_pp::{PpOptions, PpRecordScope, Preprocessor};

    #[test]
    fn conditional_row_mismatch_refuses_instance() {
        let src = "#ifdef ALT\nvoid a();\n#endif\nvoid b();\n";
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("mismatch.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Structure;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let base = sm.loc(main, 0);
        let lex_opts = LexOptions::new(Std::Cxx20);
        let all_conds: Vec<CondIx> = (0..rec.conds().len()).map(CondIx::from_index).collect();
        assert_eq!(all_conds.len(), 2);

        // Matching rows succeed.
        let mut t_ok = NameTable::new();
        let raw_ok = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            &all_conds,
            &mut t_ok,
        );
        assert!(!raw_ok.row_mismatch);

        // Truncated expected rows (missing `#endif`) -> row mismatch!
        let mut t_short = NameTable::new();
        let raw_short = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            &all_conds[..1],
            &mut t_short,
        );
        assert!(raw_short.row_mismatch);

        // Swapped row order (wrong kind/hash) -> row mismatch!
        let mut t_swap = NameTable::new();
        let raw_swap = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            &[all_conds[1], all_conds[0]],
            &mut t_swap,
        );
        assert!(raw_swap.row_mismatch);

        // Refused instance rejects every offset, including offset 0.
        let mut instances = FxHashMap::default();
        instances.insert(
            base,
            InstanceScan {
                row_mismatch: true,
                hazards: Vec::new(),
                dirs: Vec::new(),
                cond_rows: Vec::new(),
                cond_boundary: FxHashMap::default(),
                closed_chains: Vec::new(),
                mentions: Vec::new(),
                entered_children: Vec::new(),
                ends_at_boundary: false,
                top_brace_depth: 0,
                top_brace_min: 0,
                has_opaque_top_hot: false,
            },
        );
        let cs = ConfigScopeIndex {
            has_bmi_image: false,
            instances,
            tu_system_instances: FxHashSet::default(),
        };
        assert_eq!(check_instance_before(&cs, base, base), Err(PlacementReason::UnknownText));
        assert_eq!(
            check_instance_before(&cs, base, base.with_offset(src.len() as u32)),
            Err(PlacementReason::UnknownText)
        );
    }
}
