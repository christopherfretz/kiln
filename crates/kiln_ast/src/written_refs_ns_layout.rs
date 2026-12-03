//! Transient source evidence for namespace views (spec/ast.md §4.3.1).

use super::{RefUdirPath, WrittenRefs};
use crate::decl_extents::DeclExtents;
use crate::ids::DeclId;
use crate::names::DeclName;
use kiln_source::fx::FxHashMap;
use kiln_source::{Loc, SourceManager, Span};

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

    /// Builds the transient indices for a fresh, completely parsed unit.
    #[doc(hidden)]
    pub fn finish_ns_layout(
        &mut self,
        sm: &SourceManager,
        extents: &DeclExtents,
        mut directives: Vec<Loc>,
    ) {
        let Some(table) = &mut self.ns_layout else { return };
        directives.sort_unstable();
        let mut macros: Vec<_> = sm
            .expansion_entries(0)
            .filter(|entry| entry.parent.is_none())
            .map(|entry| sm.expansion_span(entry.info.base))
            .collect();
        table.runs_known = macros.iter().all(|s| s.lo.is_file() && s.hi.is_file() && s.lo <= s.hi);
        if table.runs_known {
            macros.sort_unstable_by_key(|span| span.lo);
            let mut hi = Loc::INVALID;
            for span in &mut macros {
                hi = hi.max(span.hi);
                span.hi = hi;
            }
            for (_, row) in extents.iter() {
                let file = plain_run(sm, row.full, &directives, &macros);
                if file != Some(row.full) {
                    table.runs.insert(row.full, file);
                }
            }
        }
        for (_, row) in extents.iter() {
            for span in [row.own, row.full] {
                let file = containing_file_range(sm, span);
                if file != Some(span) {
                    table.file_ranges.insert(span, file);
                }
            }
        }
        table.uses.sort_unstable_by_key(|row| (row.site, row.token));
        for (i, row) in table.uses.iter().enumerate() {
            table.by_name.entry(row.name).or_default().push(i as u32);
        }
        table.ready = true;
    }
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
