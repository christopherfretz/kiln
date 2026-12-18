//! Unresolved-opening independence proofs for a guarded split directive pair
//! (`[namespace.def.inline]`, `[namespace.alias]`, `[namespace.udir]`; WP-5254).

use super::BoundarySide;
use std::collections::{HashMap, HashSet, VecDeque};

use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager};

use super::super::super::{CHAIN_BOUND, Written, semantic_namespace};
use super::super::{ExactCandidates, ExactSite, LocalScopeOutcome, LookupLimit, NamespaceLookupAt};
use super::{
    NsStart, OpeningSplit, SplitDirectiveId, decl_file_span, inline_canonical_abi_tag,
    is_split_instantiation_backing, lexical_namespace, opening_contains_loc, opening_has_abi_tag,
    reopen_before_limit, root_namespace_def, skip_cxx_linkage, strictly_after,
};
use crate::decl::{DeclFlags, DeclKind, DefinitionBits, EnumData, FriendTarget};
use crate::decl_extents::NamespaceDef;
use crate::lookup::LookupKind;
use crate::modules::ModuleVisibility;
use crate::names::DeclName;
use crate::ns_lookup::NsRef;
use crate::templates::SpecKind;
use crate::{Ast, DeclId};

/// Result of proving whether a set of unresolved namespace openings can affect
/// a guarded split directive pair, watched retained written heads, and
/// moved-nominee emptiness in a translation unit (WP-5254).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitOpeningIndependence {
    /// The unresolved openings cannot change the old or new directive
    /// nominations, the binding of any watched retained written head, or
    /// moved-nominee emptiness anywhere in this translation unit.
    Independent,
    /// One or more supplied unresolved openings can affect the directive
    /// nominations, a watched head's binding, or moved-nominee emptiness.
    /// Lists the affecting supplied openings in deterministic input order
    /// without duplicates.
    Affected(Vec<DeclId>),
    /// Missing, macro-written, module, snapshot, or otherwise uncertifiable
    /// evidence prevented proving independence (fail closed).
    Unknown,
}

/// One watched retained written-head lookup passed to
/// [`NamespaceLookupAt::split_directive_pair_independence`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitWatchedHead {
    /// File location of the watched lookup site.
    pub at: Loc,
    /// Enclosing scope(s) to replay at `at`.
    pub scopes: Vec<DeclId>,
    /// Lookup performed by the watched head.
    pub query: SplitWatchedQuery,
    /// Optional certified rooted retained qualifier path to verify as well.
    pub rooted_retained: Option<Vec<Symbol>>,
}

/// Lookup kind of a [`SplitWatchedHead`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SplitWatchedQuery {
    /// Written namespace qualifier or namespace-alias target path.
    NamespacePath {
        /// Components of the written path in source order.
        path: Vec<Symbol>,
        /// Whether the written path starts with `::`.
        rooted: bool,
        /// Whether the terminal component is a namespace-alias target.
        alias_target: bool,
    },
    /// Unqualified namespace member name lookup.
    UnqualifiedMember {
        /// Member name.
        name: DeclName,
        /// Lookup kind for the member reference.
        kind: LookupKind,
    },
}

struct UnresolvedOpeningInfo {
    input: DeclId,
    group_root: DeclId,
    group_kw: Loc,
    in_split_tree: bool,
    subtree_openings: Vec<NamespaceDef>,
    root_chain_ancestors: Vec<DeclId>,
    decls: Vec<UnresolvedDecl>,
}

struct UnresolvedDecl {
    decl: DeclId,
    lex_ns: DeclId,
    loc: Loc,
}

#[derive(Clone, Copy)]
struct SearchedSlot {
    ns: NsRef,
    name: DeclName,
    kind: LookupKind,
    limit: LookupLimit,
}

struct WatchedFootprint {
    searched: Vec<SearchedSlot>,
    directive_scopes: Vec<(NsRef, LookupLimit)>,
    required_starts: Vec<(NsRef, LookupLimit)>,
    touched_inline_primaries: HashSet<DeclId>,
    watched_sites: Vec<(Loc, DeclId)>,
    watched_enclosing_entities: Vec<DeclId>,
    visited_decls: HashSet<DeclId>,
    pending_decls: VecDeque<DeclId>,
}

impl WatchedFootprint {
    fn new() -> Self {
        Self {
            searched: Vec::new(),
            directive_scopes: Vec::new(),
            required_starts: Vec::new(),
            touched_inline_primaries: HashSet::new(),
            watched_sites: Vec::new(),
            watched_enclosing_entities: Vec::new(),
            visited_decls: HashSet::new(),
            pending_decls: VecDeque::new(),
        }
    }

    fn enqueue_decl(&mut self, decl: DeclId) {
        if self.visited_decls.insert(decl) {
            self.pending_decls.push_back(decl);
        }
    }

    fn record_inline_set(&mut self, split: &OpeningSplit, ast: &Ast, ns: NsRef) {
        for member in split.inline_set(ast, ns) {
            let primary = split.original(member);
            if ast.is_inline_namespace(primary) {
                self.touched_inline_primaries.insert(primary);
            }
        }
        let own_primary = split.original(ns);
        if ast.is_inline_namespace(own_primary) {
            self.touched_inline_primaries.insert(own_primary);
        }
    }
}

struct PairProofEntry<'a> {
    retained_directive: DeclId,
    retained_path: &'a [Symbol],
    retained_nominee: DeclId,
    nominee_chain: Vec<DeclId>,
}

struct ProofContext<'a, 'c> {
    lookup: &'a NamespaceLookupAt<'a, 'c>,
    split: &'a OpeningSplit,
    ast: &'a Ast,
    sm: &'a SourceManager,
    root: DeclId,
    new_root: Symbol,
    pairs: Vec<PairProofEntry<'a>>,
    unresolved: Vec<UnresolvedOpeningInfo>,
    opening_to_inputs: HashMap<DeclId, Vec<usize>>,
}

impl NamespaceLookupAt<'_, '_> {
    /// Checks whether the supplied `unresolved_openings` cannot change:
    /// 1. the old and new directive nominations of this split directive pair;
    /// 2. the binding of any watched retained written head in `watched_heads`;
    /// 3. moved-nominee emptiness of the retained directive's nominee anywhere
    ///    in this translation unit.
    ///
    /// Fails closed with [`SplitOpeningIndependence::Unknown`] whenever the
    /// view was not constructed as a complete split directive pair or required
    /// evidence is missing.
    #[must_use]
    pub fn split_directive_pair_independence(
        &self,
        unresolved_openings: &[DeclId],
        watched_heads: &[SplitWatchedHead],
    ) -> SplitOpeningIndependence {
        let Ok(ctx) = ProofContext::build(self, unresolved_openings) else {
            return SplitOpeningIndependence::Unknown;
        };
        let Ok(footprint) = ctx.collect_footprint(watched_heads) else {
            return SplitOpeningIndependence::Unknown;
        };
        ctx.evaluate(&footprint)
    }
}

impl<'a, 'c> ProofContext<'a, 'c> {
    fn build(
        lookup: &'a NamespaceLookupAt<'a, 'c>,
        unresolved_openings: &[DeclId],
    ) -> Result<Self, ()> {
        let view = &lookup.view;
        let ast = view.ast;
        let split = lookup.split.as_deref().ok_or(())?;
        let sm = view.exact.as_ref().ok_or(())?.sm;
        if split.is_bounded()
            || sm.has_snapshot_prefix()
            || ast.modules.units.first().is_some_and(|unit| !unit.imports.is_empty())
        {
            return Err(());
        }
        if split.retained_directives.is_empty() {
            return Err(());
        }
        let root = split.root;
        let new_root = split.new_root;
        let mut pairs = Vec::with_capacity(split.retained_directives.len());
        for (retained_directive, retained_path) in &split.retained_directives {
            let target = ast.using_target(*retained_directive).ok_or(())?;
            let retained_nominee = ast.primary_context(ast.resolve_alias(target));
            let nominee_chain =
                OpeningSplit::chain_from_root(ast, root, retained_nominee).ok_or(())?;
            pairs.push(PairProofEntry {
                retained_directive: *retained_directive,
                retained_path: retained_path.as_slice(),
                retained_nominee,
                nominee_chain,
            });
        }

        // Deduplicate inputs while preserving deterministic caller order.
        let mut seen_inputs = HashSet::with_capacity(unresolved_openings.len());
        let mut unique_inputs = Vec::with_capacity(unresolved_openings.len());
        for &u in unresolved_openings {
            if seen_inputs.insert(u) {
                unique_inputs.push(u);
            }
        }

        let all_defs: Vec<_> = ast.namespace_defs().collect();
        let mut unresolved = Vec::with_capacity(unique_inputs.len());
        let mut opening_to_inputs: HashMap<DeclId, Vec<usize>> = HashMap::new();
        for (idx, u) in unique_inputs.into_iter().enumerate() {
            let info = validate_unresolved_opening(ast, sm, root, u, &all_defs)?;
            for sub in &info.subtree_openings {
                let entry = opening_to_inputs.entry(sub.decl).or_default();
                if !entry.contains(&idx) {
                    entry.push(idx);
                }
            }
            unresolved.push(info);
        }

        let mut ctx =
            Self { lookup, split, ast, sm, root, new_root, pairs, unresolved, opening_to_inputs };
        ctx.collect_unresolved_decls()?;
        ctx.validate_baseline_nominee_evidence()?;
        Ok(ctx)
    }

    fn collect_unresolved_decls(&mut self) -> Result<(), ()> {
        if self.unresolved.is_empty() {
            return Ok(());
        }
        let ast = self.ast;
        let sm = self.sm;
        let view = &self.lookup.view;
        for d in ast.decls.ids() {
            let node = ast.decls.get(d);
            if node.kind() == DeclKind::Namespace || is_split_instantiation_backing(ast, d) {
                continue;
            }
            if let Some((_, spec)) = ast.spec_info(d)
                && matches!(spec.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
            {
                continue;
            }
            let Some(lex_ns) = enclosing_lexical_namespace(ast, d) else { continue };
            let Some(indices) = self.opening_to_inputs.get(&lex_ns) else { continue };
            if node.has(DeclFlags::INVALID) {
                return Err(());
            }
            if node.has(DeclFlags::IMPLICIT) {
                continue;
            }
            let loc = validate_decl_in_unresolved(ast, sm, view, d, lex_ns)?;
            for &idx in indices {
                self.unresolved[idx].decls.push(UnresolvedDecl { decl: d, lex_ns, loc });
            }
        }
        Ok(())
    }

    fn overlaps_any_nominee(&self, primary: DeclId) -> bool {
        self.pairs.iter().any(|p| {
            primary == p.retained_nominee
                || is_namespace_descendant(self.ast, primary, p.retained_nominee)
        })
    }

    fn matches_any_nominee_name(&self, first: Option<&DeclName>) -> bool {
        first.is_some_and(|name| {
            self.pairs.iter().any(|p| self.ast.decls.get(p.retained_nominee).name() == *name)
        })
    }

    fn validate_baseline_nominee_evidence(&self) -> Result<(), ()> {
        let ast = self.ast;
        let sm = self.sm;
        for pair in &self.pairs {
            for opening in ast.redecls_of(pair.retained_nominee) {
                if ast.modules.owner(opening).unit != 0
                    || !self.split.openings.contains_key(&opening)
                {
                    return Err(());
                }
                let mut work: Vec<_> = ast.members(opening).collect();
                while let Some(member) = work.pop() {
                    let node = ast.decls.get(member);
                    if matches!(node.kind(), DeclKind::Export | DeclKind::LinkageSpec) {
                        work.extend(ast.members(member));
                        continue;
                    }
                    if node.kind() == DeclKind::Namespace
                        || is_split_instantiation_backing(ast, member)
                    {
                        continue;
                    }
                    if self.split.decl_scope(ast, sm, member).is_err() {
                        return Err(());
                    }
                }
            }
        }
        Ok(())
    }

    fn collect_footprint(
        &self,
        watched_heads: &[SplitWatchedHead],
    ) -> Result<WatchedFootprint, ()> {
        let mut fp = WatchedFootprint::new();
        self.seed_directive_pair(&mut fp)?;
        self.seed_watched_heads(watched_heads, &mut fp)?;
        self.seed_nominee_emptiness_decls(&mut fp)?;
        self.seed_forwarders(&mut fp)?;
        self.drain_pending_decls(&mut fp)?;
        Ok(fp)
    }

    fn seed_directive_pair(&self, fp: &mut WatchedFootprint) -> Result<(), ()> {
        let ast = self.ast;
        let sm = self.sm;

        // 1. Retained directive nominations (`pair.retained` rooted at each `retained_directive`).
        for pair in &self.pairs {
            let ret_extent = ast.decl_extent(pair.retained_directive).ok_or(())?;
            let ret_at = ret_extent.name.lo;
            if !is_file_non_virtual(sm, ret_at) {
                return Err(());
            }
            let ret_enclosing = ast.decls.lexical_ctx(pair.retained_directive).ok_or(())?;
            let ret_scope =
                self.split.decl_scope(ast, sm, pair.retained_directive).map_err(|_| ())?;
            fp.watched_sites.push((ret_at, ret_enclosing));
            fp.visited_decls.insert(pair.retained_directive);
            self.trace_path(fp, ret_scope, ret_at, false, pair.retained_path, true, true)?;
        }

        // 2. Guard stub sites (if present) and prospective moved nominee chains at EndOfTu.
        for (guard_at, _, _) in &self.split.pair_guards {
            if !is_file_non_virtual(sm, *guard_at) {
                return Err(());
            }
            fp.watched_sites.push((*guard_at, ast.tu));
        }
        // Retained-nominee stub sites (WP-5433), and each name a stub
        // declares, searched in its holder and that holder's inline set
        // through the whole unit as the stub's conflict check does.
        for (stub_at, chain) in self.split.retained_stub_sites() {
            if !is_file_non_virtual(sm, stub_at) {
                return Err(());
            }
            fp.watched_sites.push((stub_at, ast.tu));
            let mut holder = NsRef::Real(ast.tu);
            for &ns in chain {
                fp.searched.push(SearchedSlot {
                    ns: holder,
                    name: ast.decls.get(ns).name(),
                    kind: LookupKind::All,
                    limit: LookupLimit::EndOfTu,
                });
                fp.record_inline_set(self.split, ast, holder);
                holder = NsRef::Real(ns);
            }
        }
        fp.searched.push(SearchedSlot {
            ns: NsRef::Real(ast.tu),
            name: DeclName::ident(self.new_root),
            kind: LookupKind::Ordinary,
            limit: LookupLimit::EndOfTu,
        });
        fp.record_inline_set(self.split, ast, NsRef::Real(ast.tu));
        for pair in &self.pairs {
            for &primary in &pair.nominee_chain {
                if ast.is_inline_namespace(primary) {
                    fp.touched_inline_primaries.insert(primary);
                }
            }
        }

        // 3. All added directives (including the guarded import, if present).
        for added in &self.split.added_directives {
            if !is_file_non_virtual(sm, added.at) {
                return Err(());
            }
            fp.watched_sites.push((added.at, added.opening));
            let limit = LookupLimit::Site(ExactSite {
                at: added.at,
                written: added.at,
                moved: None,
                member_owner: None,
                before_boundary: added.before_boundary,
            });
            if added.scope != NsRef::Real(ast.tu) {
                fp.required_starts.push((added.scope, limit));
            }
            self.trace_path(
                fp,
                added.scope,
                added.at,
                added.before_boundary,
                &added.target_path,
                true,
                true,
            )?;
            self.trace_path(
                fp,
                added.scope,
                added.at,
                added.before_boundary,
                &added.written,
                added.rooted,
                true,
            )?;
        }
        Ok(())
    }

    fn seed_watched_heads(
        &self,
        watched_heads: &[SplitWatchedHead],
        fp: &mut WatchedFootprint,
    ) -> Result<(), ()> {
        for head in watched_heads {
            if !is_file_non_virtual(self.sm, head.at) || head.scopes.is_empty() {
                return Err(());
            }
            for &enclosing in &head.scopes {
                fp.watched_sites.push((head.at, enclosing));
                let (scope, exact_site) =
                    self.lookup.edit_scope(head.at, enclosing).map_err(|_| ())?;
                let limit = LookupLimit::Site(exact_site);
                self.record_watched_enclosing_scope_chain(fp, enclosing, scope, limit)?;
                match &head.query {
                    SplitWatchedQuery::NamespacePath { path, rooted, alias_target } => {
                        if path.is_empty() {
                            return Err(());
                        }
                        self.trace_watched_path(
                            fp,
                            (scope, enclosing),
                            head.at,
                            limit,
                            path,
                            *rooted,
                            *alias_target,
                        )?;
                    }
                    SplitWatchedQuery::UnqualifiedMember { name, kind } => {
                        if !matches!(
                            self.lookup
                                .prove_no_local_shadow(enclosing, head.at, *name, *kind)
                                .map_err(|_| ())?,
                            LocalScopeOutcome::Clear(_)
                        ) {
                            return Err(());
                        }
                        self.trace_unqualified_step(fp, scope, *name, *kind, limit)?;
                    }
                }
                if let Some(rooted_path) = &head.rooted_retained
                    && !rooted_path.is_empty()
                {
                    self.trace_watched_path(
                        fp,
                        (scope, enclosing),
                        head.at,
                        limit,
                        rooted_path,
                        true,
                        false,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn record_watched_enclosing_scope_chain(
        &self,
        fp: &mut WatchedFootprint,
        enclosing: DeclId,
        scope: NsRef,
        limit: LookupLimit,
    ) -> Result<(), ()> {
        let mut cur = Some(scope);
        for _ in 0..CHAIN_BOUND {
            let Some(ns) = cur else { break };
            if ns != NsRef::Real(self.ast.tu) {
                fp.required_starts.push((ns, limit));
            }
            cur = self.lookup.parent(ns);
        }
        if cur.is_some() {
            return Err(());
        }
        if !matches!(
            self.ast.decls.get(enclosing).kind(),
            DeclKind::TranslationUnit | DeclKind::Namespace
        ) {
            let semantic = self.ast.enclosing_namespace_by_ctx(enclosing);
            let member = direct_namespace_member_of(self.ast, enclosing, semantic).ok_or(())?;
            fp.watched_enclosing_entities.push(member);
        }
        Ok(())
    }

    fn seed_forwarders(&self, fp: &mut WatchedFootprint) -> Result<(), ()> {
        let Some(overlay) = self.lookup.view.synthetic_overlay() else { return Ok(()) };
        let mut inline_scopes = HashSet::new();
        for (_, forwarder) in overlay.items() {
            let before_boundary = !forwarder.starts_segment;
            let limit = LookupLimit::Site(ExactSite {
                before_boundary,
                ..ExactSite::kept_at(forwarder.at)
            });
            fp.watched_sites.push((forwarder.at, self.ast.tu));
            fp.required_starts.push((forwarder.scope, limit));
            if inline_scopes.insert(forwarder.scope) {
                fp.record_inline_set(self.split, self.ast, forwarder.scope);
            }
            self.trace_path(
                fp,
                forwarder.scope,
                forwarder.at,
                before_boundary,
                &forwarder.qualifier,
                true,
                true,
            )?;
            let side = if before_boundary {
                BoundarySide::EndsSegment
            } else {
                BoundarySide::StartsSegment
            };
            let target = self
                .lookup
                .synthetic_qualifier_at(forwarder.at, Some(side), &forwarder.qualifier)
                .map_err(|_| ())?
                .ok_or(())?;
            fp.searched.push(SearchedSlot {
                ns: target,
                name: forwarder.name,
                kind: LookupKind::All,
                limit,
            });
            fp.watched_enclosing_entities.extend(forwarder.brought.iter().copied());
        }
        Ok(())
    }

    fn seed_nominee_emptiness_decls(&self, fp: &mut WatchedFootprint) -> Result<(), ()> {
        let ast = self.ast;
        let view = &self.lookup.view;
        for decl in ast.decls.ids() {
            let node = ast.decls.get(decl);
            let kind = node.kind();
            if !matches!(kind, DeclKind::NamespaceAlias | DeclKind::UsingDirective)
                || node.has(DeclFlags::IMPLICIT)
            {
                continue;
            }
            let target = ast.using_target(decl).ok_or(())?;
            let written = if kind == DeclKind::NamespaceAlias {
                view.alias_written(decl)
            } else {
                view.directive_written(decl)
            };
            let target_primary = view.ns_primary(target);
            if !self.pairs.iter().any(|p| p.retained_nominee == target_primary)
                && matches!(written, Written::Known { ref names, .. }
                    if !self.matches_any_nominee_name(names.first()))
            {
                continue;
            }
            if matches!(written, Written::Unknown) {
                return Err(());
            }
            let enclosing = ast.decls.lexical_ctx(decl).ok_or(())?;
            if !matches!(
                ast.decls.get(enclosing).kind(),
                DeclKind::TranslationUnit | DeclKind::Namespace
            ) {
                return Err(());
            }
            self.split.written_target(self.lookup, decl).map_err(|_| ())?;
            let inside_unresolved = enclosing_lexical_namespace(ast, decl)
                .is_some_and(|lex| self.opening_to_inputs.contains_key(&lex));
            if !inside_unresolved {
                fp.enqueue_decl(decl);
            }
        }
        Ok(())
    }

    fn drain_pending_decls(&self, fp: &mut WatchedFootprint) -> Result<(), ()> {
        let ast = self.ast;
        let sm = self.sm;
        let view = &self.lookup.view;
        while let Some(decl) = fp.pending_decls.pop_front() {
            let kind = ast.decls.get(decl).kind();
            let extent = ast.decl_extent(decl).ok_or(())?;
            let at = extent.name.lo;
            if !is_file_non_virtual(sm, at) {
                return Err(());
            }
            let enclosing = ast.decls.lexical_ctx(decl).ok_or(())?;
            let unresolved_udir = kind == DeclKind::UsingDirective
                && enclosing_lexical_namespace(ast, decl)
                    .is_some_and(|lex| self.opening_to_inputs.contains_key(&lex));
            if !unresolved_udir {
                fp.watched_sites.push((at, enclosing));
            }
            let scope = self.split.decl_scope(ast, sm, decl).map_err(|_| ())?;
            let written = if kind == DeclKind::NamespaceAlias {
                view.alias_written(decl)
            } else {
                view.directive_written(decl)
            };
            let Written::Known { names, global, .. } = written else { return Err(()) };
            let path: Vec<_> = names
                .iter()
                .rev()
                .copied()
                .map(DeclName::as_ident)
                .collect::<Option<_>>()
                .ok_or(())?;
            if path.is_empty() {
                return Err(());
            }
            if self.split.renamed.borrow().contains(&decl) {
                // Renamed-whole declaration: trace both its written text (so no
                // unresolved opening can make the text match) and its renamed
                // target path.
                let _ = self.trace_path_allow_miss(fp, scope, at, false, &path, global, true)?;
                let target = self.split.written_target(self.lookup, decl).map_err(|_| ())?;
                if let Some(full) = self.lookup.path(target).map_err(|_| ())? {
                    self.trace_path(fp, scope, at, false, &full, true, true)?;
                } else {
                    let tail = self.lookup.tail_path(target).map_err(|_| ())?;
                    if tail.is_empty() {
                        return Err(());
                    }
                    self.trace_path(fp, scope, at, false, &tail, false, true)?;
                }
            } else {
                self.trace_path(fp, scope, at, false, &path, global, true)?;
            }
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "path lookup parameters for independence trace")]
    fn trace_path(
        &self,
        fp: &mut WatchedFootprint,
        scope: NsRef,
        at: Loc,
        before_boundary: bool,
        path: &[Symbol],
        rooted: bool,
        alias_target: bool,
    ) -> Result<(), ()> {
        let resolved =
            self.trace_path_allow_miss(fp, scope, at, before_boundary, path, rooted, alias_target)?;
        if resolved.is_none() {
            return Err(());
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "path lookup parameters for independence trace")]
    fn trace_path_allow_miss(
        &self,
        fp: &mut WatchedFootprint,
        scope: NsRef,
        at: Loc,
        before_boundary: bool,
        path: &[Symbol],
        rooted: bool,
        alias_target: bool,
    ) -> Result<Option<NsRef>, ()> {
        if path.is_empty() {
            return Err(());
        }
        let limit = LookupLimit::Site(ExactSite {
            at,
            written: at,
            moved: None,
            member_owner: None,
            before_boundary,
        });
        let mut cur = rooted.then_some(NsRef::Real(self.ast.tu));
        for (i, &part) in path.iter().enumerate() {
            let name = DeclName::ident(part);
            let kind = if alias_target && i + 1 == path.len() {
                LookupKind::Namespace
            } else {
                LookupKind::Nested
            };
            let candidates = match cur {
                Some(ns) => self.trace_qualified_step(fp, ns, name, kind, limit)?,
                None => self.trace_unqualified_step(fp, scope, name, kind, limit)?,
            };
            let next = self.unique_namespace_from_candidates(&candidates);
            if let Some(ns) = next {
                if ns != NsRef::Real(self.ast.tu) {
                    fp.required_starts.push((ns, limit));
                }
                cur = Some(ns);
            } else {
                return Ok(None);
            }
        }
        Ok(cur)
    }

    #[expect(clippy::too_many_arguments, reason = "watched-head path replay parameters")]
    fn trace_watched_path(
        &self,
        fp: &mut WatchedFootprint,
        (scope, enclosing): (NsRef, DeclId),
        at: Loc,
        limit: LookupLimit,
        path: &[Symbol],
        rooted: bool,
        alias_target: bool,
    ) -> Result<(), ()> {
        let mut cur = rooted.then_some(NsRef::Real(self.ast.tu));
        for (i, &part) in path.iter().enumerate() {
            let name = DeclName::ident(part);
            let kind = if alias_target && i + 1 == path.len() {
                LookupKind::Namespace
            } else {
                LookupKind::Nested
            };
            let candidates = if let Some(ns) = cur {
                self.trace_qualified_step(fp, ns, name, kind, limit)?
            } else {
                if matches!(
                    self.lookup.prove_no_local_shadow(enclosing, at, name, kind).map_err(|_| ())?,
                    LocalScopeOutcome::InjectedClass(..)
                ) {
                    return Err(());
                }
                self.trace_unqualified_step(fp, scope, name, kind, limit)?
            };
            let mut matched = candidates.new.clone();
            for &raw in &candidates.raw {
                if let Ok(ns) = self.lookup.namespace(NsRef::Real(raw)) {
                    matched.push(ns);
                }
            }
            matched.sort_unstable();
            matched.dedup();
            for &ns in &matched {
                if ns != NsRef::Real(self.ast.tu) {
                    fp.required_starts.push((ns, limit));
                }
            }
            if i + 1 < path.len() {
                let Some(next) = self.unique_namespace_from_candidates(&candidates) else {
                    return Err(());
                };
                cur = Some(next);
            }
        }
        Ok(())
    }

    fn trace_qualified_step(
        &self,
        fp: &mut WatchedFootprint,
        ns: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> Result<ExactCandidates, ()> {
        let view = &self.lookup.view;
        view.take_fail();
        fp.searched.push(SearchedSlot { ns, name, kind, limit });
        fp.record_inline_set(self.split, self.ast, ns);
        let own = self.split.own(self.lookup, ns, name, kind, limit, true);
        if view.take_fail().is_some() {
            return Err(());
        }
        if !own.raw.is_empty() || !own.new.is_empty() {
            self.record_matched_decls(fp, &own, limit)?;
            return Ok(own);
        }

        fp.directive_scopes.push((ns, limit));
        let mut combined = ExactCandidates::default();
        let mut visited = HashSet::new();
        visited.insert(ns);
        let mut stack = Vec::new();
        self.push_traced_edges(fp, ns, limit, &mut stack)?;
        stack.reverse();
        let mut steps = 0usize;
        while let Some(cur) = stack.pop() {
            steps += 1;
            if steps > CHAIN_BOUND {
                return Err(());
            }
            if !visited.insert(cur) {
                continue;
            }
            fp.searched.push(SearchedSlot { ns: cur, name, kind, limit });
            fp.record_inline_set(self.split, self.ast, cur);
            view.take_fail();
            let cur_own = self.split.own(self.lookup, cur, name, kind, limit, true);
            if view.take_fail().is_some() {
                return Err(());
            }
            if !cur_own.raw.is_empty() || !cur_own.new.is_empty() {
                self.record_matched_decls(fp, &cur_own, limit)?;
                combined.extend(cur_own);
            } else {
                fp.directive_scopes.push((cur, limit));
                let start = stack.len();
                self.push_traced_edges(fp, cur, limit, &mut stack)?;
                stack[start..].reverse();
            }
        }
        Ok(combined)
    }

    fn trace_unqualified_step(
        &self,
        fp: &mut WatchedFootprint,
        scope: NsRef,
        name: DeclName,
        kind: LookupKind,
        limit: LookupLimit,
    ) -> Result<ExactCandidates, ()> {
        let view = &self.lookup.view;
        let mut scopes = Vec::new();
        let mut cur = Some(scope);
        for _ in 0..CHAIN_BOUND {
            let Some(ns) = cur else { break };
            scopes.push(ns);
            cur = self.lookup.parent(ns);
        }
        if cur.is_some() {
            return Err(());
        }

        let mut nominated = vec![Vec::new(); scopes.len()];
        let mut seen = HashSet::new();
        let mut edges_by_scope = vec![Vec::new(); scopes.len()];
        for (index, &ns) in scopes.iter().enumerate() {
            let mut work = Vec::new();
            self.collect_edges_for_scope(ns, limit, &mut work, &mut edges_by_scope[index])?;
            work.reverse();
            let mut steps = 0usize;
            while let Some(target) = work.pop() {
                steps += 1;
                if steps > CHAIN_BOUND {
                    return Err(());
                }
                if !seen.insert(target) {
                    continue;
                }
                let ancestor = scopes[index..]
                    .iter()
                    .position(|&s| self.lookup.encloses(s, target))
                    .ok_or(())?;
                nominated[index + ancestor].push(target);
                let start = work.len();
                self.collect_edges_for_scope(target, limit, &mut work, &mut edges_by_scope[index])?;
                work[start..].reverse();
            }
        }

        let mut winning_candidates = ExactCandidates::default();
        let mut winning_idx = scopes.len().saturating_sub(1);
        for (index, (&ns, targets)) in scopes.iter().zip(&nominated).enumerate() {
            fp.searched.push(SearchedSlot { ns, name, kind, limit });
            fp.directive_scopes.push((ns, limit));
            fp.record_inline_set(self.split, self.ast, ns);
            view.take_fail();
            let mut entries = self.split.own(self.lookup, ns, name, kind, limit, true);
            if view.take_fail().is_some() {
                return Err(());
            }
            for &target in targets {
                fp.searched.push(SearchedSlot { ns: target, name, kind, limit });
                fp.directive_scopes.push((target, limit));
                fp.record_inline_set(self.split, self.ast, target);
                view.take_fail();
                let own = self.split.own(self.lookup, target, name, kind, limit, true);
                if view.take_fail().is_some() {
                    return Err(());
                }
                entries.extend(own);
            }
            if !entries.raw.is_empty() || !entries.new.is_empty() {
                winning_idx = index;
                winning_candidates = entries;
                break;
            }
        }

        for edges in &edges_by_scope[..=winning_idx] {
            for &(dir_id, target) in edges {
                let is_implicit = matches!(
                    dir_id,
                    SplitDirectiveId::Written(d) if self.ast.decls.get(d).has(DeclFlags::IMPLICIT)
                );
                if is_implicit {
                    continue;
                }
                if let SplitDirectiveId::Written(d) = dir_id {
                    fp.enqueue_decl(d);
                }
                if target != NsRef::Real(self.ast.tu) {
                    fp.required_starts.push((target, limit));
                }
            }
        }
        self.record_matched_decls(fp, &winning_candidates, limit)?;
        Ok(winning_candidates)
    }

    fn push_traced_edges(
        &self,
        fp: &mut WatchedFootprint,
        ns: NsRef,
        limit: LookupLimit,
        out: &mut Vec<NsRef>,
    ) -> Result<(), ()> {
        let mut edges = Vec::new();
        self.collect_edges_for_scope(ns, limit, out, &mut edges)?;
        for (dir_id, target) in edges {
            let is_implicit = matches!(
                dir_id,
                SplitDirectiveId::Written(d) if self.ast.decls.get(d).has(DeclFlags::IMPLICIT)
            );
            if is_implicit {
                continue;
            }
            if let SplitDirectiveId::Written(d) = dir_id {
                fp.enqueue_decl(d);
            }
            if target != NsRef::Real(self.ast.tu) {
                fp.required_starts.push((target, limit));
            }
        }
        Ok(())
    }

    fn collect_edges_for_scope(
        &self,
        ns: NsRef,
        limit: LookupLimit,
        out: &mut Vec<NsRef>,
        edges: &mut Vec<(SplitDirectiveId, NsRef)>,
    ) -> Result<(), ()> {
        self.lookup.view.take_fail();
        self.split.edges(self.lookup, ns, limit, |edge| {
            out.push(edge.target);
            edges.push((edge.directive, edge.target));
        });
        if self.lookup.view.take_fail().is_some() {
            return Err(());
        }
        Ok(())
    }

    fn record_matched_decls(
        &self,
        fp: &mut WatchedFootprint,
        candidates: &ExactCandidates,
        limit: LookupLimit,
    ) -> Result<(), ()> {
        for &raw in &candidates.raw {
            match self.ast.decls.get(raw).kind() {
                DeclKind::Namespace => {
                    let ns = NsRef::Real(self.ast.primary_context(raw));
                    if ns != NsRef::Real(self.ast.tu) {
                        fp.required_starts.push((ns, limit));
                    }
                }
                DeclKind::NamespaceAlias => {
                    fp.enqueue_decl(raw);
                    let target = self.lookup.namespace(NsRef::Real(raw)).map_err(|_| ())?;
                    if target != NsRef::Real(self.ast.tu) {
                        fp.required_starts.push((target, limit));
                    }
                }
                _ => {}
            }
        }
        for &ns in &candidates.new {
            fp.required_starts.push((ns, limit));
        }
        Ok(())
    }

    fn unique_namespace_from_candidates(&self, candidates: &ExactCandidates) -> Option<NsRef> {
        let mut resolved: Option<NsRef> = None;
        for &ns in &candidates.new {
            if resolved.is_some_and(|prev| prev != ns) {
                return None;
            }
            resolved = Some(ns);
        }
        for &raw in &candidates.raw {
            let Ok(ns) = self.lookup.namespace(NsRef::Real(raw)) else {
                return None;
            };
            if resolved.is_some_and(|prev| prev != ns) {
                return None;
            }
            resolved = Some(ns);
        }
        resolved
    }

    fn evaluate(&self, fp: &WatchedFootprint) -> SplitOpeningIndependence {
        let mut affected = vec![false; self.unresolved.len()];

        // Check 7: Required namespace starts (evaluated across all unresolved openings
        // together so multi-opening sole-provider cases are caught).
        for &(req_ns, req_limit) in &fp.required_starts {
            self.check_required_start(req_ns, req_limit, &mut affected);
        }

        // Check 8: Inline consistency of every touched inline namespace.
        if self.check_inline_consistency(fp, &mut affected).is_err() {
            return SplitOpeningIndependence::Unknown;
        }

        // Check 9: Out-of-line / enclosing semantic entities whose redeclarations
        // live inside an unresolved opening (moving the opening would re-home or
        // split the watched head's semantic lookup scope).
        self.check_watched_enclosing_entities(fp, &mut affected);

        // Checks 1-6 per unresolved opening (always run so Unknown takes precedence).
        for (idx, info) in self.unresolved.iter().enumerate() {
            match self.check_single_unresolved(info, fp) {
                Ok(true) => affected[idx] = true,
                Ok(false) => {}
                Err(()) => return SplitOpeningIndependence::Unknown,
            }
        }

        let result: Vec<_> = self
            .unresolved
            .iter()
            .zip(affected)
            .filter_map(|(info, is_affected)| is_affected.then_some(info.input))
            .collect();
        if result.is_empty() {
            SplitOpeningIndependence::Independent
        } else {
            SplitOpeningIndependence::Affected(result)
        }
    }

    fn check_required_start(&self, ns: NsRef, limit: LookupLimit, affected: &mut [bool]) {
        if ns == NsRef::Real(self.ast.tu) {
            return;
        }
        let orig = self.split.original(ns);
        let vis = self.lookup.module_visibility();
        let mut has_resolved = false;
        let mut unresolved_hits = Vec::new();
        if self.split.affected_primaries.contains(&orig) || matches!(ns, NsRef::New(_)) {
            if let Some(starts) = self.split.ns_starts.get(&ns) {
                for &start in starts {
                    if !self.start_visible_before(start, limit, vis) {
                        continue;
                    }
                    match start {
                        NsStart::Stub { .. } => has_resolved = true,
                        NsStart::Opening(op) | NsStart::Reopen { opening: op, .. } => {
                            if let Some(indices) = self.opening_to_inputs.get(&op) {
                                unresolved_hits.extend_from_slice(indices);
                            } else {
                                has_resolved = true;
                            }
                        }
                    }
                }
            }
        } else {
            for op in self.ast.redecls_of(orig) {
                if self.ast.module_visible_redecl(op, vis) == Some(op)
                    && self.lookup.view.before_limit(op, limit)
                {
                    if let Some(indices) = self.opening_to_inputs.get(&op) {
                        unresolved_hits.extend_from_slice(indices);
                    } else {
                        has_resolved = true;
                    }
                }
            }
        }
        if !has_resolved {
            for idx in unresolved_hits {
                affected[idx] = true;
            }
        }
    }

    fn has_resolved_start_before(&self, ns: NsRef, limit: LookupLimit) -> bool {
        if ns == NsRef::Real(self.ast.tu) {
            return true;
        }
        let orig = self.split.original(ns);
        let vis = self.lookup.module_visibility();
        if self.split.affected_primaries.contains(&orig) || matches!(ns, NsRef::New(_)) {
            let Some(starts) = self.split.ns_starts.get(&ns) else { return false };
            return starts.iter().copied().any(|start| {
                self.start_visible_before(start, limit, vis)
                    && match start {
                        NsStart::Stub { .. } => true,
                        NsStart::Opening(op) | NsStart::Reopen { opening: op, .. } => {
                            !self.opening_to_inputs.contains_key(&op)
                        }
                    }
            });
        }
        self.ast.redecls_of(orig).any(|op| {
            !self.opening_to_inputs.contains_key(&op)
                && self.ast.module_visible_redecl(op, vis) == Some(op)
                && self.lookup.view.before_limit(op, limit)
        })
    }

    fn start_visible_before(
        &self,
        start: NsStart,
        limit: LookupLimit,
        vis: &ModuleVisibility,
    ) -> bool {
        let op = start.opening_decl();
        if self.ast.module_visible_redecl(op, vis) != Some(op) {
            return false;
        }
        match start {
            NsStart::Opening(d) => self.lookup.view.before_limit(d, limit),
            NsStart::Reopen { at, .. } => {
                self.ast.modules.owner(op).unit == 0
                    && reopen_before_limit(self.sm, self.ast, at, limit)
            }
            NsStart::Stub { at, .. } => reopen_before_limit(self.sm, self.ast, at, limit),
        }
    }

    fn check_inline_consistency(
        &self,
        fp: &WatchedFootprint,
        affected: &mut [bool],
    ) -> Result<(), ()> {
        for &primary in &fp.touched_inline_primaries {
            let canonical_tag = inline_canonical_abi_tag(self.ast, primary).map_err(|_| ())?;
            let all_well_tagged = self.ast.redecls_of(primary).all(|op| {
                self.ast.namespace_def(op).is_some_and(|def| def.inline_kw.is_some())
                    && canonical_tag.is_none_or(|tag| opening_has_abi_tag(self.ast, op, tag))
            });
            if all_well_tagged {
                continue;
            }
            for (idx, info) in self.unresolved.iter().enumerate() {
                if info
                    .subtree_openings
                    .iter()
                    .any(|sub| self.ast.primary_context(sub.decl) == primary)
                {
                    affected[idx] = true;
                }
            }
        }
        Ok(())
    }

    fn check_watched_enclosing_entities(&self, fp: &WatchedFootprint, affected: &mut [bool]) {
        let ast = self.ast;
        let mut mark_entity_redecls = |root_decl: DeclId| {
            for r in ast.redecls_of(root_decl) {
                if let Some(lex_ns) = enclosing_lexical_namespace(ast, r)
                    && let Some(indices) = self.opening_to_inputs.get(&lex_ns)
                {
                    for &idx in indices {
                        affected[idx] = true;
                    }
                }
            }
        };
        for &member in &fp.watched_enclosing_entities {
            mark_entity_redecls(member);
            let entity = ast.described_template(member).unwrap_or(member);
            if entity != member {
                mark_entity_redecls(entity);
            }
            let primary_template = ast
                .spec_info(entity)
                .map(|(_, info)| info.template)
                .or_else(|| ast.partial_spec_info(entity).map(|(_, info)| info.template));
            if let Some(template) = primary_template {
                mark_entity_redecls(template);
            }
        }
    }

    fn check_single_unresolved(
        &self,
        info: &UnresolvedOpeningInfo,
        fp: &WatchedFootprint,
    ) -> Result<bool, ()> {
        if self.check_watched_sites_inside(info, fp)
            || self.check_nominee_overlap(info)?
            || self.check_prospective_chain_collision(info)
            || self.check_openings_against_searched(info, fp)
            || self.check_decls_against_footprint(info, fp)?
        {
            return Ok(true);
        }
        Ok(false)
    }

    fn check_watched_sites_inside(
        &self,
        info: &UnresolvedOpeningInfo,
        fp: &WatchedFootprint,
    ) -> bool {
        let sub_set: HashSet<_> = info.subtree_openings.iter().map(|s| s.decl).collect();
        for &(at, enclosing) in &fp.watched_sites {
            if opening_contains_loc(self.ast, self.sm, info.group_root, at)
                || sub_set.contains(&enclosing)
                || enclosing_lexical_namespace(self.ast, enclosing)
                    .is_some_and(|ns| sub_set.contains(&ns))
            {
                return true;
            }
        }
        false
    }

    fn check_nominee_overlap(&self, info: &UnresolvedOpeningInfo) -> Result<bool, ()> {
        // Check 2: Does `u` open any pair's nominee `N` or any descendant of `N`,
        // or contain a declaration whose semantic owner is `N` (or a descendant of `N`)?
        for sub in &info.subtree_openings {
            let primary = self.ast.primary_context(sub.decl);
            if self.overlaps_any_nominee(primary) {
                return Ok(true);
            }
            // Fail closed on an omitted-inline opening inside the split tree
            // whose semantic parent is not opened inside `u` itself.
            let lex_parent = self.ast.primary_context(lexical_namespace(self.ast, sub.parent));
            let sem_parent = semantic_namespace(self.ast, sub.decl);
            if info.in_split_tree && lex_parent != sem_parent {
                let parent_in_u = info
                    .subtree_openings
                    .iter()
                    .any(|other| self.ast.primary_context(other.decl) == sem_parent);
                if !parent_in_u {
                    return Err(());
                }
            }
        }
        for &anc in &info.root_chain_ancestors {
            let primary = self.ast.primary_context(anc);
            if self.overlaps_any_nominee(primary) {
                return Ok(true);
            }
        }
        for entry in &info.decls {
            let sem = semantic_namespace(self.ast, entry.decl);
            if self.overlaps_any_nominee(sem) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn check_prospective_chain_collision(&self, info: &UnresolvedOpeningInfo) -> bool {
        // Check 3: Prospective moved nominee chains `[R', c_1, ..., c_m]` collision at EndOfTu.
        let mut chain_checks: Vec<(DeclId, DeclName)> =
            vec![(self.ast.tu, DeclName::ident(self.new_root))];
        if info.in_split_tree {
            for entry in &self.pairs {
                for pair in entry.nominee_chain.windows(2) {
                    chain_checks.push((pair[0], self.ast.decls.get(pair[1]).name()));
                }
            }
        }
        for sub in &info.subtree_openings {
            let primary = self.ast.primary_context(sub.decl);
            let name = self.ast.decls.get(sub.decl).name();
            if name.is_empty() {
                continue;
            }
            let parent_primary = self.ast.primary_context(lexical_namespace(self.ast, sub.parent));
            let hosts = visible_host_primaries(self.ast, parent_primary);
            for &(check_parent, check_name) in &chain_checks {
                // Skip `sub` opening the split root itself when checking `(TU, new_root)`:
                // root starts are validated against resolved starts in Check 4 & Check 7.
                if check_parent == self.ast.tu
                    && check_name == DeclName::ident(self.new_root)
                    && primary == self.root
                {
                    continue;
                }
                if name == check_name && hosts.contains(&check_parent) {
                    return true;
                }
            }
        }
        for entry in &info.decls {
            let Some(owner) = direct_semantic_namespace(self.ast, entry.decl) else { continue };
            let name = self.ast.decls.get(entry.decl).name();
            if name.is_empty() {
                continue;
            }
            let hosts = visible_host_primaries(self.ast, owner);
            for &(check_parent, check_name) in &chain_checks {
                if name == check_name && hosts.contains(&check_parent) {
                    return true;
                }
            }
        }
        false
    }

    fn check_openings_against_searched(
        &self,
        info: &UnresolvedOpeningInfo,
        fp: &WatchedFootprint,
    ) -> bool {
        // Every opening `sub` in `u`'s subtree can add/remove `Real(P)` (and, when
        // in the split tree, `Moved(P)`).
        for sub in &info.subtree_openings {
            let primary = self.ast.primary_context(sub.decl);
            let raw_name = self.ast.decls.get(sub.decl).name();
            if raw_name.is_empty() {
                continue;
            }
            let parent_primary = self.ast.primary_context(lexical_namespace(self.ast, sub.parent));
            let hosts = visible_host_primaries(self.ast, parent_primary);
            if self.opening_perturbs_searched(
                primary,
                raw_name,
                sub.namespace_kw,
                &hosts,
                info.in_split_tree,
                fp,
            ) {
                return true;
            }
        }
        // If `u` is nested inside `R`, moving `u` reopens each ancestor in
        // `root_chain_ancestors` on the `Moved` side at `info.group_kw`.
        if info.in_split_tree {
            for &anc in &info.root_chain_ancestors {
                let primary = self.ast.primary_context(anc);
                let Some(def) = self.ast.namespace_def(anc) else { continue };
                let raw_name = self.ast.decls.get(anc).name();
                if raw_name.is_empty() {
                    continue;
                }
                let parent_primary =
                    self.ast.primary_context(lexical_namespace(self.ast, def.parent));
                let hosts = visible_host_primaries(self.ast, parent_primary);
                if self.moved_opening_perturbs_searched(
                    primary,
                    raw_name,
                    info.group_kw,
                    &hosts,
                    fp,
                ) {
                    return true;
                }
            }
        }
        false
    }

    fn opening_perturbs_searched(
        &self,
        primary: DeclId,
        raw_name: DeclName,
        at: Loc,
        hosts: &[DeclId],
        in_split_tree: bool,
        fp: &WatchedFootprint,
    ) -> bool {
        for slot in &fp.searched {
            if !accepts_namespace_kind(slot.kind) || is_after_limit(self.sm, at, slot.limit) {
                continue;
            }
            // Retained side: `Real(primary)` with `raw_name` in `Real(host)`.
            if slot.name == raw_name
                && matches!(slot.ns, NsRef::Real(h) if hosts.contains(&h))
                && !self.has_resolved_start_before(NsRef::Real(primary), slot.limit)
            {
                return true;
            }
        }
        in_split_tree && self.moved_opening_perturbs_searched(primary, raw_name, at, hosts, fp)
    }

    fn moved_opening_perturbs_searched(
        &self,
        primary: DeclId,
        raw_name: DeclName,
        at: Loc,
        hosts: &[DeclId],
        fp: &WatchedFootprint,
    ) -> bool {
        let moved_name =
            if primary == self.root { DeclName::ident(self.new_root) } else { raw_name };
        let moved_ns = self.split.moved_namespace(primary);
        for slot in &fp.searched {
            if !accepts_namespace_kind(slot.kind)
                || slot.name != moved_name
                || is_after_limit(self.sm, at, slot.limit)
            {
                continue;
            }
            let host_matches = match slot.ns {
                NsRef::Real(h) => h == self.ast.tu && hosts.contains(&self.ast.tu),
                NsRef::New(_) => hosts.contains(&self.split.original(slot.ns)),
            };
            if !host_matches {
                continue;
            }
            let already_exists =
                moved_ns.is_some_and(|ns| self.has_resolved_start_before(ns, slot.limit));
            if !already_exists {
                return true;
            }
        }
        false
    }

    fn check_decls_against_footprint(
        &self,
        info: &UnresolvedOpeningInfo,
        fp: &WatchedFootprint,
    ) -> Result<bool, ()> {
        let ast = self.ast;
        let new_root_name = DeclName::ident(self.new_root);

        for entry in &info.decls {
            let d = entry.decl;
            let node = ast.decls.get(d);
            let kind = node.kind();

            // Check 5 & 6: UsingDirective and NamespaceAlias inside `u`.
            if kind == DeclKind::UsingDirective {
                if self.check_unresolved_using_directive(info, entry, new_root_name, fp)? {
                    return Ok(true);
                }
                continue;
            }
            if kind == DeclKind::NamespaceAlias
                && self.check_unresolved_alias_target(d, new_root_name)?
            {
                return Ok(true);
            }

            // Check 4: Any namespace-visible declaration matching a searched slot.
            let Some(owner) = direct_semantic_namespace(ast, d) else { continue };
            let name = node.name();
            if name.is_empty() {
                continue;
            }
            let hosts = visible_host_primaries(ast, owner);
            for slot in &fp.searched {
                if slot.name != name || is_after_limit(self.sm, entry.loc, slot.limit) {
                    continue;
                }
                let ns_matches = if info.in_split_tree {
                    hosts.contains(&self.split.original(slot.ns))
                } else {
                    matches!(slot.ns, NsRef::Real(h) if hosts.contains(&h))
                };
                if !ns_matches {
                    continue;
                }
                let kind_matches = kind == DeclKind::NamespaceAlias
                    || ast.accept_lookup(ast.strip_shadow(d), slot.kind, ast.lang_c);
                if kind_matches {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn check_unresolved_using_directive(
        &self,
        info: &UnresolvedOpeningInfo,
        entry: &UnresolvedDecl,
        new_root_name: DeclName,
        fp: &WatchedFootprint,
    ) -> Result<bool, ()> {
        let ast = self.ast;
        let view = &self.lookup.view;
        let d = entry.decl;
        let target = ast.using_target(d).ok_or(())?;
        let Written::Known { names, global, comps, .. } = view.directive_written(d) else {
            return Err(());
        };
        let target_primary = view.ns_primary(target);

        // 5b: Emptiness / nominee targeting anywhere in TU (including later openings).
        if self.overlaps_any_nominee(target_primary)
            || self.matches_any_nominee_name(names.first())
            || names.contains(&new_root_name)
        {
            return Ok(true);
        }

        // Block-scope using-directives do not add namespace-scope edges.
        let enclosing = ast.decls.lexical_ctx(d).ok_or(())?;
        if !matches!(
            ast.decls.get(enclosing).kind(),
            DeclKind::TranslationUnit | DeclKind::Namespace
        ) {
            return Ok(false);
        }

        // 5a: Directive inside a searched directive scope.
        let host_primary = ast.primary_context(entry.lex_ns);
        let hosts = visible_host_primaries(ast, host_primary);
        let matching_scopes: Vec<_> = fp
            .directive_scopes
            .iter()
            .copied()
            .filter(|&(scope_ns, limit)| {
                let ns_matches = if info.in_split_tree {
                    hosts.contains(&self.split.original(scope_ns))
                } else {
                    matches!(scope_ns, NsRef::Real(h) if hosts.contains(&h))
                };
                ns_matches && !is_after_limit(self.sm, entry.loc, limit)
            })
            .collect();
        if matching_scopes.is_empty() {
            return Ok(false);
        }

        // An unrooted directive or one whose written path touches the split tree
        // or any unresolved opening can dangle or change target when `u` moves/splits.
        let path_stable = global
            && comps.iter().all(|&comp| {
                let p = view.ns_primary(comp);
                !self.split.affected_primaries.contains(&p) && !self.primary_opened_by_unresolved(p)
            });
        if !path_stable {
            return Ok(true);
        }

        // Even for a rooted external directive, walk its full transitive closure
        // to prove it cannot reach `N`, the split tree, any unresolved opening,
        // or any searched name.
        self.external_directive_closure_affects(NsRef::Real(target_primary), fp)
    }

    fn external_directive_closure_affects(
        &self,
        start: NsRef,
        fp: &WatchedFootprint,
    ) -> Result<bool, ()> {
        let view = &self.lookup.view;
        let mut visited = HashSet::new();
        let mut stack = vec![start];
        let mut steps = 0usize;
        while let Some(cur) = stack.pop() {
            steps += 1;
            if steps > CHAIN_BOUND {
                return Err(());
            }
            if !visited.insert(cur) {
                continue;
            }
            let primary = self.split.original(cur);
            if self.overlaps_any_nominee(primary)
                || self.split.affected_primaries.contains(&primary)
                || self.primary_opened_by_unresolved(primary)
            {
                return Ok(true);
            }
            for slot in &fp.searched {
                view.take_fail();
                let own = self.split.own(self.lookup, cur, slot.name, slot.kind, slot.limit, true);
                if view.take_fail().is_some() {
                    return Err(());
                }
                if !own.raw.is_empty() || !own.new.is_empty() {
                    return Ok(true);
                }
            }
            view.take_fail();
            self.split.edges(self.lookup, cur, LookupLimit::EndOfTu, |edge| {
                stack.push(edge.target);
            });
            if view.take_fail().is_some() {
                return Err(());
            }
        }
        Ok(false)
    }

    fn check_unresolved_alias_target(
        &self,
        decl: DeclId,
        new_root_name: DeclName,
    ) -> Result<bool, ()> {
        let view = &self.lookup.view;
        let Written::Known { names, .. } = view.alias_written(decl) else {
            return Err(());
        };
        let target = view.ns_primary(decl);
        Ok(self.overlaps_any_nominee(target)
            || self.matches_any_nominee_name(names.first())
            || names.contains(&new_root_name))
    }

    fn primary_opened_by_unresolved(&self, primary: DeclId) -> bool {
        self.unresolved.iter().any(|info| {
            info.subtree_openings.iter().any(|sub| self.ast.primary_context(sub.decl) == primary)
        })
    }
}

fn validate_unresolved_opening(
    ast: &Ast,
    sm: &SourceManager,
    root: DeclId,
    u: DeclId,
    all_defs: &[NamespaceDef],
) -> Result<UnresolvedOpeningInfo, ()> {
    if (u.index() as usize) >= ast.decls.len() {
        return Err(());
    }
    let node = ast.decls.get(u);
    if node.kind() != DeclKind::Namespace || node.has(DeclFlags::INVALID) {
        return Err(());
    }
    let def = ast.namespace_def(u).ok_or(())?;
    validate_namespace_def_file_backed(ast, sm, def)?;
    let group_root = def.first_decl;
    let group_def =
        if group_root == def.decl { def } else { ast.namespace_def(group_root).ok_or(())? };
    validate_namespace_def_file_backed(ast, sm, group_def)?;

    // Collect every opening in `group_root`'s lexical subtree (including
    // nested-namespace-definition components, inner openings, and openings
    // wrapped in linkage specifications or exports so `validate_namespace_def_file_backed`
    // can fail closed on unsupported wrappers).
    let mut subtree_set = HashSet::new();
    subtree_set.insert(group_root);
    let mut subtree_openings = Vec::new();
    for &cand in all_defs {
        if cand.decl == group_root || subtree_set.contains(&lexical_namespace(ast, cand.parent)) {
            validate_namespace_def_file_backed(ast, sm, cand)?;
            subtree_set.insert(cand.decl);
            subtree_openings.push(cand);
        }
    }
    if !subtree_set.contains(&u) {
        return Err(());
    }

    let in_split_tree = root_namespace_def(ast, group_def, Some(root)).is_some();
    let mut root_chain_ancestors = Vec::new();
    if in_split_tree && ast.primary_context(group_root) != root {
        let mut cur = skip_cxx_linkage(ast, group_def.parent);
        for _ in 0..CHAIN_BOUND {
            let Some(anc) = ast.namespace_def(cur) else { return Err(()) };
            root_chain_ancestors.push(anc.decl);
            if ast.primary_context(anc.decl) == root {
                break;
            }
            cur = skip_cxx_linkage(ast, anc.parent);
        }
    }

    Ok(UnresolvedOpeningInfo {
        input: u,
        group_root,
        group_kw: group_def.namespace_kw,
        in_split_tree,
        subtree_openings,
        root_chain_ancestors,
        decls: Vec::new(),
    })
}

fn validate_namespace_def_file_backed(
    ast: &Ast,
    sm: &SourceManager,
    def: NamespaceDef,
) -> Result<(), ()> {
    let node = ast.decls.get(def.decl);
    if node.has(DeclFlags::INVALID)
        || ast.modules.owner(def.decl).unit != 0
        || ast.modules.is_merged_into_main(def.decl)
        || def.not_spelled
        || !is_file_non_virtual(sm, def.namespace_kw)
        || !is_file_non_virtual(sm, def.lbrace)
        || !def.rbrace.is_some_and(|rb| is_file_non_virtual(sm, rb))
        || def.name.is_some_and(|span| {
            !is_file_non_virtual(sm, span.lo) || !is_file_non_virtual(sm, span.hi)
        })
        || def.inline_kw.is_some_and(|kw| !is_file_non_virtual(sm, kw))
        || decl_file_span(ast, sm, def.decl).is_none()
    {
        return Err(());
    }
    // Reject openings enclosed in `extern "C"` or `export`.
    let group_parent = ast.namespace_def(def.first_decl).map_or(def.parent, |first| first.parent);
    if skip_cxx_linkage(ast, group_parent) != lexical_namespace(ast, group_parent) {
        return Err(());
    }
    Ok(())
}

fn validate_decl_in_unresolved(
    ast: &Ast,
    sm: &SourceManager,
    view: &super::super::super::View<'_, '_>,
    d: DeclId,
    lex_ns: DeclId,
) -> Result<Loc, ()> {
    let kind = ast.decls.get(d).kind();
    match kind {
        DeclKind::UsingDirective => {
            ast.using_target(d).ok_or(())?;
            let ext = ast.decl_extent(d).ok_or(())?;
            if !is_file_non_virtual(sm, ext.name.lo)
                || matches!(view.directive_written(d), Written::Unknown)
            {
                return Err(());
            }
            Ok(ext.name.lo)
        }
        DeclKind::NamespaceAlias => {
            ast.using_target(d).ok_or(())?;
            let ext = ast.decl_extent(d).ok_or(())?;
            if !is_file_non_virtual(sm, ext.name.lo)
                || matches!(view.alias_written(d), Written::Unknown)
            {
                return Err(());
            }
            Ok(ext.name.lo)
        }
        DeclKind::UsingEnum => {
            let target = ast.using_target(d).ok_or(())?;
            if ast.decls.get(target).kind() != DeclKind::Enum {
                return Err(());
            }
            Ok(best_decl_loc(ast, sm, d, lex_ns))
        }
        _ => Ok(best_decl_loc(ast, sm, d, lex_ns)),
    }
}

fn best_decl_loc(ast: &Ast, sm: &SourceManager, d: DeclId, lex_ns: DeclId) -> Loc {
    if let Some((lo, _)) = decl_file_span(ast, sm, d) {
        return lo;
    }
    let raw = sm.expansion_loc(ast.decls.get(d).loc());
    if is_file_non_virtual(sm, raw) {
        return raw;
    }
    ast.namespace_def(lex_ns).map_or(Loc::INVALID, |def| def.namespace_kw)
}

/// Walks `decl` up its semantic ownership chain (skipping friends, lambda
/// closures, linkage specifications, and exports) to the direct member of
/// semantic namespace `semantic`, mirroring `OpeningSplit::ool_projected_scope`.
fn direct_namespace_member_of(ast: &Ast, decl: DeclId, semantic: DeclId) -> Option<DeclId> {
    let mut cur = decl;
    for _ in 0..CHAIN_BOUND {
        if ast.decls.get(cur).kind() == DeclKind::Friend {
            let FriendTarget::Decl(target) = ast.decls.friend_target(cur) else {
                return None;
            };
            cur = target;
            continue;
        }
        let is_lambda = ast.closure_lambda(cur).is_some()
            || ast
                .decls
                .record(ast.first(cur))
                .is_some_and(|rec| rec.defn.contains(DefinitionBits::LAMBDA));
        if is_lambda
            && let Some(owner) = ast.closure_owner(cur)
            && owner != cur
        {
            cur = owner;
            continue;
        }
        let mut parent = ast.decls.get(cur).ctx()?;
        while matches!(ast.decls.get(parent).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            let next = ast.decls.get(parent).ctx()?;
            if next == parent {
                break;
            }
            parent = next;
        }
        if matches!(ast.decls.get(parent).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            && ast.primary_context(parent) == semantic
        {
            return Some(cur);
        }
        if ast.decls.get(parent).kind() == DeclKind::TranslationUnit {
            return None;
        }
        cur = parent;
    }
    None
}

fn enclosing_lexical_namespace(ast: &Ast, d: DeclId) -> Option<DeclId> {
    let mut cur = ast.decls.lexical_ctx(d)?;
    for _ in 0..CHAIN_BOUND {
        match ast.decls.get(cur).kind() {
            DeclKind::Namespace => return Some(cur),
            DeclKind::TranslationUnit => return None,
            _ => {
                let next = ast.decls.lexical_ctx(cur)?;
                if next == cur {
                    return None;
                }
                cur = next;
            }
        }
    }
    None
}

/// Immediate enclosing namespace in which `d` introduces a lookupable name,
/// skipping `extern "C"`/`export`, unscoped enumerations (`[dcl.enum]/10`),
/// and anonymous unions (`[class.union.anon]/1`), and handling block-scope
/// `extern` declarations (`[basic.link]/6`).
fn direct_semantic_namespace(ast: &Ast, d: DeclId) -> Option<DeclId> {
    if ast.is_block_scope_extern(d) {
        return Some(ast.enclosing_namespace_by_ctx(d));
    }
    let kind = ast.decls.get(d).kind();
    let mut cur = ast.decls.get(d).ctx()?;
    for _ in 0..CHAIN_BOUND {
        let cur_kind = ast.decls.get(cur).kind();
        match cur_kind {
            DeclKind::Namespace | DeclKind::TranslationUnit => {
                return Some(ast.primary_context(cur));
            }
            DeclKind::LinkageSpec | DeclKind::Export => {}
            DeclKind::Enum
                if kind == DeclKind::EnumConstant
                    && !ast.decls.enumeration(cur).is_some_and(EnumData::is_scoped) => {}
            _ if kind == DeclKind::IndirectField && ast.is_anonymous_record(cur) => {}
            _ => return None,
        }
        let next = ast.decls.get(cur).ctx()?;
        if next == cur {
            return None;
        }
        cur = next;
    }
    None
}

/// Returns `start` and every enclosing namespace primary into which `start`'s
/// members are directly transparent via `inline` (`[namespace.def.inline]`) or
/// unnamed (`[namespace.unnamed]`) namespaces.
fn visible_host_primaries(ast: &Ast, start: DeclId) -> Vec<DeclId> {
    let mut out = Vec::new();
    let mut cur = ast.primary_context(start);
    for _ in 0..CHAIN_BOUND {
        out.push(cur);
        if cur == ast.tu {
            break;
        }
        let transparent = ast.is_inline_namespace(cur) || ast.decls.get(cur).name().is_empty();
        if !transparent {
            break;
        }
        let parent = semantic_namespace(ast, cur);
        if parent == cur {
            break;
        }
        cur = parent;
    }
    out
}

fn is_namespace_descendant(ast: &Ast, mut cur: DeclId, ancestor: DeclId) -> bool {
    for _ in 0..CHAIN_BOUND {
        if cur == ast.tu {
            return false;
        }
        let parent = semantic_namespace(ast, cur);
        if parent == ancestor {
            return true;
        }
        if parent == cur {
            return false;
        }
        cur = parent;
    }
    false
}

fn accepts_namespace_kind(kind: LookupKind) -> bool {
    matches!(
        kind,
        LookupKind::Namespace | LookupKind::Nested | LookupKind::All | LookupKind::Ordinary
    )
}

fn is_after_limit(sm: &SourceManager, loc: Loc, limit: LookupLimit) -> bool {
    match limit {
        LookupLimit::Site(site) => {
            let site_at = sm.expansion_loc(site.at);
            strictly_after(sm, loc, site_at)
        }
        LookupLimit::EndOfTu | LookupLimit::Decl(_) | LookupLimit::BeforeDeclIndex(_) => false,
    }
}

fn is_file_non_virtual(sm: &SourceManager, loc: Loc) -> bool {
    loc.is_file() && sm.offset_of(loc).is_some_and(|(file, _)| !sm.is_virtual(file))
}
