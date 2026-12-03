//! Transient source evidence for namespace views (spec/ast.md §4.3.1).

use super::{RefUdirPath, WrittenRefs};
use crate::decl::DeclArena;
use crate::decl_extents::DeclExtents;
use crate::ids::DeclId;
use crate::names::DeclName;
use kiln_source::fx::FxHashMap;
use kiln_source::macro_history::{MacroHistory, MacroState, PositionUse};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc, SourceManager, Span};
use std::sync::{Arc, Mutex};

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

#[derive(Clone, Debug, Default)]
pub(crate) struct NsLayout {
    /// Sorted by invocation or spelling site after parsing.
    pub uses: Vec<ElaboratedUse>,
    /// Indices in `uses`, grouped by name.
    pub by_name: FxHashMap<DeclName, Vec<u32>>,
    /// Spans that are not plain runs, or whose full macro invocations
    /// must be substituted for their endpoints.
    runs: FxHashMap<Span, Option<Span>>,
    /// File locations of declaration extents that use macro locations
    /// or cross an inclusion. Containment uses invocation ranges.
    file_ranges: FxHashMap<Span, Option<Span>>,
    /// Parse finished with both tables and fresh preprocessing evidence.
    pub ready: bool,
    /// Every outermost expansion has a usable file range.
    runs_known: bool,
    /// Uncarried preprocessing evidence for the current translation.
    pub macros: Option<MacroHistory>,
    /// Merged file ranges of function bodies with verified braces.
    bodies: Vec<Span>,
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
            let i = self.bodies.partition_point(|body| body.lo < span.lo);
            i != 0 && span.lo < self.bodies[i - 1].hi && span.hi <= self.bodies[i - 1].hi
        })
    }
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

    /// Builds the transient indices for a fresh, completely parsed unit.
    #[doc(hidden)]
    pub fn finish_ns_layout(
        &mut self,
        sm: &SourceManager,
        decls: &DeclArena,
        extents: &DeclExtents,
        mut directives: Vec<Loc>,
        macros: Option<MacroHistory>,
    ) {
        let Some(table) = &mut self.ns_layout else { return };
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
            for (_, row) in extents.iter() {
                let file = plain_run(sm, row.full, &directives, &expansions);
                if file != Some(row.full) {
                    table.runs.insert(row.full, file);
                }
            }
        }
        let mut bodies = Vec::new();
        for (d, row) in extents.iter() {
            for span in [row.own, row.full, row.body].into_iter().filter(|s| s.is_valid()) {
                let file = containing_file_range(sm, span);
                if file != Some(span) {
                    table.file_ranges.insert(span, file);
                }
            }
            if decls.function(d).is_some_and(|f| f.body.is_some())
                && sm.span_text(row.body).is_some_and(|s| s.starts_with('{'))
            {
                bodies.push(row.body);
            }
        }
        bodies.sort_unstable_by_key(|s| s.lo);
        for span in bodies {
            if let Some(last) = table.bodies.last_mut()
                && span.lo <= last.hi
            {
                last.hi = last.hi.max(span.hi);
            } else {
                table.bodies.push(span);
            }
        }
        table.macros = macros;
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
        table.uses.sort_unstable_by_key(|row| (row.site, row.token));
        for (i, row) in table.uses.iter().enumerate() {
            table.by_name.entry(row.name).or_default().push(i as u32);
        }
        table.ready = true;
    }
}

fn overlaps_any(sorted_disjoint: &[Span], extent: Span) -> bool {
    let i = sorted_disjoint.partition_point(|s| s.hi <= extent.lo);
    sorted_disjoint.get(i).is_some_and(|s| s.lo < extent.hi)
}

fn merge_spans(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable_by_key(|s| (s.lo, s.hi));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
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
