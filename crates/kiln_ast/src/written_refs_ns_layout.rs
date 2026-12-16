//! Transient source evidence for namespace views (spec/ast.md §4.3.1).

use super::{RefUdirPath, WrittenRefs};
use crate::decl::{ConstexprKind, DeclFlags, DeclKind, VarStorage};
use crate::expr_extent::WrittenExtents;
use crate::ids::DeclId;
use crate::names::DeclName;
use crate::types::TypeFlags;
use kiln_lex::LexOptions;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::macro_history::{MacroHazard, MacroHistory, MacroState, PositionUse};
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};
use std::sync::{Arc, Mutex, OnceLock};

use crate::written_ref_coverage::{TuLocOrder, WrittenRefCoverage};

/// A compiler position-sensitive builtin site in a physical buffer (WP-4176).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompilerHazard {
    /// The byte offset of the site's start.
    pub start: u32,
    /// The byte offset of the site's end (exclusive, always greater than `start`).
    pub end: u32,
    /// Its inclusion range, for testing whether the view removes it.
    pub span: Span,
}

/// The decision at an unqualified elaborated-type-specifier whose new
/// tag, if any, would be injected into a namespace.
#[derive(Clone, Copy, Debug)]
pub enum ElaboratedOutcome {
    /// Found the entity through this declaration (possibly a shadow).
    Found {
        /// The exact declaration lookup returned.
        found: DeclId,
        /// The first verified using-directive route, when lookup used one.
        route: RefUdirPath,
    },
    /// Added this declaration to the namespace.
    Declared(DeclId),
}

/// The decision and point of one written elaborated-type-specifier.
#[derive(Clone, Copy, Debug)]
pub struct ElaboratedUse {
    /// Name token location, including macro provenance.
    pub token: Loc,
    /// File location of the outermost invocation, or the name itself.
    pub site: Loc,
    /// Lookup name.
    pub name: DeclName,
    /// Lexical declaration at the use.
    pub context: DeclId,
    /// Namespace a new tag would be declared in.
    pub namespace: DeclId,
    /// The last allocated declaration when the use was processed.
    pub before: u32,
    /// The lookup or declaration decision.
    pub outcome: ElaboratedOutcome,
}

#[derive(Debug, Default)]
pub(crate) struct MacroDestination {
    /// Eligible placement epochs, in translation order.
    pub epochs: Vec<(u32, u32)>,
    /// Kept preprocessing sites that a paste could shift. The epoch is
    /// the latest eligible placement at or before the invocation's end
    /// in the physical file, across the destination's inclusions.
    pub hazards: Vec<(Span, u32)>,
}
type MacroNames = Arc<[Symbol]>;
type DestinationCache = Arc<Mutex<FxHashMap<DeclId, Option<Arc<MacroDestination>>>>>;

/// Provenance of a namespace opening produced by a macro expansion
/// (spec/ast.md §4.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct MacroOpeningCause {
    /// Macro invoked at the outermost expansion site.
    pub macro_name: Symbol,
    /// File location of that outermost invocation.
    pub site: Loc,
    /// Spelling location of the opening's name, keyword, or brace token inside
    /// the `#define` that wrote it.
    pub spelled: Loc,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct NsLayout {
    /// Sorted by invocation or spelling site after parsing.
    pub uses: Vec<ElaboratedUse>,
    /// Indices in `uses`, grouped by name.
    pub by_name: FxHashMap<DeclName, Vec<u32>>,
    /// Spans that are not plain runs, or whose full macro invocations
    /// must be substituted for their endpoints.
    runs: FxHashMap<Span, Option<Span>>,
    /// Namespace openings with no plain run because their extent starts or
    /// ends strictly inside an outermost macro invocation whose body/arg
    /// supplies their `namespace` keyword, name, or brace.
    macro_openings: FxHashMap<DeclId, MacroOpeningCause>,
    /// File locations of declaration extents that use macro locations
    /// or cross an inclusion. Containment uses invocation ranges.
    file_ranges: FxHashMap<Span, Option<Span>>,
    /// Parse finished with both tables and fresh preprocessing evidence.
    pub ready: bool,
    /// Every outermost expansion has a usable file range.
    runs_known: bool,
    /// Uncarried preprocessing evidence for the current translation.
    pub macros: Option<MacroHistory>,
    /// Merged file ranges of verified safe function bodies (non-`constexpr`,
    /// non-`consteval`, non-deduced-return, non-lambda, no escaping/asserting
    /// declarations).
    bodies: Vec<Span>,
    /// Merged file ranges of verified safe default function argument
    /// expressions (non-`constexpr`, non-`consteval`, non-lambda, no
    /// escaping/asserting declarations).
    default_args: Vec<Span>,
    /// Distinct relevant identifiers, computed once per spelled extent.
    macro_names: Arc<Mutex<FxHashMap<Span, MacroNames>>>,
    /// Eligible original macro epochs, computed once per real namespace.
    macro_destinations: DestinationCache,
    /// Raw compiler position-sensitive locations recorded during parsing
    /// (`__builtin_LINE`, `__builtin_COLUMN`, `__builtin_FILE`,
    /// `__builtin_FILE_NAME`, `__builtin_source_location`, default-arg/init
    /// call sites using them, `std::meta::source_location_of`, and unnamed
    /// tags embedded into `__PRETTY_FUNCTION__`). Indexed in `finish_ns_layout`.
    raw_compiler_positions: Vec<Loc>,
    /// Raw moved-only scope-sensitive locations recorded during parsing
    /// (`__PRETTY_FUNCTION__`). Indexed in `finish_ns_layout`.
    raw_moved_positions: Vec<Loc>,
    /// Merged file ranges of compiler position-sensitive sites, sorted by `lo`.
    compiler_positions: Vec<Span>,
    /// Merged file ranges of moved-only scope-sensitive sites, sorted by `lo`.
    moved_positions: Vec<Span>,
    /// Compiler position-sensitive sites by physical file, sorted by
    /// `(end, start, span.lo, span.hi)`.
    pub compiler_hazards: FxHashMap<FileId, Vec<CompilerHazard>>,
    /// True if any compiler position site could not be mapped to a single
    /// physical file range (e.g. a macro invocation spanning file instances).
    pub compiler_positions_unknown: bool,
    /// TU-order and macro-expansion snapshot for expansion-mapped coverage
    /// queries (`WrittenRefCoverage`) when `View` has no `&SourceManager`.
    pub loc_order: TuLocOrder,
    /// Lazily-built shared [`WrittenRefCoverage`] index over `written_refs`.
    pub coverage: Arc<OnceLock<WrittenRefCoverage>>,
}

impl NsLayout {
    /// The extent's written location, including whole invocations.
    pub fn file_range(&self, span: Span) -> Option<Span> {
        self.file_ranges.get(&span).copied().unwrap_or(Some(span))
    }

    /// Contiguous file text, including any complete macro invocations.
    pub fn plain_run(&self, extent: Span) -> Option<Span> {
        if !self.runs_known {
            return None;
        }
        self.runs.get(&extent).copied().unwrap_or(Some(extent))
    }

    /// True when every outermost macro expansion had a usable file range.
    pub fn runs_known(&self) -> bool {
        self.runs_known
    }

    #[cfg(test)]
    pub(crate) fn set_runs_known_for_test(&mut self, known: bool) {
        self.runs_known = known;
    }

    /// Macro-produced opening provenance for `opening`, when its extent lacked
    /// a plain run because its `namespace` keyword, name, or brace came from a
    /// macro expansion whose invocation did not coincide with the opening.
    pub fn macro_opening(&self, opening: DeclId) -> Option<MacroOpeningCause> {
        if !self.runs_known {
            return None;
        }
        self.macro_openings.get(&opening).copied()
    }

    pub fn macro_names(&self, extent: Span, history: &MacroHistory) -> Arc<[Symbol]> {
        let mut cache = self.macro_names.lock().expect("macro dependencies cache");
        Arc::clone(cache.entry(extent).or_insert_with(|| {
            let lo = history.names.partition_point(|&(at, _)| at < extent.lo);
            let hi = history.names.partition_point(|&(at, _)| at < extent.hi);
            let mut names: Vec<_> = history.names[lo..hi].iter().map(|&(_, name)| name).collect();
            let lo = history.expansions.partition_point(|&(at, _)| at < extent.lo);
            let hi = history.expansions.partition_point(|&(at, _)| at < extent.hi);
            for &(_, definition) in &history.expansions[lo..hi] {
                names.extend_from_slice(&history.definition_names[definition as usize - 1]);
            }
            names.sort_unstable();
            names.dedup();
            names.into()
        }))
    }

    pub fn macro_destination(
        &self,
        scope: DeclId,
        compute: impl FnOnce() -> Option<MacroDestination>,
    ) -> Option<Arc<MacroDestination>> {
        self.macro_destinations
            .lock()
            .expect("macro placement cache")
            .entry(scope)
            .or_insert_with(|| compute().map(Arc::new))
            .clone()
    }

    /// Compiler position-sensitive sites in `file` whose end offset is
    /// strictly after `offset` (so an edit at `offset` shifts them).
    pub fn compiler_hazards_after(&self, file: FileId, offset: u32) -> &[CompilerHazard] {
        let Some(sites) = self.compiler_hazards.get(&file) else { return &[] };
        &sites[sites.partition_point(|site| site.end <= offset)..]
    }

    pub fn check_position_builtins(
        &self,
        extent: Span,
        editing: bool,
        history: &MacroHistory,
    ) -> bool {
        if editing
            && (overlaps_any(&self.compiler_positions, extent)
                || overlaps_any(&self.moved_positions, extent))
        {
            return false;
        }
        let lo = history.positions.partition_point(|u| u.span.lo < extent.lo);
        let hi = history.positions.partition_point(|u| u.span.lo < extent.hi);
        history.positions[lo..hi].iter().all(|&PositionUse { span, counter }| {
            if !editing {
                return !counter;
            }
            if counter {
                return false;
            }
            contains_span(&self.bodies, span, true)
        })
    }

    /// Whether a kept shift-sensitive hazard is exempted from the layout
    /// `PositionBuiltin` refusal: a plain (non-preprocessing) `__LINE__`
    /// inside a verified safe function body or a verified safe default
    /// function argument.
    ///
    /// A non-constexpr function body or default argument can still perform
    /// compile-time work (template instantiation, stateful friend injection,
    /// overload resolution, `noexcept`), so a shifted `__LINE__` there can
    /// alter a later declaration's signature or friend binding. This
    /// exemption is sound ONLY because namespace-qualified lookup refuses
    /// signatures that depend on named values (`NsViewError::Unanswerable`)
    /// and the friend view refuses templated candidates and named values
    /// (`-F:templated` / `-F:candidate`); relaxing either refusal requires
    /// revisiting this exemption (pinned by the S1/S2/D2/B1 negative twins).
    pub fn is_safe_kept_hazard(&self, site: MacroHazard) -> bool {
        !site.preprocessing
            && (contains_span(&self.bodies, site.span, true)
                || contains_span(&self.default_args, site.span, false))
    }
}

fn contains_span(spans: &[Span], span: Span, strict_lo: bool) -> bool {
    let i = if strict_lo {
        spans.partition_point(|s| s.lo < span.lo)
    } else {
        spans.partition_point(|s| s.lo <= span.lo)
    };
    i != 0 && span.lo < spans[i - 1].hi && span.hi <= spans[i - 1].hi
}

fn merge_spans(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable_by_key(|s| (s.lo, s.hi));
    let mut merged: Vec<Span> = Vec::new();
    for span in spans {
        if let Some(last) = merged.last_mut()
            && span.lo <= last.hi
        {
            last.hi = last.hi.max(span.hi);
        } else {
            merged.push(span);
        }
    }
    merged
}

impl crate::Ast {
    /// Macro state at a live file-instance position in the original
    /// translation (spec/ast.md §4.3.1). A defined state's identity can
    /// compare equal across repeated equivalent definitions. `None`
    /// means the position or its history is unavailable.
    pub fn macro_state_at(&self, name: Symbol, at: Loc) -> Option<MacroState> {
        let history = self.written_refs.ns_layout.as_deref()?.macros.as_ref()?;
        Some(history.state_at(name, history.epoch_at(at)?))
    }

    /// Builds the transient namespace-view indices for a fresh, completely
    /// parsed unit.
    #[doc(hidden)]
    pub fn finish_ns_layout(
        &mut self,
        sm: &SourceManager,
        interner: &Interner,
        lex_opts: LexOptions,
        mut directives: Vec<Loc>,
        macros: Option<MacroHistory>,
    ) {
        let Some(mut table) = self.written_refs.ns_layout.take() else { return };
        directives.sort_unstable();
        let mut expansions: Vec<_> = sm
            .expansion_entries(0)
            .filter(|entry| entry.parent.is_none())
            .map(|entry| sm.expansion_span(entry.info.base))
            .collect();
        table.runs_known =
            expansions.iter().all(|s| s.lo.is_file() && s.hi.is_file() && s.lo <= s.hi);
        if table.runs_known {
            expansions.sort_unstable_by_key(|span| span.lo);
            let mut hi = Loc::INVALID;
            for span in &mut expansions {
                hi = hi.max(span.hi);
                span.hi = hi;
            }
            for (d, row) in self.decl_extents.iter() {
                let file = plain_run(sm, row.full, &directives, &expansions);
                if file != Some(row.full) {
                    table.runs.insert(row.full, file);
                }
                if file.is_none()
                    && self.decls.get(d).kind() == DeclKind::Namespace
                    && !self.decls.get(d).has(DeclFlags::IMPLICIT)
                    && let Some(cause) = detect_macro_opening(self, sm, interner, d, row.full)
                {
                    table.macro_openings.insert(d, cause);
                }
            }
        }
        let has_positions =
            macros.as_ref().is_some_and(|h| !h.positions.is_empty() || !h.kept_hazards.is_empty());
        let has_kept_hazards = macros.as_ref().is_some_and(|h| !h.kept_hazards.is_empty());
        let (unsafe_any, deduced_ret) =
            if has_positions { collect_unsafe_functions(self) } else { Default::default() };
        let mut bodies = Vec::new();
        let mut darg_exprs = Vec::new();
        for (d, row) in self.decl_extents.iter() {
            for span in [row.own, row.full, row.body].into_iter().filter(|s| s.is_valid()) {
                let file = containing_file_range(sm, span);
                if file != Some(span) {
                    table.file_ranges.insert(span, file);
                }
            }
            if !has_positions {
                continue;
            }
            let Some(f) = self.decls.function(d) else { continue };
            let canonical = self.first(d);
            if unsafe_any.contains(&canonical) || is_lexically_inside_function(self, d) {
                continue;
            }
            if f.body.is_some()
                && !deduced_ret.contains(&canonical)
                && sm.span_text(row.body).is_some_and(|s| s.starts_with('{'))
            {
                bodies.push(row.body);
            }
            if has_kept_hazards {
                for p in self.lists.iter::<DeclId>(f.params) {
                    if let Some(expr) = self.decls.param(p).and_then(|pd| pd.default_arg) {
                        darg_exprs.push(expr);
                    }
                }
            }
        }
        table.bodies = merge_spans(bodies);
        if !darg_exprs.is_empty() {
            let written = WrittenExtents::new(self);
            let mut default_args = Vec::new();
            for expr in darg_exprs {
                let Some((first, last)) = written.get(expr) else { continue };
                let Some(end) =
                    kiln_lex::token_end_split(sm, interner, last, lex_opts, &self.split_greaters)
                else {
                    continue;
                };
                let Some(lo) = sm.file_loc_at_macro_start(first) else { continue };
                let Some(hi) = sm.file_loc_at_macro_end(end) else { continue };
                if sm.same_entry_distance(lo, hi).is_some_and(|n| n > 0) {
                    default_args.push(Span::new(lo, hi));
                }
            }
            table.default_args = merge_spans(default_args);
        }
        table.macros = macros;
        finish_compiler_positions(&mut table, sm);
        table.uses.sort_unstable_by_key(|row| (row.site, row.token));
        for (i, row) in table.uses.iter().enumerate() {
            table.by_name.entry(row.name).or_default().push(i as u32);
        }
        table.ready = true;
        self.written_refs.ns_layout = Some(table);
        let loc_order = TuLocOrder::build(self, sm);
        if let Some(table) = self.written_refs.ns_layout.as_mut() {
            table.loc_order = loc_order;
        }
    }
}

fn finish_compiler_positions(table: &mut NsLayout, sm: &SourceManager) {
    let raw_compiler = std::mem::take(&mut table.raw_compiler_positions);
    if !raw_compiler.is_empty() {
        let mut spans = Vec::with_capacity(raw_compiler.len());
        let mut by_file: FxHashMap<FileId, Vec<CompilerHazard>> = FxHashMap::default();
        for loc in raw_compiler {
            match compiler_site_range(sm, loc) {
                Ok(Some((file, start, end, span))) => {
                    spans.push(span);
                    by_file.entry(file).or_default().push(CompilerHazard { start, end, span });
                }
                Ok(None) => {}
                Err(()) => table.compiler_positions_unknown = true,
            }
        }
        for sites in by_file.values_mut() {
            sites.sort_unstable_by_key(|s| (s.end, s.start, s.span.lo, s.span.hi));
            sites.dedup();
        }
        table.compiler_positions = merge_spans(spans);
        table.compiler_hazards = by_file;
    }
    let raw_moved = std::mem::take(&mut table.raw_moved_positions);
    if !raw_moved.is_empty() {
        let mut spans = Vec::with_capacity(raw_moved.len());
        for loc in raw_moved {
            match compiler_site_range(sm, loc) {
                Ok(Some((_, _, _, span))) => spans.push(span),
                Ok(None) => {}
                Err(()) => table.compiler_positions_unknown = true,
            }
        }
        table.moved_positions = merge_spans(spans);
    }
}

/// Walks all declarations once to collect canonical (`ast.first(d)`) function
/// identities whose body or default arguments must not be exempted from
/// position-builtin checks:
/// - `unsafe_any`: `constexpr`, `consteval`, immediate-escalated, lambda
///   `operator()`, deduction guides, or functions containing an escaping or
///   compile-time-asserting declaration (`Friend`, `FriendTemplate`,
///   `StaticAssert`, `ConstevalBlock`, block-scope `Function`, or block-scope
///   `extern` `Var`) anywhere in their lexical subtree (including via
///   `closure_owner` for lambdas in default arguments). Disqualifies both
///   bodies and default arguments.
/// - `deduced_ret`: functions whose return type was deduced from or still
///   contains a placeholder (`auto`, `decltype(auto)`). Disqualifies bodies.
fn collect_unsafe_functions(ast: &crate::Ast) -> (FxHashSet<DeclId>, FxHashSet<DeclId>) {
    let mut unsafe_any = FxHashSet::default();
    let mut deduced_ret = FxHashSet::default();
    let mark_enclosing_fns = |mut cur: Option<DeclId>, out: &mut FxHashSet<DeclId>| {
        for _ in 0..256 {
            let Some(c) = cur else { break };
            if ast.decls.function(c).is_some() {
                out.insert(ast.first(c));
                let pat = ast.function_pattern(c);
                if pat != c {
                    out.insert(ast.first(pat));
                }
            }
            if let Some(&owner) = ast.decls.cold.closure_owner.get(c)
                && owner != c
            {
                cur = Some(owner);
                continue;
            }
            let next = ast.decls.lexical_ctx(c);
            if next == Some(c) {
                break;
            }
            cur = next;
        }
    };
    for i in 1..=ast.decls.len() {
        let d = DeclId::new(u32::try_from(i).unwrap_or(u32::MAX));
        let n = ast.decls.get(d);
        let kind = n.kind();
        match kind {
            DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::StaticAssert
            | DeclKind::ConstevalBlock
            | DeclKind::Function => {
                mark_enclosing_fns(ast.decls.lexical_ctx(d), &mut unsafe_any);
            }
            DeclKind::Var
                if ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Extern) =>
            {
                mark_enclosing_fns(ast.decls.lexical_ctx(d), &mut unsafe_any);
            }
            _ => {}
        }
        let Some(f) = ast.decls.function(d) else { continue };
        let canonical = ast.first(d);
        let pattern = ast.first(ast.function_pattern(d));
        let is_lambda_op =
            n.ctx().and_then(|c| ast.decls.record(c)).is_some_and(|r| r.lambda.is_some());
        if kind == DeclKind::CXXDeductionGuide
            || is_lambda_op
            || f.spec.constexpr_kind() != ConstexprKind::None
            || f.spec.is_immediate()
        {
            unsafe_any.insert(canonical);
            unsafe_any.insert(pattern);
        }
        let has_deduced_return = f.spec.return_deduced()
            || n.ty()
                .and_then(|ty| ast.types.proto(ty))
                .is_some_and(|p| ast.types.flags(p.ret.ty()).contains(TypeFlags::UNDEDUCED))
            || ast
                .decls
                .written_decl_type(d)
                .and_then(|ty| ast.types.proto(ty))
                .is_some_and(|p| ast.types.flags(p.ret.ty()).contains(TypeFlags::UNDEDUCED));
        if has_deduced_return {
            deduced_ret.insert(canonical);
            deduced_ret.insert(pattern);
        }
    }
    (unsafe_any, deduced_ret)
}

fn is_lexically_inside_function(ast: &crate::Ast, d: DeclId) -> bool {
    let mut cur = ast.decls.lexical_ctx(d);
    for _ in 0..256 {
        let Some(c) = cur else { return false };
        if ast.decls.function(c).is_some() {
            return true;
        }
        if let Some(&owner) = ast.decls.cold.closure_owner.get(c)
            && owner != c
        {
            cur = Some(owner);
            continue;
        }
        let next = ast.decls.lexical_ctx(c);
        if next == Some(c) {
            return false;
        }
        cur = next;
    }
    false
}

impl WrittenRefs {
    /// Starts a fresh unit's transient namespace-view index.
    #[doc(hidden)]
    pub fn begin_ns_layout(&mut self) {
        self.ns_layout = Some(Box::default());
    }

    /// Discards source evidence when part of the unit came from an
    /// image that did not carry it.
    #[doc(hidden)]
    pub fn abandon_ns_layout(&mut self) {
        self.ns_layout = None;
    }

    /// Whether the namespace-view index is being recorded.
    #[doc(hidden)]
    pub fn records_ns_layout(&self) -> bool {
        self.ns_layout.as_ref().is_some_and(|t| !t.ready)
    }

    /// Records the result of an elaborated-tag lookup at its source.
    #[doc(hidden)]
    pub fn note_elaborated_use(&mut self, row: ElaboratedUse) {
        if let Some(table) = &mut self.ns_layout {
            table.uses.push(row);
        }
    }
    /// Records a compiler position-sensitive builtin location (WP-4176):
    /// `__builtin_LINE()`, `__builtin_COLUMN()`, `__builtin_FILE()`,
    /// `__builtin_FILE_NAME()`, `__builtin_source_location()`, default
    /// argument / member-initializer call sites evaluating them,
    /// `std::meta::source_location_of`, and unnamed tags embedded into
    /// `__PRETTY_FUNCTION__`.
    #[doc(hidden)]
    pub fn note_compiler_position(&mut self, at: Loc) {
        if let Some(table) = &mut self.ns_layout
            && !table.ready
            && at.is_valid()
        {
            table.raw_compiler_positions.push(at);
        }
    }

    /// Records a moved-only scope-sensitive builtin location (WP-4176),
    /// such as `__PRETTY_FUNCTION__`, whose value changes when moved into
    /// a different namespace but not when kept stationary.
    #[doc(hidden)]
    pub fn note_moved_position(&mut self, at: Loc) {
        if let Some(table) = &mut self.ns_layout
            && !table.ready
            && at.is_valid()
        {
            table.raw_moved_positions.push(at);
        }
    }
}

fn overlaps_any(sorted_disjoint: &[Span], extent: Span) -> bool {
    let i = sorted_disjoint.partition_point(|s| s.hi <= extent.lo);
    sorted_disjoint.get(i).is_some_and(|s| s.lo < extent.hi)
}

/// Maps a compiler position-sensitive `Loc` to its physical `(file, start, end)`
/// half-open byte range and inclusion `Span`.
///
/// Returns `Ok(None)` for `Loc::INVALID` (no file position was read).
/// Returns `Err(())` when a valid location cannot be represented as a single
/// file-instance span (e.g. a macro invocation spanning file instances).
fn compiler_site_range(
    sm: &SourceManager,
    loc: Loc,
) -> Result<Option<(FileId, u32, u32, Span)>, ()> {
    if !loc.is_valid() {
        return Ok(None);
    }
    if loc.is_macro() {
        let span = sm.expansion_span(loc);
        let (file, start) = sm.offset_of(span.lo).ok_or(())?;
        let width = sm.same_entry_distance(span.lo, span.hi).filter(|&n| n != 0).ok_or(())?;
        return Ok(Some((file, start, start + width, span)));
    }
    let (file, start) = sm.offset_of(loc).ok_or(())?;
    let hi = loc.with_offset(1);
    let span = if sm.same_entry_distance(loc, hi) == Some(1) {
        Span::new(loc, hi)
    } else {
        Span::empty(loc)
    };
    Ok(Some((file, start, start + 1, span)))
}

/// File containment includes the whole invocation even when a nested
/// tag's own extent begins or ends inside the expansion.
fn containing_file_range(sm: &SourceManager, span: Span) -> Option<Span> {
    let lo = sm.expansion_loc(span.lo);
    let hi = if span.hi.is_macro() {
        sm.expansion_span(Loc::from_raw(span.hi.to_raw() - 1)).hi
    } else {
        span.hi
    };
    let (_, offset) = sm.offset_of(hi)?;
    (lo < hi && sm.loc_in_range_of(lo, offset) == Some(hi)).then_some(Span::new(lo, hi))
}

/// PP1. Each end must map to the boundary of a literal file span or an
/// entire invocation. No directive or range boundary cuts its text.
fn plain_run(sm: &SourceManager, span: Span, directives: &[Loc], macros: &[Span]) -> Option<Span> {
    let lo = sm.file_loc_at_macro_start(span.lo)?;
    let hi = sm.file_loc_at_macro_end(span.hi)?;
    let (_, offset) = sm.offset_of(hi)?;
    if lo >= hi || sm.loc_in_range_of(lo, offset) != Some(hi) {
        return None;
    }
    let d = directives.partition_point(|&at| at < lo);
    if directives.get(d).is_some_and(|&at| at < hi) {
        return None;
    }
    let first = macros.partition_point(|span| span.lo < lo);
    let end = macros.partition_point(|span| span.lo < hi);
    if (first > 0 && macros[first - 1].hi > lo) || (end > first && macros[end - 1].hi > hi) {
        return None;
    }
    Some(Span::new(lo, hi))
}

/// True when `loc` is produced by a `#define` replacement list (i.e. walking
/// `immediate_spelling_loc` through any `MacroArg` layers reaches a `Macro`
/// entry rather than file text).
fn is_macro_body_token(sm: &SourceManager, mut loc: Loc) -> bool {
    if !loc.is_macro() {
        return false;
    }
    for _ in 0..1024 {
        let Some(info) = sm.expansion_info(loc) else { return false };
        match info.kind {
            ExpansionKind::Macro { .. } => return true,
            ExpansionKind::MacroArg => {
                loc = sm.immediate_spelling_loc(loc);
                if !loc.is_macro() {
                    return false;
                }
            }
            ExpansionKind::Embed => return false,
        }
    }
    false
}

/// Resolves the outermost macro invocation `(macro_name, site)` that expanded
/// `loc`, walking outward from `loc` until reaching a file location.
fn outermost_macro_invocation(
    sm: &SourceManager,
    interner: &Interner,
    mut loc: Loc,
) -> Option<(Symbol, Loc)> {
    let mut last_macro: Option<(Span, Loc)> = None;
    for _ in 0..1024 {
        if !loc.is_macro() {
            break;
        }
        let info = sm.expansion_info(loc)?;
        if let ExpansionKind::Macro { name } = info.kind {
            last_macro = Some((name, info.expansion.lo));
        }
        loc = info.expansion.lo;
    }
    if loc.is_macro() || !loc.is_file() {
        return None;
    }
    let (name_span, site_lo) = last_macro?;
    let site = if site_lo.is_file() { site_lo } else { loc };
    if !site.is_file() {
        return None;
    }
    let name_text = sm.span_text(name_span).or_else(|| {
        let sp = Span::new(sm.spelling_loc(name_span.lo), sm.spelling_loc(name_span.hi));
        sm.span_text(sp)
    })?;
    if name_text.is_empty() {
        return None;
    }
    Some((interner.intern(name_text), site))
}

/// Records the macro-produced opening cause for namespace opening `decl` whose
/// `full` extent has no plain run (spec/ast.md §4.3.1): `full` must start or
/// end strictly inside an outermost macro invocation, and the opening's
/// `namespace` keyword, name, or brace must be produced by that invocation.
fn detect_macro_opening(
    ast: &crate::Ast,
    sm: &SourceManager,
    interner: &Interner,
    decl: DeclId,
    full: Span,
) -> Option<MacroOpeningCause> {
    let starts_in_macro = full.lo.is_macro() && sm.file_loc_at_macro_start(full.lo).is_none();
    let ends_in_macro = full.hi.is_macro() && sm.file_loc_at_macro_end(full.hi).is_none();
    if !starts_in_macro && !ends_in_macro {
        return None;
    }
    let def = ast.namespace_def(decl)?;
    let head_tokens = [def.name.map(|s| s.lo), Some(def.namespace_kw), Some(def.lbrace)];
    let has_real_spelling = |tok: Loc| {
        let sp = sm.spelling_loc(tok);
        sp.is_file() && !sm.is_written_in_scratch_space(sp)
    };
    let pick_from = |tokens: &[Option<Loc>], site: Option<Loc>| -> Option<Loc> {
        let matches_site = |tok: Loc| site.is_none_or(|s| sm.expansion_loc(tok) == s);
        // Prefer a macro body token whose spelling lies in a real file (not
        // `<scratch space>`, e.g. falling back from a `##`-pasted namespace
        // name to `namespace` or `{`/`}`).
        tokens
            .iter()
            .copied()
            .flatten()
            .find(|&tok| {
                tok.is_macro()
                    && is_macro_body_token(sm, tok)
                    && matches_site(tok)
                    && has_real_spelling(tok)
            })
            .or_else(|| {
                tokens
                    .iter()
                    .copied()
                    .flatten()
                    .find(|&tok| tok.is_macro() && matches_site(tok) && has_real_spelling(tok))
            })
    };

    let chosen = if starts_in_macro {
        let boundary_site = sm.expansion_loc(full.lo);
        pick_from(&head_tokens, Some(boundary_site))
            .or_else(|| pick_from(&[def.rbrace], Some(boundary_site)))
            .or_else(|| pick_from(&head_tokens, None))
            .or_else(|| pick_from(&[def.rbrace], None))
            .or_else(|| {
                head_tokens
                    .into_iter()
                    .flatten()
                    .find(|&tok| tok.is_macro() && sm.expansion_loc(tok) == boundary_site)
            })
            .or_else(|| head_tokens.into_iter().flatten().find(|tok| tok.is_macro()))
    } else {
        // Only the closing boundary lies strictly inside an outermost invocation.
        let rbrace = def.rbrace.filter(|rb| rb.is_macro())?;
        let end_site = sm.expansion_loc(rbrace);
        pick_from(&head_tokens, Some(end_site))
            .or_else(|| has_real_spelling(rbrace).then_some(rbrace))
            .or(Some(rbrace))
    }?;

    let (macro_name, site) = outermost_macro_invocation(sm, interner, chosen)?;
    let spelled = sm.spelling_loc(chosen);
    if !spelled.is_file() {
        return None;
    }
    Some(MacroOpeningCause { macro_name, site, spelled })
}
