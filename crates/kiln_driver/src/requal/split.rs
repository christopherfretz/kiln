//! Ordered in-place wrap segments for namespace-split projection (WP-4710).

use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{DeclFlags, DeclKind, NamespaceData};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    BoundarySide, NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitSegment, SplitSide,
    SplitUsingDirective,
};
use kiln_ast::ns_placement::PlacementScope;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind, is_identifier};
use kiln_parse::keywords::{Keywords, alternative_token};
use kiln_pp::PpRecord;
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use crate::placement::{PlacementReason, placement_admissible};

use super::in_place::{outer_opening, skip_cxx_linkage};
use super::member::check_macro;
use super::{
    AddedUsingDirective, RequalReason, RequalSession, check_namespace_token, check_root_boundary,
    check_source_site, lex_written_name, lookup_refusal, written_macro, written_name,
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
    /// Offending cut or directive boundary location, if known.
    pub boundary: Option<Loc>,
    /// Offending declaration (for example, a straddling declaration or block), if known.
    pub decl: Option<DeclId>,
    /// Closed refusal reason.
    pub reason: RequalReason,
}

impl SplitSegmentRefusal {
    fn new(
        segment: Option<usize>,
        opening: Option<DeclId>,
        boundary: Option<Loc>,
        decl: Option<DeclId>,
        reason: RequalReason,
    ) -> Self {
        Self { segment, opening, boundary, decl, reason }
    }
}

/// The lexical opening edits for a single changed component of a
/// namespace rule. Pass these inputs to
/// [`RequalSession::with_nested_split_segments`] to check the projection.
#[derive(Debug, PartialEq, Eq)]
pub struct RenameRulePlan {
    /// Canonical namespace whose name changes.
    pub root: DeclId,
    /// Replacement for that namespace's component.
    pub new_name: Symbol,
    /// Physical openings for which the plan supplies explicit segments.
    pub edited_openings: Vec<DeclId>,
    /// Tiling of those openings, with the rule's selected text marked moved.
    pub segments: Vec<OpeningWrapSegment>,
}

/// A rule that cannot describe an in-place namespace split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RenameRuleRefusal {
    /// Both paths write the same names.
    Identity,
    /// The rule adds or removes an enclosing namespace.
    DepthChanges,
    /// More than one component changes.
    SeveralComponents,
    /// The zero-based source component does not name a namespace.
    NotANamespace(usize),
    /// The zero-based source component names a namespace alias.
    AliasComponent(usize),
    /// The zero-based source component has competing declarations.
    Ambiguous(usize),
    /// The renamed root, destination name or opening has insufficient
    /// evidence for this plan.
    Opening {
        /// The relevant namespace declaration or lexical opening.
        decl: DeclId,
        /// The reason the plan cannot be formed.
        reason: RequalReason,
    },
}

/// Build a plan for `from` and `to` as paths beginning at the translation
/// unit. Resolve the source by namespace members and inline namespace
/// sets. Each cut encloses a whole brace group of the selected namespace.
/// The session constructor checks the resulting edits and added directives.
///
/// # Errors
/// The paths do not describe a single-component rename, the source is
/// not established, the destination is occupied, or a needed opening's
/// extent is unavailable.
pub fn rename_rule_plan(
    ast: &Ast,
    sm: &SourceManager,
    from: &[Symbol],
    to: &[Symbol],
) -> Result<RenameRulePlan, RenameRuleRefusal> {
    use RenameRuleRefusal as R;
    if from.len() != to.len() {
        return Err(R::DepthChanges);
    }
    let mut changes = from.iter().zip(to).enumerate().filter(|(_, (a, b))| a != b);
    let (renamed, (_, &new_name)) = changes.next().ok_or(R::Identity)?;
    if changes.next().is_some() {
        return Err(R::SeveralComponents);
    }
    let mut selected = ast.tu;
    let mut root = ast.tu;
    for (index, &component) in from.iter().enumerate() {
        let candidates = ast.lookup_local(selected, DeclName::ident(component));
        let mut found = candidates.iter().map(|d| ast.primary_context(d));
        let first = found.next().ok_or(R::NotANamespace(index))?;
        if found.any(|d| d != first) {
            return Err(R::Ambiguous(index));
        }
        selected = match ast.decls.get(first).kind() {
            DeclKind::Namespace => first,
            DeclKind::NamespaceAlias => return Err(R::AliasComponent(index)),
            _ => return Err(R::NotANamespace(index)),
        };
        if index == renamed {
            root = selected;
        }
    }
    let refuse = |reason| R::Opening { decl: root, reason };
    if ast.decls.get(root).name().as_ident().is_none()
        || ast.decls.namespace(root).is_some_and(NamespaceData::is_inline)
    {
        return Err(refuse(RequalReason::UnsupportedForm));
    }
    let opts = ast.placement_lex_options.ok_or_else(|| refuse(RequalReason::NoEvidence))?;
    validate_new_root(ast, opts, root, new_name).map_err(|e| refuse(e.reason))?;

    let mut edits = HashMap::<DeclId, RuleOpening>::new();
    let mut order = Vec::new();
    for def in ast.namespace_defs().filter(|d| ast.primary_context(d.decl) == selected) {
        let refuse = |reason| R::Opening { decl: def.decl, reason };
        let root_def = root_opening(ast, def.decl, Some(root)).map_err(refuse)?;
        let whole = def.first_decl == root_def.first_decl;
        let (opening, cut) = if whole {
            (root_def.decl, None)
        } else {
            let group = ast
                .namespace_def(def.first_decl)
                .ok_or_else(|| refuse(RequalReason::NoEvidence))?;
            let host = ast
                .namespace_def(group.parent)
                .ok_or_else(|| refuse(RequalReason::UnsupportedForm))?;
            let (lo, hi) = decl_file_span(ast, sm, group.decl)
                .ok_or_else(|| refuse(RequalReason::NoEvidence))?;
            let end = host.rbrace.ok_or_else(|| refuse(RequalReason::NoEvidence))?;
            if sm.same_entry_distance(host.lbrace, lo).is_none()
                || sm.same_entry_distance(hi, end).is_none()
                || !loc_lt(sm, lo, hi)
            {
                return Err(refuse(RequalReason::NoEvidence));
            }
            (host.decl, Some((lo, hi)))
        };
        let edit = edits.entry(opening).or_insert_with(|| {
            order.push(opening);
            RuleOpening::default()
        });
        if let Some(cut) = cut {
            edit.cuts.push(cut);
        } else {
            edit.whole = true;
        }
    }
    if order.is_empty() {
        return Err(refuse(RequalReason::NoEvidence));
    }
    let mut segments = Vec::new();
    for &opening in &order {
        edits.remove(&opening).expect("selected opening").append(sm, opening, &mut segments);
    }
    Ok(RenameRulePlan { root, new_name, edited_openings: order, segments })
}

#[derive(Default)]
struct RuleOpening {
    whole: bool,
    cuts: Vec<(Loc, Loc)>,
}

impl RuleOpening {
    fn append(
        mut self,
        sm: &SourceManager,
        opening: DeclId,
        segments: &mut Vec<OpeningWrapSegment>,
    ) {
        let mut push =
            |start, end, side| segments.push(OpeningWrapSegment { opening, start, end, side });
        if self.whole {
            push(None, None, SplitSide::Moved);
            return;
        }
        self.cuts.sort_unstable();
        let mut start = None;
        let mut cuts = self.cuts.into_iter().peekable();
        while let Some((lo, mut hi)) = cuts.next() {
            while let Some(&(next_lo, next_hi)) = cuts.peek() {
                if hi < next_lo && !whitespace_between(sm, hi, next_lo) {
                    break;
                }
                hi = hi.max(next_hi);
                cuts.next();
            }
            push(start, Some(lo), SplitSide::Retained);
            push(Some(lo), Some(hi), SplitSide::Moved);
            start = Some(hi);
        }
        push(start, None, SplitSide::Retained);
    }
}

fn whitespace_between(sm: &SourceManager, lo: Loc, hi: Loc) -> bool {
    let Some((file, start)) = sm.offset_of(lo) else { return false };
    let Some(len) = sm.same_entry_distance(lo, hi) else { return false };
    sm.text(file)
        .as_bytes()
        .get(start as usize..(start + len) as usize)
        .is_some_and(|s| s.iter().all(u8::is_ascii_whitespace))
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
    root: Option<DeclId>,
    edited_openings: &[DeclId],
    segments: &[OpeningWrapSegment],
    new_root: Symbol,
    added: &[AddedUsingDirective<'_>],
) -> Result<RequalSession<'a, 'c>, SplitSegmentRefusal> {
    use RequalReason as R;

    let session = RequalSession {
        opening_split: true,
        ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
    };
    validate_edited_openings(ast, root, edited_openings, segments)?;

    let opts = ast
        .placement_lex_options
        .ok_or_else(|| SplitSegmentRefusal::new(None, None, None, None, R::NoEvidence))?;

    let (old_root_primary, old_root, order, by_opening) =
        collect_and_propagate_segments(ast, sm, opts, root, segments)?;
    validate_new_root(ast, opts, old_root_primary, new_root)?;

    // Validate every root opening whose initial segment moves (`namespace old_root` -> `new_root`).
    for &op in &order {
        let def = ast.namespace_def(op).expect("validated opening");
        if ast.primary_context(def.decl) == old_root_primary {
            let seg0 = by_opening[&op][0];
            if seg0.side == SplitSide::Moved {
                validate_renamed_root_header(&session, def, old_root, new_root, seg0.input_idx)?;
            }
        }
    }

    // Validate every explicit cut boundary on every explicitly segmented opening.
    for &op in &order {
        let segs = &by_opening[&op];
        for pair in segs.windows(2) {
            let b = pair[1].start.expect("validated cut boundary");
            let offending = pair[0].input_idx.or(pair[1].input_idx);
            validate_cut_boundary(
                &session,
                op,
                (b, pair[1].side),
                (old_root_primary, old_root, new_root),
                offending,
            )?;
        }
    }

    let (effective, segmented_openings) =
        build_effective_segments(ast, sm, opts, old_root_primary, &by_opening)?;

    for op in segmented_openings {
        validate_no_straddle(ast, sm, op, &effective[&op])?;
    }

    let (directives, directive_meta) = validate_added_directives(&session, added, &effective)?;

    let lowered: Vec<_> = segments
        .iter()
        .map(|s| SplitSegment { opening: s.opening, start: s.start, end: s.end, side: s.side })
        .collect();
    let view = |dangling: Option<&HashSet<DeclId>>| {
        NamespaceLookupAt::with_rooted_split_segments(
            ast,
            sm,
            Some(old_root_primary),
            &lowered,
            new_root,
            &directives,
        )
        .map(|lookup| match dangling {
            Some(dangling) => lookup.with_dangling_directives(dangling.iter().copied()),
            None => lookup,
        })
    };
    let lookup = view(None);
    if let Err(err) = lookup {
        return Err(map_view_error(ast, sm, err, &effective, &directive_meta));
    }
    session.edited.set(lookup).expect("new requalification session");

    // WP-5136: a lookup through a written directive whose nominee the split
    // renames certifies only if some respelling of that directive certifies
    // on its row. Directives without one dangle; marking them can take
    // another directive's respelling away, so repeat until none is left.
    let mut session = session;
    let mut dangling = HashSet::new();
    loop {
        let found = uncertifiable_renamed_directives(&session);
        if found.is_empty() {
            return Ok(session);
        }
        dangling.extend(found);
        let lookup = view(Some(&dangling))
            .map_err(|err| map_view_error(ast, sm, err, &effective, &directive_meta))?;
        session = RequalSession {
            opening_split: true,
            ..RequalSession::new(ast, sm, pp, &NsCounterfactual::NONE)
        };
        session.edited.set(Ok(lookup)).expect("new requalification session");
    }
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
    // WP-5164: a written namespace alias follows the rename as a written
    // using-directive does.
    let kind = match row.role {
        RefRole::UsingDirective => DeclKind::UsingDirective,
        RefRole::NamespaceAlias => DeclKind::NamespaceAlias,
        _ => return Ok(None),
    };
    let Some(directive) = row.enclosing.filter(|&d| ast.decls.get(d).kind() == kind) else {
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
    proposed: Option<&[Symbol]>,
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
    let path = super::spelling_path(lookup, target, proposed)?;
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
    if proposed.is_some()
        && lookup.split_directive_respelling(directive, &path, rooted).map_err(lookup_refusal)?
            != Some(target)
    {
        return Err(R::QualifierUnstable);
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
        // WP-5164: a nominee below the top level also has the shorter
        // spellings that start at an enclosing namespace of the directive.
        let tail_path = lookup.tail_path(nominee).ok().flatten().unwrap_or_default();
        let certified = replaced.is_some_and(|replaced| {
            [true, false].into_iter().any(|rooted| {
                super::respell_admissible(session, id, replaced, nominee, rooted).is_ok()
            }) || (0..tail_path.len()).any(|skip| {
                super::respell_admissible_written(
                    session,
                    id,
                    replaced,
                    nominee,
                    &tail_path[skip..],
                    false,
                )
                .is_ok()
            })
        });
        if !certified {
            dangling.push(directive);
        }
    }
    dangling
}

/// The root opening that holds `opening`: the enclosing opening of namespace
/// `root` (WP-5164), or the outermost enclosing opening when no root is named.
fn root_opening(
    ast: &Ast,
    opening: DeclId,
    root: Option<DeclId>,
) -> Result<kiln_ast::decl_extents::NamespaceDef, RequalReason> {
    let Some(root) = root else { return outer_opening(ast, opening) };
    let mut def = ast.namespace_def(opening).ok_or(RequalReason::UnsupportedForm)?;
    loop {
        if ast.primary_context(def.decl) == root {
            return Ok(def);
        }
        let parent = skip_cxx_linkage(ast, def.parent);
        def = ast.namespace_def(parent).ok_or(RequalReason::UnsupportedForm)?;
    }
}

fn validate_edited_openings(
    ast: &Ast,
    root: Option<DeclId>,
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
            || root_opening(ast, seg.opening, root)
                .is_ok_and(|root| edited_set.contains(&root.decl));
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
    opts: kiln_lex::LexOptions,
    named_root: Option<DeclId>,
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
        let root = root_opening(ast, seg.opening, named_root).map_err(|reason| {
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
        validate_opening_tiling(ast, sm, opts, def, &by_opening[&op])?;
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
        let is_root = ast.primary_context(def.decl) == old_root_primary;
        if !is_root && !affected.contains(&lexical) {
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
    old_root_primary: DeclId,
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
    // The new name must be new in the namespace that encloses the renamed
    // one, including its inline namespace set: `namespace new_root {` there
    // would otherwise reopen or collide with that declaration.
    let enclosing = super::in_place::namespace_parent(ast, old_root_primary, false)
        .ok_or_else(|| SplitSegmentRefusal::new(None, None, None, None, R::NoEvidence))?;
    if ast.lookup_local(enclosing, DeclName::ident(new_root)).iter().next().is_some() {
        return Err(SplitSegmentRefusal::new(None, None, None, None, R::QualifierUnstable));
    }
    Ok(())
}

fn validate_opening_tiling(
    ast: &Ast,
    sm: &SourceManager,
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
    if def.lbrace.is_macro() {
        return Err(err(segs[0].input_idx, Some(def.lbrace), R::InsideMacroInvocation));
    }
    let rbrace = def.rbrace.expect("validated rbrace");
    if rbrace.is_macro() {
        return Err(err(
            segs.last().and_then(|s| s.input_idx),
            Some(rbrace),
            R::InsideMacroInvocation,
        ));
    }
    let body_lo = kiln_lex::token_end(sm, ast.symbols(), def.lbrace, opts)
        .ok_or_else(|| err(segs[0].input_idx, None, R::NoEvidence))?;
    if sm.same_entry_distance(body_lo, rbrace).is_none() {
        return Err(err(segs[0].input_idx, None, R::UnsupportedForm));
    }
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
            || sm.same_entry_distance(b1, rbrace).is_none()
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
    op: DeclId,
    (b, next_side): (Loc, SplitSide),
    (root, old_root, new_root): (DeclId, Symbol, Symbol),
    seg_idx: Option<usize>,
) -> Result<(), SplitSegmentRefusal> {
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
        (op, placement.opening),
        (b, next_side),
        (root, old_root, new_root),
        seg_idx,
    )
}

fn validate_reopen_chain(
    session: &RequalSession<'_, '_>,
    (op, inner): (DeclId, DeclId),
    (b, next_side): (Loc, SplitSide),
    (root, old_root, new_root): (DeclId, Symbol, Symbol),
    seg_idx: Option<usize>,
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    let ast = session.ast;
    let refuse = |decl, reason| SplitSegmentRefusal::new(seg_idx, Some(op), Some(b), decl, reason);
    let mut chain = Vec::new();
    // Components above the root that share the root opening's brace group:
    // the cut closes that `}` and writes them again before the root name.
    let mut above = Vec::new();
    let mut group = None;
    let mut cur = inner;
    while cur != ast.tu {
        let Some(def) = ast.namespace_def(cur) else {
            return Err(refuse(Some(cur), R::UnsupportedForm));
        };
        if group.is_some_and(|first| def.first_decl != first) {
            break;
        }
        if def.namespace_kw.is_macro()
            || def.inline_kw.is_some_and(Loc::is_macro)
            || def.name.is_some_and(|s| s.lo.is_macro() || s.hi.is_macro())
            || def.lbrace.is_macro()
            || def.rbrace.is_some_and(Loc::is_macro)
        {
            return Err(SplitSegmentRefusal::new(
                seg_idx,
                Some(def.decl),
                Some(b),
                Some(def.decl),
                R::InsideMacroInvocation,
            ));
        }
        if def.not_spelled
            || def.has_attrs
            || def.inline_kw.is_some()
            || ast
                .decls
                .namespace(ast.primary_context(def.decl))
                .is_some_and(NamespaceData::is_inline)
        {
            return Err(SplitSegmentRefusal::new(
                seg_idx,
                Some(def.decl),
                Some(b),
                Some(def.decl),
                R::UnsupportedForm,
            ));
        }
        if group.is_some() {
            above.push(def);
        } else {
            chain.push(def);
            if ast.primary_context(def.decl) == root {
                if def.component_index == 0 {
                    break;
                }
                group = Some(def.first_decl);
            }
        }
        cur = def.parent;
    }
    chain.reverse();

    let mut words = vec![ast.symbols().intern("namespace")];
    for def in above.iter().rev() {
        if let Some(ident) = ast.decls.get(def.decl).name().as_ident() {
            words.push(ident);
        }
    }
    words.push(match next_side {
        SplitSide::Moved => new_root,
        SplitSide::Retained => old_root,
    });
    for def in chain.iter().skip(1) {
        if let Some(ident) = ast.decls.get(def.decl).name().as_ident() {
            words.push(ident);
        }
    }
    for word in words {
        check_macro(session, word, b).map_err(|reason| refuse(None, reason))?;
    }
    Ok(())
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
    let Some(body_lo) = kiln_lex::token_end(sm, ast.symbols(), child.lbrace, opts) else {
        return Err(SplitSegmentRefusal::new(
            child_segs[0].input_idx,
            Some(child.decl),
            None,
            Some(child.decl),
            R::NoEvidence,
        ));
    };
    let body_hi = child.rbrace.expect("validated rbrace");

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
) -> Result<(), SplitSegmentRefusal> {
    use RequalReason as R;
    for d in ast.members(op) {
        let decl = ast.decls.get(d);
        if decl.kind() == DeclKind::UsingShadow
            || decl.kind() == DeclKind::Namespace
            || decl.has(DeclFlags::IMPLICIT)
            || ast.is_var_instantiation_backing(d)
        {
            continue;
        }
        if let Some((_, spec)) = ast.spec_info(d)
            && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
        {
            continue;
        }
        if ast.modules.owner(d).unit != 0 {
            return Err(SplitSegmentRefusal::new(
                segs[0].input_idx,
                Some(op),
                None,
                Some(d),
                R::NoEvidence,
            ));
        }
        let spans = decl_file_spans(ast, sm, d);
        if spans.is_empty() {
            return Err(SplitSegmentRefusal::new(
                segs[0].input_idx,
                Some(op),
                None,
                Some(d),
                R::NoEvidence,
            ));
        }
        for (lo, hi) in spans {
            if loc_lt(sm, hi, lo) {
                return Err(SplitSegmentRefusal::new(
                    segs[0].input_idx,
                    Some(op),
                    None,
                    Some(d),
                    R::NoEvidence,
                ));
            }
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
    let ext = ast
        .decl_extent(d)
        .or_else(|| ast.described_template(d).and_then(|t| ast.decl_extent(t)))
        .or_else(|| ast.template_info(d).and_then(|t| t.pattern).and_then(|p| ast.decl_extent(p)))
        .or_else(|| ast.decls.binding_decomp(d).and_then(|v| ast.decl_extent(v)))?;
    extent_file_span(sm, ext.full)
}

fn decl_file_spans(ast: &Ast, sm: &SourceManager, d: DeclId) -> Vec<(Loc, Loc)> {
    let mut rows: Vec<_> =
        ast.decl_extents.rows_of(d).filter_map(|e| extent_file_span(sm, e.full)).collect();
    if rows.is_empty()
        && let Some(span) = decl_file_span(ast, sm, d)
    {
        rows.push(span);
    }
    rows
}

fn extent_file_span(sm: &SourceManager, span: Span) -> Option<(Loc, Loc)> {
    let lo = if span.lo.is_macro() { sm.expansion_span(span.lo).lo } else { span.lo };
    let hi = if span.hi.is_macro() { sm.expansion_span(span.hi).hi } else { span.hi };
    (lo.is_file() && hi.is_file() && sm.entry_bounds(lo).is_some() && sm.entry_bounds(hi).is_some())
        .then_some((lo, hi))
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
