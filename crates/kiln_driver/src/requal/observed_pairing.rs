//! The pairing record of an A8 split session's observations (WP-5439).
//!
//! Under observed-unit scope the caller compares a session's observed
//! positions across the commands of its closed build. A command that reads
//! only some of them is sound only if no certified dependency between
//! positions crosses its read/unread boundary. This module names every such
//! dependency of a split session as a group of observed positions
//! ([`ObservedPairing`]) and refuses the session when one cannot be named.
//!
//! The record is structural: it links what a reading command's own session
//! cannot notice (the cuts and body start of one opening, text two commands
//! both read landing on one side of the split, a reference certified
//! against a cut). It does not record which declaration, directive, alias
//! or using-declaration serves a lookup: every command that reads a written
//! reference proves its lookup with its own row query (spec/ast.md §4.3.1).

use std::cmp::Ordering;
use std::collections::HashMap;

use kiln_ast::DeclId;
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::ns_lookup::{
    BoundarySide, NamespaceLookupAt, NsRef, NsViewError, SplitDirectivePair,
    SplitDirectiveRespelling, SplitNamespaceStart, SplitRetainedStub, SplitUsingDirective,
    split_decl_file_spans,
};
use kiln_ast::written_refs::{WrittenRef, WrittenRefId};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::split::SplitSegmentRefusal;
use super::split_reopen::opening_body_bounds;
use super::{RequalReason, RequalSession};
use crate::placement::{
    ObservedGroupKind, ObservedPairMembership, ObservedPairRole, ObservedPairing,
    ObservedPlacement, ScopeClaim, observe_lexical_cut, placement_admissible_with_base_and_options,
};

/// A position of the observing unit: file and decoded byte offset, as an
/// observation's witness names it.
type Site = (FileId, u32);

/// The certified parts of a split session that observed positions come
/// from, in certification order.
pub(super) struct PairingInput<'s, 'd> {
    /// Every certified cut boundary with the opening it cuts (a boundary
    /// shared by nested openings is listed once per opening).
    pub(super) cuts: &'s [(DeclId, Loc)],
    /// The added using-directives, as projected.
    pub(super) directives: &'s [SplitUsingDirective<'d>],
    /// The directive pairs.
    pub(super) pairs: &'s [SplitDirectivePair<'d>],
    /// The retained-nominee stubs.
    pub(super) stubs: &'s [SplitRetainedStub<'d>],
    /// The client respellings of written directives.
    pub(super) respellings: &'s [SplitDirectiveRespelling<'d>],
}

struct Group {
    kind: ObservedGroupKind,
    /// For a cut opening's group, the opening's `{`.
    brace: Option<Site>,
    /// For a cut opening's group, the opening (every component of
    /// `namespace a::b {`).
    openings: Vec<DeclId>,
    members: Vec<(Site, ObservedPairRole)>,
    /// The unit location of each member, where the plan knows it.
    locs: Vec<Option<Loc>>,
}

impl Group {
    fn new(kind: ObservedGroupKind) -> Self {
        Self { kind, brace: None, openings: Vec::new(), members: Vec::new(), locs: Vec::new() }
    }

    fn has(&self, site: Site) -> bool {
        self.members.iter().any(|&(s, _)| s == site)
    }

    fn add(&mut self, site: Site, role: ObservedPairRole, at: Option<Loc>) {
        if !self.members.iter().any(|&(s, _)| s == site) {
            self.members.push((site, role));
            self.locs.push(at);
        }
    }

    /// A group of one position certifies nothing between positions.
    fn pairs_anything(&self) -> bool {
        self.members.len() > 1
    }
}

/// A position the pairing needs an observation for, and which list it
/// joins when the session has none yet.
#[derive(Clone, Copy)]
enum Needed {
    /// The start of an opening's body: joins the split-cut list.
    Body { opening: DeclId, brace: Loc },
    /// A written directive's position: joins the directive list.
    Directive(DeclId, Loc),
}

/// Under A8, observes the positions the session relies on besides its
/// certified insertions (each cut opening's body start, each pair's
/// retained directive and each respelled written directive that ends up in
/// a group, each opening body that starts a namespace a directive
/// nominates, and every written reference that relies on a cut) and gives
/// every observation its pairing record. Fleet sessions are left as they
/// are.
///
/// # Errors
/// [`RequalReason::ObservedPairing`] when a position the session relies on
/// has no observation or a directive's nominee has no observed start.
pub(super) fn pair_observations(
    session: &mut RequalSession<'_, '_>,
    input: &PairingInput<'_, '_>,
) -> Result<(), SplitSegmentRefusal> {
    if session.placement_options().scope != ScopeClaim::ObservedUnit {
        return Ok(());
    }
    let (mut groups, needed) = plan_groups(session, input)?;
    let observed = observe_needed(session, &needed)?;
    let (references, rows) = observe_references(session, &mut groups)?;
    let state = session.placement_state.as_deref_mut().ok_or_else(|| {
        SplitSegmentRefusal::new(None, None, None, None, RequalReason::ObservedPairing)
    })?;
    record(state, observed, references);
    state.reference_rows.extend(rows);
    state.reference_rows.sort_unstable();
    state.reference_rows.dedup();
    let sm = session.sm;
    let site_of = |o: &ObservedPlacement| (o.witness.file.clone(), o.witness.offset);
    let name_of = |(file, offset): Site| (sm.file_name(file).to_owned(), offset);
    // Every other observed position inside a cut opening depends on its
    // cuts: they decide the position's side of the split.
    for group in &mut groups {
        let Some((file, brace)) = group.brace else { continue };
        let name = sm.file_name(file);
        let all = state
            .split_cut_or_paste_observed
            .iter()
            .chain(&state.directive_observed)
            .chain(&state.reference_observed);
        for o in all {
            let inside = o.witness.file == name
                && o.witness.openings.iter().any(|opening| opening.brace == brace);
            if inside {
                let at = (file, o.witness.offset);
                group.add(at, ObservedPairRole::Dependent, None);
            }
        }
    }
    groups.retain(Group::pairs_anything);
    dedup_groups(&mut groups);
    // Every member must name an observation: a link that names nothing
    // refuses rather than reading as unpaired.
    for group in &groups {
        for (&(site, _), &at) in group.members.iter().zip(&group.locs) {
            let key = name_of(site);
            let found = state
                .split_cut_or_paste_observed
                .iter()
                .chain(&state.directive_observed)
                .chain(&state.reference_observed)
                .any(|o| site_of(o) == key);
            if !found {
                return Err(SplitSegmentRefusal::new(
                    None,
                    None,
                    at,
                    None,
                    RequalReason::ObservedPairing,
                ));
            }
        }
    }
    let keyed: Vec<Vec<((String, u32), ObservedPairRole)>> = groups
        .iter()
        .map(|g| g.members.iter().map(|&(site, role)| (name_of(site), role)).collect())
        .collect();
    let pairing_of = |o: &ObservedPlacement| {
        let key = site_of(o);
        let mut memberships: Vec<ObservedPairMembership> = Vec::new();
        for (index, (group, members)) in groups.iter().zip(&keyed).enumerate() {
            if let Some(&(_, role)) = members.iter().find(|(k, _)| *k == key) {
                memberships.push(ObservedPairMembership {
                    group: u32::try_from(index).unwrap_or(u32::MAX),
                    kind: group.kind,
                    role,
                });
            }
        }
        if memberships.is_empty() {
            ObservedPairing::Unpaired
        } else {
            ObservedPairing::Paired(memberships)
        }
    };
    for list in [
        &mut state.split_cut_or_paste_observed,
        &mut state.directive_observed,
        &mut state.reference_observed,
    ] {
        for o in list.iter_mut() {
            o.pairing = pairing_of(o);
        }
    }
    Ok(())
}

/// Adds the new observations to their lists: each needed position to the
/// split-cut list (`true`) or the directive list, and each reference to the
/// reference list, unless an equal observation is already in that list. A
/// reference is listed even at a position the other lists hold: those list
/// construction positions, the reference list the written references.
fn record(
    state: &mut super::RequalPlacementState,
    observed: Vec<(ObservedPlacement, bool)>,
    references: Vec<ObservedPlacement>,
) {
    for (observation, to_cuts) in observed {
        let list = if to_cuts {
            &mut state.split_cut_or_paste_observed
        } else {
            &mut state.directive_observed
        };
        if !list.contains(&observation) {
            list.push(observation);
        }
    }
    for observation in references {
        if !state.reference_observed.contains(&observation) {
            state.reference_observed.push(observation);
        }
    }
}

/// The groups of a session and the positions without an observation yet
/// that they name.
type Plan = (Vec<Group>, Vec<(Site, Needed)>);

/// A directive that may depend on a start of its nominee.
struct Dependent {
    site: Site,
    at: Loc,
    at_boundary: Option<BoundarySide>,
    ns: NsRef,
    decl: Option<DeclId>,
}

/// Plans the groups of one session.
struct Planner<'s, 'a, 'c> {
    session: &'s RequalSession<'a, 'c>,
    opts: kiln_lex::LexOptions,
    needed: Vec<(Site, Needed)>,
}

fn refuse_at(
    at: Option<Loc>,
    opening: Option<DeclId>,
    decl: Option<DeclId>,
) -> SplitSegmentRefusal {
    SplitSegmentRefusal::new(None, opening, at, decl, RequalReason::ObservedPairing)
}

impl Planner<'_, '_, '_> {
    fn site(&self, at: Loc) -> Option<Site> {
        self.session.sm.offset_of(at)
    }

    /// `at`'s site, or the refusal naming `at`, `opening` and `decl`.
    fn site_or(
        &self,
        at: Loc,
        opening: Option<DeclId>,
        decl: Option<DeclId>,
    ) -> Result<Site, SplitSegmentRefusal> {
        self.site(at).ok_or_else(|| refuse_at(Some(at), opening, decl))
    }

    /// Records that `site` must be observed if it ends up in a group;
    /// [`plan_groups`] drops it otherwise.
    fn need(&mut self, site: Site, what: Needed) {
        if !self.needed.iter().any(|&(n, _)| n == site) {
            self.needed.push((site, what));
        }
    }

    /// The start of an opening's body (just past its `{` token), live
    /// wherever the opening is, with the `{`'s own site and location.
    fn body(&self, opening: DeclId) -> Result<(Site, Site, Loc), SplitSegmentRefusal> {
        let (ast, sm) = (self.session.ast, self.session.sm);
        let def = ast.namespace_def(opening).ok_or_else(|| refuse_at(None, Some(opening), None))?;
        let refuse = || refuse_at(Some(def.lbrace), Some(opening), None);
        let (body_lo, _) = opening_body_bounds(ast, sm, self.opts, def).ok_or_else(refuse)?;
        let body_site = self.site(body_lo).ok_or_else(refuse)?;
        let brace_site = self.site(sm.expansion_loc(def.lbrace)).ok_or_else(refuse)?;
        Ok((body_site, brace_site, def.lbrace))
    }

    /// A written directive's site and location.
    fn directive_site(&self, directive: DeclId) -> Result<(Site, Loc), SplitSegmentRefusal> {
        let at = self
            .session
            .ast
            .decl_extent(directive)
            .map(|ext| ext.full.lo)
            .ok_or_else(|| refuse_at(None, None, Some(directive)))?;
        Ok((self.site_or(at, None, Some(directive))?, at))
    }

    /// One group per cut opening: its cuts and its body start. Openings
    /// that share their brace (components of `namespace a::b {`) are one
    /// opening.
    fn opening_groups(
        &mut self,
        cuts: &[(DeclId, Loc)],
    ) -> Result<Vec<Group>, SplitSegmentRefusal> {
        let mut groups: Vec<(Site, Group)> = Vec::new();
        for &(opening, cut) in cuts {
            let (body_site, brace_site, brace) = self.body(opening)?;
            let cut_site = self.site_or(cut, Some(opening), None)?;
            let index = if let Some(index) = groups.iter().position(|(s, _)| *s == body_site) {
                index
            } else {
                if brace_group_ends_in_body(self.session, opening) {
                    return Err(refuse_at(Some(brace), Some(opening), None));
                }
                self.need(body_site, Needed::Body { opening, brace });
                let mut group = Group::new(ObservedGroupKind::SplitOpening);
                group.brace = Some(brace_site);
                group.add(body_site, ObservedPairRole::Member, Some(brace));
                groups.push((body_site, group));
                groups.len() - 1
            };
            let group = &mut groups[index].1;
            if !group.openings.contains(&opening) {
                group.openings.push(opening);
            }
            group.add(cut_site, ObservedPairRole::Member, Some(cut));
        }
        Ok(groups.into_iter().map(|(_, g)| g).collect())
    }

    /// One group per directive pair: the retained directive, its guard and
    /// its retained-nominee stubs.
    fn pair_groups(
        &mut self,
        input: &PairingInput<'_, '_>,
    ) -> Result<Vec<Group>, SplitSegmentRefusal> {
        let mut groups = Vec::new();
        for pair in input.pairs {
            let (retained, retained_at) = self.directive_site(pair.retained_directive)?;
            self.need(retained, Needed::Directive(pair.retained_directive, retained_at));
            let mut group = Group::new(ObservedGroupKind::DirectivePair);
            group.add(retained, ObservedPairRole::Member, Some(retained_at));
            if let Some(guard) = pair.guard {
                let guard_site = self.site_or(guard.at, None, None)?;
                group.add(guard_site, ObservedPairRole::Member, Some(guard.at));
            }
            for stub in input.stubs.iter().filter(|s| s.directive == pair.retained_directive) {
                let stub_site = self.site_or(stub.at, None, Some(stub.directive))?;
                group.add(stub_site, ObservedPairRole::Member, Some(stub.at));
            }
            groups.push(group);
        }
        Ok(groups)
    }

    /// The directives whose nominee is a namespace the split creates: the
    /// added ones, each pair's retained directive and each respelled one.
    fn dependents(
        &mut self,
        lookup: &NamespaceLookupAt<'_, '_>,
        input: &PairingInput<'_, '_>,
    ) -> Result<Vec<Dependent>, SplitSegmentRefusal> {
        let new_paths = destination_paths(lookup).map_err(|_| refuse_at(None, None, None))?;
        let mut dependents = Vec::new();
        for directive in input.directives {
            let Some(&(ns, _)) =
                new_paths.iter().find(|(_, path)| path.as_slice() == directive.target)
            else {
                continue;
            };
            dependents.push(Dependent {
                site: self.site_or(directive.at, None, None)?,
                at: directive.at,
                at_boundary: directive.at_boundary,
                ns,
                decl: None,
            });
        }
        let written = input
            .pairs
            .iter()
            .map(|pair| pair.retained_directive)
            .chain(input.respellings.iter().map(|r| r.directive));
        for directive in written {
            let (site, at) = self.directive_site(directive)?;
            self.need(site, Needed::Directive(directive, at));
            let ns = lookup
                .split_directive_nominee(directive)
                .map_err(|_| refuse_at(Some(at), None, Some(directive)))?;
            if matches!(ns, NsRef::New(_)) {
                dependents.push(Dependent {
                    site,
                    at,
                    at_boundary: None,
                    ns,
                    decl: Some(directive),
                });
            }
        }
        Ok(dependents)
    }

    /// The group of `dependent` and every observed start of its nominee
    /// before it; `None` when what it needs is at its own position or
    /// encloses it.
    fn nomination_group(
        &mut self,
        lookup: &NamespaceLookupAt<'_, '_>,
        dependent: &Dependent,
    ) -> Result<Option<Group>, SplitSegmentRefusal> {
        let (ast, sm) = (self.session.ast, self.session.sm);
        let at = dependent.at;
        let mut group = Group::new(ObservedGroupKind::Nomination);
        group.add(dependent.site, ObservedPairRole::Dependent, Some(at));
        for start in lookup.split_namespace_starts(dependent.ns) {
            let (start_at, provider) = match start {
                SplitNamespaceStart::Reopen { at: cut, .. } => (cut, None),
                SplitNamespaceStart::Stub { at: stub } => (stub, None),
                SplitNamespaceStart::Opening(opening) => {
                    // An opening that encloses the directive is live wherever
                    // the directive is, before it: the witness shows it.
                    if encloses(ast, sm, opening, at) {
                        return Ok(None);
                    }
                    let (body_site, _, brace) = self.body(opening)?;
                    (brace, Some((body_site, Needed::Body { opening, brace })))
                }
            };
            let before = match tu_cmp(sm, start_at, at) {
                Ordering::Less => true,
                Ordering::Equal => {
                    matches!(start, SplitNamespaceStart::Reopen { .. })
                        && dependent.at_boundary == Some(BoundarySide::StartsSegment)
                }
                Ordering::Greater => false,
            };
            if !before {
                continue;
            }
            let provider_site = match provider {
                Some((body_site, what)) => {
                    self.need(body_site, what);
                    body_site
                }
                None => self.site_or(start_at, None, dependent.decl)?,
            };
            if provider_site == dependent.site {
                return Ok(None);
            }
            group.add(provider_site, ObservedPairRole::Provider, Some(start_at));
        }
        if !group.pairs_anything() {
            // The projection resolved the nomination at `at`, so some start
            // precedes it; none that this session observes is a link it
            // cannot name.
            return Err(refuse_at(Some(at), None, dependent.decl));
        }
        Ok(Some(group))
    }
}

/// The groups of the session, and the positions without an observation yet
/// that they name.
fn plan_groups(
    session: &RequalSession<'_, '_>,
    input: &PairingInput<'_, '_>,
) -> Result<Plan, SplitSegmentRefusal> {
    let opts = session.ast.placement_lex_options.ok_or_else(|| refuse_at(None, None, None))?;
    let mut planner = Planner { session, opts, needed: Vec::new() };
    let mut groups = planner.opening_groups(input.cuts)?;
    groups.extend(planner.pair_groups(input)?);
    // One group per directive that nominates a namespace the split creates:
    // the directive and every observed start of that namespace before it.
    let lookup = session
        .edited_lookup()
        .map_err(|reason| SplitSegmentRefusal::new(None, None, None, None, reason))?;
    for dependent in planner.dependents(lookup, input)? {
        groups.extend(planner.nomination_group(lookup, &dependent)?);
    }
    // A written directive inside a cut opening depends on its cuts, which
    // decide its side of the split.
    let (ast, sm) = (session.ast, session.sm);
    for &(site, what) in &planner.needed {
        let Needed::Directive(_, at) = what else { continue };
        for group in &mut groups {
            if group.openings.iter().any(|&opening| encloses(ast, sm, opening, at)) {
                group.add(site, ObservedPairRole::Dependent, Some(at));
            }
        }
    }
    // Only a position that ends up in a group is observed, and refused when
    // it cannot be: one in no group is a link the session does not rely on.
    groups.retain(Group::pairs_anything);
    let mut needed = planner.needed;
    needed.retain(|&(site, _)| groups.iter().any(|group| group.has(site)));
    Ok((groups, needed))
}

/// Whether the innermost conditional group that holds `opening`'s `{` (live
/// or skipped) ends before the opening's `}`, or the opening has no `}`: a
/// unit that takes another arm of that conditional reads the rest of the
/// body (text the cuts move) under another opening or none, and reads none
/// of this opening's cuts or its body start (WP-5439). An opening whose `{`
/// is in no conditional group, or whose `}` lies in the same group, is not
/// such an opening.
fn brace_group_ends_in_body(session: &RequalSession<'_, '_>, opening: DeclId) -> bool {
    let (ast, sm, pp) = (session.ast, session.sm, session.pp);
    let Some(def) = ast.namespace_def(opening) else { return true };
    let Some(rbrace) = def.rbrace else { return true };
    let Some(cond) = pp.cond_at(sm, def.lbrace) else { return false };
    let rbrace = sm.expansion_loc(rbrace);
    !pp.group(sm, cond).is_some_and(|group| group.lo <= rbrace && rbrace < group.hi)
}

/// Whether `at` lies inside the body of `opening`, in the same entered
/// instance.
fn encloses(
    ast: &kiln_ast::Ast,
    sm: &kiln_source::SourceManager,
    opening: DeclId,
    at: Loc,
) -> bool {
    let Some(def) = ast.namespace_def(opening) else { return false };
    let Some(rbrace) = def.rbrace else { return false };
    sm.entry_bounds(def.lbrace).is_some()
        && sm.entry_bounds(def.lbrace) == sm.entry_bounds(at)
        && tu_cmp(sm, def.lbrace, at) == Ordering::Less
        && tu_cmp(sm, at, rbrace) == Ordering::Less
}

/// Drops a group whose kind, positions and roles repeat an earlier one.
fn dedup_groups(groups: &mut Vec<Group>) {
    let mut kept: Vec<Group> = Vec::with_capacity(groups.len());
    for group in groups.drain(..) {
        let mut members = group.members.clone();
        members.sort_unstable_by_key(|&((file, offset), role)| (file.index(), offset, role));
        let repeated = kept.iter().any(|k| {
            let mut other = k.members.clone();
            other.sort_unstable_by_key(|&((file, offset), role)| (file.index(), offset, role));
            k.kind == group.kind && other == members
        });
        if !repeated {
            kept.push(group);
        }
    }
    *groups = kept;
}

/// The path of every destination namespace of the projection.
fn destination_paths(
    lookup: &NamespaceLookupAt<'_, '_>,
) -> Result<Vec<(NsRef, Vec<Symbol>)>, NsViewError> {
    let mut out = Vec::new();
    for index in 0..u32::MAX {
        let ns = NsRef::New(index);
        match lookup.path(ns) {
            Ok(Some(path)) => out.push((ns, path)),
            Ok(None) => {}
            Err(NsViewError::NoSuchNewNs(_)) => break,
            Err(err) => return Err(err),
        }
    }
    Ok(out)
}

/// Observes each needed position under the session's A8 options, with the
/// list it joins (`true`: the split-cut list).
fn observe_needed(
    session: &RequalSession<'_, '_>,
    needed: &[(Site, Needed)],
) -> Result<Vec<(ObservedPlacement, bool)>, SplitSegmentRefusal> {
    let mut out = Vec::with_capacity(needed.len());
    for &((file, offset), what) in needed {
        let (opening, decl, at) = match what {
            Needed::Body { opening, brace } => (Some(opening), None, brace),
            Needed::Directive(directive, at) => (None, Some(directive), at),
        };
        let refuse = || {
            SplitSegmentRefusal::new(None, opening, Some(at), decl, RequalReason::ObservedPairing)
        };
        let (ev, _) = placement_admissible_with_base_and_options(
            session.ast,
            session.sm,
            session.pp,
            file,
            offset,
            session.placement_options(),
        )
        .map_err(|_| refuse())?;
        let observed = ev.observed.ok_or_else(refuse)?;
        out.push((observed, matches!(what, Needed::Body { .. })));
    }
    Ok(out)
}

/// Observes every written reference whose meaning relies on a cut, and adds
/// it as a dependent to the group of each cut opening it relies on: one
/// that lies inside a cut opening (the opening's cuts decide the side its
/// lookup starts from) or that names a declaration with a declaration inside
/// one (the cuts decide the namespace that declaration lands in, and so the
/// spelling that names it). The session certifies the respelling of such a
/// reference, or its spelling as written, only on that cut. A reference
/// that relies on a cut and cannot be observed refuses the session.
fn observe_references(
    session: &RequalSession<'_, '_>,
    groups: &mut [Group],
) -> Result<(Vec<ObservedPlacement>, Vec<WrittenRefId>), SplitSegmentRefusal> {
    let (ast, sm) = (session.ast, session.sm);
    let cut_openings: Vec<(usize, DeclId)> = groups
        .iter()
        .enumerate()
        .flat_map(|(index, group)| group.openings.iter().map(move |&opening| (index, opening)))
        .collect();
    if cut_openings.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let inside = |at: Loc, into: &mut Vec<usize>| {
        for &(index, opening) in &cut_openings {
            if !into.contains(&index) && encloses(ast, sm, opening, at) {
                into.push(index);
            }
        }
    };
    let mut by_decl: HashMap<DeclId, Vec<usize>> = HashMap::new();
    let mut out: Vec<ObservedPlacement> = Vec::new();
    let mut rows: Vec<WrittenRefId> = Vec::new();
    for (row, entry) in ast.written_refs.iter() {
        let at = sm.expansion_loc(entry.range.lo);
        let mut relies = Vec::new();
        inside(at, &mut relies);
        for decl in named_decls(ast, row, entry) {
            let found = by_decl.entry(decl).or_insert_with(|| {
                let mut found = Vec::new();
                for redecl in std::iter::once(decl).chain(ast.redecls_of(decl)) {
                    for (lo, _) in split_decl_file_spans(ast, sm, redecl).into_iter().flatten() {
                        inside(lo, &mut found);
                    }
                }
                found
            });
            for &index in found.iter() {
                if !relies.contains(&index) {
                    relies.push(index);
                }
            }
        }
        if relies.is_empty() {
            continue;
        }
        let refuse = || refuse_at(Some(at), None, entry.entity);
        let site = sm.offset_of(at).ok_or_else(refuse)?;
        let observed = observe_position(session, at, site).ok_or_else(refuse)?;
        for index in relies {
            groups[index].add(site, ObservedPairRole::Dependent, Some(at));
        }
        if !out.contains(&observed) {
            out.push(observed);
        }
        rows.push(row);
    }
    Ok((out, rows))
}

/// The declarations a written reference names: what it denotes, what
/// lookup found, the declaration it declares, every recorded lookup route
/// and the definition-time found set of a dependent name, and the
/// using-declaration of each of these that is a using-declaration's shadow.
fn named_decls(ast: &kiln_ast::Ast, row: WrittenRefId, entry: &WrittenRef) -> Vec<DeclId> {
    let refs = &ast.written_refs;
    let mut out: Vec<DeclId> = Vec::new();
    let mut add = |decl: DeclId| {
        if !out.contains(&decl) {
            out.push(decl);
        }
    };
    entry.entity.into_iter().chain(entry.found).chain(refs.declared(row)).for_each(&mut add);
    refs.routes(row).iter().for_each(|route| add(route.found));
    if let Some(set) = refs.found_at_definition(row) {
        set.decls.iter().for_each(|found| add(found.found));
    }
    // A using-declaration's shadow has no text of its own: it lies where its
    // using-declaration does.
    let introduced: Vec<DeclId> = out.iter().filter_map(|&decl| ast.shadow_using(decl)).collect();
    for using in introduced {
        if !out.contains(&using) {
            out.push(using);
        }
    }
    out
}

/// The A8 observation of a written position `at` at `site`: its one live
/// instance and its enclosing namespace openings.
fn observe_position(
    session: &RequalSession<'_, '_>,
    at: Loc,
    (file, offset): Site,
) -> Option<ObservedPlacement> {
    let (ast, sm) = (session.ast, session.sm);
    let (base, _) = sm.entry_bounds(at)?;
    let mut opening = super::lexical_opening(session, at).ok()?;
    while opening != ast.tu && ast.namespace_def(opening).is_none() {
        opening = ast.decls.lexical_ctx(opening).filter(|&up| up != opening)?;
    }
    if opening != ast.tu && !encloses(ast, sm, opening, at) {
        return None;
    }
    observe_lexical_cut(ast, sm, session.pp, file, offset, base, opening).ok()
}
