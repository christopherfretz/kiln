//! The pairing record of an A8 split session's observations (WP-5439).
//!
//! Under observed-unit scope the caller compares a session's observed
//! positions across the commands of its closed build. A command that reads
//! only some of them is sound only if no certified dependency between
//! positions crosses its read/unread boundary. This module names every such
//! dependency of a split session as a group of observed positions
//! ([`ObservedPairing`]) and refuses the session when one cannot be named.

use std::cmp::Ordering;

use kiln_ast::DeclId;
use kiln_ast::decl_order::tu_cmp;
use kiln_ast::ns_lookup::{
    BoundarySide, NsRef, NsViewError, SplitDirectivePair, SplitDirectiveRespelling,
    SplitNamespaceStart, SplitRetainedStub, SplitUsingDirective,
};
use kiln_source::symbol::Symbol;
use kiln_source::{FileId, Loc};

use super::split::SplitSegmentRefusal;
use super::split_reopen::opening_body_bounds;
use super::{RequalReason, RequalSession};
use crate::placement::{
    ObservedGroupKind, ObservedPairMembership, ObservedPairRole, ObservedPairing,
    ObservedPlacement, ScopeClaim, placement_admissible_with_base_and_options,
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
    members: Vec<(Site, ObservedPairRole)>,
    /// The unit location of each member, where the plan knows it.
    locs: Vec<Option<Loc>>,
}

impl Group {
    fn new(kind: ObservedGroupKind) -> Self {
        Self { kind, brace: None, members: Vec::new(), locs: Vec::new() }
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
/// retained directive, each respelled written directive, and each opening
/// body that starts a namespace a directive nominates) and gives every
/// observation its pairing record. Fleet sessions are left as they are.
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
    let state = session.placement_state.as_deref_mut().ok_or_else(|| {
        SplitSegmentRefusal::new(None, None, None, None, RequalReason::ObservedPairing)
    })?;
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
    let sm = session.sm;
    let site_of = |o: &ObservedPlacement| (o.witness.file.clone(), o.witness.offset);
    let name_of = |(file, offset): Site| (sm.file_name(file).to_owned(), offset);
    // Every other observed position inside a cut opening depends on its
    // cuts: they decide the position's side of the split.
    for group in &mut groups {
        let Some((file, brace)) = group.brace else { continue };
        let name = sm.file_name(file);
        for o in state.split_cut_or_paste_observed.iter().chain(&state.directive_observed) {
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
    for list in [&mut state.split_cut_or_paste_observed, &mut state.directive_observed] {
        for o in list.iter_mut() {
            o.pairing = pairing_of(o);
        }
    }
    Ok(())
}

/// The groups of the session, and the positions without an observation yet
/// that they name.
fn plan_groups(
    session: &RequalSession<'_, '_>,
    input: &PairingInput<'_, '_>,
) -> Result<(Vec<Group>, Vec<(Site, Needed)>), SplitSegmentRefusal> {
    let ast = session.ast;
    let sm = session.sm;
    let refuse_at = |at: Option<Loc>, opening: Option<DeclId>, decl: Option<DeclId>| {
        SplitSegmentRefusal::new(None, opening, at, decl, RequalReason::ObservedPairing)
    };
    let site = |at: Loc| sm.offset_of(at);
    let mut needed: Vec<(Site, Needed)> = Vec::new();
    let mut need = |s: Site, what: Needed| {
        if !needed.iter().any(|&(n, _)| n == s) {
            needed.push((s, what));
        }
    };
    let opts = ast.placement_lex_options.ok_or_else(|| refuse_at(None, None, None))?;
    // The start of an opening's body (just past its `{` token), live
    // wherever the opening is, with the `{`'s own position.
    let body = |opening: DeclId| -> Result<(Site, Site, Loc), SplitSegmentRefusal> {
        let def = ast.namespace_def(opening).ok_or_else(|| refuse_at(None, Some(opening), None))?;
        let refuse = || refuse_at(Some(def.lbrace), Some(opening), None);
        let (body_lo, _) = opening_body_bounds(ast, sm, opts, def).ok_or_else(refuse)?;
        let body_site = site(body_lo).ok_or_else(refuse)?;
        let brace_site = site(sm.expansion_loc(def.lbrace)).ok_or_else(refuse)?;
        Ok((body_site, brace_site, def.lbrace))
    };
    let directive_site = |directive: DeclId| -> Result<(Site, Loc), SplitSegmentRefusal> {
        let at = ast
            .decl_extent(directive)
            .map(|ext| ext.full.lo)
            .ok_or_else(|| refuse_at(None, None, Some(directive)))?;
        let s = site(at).ok_or_else(|| refuse_at(Some(at), None, Some(directive)))?;
        Ok((s, at))
    };

    let mut groups = Vec::new();

    // One group per cut opening: its cuts and its body start. Openings that
    // share their brace (components of `namespace a::b {`) are one opening.
    let mut opening_groups: Vec<(Site, Group)> = Vec::new();
    for &(opening, cut) in input.cuts {
        let (body_site, brace_site, brace) = body(opening)?;
        let cut_site = site(cut).ok_or_else(|| refuse_at(Some(cut), Some(opening), None))?;
        let index = if let Some(index) = opening_groups.iter().position(|(s, _)| *s == body_site) {
            index
        } else {
            need(body_site, Needed::Body { opening, brace });
            let mut group = Group::new(ObservedGroupKind::SplitOpening);
            group.brace = Some(brace_site);
            group.add(body_site, ObservedPairRole::Member, Some(brace));
            opening_groups.push((body_site, group));
            opening_groups.len() - 1
        };
        opening_groups[index].1.add(cut_site, ObservedPairRole::Member, Some(cut));
    }

    // One group per directive pair: the retained directive, its guard and
    // its retained-nominee stubs.
    let mut pair_groups = Vec::new();
    for pair in input.pairs {
        let (retained, retained_at) = directive_site(pair.retained_directive)?;
        need(retained, Needed::Directive(pair.retained_directive, retained_at));
        let mut group = Group::new(ObservedGroupKind::DirectivePair);
        group.add(retained, ObservedPairRole::Member, Some(retained_at));
        if let Some(guard) = pair.guard {
            let guard_site = site(guard.at).ok_or_else(|| refuse_at(Some(guard.at), None, None))?;
            group.add(guard_site, ObservedPairRole::Member, Some(guard.at));
        }
        for stub in input.stubs.iter().filter(|s| s.directive == pair.retained_directive) {
            let stub_site = site(stub.at).ok_or_else(|| refuse_at(Some(stub.at), None, None))?;
            group.add(stub_site, ObservedPairRole::Member, Some(stub.at));
        }
        pair_groups.push(group);
    }

    // One group per directive that nominates a namespace the split creates:
    // the directive and every observed start of that namespace before it.
    let lookup = session
        .edited_lookup()
        .map_err(|reason| SplitSegmentRefusal::new(None, None, None, None, reason))?;
    let new_paths = destination_paths(lookup).map_err(|_| refuse_at(None, None, None))?;
    let mut dependents: Vec<(Site, Loc, Option<BoundarySide>, NsRef, Option<DeclId>)> = Vec::new();
    for directive in input.directives {
        let Some(&(ns, _)) = new_paths.iter().find(|(_, path)| path.as_slice() == directive.target)
        else {
            continue;
        };
        let s = site(directive.at).ok_or_else(|| refuse_at(Some(directive.at), None, None))?;
        dependents.push((s, directive.at, directive.at_boundary, ns, None));
    }
    let written = input
        .pairs
        .iter()
        .map(|pair| pair.retained_directive)
        .chain(input.respellings.iter().map(|r| r.directive));
    for directive in written {
        let (s, at) = directive_site(directive)?;
        need(s, Needed::Directive(directive, at));
        let ns = lookup
            .split_directive_nominee(directive)
            .map_err(|_| refuse_at(Some(at), None, Some(directive)))?;
        if matches!(ns, NsRef::New(_)) {
            dependents.push((s, at, None, ns, Some(directive)));
        }
    }
    let mut nomination_groups = Vec::new();
    for (dependent, at, at_boundary, ns, decl) in dependents {
        let mut group = Group::new(ObservedGroupKind::Nomination);
        group.add(dependent, ObservedPairRole::Dependent, Some(at));
        let mut satisfied_here = false;
        for start in lookup.split_namespace_starts(ns) {
            let (start_at, provider) = match start {
                SplitNamespaceStart::Reopen { at: cut, .. } => (cut, None),
                SplitNamespaceStart::Stub { at: stub } => (stub, None),
                SplitNamespaceStart::Opening(opening) => {
                    // An opening that encloses the directive is live wherever
                    // the directive is, before it: the witness shows it.
                    if encloses(ast, sm, opening, at) {
                        satisfied_here = true;
                        break;
                    }
                    let (body_site, _, brace) = body(opening)?;
                    (brace, Some((body_site, Needed::Body { opening, brace })))
                }
            };
            let before = match tu_cmp(sm, start_at, at) {
                Ordering::Less => true,
                Ordering::Equal => {
                    matches!(start, SplitNamespaceStart::Reopen { .. })
                        && at_boundary == Some(BoundarySide::StartsSegment)
                }
                Ordering::Greater => false,
            };
            if !before {
                continue;
            }
            let provider_site = match provider {
                Some((body_site, what)) => {
                    need(body_site, what);
                    body_site
                }
                None => site(start_at).ok_or_else(|| refuse_at(Some(start_at), None, decl))?,
            };
            if provider_site == dependent {
                satisfied_here = true;
                break;
            }
            group.add(provider_site, ObservedPairRole::Provider, Some(start_at));
        }
        if satisfied_here {
            continue;
        }
        if !group.pairs_anything() {
            // The projection resolved the nomination at `at`, so some start
            // precedes it; none that this session observes is a link it
            // cannot name.
            return Err(refuse_at(Some(at), None, decl));
        }
        nomination_groups.push(group);
    }

    groups.extend(opening_groups.into_iter().map(|(_, g)| g));
    groups.extend(pair_groups);
    groups.extend(nomination_groups);
    Ok((groups, needed))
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
    lookup: &kiln_ast::ns_lookup::NamespaceLookupAt<'_, '_>,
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
