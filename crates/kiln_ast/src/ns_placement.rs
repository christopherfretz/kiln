//! Source and declaration indexes shared by the driver's placement queries.

use std::any::Any;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use kiln_lex::LexOptions;
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use crate::decl::DeclKind;
use crate::{Ast, DeclId};

/// One file's source instances and the preprocessing evidence for them.
#[derive(Debug, Default)]
pub struct PlacementFile {
    /// Start of each instance read from source in the unit.
    pub instances: Vec<Loc>,
    /// Number of inclusion directives that resolved to this file.
    pub includes: usize,
    /// Whether a pragma-once directive took effect in this file.
    pub once: bool,
    /// Whether a precompiled input supplied this file.
    pub precompiled: bool,
}

/// Preprocessor facts needed to build the placement index.
#[derive(Debug, Default)]
pub struct PlacementSources {
    /// Files by buffer identity.
    pub files: FxHashMap<FileId, PlacementFile>,
    /// Directives of entered inclusions by child instance base.
    pub entries: FxHashMap<Loc, Span>,
}

/// A declaration's textual extent in one instance.
#[derive(Clone, Copy, Debug)]
pub struct PlacementMember {
    /// Whole range, including the extent of a macro invocation if needed.
    pub span: Span,
    /// The declaration with this extent.
    pub decl: DeclId,
}

const _: () = assert!(size_of::<PlacementMember>() == 12);

/// One lexical scope containing a candidate.
#[derive(Clone, Copy, Debug)]
pub enum PlacementScope {
    /// A namespace opening and the admissible extent of its body.
    Namespace(DeclId, Span),
    /// A linkage-specification or export block, or any opening inside it.
    LinkageOrExport,
    /// An opening whose braces are in different instances.
    SpansFiles,
}

#[derive(Clone, Copy)]
struct MemberExtent {
    member: PlacementMember,
    raw: Span,
}

#[derive(Clone, Copy, Debug)]
struct IncludedMembers {
    directive: Span,
    /// Whether `directive.hi` begins a 2-byte CRLF terminator (`\r\n`), so
    /// `directive.hi + 1` splits that terminator and must be refused.
    crlf: bool,
    first: DeclId,
    last: DeclId,
}

#[derive(Clone, Copy, Debug)]
struct Macro {
    span: Span,
    empty: bool,
}

/// Lazily initialized driver-owned cache slot attached to [`PlacementIndex`].
#[derive(Default)]
struct AnyCache(OnceLock<Box<dyn Any + Send + Sync>>);

impl std::fmt::Debug for AnyCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() { "AnyCache(Init)" } else { "AnyCache(Empty)" })
    }
}

/// Read-only unit index, built lazily from §19 and the source manager.
#[derive(Debug)]
pub struct PlacementIndex {
    stamp: (usize, usize, usize, u32),
    /// Preprocessor provenance by file and by instance.
    pub sources: PlacementSources,
    /// Opening and instance are keys, so a binary search never mixes
    /// declarations in distinct openings of the same namespace.
    members: FxHashMap<(DeclId, Loc), Vec<PlacementMember>>,
    /// Members read through an inclusion contribute neighbours but no
    /// declaration extent to the includer's source gap.
    included: FxHashMap<(DeclId, Loc), Vec<IncludedMembers>>,
    /// Changes to the innermost containing scope in raw location order.
    scopes: Vec<ScopeChange>,
    macros: Vec<Macro>,
    /// Lazy query-time configuration-scope table cached beside the index.
    config_scope: AnyCache,
    /// Shared independently by configuration and annotation proofs.
    macro_closure: AnyCache,
    text_shape: AnyCache,
    /// Per-buffer file identities of the driver's file-entry query.
    file_entry: AnyCache,
}

impl Ast {
    /// Records the poison state after the frontend validates its textual observer.
    pub fn record_textual_observer(&self, poisoned: impl Iterator<Item = (Symbol, Loc)>) {
        self.textual_observer.get_or_init(|| poisoned.collect());
    }

    /// Whether the completed frontend can supply textual observer evidence.
    pub fn has_textual_observer(&self) -> bool {
        self.textual_observer.get().is_some()
    }

    /// Operand of the first active poison pragma for this identifier.
    pub fn textual_observer_poisoned(&self, name: Symbol) -> Option<Loc> {
        self.textual_observer.get()?.get(&name).copied()
    }

    /// Obtains the placement index for a finished unit and its matching
    /// source manager and preprocessing record. The record's stamp
    /// distinguishes a fresh record from one installed after the query.
    pub fn placement_index(
        &self,
        sm: &SourceManager,
        record_stamp: usize,
        sources: impl FnOnce() -> PlacementSources,
    ) -> Option<&PlacementIndex> {
        let opts = self.placement_lex_options?;
        let stamp = (
            self.decl_extents.len(),
            std::ptr::from_ref(sm).addr(),
            record_stamp,
            sm.expansion_count(),
        );
        let index = self
            .placement_index
            .get_or_init(|| Box::new(PlacementIndex::new(self, sm, opts, sources(), stamp)));
        (index.stamp == stamp).then_some(index)
    }
}

impl PlacementIndex {
    fn new(
        ast: &Ast,
        sm: &SourceManager,
        opts: LexOptions,
        sources: PlacementSources,
        stamp: (usize, usize, usize, u32),
    ) -> Self {
        let mut extents: FxHashMap<_, Vec<MemberExtent>> = FxHashMap::default();
        let mut scopes = Vec::new();
        for (decl, extent) in ast.decl_extents.iter() {
            if let Some(parent) = ast.decls.lexical_ctx(decl)
                && !ast.described_template(decl).is_some_and(|template| {
                    ast.decls.lexical_ctx(template) == Some(parent)
                        && ast.decl_extents.get(template).is_some()
                })
                && matches!(
                    ast.decls.get(parent).kind(),
                    DeclKind::TranslationUnit
                        | DeclKind::Namespace
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            {
                let lo = after_leading_splices(sm, opening_edge(sm, extent.full.lo, false), opts);
                let hi = opening_edge(sm, extent.full.hi, true);
                for raw_span in project(sm, &sources, lo, hi, true) {
                    let span = Span::new(after_leading_splices(sm, raw_span.lo, opts), raw_span.hi);
                    if span.lo < span.hi
                        && let Some((base, _)) = sm.entry_bounds(span.lo)
                    {
                        extents.entry((parent, base)).or_default().push(MemberExtent {
                            member: PlacementMember { span, decl },
                            raw: extent.full,
                        });
                    }
                }
            }
            if matches!(ast.decls.get(decl).kind(), DeclKind::LinkageSpec | DeclKind::Export)
                && extent.body.is_valid()
            {
                let lo = after_lbrace(ast, sm, opts, extent.body.lo);
                let hi = opening_edge(sm, extent.body.hi, true);
                for span in project(sm, &sources, lo, hi, false) {
                    if span.lo < span.hi {
                        scopes.push((span, decl, PlacementScope::LinkageOrExport));
                    }
                }
            }
        }
        namespace_bodies(ast, sm, opts, &sources, &mut scopes);
        let members =
            extents.into_iter().map(|(key, list)| (key, normalize_members(sm, list))).collect();
        let included = included_members(ast, sm, opts, &sources, &members);
        let scopes = scope_changes(ast, &scopes);
        let macros = macro_spans(sm, opts, &sources);
        Self {
            stamp,
            sources,
            members,
            included,
            scopes,
            macros,
            config_scope: AnyCache::default(),
            macro_closure: AnyCache::default(),
            text_shape: AnyCache::default(),
            file_entry: AnyCache::default(),
        }
    }

    /// Returns the lazily initialized query-time configuration-scope cache
    /// attached to this placement index.
    pub fn config_scope<T: Send + Sync + 'static>(&self, init: impl FnOnce() -> T) -> &T {
        self.config_scope
            .0
            .get_or_init(|| Box::new(init()))
            .downcast_ref::<T>()
            .expect("PlacementIndex::config_scope called with inconsistent cache type")
    }

    /// Returns the macro graph without entering the configuration-scope
    /// initializer, which itself uses this graph.
    pub fn macro_closure<T: Send + Sync + 'static>(&self, init: impl FnOnce() -> T) -> &T {
        self.macro_closure
            .0
            .get_or_init(|| Box::new(init()))
            .downcast_ref::<T>()
            .expect("PlacementIndex::macro_closure called with inconsistent cache type")
    }

    /// Per-record text hygiene and include boundaries for annotation proofs.
    pub fn text_shape<T: Send + Sync + 'static>(&self, init: impl FnOnce() -> T) -> &T {
        self.text_shape
            .0
            .get_or_init(|| Box::new(init()))
            .downcast_ref::<T>()
            .expect("PlacementIndex::text_shape called with inconsistent cache type")
    }

    /// The driver's per-buffer file identities for its file-entry query,
    /// computed at the first query of the unit and kept with this index.
    pub fn file_entry<T: Send + Sync + 'static>(&self, init: impl FnOnce() -> T) -> &T {
        self.file_entry
            .0
            .get_or_init(|| Box::new(init()))
            .downcast_ref::<T>()
            .expect("PlacementIndex::file_entry called with inconsistent cache type")
    }

    /// Innermost scope at the file position.
    pub fn scope_at(&self, at: Loc) -> Option<PlacementScope> {
        self.opening_at(at).map(|(_, scope)| scope)
    }

    /// The innermost namespace or linkage/export opening at a written
    /// position. This also identifies openings where a paste is refused.
    pub fn lexical_opening_at(&self, at: Loc) -> Option<DeclId> {
        self.opening_at(at).map(|(decl, _)| decl)
    }

    fn opening_at(&self, at: Loc) -> Option<(DeclId, PlacementScope)> {
        let n = self.scopes.partition_point(|&(pos, _)| pos <= at);
        n.checked_sub(1).and_then(|i| self.scopes[i].1)
    }

    /// Adjacent members. The left member may contain `at`, which is a
    /// boundary failure when it strictly contains that position.
    pub fn neighbours(
        &self,
        opening: DeclId,
        base: Loc,
        at: Loc,
    ) -> (Option<PlacementMember>, Option<PlacementMember>) {
        let Some(list) = self.members.get(&(opening, base)) else { return (None, None) };
        let i = list.partition_point(|m| m.span.lo < at);
        (i.checked_sub(1).map(|j| list[j]), list.get(i).copied())
    }

    /// Merge into the physical neighbours any lexical members read from
    /// headers. The caller verifies the source gap using the physical rows.
    /// A declaration beginning or ending in a header can clip the raw
    /// gap at the directive. Return `None` for a position on that directive.
    pub fn paste_neighbours(
        &self,
        opening: DeclId,
        base: Loc,
        at: Loc,
        prev: Option<PlacementMember>,
        next: Option<PlacementMember>,
    ) -> Option<(Option<DeclId>, Option<DeclId>)> {
        let mut left = prev.map(|m| m.decl);
        let mut right = next.map(|m| m.decl);
        if let Some(groups) = self.included.get(&(opening, base)) {
            let i = groups.partition_point(|g| g.directive.lo < at);
            if let Some(g) = i.checked_sub(1).map(|j| &groups[j]) {
                if at < g.directive.hi || (g.crlf && at == g.directive.hi.with_offset(1)) {
                    return None;
                }
                if prev.is_none_or(|m| g.directive.hi >= m.span.hi) {
                    left = Some(g.last);
                }
            }
            if let Some(g) = groups.get(i)
                && next.is_none_or(|m| g.directive.lo <= m.span.lo)
            {
                right = Some(g.first);
            }
        }
        Some((left, right))
    }

    /// The split point in the sorted invocation ranges and whether the
    /// preceding range strictly contains this position.
    pub fn macro_position(&self, at: Loc) -> (usize, bool) {
        let i = self.macros.partition_point(|m| m.span.lo < at);
        (i, i.checked_sub(1).is_some_and(|i| at < self.macros[i].span.hi))
    }

    /// Empty macro invocations wholly inside the gap. The caller's
    /// already-computed split lies in the gap, so finding the start and
    /// iterating the ranges take time linear in the gap itself.
    pub fn empty_macros_in(&self, gap: Span, split: usize) -> impl Iterator<Item = Span> + '_ {
        let start = self.macros[..split.min(self.macros.len())]
            .iter()
            .rposition(|m| m.span.lo < gap.lo)
            .map_or(0, |i| i + 1);
        self.macros[start..]
            .iter()
            .take_while(move |m| m.span.lo < gap.hi)
            .filter_map(move |m| (m.empty && m.span.hi <= gap.hi).then_some(m.span))
    }
}

fn normalize_members(sm: &SourceManager, mut extents: Vec<MemberExtent>) -> Vec<PlacementMember> {
    extents.sort_unstable_by(|a, b| {
        let (a_span, b_span) = (a.member.span, b.member.span);
        (a_span.lo, std::cmp::Reverse(a_span.hi))
            .cmp(&(b_span.lo, std::cmp::Reverse(b_span.hi)))
            .then_with(|| {
                (sm.expansion_loc(a.raw.lo), a.raw.lo.is_macro())
                    .cmp(&(sm.expansion_loc(b.raw.lo), b.raw.lo.is_macro()))
            })
            .then_with(|| macro_order(sm, a.raw.lo, b.raw.lo).unwrap_or(Ordering::Equal))
            .then_with(|| a.member.decl.cmp(&b.member.decl))
    });
    // A tag introduced by another declaration can have an extent inside
    // its carrier. A macro can also emit two consecutive members whose
    // projected ranges overlap. Check raw positions to distinguish
    // sequential members from a tag inside the wider member.
    let mut outer = None::<MemberExtent>;
    let mut list = Vec::with_capacity(extents.len());
    for e in extents {
        let member = e.member;
        if let Some(o) = outer
            && member.span.hi <= o.member.span.hi
        {
            let start = macro_order(sm, e.raw.lo, o.raw.lo);
            if member.span == o.member.span {
                // The carrier and its tag may project onto the same
                // invocation. Equal raw extents, as for a declarator
                // group, still keep all of their members.
                if start.is_some_and(Ordering::is_gt)
                    && macro_order(sm, e.raw.hi, o.raw.hi).is_some_and(Ordering::is_le)
                {
                    continue;
                }
                outer = Some(e);
            } else {
                let starts_earlier =
                    member.span.lo == o.member.span.lo && start.is_some_and(Ordering::is_lt);
                let follows_wide = member.span.hi == o.member.span.hi
                    && macro_order(sm, e.raw.lo, o.raw.hi).is_some_and(Ordering::is_ge);
                if !(starts_earlier || follows_wide) {
                    continue;
                }
            }
        } else {
            outer = Some(e);
        }
        list.push(member);
    }
    for group in list.chunk_by_mut(|a, b| a.span.lo == b.span.lo) {
        if group.len() > 1 {
            // All these members share one physical boundary. Keep the
            // first and last in declaration order and use the widest end.
            let end = group[0].span.hi;
            group.sort_unstable_by_key(|m| m.decl);
            for m in group {
                m.span.hi = end;
            }
        }
    }
    list
}

// Compare two tokens within an invocation by the path to the spelled
// invocation. A substituted argument occupies its parameter's place in
// that path regardless of when the preprocessor allocated its locations.
fn macro_order(sm: &SourceManager, left: Loc, right: Loc) -> Option<Ordering> {
    if !left.is_macro() || !right.is_macro() {
        return None;
    }
    if sm.entry_bounds(left).is_some_and(|(base, end)| base <= right && right <= end) {
        return Some(left.cmp(&right));
    }
    let path = |mut loc| {
        let mut path = vec![loc];
        while let Some(entry) = sm.expansion_info(loc) {
            loc = entry.expansion.lo;
            path.push(loc);
        }
        path
    };
    let left = path(left);
    let right = path(right);
    (left.last() == right.last()).then(|| left.iter().rev().cmp(right.iter().rev()))
}

type MemberEnds = (PlacementMember, PlacementMember);

fn included_members(
    ast: &Ast,
    sm: &SourceManager,
    opts: LexOptions,
    sources: &PlacementSources,
    members: &FxHashMap<(DeclId, Loc), Vec<PlacementMember>>,
) -> FxHashMap<(DeclId, Loc), Vec<IncludedMembers>> {
    if sources.entries.is_empty() {
        return FxHashMap::default();
    }
    let owners: FxHashMap<_, _> = ast
        .namespace_defs()
        .filter_map(|opening| {
            let loc = sm.expansion_loc(opening.lbrace);
            sm.entry_bounds(loc).map(|(base, _)| (opening.decl, base))
        })
        .collect();
    let mut pending = BTreeMap::<Loc, FxHashMap<DeclId, MemberEnds>>::new();
    for (&(opening, base), list) in members {
        if owners.get(&opening) != Some(&base)
            && sources.entries.contains_key(&base)
            && let (Some(&first), Some(&last)) = (list.first(), list.last())
        {
            pending.entry(base).or_default().insert(opening, (first, last));
        }
    }
    // An entry's parent predates it. Fold each child into its directive
    // once per opening, after any deeper members have been folded into it.
    let mut out = FxHashMap::<_, Vec<IncludedMembers>>::default();
    while let Some((base, openings)) = pending.pop_last() {
        let raw_dir = sources.entries[&base];
        let directive = Span::new(after_leading_splices(sm, raw_dir.lo, opts), raw_dir.hi);
        let line_end = Span::new(directive.hi, directive.hi.with_offset(2));
        let crlf = sm.span_text(line_end) == Some("\r\n");
        let Some((parent, _)) = sm.entry_bounds(directive.lo).filter(|&(p, _)| p < base) else {
            continue;
        };
        for (opening, (first, last)) in openings {
            out.entry((opening, parent)).or_default().push(IncludedMembers {
                directive,
                crlf,
                first: first.decl,
                last: last.decl,
            });
            if owners.get(&opening) != Some(&parent) && sources.entries.contains_key(&parent) {
                let first = PlacementMember { span: directive, decl: first.decl };
                let last = PlacementMember { span: directive, decl: last.decl };
                pending
                    .entry(parent)
                    .or_default()
                    .entry(opening)
                    .and_modify(|(head, tail)| {
                        if (first.span.lo, first.decl) < (head.span.lo, head.decl) {
                            *head = first;
                        }
                        if (last.span.hi, last.decl) > (tail.span.hi, tail.decl) {
                            *tail = last;
                        }
                    })
                    .or_insert((first, last));
            }
        }
    }
    for groups in out.values_mut() {
        groups.sort_unstable_by_key(|g| g.directive.lo);
    }
    out
}

type Body = (Span, DeclId, PlacementScope);
type ScopeChange = (Loc, Option<(DeclId, PlacementScope)>);

fn namespace_bodies(
    ast: &Ast,
    sm: &SourceManager,
    opts: LexOptions,
    sources: &PlacementSources,
    scopes: &mut Vec<Body>,
) {
    let mut lexical = FxHashMap::default();
    for opening in ast.namespace_defs() {
        let lo = after_lbrace(ast, sm, opts, opening.lbrace);
        let hi =
            opening.rbrace.map(|r| after_leading_splices(sm, opening_edge(sm, r, false), opts));
        let spans_files = hi.is_none_or(|hi| sm.same_entry_distance(lo, hi).is_none());
        let wrapped = wrapper(ast, &mut lexical, opening.decl).is_some();
        let Some(hi) = hi.or_else(|| sm.entry_bounds(lo).map(|(_, end)| end)) else {
            continue;
        };
        for span in project(sm, sources, lo, hi, false) {
            let scope = if wrapped {
                PlacementScope::LinkageOrExport
            } else if spans_files {
                PlacementScope::SpansFiles
            } else {
                PlacementScope::Namespace(opening.decl, span)
            };
            // The byte just before the closing-brace token belongs to
            // the opening. The next byte does not.
            let end = span.hi.with_offset(1);
            scopes.push((Span::new(span.lo, end), opening.decl, scope));
        }
    }
}

fn after_lbrace(ast: &Ast, sm: &SourceManager, opts: LexOptions, brace: Loc) -> Loc {
    if brace.is_macro() {
        opening_edge(sm, brace, true)
    } else {
        kiln_lex::token_end(sm, ast.symbols(), brace, opts).unwrap_or(Loc::INVALID)
    }
}

/// Advances a file location past any consecutive leading Phase-2 line splices
/// (`\<NL>`, `\<CR><NL>`, `??/<NL>` with trigraphs, etc.) that the lexer keeps
/// at the start of a token's span when a non-whitespace token follows.
pub fn after_leading_splices(sm: &SourceManager, loc: Loc, opts: LexOptions) -> Loc {
    let Some((file, off)) = sm.offset_of(loc) else {
        return loc;
    };
    let end = kiln_lex::skip_line_splices(sm.text(file), off as usize, opts.trigraphs);
    let delta = u32::try_from(end.saturating_sub(off as usize)).unwrap_or(0);
    if delta > 0 { loc.with_offset(delta) } else { loc }
}

fn macro_spans(sm: &SourceManager, opts: LexOptions, sources: &PlacementSources) -> Vec<Macro> {
    let nonempty = sm.macro_output_sites();
    let mut macros: Vec<_> = sm
        .expansion_entries(0)
        .filter(|e| matches!(e.info.kind, ExpansionKind::Macro { .. }))
        .map(|e| {
            let raw = sm.expansion_span(e.info.base);
            let span = Span::new(after_leading_splices(sm, raw.lo, opts), raw.hi);
            Macro { span, empty: !nonempty.contains(&raw.lo) }
        })
        .chain(sm.empty_macro_invocations().into_iter().map(|raw| {
            let raw_lo = opening_edge(sm, raw.lo, false);
            let span =
                Span::new(after_leading_splices(sm, raw_lo, opts), opening_edge(sm, raw.hi, true));
            Macro { span, empty: !nonempty.contains(&raw_lo) }
        }))
        .flat_map(|m| {
            project(sm, sources, m.span.lo, m.span.hi, false)
                .into_iter()
                .map(move |span| Macro { span, ..m })
        })
        .filter(|m| m.span.lo < m.span.hi)
        .collect();
    macros.sort_unstable_by_key(|m| (m.span.lo, std::cmp::Reverse(m.span.hi), m.empty));
    let mut top = 0;
    for i in 0..macros.len() {
        let m = macros[i];
        if top > 0 && m.span.lo < macros[top - 1].span.hi {
            let outer = &mut macros[top - 1];
            outer.span.hi = outer.span.hi.max(m.span.hi);
            outer.empty &= m.empty;
        } else {
            macros[top] = m;
            top += 1;
        }
    }
    macros.truncate(top);
    macros
}

fn opening_edge(sm: &SourceManager, at: Loc, end: bool) -> Loc {
    if at.is_macro() {
        let span = sm.expansion_span(at);
        if end { span.hi } else { span.lo }
    } else {
        at
    }
}

/// Project a source range onto the file instances in which it starts or
/// ends. A child inclusion comes between the endpoints of its directive.
/// A member extent incorporates the whole directive when its start or
/// end came from the header. A body begins or ends at the nearer edge.
fn project(
    sm: &SourceManager,
    src: &PlacementSources,
    lo: Loc,
    hi: Loc,
    cover_directives: bool,
) -> Vec<Span> {
    let start = |inc: &Span| if cover_directives { inc.lo } else { inc.hi };
    let end = |inc: &Span| if cover_directives { inc.hi } else { inc.lo };
    if sm.same_entry_distance(lo, hi).is_some() {
        return vec![Span::new(lo, hi)];
    }
    let (Some((mut left, mut left_end)), Some((mut right, _))) =
        (sm.entry_bounds(lo), sm.entry_bounds(hi))
    else {
        return Vec::new();
    };
    let (mut lo, mut hi) = (lo, hi);
    let mut out = Vec::new();
    while left != right {
        // A parent instance was allocated before its children.
        if left > right {
            out.push(Span::new(lo, left_end));
            let Some(at) = src
                .entries
                .get(&left)
                .map(start)
                .and_then(|loc| sm.entry_bounds(loc).map(|bounds| (loc, bounds)))
            else {
                return Vec::new();
            };
            (lo, (left, left_end)) = at;
        } else {
            out.push(Span::new(right, hi));
            let Some(at) = src
                .entries
                .get(&right)
                .map(end)
                .and_then(|loc| sm.entry_bounds(loc).map(|bounds| (loc, bounds.0)))
            else {
                return Vec::new();
            };
            (hi, right) = at;
        }
    }
    if lo <= hi {
        out.push(Span::new(lo, hi));
    }
    out
}

fn wrapper(
    ast: &Ast,
    known: &mut FxHashMap<DeclId, Option<DeclId>>,
    opening: DeclId,
) -> Option<DeclId> {
    let mut path = Vec::new();
    let mut scope = Some(opening);
    let found = loop {
        let Some(d) = scope else { break None };
        if let Some(&w) = known.get(&d) {
            break w;
        }
        if matches!(ast.decls.get(d).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            break Some(d);
        }
        path.push(d);
        scope = ast.decls.lexical_ctx(d).filter(|&p| p != d);
    };
    for d in path {
        known.insert(d, found);
    }
    found
}

fn scope_changes(ast: &Ast, bodies: &[Body]) -> Vec<ScopeChange> {
    let mut events = Vec::with_capacity(bodies.len() * 2);
    let mut depth: FxHashMap<DeclId, usize> = FxHashMap::default();
    for (i, &(span, decl, _)) in bodies.iter().enumerate() {
        let mut chain = Vec::new();
        let mut parent = Some(decl);
        while let Some(p) = parent.filter(|p| !depth.contains_key(p)) {
            chain.push(p);
            parent = ast.decls.lexical_ctx(p).filter(|&q| q != p);
        }
        let mut d = parent.and_then(|p| depth.get(&p)).copied().unwrap_or(0);
        for p in chain.into_iter().rev() {
            d += 1;
            depth.insert(p, d);
        }
        events.push((span.lo, true, (depth[&decl], decl, i)));
        events.push((span.hi, false, (depth[&decl], decl, i)));
    }
    events.sort_unstable();
    let mut active = BTreeSet::new();
    let mut out = Vec::new();
    for group in events.chunk_by(|a, b| a.0 == b.0) {
        for &(_, begin, key) in group {
            if begin {
                active.insert(key);
            } else {
                active.remove(&key);
            }
        }
        out.push((group[0].0, active.last().map(|&(_, decl, i)| (decl, bodies[i].2))));
    }
    out
}
