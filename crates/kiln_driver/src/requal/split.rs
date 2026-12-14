//! Ordered in-place wrap segments for namespace-split projection (WP-4710).

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, NamespaceData};
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    BoundarySide, NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitDirectivePair,
    SplitNamespaceBinding, SplitSegment, SplitSide, SplitUsingDirective,
    is_split_instantiation_backing, split_decl_file_spans,
};
use kiln_ast::ns_placement::PlacementScope;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{QualLink, RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_pp::{PpRecord, PpRecordScope};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use crate::placement::{PlacementReason, placement_admissible};

use super::in_place::{outer_opening, skip_cxx_linkage};
use super::member::check_macro;
pub use super::split_reopen::{SplitReopenChain, SplitReopenComponent, SplitReopenGroup};
use super::split_reopen::{opening_body_bounds, validate_reopen_chain};
use super::{
    AddedUsingDirective, RequalReason, RequalSession, check_namespace_token, check_root_boundary,
    check_source_site, has_redirected_namespace_opening, lex_written_name, lookup_kind,
    lookup_refusal, respell_admissible, scope_set, written_macro, written_name,
};

/// One contiguous half-open wrap segment `[start, end)` within a physical
/// lexical namespace opening of an in-place namespace split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpeningWrapSegment {
    /// Physical lexical namespace opening (a top-level opening of the old root,
    /// or a nested namespace opening inside one, including nested-namespace-definition
    /// components and unnamed namespaces).
    pub opening: DeclId,
    /// Start of the segment (`None` = the opening's `{`, `Some(loc)` = close/reopen boundary).
    pub start: Option<Loc>,
    /// End of the segment (`None` = the opening's `}`, `Some(loc)` = close/reopen boundary).
    pub end: Option<Loc>,
    /// Side of the split this segment belongs to.
    pub side: SplitSide,
}

/// Why a segmented in-place namespace split session could not be certified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SplitSegmentRefusal {
    /// Index of the offending segment in the input `segments` slice, if known.
    pub segment: Option<usize>,
    /// Offending physical lexical namespace opening, if known.
    pub opening: Option<DeclId>,
    /// File location of the refusal, or of the opening when no cut or
    /// directive site is available.
    pub boundary: Option<Loc>,
    /// Offending declaration (for example, a straddling declaration or block), if known.
    pub decl: Option<DeclId>,
    /// Closed refusal reason.
    pub reason: RequalReason,
}

/// A text-owning member whose placement in a cut opening could not be proved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnplacedMember {
    /// Lexical opening whose segments could contain this declaration.
    pub opening: DeclId,
    /// Declaration without a usable extent in this unit.
    pub decl: DeclId,
}

impl SplitSegmentRefusal {
    pub(super) fn new(
        segment: Option<usize>,
        opening: Option<DeclId>,
        boundary: Option<Loc>,
        decl: Option<DeclId>,
        reason: RequalReason,
    ) -> Self {
        Self { segment, opening, boundary, decl, reason }
    }
}

pub(super) fn locate_refusal(
    ast: &Ast,
    sm: &SourceManager,
    edited_openings: &[DeclId],
    segments: &[OpeningWrapSegment],
    mut refusal: SplitSegmentRefusal,
) -> SplitSegmentRefusal {
    let first =
        segments.first().map(|seg| seg.opening).or_else(|| edited_openings.first().copied());
    let fallback = first.map(|op| outer_opening(ast, op).map_or(op, |root| root.decl));
    refusal.opening = refusal.opening.or(fallback);
    let file_loc = |loc| {
        let at = sm.expansion_loc(loc);
        (at.is_file() && sm.entry_bounds(at).is_some()).then_some(at)
    };
    refusal.boundary = refusal
        .boundary
        .and_then(file_loc)
        .or_else(|| {
            let opening = ast.namespace_def(refusal.opening?)?;
            file_loc(opening.namespace_kw)
        })
        .or_else(|| file_loc(ast.namespace_def(fallback?)?.namespace_kw));
    refusal
}

/// Exact lookup of the namespace prefix of a retained written name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedNamespaceLookup {
    /// Lookup at each written component, stopping on absence or ambiguity.
    pub components: Vec<SplitNamespaceBinding>,
    /// Checked replacement for the namespace prefix, to be written with `::`,
    /// or the reason it could not be certified.
    pub rooted_retained: Result<Vec<Symbol>, RequalReason>,
}

fn written_namespace_prefix(ast: &Ast, mut link: QualLink) -> Result<WrittenRefId, RequalReason> {
    while let QualLink::Entry(prefix) = link {
        let row = ast.written_refs.get(prefix);
        if row.entity.is_some_and(|d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
        }) {
            return Ok(prefix);
        }
        link = row.qualifier.link();
    }
    Err(RequalReason::NotNamespaceMember)
}

pub(super) fn retained_namespace_lookup(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<RetainedNamespaceLookup, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    if !session.opening_split || id.index() >= refs.len() {
        return Err(R::NoEvidence);
    }
    let terminal = session.written_terminal(id);
    let terminal_row = refs.get(terminal);
    let input = refs.get(id);
    let alias_target = input.role == RefRole::NamespaceAlias;
    let namespace_name = alias_target || input.role == RefRole::Nns;
    let unqualified_member = !namespace_name && input.qualifier.link() == QualLink::None;
    let head = if namespace_name || unqualified_member {
        id
    } else {
        written_namespace_prefix(ast, input.qualifier.link())?
    };
    let row = refs.get(head);
    let original = written_name(session, head, row)?;
    let Some(entity) = row.entity else { return Err(R::NoEvidence) };
    let expected = if unqualified_member {
        session.projected_owner(entity)?
    } else {
        session.original_lookup()?.namespace(NsRef::Real(entity)).map_err(lookup_refusal)?
    };
    let declared = matches!(terminal_row.role, RefRole::Redecl | RefRole::SpecTarget)
        .then(|| refs.declared(terminal))
        .flatten();
    let mut path = original.qualifier;
    path.push(original.terminal);
    let scopes = scope_set(
        session,
        terminal_row,
        declared,
        original.written,
        original.rooted,
        &[(!original.rooted).then_some(path[0])],
    )?;
    let site = (original.start, scopes.first);
    let lookup = session.edited_lookup()?;
    if !matches!(lookup.edit_namespace(site.0, site.1).map_err(lookup_refusal)?, NsRef::Real(_)) {
        return Err(R::QualifierUnstable);
    }
    if !original.rooted && has_redirected_namespace_opening(session, original.start)? {
        return Err(R::NoEvidence);
    }
    let replay = |enclosing| {
        if unqualified_member {
            let (kind, _) = lookup_kind(ast, id, row, false)?;
            lookup
                .split_unqualified_member_binding_at((site.0, enclosing), original.name, kind)
                .map(|binding| vec![binding])
                .map_err(lookup_refusal)
        } else {
            lookup
                .split_namespace_bindings_at(
                    (site.0, enclosing),
                    &path,
                    original.rooted,
                    alias_target,
                )
                .map_err(lookup_refusal)
        }
    };
    let components = replay(scopes.first)?;
    for enclosing in scopes.iter().skip(1) {
        if replay(enclosing)? != components {
            return Err(R::NoEvidence);
        }
    }
    let rooted_retained = (|| {
        if unqualified_member {
            if !matches!(expected, NsRef::Real(_)) {
                return Err(R::QualifierUnstable);
            }
            return respell_admissible(session, id, 0, expected, true);
        }
        let rooted = lookup.path(expected).map_err(lookup_refusal)?.ok_or(R::NotNamespaceMember)?;
        if !original.rooted {
            check_root_boundary(session, original.start, original.start, true)?;
        }
        for &part in &rooted {
            check_macro(session, part, original.start)?;
        }
        if lookup.lookup_namespace_at(site.0, site.1, &rooted, true).map_err(lookup_refusal)?
            != Some(expected)
        {
            return Err(R::QualifierUnstable);
        }
        Ok(rooted)
    })();
    Ok(RetainedNamespaceLookup { components, rooted_retained })
}

#[derive(Clone, Copy)]
struct IndexedSegment {
    input_idx: Option<usize>,
    start: Option<Loc>,
    end: Option<Loc>,
    side: SplitSide,
}

type OpeningMap = HashMap<DeclId, Vec<IndexedSegment>>;
type DirectiveMeta = HashMap<Loc, (Option<usize>, DeclId)>;

pub(super) fn build_split_session<'a, 'c>(
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    (edited_openings, segments): (&[DeclId], &[OpeningWrapSegment]),
    new_root: Symbol,
    added: &[AddedUsingDirective<'_>],
    pair: Option<SplitDirectivePair<'_>>,
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    use RequalReason as R;

    let session = RequalSession {
        opening_split: true,
        ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
    };
    validate_edited_openings(ast, edited_openings, segments)?;

    let opts = ast
        .placement_lex_options
        .ok_or_else(|| SplitSegmentRefusal::new(None, None, None, None, R::NoEvidence))?;
    validate_new_root(ast, opts, new_root)?;

    let (old_root_primary, old_root, order, by_opening) =
        collect_and_propagate_segments(ast, sm, pp, opts, segments)?;

    // Validate every root opening whose initial segment moves (`namespace old_root` -> `new_root`).
    for &op in &order {
        let def = ast.namespace_def(op).expect("validated opening");
        if skip_cxx_linkage(ast, def.parent) == ast.tu {
            let seg0 = by_opening[&op][0];
            if seg0.side == SplitSide::Moved {
                validate_renamed_root_header(&session, def, old_root, new_root, seg0.input_idx)?;
            }
        }
    }

    // Validate every explicit cut boundary on every explicitly segmented opening,
    // retaining one certified close/reopen plan per distinct boundary.
    let mut reopen_chains = Vec::new();
    let mut seen_boundaries = HashSet::new();
    for &op in &order {
        let segs = &by_opening[&op];
        for pair in segs.windows(2) {
            let b = pair[1].start.expect("validated cut boundary");
            let offending = pair[0].input_idx.or(pair[1].input_idx);
            let chain = validate_cut_boundary(
                &session,
                opts,
                op,
                (b, pair[1].side),
                (old_root, new_root),
                offending,
            )?;
            if seen_boundaries.insert(b) {
                reopen_chains.push(chain);
            }
        }
    }

    let (effective, segmented_openings) =
        build_effective_segments(ast, sm, opts, old_root_primary, &by_opening)?;

    let mut unplaced_members = Vec::new();
    for op in segmented_openings {
        validate_no_straddle(ast, sm, op, &effective[&op], &mut unplaced_members)?;
    }

    let (directives, mut directive_meta) = validate_added_directives(&session, added, &effective)?;
    if let Some(pair) = pair {
        validate_directive_pair(&session, pair, &effective, &mut directive_meta)?;
    }

    let lowered: Vec<_> = segments
        .iter()
        .map(|s| SplitSegment { opening: s.opening, start: s.start, end: s.end, side: s.side })
        .collect();
    let build_lookup = || match pair {
        Some(pair) => NamespaceLookupAt::with_split_directive_pair(
            ast,
            sm,
            &lowered,
            new_root,
            &directives,
            pair,
        ),
        None => NamespaceLookupAt::with_split_segments(ast, sm, &lowered, new_root, &directives),
    };
    let lookup =
        build_lookup().map_err(|err| map_view_error(ast, sm, err, &effective, &directive_meta))?;

    finalize_reopen_chains(ast, sm, &lookup, &mut reopen_chains);
    let mut session = RequalSession {
        opening_split: true,
        split_reopen_chains: reopen_chains,
        unplaced_members: unplaced_members.into_boxed_slice(),
        ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
    };
    session.edited.set(Ok(lookup)).expect("new requalification session");

    // WP-5136: a lookup through a written directive whose nominee the split
    // renames certifies only if some respelling of that directive certifies
    // on its row. Directives without one dangle; marking them can take
    // another directive's respelling away, so repeat until none is left.
    let mut dangling = HashSet::new();
    loop {
        let found = uncertifiable_renamed_directives(&session);
        if found.is_empty() {
            return Ok(session);
        }
        dangling.extend(found);
        let lookup = build_lookup()
            .map(|lookup| lookup.with_dangling_directives(dangling.iter().copied()))
            .map_err(|err| map_view_error(ast, sm, err, &effective, &directive_meta))?;
        let chains = std::mem::take(&mut session.split_reopen_chains);
        session = RequalSession {
            opening_split: true,
            unplaced_members: std::mem::take(&mut session.unplaced_members),
            split_reopen_chains: chains,
            ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
        };
        session.edited.set(Ok(lookup)).expect("new requalification session");
    }
}

fn validate_directive_pair(
    session: &RequalSession<'_, '_>,
    pair: SplitDirectivePair<'_>,
    effective: &OpeningMap,
    meta: &mut DirectiveMeta,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let retained = pair.retained_directive;
    let refuse = |reason| SplitSegmentRefusal::new(None, None, None, Some(retained), reason);
    let (id, row) = refs
        .iter()
        .find(|&(_, row)| row.role == RefRole::UsingDirective && row.enclosing == Some(retained))
        .ok_or_else(|| refuse(R::DirectiveNomination))?;
    let original = written_name(session, id, row).map_err(refuse)?;
    check_namespace_token(ast, &original, true).map_err(refuse)?;
    if !original.rooted {
        check_root_boundary(session, original.start, original.start, true).map_err(refuse)?;
    }
    for &part in pair.retained {
        check_macro(session, part, original.start).map_err(refuse)?;
    }
    if let Some(guard) = pair.guard {
        let (validated, sites) = validate_added_directives(
            session,
            &[AddedUsingDirective {
                at: guard.at,
                written: guard.target,
                rooted: true,
                target: guard.target,
                at_boundary: None,
            }],
            effective,
        )?;
        if validated[0].opening != ast.tu {
            return Err(SplitSegmentRefusal::new(
                None,
                Some(validated[0].opening),
                Some(guard.at),
                None,
                R::DirectiveSite,
            ));
        }
        meta.extend(sites);
    }
    Ok(())
}

fn finalize_reopen_chains(
    ast: &Ast,
    sm: &SourceManager,
    lookup: &NamespaceLookupAt<'_, '_>,
    chains: &mut [SplitReopenChain],
) {
    for chain in chains.iter_mut() {
        for group in &mut chain.groups {
            for comp in &mut group.components {
                let primary = ast.primary_context(comp.opening);
                comp.namespace = match chain.side {
                    SplitSide::Retained => NsRef::Real(primary),
                    SplitSide::Moved => {
                        lookup.split_moved_namespace(primary).unwrap_or(NsRef::Real(primary))
                    }
                };
            }
        }
    }
    chains.sort_by(|a, b| {
        tu_cmp(sm, a.boundary, b.boundary).then_with(|| a.boundary.cmp(&b.boundary))
    });
}

/// WP-5136: the written using-directive of row `id` and the namespace the
/// split gives it as nominee, when the split moves that nominee.
fn renamed_directive(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<Option<(DeclId, NsRef)>, RequalReason> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    if id.index() >= refs.len() {
        return Ok(None);
    }
    let row = refs.get(id);
    if row.role != RefRole::UsingDirective {
        return Ok(None);
    }
    let Some(directive) =
        row.enclosing.filter(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
    else {
        return Ok(None);
    };
    let lookup = session.edited_lookup()?;
    let nominee =
        lookup.split_directive_nominee(directive).ok().filter(|ns| matches!(ns, NsRef::New(_)));
    Ok(nominee.map(|nominee| (directive, nominee)))
}

/// WP-5136: the target that replaces the whole nomination of a directive
/// whose nominee the split renames: `replaced` is one more than its named
/// qualifier components, so the nominee's name goes too, and the target is
/// the renamed nominee itself.
pub(super) fn whole_nomination_target(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
) -> Result<Option<NsRef>, RequalReason> {
    let Some((_, nominee)) = renamed_directive(session, id)? else { return Ok(None) };
    let original = written_name(session, id, session.ast.written_refs.get(id))?;
    Ok((original.qualifier.len() + 1 == usize::from(replaced)).then_some(nominee))
}

/// WP-5136: respelling the nomination of a written using-directive whose
/// nominee namespace the split renames. The projection keeps the directive
/// nominating the renamed namespace
/// ([`NamespaceLookupAt::split_directive_renamed`]). The first `replaced`
/// qualifier components are replaced by `target`'s path; one more than the
/// qualifier's length replaces the nominee's name too, so the whole
/// nomination becomes `target`'s path. The spelling must nominate the renamed
/// namespace at the directive's position, else `QualifierUnstable` (the
/// spelling as written included, when it no longer finds it). `None` for
/// any other row or a directive whose nominee the split does not move.
pub(super) fn renamed_directive_spelling(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    rooted: bool,
) -> Result<Option<Vec<Symbol>>, RequalReason> {
    use RequalReason as R;
    let Some((directive, nominee)) = renamed_directive(session, id)? else {
        return Ok(None);
    };
    let ast = session.ast;
    let row = ast.written_refs.get(id);
    let lookup = session.edited_lookup()?;
    let original = written_name(session, id, row)?;
    if original.in_macro || !row.range.lo.is_file() {
        return Err(written_macro(session, row.range.lo)
            .map_or(R::InsideMacroInvocation, R::QualifierIsMacro));
    }
    check_namespace_token(ast, &original, true)?;
    let path = lookup.path(target).map_err(|_| R::NoEvidence)?.ok_or(R::UnsupportedForm)?;
    let replaced = usize::from(replaced);
    let spelling: Vec<_> = if let Some(suffix) = original.qualifier.get(replaced..) {
        path.iter().chain(suffix).copied().chain(std::iter::once(original.terminal)).collect()
    } else if replaced == original.qualifier.len() + 1 && !path.is_empty() {
        path.clone()
    } else {
        return Err(R::UnsupportedForm);
    };
    let rooted = rooted || (replaced == 0 && path.is_empty() && original.rooted);
    if rooted != original.rooted {
        check_root_boundary(session, original.start, original.start, rooted)?;
    }
    for &component in &path {
        check_macro(session, component, original.start)?;
    }
    let nominated =
        lookup.split_directive_respelling(directive, &spelling, rooted).map_err(lookup_refusal)?;
    if nominated != Some(nominee) {
        return Err(R::QualifierUnstable);
    }
    Ok(Some(path))
}

/// WP-5136: the written using-directives that nominate a renamed namespace
/// in `session`'s projection although no respelling of their whole
/// nomination (the nominee's path, rooted or not) certifies on their row.
/// They must dangle, so a lookup through them refuses as before.
fn uncertifiable_renamed_directives(session: &RequalSession<'_, '_>) -> Vec<DeclId> {
    // Only directives whose original nominee the split renames can nominate
    // a renamed namespace: read them from the directive index instead of
    // scanning the table, and resolve no other directive's nomination.
    let Ok(lookup) = session.edited_lookup() else { return Vec::new() };
    let mut dangling = Vec::new();
    for (id, directive) in lookup.split_renamed_directive_candidates() {
        let Ok(Some(nominee)) = lookup.split_directive_renamed(directive) else { continue };
        let row = session.ast.written_refs.get(id);
        let replaced = written_name(session, id, row)
            .ok()
            .and_then(|original| u8::try_from(original.qualifier.len() + 1).ok());
        let certified = replaced.is_some_and(|replaced| {
            [true, false]
                .into_iter()
                .any(|rooted| respell_admissible(session, id, replaced, nominee, rooted).is_ok())
        });
        if !certified {
            dangling.push(directive);
        }
    }
    dangling
}

fn validate_edited_openings(
    ast: &Ast,
    edited_openings: &[DeclId],
    segments: &[OpeningWrapSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut edited_set = HashSet::with_capacity(edited_openings.len());
    for &op in edited_openings {
        if ast.namespace_def(op).is_none() {
            return Err(SplitSegmentRefusal::new(None, Some(op), None, None, R::UnsupportedForm));
        }
        edited_set.insert(op);
    }
    if segments.is_empty() {
        let missing = edited_openings.first().copied();
        return Err(SplitSegmentRefusal::new(None, missing, None, None, R::UnsupportedForm));
    }
    let mut supplied_openings = HashSet::new();
    for (idx, seg) in segments.iter().enumerate() {
        let covered = edited_set.contains(&seg.opening)
            || outer_opening(ast, seg.opening).is_ok_and(|root| edited_set.contains(&root.decl));
        if !covered {
            return Err(SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                enclosing_linkage_or_export(ast, seg.opening),
                R::UnsupportedForm,
            ));
        }
        supplied_openings.insert(seg.opening);
    }
    for &op in edited_openings {
        if !supplied_openings.contains(&op) {
            return Err(SplitSegmentRefusal::new(None, Some(op), None, None, R::UnsupportedForm));
        }
    }
    Ok(())
}

fn collect_and_propagate_segments(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opts: kiln_lex::LexOptions,
    segments: &[OpeningWrapSegment],
) -> Result<(DeclId, Symbol, Vec<DeclId>, OpeningMap), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut order = Vec::new();
    let mut by_opening: OpeningMap = HashMap::new();
    let mut old_root_info: Option<(DeclId, Symbol)> = None;
    for (idx, seg) in segments.iter().enumerate() {
        let seg_err = |reason| {
            SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                None,
                reason,
            )
        };
        let def = ast.namespace_def(seg.opening).ok_or_else(|| seg_err(R::UnsupportedForm))?;
        let root = outer_opening(ast, seg.opening).map_err(|reason| {
            SplitSegmentRefusal::new(
                Some(idx),
                Some(seg.opening),
                seg.start.or(seg.end),
                enclosing_linkage_or_export(ast, seg.opening),
                reason,
            )
        })?;
        let root_name = ast
            .decls
            .get(root.decl)
            .name()
            .as_ident()
            .ok_or_else(|| seg_err(R::UnsupportedForm))?;
        let root_primary = ast.primary_context(root.decl);
        if ast.decls.namespace(root_primary).is_some_and(NamespaceData::is_inline)
            || root.rbrace.is_none()
            || def.rbrace.is_none()
        {
            return Err(seg_err(R::UnsupportedForm));
        }
        if let Some((expected_primary, expected_name)) = old_root_info {
            if expected_primary != root_primary || expected_name != root_name {
                return Err(seg_err(R::UnsupportedForm));
            }
        } else {
            old_root_info = Some((root_primary, root_name));
        }
        let entry = by_opening.entry(seg.opening).or_insert_with(|| {
            order.push(seg.opening);
            Vec::new()
        });
        entry.push(IndexedSegment {
            input_idx: Some(idx),
            start: seg.start,
            end: seg.end,
            side: seg.side,
        });
    }
    let (old_root_primary, old_root) = old_root_info.expect("non-empty segments");
    for &op in &order {
        let def = ast.namespace_def(op).expect("validated opening");
        validate_opening_tiling(ast, sm, pp, opts, def, &by_opening[&op])?;
    }
    propagate_nested_groups(ast, &mut order, &mut by_opening)?;
    Ok((old_root_primary, old_root, order, by_opening))
}

fn propagate_nested_groups(
    ast: &Ast,
    order: &mut Vec<DeclId>,
    by_opening: &mut OpeningMap,
) -> Result<(), SplitSegmentRefusal> {
    let mut group_members: HashMap<DeclId, Vec<DeclId>> = HashMap::new();
    for def in ast.namespace_defs() {
        group_members.entry(def.first_decl).or_default().push(def.decl);
    }
    for members in group_members.values() {
        let mut canonical: Option<&Vec<IndexedSegment>> = None;
        for &decl in members {
            if let Some(segs) = by_opening.get(&decl) {
                if let Some(prev) = canonical {
                    if !same_tiling(prev, segs) {
                        let first = segs[0];
                        return Err(SplitSegmentRefusal::new(
                            first.input_idx,
                            Some(decl),
                            first.start.or(first.end),
                            None,
                            RequalReason::UnsupportedForm,
                        ));
                    }
                } else {
                    canonical = Some(segs);
                }
            }
        }
        if let Some(segs) = canonical.cloned() {
            for &decl in members {
                by_opening.entry(decl).or_insert_with(|| {
                    order.push(decl);
                    segs.clone()
                });
            }
        }
    }
    Ok(())
}

fn build_effective_segments(
    ast: &Ast,
    sm: &SourceManager,
    opts: kiln_lex::LexOptions,
    old_root_primary: DeclId,
    by_opening: &OpeningMap,
) -> Result<(OpeningMap, Vec<DeclId>), SplitSegmentRefusal> {
    use RequalReason as R;
    let mut affected = HashSet::new();
    let mut effective: OpeningMap = HashMap::new();
    let mut segmented_openings = Vec::new();
    for def in ast.namespace_defs() {
        let lexical = lexical_namespace(ast, def.parent);
        let is_root = skip_cxx_linkage(ast, def.parent) == ast.tu;
        if is_root {
            if ast.primary_context(def.decl) != old_root_primary {
                continue;
            }
        } else if !affected.contains(&lexical) {
            continue;
        }
        affected.insert(def.decl);

        let segs = if let Some(explicit) = by_opening.get(&def.decl) {
            if !is_root && def.first_decl == def.decl {
                validate_child_alignment(
                    ast,
                    sm,
                    opts,
                    def,
                    (lexical, &effective[&lexical]),
                    explicit,
                )?;
            }
            explicit.clone()
        } else if is_root {
            vec![IndexedSegment {
                input_idx: None,
                start: None,
                end: None,
                side: SplitSide::Retained,
            }]
        } else {
            let parent_segs = &effective[&lexical];
            if parent_segs.len() == 1 {
                vec![IndexedSegment {
                    input_idx: parent_segs[0].input_idx,
                    start: None,
                    end: None,
                    side: parent_segs[0].side,
                }]
            } else {
                let Some((lo, hi)) = decl_file_span(ast, sm, def.first_decl) else {
                    return Err(SplitSegmentRefusal::new(
                        parent_segs[0].input_idx,
                        Some(lexical),
                        None,
                        Some(def.first_decl),
                        R::NoEvidence,
                    ));
                };
                if let Some((seg_idx, b)) = straddled_boundary(sm, parent_segs, lo, hi) {
                    return Err(SplitSegmentRefusal::new(
                        seg_idx,
                        Some(lexical),
                        Some(b),
                        Some(def.first_decl),
                        R::UnsupportedForm,
                    ));
                }
                let entry = segment_at_entry(sm, parent_segs, lo);
                vec![IndexedSegment {
                    input_idx: entry.input_idx,
                    start: None,
                    end: None,
                    side: entry.side,
                }]
            }
        };
        if segs.len() > 1 {
            segmented_openings.push(def.decl);
        }
        effective.insert(def.decl, segs);
    }
    Ok((effective, segmented_openings))
}

fn validate_added_directives<'d>(
    session: &RequalSession<'_, '_>,
    added: &[AddedUsingDirective<'d>],
    effective: &OpeningMap,
) -> Result<(Vec<SplitUsingDirective<'d>>, DirectiveMeta), SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let mut directives = Vec::with_capacity(added.len());
    let mut directive_meta: DirectiveMeta = HashMap::new();
    for directive in added {
        let at = directive.at;
        let site_err =
            |seg, op| SplitSegmentRefusal::new(seg, op, Some(at), None, R::DirectiveSite);
        let (file, offset) = sm.offset_of(at).ok_or_else(|| site_err(None, None))?;
        let (base, _) = sm.entry_bounds(at).ok_or_else(|| site_err(None, None))?;
        check_source_site(session, Span::new(at, at), base).map_err(|_| site_err(None, None))?;
        let placement =
            placement_admissible(ast, sm, pp, file, offset).map_err(|_| site_err(None, None))?;
        let seg_idx = if let Some(segs) = effective.get(&placement.opening) {
            if let Some(pair) = segs.windows(2).find(|pair| pair[1].start == Some(at)) {
                match directive.at_boundary {
                    None => {
                        return Err(site_err(
                            pair[0].input_idx.or(pair[1].input_idx),
                            Some(placement.opening),
                        ));
                    }
                    Some(BoundarySide::EndsSegment) => pair[0].input_idx,
                    Some(BoundarySide::StartsSegment) => pair[1].input_idx,
                }
            } else {
                let containing = segment_at_entry(sm, segs, at).input_idx;
                if directive.at_boundary.is_some() {
                    return Err(site_err(containing, Some(placement.opening)));
                }
                containing
            }
        } else {
            if directive.at_boundary.is_some() {
                return Err(site_err(None, Some(placement.opening)));
            }
            None
        };
        for word in [ast.symbols().intern("using"), ast.symbols().intern("namespace")]
            .into_iter()
            .chain(directive.written.iter().copied())
        {
            check_macro(session, word, at).map_err(|reason| {
                SplitSegmentRefusal::new(seg_idx, Some(placement.opening), Some(at), None, reason)
            })?;
        }
        directive_meta.entry(at).or_insert((seg_idx, placement.opening));
        directives.push(SplitUsingDirective {
            at,
            opening: placement.opening,
            written: directive.written,
            rooted: directive.rooted,
            target: directive.target,
            at_boundary: directive.at_boundary,
        });
    }
    Ok((directives, directive_meta))
}

fn validate_new_root(
    ast: &Ast,
    opts: kiln_lex::LexOptions,
    new_root: Symbol,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let spelling = new_root.as_str(ast.symbols());
    let keywords = Keywords::with_std(
        ast.symbols(),
        opts.gnu,
        opts.std >= Std::Cxx11,
        opts.std >= Std::Cxx26,
        22,
    );
    if !is_identifier(spelling)
        || !keywords.is_ident(new_root)
        || alternative_token(spelling).is_some()
    {
        return Err(SplitSegmentRefusal::new(None, None, None, None, R::UnsupportedForm));
    }
    // The new root must be fresh at TU scope, including its inline namespace
    // set, hidden friends ([namespace.memdef]/3, [temp.friend]/1), and
    // block-scope `extern` variable or function declarations targeting that
    // scope ([basic.link]/6, [dcl.meaning.general]/3.5, [namespace.def.general]/2).
    if ast.lookup_local(ast.tu, DeclName::ident(new_root)).iter().next().is_some()
        || has_block_scope_extern_collision(ast, ast.tu, new_root)
    {
        return Err(SplitSegmentRefusal::new(None, None, None, None, R::QualifierUnstable));
    }
    Ok(())
}

pub(super) fn has_block_scope_extern_collision(
    ast: &Ast,
    enclosing: DeclId,
    new_root: Symbol,
) -> bool {
    let mut enclosing_set = HashSet::new();
    let mut work = vec![ast.primary_context(enclosing)];
    while let Some(ns) = work.pop() {
        let ns = ast.primary_context(ns);
        if enclosing_set.insert(ns) {
            for &child in ast.lookup.inline_children(ns) {
                work.push(ast.primary_context(child));
            }
        }
    }
    let target_name = DeclName::ident(new_root);
    ast.decls.ids().any(|d| {
        let decl = ast.decls.get(d);
        if decl.name() != target_name || decl.has(DeclFlags::INVALID) {
            return false;
        }
        if ast.is_block_scope_extern(d) {
            return enclosing_set.contains(&block_scope_extern_target_namespace(ast, d));
        }
        // A friend class template declared in a dependent class is left out of
        // its enclosing namespace's lookup table until instantiation
        // ([temp.friend]/1), yet introducing a namespace of the same name in
        // that scope still collides with it.
        decl.kind() == DeclKind::ClassTemplate
            && decl.misc().friend() == FriendKind::Undeclared
            && decl.ctx().is_some_and(|c| {
                enclosing_set.contains(&ast.primary_context(ast.redecl_context(c)))
            })
    })
}

fn block_scope_extern_target_namespace(ast: &Ast, mut cur: DeclId) -> DeclId {
    for _ in 0..10_000 {
        if matches!(ast.decls.get(cur).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return ast.primary_context(cur);
        }
        if let Some(owner) = ast.closure_owner(cur) {
            cur = owner;
            continue;
        }
        match ast.decls.get(cur).ctx() {
            Some(c) => cur = c,
            None => return ast.tu,
        }
    }
    ast.tu
}

fn validate_opening_tiling(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    opts: kiln_lex::LexOptions,
    def: kiln_ast::decl_extents::NamespaceDef,
    segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let err = |idx, b, r| SplitSegmentRefusal::new(idx, Some(def.decl), b, None, r);
    if let Some(start) = segs[0].start {
        return Err(err(segs[0].input_idx, Some(start), R::UnsupportedForm));
    }
    if let Some(last) = segs.last()
        && let Some(end) = last.end
    {
        return Err(err(last.input_idx, Some(end), R::UnsupportedForm));
    }
    if segs.len() == 1 {
        return Ok(());
    }
    let full_pp = pp.scope() == PpRecordScope::Full;
    if def.lbrace.is_macro() && !full_pp {
        return Err(err(segs[0].input_idx, Some(def.lbrace), R::InsideMacroInvocation));
    }
    let rbrace = def.rbrace.expect("validated rbrace");
    if rbrace.is_macro() && !full_pp {
        return Err(err(
            segs.last().and_then(|s| s.input_idx),
            Some(rbrace),
            R::InsideMacroInvocation,
        ));
    }
    if def.lbrace.is_macro()
        && rbrace.is_macro()
        && sm.expansion_span(def.lbrace) == sm.expansion_span(rbrace)
    {
        return Err(err(segs[0].input_idx, Some(def.lbrace), R::InsideMacroInvocation));
    }
    let (body_lo, body_hi) = opening_body_bounds(ast, sm, opts, def)
        .ok_or_else(|| err(segs[0].input_idx, Some(def.lbrace), R::UnsupportedForm))?;
    let mut prev_cut = None;
    for pair in segs.windows(2) {
        let (a, b_seg) = (pair[0], pair[1]);
        let b1 = a.end.ok_or_else(|| err(a.input_idx, None, R::UnsupportedForm))?;
        let b2 = b_seg.start.ok_or_else(|| err(b_seg.input_idx, None, R::UnsupportedForm))?;
        if b1 != b2 {
            return Err(err(b_seg.input_idx, Some(b2), R::UnsupportedForm));
        }
        if b1.is_macro() {
            return Err(err(a.input_idx, Some(b1), R::InsideMacroInvocation));
        }
        if sm.same_entry_distance(body_lo, b1).is_none()
            || sm.same_entry_distance(b1, body_hi).is_none()
            || prev_cut.is_some_and(|p| p >= b1)
        {
            return Err(err(a.input_idx, Some(b1), R::UnsupportedForm));
        }
        prev_cut = Some(b1);
    }
    Ok(())
}

fn validate_renamed_root_header(
    session: &RequalSession<'_, '_>,
    root: kiln_ast::decl_extents::NamespaceDef,
    old_root: Symbol,
    new_root: Symbol,
    seg_idx: Option<usize>,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let Some(name) = root.name else {
        return Err(SplitSegmentRefusal::new(
            seg_idx,
            Some(root.decl),
            None,
            None,
            R::UnsupportedForm,
        ));
    };
    let raw = lex_written_name(session, name, name.hi).map_err(|reason| {
        SplitSegmentRefusal::new(seg_idx, Some(root.decl), Some(name.lo), None, reason)
    })?;
    if !matches!(raw.as_slice(), [token] if token.kind == TokKind::Identifier(old_root) && token.span == name)
    {
        return Err(SplitSegmentRefusal::new(
            seg_idx,
            Some(root.decl),
            Some(name.lo),
            None,
            R::UnsupportedForm,
        ));
    }
    match session.ast.macro_state_at(new_root, name.lo) {
        Some(MacroState::Defined(_)) => Err(SplitSegmentRefusal::new(
            seg_idx,
            Some(root.decl),
            Some(name.lo),
            None,
            R::QualifierIsMacro(new_root),
        )),
        Some(MacroState::Undefined) => Ok(()),
        None => Err(SplitSegmentRefusal::new(
            seg_idx,
            Some(root.decl),
            Some(name.lo),
            None,
            R::NoEvidence,
        )),
    }
}

fn validate_cut_boundary(
    session: &RequalSession<'_, '_>,
    opts: kiln_lex::LexOptions,
    op: DeclId,
    (b, next_side): (Loc, SplitSide),
    (old_root, new_root): (Symbol, Symbol),
    seg_idx: Option<usize>,
) -> Result<SplitReopenChain, SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let sm = session.sm;
    let pp = session.pp;
    let refuse = |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(op), Some(b), decl, reason);

    let (file, offset) = sm.offset_of(b).ok_or_else(|| refuse(None, R::NoEvidence))?;
    let (base, _) = sm.entry_bounds(b).ok_or_else(|| refuse(None, R::NoEvidence))?;
    check_source_site(session, Span::new(b, b), base).map_err(|reason| refuse(None, reason))?;

    let placement = match placement_admissible(ast, sm, pp, file, offset) {
        Ok(p) => p,
        Err(PlacementReason::InsideMacroInvocation) => {
            return Err(refuse(None, R::InsideMacroInvocation));
        }
        Err(PlacementReason::NotMemberBoundary) => {
            let decl = session.source_index().ok().and_then(|index| {
                let actual = match index.scope_at(b) {
                    Some(PlacementScope::Namespace(opening, _)) => opening,
                    _ => ast.tu,
                };
                index.neighbours(actual, base, b).0.map(|m| m.decl)
            });
            return Err(refuse(decl, R::UnsupportedForm));
        }
        Err(PlacementReason::InsideLinkageOrExport) => {
            let decl = session.source_index().ok().and_then(|index| {
                let lexical = index.lexical_opening_at(b)?;
                enclosing_linkage_or_export(ast, lexical).or(Some(lexical))
            });
            return Err(refuse(decl, R::UnsupportedForm));
        }
        Err(
            PlacementReason::OpeningSpansFiles
            | PlacementReason::InsideDirective
            | PlacementReason::InsideComment
            | PlacementReason::UnknownText,
        ) => return Err(refuse(None, R::UnsupportedForm)),
        Err(
            PlacementReason::NotInUnit
            | PlacementReason::NotEditable
            | PlacementReason::MultipleInstances
            | PlacementReason::OutsideIncludeGuard
            | PlacementReason::SkippedGroup
            | PlacementReason::NoRecord,
        ) => return Err(refuse(None, R::NoEvidence)),
    };

    if !is_opening_or_descendant(ast, placement.opening, op) {
        return Err(refuse(None, R::UnsupportedForm));
    }
    validate_reopen_chain(
        session,
        opts,
        (op, placement.opening),
        (b, next_side),
        (old_root, new_root),
        seg_idx,
    )
}

fn validate_child_alignment(
    ast: &Ast,
    sm: &SourceManager,
    opts: kiln_lex::LexOptions,
    child: kiln_ast::decl_extents::NamespaceDef,
    (parent_opening, parent_segs): (DeclId, &[IndexedSegment]),
    child_segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let Some((lo, hi)) = decl_file_span(ast, sm, child.decl) else {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            None,
            Some(child.decl),
            R::NoEvidence,
        ));
    };
    let Some((body_lo, body_hi)) = opening_body_bounds(ast, sm, opts, child) else {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            None,
            Some(child.decl),
            R::NoEvidence,
        ));
    };

    // No parent cut may split the child's header or closing brace.
    for pair in parent_segs.windows(2) {
        let cut = pair[1].start.expect("validated cut");
        if (loc_lt(sm, lo, cut) && loc_lt(sm, cut, body_lo))
            || (loc_lt(sm, body_hi, cut) && loc_lt(sm, cut, hi))
        {
            return Err(SplitSegmentRefusal::new(
                pair[0].input_idx.or(pair[1].input_idx),
                Some(parent_opening),
                Some(cut),
                Some(child.decl),
                R::UnsupportedForm,
            ));
        }
    }

    // Nested split stack invariant: entry side and exit side must agree with the parent.
    let entry_side = segment_at_entry(sm, parent_segs, lo).side;
    if child_segs[0].side != entry_side {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            child_segs[0].start,
            Some(child.decl),
            R::UnsupportedForm,
        ));
    }
    let exit_side = segment_at_exit(sm, parent_segs, hi).side;
    let last = child_segs.last().expect("non-empty segments");
    if last.side != exit_side {
        return Err(SplitSegmentRefusal::new(
            last.input_idx,
            Some(child.decl),
            last.start,
            Some(child.decl),
            R::UnsupportedForm,
        ));
    }

    // Inner cuts listed on parent inside child's body must either be empty (case ii)
    // or match child's cuts & side transitions identically (case i).
    validate_inner_cuts(
        sm,
        (body_lo, body_hi),
        child.decl,
        (parent_opening, parent_segs),
        child_segs,
    )
}

fn validate_inner_cuts(
    sm: &SourceManager,
    (body_lo, body_hi): (Loc, Loc),
    child_decl: DeclId,
    (parent_opening, parent_segs): (DeclId, &[IndexedSegment]),
    child_segs: &[IndexedSegment],
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let parent_inner: Vec<_> = parent_segs
        .windows(2)
        .filter_map(|pair| {
            let cut = pair[1].start?;
            (loc_le(sm, body_lo, cut) && loc_le(sm, cut, body_hi)).then_some((
                cut,
                pair[0].side,
                pair[1].side,
                pair[0].input_idx.or(pair[1].input_idx),
            ))
        })
        .collect();
    if parent_inner.is_empty() {
        return Ok(());
    }
    let child_cuts: Vec<_> = child_segs
        .windows(2)
        .filter_map(|pair| {
            let cut = pair[1].start?;
            Some((cut, pair[0].side, pair[1].side, pair[0].input_idx.or(pair[1].input_idx)))
        })
        .collect();
    for i in 0..parent_inner.len().max(child_cuts.len()) {
        if let Some(&(p_cut, p_before, p_after, p_seg)) = parent_inner.get(i) {
            let matches = child_cuts.get(i).is_some_and(|&(c_cut, c_before, c_after, _)| {
                p_cut == c_cut && p_before == c_before && p_after == c_after
            });
            if !matches {
                return Err(SplitSegmentRefusal::new(
                    p_seg,
                    Some(parent_opening),
                    Some(p_cut),
                    Some(child_decl),
                    R::UnsupportedForm,
                ));
            }
        } else {
            let &(c_cut, _, _, c_seg) = &child_cuts[i];
            return Err(SplitSegmentRefusal::new(
                c_seg,
                Some(child_decl),
                Some(c_cut),
                Some(child_decl),
                R::UnsupportedForm,
            ));
        }
    }
    Ok(())
}

fn validate_no_straddle(
    ast: &Ast,
    sm: &SourceManager,
    op: DeclId,
    segs: &[IndexedSegment],
    unplaced: &mut Vec<UnplacedMember>,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    for d in ast.members(op) {
        let decl = ast.decls.get(d);
        if decl.kind() == DeclKind::UsingShadow
            || decl.kind() == DeclKind::Namespace
            || decl.has(DeclFlags::IMPLICIT)
            || is_split_instantiation_backing(ast, d)
        {
            continue;
        }
        if let Some((_, spec)) = ast.spec_info(d)
            && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        {
            continue;
        }
        if ast.modules.owner(d).unit != 0 {
            unplaced.push(UnplacedMember { opening: op, decl: d });
            continue;
        }
        let spans = split_decl_file_spans(ast, sm, d);
        let mut placement_unknown = spans.is_empty();
        for span in spans {
            let Some((lo, hi)) = span else {
                placement_unknown = true;
                continue;
            };
            if let Some((seg_idx, b)) = straddled_boundary(sm, segs, lo, hi) {
                return Err(SplitSegmentRefusal::new(
                    seg_idx,
                    Some(op),
                    Some(b),
                    Some(d),
                    R::UnsupportedForm,
                ));
            }
        }
        if placement_unknown {
            unplaced.push(UnplacedMember { opening: op, decl: d });
        }
    }
    Ok(())
}

fn map_view_error(
    ast: &Ast,
    sm: &SourceManager,
    err: NsViewError,
    effective: &HashMap<DeclId, Vec<IndexedSegment>>,
    directive_meta: &HashMap<Loc, (Option<usize>, DeclId)>,
) -> SplitSegmentRefusal {
    let reason = lookup_refusal(err);
    match err {
        NsViewError::InvalidAddedDirective(at) => {
            let (seg, op) = directive_meta.get(&at).map_or((None, None), |&(s, o)| (s, Some(o)));
            SplitSegmentRefusal::new(seg, op, Some(at), None, reason)
        }
        NsViewError::SplitRedeclaration(d)
        | NsViewError::InlineNamespaceCollision(d)
        | NsViewError::Unanswerable(d) => {
            let (seg, op) = decl_segment_context(ast, sm, d, effective);
            SplitSegmentRefusal::new(seg, op, None, Some(d), reason)
        }
        _ => SplitSegmentRefusal::new(None, None, None, None, reason),
    }
}

fn decl_segment_context(
    ast: &Ast,
    sm: &SourceManager,
    d: DeclId,
    effective: &HashMap<DeclId, Vec<IndexedSegment>>,
) -> (Option<usize>, Option<DeclId>) {
    if let Some(segs) = effective.get(&d) {
        return (segs[0].input_idx, Some(d));
    }
    let op = lexical_namespace(ast, ast.decls.lexical_ctx(d).unwrap_or(ast.tu));
    let Some(segs) = effective.get(&op) else { return (None, None) };
    let seg_idx = decl_file_span(ast, sm, d)
        .map_or(segs[0].input_idx, |(lo, _)| segment_at_entry(sm, segs, lo).input_idx);
    (seg_idx, Some(op))
}

fn same_tiling(a: &[IndexedSegment], b: &[IndexedSegment]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| x.start == y.start && x.end == y.end && x.side == y.side)
}

fn is_opening_or_descendant(ast: &Ast, mut cur: DeclId, ancestor: DeclId) -> bool {
    loop {
        if cur == ancestor {
            return true;
        }
        let Some(def) = ast.namespace_def(cur) else {
            return false;
        };
        if def.parent == ast.tu {
            return false;
        }
        cur = def.parent;
    }
}

fn enclosing_linkage_or_export(ast: &Ast, mut d: DeclId) -> Option<DeclId> {
    if d >= ast.decls.next_id() {
        return None;
    }
    loop {
        if matches!(ast.decls.get(d).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            return Some(d);
        }
        let parent = ast.decls.lexical_ctx(d)?;
        if parent == d {
            return None;
        }
        d = parent;
    }
}

fn lexical_namespace(ast: &Ast, mut d: DeclId) -> DeclId {
    while !matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
        let Some(parent) = ast.decls.lexical_ctx(d) else { return ast.tu };
        d = parent;
    }
    d
}

fn straddled_boundary(
    sm: &SourceManager,
    segs: &[IndexedSegment],
    lo: Loc,
    hi: Loc,
) -> Option<(Option<usize>, Loc)> {
    for pair in segs.windows(2) {
        let b = pair[1].start?;
        if loc_lt(sm, lo, b) && loc_lt(sm, b, hi) {
            return Some((pair[0].input_idx.or(pair[1].input_idx), b));
        }
    }
    None
}

fn segment_at_entry(sm: &SourceManager, segs: &[IndexedSegment], at: Loc) -> IndexedSegment {
    let mut idx = 0;
    for (i, seg) in segs.iter().enumerate().skip(1) {
        if let Some(b) = seg.start
            && loc_le(sm, b, at)
        {
            idx = i;
        } else {
            break;
        }
    }
    segs[idx]
}

fn segment_at_exit(sm: &SourceManager, segs: &[IndexedSegment], hi: Loc) -> IndexedSegment {
    let mut idx = 0;
    for (i, seg) in segs.iter().enumerate().skip(1) {
        if let Some(b) = seg.start
            && loc_lt(sm, b, hi)
        {
            idx = i;
        } else {
            break;
        }
    }
    segs[idx]
}

fn decl_file_span(ast: &Ast, sm: &SourceManager, d: DeclId) -> Option<(Loc, Loc)> {
    split_decl_file_spans(ast, sm, d).into_iter().next().flatten()
}

fn loc_lt(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    if a == b {
        return false;
    }
    if sm.same_entry_distance(a, b).is_some() {
        return true;
    }
    if sm.same_entry_distance(b, a).is_some() {
        return false;
    }
    is_before_in_tu(sm, a, b)
}

fn loc_le(sm: &SourceManager, a: Loc, b: Loc) -> bool {
    a == b || loc_lt(sm, a, b)
}
