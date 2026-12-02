//! Source and declaration indexes shared by the driver's placement queries.

use std::collections::BTreeSet;

use kiln_lex::LexOptions;
use kiln_source::fx::FxHashMap;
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
    /// A linkage-specification or export block, including an opening
    /// that would put the paste under different linkage or export.
    LinkageOrExport,
    /// An opening whose braces are in different instances.
    SpansFiles,
}

#[derive(Clone, Copy, Debug)]
struct Macro {
    span: Span,
    empty: bool,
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
    /// Changes to the innermost containing scope in raw location order.
    scopes: Vec<(Loc, Option<PlacementScope>)>,
    macros: Vec<Macro>,
}

impl Ast {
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
        let mut members: FxHashMap<_, Vec<PlacementMember>> = FxHashMap::default();
        let mut scopes = Vec::new();
        for (decl, extent) in ast.decl_extents.iter() {
            if let Some(parent) = ast.decls.lexical_ctx(decl)
                && matches!(
                    ast.decls.get(parent).kind(),
                    DeclKind::TranslationUnit
                        | DeclKind::Namespace
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            {
                let lo = opening_edge(sm, extent.full.lo, false);
                let hi = opening_edge(sm, extent.full.hi, true);
                for span in project(sm, &sources, lo, hi, true) {
                    if span.lo < span.hi
                        && let Some((base, _)) = sm.entry_bounds(span.lo)
                    {
                        members
                            .entry((parent, base))
                            .or_default()
                            .push(PlacementMember { span, decl });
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
        for list in members.values_mut() {
            list.sort_unstable_by_key(|m| (m.span.lo, std::cmp::Reverse(m.span.hi), m.decl));
            // An elaborated tag can have a namespace-scope row strictly
            // inside the declaration that carries it. Only the carrier
            // occupies the member boundary. Equal spans keep every member
            // of a declarator group or a multi-member macro invocation.
            let mut outer = Span::INVALID;
            let mut kept = 0;
            for i in 0..list.len() {
                let member = list[i];
                if member.span.hi <= outer.hi && member.span != outer {
                    continue;
                }
                outer = member.span;
                list[kept] = member;
                kept += 1;
            }
            list.truncate(kept);
        }

        let scopes = scope_changes(ast, scopes);
        let macros = macro_spans(sm, &sources);
        Self { stamp, sources, members, scopes, macros }
    }

    /// Innermost scope at the file position.
    pub fn scope_at(&self, at: Loc) -> Option<PlacementScope> {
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

type Body = (Span, DeclId, PlacementScope);

fn namespace_bodies(
    ast: &Ast,
    sm: &SourceManager,
    opts: LexOptions,
    sources: &PlacementSources,
    scopes: &mut Vec<Body>,
) {
    let mut wrappers = FxHashMap::default();
    let mut lexical = FxHashMap::default();
    for opening in ast.namespace_defs() {
        let w = wrapper(ast, &mut lexical, opening.decl);
        wrappers
            .entry(ast.first(opening.decl))
            .and_modify(|entry: &mut (Option<DeclId>, bool)| entry.1 |= entry.0 != w)
            .or_insert((w, false));
    }
    for opening in ast.namespace_defs() {
        let lo = after_lbrace(ast, sm, opts, opening.lbrace);
        let hi = opening.rbrace.map(|r| opening_edge(sm, r, false));
        let spans_files = hi.is_none_or(|hi| sm.same_entry_distance(lo, hi).is_none());
        let different_wrapper =
            lexical[&opening.decl].is_some() && wrappers[&ast.first(opening.decl)].1;
        let Some(hi) = hi.or_else(|| sm.entry_bounds(lo).map(|(_, end)| end)) else {
            continue;
        };
        for span in project(sm, sources, lo, hi, false) {
            let scope = if spans_files {
                PlacementScope::SpansFiles
            } else if different_wrapper {
                PlacementScope::LinkageOrExport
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

fn macro_spans(sm: &SourceManager, sources: &PlacementSources) -> Vec<Macro> {
    let nonempty = sm.macro_output_sites();
    let mut macros: Vec<_> = sm
        .expansion_entries(0)
        .filter(|e| matches!(e.info.kind, ExpansionKind::Macro { .. }))
        .map(|e| {
            let span = sm.expansion_span(e.info.base);
            Macro { span, empty: !nonempty.contains(&span.lo) }
        })
        .chain(sm.empty_macro_invocations().into_iter().map(|raw| {
            let span = Span::new(opening_edge(sm, raw.lo, false), opening_edge(sm, raw.hi, true));
            Macro { span, empty: !nonempty.contains(&span.lo) }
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

fn scope_changes(ast: &Ast, bodies: Vec<Body>) -> Vec<(Loc, Option<PlacementScope>)> {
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
        out.push((group[0].0, active.last().map(|&(_, _, i)| bodies[i].2)));
    }
    out
}
