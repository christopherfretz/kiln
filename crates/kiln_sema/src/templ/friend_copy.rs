//! End-of-TU friend copy-origin settling (spec/ast.md §5.1, §23.4.2; WP-5216).
//!
//! Instead of stamping expressions at every AST-construction site during
//! template substitution, friend instantiation records only:
//! 1. Instantiated-friend roots and arena watermarks (at `friend_decl`,
//!    friend-flagged `push_inst_frame`, and friend function template
//!    specialization signature formation); and
//! 2. Exact `(new_expr, pattern_expr)` pairs at the exit of `Substituter::expr`
//!    while inside a friend context.
//!
//! Once instantiations finish (after `end_of_tu_instantiations`, and at
//! `end_prefix` before PCH snapshots), [`Sema::settle_friend_copies`] walks
//! only expressions reachable from each registered root above its watermark
//! (using a floor-pruned [`DeclReachWalker`]) and populates
//! `ColdExprData::copy_origin` via a total 5-rule resolution order:
//! exact pair -> written counterpart at the same `Loc` -> implicit wrapper
//! operand -> positional child / enclosing parent -> synthesized copy without
//! pattern original.

use std::hash::BuildHasherDefault;

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::expr::ExprKind;
#[cfg(debug_assertions)]
use kiln_ast::ids::RawId;
use kiln_ast::{Ast, DeclId, DeclReachWalker, ExprId};
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

/// One registered instantiated-friend root and the arena watermarks captured
/// before its expressions were built (WP-5216).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FriendCopyRoot {
    pub(crate) root: DeclId,
    pub(crate) pattern: DeclId,
    pub(crate) expr_wm: usize,
    pub(crate) stmt_wm: usize,
    pub(crate) type_wm: usize,
    pub(crate) const_wm: usize,
}

/// Transient per-TU state collected during friend instantiation and drained by
/// [`Sema::settle_friend_copies`] (WP-5216).
#[derive(Default, Debug)]
pub(crate) struct FriendCopyState {
    /// Registered instantiated-friend roots, in registration order.
    pub(crate) roots: Vec<FriendCopyRoot>,
    /// Exact `(new_expr, pattern_expr)` pairs recorded at `Substituter::expr`
    /// exit while inside a friend context.
    pub(crate) pairs: Vec<(ExprId, ExprId)>,
    /// Instantiation-frame stack depths at which a `friend_decl` or friend
    /// specialization signature substitution is active.
    pub(crate) friend_decl_depths: Vec<usize>,
}

impl FriendCopyState {
    pub(crate) fn is_empty(&self) -> bool {
        self.roots.is_empty() && self.pairs.is_empty() && self.friend_decl_depths.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResolvedOrigin {
    /// Matched to a node inside the pattern friend `P` (collapsed to its root
    /// original when written into `ColdExprData::copy_origin`).
    Pattern(ExprId),
    /// Synthesized during friend instantiation with no written pattern
    /// expression (`is_friend_copy == true`, `copy_origin == None`).
    Synthesized,
}

struct PatternIndex {
    /// Every node reached from pattern `P`, mapped to its collapsed root
    /// original (`None` if `P` itself held a synthesized copy).
    roots: FxHashMap<ExprId, Option<ExprId>>,
    /// Non-wrapper nodes of `P` with a valid location, keyed by `Loc` in walk
    /// order.
    by_loc: FxHashMap<Loc, Vec<ExprId>>,
}

impl PatternIndex {
    fn build(ast: &Ast, pat_nodes: &[ExprId]) -> Self {
        let mut roots =
            FxHashMap::with_capacity_and_hasher(pat_nodes.len(), BuildHasherDefault::default());
        let mut by_loc: FxHashMap<Loc, Vec<ExprId>> = FxHashMap::default();
        for &p in pat_nodes {
            let root = if ast.is_friend_copy(p) { ast.copy_origin(p) } else { Some(p) };
            roots.insert(p, root);
            let n = ast.exprs.get(p);
            if n.loc().is_valid() && !is_implicit_wrapper(n.kind()) {
                by_loc.entry(n.loc()).or_default().push(p);
            }
        }
        Self { roots, by_loc }
    }

    #[inline]
    fn contains(&self, e: ExprId) -> bool {
        self.roots.contains_key(&e)
    }

    #[inline]
    fn root_of(&self, e: ExprId) -> Option<ExprId> {
        self.roots.get(&e).copied().unwrap_or(Some(e))
    }
}

#[inline]
fn is_implicit_wrapper(k: ExprKind) -> bool {
    matches!(
        k,
        ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
    )
}

#[inline]
fn is_name_expr(k: ExprKind) -> bool {
    matches!(k, ExprKind::DeclRefExpr | ExprKind::MemberExpr)
}

fn direct_children(ast: &Ast, e: ExprId, out: &mut Vec<ExprId>) {
    out.clear();
    ast.exprs.children_into(e, &ast.lists, out);
    if ast.exprs.get(e).kind() == ExprKind::InitListExpr
        && let Some(syn) = ast.exprs.syntactic_list(e)
    {
        out.push(syn);
    }
}

/// True if `d_r` names the same entity as `d_p`, is an instantiation or
/// specialization of `d_p`, or is the instantiated parameter/local counterpart
/// of `d_p` (same kind, name, and declaration location; WP-5216).
fn decl_compatible(ast: &Ast, d_r: DeclId, d_p: DeclId) -> bool {
    let nr = ast.decls.get(d_r);
    let np = ast.decls.get(d_p);
    if nr.kind() == np.kind() && nr.name() == np.name() && nr.loc() == np.loc() {
        return true;
    }
    let target = ast.first(d_p);
    let target_pat = ast.template_info(target).and_then(|ti| ti.pattern).map(|p| ast.first(p));
    let mut cur = d_r;
    for _ in 0..32 {
        let cf = ast.first(cur);
        if cf == target || target_pat == Some(cf) {
            return true;
        }
        if let Some(p) = ast.instantiated_from(cur) {
            cur = p;
            continue;
        }
        if cf != cur
            && let Some(p) = ast.instantiated_from(cf)
        {
            cur = p;
            continue;
        }
        if let Some((_, info)) = ast.spec_info(cf) {
            let tf = ast.first(info.from);
            if tf == target || target_pat == Some(tf) {
                return true;
            }
            if let Some(ti) = ast.template_info(tf)
                && ti.pattern.is_some_and(|p| ast.first(p) == target)
            {
                return true;
            }
            if tf != cf {
                cur = tf;
                continue;
            }
        }
        break;
    }
    false
}

struct RootResolver<'a> {
    ast: &'a Ast,
    pair_map: &'a FxHashMap<ExprId, ExprId>,
    pat_idx: &'a PatternIndex,
    reached_set: &'a FxHashSet<ExprId>,
    parent_slot: &'a FxHashMap<ExprId, (ExprId, usize)>,
    reached_loc_kind: &'a FxHashMap<(Loc, u32), Vec<ExprId>>,
    reached_loc: &'a FxHashMap<Loc, Vec<ExprId>>,
    memo: FxHashMap<ExprId, ResolvedOrigin>,
    visiting: FxHashSet<ExprId>,
}

impl RootResolver<'_> {
    fn resolve(&mut self, n: ExprId, allow_up: bool) -> Option<ResolvedOrigin> {
        if let Some(&res) = self.memo.get(&n) {
            return Some(res);
        }
        if self.ast.is_friend_copy(n) {
            let res = self
                .ast
                .copy_origin(n)
                .map_or(ResolvedOrigin::Synthesized, ResolvedOrigin::Pattern);
            self.memo.insert(n, res);
            return Some(res);
        }
        if !self.visiting.insert(n) {
            return None;
        }
        let res = self.resolve_inner(n, allow_up);
        self.visiting.remove(&n);
        if let Some(r) = res {
            self.memo.insert(n, r);
            return Some(r);
        }
        if allow_up {
            self.memo.insert(n, ResolvedOrigin::Synthesized);
            return Some(ResolvedOrigin::Synthesized);
        }
        None
    }

    fn resolve_inner(&mut self, n: ExprId, allow_up: bool) -> Option<ResolvedOrigin> {
        // Rule 1: exact pair from `Substituter::expr` exit (filtered to `P`).
        if let Some(&pat_e) = self.pair_map.get(&n)
            && self.pat_idx.contains(pat_e)
        {
            return Some(ResolvedOrigin::Pattern(pat_e));
        }

        let node = *self.ast.exprs.get(n);
        let kind = node.kind();

        // Rule 2: written counterpart in `P` at the same `Loc`.
        if !is_implicit_wrapper(kind)
            && node.loc().is_valid()
            && let Some(winner) = self.match_by_loc(n, kind, node.loc(), allow_up)
        {
            return Some(ResolvedOrigin::Pattern(winner));
        }

        // Rule 3: implicit wrapper inherits its operand's origin.
        if is_implicit_wrapper(kind) {
            let op = self.ast.exprs.operand(n);
            if self.reached_set.contains(&op) {
                if let Some(ResolvedOrigin::Pattern(p)) = self.resolve(op, false) {
                    return Some(ResolvedOrigin::Pattern(p));
                }
            } else if let Some(o) = self.ast.copy_origin(op) {
                return Some(ResolvedOrigin::Pattern(o));
            } else if self.pat_idx.contains(op) {
                return Some(ResolvedOrigin::Pattern(op));
            }
        }

        // Rule 4: positional child of parent's origin (when kinds and arity
        // agree), else the parent's origin.
        if allow_up
            && let Some(&(par, slot)) = self.parent_slot.get(&n)
            && let Some(ResolvedOrigin::Pattern(par_pat)) = self.resolve(par, true)
        {
            if let Some(child_pat) = self.match_parent_slot(n, kind, par, par_pat, slot) {
                return Some(ResolvedOrigin::Pattern(child_pat));
            }
            return Some(ResolvedOrigin::Pattern(par_pat));
        }

        None
    }

    fn match_by_loc(
        &mut self,
        n: ExprId,
        kind: ExprKind,
        loc: Loc,
        allow_up: bool,
    ) -> Option<ExprId> {
        let loc_cands = self.pat_idx.by_loc.get(&loc)?;
        let mut cands: Vec<ExprId> = loc_cands
            .iter()
            .copied()
            .filter(|&p| {
                let pk = self.ast.exprs.get(p).kind();
                !(is_name_expr(kind) && is_name_expr(pk))
                    || decl_compatible(self.ast, self.ast.exprs.decl(n), self.ast.exprs.decl(p))
            })
            .collect();
        if cands.is_empty() {
            return None;
        }
        let same_kind = cands.iter().any(|&p| self.ast.exprs.get(p).kind() == kind);
        if same_kind {
            cands.retain(|&p| self.ast.exprs.get(p).kind() == kind);
        }
        if cands.len() == 1 {
            return Some(cands[0]);
        }
        // Tie-break 1: candidate in the same child slot of the parent's origin.
        if allow_up
            && let Some(&(par, slot)) = self.parent_slot.get(&n)
            && let Some(ResolvedOrigin::Pattern(par_pat)) = self.resolve(par, true)
        {
            let mut pat_kids = Vec::new();
            direct_children(self.ast, par_pat, &mut pat_kids);
            if let Some(&slot_cand) = pat_kids.get(slot)
                && cands.contains(&slot_cand)
            {
                return Some(slot_cand);
            }
        }
        // Tie-break 2: k-th occurrence in walk order when both sides have the
        // same multiplicity.
        let peers = if same_kind {
            self.reached_loc_kind.get(&(loc, kind as u32))
        } else {
            self.reached_loc.get(&loc)
        };
        if let Some(peers) = peers
            && peers.len() == cands.len()
            && let Some(pos) = peers.iter().position(|&x| x == n)
        {
            return Some(cands[pos]);
        }
        Some(cands[0])
    }

    fn match_parent_slot(
        &self,
        n: ExprId,
        kind: ExprKind,
        par: ExprId,
        par_pat: ExprId,
        slot: usize,
    ) -> Option<ExprId> {
        let mut r_kids = Vec::new();
        let mut p_kids = Vec::new();
        direct_children(self.ast, par, &mut r_kids);
        direct_children(self.ast, par_pat, &mut p_kids);
        if r_kids.len() != p_kids.len() {
            return None;
        }
        let cand = *p_kids.get(slot)?;
        let ck = self.ast.exprs.get(cand).kind();
        if ck != kind {
            return None;
        }
        if is_name_expr(kind)
            && !decl_compatible(self.ast, self.ast.exprs.decl(n), self.ast.exprs.decl(cand))
        {
            return None;
        }
        Some(cand)
    }
}

impl Sema<'_, '_> {
    /// Current arena watermarks `(exprs, stmts, types, consts)` for
    /// registering a friend-copy root.
    #[inline]
    pub(crate) fn friend_copy_watermarks(&self) -> (usize, usize, usize, usize) {
        (self.ast.exprs.len(), self.ast.stmts.len(), self.ast.types.len(), self.ast.consts.len())
    }

    /// True when the active substitution belongs to a registered friend
    /// declaration or friend instantiation frame (used at `Substituter::expr`
    /// exit to capture exact `(new, pattern)` pairs).
    #[inline]
    pub(crate) fn in_friend_copy_context(&self) -> bool {
        if let Some(top) = self.inst.stack.frames.last()
            && top.friend_copy_owner.is_some()
        {
            return true;
        }
        self.friend_copy
            .friend_decl_depths
            .last()
            .is_some_and(|&d| self.inst.stack.frames.len() == d)
    }

    /// Registers an instantiated-friend root with its pattern and pre-build
    /// arena watermarks.
    pub(crate) fn note_friend_copy_root(
        &mut self,
        root: DeclId,
        pattern: DeclId,
        (expr_wm, stmt_wm, type_wm, const_wm): (usize, usize, usize, usize),
    ) {
        self.friend_copy.roots.push(FriendCopyRoot {
            root,
            pattern,
            expr_wm,
            stmt_wm,
            type_wm,
            const_wm,
        });
    }

    /// Records an exact `(new_expr, pattern_expr)` pair at `Substituter::expr`
    /// exit.
    #[inline]
    pub(crate) fn note_friend_copy_pair(&mut self, new_expr: ExprId, pat_expr: ExprId) {
        self.friend_copy.pairs.push((new_expr, pat_expr));
    }

    /// True if `decl` is lexically nested inside `ancestor` (walking `ctx()`).
    pub(crate) fn decl_lexically_inside(&self, decl: DeclId, ancestor: DeclId) -> bool {
        let mut cur = self.ast.decls.get(decl).ctx();
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if c == ancestor {
                return true;
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    /// Determines whether pushing an instantiation frame `(kind, entity,
    /// template)` opens a friend-copy root and/or inherits an enclosing friend
    /// copy owner (for nested lambdas and local classes inside a friend).
    pub(crate) fn register_friend_copy_frame(
        &mut self,
        kind: crate::templ::stack::FrameKind,
        entity: DeclId,
        template: DeclId,
        prev_stack_len: usize,
    ) -> Option<DeclId> {
        use crate::templ::stack::FrameKind;
        let entity_dep = self
            .ast
            .decls
            .get(entity)
            .ctx()
            .is_some_and(|c| self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX));
        let registered = if !entity_dep && self.kind_of(entity).is_function() {
            match kind {
                FrameKind::MemberFunction
                | FrameKind::ExceptionSpec
                | FrameKind::DefaultFunctionArg => {
                    if self.kind_of(template).is_function()
                        && self.ast.decls.get(template).misc().friend() != FriendKind::None
                    {
                        let wms = self.friend_copy_watermarks();
                        self.note_friend_copy_root(entity, template, wms);
                        true
                    } else {
                        false
                    }
                }
                FrameKind::FunctionSpec => {
                    let pat_fn = self
                        .ast
                        .template_info(template)
                        .and_then(|ti| ti.pattern)
                        .map(|p| self.ast.definition(p).unwrap_or(p));
                    if pat_fn
                        .is_some_and(|p| self.ast.decls.get(p).misc().friend() != FriendKind::None)
                    {
                        let wms = self.friend_copy_watermarks();
                        self.note_friend_copy_root(entity, template, wms);
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            }
        } else {
            false
        };
        if registered {
            return Some(entity);
        }
        if let Some(parent_owner) = self.inst.stack.frames.last().and_then(|f| f.friend_copy_owner)
            && self.decl_lexically_inside(entity, parent_owner)
        {
            return Some(parent_owner);
        }
        if kind == FrameKind::LambdaSubstitution
            && self.friend_copy.friend_decl_depths.last() == Some(&prev_stack_len)
        {
            return Some(entity);
        }
        None
    }

    /// Settles friend copy-origin provenance for every registered instantiated
    /// friend root into `ColdExprData::copy_origin` (spec/ast.md §5.1, §23.4.2;
    /// WP-5216). Idempotent: clears `self.friend_copy.{roots, pairs}`.
    pub fn settle_friend_copies(&mut self) {
        let raw_roots = std::mem::take(&mut self.friend_copy.roots);
        let raw_pairs = std::mem::take(&mut self.friend_copy.pairs);
        if raw_roots.is_empty() {
            return;
        }

        // Deduplicate roots preserving first registration order (so an outer
        // nested-template friend settles before any inner specialization) while
        // keeping the lowest watermark per root.
        let mut roots: Vec<FriendCopyRoot> = Vec::with_capacity(raw_roots.len());
        let mut root_pos: FxHashMap<DeclId, usize> = FxHashMap::default();
        for r in raw_roots {
            if let Some(&idx) = root_pos.get(&r.root) {
                let slot = &mut roots[idx];
                if r.expr_wm < slot.expr_wm {
                    slot.pattern = r.pattern;
                    slot.expr_wm = r.expr_wm;
                }
                slot.stmt_wm = slot.stmt_wm.min(r.stmt_wm);
                slot.type_wm = slot.type_wm.min(r.type_wm);
                slot.const_wm = slot.const_wm.min(r.const_wm);
            } else {
                root_pos.insert(r.root, roots.len());
                roots.push(r);
            }
        }

        // Innermost exact pair wins (`Substituter::expr` pushes at exit).
        let mut pair_map: FxHashMap<ExprId, ExprId> =
            FxHashMap::with_capacity_and_hasher(raw_pairs.len(), BuildHasherDefault::default());
        for (new_e, pat_e) in raw_pairs {
            pair_map.entry(new_e).or_insert(pat_e);
        }

        // Phase A: walk every instantiated root above the global floor and
        // every unique pattern once, reusing two touched-reset walkers.
        let mut pat_wm_by_decl: FxHashMap<DeclId, usize> =
            FxHashMap::with_capacity_and_hasher(roots.len() * 2, BuildHasherDefault::default());
        for r in &roots {
            pat_wm_by_decl
                .entry(r.root)
                .and_modify(|w| *w = (*w).min(r.expr_wm))
                .or_insert(r.expr_wm);
            if self.ast.decls.get(r.root).kind() == DeclKind::Friend
                && let FriendTarget::Decl(fd) = self.ast.decls.friend_target(r.root)
            {
                pat_wm_by_decl
                    .entry(fd)
                    .and_modify(|w| *w = (*w).min(r.expr_wm))
                    .or_insert(r.expr_wm);
            }
        }
        let (reached_per_root, pat_walks) = self.walk_friend_copy_roots(&roots, &pat_wm_by_decl);

        // Phase B: settle each root in registration order, writing entries
        // strictly on reached nodes above the root's watermark.
        let mut pat_indices: FxHashMap<DeclId, PatternIndex> = FxHashMap::default();
        for (r, reached) in roots.iter().zip(reached_per_root) {
            if reached.is_empty() {
                continue;
            }
            // Build `PatternIndex` lazily in registration order so if `r.pattern`
            // was itself settled earlier in this loop, its collapsed root
            // origins are already visible in `self.ast`.
            let pat_idx = pat_indices.entry(r.pattern).or_insert_with(|| {
                let pat_nodes = pat_walks.get(&r.pattern).map_or(&[][..], Vec::as_slice);
                PatternIndex::build(&self.ast, pat_nodes)
            });
            let writes = resolve_root_copies(&self.ast, &pair_map, pat_idx, &reached);
            for (expr, origin) in writes {
                self.ast.record_copy_origin(expr, origin);
            }
        }
    }

    fn walk_friend_copy_roots(
        &self,
        roots: &[FriendCopyRoot],
        pat_wm_by_decl: &FxHashMap<DeclId, usize>,
    ) -> (Vec<Vec<ExprId>>, FxHashMap<DeclId, Vec<ExprId>>) {
        let mut min_expr = usize::MAX;
        let mut min_stmt = usize::MAX;
        let mut min_type = usize::MAX;
        let mut min_const = usize::MAX;
        for r in roots {
            min_expr = min_expr.min(r.expr_wm);
            min_stmt = min_stmt.min(r.stmt_wm);
            min_type = min_type.min(r.type_wm);
            min_const = min_const.min(r.const_wm);
        }
        let mut inst_walker =
            DeclReachWalker::new(&self.ast, min_expr, min_stmt, min_type, min_const);
        let mut full_walker = DeclReachWalker::new(&self.ast, 0, 0, 0, 0);

        let mut reached_per_root = Vec::with_capacity(roots.len());
        let mut pat_walks: FxHashMap<DeclId, Vec<ExprId>> = FxHashMap::default();
        for r in roots {
            let mut reached: Vec<ExprId> = inst_walker
                .walk(r.root, Some(r.expr_wm))
                .into_iter()
                .filter(|e| e.index() as usize > r.expr_wm)
                .collect();
            #[cfg(debug_assertions)]
            {
                let mut full_reached: Vec<ExprId> = full_walker
                    .walk(r.root, Some(r.expr_wm))
                    .into_iter()
                    .filter(|e| e.index() as usize > r.expr_wm)
                    .collect();
                let mut pruned_sorted = reached.clone();
                pruned_sorted.sort_unstable();
                full_reached.sort_unstable();
                debug_assert_eq!(
                    pruned_sorted,
                    full_reached,
                    "floor-pruned walk diverged from full walk on friend root d{}",
                    r.root.raw()
                );
            }
            // Drop any node already settled (e.g. from a PCH prefix or an
            // earlier overlapping registration).
            reached.retain(|&e| !self.ast.is_friend_copy(e));
            if !reached.is_empty() && !pat_walks.contains_key(&r.pattern) {
                let pat_wm = pat_wm_by_decl.get(&r.pattern).copied();
                pat_walks.insert(r.pattern, full_walker.walk(r.pattern, pat_wm));
            }
            reached_per_root.push(reached);
        }
        (reached_per_root, pat_walks)
    }
}

fn resolve_root_copies(
    ast: &Ast,
    pair_map: &FxHashMap<ExprId, ExprId>,
    pat_idx: &PatternIndex,
    reached: &[ExprId],
) -> Vec<(ExprId, Option<ExprId>)> {
    let reached_set: FxHashSet<ExprId> = reached.iter().copied().collect();
    let mut parent_slot: FxHashMap<ExprId, (ExprId, usize)> = FxHashMap::default();
    let mut reached_loc_kind: FxHashMap<(Loc, u32), Vec<ExprId>> = FxHashMap::default();
    let mut reached_loc: FxHashMap<Loc, Vec<ExprId>> = FxHashMap::default();
    let mut kids = Vec::new();
    for &p in reached {
        let n = ast.exprs.get(p);
        if n.loc().is_valid() && !is_implicit_wrapper(n.kind()) {
            reached_loc_kind.entry((n.loc(), n.kind() as u32)).or_default().push(p);
            reached_loc.entry(n.loc()).or_default().push(p);
        }
        direct_children(ast, p, &mut kids);
        for (slot, &k) in kids.iter().enumerate() {
            if k != p && reached_set.contains(&k) {
                parent_slot.entry(k).or_insert((p, slot));
            }
        }
    }

    let mut resolver = RootResolver {
        ast,
        pair_map,
        pat_idx,
        reached_set: &reached_set,
        parent_slot: &parent_slot,
        reached_loc_kind: &reached_loc_kind,
        reached_loc: &reached_loc,
        memo: FxHashMap::with_capacity_and_hasher(reached.len(), BuildHasherDefault::default()),
        visiting: FxHashSet::default(),
    };

    let mut writes = Vec::with_capacity(reached.len());
    for &n in reached {
        if ast.is_friend_copy(n) {
            continue;
        }
        let origin = match resolver.resolve(n, true) {
            Some(ResolvedOrigin::Pattern(p)) => pat_idx.root_of(p),
            Some(ResolvedOrigin::Synthesized) | None => None,
        };
        writes.push((n, origin));
    }
    writes
}
