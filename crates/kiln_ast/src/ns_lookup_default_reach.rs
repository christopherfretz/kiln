//! Default-argument reachability to call and template-id use sites under a
//! counterfactual namespace view (`[dcl.fct.default]/4`, `[over.match.viable]`,
//! `[temp.param]/14`, `[temp.arg]/4`, `[temp.deduct]/5`; WP-4777, WP-4782).
//!
//! When an edit removes or moves a redeclaration supplying a default function
//! argument or default template argument (or moves a declaration containing a
//! call or template-id), every surviving call and template-id in the
//! translation unit that relies on a default argument must still have a
//! declaration supplying that parameter's default reachable strictly before
//! the use site in the edited unit. Otherwise the view refuses.

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::{NsNamePresence, NsRef, NsViewError, View, semantic_namespace, step};
use crate::Ast;
use crate::decl::{CtorInitKind, DeclKind, DefinitionBits, FnStorage, FriendTarget, ParamData};
use crate::expr::{ExprFlags, ExprKind, GenericControl, OffsetofComponent, OffsetofStep, UnaryOp};
use crate::friend_form::FriendFormKind;
use crate::ids::{
    AnnId, ArgListId, AttrId, DeclId, ExprId, ListId, NnsId, QualType, RawId, StmtId,
    TemplateNameId, TypeId,
};
use crate::names::{DeclName, OverloadedOperator};
use crate::roles::{Role, Words, attr_roles};
use crate::stmt::StmtKind;
use crate::templates::{PatternMemInitArgs, PatternMemInitId, Requirement, SpecKind};
use crate::types::{
    ArgView, BuiltinType, ExcSpec, ExprOperand, FuncProto, Nns, TemplateArg, TemplateName,
    TypeOfOperand, TypeView,
};

/// Bound on template/type/name unwrapping loops.
const UNWRAP_BOUND: usize = 64;

/// Maximum number of argument-subtree expression nodes scanned per resolved
/// call by rule R3 (`V(call)`).
const ARG_SCAN_BOUND: usize = 256;

/// Written default-argument bitmask for a single function or template
/// redeclaration.
struct WrittenMask {
    written: Vec<bool>,
    unknown_pending: bool,
}

impl WrittenMask {
    fn has_any(&self) -> bool {
        self.unknown_pending || self.written.iter().any(|&b| b)
    }
}

/// Removed default-argument parameters accumulated for an entity across
/// `cf.remove`.
#[derive(Default)]
struct RemovedParams {
    params: Vec<bool>,
    unknown_pending: bool,
}

impl RemovedParams {
    fn merge(&mut self, mask: &WrittenMask) {
        self.unknown_pending |= mask.unknown_pending;
        if self.params.len() < mask.written.len() {
            self.params.resize(mask.written.len(), false);
        }
        for (dst, &src) in self.params.iter_mut().zip(&mask.written) {
            *dst |= src;
        }
    }

    fn touches(&self, idx: usize) -> bool {
        self.unknown_pending || self.params.get(idx).copied().unwrap_or(false)
    }
}

/// One surviving redeclaration of an entity that can supply defaults in the
/// edited translation unit.
struct DefaultOcc {
    decl: DeclId,
    anchor: DeclId,
    added: bool,
    written: Vec<bool>,
}

/// Surviving default-argument supply for an entity in the edited unit.
struct EntitySupply {
    occs: Vec<DefaultOcc>,
    unknown_pending: bool,
    touched_by_remove: bool,
    /// Written default mask of the entity's earliest original declaration in
    /// its scope (used only when an unplaced caller moves without touching
    /// the callee entity).
    first_decl_written: Vec<bool>,
}

/// Per-declaration traversal context.
#[derive(Clone, Copy)]
struct UseCtx {
    decl: DeclId,
    anchor: DeclId,
    moved: bool,
    decl_loc: Loc,
}

/// Ordering bucket for moved declarations so `visit_moved_implicit_inst`
/// checks the strictest placement first and memoizes shared specialization
/// closures across moved declarations in linear time.
#[derive(Clone, Copy)]
enum MovedBucket {
    Unplaced,
    PlacedInvalid,
    PlacedValid(Loc),
}

/// Result of checking whether one surviving `DefaultOcc` satisfies a use site.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OccMatch {
    No,
    Global,
    SameAnchor,
}

impl View<'_, '_> {
    /// Verifies that every surviving call and template-id in the translation
    /// unit retains a reachable declaration supplying each default function
    /// argument or default template argument it relies on (WP-4777).
    pub(super) fn check_default_arg_reachability(&self) {
        if self.cf.remove.is_empty() && self.cf.add.is_empty() {
            return;
        }
        let mut checker = DefaultReach::new(self);
        checker.run();
    }
}

struct DefaultReach<'v, 'a, 'c> {
    view: &'v View<'a, 'c>,
    ast: &'a Ast,
    removed_fn: FxHashMap<DeclId, RemovedParams>,
    removed_tmpl: FxHashMap<DeclId, RemovedParams>,
    moved_anchors: FxHashSet<DeclId>,
    fn_supplies: FxHashMap<DeclId, EntitySupply>,
    tmpl_supplies: FxHashMap<DeclId, EntitySupply>,
    failed: bool,
    // Per-declaration scratch state to avoid repeated heap allocations.
    seen_exprs: FxHashSet<ExprId>,
    seen_stmts: FxHashSet<StmtId>,
    handled_callees: FxHashSet<ExprId>,
    // Cross-declaration memoization of implicit specializations walked for
    // moved declarations (partitioned by unplaced vs. placed; placed moved
    // declarations are visited in ascending placement order).
    visited_moved_insts_unplaced: FxHashSet<DeclId>,
    visited_moved_insts_placed: FxHashSet<DeclId>,
    newly_visited_moved_insts: Vec<DeclId>,
    used_same_anchor_shortcut: bool,
    expr_stack: Vec<(ExprId, Loc)>,
    stmt_stack: Vec<StmtId>,
    kids: Vec<ExprId>,
}

impl<'v, 'a, 'c> DefaultReach<'v, 'a, 'c> {
    fn new(view: &'v View<'a, 'c>) -> Self {
        Self {
            view,
            ast: view.ast,
            removed_fn: FxHashMap::default(),
            removed_tmpl: FxHashMap::default(),
            moved_anchors: FxHashSet::default(),
            fn_supplies: FxHashMap::default(),
            tmpl_supplies: FxHashMap::default(),
            failed: false,
            seen_exprs: FxHashSet::default(),
            seen_stmts: FxHashSet::default(),
            handled_callees: FxHashSet::default(),
            visited_moved_insts_unplaced: FxHashSet::default(),
            visited_moved_insts_placed: FxHashSet::default(),
            newly_visited_moved_insts: Vec::new(),
            used_same_anchor_shortcut: false,
            expr_stack: Vec::new(),
            stmt_stack: Vec::new(),
            kids: Vec::new(),
        }
    }

    fn refuse(&mut self, blame: DeclId) {
        if !self.failed {
            self.failed = true;
            self.view.refuse(NsViewError::Unanswerable(blame));
        }
    }

    fn moved_bucket(&self, anchor: DeclId) -> MovedBucket {
        let Some(exact) = self.view.exact.as_ref() else {
            return MovedBucket::Unplaced;
        };
        let Some(p) = exact.placement(anchor) else {
            return MovedBucket::Unplaced;
        };
        if !p.is_valid() || exact.sm.entry_bounds(p).is_none() {
            MovedBucket::PlacedInvalid
        } else {
            MovedBucket::PlacedValid(p)
        }
    }

    fn run(&mut self) {
        self.collect_edits();
        if self.removed_fn.is_empty()
            && self.removed_tmpl.is_empty()
            && self.moved_anchors.is_empty()
        {
            return;
        }
        let tu_scan = !self.removed_fn.is_empty() || !self.removed_tmpl.is_empty();
        let mut moved_decls: Vec<(UseCtx, MovedBucket)> = Vec::new();
        for d in self.ast.decls.ids() {
            if self.failed {
                return;
            }
            let kind = self.ast.decls.get(d).kind();
            if matches!(
                kind,
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::NamespaceAlias
                    | DeclKind::UsingDirective
                    | DeclKind::UsingShadow
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
                    | DeclKind::Empty
            ) {
                continue;
            }
            let anchor = self.syntactic_anchor(d);
            let moved = self.moved_anchors.contains(&anchor);
            if self.view.in_remove(anchor) && !moved {
                continue;
            }
            if !tu_scan && !moved {
                continue;
            }
            let ctx = UseCtx { decl: d, anchor, moved, decl_loc: self.ast.decls.get(d).loc() };
            if moved {
                moved_decls.push((ctx, self.moved_bucket(anchor)));
            } else {
                self.visit_decl(ctx);
            }
        }
        if self.failed || moved_decls.is_empty() {
            return;
        }
        if moved_decls.len() > 1 {
            let sm = self.view.exact.as_ref().map(|e| e.sm);
            moved_decls.sort_by(|&(a_ctx, a_b), &(b_ctx, b_b)| {
                let ord = match (a_b, b_b) {
                    (MovedBucket::Unplaced, MovedBucket::Unplaced)
                    | (MovedBucket::PlacedInvalid, MovedBucket::PlacedInvalid) => {
                        std::cmp::Ordering::Equal
                    }
                    (MovedBucket::Unplaced, _) => std::cmp::Ordering::Less,
                    (_, MovedBucket::Unplaced) => std::cmp::Ordering::Greater,
                    (MovedBucket::PlacedInvalid, _) => std::cmp::Ordering::Less,
                    (_, MovedBucket::PlacedInvalid) => std::cmp::Ordering::Greater,
                    (MovedBucket::PlacedValid(pa), MovedBucket::PlacedValid(pb)) => {
                        if pa == pb {
                            std::cmp::Ordering::Equal
                        } else if let Some(sm) = sm {
                            if crate::exact_map::is_before_in_tu(sm, pa, pb) {
                                std::cmp::Ordering::Less
                            } else if crate::exact_map::is_before_in_tu(sm, pb, pa) {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    }
                };
                ord.then_with(|| a_ctx.decl.index().cmp(&b_ctx.decl.index()))
            });
        }
        for (ctx, _) in moved_decls {
            if self.failed {
                return;
            }
            self.visit_decl(ctx);
        }
    }

    fn collect_edits(&mut self) {
        for &(_, d) in self.view.cf.remove {
            if self.view.is_holding(d) || self.view.using_of(d).is_some() {
                continue;
            }
            self.collect_removed_decl(d, 0);
        }
        for &(_, a) in self.view.cf.add {
            if self.view.is_holding(a) || self.view.using_of(a).is_some() {
                continue;
            }
            self.moved_anchors.insert(self.syntactic_anchor(a));
        }
    }

    fn collect_removed_decl(&mut self, d: DeclId, depth: usize) {
        if depth > UNWRAP_BOUND {
            return;
        }
        step(1);
        let ast = self.ast;
        match ast.decls.get(d).kind() {
            DeclKind::Function
            | DeclKind::FunctionTemplate
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor => {
                if ast.spec_info(d).is_some_and(|(_, s)| s.kind != SpecKind::ExplicitSpecialization)
                {
                    return;
                }
                let ent = ast.first(d);
                if let Some(mask) = written_fn_defaults_any(ast, ent, d)
                    && mask.has_any()
                {
                    self.removed_fn.entry(ent).or_default().merge(&mask);
                }
                if ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && let Some(mask) = written_tmpl_defaults(ast, d)
                    && mask.has_any()
                {
                    self.removed_tmpl.entry(ent).or_default().merge(&mask);
                }
            }
            DeclKind::ClassTemplate => {
                let ent = ast.first(d);
                if let Some(mask) = written_tmpl_defaults(ast, d)
                    && mask.has_any()
                {
                    self.removed_tmpl.entry(ent).or_default().merge(&mask);
                }
                if let Some(pat) = ast.template_info(d).and_then(|i| i.pattern) {
                    self.collect_removed_members(pat, depth + 1);
                }
            }
            DeclKind::VarTemplate | DeclKind::TypeAliasTemplate => {
                let ent = ast.first(d);
                if let Some(mask) = written_tmpl_defaults(ast, d)
                    && mask.has_any()
                {
                    self.removed_tmpl.entry(ent).or_default().merge(&mask);
                }
            }
            DeclKind::CXXRecord | DeclKind::LinkageSpec | DeclKind::Export => {
                self.collect_removed_members(d, depth + 1);
            }
            DeclKind::Friend => {
                if let FriendTarget::Decl(target) = ast.decls.friend_target(d) {
                    self.collect_removed_decl(target, depth + 1);
                }
            }
            _ => {}
        }
    }

    fn collect_removed_members(&mut self, scope: DeclId, depth: usize) {
        let members: Vec<DeclId> = self.ast.decls.members(scope).collect();
        for m in members {
            self.collect_removed_decl(m, depth);
        }
    }

    /// The namespace-level declaration written in source that `d` belongs to,
    /// unwrapping template patterns, implicit instantiations, and instantiated
    /// members back to the source declaration that moves or is removed as a
    /// unit.
    fn syntactic_anchor(&self, mut d: DeclId) -> DeclId {
        let ast = self.ast;
        for _ in 0..8 {
            if let Some(t) = ast.described_template(d) {
                d = t;
                continue;
            }
            if let Some((_, spec)) = ast.spec_info(d)
                && !matches!(
                    spec.kind,
                    SpecKind::ExplicitSpecialization
                        | SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                )
            {
                d = spec.from;
                continue;
            }
            if let Some(pat) = ast.instantiated_from(d) {
                d = pat;
                continue;
            }
            let a = self.view.anchor(d);
            if a != d {
                d = a;
                continue;
            }
            break;
        }
        self.view.anchor(d)
    }

    fn is_class_member(&self, ent: DeclId) -> bool {
        self.ast.decls.get(ent).ctx().is_some_and(|c| {
            matches!(
                self.ast.decls.get(c).kind(),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        })
    }

    fn is_valid_member_dest(&self, ent: DeclId, r: DeclId, r_anchor: DeclId, t: NsRef) -> bool {
        if r_anchor == r {
            let own_home = self.view.norm(NsRef::Real(self.view.member_home(r)));
            let owner_moved_same = self.ast.decls.get(ent).ctx().is_some_and(|c| {
                let ca = self.syntactic_anchor(c);
                self.view.add_namespaces_of(ca).iter().any(|&ct| self.view.norm(ct) == t)
            });
            t == own_home || owner_moved_same
        } else {
            true
        }
    }

    fn build_entity_supply(&self, ent: DeclId, is_tmpl: bool) -> EntitySupply {
        let ast = self.ast;
        let is_member = self.is_class_member(ent);
        let home = self.view.norm(NsRef::Real(semantic_namespace(ast, ent)));

        let mut any_kept_in_home = false;
        let mut kept_occs: Vec<DefaultOcc> = Vec::new();
        let mut added_by_ns: FxHashMap<NsRef, Vec<DefaultOcc>> = FxHashMap::default();
        let mut added_any_ns: FxHashSet<NsRef> = FxHashSet::default();
        let mut added_member_occs: Vec<DefaultOcc> = Vec::new();
        let mut unknown_pending = false;
        let mut touched_by_remove = false;
        let mut earliest_decl: Option<(u32, Vec<bool>)> = None;

        for r in ast.redecls_of(ent) {
            step(1);
            if ast.decls.get(r).misc().local_extern()
                || ast.spec_info(r).is_some_and(|(_, s)| s.kind != SpecKind::ExplicitSpecialization)
                || (!is_member && self.view.norm(NsRef::Real(semantic_namespace(ast, r))) != home)
            {
                continue;
            }
            let mask = if is_tmpl {
                written_tmpl_defaults(ast, r)
            } else {
                written_fn_defaults_any(ast, ent, r)
            };
            let Some(mask) = mask else { continue };
            if earliest_decl.as_ref().is_none_or(|(idx, _)| r.index() < *idx) {
                earliest_decl = Some((r.index(), mask.written.clone()));
            }
            let r_anchor = self.syntactic_anchor(r);
            let removed = self.view.in_remove(r) || self.view.in_remove(r_anchor);
            touched_by_remove |= removed;
            if !removed {
                any_kept_in_home = true;
                unknown_pending |= mask.unknown_pending;
                if mask.has_any() {
                    kept_occs.push(DefaultOcc {
                        decl: r,
                        anchor: r_anchor,
                        added: false,
                        written: mask.written.clone(),
                    });
                }
            }
            for &raw_t in self.view.add_namespaces_of(r_anchor) {
                let t = self.view.norm(raw_t);
                added_any_ns.insert(t);
                if is_member {
                    if self.is_valid_member_dest(ent, r, r_anchor, t) {
                        unknown_pending |= mask.unknown_pending;
                        if mask.has_any() {
                            added_member_occs.push(DefaultOcc {
                                decl: r,
                                anchor: r_anchor,
                                added: true,
                                written: mask.written.clone(),
                            });
                        }
                    }
                } else {
                    unknown_pending |= mask.unknown_pending;
                    if mask.has_any() {
                        added_by_ns.entry(t).or_default().push(DefaultOcc {
                            decl: r,
                            anchor: r_anchor,
                            added: true,
                            written: mask.written.clone(),
                        });
                    }
                }
            }
        }

        let occs = if is_member {
            let mut v = kept_occs;
            v.extend(added_member_occs);
            v
        } else if any_kept_in_home {
            let mut v = kept_occs;
            if let Some(added) = added_by_ns.remove(&home) {
                v.extend(added);
            }
            v
        } else if added_any_ns.len() == 1 {
            let dest = *added_any_ns.iter().next().unwrap();
            added_by_ns.remove(&dest).unwrap_or_default()
        } else {
            Vec::new()
        };

        EntitySupply {
            occs,
            unknown_pending,
            touched_by_remove,
            first_decl_written: earliest_decl.map(|(_, w)| w).unwrap_or_default(),
        }
    }

    fn occ_satisfies_use(
        &self,
        occ: &DefaultOcc,
        supply: &EntitySupply,
        param_idx: usize,
        ctx: UseCtx,
        use_loc: Loc,
    ) -> OccMatch {
        if !occ.written.get(param_idx).copied().unwrap_or(false) {
            return OccMatch::No;
        }
        // Same syntactic declaration anchor (e.g. recursive call inside the
        // function, or member/friend inside the same class): relative order
        // is preserved unless the inner decl was separately removed.
        let same_anchor =
            occ.anchor == ctx.anchor && (occ.decl == occ.anchor || !self.view.in_remove(occ.decl));
        let global_ok = self.occ_satisfies_use_globally(occ, supply, param_idx, ctx, use_loc);
        if global_ok {
            OccMatch::Global
        } else if same_anchor {
            OccMatch::SameAnchor
        } else {
            OccMatch::No
        }
    }

    fn occ_satisfies_use_globally(
        &self,
        occ: &DefaultOcc,
        supply: &EntitySupply,
        param_idx: usize,
        ctx: UseCtx,
        use_loc: Loc,
    ) -> bool {
        // Imported module declaration is always visible before any TU-local use.
        if !occ.added && self.ast.modules.owner(occ.decl).unit != 0 {
            return true;
        }
        if self.view.layout || self.view.rename_layout.is_some() {
            return false;
        }
        let Some(exact) = self.view.exact.as_ref() else {
            // No SourceManager available: only trust untouched same-TU decls
            // that precede the use declaration in parse order.
            return !occ.added && !ctx.moved && occ.decl.index() < ctx.decl.index();
        };
        let sm = exact.sm;

        let occ_loc = if occ.added {
            let Some(p) = exact.placement(occ.anchor) else { return false };
            p
        } else {
            self.ast.decls.get(occ.decl).loc()
        };

        let eff_use_loc = if ctx.moved {
            if let Some(p) = exact.placement(ctx.anchor) {
                p
            } else {
                // Unplaced move of caller: safe only if the callee/template
                // entity was not removed and its earliest declaration already
                // supplies this parameter's default (so any placement where
                // the entity is visible already sees the default).
                return !supply.touched_by_remove
                    && supply.first_decl_written.get(param_idx).copied().unwrap_or(false);
            }
        } else {
            use_loc
        };

        if !occ_loc.is_valid()
            || !eff_use_loc.is_valid()
            || sm.entry_bounds(occ_loc).is_none()
            || sm.entry_bounds(eff_use_loc).is_none()
        {
            return false;
        }

        if crate::exact_map::is_before_in_tu(sm, occ_loc, eff_use_loc) {
            return true;
        }
        // Two untouched declarations inside the exact same macro expansion
        // preserve their original parse order.
        if !occ.added
            && !ctx.moved
            && sm.expansion_loc(occ_loc) == sm.expansion_loc(eff_use_loc)
            && occ.decl.index() < ctx.decl.index()
        {
            return true;
        }
        false
    }

    fn require_param_reachable(
        &mut self,
        ent: DeclId,
        param_idx: usize,
        is_tmpl: bool,
        ctx: UseCtx,
        use_loc: Loc,
    ) {
        if self.failed {
            return;
        }
        if is_tmpl {
            if !self.tmpl_supplies.contains_key(&ent) {
                let s = self.build_entity_supply(ent, true);
                self.tmpl_supplies.insert(ent, s);
            }
        } else if !self.fn_supplies.contains_key(&ent) {
            let s = self.build_entity_supply(ent, false);
            self.fn_supplies.insert(ent, s);
        }
        let supply = if is_tmpl { &self.tmpl_supplies[&ent] } else { &self.fn_supplies[&ent] };
        let mut any_global = false;
        let mut any_same_anchor = false;
        if !supply.unknown_pending {
            for occ in &supply.occs {
                match self.occ_satisfies_use(occ, supply, param_idx, ctx, use_loc) {
                    OccMatch::Global => {
                        any_global = true;
                        break;
                    }
                    OccMatch::SameAnchor => any_same_anchor = true,
                    OccMatch::No => {}
                }
            }
        }
        if !any_global && !any_same_anchor {
            self.refuse(ent);
        } else if !any_global && any_same_anchor {
            self.used_same_anchor_shortcut = true;
        }
    }

    fn check_fn_default_use(&mut self, param: DeclId, ctx: UseCtx, use_loc: Loc) {
        if self.failed {
            return;
        }
        let ast = self.ast;
        let Some(callee_fn) = ast.decls.get(param).ctx() else { return };

        // A local `extern` declaration inside the same enclosing function
        // anchor moves together with the call site.
        if ast.decls.get(callee_fn).misc().local_extern()
            && self.syntactic_anchor(callee_fn) == ctx.anchor
        {
            return;
        }

        let Some(fd) = ast.decls.function(callee_fn) else { return };
        let inst_params: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
        let Some(inst_idx) = inst_params.iter().position(|&p| p == param) else { return };

        let ent = primary_fn_entity(ast, callee_fn);
        let check_all = ctx.moved;
        if !check_all && !self.removed_fn.contains_key(&ent) {
            return;
        }

        let Some(pat_decl) = fn_decl_of_any(ast, ent) else { return };
        let Some(pat_data) = ast.decls.function(pat_decl) else { return };
        let pat_params: Vec<DeclId> = ast.lists.iter::<DeclId>(pat_data.params).collect();

        // Map instantiated parameter index back to pattern parameter index
        // when the pattern contains parameter packs.
        let pack_positions: Vec<usize> = pat_params
            .iter()
            .enumerate()
            .filter_map(|(idx, &p)| {
                ast.decls.param(p).is_some_and(|pd| pd.flags & ParamData::PACK != 0).then_some(idx)
            })
            .collect();

        let pat_indices: Vec<usize> = if pack_positions.is_empty() {
            vec![inst_idx]
        } else if pack_positions.len() == 1 {
            let pk = pack_positions[0];
            let tail = pat_params.len() - 1 - pk;
            if inst_idx < pk {
                vec![inst_idx]
            } else if inst_params.len() >= tail && inst_idx >= inst_params.len() - tail {
                vec![pat_params.len() - (inst_params.len() - inst_idx)]
            } else {
                // Parameter was expanded from the pack itself (packs have no default args).
                return;
            }
        } else {
            // Multiple packs: conservatively check all defaulted params of `ent`.
            (0..pat_params.len()).collect()
        };

        for idx in pat_indices {
            let should_check =
                check_all || self.removed_fn.get(&ent).is_some_and(|r| r.touches(idx));
            if should_check {
                self.require_param_reachable(ent, idx, false, ctx, use_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    fn check_template_id_args(
        &mut self,
        ent: DeclId,
        explicit_args: Option<ArgListId>,
        deduced_params: Option<&FxHashSet<(u16, u16)>>,
        ctx: UseCtx,
        use_loc: Loc,
    ) {
        if self.failed {
            return;
        }
        let check_all = ctx.moved;
        if !check_all && !self.removed_tmpl.contains_key(&ent) {
            return;
        }
        let ast = self.ast;
        let Some(info) = ast.template_info(ent) else { return };
        let pl = ast.templates.param_list(info.params);
        let depth = pl.depth;
        let params: Vec<DeclId> = ast.lists.iter::<DeclId>(pl.params).collect();

        // R1 ([temp.arg.explicit]/3-4, [temp.param]/14): parameter `j` is
        // explicitly specified iff `j < min(n_explicit, first_pack_index)`.
        let first_pack_index = params
            .iter()
            .position(|&p| ast.template_parm(p).is_some_and(|tp| tp.pack))
            .unwrap_or(params.len());
        let explicit_limit = count_leading_explicit_args(ast, explicit_args).min(first_pack_index);

        for (j, &p) in params.iter().enumerate() {
            if j < explicit_limit {
                continue;
            }
            if ast.template_parm(p).is_some_and(|tp| tp.pack) {
                continue;
            }
            if let Some(deduced) = deduced_params
                && deduced.contains(&(depth, j as u16))
            {
                continue;
            }
            let should_check = if check_all {
                // When the caller moved, only check parameters that actually
                // have a default somewhere in the entity's redeclarations.
                self.entity_has_tmpl_default_at(ent, j)
            } else {
                self.removed_tmpl.get(&ent).is_some_and(|r| r.touches(j))
            };
            if should_check {
                self.require_param_reachable(ent, j, true, ctx, use_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    /// Rules R (R1–R4) for a resolved function-template call, constructor-template
    /// call, or CTAD class-template deduction: a non-pack, non-explicit parameter
    /// counts as deduced iff both proof O (`proof_o`) and proof V (`proof_v`) hold.
    fn check_resolved_template_call(
        &mut self,
        ent: DeclId,
        spec_args: ArgListId,
        explicit_args: Option<ArgListId>,
        call_args: &[ExprId],
        ctx: UseCtx,
        use_loc: Loc,
    ) {
        if self.failed || (!ctx.moved && !self.removed_tmpl.contains_key(&ent)) {
            return;
        }
        let ast = self.ast;
        let Some(info) = ast.template_info(ent) else { return };
        let pl = ast.templates.param_list(info.params);
        let depth = pl.depth;
        let params: Vec<DeclId> = ast.lists.iter::<DeclId>(pl.params).collect();

        // R1: parameter `j` is explicit iff `j < min(n_explicit, first_pack_index)`.
        let first_pack_index = params
            .iter()
            .position(|&p| ast.template_parm(p).is_some_and(|tp| tp.pack))
            .unwrap_or(params.len());
        let explicit_limit = count_leading_explicit_args(ast, explicit_args).min(first_pack_index);

        let canon_args = ast.types.args(ast.types.canonical_args(spec_args));
        let args_match = canon_args.len() == params.len();
        let mut v_ok: Option<bool> = None;

        for (j, &p) in params.iter().enumerate() {
            if j < explicit_limit {
                continue;
            }
            if ast.template_parm(p).is_some_and(|tp| tp.pack) {
                continue;
            }
            let should_check = if ctx.moved {
                self.entity_has_tmpl_default_at(ent, j)
            } else {
                self.removed_tmpl.get(&ent).is_some_and(|r| r.touches(j))
            };
            if !should_check {
                continue;
            }
            // R4: when the use moves, an unstable function-name use in the
            // arguments can either gain an overload (turning a deduced call
            // into a defaulted one) or lose one (turning a defaulted call into
            // a deduced one), so `!V && ctx.moved` always refuses regardless of
            // whether O holds.
            if ctx.moved {
                let v = *v_ok.get_or_insert_with(|| self.proof_v(call_args));
                if !v {
                    self.refuse(ent);
                    return;
                }
                let o_ok = args_match && proof_o(ast, ent, depth, j, canon_args);
                if !o_ok {
                    self.require_param_reachable(ent, j, true, ctx, use_loc);
                }
            } else {
                // R2 = O(j)
                let o_ok = args_match && proof_o(ast, ent, depth, j, canon_args);
                if o_ok {
                    // R3 = V(call), computed lazily at most once per call.
                    let v = *v_ok.get_or_insert_with(|| self.proof_v(call_args));
                    if !v {
                        self.require_param_reachable(ent, j, true, ctx, use_loc);
                    }
                } else {
                    self.require_param_reachable(ent, j, true, ctx, use_loc);
                }
            }
            if self.failed {
                return;
            }
        }
    }

    /// Rule N: true iff function-name use `e` names a single non-template,
    /// non-instantiated function across the entire unit (so no counterfactual
    /// view can turn it into or out of an overload set). `allow_unresolved` is
    /// true only for rules S.
    fn is_stable_fn_name_use(&self, e: ExprId, allow_unresolved: bool) -> bool {
        let ast = self.ast;
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr => {
                if ast.exprs.decl_ref_extra(e).and_then(|x| x.template_args).is_some()
                    || ast.templates.expr_targs.get(e).is_some()
                {
                    return false;
                }
                let d = ast.exprs.decl(e);
                let first = ast.first(d);
                let node = ast.decls.get(d);
                if !matches!(node.kind(), DeclKind::Function | DeclKind::CXXMethod)
                    || ast.spec_info(d).is_some()
                    || ast.described_template(d).is_some()
                    || ast.instantiated_from(d).is_some()
                    || ast.instantiated_from(first).is_some()
                {
                    return false;
                }
                let name = node.name();
                if name.is_empty() {
                    return false;
                }
                self.view.fn_name_census().get(&name).copied() == Some(NsNamePresence::One(first))
            }
            ExprKind::UnresolvedLookupExpr if allow_unresolved => {
                if ast.templates.expr_targs.get(e).is_some() {
                    return false;
                }
                let cands = ast.unresolved_decls(e);
                if cands.is_empty() {
                    return false;
                }
                let census = self.view.fn_name_census();
                let mut single_ent: Option<DeclId> = None;
                for cand in cands {
                    let c = unwrap_using_shadow(ast, cand);
                    let first = ast.first(c);
                    let node = ast.decls.get(c);
                    if !matches!(node.kind(), DeclKind::Function | DeclKind::CXXMethod)
                        || ast.spec_info(c).is_some()
                        || ast.described_template(c).is_some()
                        || ast.instantiated_from(c).is_some()
                        || ast.instantiated_from(first).is_some()
                    {
                        return false;
                    }
                    let name = node.name();
                    if name.is_empty() {
                        return false;
                    }
                    if census.get(&name).copied() != Some(NsNamePresence::One(first)) {
                        return false;
                    }
                    if let Some(prev) = single_ent
                        && prev != first
                    {
                        return false;
                    }
                    single_ent = Some(first);
                }
                single_ent.is_some()
            }
            _ => false,
        }
    }

    /// Rule R3 (`V(call)`): scans all argument subtrees (at most
    /// [`ARG_SCAN_BOUND`] nodes), exempting each call-like node's unwrapped
    /// callee; succeeds iff every non-exempt function-name use is stable by
    /// rule N.
    fn proof_v(&self, call_args: &[ExprId]) -> bool {
        let ast = self.ast;
        let mut stack: Vec<ExprId> = Vec::with_capacity(call_args.len().min(ARG_SCAN_BOUND));
        stack.extend(call_args.iter().copied().rev());
        let mut exempt: FxHashSet<ExprId> = FxHashSet::default();
        let mut kids: Vec<ExprId> = Vec::new();
        let mut scanned = 0usize;
        while let Some(cur) = stack.pop() {
            scanned += 1;
            if scanned > ARG_SCAN_BOUND {
                return false;
            }
            step(1);
            let kind = ast.exprs.get(cur).kind();
            if matches!(
                kind,
                ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
            ) {
                let raw_callee = if kind == ExprKind::CXXMemberCallExpr {
                    ast.exprs.member_call_callee(cur)
                } else {
                    ast.exprs.callee(cur)
                };
                exempt.insert(unwrap_callee_expr(ast, raw_callee));
            }
            if !exempt.contains(&cur)
                && is_fn_name_use(ast, cur)
                && !self.is_stable_fn_name_use(cur, false)
            {
                return false;
            }
            kids.clear();
            ast.exprs.children_into(cur, &ast.lists, &mut kids);
            for &k in kids.iter().rev() {
                stack.push(k);
            }
        }
        true
    }

    fn entity_has_tmpl_default_at(&self, ent: DeclId, idx: usize) -> bool {
        let ast = self.ast;
        ast.redecls_of(ent).any(|r| {
            ast.template_info(r)
                .and_then(|info| {
                    let pl = ast.templates.param_list(info.params);
                    ast.lists.at::<DeclId>(pl.params, idx)
                })
                .is_some_and(|p| ast.templates.defaults.get(p).is_some())
        })
    }

    fn entity_has_fn_default_at(&self, ent: DeclId, idx: usize) -> bool {
        let ast = self.ast;
        ast.redecls_of(ent).any(|r| {
            fn_decl_of_any(ast, r)
                .and_then(|f| ast.decls.function(f))
                .and_then(|fd| ast.lists.at::<DeclId>(fd.params, idx))
                .and_then(|p| ast.decls.param(p))
                .is_some_and(|pd| {
                    pd.default_arg.is_some() || pd.flags & ParamData::DEFAULT_ARG_PENDING != 0
                })
        })
    }

    /// Rules S: syntactic deduction classification for unresolved dependent
    /// calls only (where arguments are unconverted).
    fn check_unresolved_fn_template_call_args(
        &mut self,
        ent: DeclId,
        explicit_args: Option<ArgListId>,
        call_args: &[ExprId],
        has_pack: bool,
        ctx: UseCtx,
        use_loc: Loc,
    ) {
        if self.failed {
            return;
        }
        if !ctx.moved && !self.removed_tmpl.contains_key(&ent) {
            return;
        }
        let deduced = if has_pack {
            FxHashSet::default()
        } else {
            self.collect_deducible_from_call_args(ent, call_args)
        };
        self.check_template_id_args(ent, explicit_args, Some(&deduced), ctx, use_loc);
    }

    /// Rule R6 (CTAD): classifies class-template parameters using the same
    /// proofs O and V over the resolved constructor's specialization arguments
    /// and initializer arguments; without a resolved construct expression, the
    /// deduced set is empty.
    fn check_ctad_type(
        &mut self,
        name: TemplateNameId,
        init_ctor: Option<(DeclId, ExprId)>,
        ctx: UseCtx,
        use_loc: Loc,
    ) {
        let Some(raw_tmpl) = resolve_template_name(self.ast, name) else { return };
        let ent = primary_template_entity(self.ast, raw_tmpl);
        if self.ast.decls.get(ent).kind() != DeclKind::ClassTemplate {
            return;
        }
        if !ctx.moved && !self.removed_tmpl.contains_key(&ent) {
            return;
        }
        if let Some((ctor, ctor_expr)) = init_ctor
            && let Some(cls) = self.ast.decls.get(ctor).ctx()
            && let Some((_, spec)) = self.ast.spec_info(cls)
            && primary_template_entity(self.ast, spec.template) == ent
        {
            let args: Vec<ExprId> =
                self.ast.lists.iter::<ExprId>(self.ast.exprs.construct_args(ctor_expr)).collect();
            self.check_resolved_template_call(ent, spec.args, None, &args, ctx, use_loc);
        } else {
            self.check_template_id_args(ent, None, None, ctx, use_loc);
        }
    }

    fn reset_per_decl_scratch(&mut self) {
        // Drop oversized scratch tables after walking a large transitive
        // instantiation closure so subsequent small declarations do not pay
        // O(capacity) to zero hashbrown control bytes.
        if self.seen_exprs.capacity() > 256 {
            self.seen_exprs = FxHashSet::default();
        } else {
            self.seen_exprs.clear();
        }
        if self.seen_stmts.capacity() > 256 {
            self.seen_stmts = FxHashSet::default();
        } else {
            self.seen_stmts.clear();
        }
        if self.handled_callees.capacity() > 256 {
            self.handled_callees = FxHashSet::default();
        } else {
            self.handled_callees.clear();
        }
        self.newly_visited_moved_insts.clear();
        self.used_same_anchor_shortcut = false;
        self.expr_stack.clear();
        self.stmt_stack.clear();
    }

    fn visit_decl(&mut self, ctx: UseCtx) {
        self.reset_per_decl_scratch();
        self.visit_decl_inner(ctx);
        // If checking this moved declaration relied on the anchor-specific
        // `occ.anchor == ctx.anchor` shortcut, un-memoize any specializations
        // newly cached during this declaration so later moved declarations
        // with different anchors still check them against their own placement.
        if !self.failed
            && self.used_same_anchor_shortcut
            && !self.newly_visited_moved_insts.is_empty()
        {
            let is_placed =
                self.view.exact.as_ref().and_then(|e| e.placement(ctx.anchor)).is_some();
            let set = if is_placed {
                &mut self.visited_moved_insts_placed
            } else {
                &mut self.visited_moved_insts_unplaced
            };
            for first in self.newly_visited_moved_insts.drain(..) {
                set.remove(&first);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "visits every live declaration slot")]
    fn visit_decl_inner(&mut self, ctx: UseCtx) {
        let ast = self.ast;
        let d = ctx.decl;
        let n = ast.decls.get(d);

        // Walk written types, qualifiers, and template arguments unconditionally
        // so embedded expressions (decltype, array bounds, noexcept, alias/typedef
        // targets, NTTP arguments, template-parameter defaults, locals) are always
        // checked for function-default uses; template-id default checks gate
        // themselves on `ctx.moved || removed_tmpl.contains_key(&ent)`.
        {
            let mut seen_types = FxHashSet::default();

            // Explicit specializations and explicit instantiations writing `<...>`.
            if let Some((_, spec)) = ast.spec_info(d) {
                let ent = primary_template_entity(ast, spec.template);
                if let Some(w) = ast.templates.args_as_written(d) {
                    self.check_spec_written_args(ent, d, w, ctx, ctx.decl_loc, &mut seen_types);
                }
                if d == ast.first(d)
                    && let Some(extra) = ast.templates.spec_written_args_extra(d)
                {
                    for &(loc, w) in extra {
                        self.check_spec_written_args(ent, d, w, ctx, loc, &mut seen_types);
                    }
                }
            }
            if let Some((_, ps)) = ast.partial_spec_info(d) {
                self.visit_args_at(ps.args, ctx, ctx.decl_loc, &mut seen_types);
            }

            // Declaration's written type (for CTAD variables, inspect the
            // resolved constructor so deduced params are distinguished from
            // defaulted params).
            let var_init_ctor =
                ast.decls.var(d).and_then(|v| v.init).and_then(|init| find_init_ctor(ast, init));
            if let Some(&t) = ast.decls.cold.written_decl_type.get(d) {
                self.visit_type_at(t, var_init_ctor, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(t) = n.ty() {
                self.visit_type_at(t, var_init_ctor, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(td) = ast.decls.typedef(d) {
                self.visit_type_at(td.underlying, None, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(&t) = ast.decls.cold.conversion_spec_target.get(d) {
                self.visit_type_at(t, None, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(q) = ast.decl_qualifier(d) {
                self.visit_nns_at(q, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(p) = ast.decls.param(d)
                && let Some(t) = p.original_ty
            {
                self.visit_type_at(t, None, ctx, ctx.decl_loc, &mut seen_types);
            }
            if let Some(en) = ast.decls.enumeration(d)
                && let Some(t) = en.int_type
            {
                self.visit_type_at(t, None, ctx, ctx.decl_loc, &mut seen_types);
            }
            if n.kind() == DeclKind::Friend {
                let ftarget = ast.decls.friend_target(d);
                if let FriendTarget::Type { ty, .. } = ftarget {
                    self.visit_type_at(ty, None, ctx, ctx.decl_loc, &mut seen_types);
                }
                if let Some(row) = ast.decls.friend_form_row(d) {
                    if let Some(q) = row.qualifier {
                        self.visit_nns_at(q, ctx, ctx.decl_loc, &mut seen_types);
                    }
                    if let Some(args) = row.args {
                        self.visit_args_at(args, ctx, ctx.decl_loc, &mut seen_types);
                    }
                    if row.kind == FriendFormKind::Specialization {
                        let floc =
                            if row.name_loc.is_valid() { row.name_loc } else { ctx.decl_loc };
                        self.check_friend_specialization(
                            ftarget, row.entity, row.found, row.args, ctx, floc,
                        );
                    }
                }
            }
            if ast.decls.record(d).is_some() {
                for b in ast.decls.bases(d, &ast.lists) {
                    let loc = if b.loc.is_valid() { b.loc } else { ctx.decl_loc };
                    let mut base_seen = FxHashSet::default();
                    self.visit_type_at(b.ty, None, ctx, loc, &mut base_seen);
                }
            }
            for (loc, nns) in ast.explicit_inst_qualifiers(d) {
                if let Some(q) = nns {
                    let loc = if loc.is_valid() { loc } else { ctx.decl_loc };
                    let mut q_seen = FxHashSet::default();
                    self.visit_nns_at(q, ctx, loc, &mut q_seen);
                }
            }
            for (loc, ty) in ast.explicit_inst_written_types(d) {
                let loc = if loc.is_valid() { loc } else { ctx.decl_loc };
                let mut t_seen = FxHashSet::default();
                self.visit_type_at(ty, None, ctx, loc, &mut t_seen);
            }
            for ci in ast.ctor_inits(d) {
                if matches!(ci.kind, CtorInitKind::Base | CtorInitKind::VirtualBase)
                    && let Some(t) = TypeId::from_raw(ci.target)
                {
                    let init_loc = ast.exprs.get(ci.init).loc();
                    let use_loc = if init_loc.is_valid() { init_loc } else { ctx.decl_loc };
                    let mut c_seen = FxHashSet::default();
                    self.visit_type_at(QualType::new(t, 0), None, ctx, use_loc, &mut c_seen);
                }
            }
            if let Some(pmis) = ast.templates.pattern_mem_inits.get(d) {
                for pmi in &pmis.inits {
                    if let PatternMemInitId::Type { ty, .. } = pmi.id {
                        self.visit_type_at(ty, None, ctx, ctx.decl_loc, &mut seen_types);
                    }
                }
            }
            if let Some(&def) = ast.templates.defaults.get(d) {
                self.visit_arg_at(def, ctx, ctx.decl_loc, &mut seen_types);
            }
        }

        if self.failed {
            return;
        }

        // Seed expressions and statements owned directly by `d`.
        if let Some(&e) = ast.decls.cold.delete_message.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&e) = ast.decls.cold.explicit_expr.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&e) = ast.decls.cold.dtor_delete_this.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&e) = ast.decls.cold.alignment.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&e) = ast.decls.cold.binding_expr.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&e) = ast.decls.cold.compound_literal.get(d) {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(&cs) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(cs) {
                self.push_stmt(s);
            }
        }
        if let Some(&l) = ast.decls.cold.eval_loops.get(d) {
            for e in ast.lists.iter::<ExprId>(l) {
                self.push_expr(e, ctx.decl_loc);
            }
        }
        for ci in ast.ctor_inits(d) {
            self.push_expr(ci.init, ctx.decl_loc);
        }
        if let Some(f) = ast.decls.function(d)
            && let Some(b) = f.body
        {
            self.push_stmt(b);
        }
        if let Some(v) = ast.decls.var(d)
            && let Some(e) = v.init
        {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(p) = ast.decls.param(d)
            && let Some(e) = p.default_arg
            && is_written_param_default(ast, d, e)
        {
            self.push_expr(e, ctx.decl_loc);
        }
        if let Some(f) = ast.decls.field(d) {
            if let Some(e) = f.bit_width {
                self.push_expr(e, ctx.decl_loc);
            }
            if let Some(e) = f.init {
                self.push_expr(e, ctx.decl_loc);
            }
        }
        if let Some(e) = ast.decls.enumerator(d)
            && let Some(init) = e.init
        {
            self.push_expr(init, ctx.decl_loc);
        }
        if let Some(sa) = ast.decls.static_assert(d) {
            self.push_expr(sa.cond, ctx.decl_loc);
            if let Some(m) = sa.message {
                self.push_expr(m, ctx.decl_loc);
            }
        }
        if n.kind() == DeclKind::Friend
            && let Some(row) = ast.decls.friend_form_row(d)
            && let Some(req) = row.requires
        {
            self.push_expr(req, ctx.decl_loc);
        }
        if let Some(info) = ast.template_info(d) {
            if let Some(c) = info.constraint {
                self.push_expr(c, ctx.decl_loc);
            }
            let pl = ast.templates.param_list(info.params);
            if let Some(r) = pl.requires {
                self.push_expr(r, ctx.decl_loc);
            }
        }
        if let Some(parm) = ast.template_parm(d)
            && let Some(c) = parm.constraint
        {
            self.push_expr(c, ctx.decl_loc);
        }
        if let Some((_, ps)) = ast.partial_spec_info(d) {
            let pl = ast.templates.param_list(ps.params);
            if let Some(r) = pl.requires {
                self.push_expr(r, ctx.decl_loc);
            }
        }
        if let Some(&r) = ast.templates.trailing_requires.get(d) {
            self.push_expr(r, ctx.decl_loc);
        }
        if let Some(pmis) = ast.templates.pattern_mem_inits.get(d) {
            for pmi in &pmis.inits {
                match &pmi.init {
                    PatternMemInitArgs::Paren { args, .. } => {
                        for &e in args {
                            self.push_expr(e, ctx.decl_loc);
                        }
                    }
                    PatternMemInitArgs::List(e) => self.push_expr(*e, ctx.decl_loc),
                }
            }
        }
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            self.visit_attr(a, ctx, ctx.decl_loc);
        }
        for a in ast.lists.iter::<AnnId>(ast.annots.of_decl(d)) {
            let ann = *ast.annots.get(a);
            self.push_expr(ann.expr, ctx.decl_loc);
            let mut ann_seen = FxHashSet::default();
            self.visit_type_at(ann.written_type, None, ctx, ctx.decl_loc, &mut ann_seen);
        }

        self.drain(ctx);
    }

    fn check_friend_specialization(
        &mut self,
        target: FriendTarget,
        row_entity: Option<DeclId>,
        row_found: ListId,
        explicit_args: Option<ArgListId>,
        ctx: UseCtx,
        loc: Loc,
    ) {
        if self.failed || (!ctx.moved && self.removed_tmpl.is_empty()) {
            return;
        }
        let ast = self.ast;
        let resolve_ft = |d: DeclId| -> Option<DeclId> {
            if let Some((_, spec)) = ast.spec_info(d) {
                let ent = primary_template_entity(ast, spec.template);
                (ast.decls.get(ent).kind() == DeclKind::FunctionTemplate).then_some(ent)
            } else {
                let ent = primary_template_entity(ast, d);
                (ast.decls.get(ent).kind() == DeclKind::FunctionTemplate).then_some(ent)
            }
        };
        let mut templates: Vec<DeclId> = Vec::new();
        if let FriendTarget::Decl(t) = target
            && let Some(ent) = resolve_ft(t)
        {
            templates.push(ent);
        } else if let Some(e) = row_entity
            && let Some(ent) = resolve_ft(e)
        {
            templates.push(ent);
        } else {
            for cand in ast.lists.iter::<DeclId>(row_found) {
                if let Some(ent) = resolve_ft(cand)
                    && !templates.contains(&ent)
                {
                    templates.push(ent);
                }
            }
        }
        for ent in templates {
            if !ctx.moved && !self.removed_tmpl.contains_key(&ent) {
                continue;
            }
            let deduced = collect_deducible_from_fn_decl(ast, ent);
            self.check_template_id_args(ent, explicit_args, Some(&deduced), ctx, loc);
            if self.failed {
                return;
            }
        }
    }

    fn check_spec_written_args(
        &mut self,
        ent: DeclId,
        _spec_decl: DeclId,
        args: ArgListId,
        ctx: UseCtx,
        loc: Loc,
        seen_types: &mut FxHashSet<TypeId>,
    ) {
        let loc = if loc.is_valid() { loc } else { ctx.decl_loc };
        let kind = self.ast.decls.get(ent).kind();
        match kind {
            DeclKind::ClassTemplate | DeclKind::VarTemplate | DeclKind::TypeAliasTemplate => {
                self.check_template_id_args(ent, Some(args), None, ctx, loc);
            }
            DeclKind::FunctionTemplate => {
                let deduced = collect_deducible_from_fn_decl(self.ast, ent);
                self.check_template_id_args(ent, Some(args), Some(&deduced), ctx, loc);
            }
            _ => {}
        }
        self.visit_args_at(args, ctx, loc, seen_types);
    }

    fn push_expr(&mut self, e: ExprId, parent_loc: Loc) {
        if self.seen_exprs.insert(e) {
            self.expr_stack.push((e, parent_loc));
        }
    }

    fn push_stmt(&mut self, s: StmtId) {
        if self.seen_stmts.insert(s) {
            self.stmt_stack.push(s);
        }
    }

    fn drain(&mut self, ctx: UseCtx) {
        while !self.failed && (!self.expr_stack.is_empty() || !self.stmt_stack.is_empty()) {
            while let Some((e, parent_loc)) = self.expr_stack.pop() {
                self.visit_expr(e, parent_loc, ctx);
                if self.failed {
                    return;
                }
            }
            while let Some(s) = self.stmt_stack.pop() {
                self.visit_stmt(s, ctx);
                if self.failed {
                    return;
                }
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "dispatches expression kinds for default-arg checks")]
    fn visit_expr(&mut self, e: ExprId, parent_loc: Loc, ctx: UseCtx) {
        step(1);
        let ast = self.ast;
        let n = *ast.exprs.get(e);
        let eff_loc = if n.loc().is_valid() { n.loc() } else { parent_loc };
        let check_tmpl = ctx.moved || !self.removed_tmpl.is_empty();

        match n.kind() {
            ExprKind::CXXDefaultArgExpr => {
                let param = ast.exprs.default_arg_param(e);
                self.check_fn_default_use(param, ctx, eff_loc);
                // Do not traverse the parameter's shared default expression
                // here: it is checked at its owning parameter declaration.
                return;
            }
            ExprKind::CXXDefaultInitExpr => {
                // Default member initializers are checked at their field decl.
                return;
            }
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr => {
                self.check_call_expr(e, n.kind(), ctx, eff_loc);
            }
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                self.check_construct_expr(e, ctx, eff_loc);
            }
            ExprKind::CXXNewExpr => {
                self.check_new_expr(e, ctx, eff_loc);
            }
            ExprKind::CXXDeleteExpr => {
                self.check_delete_expr(e, ctx, eff_loc);
            }
            ExprKind::DeclRefExpr | ExprKind::MemberExpr if check_tmpl => {
                if !self.handled_callees.contains(&e) {
                    self.check_standalone_template_ref(e, ctx, eff_loc);
                }
            }
            ExprKind::UnresolvedLookupExpr if check_tmpl => {
                if !self.handled_callees.contains(&e) {
                    self.check_standalone_unresolved_tmpl(e, ctx, eff_loc);
                }
            }
            ExprKind::CXXDependentScopeMemberExpr if check_tmpl => {
                if !self.handled_callees.contains(&e) {
                    self.check_standalone_dependent_member_tmpl(e, ctx, eff_loc);
                }
            }
            ExprKind::DependentScopeDeclRefExpr if check_tmpl => {
                if !self.handled_callees.contains(&e) {
                    self.check_standalone_dependent_scope_tmpl(e, ctx, eff_loc);
                }
            }
            _ => {}
        }
        if self.failed {
            return;
        }

        // Check written types, qualifiers, and explicit template arguments on `e`
        // unconditionally so embedded expressions inside types/template arguments
        // are always walked; template-id checks gate themselves on `removed_tmpl`.
        {
            let mut seen_types = FxHashSet::default();
            if let Some(&t) = ast.exprs.cold.cast_written.get(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&t) = ast.exprs.cold.compound_literal_written.get(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&t) = ast.exprs.cold.dtor_written_type.get(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&t) = ast.exprs.cold.conv_written_type.get(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some((t, _)) = ast.exprs.offsetof_pattern(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some((t, _)) = ast.exprs.cold.offsetof_designator.get(e) {
                self.visit_type_at(*t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&(t, _)) = ast.templates.pseudo_dtor_first.get(e) {
                self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&args) = ast.templates.expr_targs.get(e) {
                self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&q) = ast.templates.expr_nns.get(e) {
                self.visit_nns_at(q, ctx, eff_loc, &mut seen_types);
            }
            if let Some(&args) = ast.exprs.cold.splice_args.get(e) {
                self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
            }

            match n.kind() {
                ExprKind::CStyleCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXReinterpretCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXDynamicCastExpr
                | ExprKind::CXXFunctionalCastExpr => {
                    if ast.exprs.cold.cast_written.get(e).is_none() {
                        self.visit_type_at(n.ty(), None, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::CompoundLiteralExpr => {
                    if ast.exprs.cold.compound_literal_written.get(e).is_none() {
                        self.visit_type_at(n.ty(), None, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::CXXNewExpr => {
                    let nx = ast.exprs.new_extra(e);
                    let loc = if nx.type_loc.is_valid() { nx.type_loc } else { eff_loc };
                    let ctor = nx.init.and_then(|init| find_init_ctor(ast, init));
                    self.visit_type_at(nx.allocated_ty, ctor, ctx, loc, &mut seen_types);
                }
                ExprKind::CXXTemporaryObjectExpr => {
                    let ctor = Some((ast.exprs.constructor(e), e));
                    self.visit_type_at(n.ty(), ctor, ctx, eff_loc, &mut seen_types);
                }
                ExprKind::CXXUnresolvedConstructExpr => {
                    self.visit_type_at(
                        ast.exprs.unresolved_construct_type(e),
                        None,
                        ctx,
                        eff_loc,
                        &mut seen_types,
                    );
                }
                ExprKind::CXXTypeidExpr | ExprKind::UnaryExprOrTypeTraitExpr
                    if n.has(ExprFlags::ARG_IS_TYPE) =>
                {
                    if let Some(q) = QualType::from_raw(n.a()) {
                        self.visit_type_at(q, None, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::VAArgExpr | ExprKind::CXXPseudoDestructorExpr => {
                    if let Some(q) = QualType::from_raw(n.b()) {
                        self.visit_type_at(q, None, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::TypeTraitExpr => {
                    for &raw in ast.lists.get(ListId::new(n.a())) {
                        if let Some(q) = QualType::from_raw(raw) {
                            self.visit_type_at(q, None, ctx, eff_loc, &mut seen_types);
                        }
                    }
                }
                ExprKind::ArrayTypeTraitExpr => {
                    if let Some(q) = QualType::from_raw(n.a()) {
                        self.visit_type_at(q, None, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::GenericSelectionExpr => {
                    if let GenericControl::Type(t, _) = ast.exprs.generic_control(e, &ast.lists) {
                        self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
                    }
                    for assoc in ast.exprs.generic_assocs(e, &ast.lists) {
                        if let Some(t) = assoc.ty {
                            self.visit_type_at(t, None, ctx, eff_loc, &mut seen_types);
                        }
                    }
                }
                ExprKind::ConceptSpecializationExpr => {
                    if let Some(args) = ArgListId::from_raw(n.b()) {
                        self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::DeclRefExpr => {
                    if let Some(x) = ast.exprs.decl_ref_extra(e) {
                        if let Some(q) = x.qualifier {
                            self.visit_nns_at(q, ctx, eff_loc, &mut seen_types);
                        }
                        if let Some(args) = x.template_args {
                            self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
                        }
                    }
                }
                ExprKind::MemberExpr => {
                    if let Some(x) = ast.exprs.cold.member_extra.get(e) {
                        if let Some(q) = x.qualifier {
                            self.visit_nns_at(q, ctx, eff_loc, &mut seen_types);
                        }
                        if let Some(args) = x.template_args {
                            self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
                        }
                    }
                    if let Some(x) = ast.exprs.cold.member_overload.get(e) {
                        if let Some(q) = x.qualifier {
                            self.visit_nns_at(q, ctx, eff_loc, &mut seen_types);
                        }
                        if let Some(args) = x.template_args {
                            self.visit_args_at(args, ctx, eff_loc, &mut seen_types);
                        }
                    }
                }
                ExprKind::DependentScopeDeclRefExpr => {
                    if let Some(q) = NnsId::from_raw(n.a()) {
                        self.visit_nns_at(q, ctx, eff_loc, &mut seen_types);
                    }
                }
                ExprKind::RequiresExpr => {
                    if let Some(rd) = ast.requires_of(e) {
                        for &req in ast.templates.requirements(rd) {
                            if let Requirement::Type(t, rloc) = req {
                                let loc = if rloc.is_valid() { rloc } else { eff_loc };
                                let mut r_seen = FxHashSet::default();
                                self.visit_type_at(t, None, ctx, loc, &mut r_seen);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if self.failed {
            return;
        }

        // Push child expressions and statements.
        self.kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut self.kids);
        for i in 0..self.kids.len() {
            let k = self.kids[i];
            self.push_expr(k, eff_loc);
        }

        match n.kind() {
            ExprKind::PackIndexingExpr => {
                if let Some(a) = ExprId::from_raw(n.a()) {
                    self.push_expr(a, eff_loc);
                }
                if let Some(b) = ExprId::from_raw(n.b()) {
                    self.push_expr(b, eff_loc);
                }
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(src) = ast.exprs.opaque_source(e) {
                    self.push_expr(src, eff_loc);
                }
            }
            ExprKind::CXXRewrittenBinaryOperator => {
                let (_, written) = ast.exprs.rewritten_written(e);
                for w in ast.lists.iter::<ExprId>(written) {
                    self.push_expr(w, eff_loc);
                }
            }
            ExprKind::CoawaitExpr | ExprKind::CoyieldExpr => {
                for item in ast.lists.iter::<ExprId>(ListId::new(n.a())) {
                    self.push_expr(item, eff_loc);
                }
            }
            ExprKind::StmtExpr => {
                self.push_stmt(ast.exprs.stmt_expr_body(e));
            }
            ExprKind::LambdaExpr => {
                let l = ast.exprs.lambda(e);
                if let Some(b) = l.body {
                    self.push_stmt(b);
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(rd) = ast.requires_of(e) {
                    for &req in ast.templates.requirements(rd) {
                        match req {
                            Requirement::Simple(x) | Requirement::Nested(x) => {
                                self.push_expr(x, eff_loc);
                            }
                            Requirement::Compound { expr, constraint, .. } => {
                                self.push_expr(expr, eff_loc);
                                if let Some(c) = constraint {
                                    self.push_expr(c, eff_loc);
                                }
                            }
                            Requirement::Type(_, _) => {}
                        }
                    }
                }
            }
            ExprKind::InitListExpr => {
                if let Some(syn) = ast.exprs.syntactic_list(e) {
                    self.push_expr(syn, eff_loc);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                    && let Some(dim) = extra.dim
                {
                    self.push_expr(dim, eff_loc);
                }
            }
            ExprKind::GenericSelectionExpr => {
                for assoc in ast.exprs.generic_assocs(e, &ast.lists) {
                    self.push_expr(assoc.expr, eff_loc);
                }
            }
            _ => {}
        }

        if let Some((_, comps)) = ast.exprs.offsetof_pattern(e) {
            for comp in comps {
                if let OffsetofComponent::Index { index, .. } = *comp {
                    self.push_expr(index, eff_loc);
                }
            }
        }
        if let Some(steps) = ast.exprs.offsetof_layout(e) {
            for step in steps {
                if let OffsetofStep::Index { index, .. } = *step {
                    self.push_expr(index, eff_loc);
                }
            }
        }
    }

    fn check_using_shadow_defaults(&mut self, callee: ExprId, args: &[ExprId]) {
        let ast = self.ast;
        let Some(found) = ast.exprs.decl_ref_extra(callee).and_then(|x| x.found_decl) else {
            return;
        };
        if ast.decls.get(found).kind() != DeclKind::UsingShadow {
            return;
        }
        let u = ast.shadow_using(found).unwrap_or(found);
        let sa = self.syntactic_anchor(u);
        let sctx = UseCtx {
            decl: u,
            anchor: sa,
            moved: !self.view.add_namespaces_of(sa).is_empty(),
            decl_loc: ast.decls.get(u).loc(),
        };
        for &arg in args {
            if ast.exprs.get(arg).kind() == ExprKind::CXXDefaultArgExpr {
                let param = ast.exprs.default_arg_param(arg);
                self.check_fn_default_use(param, sctx, sctx.decl_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    /// When a moved declaration references or calls an implicit specialization
    /// (`spec`), the specialization's body/members may be instantiated at the
    /// moved declaration's new placement; seed its expressions, statements, and
    /// member types under `ctx` so defaults required during instantiation are
    /// checked against the moved declaration's placement.
    ///
    /// Memoized across moved declarations (partitioned by unplaced vs. placed,
    /// with placed moved declarations visited in ascending TU placement order)
    /// so shared specialization closures are walked once in linear time.
    fn visit_moved_implicit_inst(&mut self, spec: DeclId, ctx: UseCtx) {
        if !ctx.moved || self.failed {
            return;
        }
        let ast = self.ast;
        if !ast.spec_info(spec).is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation) {
            return;
        }
        let first = ast.first(spec);
        let is_placed = self.view.exact.as_ref().and_then(|e| e.placement(ctx.anchor)).is_some();
        let visited = if is_placed {
            &mut self.visited_moved_insts_placed
        } else {
            &mut self.visited_moved_insts_unplaced
        };
        if !visited.insert(first) {
            return;
        }
        self.newly_visited_moved_insts.push(first);
        step(1);
        let def = ast.definition(spec).unwrap_or(spec);
        let dloc = ast.decls.get(def).loc();
        if let Some(f) = ast.decls.function(def)
            && let Some(b) = f.body
        {
            self.push_stmt(b);
        }
        for ci in ast.ctor_inits(def) {
            self.push_expr(ci.init, dloc);
        }
        if let Some(v) = ast.decls.var(def)
            && let Some(e) = v.init
        {
            self.push_expr(e, dloc);
        }
        if ast.decls.record(def).is_some() {
            let mut seen_types = FxHashSet::default();
            for b in ast.decls.bases(def, &ast.lists) {
                self.visit_type_at(b.ty, None, ctx, dloc, &mut seen_types);
            }
            for m in ast.decls.members(def) {
                if self.failed {
                    return;
                }
                step(1);
                let mloc = ast.decls.get(m).loc();
                if let Some(t) = ast.decls.get(m).ty() {
                    self.visit_type_at(t, None, ctx, mloc, &mut seen_types);
                }
                if let Some(td) = ast.decls.typedef(m) {
                    self.visit_type_at(td.underlying, None, ctx, mloc, &mut seen_types);
                }
                if let Some(f) = ast.decls.field(m) {
                    if let Some(e) = f.bit_width {
                        self.push_expr(e, mloc);
                    }
                    if let Some(e) = f.init {
                        self.push_expr(e, mloc);
                    }
                }
                if let Some(v) = ast.decls.var(m)
                    && let Some(e) = v.init
                {
                    self.push_expr(e, mloc);
                }
                if let Some(sa) = ast.decls.static_assert(m) {
                    self.push_expr(sa.cond, mloc);
                }
            }
        }
    }

    fn check_call_expr(&mut self, call: ExprId, kind: ExprKind, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let raw_callee = if kind == ExprKind::CXXMemberCallExpr {
            ast.exprs.member_call_callee(call)
        } else {
            ast.exprs.callee(call)
        };
        let callee = unwrap_callee_expr(ast, raw_callee);
        let callee_kind = ast.exprs.get(callee).kind();
        let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.call_args(call)).collect();
        let has_pack = args.iter().any(|&a| ast.exprs.get(a).kind() == ExprKind::PackExpansionExpr);

        match callee_kind {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                self.check_decl_or_member_call(call, kind, callee, &args, has_pack, ctx, eff_loc);
            }
            ExprKind::UnresolvedLookupExpr => {
                self.handled_callees.insert(callee);
                let explicit = ast.templates.expr_targs.get(callee).copied();
                let cands = ast.unresolved_decls(callee);
                self.check_unresolved_call_candidates(
                    &cands, explicit, &args, has_pack, ctx, eff_loc,
                );
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                self.handled_callees.insert(callee);
                let Some(cls) = dependent_member_concrete_class(ast, callee) else { return };
                let name = ast.dependent_member_name(callee);
                let explicit = ast.templates.expr_targs.get(callee).copied();
                let mut cands = Vec::new();
                collect_class_members_named(ast, cls, name, &mut cands);
                self.check_unresolved_call_candidates(
                    &cands, explicit, &args, has_pack, ctx, eff_loc,
                );
            }
            ExprKind::DependentScopeDeclRefExpr => {
                self.handled_callees.insert(callee);
                let Some(nns) = NnsId::from_raw(ast.exprs.get(callee).a()) else { return };
                let Some(cls) = resolve_concrete_class_of_nns(ast, nns) else { return };
                let name = ast.dependent_scope_ref_name(callee);
                let explicit = ast.templates.expr_targs.get(callee).copied();
                let mut cands = Vec::new();
                collect_class_members_named(ast, cls, name, &mut cands);
                self.check_unresolved_call_candidates(
                    &cands, explicit, &args, has_pack, ctx, eff_loc,
                );
            }
            _ => {}
        }
    }

    fn check_construct_expr(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let ctor = ast.exprs.constructor(e);
        let Some((_, spec)) = ast.spec_info(ctor) else { return };
        self.visit_moved_implicit_inst(ctor, ctx);
        if self.failed || (!ctx.moved && self.removed_tmpl.is_empty()) {
            return;
        }
        let ent = primary_template_entity(ast, spec.template);
        if ast.decls.get(ent).kind() != DeclKind::FunctionTemplate {
            return;
        }
        let args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.construct_args(e)).collect();
        self.check_resolved_template_call(ent, spec.args, None, &args, ctx, eff_loc);
    }

    fn check_new_expr(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let nx = ast.exprs.new_extra(e);
        let place_args: Vec<ExprId> =
            nx.placement.map_or_else(Vec::new, |l| ast.lists.iter::<ExprId>(l).collect());
        if nx.operator_new.is_some() || nx.operator_delete.is_some() {
            for decl in [nx.operator_new, nx.operator_delete].into_iter().flatten() {
                if let Some((_, spec)) = ast.spec_info(decl) {
                    self.visit_moved_implicit_inst(decl, ctx);
                    if self.failed || (!ctx.moved && self.removed_tmpl.is_empty()) {
                        return;
                    }
                    let ent = primary_template_entity(ast, spec.template);
                    if ast.decls.get(ent).kind() == DeclKind::FunctionTemplate {
                        self.check_resolved_template_call(
                            ent,
                            spec.args,
                            None,
                            &place_args,
                            ctx,
                            eff_loc,
                        );
                        if self.failed {
                            return;
                        }
                    }
                }
            }
            return;
        }
        if !ctx.moved && self.removed_tmpl.is_empty() && self.removed_fn.is_empty() {
            return;
        }
        let n = ast.exprs.get(e);
        let global = n.has(ExprFlags::GLOBAL);
        let array = n.has(ExprFlags::ARRAY_FORM);
        let alloc_ty = nx.allocated_ty;
        let has_pack =
            place_args.iter().any(|&a| ast.exprs.get(a).kind() == ExprKind::PackExpansionExpr);
        let new_op = if array { OverloadedOperator::ArrayNew } else { OverloadedOperator::New };
        let del_op =
            if array { OverloadedOperator::ArrayDelete } else { OverloadedOperator::Delete };
        self.check_unresolved_alloc_candidates(
            new_op,
            global,
            alloc_ty,
            1 + place_args.len(),
            has_pack,
            ctx,
            eff_loc,
        );
        if !self.failed && !place_args.is_empty() {
            self.check_unresolved_alloc_candidates(
                del_op,
                global,
                alloc_ty,
                1 + place_args.len(),
                has_pack,
                ctx,
                eff_loc,
            );
        }
    }

    fn check_delete_expr(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        if let Some(op_del) = ast.exprs.operator_delete(e) {
            if let Some((_, spec)) = ast.spec_info(op_del) {
                self.visit_moved_implicit_inst(op_del, ctx);
                if self.failed || (!ctx.moved && self.removed_tmpl.is_empty()) {
                    return;
                }
                let ent = primary_template_entity(ast, spec.template);
                if ast.decls.get(ent).kind() == DeclKind::FunctionTemplate {
                    self.check_resolved_template_call(ent, spec.args, None, &[], ctx, eff_loc);
                }
            }
            return;
        }
        if !ctx.moved && self.removed_tmpl.is_empty() && self.removed_fn.is_empty() {
            return;
        }
        let n = ast.exprs.get(e);
        let global = n.has(ExprFlags::GLOBAL);
        let array = n.has(ExprFlags::ARRAY_FORM);
        let del_op =
            if array { OverloadedOperator::ArrayDelete } else { OverloadedOperator::Delete };
        let operand_ty = ast.exprs.get(ast.exprs.delete_operand(e)).ty();
        self.check_unresolved_alloc_candidates(del_op, global, operand_ty, 1, false, ctx, eff_loc);
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "operator kind, lookup scope, arg count, and context"
    )]
    fn check_unresolved_alloc_candidates(
        &mut self,
        op: OverloadedOperator,
        global: bool,
        target_ty: QualType,
        n_args: usize,
        has_pack: bool,
        ctx: UseCtx,
        eff_loc: Loc,
    ) {
        let ast = self.ast;
        let name = DeclName::operator(op);
        let mut cands: Vec<DeclId> = ast.lookup_local(ast.tu, name).iter().collect();
        if !global && let Some(cls) = resolve_concrete_class_of_type(ast, target_ty) {
            collect_class_members_named(ast, cls, name, &mut cands);
        }
        for cand in cands {
            let ck = ast.decls.get(cand).kind();
            if (ctx.moved || !self.removed_fn.is_empty())
                && matches!(
                    ck,
                    DeclKind::Function | DeclKind::FunctionTemplate | DeclKind::CXXMethod
                )
            {
                let ent = primary_fn_entity(ast, cand);
                if ctx.moved || self.removed_fn.contains_key(&ent) {
                    self.check_dependent_fn_call_defaults(ent, n_args, has_pack, ctx, eff_loc);
                    if self.failed {
                        return;
                    }
                }
            }
            if (ctx.moved || !self.removed_tmpl.is_empty()) && ck == DeclKind::FunctionTemplate {
                let ent = primary_template_entity(ast, cand);
                if ctx.moved || self.removed_tmpl.contains_key(&ent) {
                    self.check_template_id_args(ent, None, None, ctx, eff_loc);
                    if self.failed {
                        return;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "call node, unwrapped callee, args, and context")]
    fn check_decl_or_member_call(
        &mut self,
        call: ExprId,
        kind: ExprKind,
        callee: ExprId,
        args: &[ExprId],
        has_pack: bool,
        ctx: UseCtx,
        eff_loc: Loc,
    ) {
        let ast = self.ast;
        self.handled_callees.insert(callee);
        self.check_using_shadow_defaults(callee, args);
        if self.failed {
            return;
        }
        let explicit = ast
            .exprs
            .decl_ref_extra(callee)
            .and_then(|x| x.template_args)
            .or_else(|| ast.exprs.member_overload(callee).and_then(|x| x.template_args))
            .or_else(|| ast.templates.expr_targs.get(callee).copied());
        let decl = ast.exprs.decl(callee);
        // Rule R5: test `spec_info(decl)` before `member_overload` so a resolved
        // call is always classified by rules R (never rules S on converted args).
        if let Some((_, spec)) = ast.spec_info(decl) {
            self.visit_moved_implicit_inst(decl, ctx);
            if self.failed || (!ctx.moved && self.removed_tmpl.is_empty()) {
                return;
            }
            let ent = primary_template_entity(ast, spec.template);
            if ast.decls.get(ent).kind() == DeclKind::FunctionTemplate {
                let skip_obj = usize::from(
                    kind == ExprKind::CXXOperatorCallExpr
                        && ast.decls.get(decl).kind() == DeclKind::CXXMethod
                        && !ast
                            .decls
                            .function(decl)
                            .is_some_and(|f| f.spec.storage() == FnStorage::Static),
                );
                let call_args = args.get(skip_obj..).unwrap_or(&[]);
                self.check_resolved_template_call(
                    ent, spec.args, explicit, call_args, ctx, eff_loc,
                );
                if self.failed {
                    return;
                }
            }
            if let Some(ovl) = ast.exprs.member_overload(callee) {
                let name = ast.decls.get(decl).name();
                let mut cands = Vec::new();
                collect_class_members_named(ast, ovl.naming_class, name, &mut cands);
                for cand in cands {
                    if ast.decls.get(cand).kind() == DeclKind::FunctionTemplate {
                        let cand_ent = primary_template_entity(ast, cand);
                        if cand_ent != ent {
                            self.check_template_id_args(cand_ent, explicit, None, ctx, eff_loc);
                            if self.failed {
                                return;
                            }
                        }
                    }
                }
            }
        } else if let Some(ovl) = ast.exprs.member_overload(callee) {
            let name = ast.decls.get(decl).name();
            let mut cands = Vec::new();
            collect_class_members_named(ast, ovl.naming_class, name, &mut cands);
            if !cands.contains(&decl) {
                cands.push(decl);
            }
            if ast.exprs.get(call).is_type_dependent()
                || ast.decls.get(decl).kind() == DeclKind::FunctionTemplate
            {
                self.check_unresolved_call_candidates(
                    &cands, explicit, args, has_pack, ctx, eff_loc,
                );
            } else if ctx.moved || !self.removed_tmpl.is_empty() {
                for cand in cands {
                    if ast.decls.get(cand).kind() == DeclKind::FunctionTemplate {
                        let cand_ent = primary_template_entity(ast, cand);
                        self.check_template_id_args(cand_ent, explicit, None, ctx, eff_loc);
                        if self.failed {
                            return;
                        }
                    }
                }
            }
        } else if matches!(
            ast.decls.get(decl).kind(),
            DeclKind::Function
                | DeclKind::FunctionTemplate
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
        ) && (ast.exprs.get(call).is_type_dependent()
            || ast.decls.get(decl).kind() == DeclKind::FunctionTemplate)
        {
            self.check_unresolved_call_candidates(&[decl], explicit, args, has_pack, ctx, eff_loc);
        }
    }

    fn check_unresolved_call_candidates(
        &mut self,
        cands: &[DeclId],
        explicit: Option<ArgListId>,
        args: &[ExprId],
        has_pack: bool,
        ctx: UseCtx,
        eff_loc: Loc,
    ) {
        let ast = self.ast;
        for &cand in cands {
            let cand_kind = ast.decls.get(cand).kind();
            if (ctx.moved || !self.removed_fn.is_empty())
                && matches!(
                    cand_kind,
                    DeclKind::Function
                        | DeclKind::FunctionTemplate
                        | DeclKind::CXXMethod
                        | DeclKind::CXXConstructor
                )
            {
                let ent = primary_fn_entity(ast, cand);
                if ctx.moved || self.removed_fn.contains_key(&ent) {
                    self.check_dependent_fn_call_defaults(ent, args.len(), has_pack, ctx, eff_loc);
                    if self.failed {
                        return;
                    }
                }
            }
            if (ctx.moved || !self.removed_tmpl.is_empty())
                && cand_kind == DeclKind::FunctionTemplate
            {
                let ent = primary_template_entity(ast, cand);
                if ctx.moved || self.removed_tmpl.contains_key(&ent) {
                    self.check_unresolved_fn_template_call_args(
                        ent, explicit, args, has_pack, ctx, eff_loc,
                    );
                    if self.failed {
                        return;
                    }
                }
            }
        }
    }

    fn check_dependent_fn_call_defaults(
        &mut self,
        ent: DeclId,
        n_args: usize,
        has_pack: bool,
        ctx: UseCtx,
        eff_loc: Loc,
    ) {
        let ast = self.ast;
        let Some(f) = fn_decl_of_any(ast, ent) else { return };
        let Some(fd) = ast.decls.function(f) else { return };
        let params: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
        let start = if has_pack { 0 } else { n_args };
        for (i, &p) in params.iter().enumerate().skip(start) {
            if ast.decls.param(p).is_some_and(|pd| pd.flags & ParamData::PACK != 0) {
                continue;
            }
            let should_check = if ctx.moved {
                self.entity_has_fn_default_at(ent, i)
            } else {
                self.removed_fn.get(&ent).is_some_and(|r| r.touches(i))
            };
            if should_check {
                self.require_param_reachable(ent, i, false, ctx, eff_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    fn check_standalone_template_ref(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let decl = ast.exprs.decl(e);
        let explicit = ast
            .exprs
            .decl_ref_extra(e)
            .and_then(|x| x.template_args)
            .or_else(|| ast.exprs.member_overload(e).and_then(|x| x.template_args))
            .or_else(|| ast.templates.expr_targs.get(e).copied());
        if let Some((_, spec)) = ast.spec_info(decl) {
            self.visit_moved_implicit_inst(decl, ctx);
            let ent = primary_template_entity(ast, spec.template);
            if matches!(
                ast.decls.get(ent).kind(),
                DeclKind::VarTemplate | DeclKind::FunctionTemplate
            ) {
                self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
            }
        } else if matches!(
            ast.decls.get(decl).kind(),
            DeclKind::VarTemplate | DeclKind::FunctionTemplate
        ) {
            let ent = primary_template_entity(ast, decl);
            self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
        } else if let Some(ovl) = ast.exprs.member_overload(e) {
            let name = ast.decls.get(decl).name();
            let mut cands = Vec::new();
            collect_class_members_named(ast, ovl.naming_class, name, &mut cands);
            for cand in cands {
                if matches!(
                    ast.decls.get(cand).kind(),
                    DeclKind::VarTemplate | DeclKind::FunctionTemplate
                ) {
                    let ent = primary_template_entity(ast, cand);
                    self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
                    if self.failed {
                        return;
                    }
                }
            }
        }
    }

    fn check_standalone_unresolved_tmpl(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let explicit = ast.templates.expr_targs.get(e).copied();
        for cand in ast.unresolved_decls(e) {
            if !matches!(
                ast.decls.get(cand).kind(),
                DeclKind::VarTemplate | DeclKind::FunctionTemplate
            ) {
                continue;
            }
            let ent = primary_template_entity(ast, cand);
            self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
            if self.failed {
                return;
            }
        }
    }

    fn check_standalone_dependent_member_tmpl(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let Some(cls) = dependent_member_concrete_class(ast, e) else { return };
        let name = ast.dependent_member_name(e);
        let explicit = ast.templates.expr_targs.get(e).copied();
        let mut cands = Vec::new();
        collect_class_members_named(ast, cls, name, &mut cands);
        for cand in cands {
            if matches!(
                ast.decls.get(cand).kind(),
                DeclKind::VarTemplate | DeclKind::FunctionTemplate
            ) {
                let ent = primary_template_entity(ast, cand);
                self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    fn check_standalone_dependent_scope_tmpl(&mut self, e: ExprId, ctx: UseCtx, eff_loc: Loc) {
        let ast = self.ast;
        let Some(nns) = NnsId::from_raw(ast.exprs.get(e).a()) else { return };
        let Some(cls) = resolve_concrete_class_of_nns(ast, nns) else { return };
        let name = ast.dependent_scope_ref_name(e);
        let explicit = ast.templates.expr_targs.get(e).copied();
        let mut cands = Vec::new();
        collect_class_members_named(ast, cls, name, &mut cands);
        for cand in cands {
            if matches!(
                ast.decls.get(cand).kind(),
                DeclKind::VarTemplate | DeclKind::FunctionTemplate
            ) {
                let ent = primary_template_entity(ast, cand);
                self.check_template_id_args(ent, explicit, None, ctx, eff_loc);
                if self.failed {
                    return;
                }
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per statement kind")]
    fn visit_stmt(&mut self, s: StmtId, ctx: UseCtx) {
        step(1);
        let ast = self.ast;
        let stmts = &ast.stmts;
        let lists = &ast.lists;
        let sloc = stmts.get(s).loc();
        let eff_loc = if sloc.is_valid() { sloc } else { ctx.decl_loc };
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                    self.push_stmt(c);
                }
            }
            StmtKind::ExprStmt => self.push_expr(stmts.expr_stmt_expr(s), eff_loc),
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                if let Some(st) = i.init {
                    self.push_stmt(st);
                }
                if let Some(e) = i.cond {
                    self.push_expr(e, eff_loc);
                }
                if let Some(st) = i.then {
                    self.push_stmt(st);
                }
                if let Some(st) = i.els {
                    self.push_stmt(st);
                }
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                if let Some(st) = w.init {
                    self.push_stmt(st);
                }
                self.push_expr(w.cond, eff_loc);
                self.push_stmt(w.body);
            }
            StmtKind::CaseStmt => {
                let c = *stmts.case_data(s);
                self.push_expr(c.lhs, eff_loc);
                if let Some(e) = c.rhs {
                    self.push_expr(e, eff_loc);
                }
                self.push_stmt(c.sub);
            }
            StmtKind::DefaultStmt => self.push_stmt(stmts.default_sub(s)),
            StmtKind::LabelStmt => self.push_stmt(stmts.sub_stmt(s)),
            StmtKind::AttributedStmt => {
                for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                    self.visit_attr(a, ctx, eff_loc);
                }
                self.push_stmt(stmts.sub_stmt(s));
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *stmts.loop_data(s);
                if let Some(st) = l.init {
                    self.push_stmt(st);
                }
                if let Some(e) = l.cond {
                    self.push_expr(e, eff_loc);
                }
                if let Some(e) = l.inc {
                    self.push_expr(e, eff_loc);
                }
                if let Some(st) = l.body {
                    self.push_stmt(st);
                }
            }
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                if let Some(st) = r.init {
                    self.push_stmt(st);
                }
                if let Some(e) = r.cond {
                    self.push_expr(e, eff_loc);
                }
                if let Some(e) = r.inc {
                    self.push_expr(e, eff_loc);
                }
                self.push_stmt(r.body);
            }
            StmtKind::CXXExpansionStmt => {
                let x = *stmts.expansion_data(s);
                if let Some(st) = x.init {
                    self.push_stmt(st);
                }
                for e in lists.iter::<ExprId>(x.exprs) {
                    self.push_expr(e, eff_loc);
                }
                if let Some(e) = x.range_init {
                    self.push_expr(e, eff_loc);
                }
                self.push_stmt(x.body);
                for st in lists.iter::<StmtId>(x.prelude) {
                    self.push_stmt(st);
                }
                for st in lists.iter::<StmtId>(x.expansions) {
                    self.push_stmt(st);
                }
                // The statement needs what its count called, `end` too.
                for e in lists.iter::<ExprId>(x.count) {
                    self.push_expr(e, eff_loc);
                }
            }
            StmtKind::ReturnStmt => {
                if let Some(e) = stmts.return_value(s) {
                    self.push_expr(e, eff_loc);
                }
            }
            StmtKind::IndirectGotoStmt => self.push_expr(stmts.indirect_goto_target(s), eff_loc),
            StmtKind::ContractAssertStmt => self.push_expr(stmts.contract_cond(s), eff_loc),
            StmtKind::CoreturnStmt => {
                if let Some(e) = stmts.coreturn_operand(s) {
                    self.push_expr(e, eff_loc);
                }
                if let Some(e) = stmts.coreturn_promise_call(s) {
                    self.push_expr(e, eff_loc);
                }
            }
            StmtKind::CoroutineBodyStmt => {
                let c = *stmts.coroutine_body(s);
                self.push_stmt(c.body);
                self.push_stmt(c.promise_stmt);
                self.push_expr(c.init_suspend, eff_loc);
                self.push_expr(c.final_suspend, eff_loc);
                if let Some(st) = c.on_exception {
                    self.push_stmt(st);
                }
                if let Some(st) = c.on_fallthrough {
                    self.push_stmt(st);
                }
                self.push_expr(c.allocate, eff_loc);
                self.push_expr(c.deallocate, eff_loc);
                self.push_expr(c.return_value, eff_loc);
                if let Some(st) = c.return_stmt {
                    self.push_stmt(st);
                }
                if let Some(st) = c.return_on_alloc_failure {
                    self.push_stmt(st);
                }
                for m in lists.iter::<StmtId>(c.param_moves) {
                    self.push_stmt(m);
                }
            }
            StmtKind::GCCAsmStmt => {
                for op in stmts.asm_operands(s) {
                    self.push_expr(op.expr, eff_loc);
                }
            }
            StmtKind::CXXTryStmt => {
                self.push_stmt(stmts.try_block(s));
                for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                    self.push_stmt(h);
                }
            }
            StmtKind::CXXCatchStmt => self.push_stmt(stmts.catch_block(s)),
            StmtKind::DeclStmt
            | StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => {}
        }
    }

    fn visit_attr(&mut self, a: AttrId, ctx: UseCtx, loc: Loc) {
        let n = *self.ast.attrs.get(a);
        let Some(roles) = attr_roles(n.kind) else { return };
        let words = Words { flags: n.flags, aux: 0, a: n.a, b: n.b };
        self.visit_attr_word(&roles.a, words, n.a, ctx, loc);
        self.visit_attr_word(&roles.b, words, n.b, ctx, loc);
    }

    fn visit_attr_word(&mut self, role: &Role, words: Words, val: u32, ctx: UseCtx, loc: Loc) {
        match role.resolve(words) {
            Role::Expr => {
                if let Some(e) = ExprId::from_raw(val) {
                    self.push_expr(e, loc);
                }
            }
            Role::Opt(inner) => {
                if val != 0 {
                    self.visit_attr_word(inner, words, val, ctx, loc);
                }
            }
            Role::List(inner) => {
                if let Some(l) = ListId::from_raw(val) {
                    match inner.resolve(words) {
                        Role::Expr => {
                            for e in self.ast.lists.iter::<ExprId>(l) {
                                self.push_expr(e, loc);
                            }
                        }
                        Role::Type => {
                            let mut seen = FxHashSet::default();
                            for raw in self.ast.lists.get(l) {
                                if let Some(q) = QualType::from_raw(*raw) {
                                    self.visit_type_at(q, None, ctx, loc, &mut seen);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Role::Type => {
                if let Some(q) = QualType::from_raw(val) {
                    let mut seen = FxHashSet::default();
                    self.visit_type_at(q, None, ctx, loc, &mut seen);
                }
            }
            Role::TypeId => {
                if let Some(t) = TypeId::from_raw(val) {
                    let mut seen = FxHashSet::default();
                    self.visit_type_at(QualType::new(t, 0), None, ctx, loc, &mut seen);
                }
            }
            _ => {}
        }
    }

    fn visit_nns_at(&mut self, mut n: NnsId, ctx: UseCtx, loc: Loc, seen: &mut FxHashSet<TypeId>) {
        for _ in 0..UNWRAP_BOUND {
            if self.failed {
                return;
            }
            match self.ast.types.nns_view(n) {
                Nns::Global => break,
                Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Identifier { prefix, .. } => {
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Type { prefix, ty, .. } => {
                    self.visit_type_at(ty, None, ctx, loc, seen);
                    let Some(p) = prefix else { break };
                    n = p;
                }
                Nns::Splice(e) => {
                    self.push_expr(e, loc);
                    break;
                }
            }
        }
    }

    fn visit_arg_at(
        &mut self,
        a: TemplateArg,
        ctx: UseCtx,
        loc: Loc,
        seen: &mut FxHashSet<TypeId>,
    ) {
        match a.view() {
            ArgView::Type(t) => self.visit_type_at(t, None, ctx, loc, seen),
            ArgView::Expr { expr, profile } => {
                self.push_expr(expr, loc);
                if let Some(p) = profile
                    && let Some(e) = self.ast.types.profile_expr(p)
                {
                    self.push_expr(e, loc);
                }
            }
            ArgView::Profile(p) => {
                if let Some(e) = self.ast.types.profile_expr(p) {
                    self.push_expr(e, loc);
                }
            }
            ArgView::Pack(l) => self.visit_args_at(l, ctx, loc, seen),
            ArgView::Template(tn) => self.visit_template_name_nns(tn, ctx, loc, seen),
            ArgView::TemplateExpansion { name, .. } => {
                self.visit_template_name_nns(name, ctx, loc, seen);
            }
            ArgView::Value { .. } | ArgView::Null => {}
        }
    }

    fn visit_args_at(
        &mut self,
        args: ArgListId,
        ctx: UseCtx,
        loc: Loc,
        seen: &mut FxHashSet<TypeId>,
    ) {
        let mut stack = vec![args];
        while let Some(l) = stack.pop() {
            if self.failed {
                return;
            }
            for &a in self.ast.types.args(l) {
                match a.view() {
                    ArgView::Pack(inner) => stack.push(inner),
                    _ => self.visit_arg_at(a, ctx, loc, seen),
                }
            }
        }
    }

    fn visit_template_name_nns(
        &mut self,
        mut tn: TemplateNameId,
        ctx: UseCtx,
        loc: Loc,
        seen: &mut FxHashSet<TypeId>,
    ) {
        for _ in 0..UNWRAP_BOUND {
            match self.ast.types.template_name_view(tn) {
                TemplateName::Qualified { nns, underlying, .. } => {
                    self.visit_nns_at(nns, ctx, loc, seen);
                    tn = underlying;
                }
                TemplateName::DependentIdentifier { nns, .. }
                | TemplateName::DependentOperator { nns, .. } => {
                    self.visit_nns_at(nns, ctx, loc, seen);
                    break;
                }
                TemplateName::Using { underlying, .. } => tn = underlying,
                _ => break,
            }
        }
    }

    fn visit_func_proto_at(
        &mut self,
        p: &FuncProto,
        ctx: UseCtx,
        loc: Loc,
        seen: &mut FxHashSet<TypeId>,
    ) {
        self.visit_type_at(p.ret(), None, ctx, loc, seen);
        for &param in self.ast.types.params(p) {
            self.visit_type_at(param, None, ctx, loc, seen);
        }
        match self.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr, .. } => self.push_expr(expr, loc),
            ExcSpec::Dynamic(tl) => {
                for &t in self.ast.types.type_list_types(tl) {
                    self.visit_type_at(t, None, ctx, loc, seen);
                }
            }
            ExcSpec::DependentNoexcept(prof) => {
                if let Some(e) = self.ast.types.profile_expr(prof) {
                    self.push_expr(e, loc);
                }
            }
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept
            | ExcSpec::Deferred(_) => {}
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "walks written type structure without canonical/deduced sugar"
    )]
    fn visit_type_at(
        &mut self,
        q: QualType,
        init_ctor: Option<(DeclId, ExprId)>,
        ctx: UseCtx,
        loc: Loc,
        seen: &mut FxHashSet<TypeId>,
    ) {
        if self.failed {
            return;
        }
        let t = q.ty();
        // When `init_ctor` is present, do not skip the root CTAD type if it
        // appeared earlier without constructor context.
        if init_ctor.is_none() && !seen.insert(t) {
            return;
        }
        step(1);
        let types = &self.ast.types;
        match types.view(t) {
            TypeView::TemplateSpecialization { name, args, underlying, .. } => {
                self.visit_template_name_nns(name, ctx, loc, seen);
                if let Some(raw_tmpl) = resolve_template_name(self.ast, name) {
                    let ent = primary_template_entity(self.ast, raw_tmpl);
                    self.check_template_id_args(ent, Some(args), None, ctx, loc);
                }
                if ctx.moved
                    && let Some(u) = underlying
                    && let TypeView::Record(rec) = self.ast.types.view(u.ty())
                {
                    self.visit_moved_implicit_inst(rec, ctx);
                }
                self.visit_args_at(args, ctx, loc, seen);
            }
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                self.visit_template_name_nns(name, ctx, loc, seen);
                self.check_ctad_type(name, init_ctor, ctx, loc);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.visit_nns_at(n, ctx, loc, seen);
                }
                self.visit_type_at(named, init_ctor, ctx, loc, seen);
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. } => {
                self.visit_type_at(x, None, ctx, loc, seen);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.visit_type_at(QualType::new(base, 0), None, ctx, loc, seen);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.visit_type_at(pointee, None, ctx, loc, seen);
                self.visit_type_at(QualType::new(class, 0), None, ctx, loc, seen);
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.push_expr(e, loc);
                }
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.visit_type_at(elem, None, ctx, loc, seen);
                if let Some(e) = size_expr {
                    self.push_expr(e, loc);
                }
            }
            TypeView::ConstantArray(a) => {
                self.visit_type_at(a.elem, None, ctx, loc, seen);
                if let Some(e) = a.size_expr {
                    self.push_expr(e, loc);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.visit_type_at(elem, None, ctx, loc, seen);
                self.push_expr(size, loc);
            }
            TypeView::DependentBitInt { width, .. } => self.push_operand(width, loc),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.visit_type_at(elem, None, ctx, loc, seen);
                self.push_operand(size, loc);
            }
            TypeView::Function(p) => self.visit_func_proto_at(&p, ctx, loc, seen),
            TypeView::DependentName { nns, .. } => self.visit_nns_at(nns, ctx, loc, seen),
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                self.visit_nns_at(nns, ctx, loc, seen);
                if (ctx.moved || !self.removed_tmpl.is_empty())
                    && let Some(cls) = resolve_concrete_class_of_nns(self.ast, nns)
                {
                    let mut cands = Vec::new();
                    collect_class_members_named(self.ast, cls, DeclName::ident(name), &mut cands);
                    for cand in cands {
                        if matches!(
                            self.ast.decls.get(cand).kind(),
                            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
                        ) {
                            let ent = primary_template_entity(self.ast, cand);
                            self.check_template_id_args(ent, Some(args), None, ctx, loc);
                            if self.failed {
                                return;
                            }
                        }
                    }
                }
                self.visit_args_at(args, ctx, loc, seen);
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.visit_type_at(pattern, None, ctx, loc, seen);
                self.push_operand(index, loc);
            }
            TypeView::Decltype { expr, .. } => self.push_expr(expr, loc),
            TypeView::DependentDecltype(p) => {
                if let Some(e) = types.profile_expr(p) {
                    self.push_expr(e, loc);
                }
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.push_expr(e, loc),
                TypeOfOperand::Type(ty) => self.visit_type_at(ty, None, ctx, loc, seen),
                TypeOfOperand::Profile(p) => {
                    if let Some(e) = types.profile_expr(p) {
                        self.push_expr(e, loc);
                    }
                }
            },
            TypeView::Auto { args, .. } => {
                if let Some(a) = args {
                    self.visit_args_at(a, ctx, loc, seen);
                }
            }
            TypeView::Splice { operand, .. } => self.push_operand(operand, loc),
            // Typedef/Using underlying, SubstTemplateTypeParm replacements,
            // InjectedClassName, and Record/Enum are not written template-ids
            // at this use site.
            TypeView::Typedef { .. }
            | TypeView::Using { .. }
            | TypeView::InjectedClassName { .. }
            | TypeView::SubstTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::Record { .. }
            | TypeView::Enum { .. }
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::UnresolvedUsing(_) => {}
        }
    }

    fn push_operand(&mut self, o: ExprOperand, loc: Loc) {
        match o {
            ExprOperand::Expr(e) => self.push_expr(e, loc),
            ExprOperand::Profile(p) => {
                if let Some(e) = self.ast.types.profile_expr(p) {
                    self.push_expr(e, loc);
                }
            }
        }
    }

    /// Rules S: collects template parameters deducible from unconverted call
    /// arguments `call_args` against function template `ft_ent` in an
    /// unresolved dependent call (`[temp.deduct.call]/1`, `/6`,
    /// `[temp.deduct.type]/5`).
    fn collect_deducible_from_call_args(
        &self,
        ft_ent: DeclId,
        call_args: &[ExprId],
    ) -> FxHashSet<(u16, u16)> {
        let ast = self.ast;
        let mut out = FxHashSet::default();
        let Some(pat_fn) = fn_decl_of_any(ast, ft_ent) else { return out };
        let Some(fd) = ast.decls.function(pat_fn) else { return out };
        let pat_params: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
        let pack_positions: Vec<usize> = pat_params
            .iter()
            .enumerate()
            .filter_map(|(idx, &p)| {
                ast.decls.param(p).is_some_and(|pd| pd.flags & ParamData::PACK != 0).then_some(idx)
            })
            .collect();
        if pack_positions.is_empty() {
            for (&p, &arg) in pat_params.iter().zip(call_args) {
                if let Some(ty) = ast.decls.get(p).ty() {
                    self.deduce_syntactic(ty, arg, &mut out, 0);
                }
            }
        } else if pack_positions.len() == 1 {
            let pk = pack_positions[0];
            let tail = pat_params.len() - 1 - pk;
            for (&p, &arg) in pat_params[..pk].iter().zip(call_args) {
                if let Some(ty) = ast.decls.get(p).ty() {
                    self.deduce_syntactic(ty, arg, &mut out, 0);
                }
            }
            // Only a trailing function parameter pack is a deducible context
            // ([temp.deduct.call]/1).
            if tail == 0
                && let Some(ty) = ast.decls.get(pat_params[pk]).ty()
                && let Some(rest) = call_args.get(pk..)
            {
                for &a in rest {
                    self.deduce_syntactic(ty, a, &mut out, 0);
                }
            } else if tail > 0 && call_args.len() >= pk + tail {
                let tail_args = &call_args[call_args.len() - tail..];
                for (&p, &arg) in pat_params[pk + 1..].iter().zip(tail_args) {
                    if let Some(ty) = ast.decls.get(p).ty() {
                        self.deduce_syntactic(ty, arg, &mut out, 0);
                    }
                }
            }
        }
        out
    }

    /// Rules S1–S4: set-valued syntactic deduction classifier for an
    /// unconverted argument `arg` against pattern parameter type `param_ty`.
    fn deduce_syntactic(
        &self,
        param_ty: QualType,
        mut arg: ExprId,
        out: &mut FxHashSet<(u16, u16)>,
        depth: usize,
    ) {
        if depth >= UNWRAP_BOUND {
            return;
        }
        let ast = self.ast;
        let mut peeled = false;
        for _ in 0..UNWRAP_BOUND {
            step(1);
            let k = ast.exprs.get(arg).kind();
            if matches!(k, ExprKind::ParenExpr | ExprKind::ConstantExpr)
                || (k == ExprKind::UnaryOperator
                    && matches!(ast.exprs.unary_op(arg), UnaryOp::AddrOf | UnaryOp::Extension))
            {
                arg = ast.exprs.operand(arg);
                continue;
            }
            peeled = true;
            break;
        }
        if !peeled {
            return;
        }

        // S3: function-name use (R3's definition) adds deducible params only
        // when stable by rule N.
        if is_fn_name_use(ast, arg) {
            if self.is_stable_fn_name_use(arg, true) {
                collect_deducible_in_type(ast, param_ty, out, 0);
            }
            return;
        }

        match ast.exprs.get(arg).kind() {
            // S1: braced-init-list (`InitListExpr` or `CXXStdInitializerListExpr` over one).
            ExprKind::InitListExpr | ExprKind::CXXStdInitializerListExpr => {
                self.deduce_syntactic_list(param_ty, arg, out, depth);
            }
            // S2: other list-like or converted kinds deduce nothing.
            ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::NoInitExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ParenListExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXDefaultArgExpr
            | ExprKind::PackExpansionExpr => {}
            // S3: non-function `DeclRefExpr` / `MemberExpr` (variable, parameter,
            // field, binding, enumerator, NTTP) is typed.
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                if matches!(
                    ast.decls.get(ast.exprs.decl(arg)).kind(),
                    DeclKind::Var
                        | DeclKind::ParmVar
                        | DeclKind::Field
                        | DeclKind::IndirectField
                        | DeclKind::Binding
                        | DeclKind::EnumConstant
                        | DeclKind::NonTypeTemplateParm
                ) {
                    collect_deducible_in_type(ast, param_ty, out, 0);
                }
            }
            // S4: whitelisted typed expressions; wildcard adds nothing (fail closed).
            k if is_syntactic_typed_expr(k) => {
                collect_deducible_in_type(ast, param_ty, out, 0);
            }
            _ => {}
        }
    }

    /// Rule S1: braced-init-list deduction against `std::initializer_list<P'>`
    /// or `P'[N]`.
    fn deduce_syntactic_list(
        &self,
        param_ty: QualType,
        arg: ExprId,
        out: &mut FxHashSet<(u16, u16)>,
        depth: usize,
    ) {
        let ast = self.ast;
        let list = if ast.exprs.get(arg).kind() == ExprKind::InitListExpr {
            arg
        } else {
            let mut inner = ast.exprs.operand(arg);
            for _ in 0..UNWRAP_BOUND {
                match ast.exprs.get(inner).kind() {
                    ExprKind::ExprWithCleanups
                    | ExprKind::MaterializeTemporaryExpr
                    | ExprKind::CXXBindTemporaryExpr
                    | ExprKind::ParenExpr
                    | ExprKind::ConstantExpr => inner = ast.exprs.operand(inner),
                    _ => break,
                }
            }
            if ast.exprs.get(inner).kind() != ExprKind::InitListExpr {
                return;
            }
            inner
        };
        let elems: Vec<ExprId> =
            ast.lists.iter::<ExprId>(ast.exprs.init_list_inits(list)).collect();
        if elems.is_empty()
            || elems.iter().any(|&e| ast.exprs.get(e).kind() == ExprKind::DesignatedInitExpr)
        {
            return;
        }
        if let Some(elem_ty) = std_initializer_list_elem_type(ast, param_ty) {
            for e in elems {
                self.deduce_syntactic(elem_ty, e, out, depth + 1);
            }
        } else if let Some((elem_ty, bound_expr)) = array_param_elem_and_bound(ast, param_ty) {
            for e in elems {
                self.deduce_syntactic(elem_ty, e, out, depth + 1);
            }
            if let Some(bound) = bound_expr {
                collect_deducible_nttp_expr(ast, bound, out);
            }
        }
    }
}

/// Rule S4: whitelisted expression kinds that always carry a type in an
/// unconverted dependent call argument (`[temp.deduct.call]/1`, `/4`).
fn is_syntactic_typed_expr(kind: ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::UserDefinedLiteral
            | ExprKind::ImaginaryLiteral
            | ExprKind::EmbedExpr
            | ExprKind::GNUNullExpr
            | ExprKind::CXXThisExpr
            | ExprKind::PredefinedExpr
            | ExprKind::SourceLocExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::CXXNewExpr
            | ExprKind::LambdaExpr
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::TypeTraitExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::SizeOfPackExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::CXXTypeidExpr
            | ExprKind::RequiresExpr
            | ExprKind::ConceptSpecializationExpr
    )
}

fn fn_decl_of_any(ast: &Ast, d: DeclId) -> Option<DeclId> {
    match ast.decls.get(d).kind() {
        DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConstructor => Some(d),
        DeclKind::FunctionTemplate => ast.template_info(d).and_then(|i| i.pattern),
        _ => None,
    }
}

fn primary_fn_entity(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..8 {
        if let Some(t) = ast.described_template(d) {
            d = t;
            continue;
        }
        if let Some((_, spec)) = ast.spec_info(d) {
            d = spec.template;
            continue;
        }
        if let Some(pat) = ast.instantiated_from(d) {
            d = pat;
            continue;
        }
        let first = ast.first(d);
        if first != d {
            d = first;
            continue;
        }
        break;
    }
    ast.first(d)
}

fn primary_template_entity(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..8 {
        if let Some(t) = ast.described_template(d) {
            d = t;
            continue;
        }
        if let Some((_, ps)) = ast.partial_spec_info(d) {
            d = ps.template;
            continue;
        }
        d = ast.first(d);
        if let Some(pat) = ast.instantiated_from(d) {
            d = pat;
            continue;
        }
        break;
    }
    ast.first(d)
}

fn resolve_template_name(ast: &Ast, mut tn: TemplateNameId) -> Option<DeclId> {
    for _ in 0..UNWRAP_BOUND {
        match ast.types.template_name_view(tn) {
            TemplateName::Template(d) => return Some(ast.first(d)),
            TemplateName::Qualified { underlying, .. }
            | TemplateName::Using { underlying, .. }
            | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
                tn = underlying;
            }
            _ => return None,
        }
    }
    None
}

/// Computes which parameters of function, function-template, method, or
/// constructor redeclaration `r` (of entity `ent`) have default arguments
/// written on `r` itself rather than inherited from an earlier redeclaration.
fn written_fn_defaults_any(ast: &Ast, ent: DeclId, r: DeclId) -> Option<WrittenMask> {
    let f = fn_decl_of_any(ast, r)?;
    let fd = ast.decls.function(f)?;
    let r_scope = semantic_namespace(ast, r);
    let params: Vec<DeclId> = ast.lists.iter::<DeclId>(fd.params).collect();
    let mut written = vec![false; params.len()];
    let mut unknown_pending = false;
    for (i, &p) in params.iter().enumerate() {
        let pd = ast.decls.param(p)?;
        if let Some(e) = pd.default_arg {
            let inherited = ast.redecls_of(ent).any(|prev| {
                prev.index() < r.index()
                    && !ast.decls.get(prev).misc().local_extern()
                    && semantic_namespace(ast, prev) == r_scope
                    && fn_decl_of_any(ast, prev)
                        .and_then(|pf| ast.decls.function(pf))
                        .and_then(|pfd| ast.lists.at::<DeclId>(pfd.params, i))
                        .and_then(|pp| ast.decls.param(pp))
                        .is_some_and(|ppd| ppd.default_arg == Some(e))
            });
            if !inherited {
                written[i] = true;
            }
        } else if pd.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
            unknown_pending = true;
            written[i] = true;
        }
    }
    Some(WrittenMask { written, unknown_pending })
}

/// Computes which template parameters of template redeclaration `r` have
/// default template arguments written directly on `r` (`ast.templates.defaults`
/// stores written defaults only; inherited defaults live separately).
fn written_tmpl_defaults(ast: &Ast, r: DeclId) -> Option<WrittenMask> {
    let info = ast.template_info(r)?;
    let pl = ast.templates.param_list(info.params);
    let written: Vec<bool> = ast
        .lists
        .iter::<DeclId>(pl.params)
        .map(|p| ast.templates.defaults.get(p).is_some())
        .collect();
    Some(WrittenMask { written, unknown_pending: false })
}

/// True when parameter `p` wrote its own `default_arg` `e`, rather than
/// inheriting `e` from an earlier redeclaration of its function.
fn is_written_param_default(ast: &Ast, p: DeclId, e: ExprId) -> bool {
    let Some(owner) = ast.decls.get(p).ctx() else { return true };
    let r = ast.described_template(owner).unwrap_or(owner);
    let ent = ast.first(r);
    let Some(fd) = ast.decls.function(owner) else { return true };
    let Some(idx) = ast.lists.iter::<DeclId>(fd.params).position(|x| x == p) else {
        return true;
    };
    let r_scope = semantic_namespace(ast, r);
    !ast.redecls_of(ent).any(|prev| {
        prev.index() < r.index()
            && !ast.decls.get(prev).misc().local_extern()
            && semantic_namespace(ast, prev) == r_scope
            && fn_decl_of_any(ast, prev)
                .and_then(|pf| ast.decls.function(pf))
                .and_then(|pfd| ast.lists.at::<DeclId>(pfd.params, idx))
                .and_then(|pp| ast.decls.param(pp))
                .is_some_and(|ppd| ppd.default_arg == Some(e))
    })
}

fn is_pack_expansion_arg(ast: &Ast, a: TemplateArg) -> bool {
    match a.view() {
        ArgView::Type(q) => matches!(ast.types.view(q.ty()), TypeView::PackExpansion { .. }),
        ArgView::Expr { expr, .. } => ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr,
        ArgView::TemplateExpansion { .. } => true,
        _ => false,
    }
}

fn unwrap_callee_expr(ast: &Ast, mut e: ExprId) -> ExprId {
    for _ in 0..UNWRAP_BOUND {
        let n = ast.exprs.get(e);
        if n.kind().is_cast()
            || matches!(n.kind(), ExprKind::ParenExpr | ExprKind::ExprWithCleanups)
            || (n.kind() == ExprKind::UnaryOperator
                && matches!(ast.exprs.unary_op(e), UnaryOp::AddrOf | UnaryOp::Extension))
        {
            e = ast.exprs.operand(e);
            continue;
        }
        break;
    }
    e
}

fn count_leading_explicit_args(ast: &Ast, explicit_args: Option<ArgListId>) -> usize {
    let mut n = 0usize;
    if let Some(list) = explicit_args {
        for &a in ast.types.args(list) {
            if is_pack_expansion_arg(ast, a) || matches!(a.view(), ArgView::Null) {
                break;
            }
            n += 1;
        }
    }
    n
}

fn find_init_ctor(ast: &Ast, mut e: ExprId) -> Option<(DeclId, ExprId)> {
    for _ in 0..UNWRAP_BOUND {
        let k = ast.exprs.get(e).kind();
        match k {
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                return Some((ast.exprs.constructor(e), e));
            }
            ExprKind::ExprWithCleanups
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ParenExpr => {
                e = ast.exprs.operand(e);
            }
            _ if k.is_cast() => {
                e = ast.exprs.operand(e);
            }
            _ => return None,
        }
    }
    None
}

/// Resolves `ty` (peeling pointers, references, sugar, and class-template
/// specializations) to the concrete class definition or primary class-template
/// pattern `CXXRecord`, if statically known.
fn resolve_concrete_class_of_type(ast: &Ast, mut q: QualType) -> Option<DeclId> {
    for _ in 0..UNWRAP_BOUND {
        match ast.types.view(q.ty()) {
            TypeView::Record(decl) => return Some(ast.definition(decl).unwrap_or(decl)),
            TypeView::TemplateSpecialization { name, alias: false, .. } => {
                let raw = resolve_template_name(ast, name)?;
                let ent = primary_template_entity(ast, raw);
                let pat = ast.template_info(ent).and_then(|i| i.pattern)?;
                return Some(ast.definition(pat).unwrap_or(pat));
            }
            TypeView::TemplateSpecialization { alias: true, underlying: Some(u), .. }
            | TypeView::Pointer(u)
            | TypeView::LValueRef(u)
            | TypeView::RValueRef(u)
            | TypeView::Paren(u)
            | TypeView::Elaborated { named: u, .. }
            | TypeView::Using { underlying: u, .. }
            | TypeView::Typedef { underlying: u, .. }
            | TypeView::Attributed { modified: u, .. } => q = u,
            _ => return None,
        }
    }
    None
}

fn resolve_concrete_class_of_nns(ast: &Ast, nns: NnsId) -> Option<DeclId> {
    match ast.types.nns_view(nns) {
        Nns::Type { ty, .. } => resolve_concrete_class_of_type(ast, ty),
        _ => None,
    }
}

fn dependent_member_concrete_class(ast: &Ast, e: ExprId) -> Option<DeclId> {
    if let Some(&nns) = ast.templates.expr_nns.get(e)
        && let Some(cls) = resolve_concrete_class_of_nns(ast, nns)
    {
        return Some(cls);
    }
    let base = ExprId::from_raw(ast.exprs.get(e).a())?;
    resolve_concrete_class_of_type(ast, ast.exprs.get(base).ty())
}

/// Collects direct and inherited members of `class_decl` matching `name`
/// (bounded by `UNWRAP_BOUND` visited classes).
fn collect_class_members_named(
    ast: &Ast,
    class_decl: DeclId,
    name: DeclName,
    out: &mut Vec<DeclId>,
) {
    let mut visited = FxHashSet::default();
    let mut stack = vec![ast.definition(class_decl).unwrap_or(class_decl)];
    while let Some(cls) = stack.pop() {
        if visited.len() >= UNWRAP_BOUND || !visited.insert(ast.first(cls)) {
            continue;
        }
        step(1);
        for m in ast.decls.members(cls) {
            let m = ast.described_template(m).unwrap_or(m);
            if ast.decls.get(m).name() == name && !out.contains(&m) {
                out.push(m);
            }
        }
        if ast.decls.record(cls).is_some() {
            for b in ast.decls.bases(cls, &ast.lists) {
                if let Some(base_cls) = resolve_concrete_class_of_type(ast, b.ty) {
                    stack.push(base_cls);
                }
            }
        }
    }
}

/// Rule R2 (`O(j)`): proves that template parameter `j` of `ent` (at template
/// depth `depth`) did not take its written default in the specialization whose
/// canonical argument list is `canon_args`.
fn proof_o(ast: &Ast, ent: DeclId, depth: u16, j: usize, canon_args: &[TemplateArg]) -> bool {
    let mut found_default: Option<TemplateArg> = None;
    for r in ast.redecls_of(ent) {
        let Some(info) = ast.template_info(r) else { continue };
        let pl = ast.templates.param_list(info.params);
        let Some(p) = ast.lists.at::<DeclId>(pl.params, j) else { continue };
        if let Some(&def) = ast.templates.defaults.get(p) {
            if found_default.is_some() {
                // Ambiguous default across redeclarations: unproven.
                return false;
            }
            found_default = Some(def);
        }
    }
    let Some(def) = found_default else {
        return false;
    };
    let ArgView::Type(def_ty) = def.view() else {
        return false;
    };
    let ArgView::Type(arg_ty) = canon_args[j].view() else {
        return false;
    };
    let canon_def = ast.types.canonical(def_ty);
    let canon_arg = ast.types.canonical(arg_ty);

    // O-a: non-dependent simple concrete canonical type distinct from `A[j]`.
    if !ast.types.is_dependent(def_ty) {
        return is_simple_concrete_canonical_type(ast, canon_def, 0) && canon_arg != canon_def;
    }

    // O-b: `D_j` is exactly the type parameter `(depth, k)` of the same list,
    // `k < j`, both `A[j]` and `A[k]` are types and `A[j] != A[k]`.
    if canon_def.quals_bits() == 0
        && let TypeView::CanonTemplateTypeParm { depth: d, index: k, pack: false } =
            ast.types.view(canon_def.ty())
        && d as u16 == depth
        && (k as usize) < j
        && let ArgView::Type(prev_ty) = canon_args[k as usize].view()
    {
        return canon_arg != ast.types.canonical(prev_ty);
    }

    false
}

fn is_closure_record(ast: &Ast, r: DeclId) -> bool {
    let def = ast.definition(r).unwrap_or(r);
    ast.decls
        .record(def)
        .is_some_and(|rd| rd.lambda.is_some() || rd.defn.contains(DefinitionBits::LAMBDA))
        || ast
            .decls
            .record(r)
            .is_some_and(|rd| rd.lambda.is_some() || rd.defn.contains(DefinitionBits::LAMBDA))
}

fn canonical_args_simple_concrete(ast: &Ast, args: ArgListId, depth: usize) -> bool {
    if depth >= UNWRAP_BOUND {
        return false;
    }
    for &a in ast.types.args(ast.types.canonical_args(args)) {
        match a.view() {
            ArgView::Type(t) => {
                if !is_simple_concrete_canonical_type(ast, t, depth + 1) {
                    return false;
                }
            }
            ArgView::Value { .. } => {}
            ArgView::Pack(inner) => {
                if !canonical_args_simple_concrete(ast, inner, depth + 1) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// True iff canonical type `q` is built only from concrete builtin types,
/// pointers, references, constant/incomplete arrays, function types,
/// enumerations, and named non-closure classes (rule O-a).
fn is_simple_concrete_canonical_type(ast: &Ast, q: QualType, depth: usize) -> bool {
    if depth >= UNWRAP_BOUND {
        return false;
    }
    let cq = ast.types.canonical(q);
    match ast.types.view(cq.ty()) {
        TypeView::Builtin(b) => !matches!(
            b,
            BuiltinType::Dependent
                | BuiltinType::Overload
                | BuiltinType::BoundMember
                | BuiltinType::BuiltinFn
                | BuiltinType::Error
        ),
        TypeView::Pointer(x)
        | TypeView::LValueRef(x)
        | TypeView::RValueRef(x)
        | TypeView::IncompleteArray(x) => is_simple_concrete_canonical_type(ast, x, depth + 1),
        TypeView::ConstantArray(a) => is_simple_concrete_canonical_type(ast, a.elem, depth + 1),
        TypeView::QualifiedArray { base, .. } => {
            is_simple_concrete_canonical_type(ast, QualType::new(base, 0), depth + 1)
        }
        TypeView::Function(p) => {
            is_simple_concrete_canonical_type(ast, p.ret(), depth + 1)
                && ast
                    .types
                    .params(&p)
                    .iter()
                    .all(|&param| is_simple_concrete_canonical_type(ast, param, depth + 1))
        }
        TypeView::Enum(_) => true,
        TypeView::Record(r) => {
            if is_closure_record(ast, r) || ast.decls.get(ast.first(r)).name().is_empty() {
                return false;
            }
            if let Some((_, spec)) = ast.spec_info(r) {
                return canonical_args_simple_concrete(ast, spec.args, depth + 1);
            }
            true
        }
        _ => false,
    }
}

/// Rule R3 / S3: true iff `e` is a function-name use (an unresolved or
/// dependent name, a `DeclRefExpr`/`MemberExpr` naming a function or function
/// template, or any expression of type `QualType::OVERLOAD`).
fn is_fn_name_use(ast: &Ast, e: ExprId) -> bool {
    let n = ast.exprs.get(e);
    if n.ty() == QualType::OVERLOAD {
        return true;
    }
    match n.kind() {
        ExprKind::UnresolvedLookupExpr
        | ExprKind::UnresolvedMemberExpr
        | ExprKind::DependentScopeDeclRefExpr
        | ExprKind::CXXDependentScopeMemberExpr
        | ExprKind::CXXSpliceExpr
        | ExprKind::RecoveryExpr
        | ExprKind::OpaqueValueExpr
        | ExprKind::PseudoObjectExpr => true,
        ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
            let dk = ast.decls.get(ast.exprs.decl(e)).kind();
            dk.is_function() || dk == DeclKind::FunctionTemplate
        }
        _ => false,
    }
}

/// When `q` (under references and type sugar) is an array type `P'[N]` (or
/// `P'[]`), returns `(P', bound_expr)` for rule S1 (`[temp.deduct.call]/1`).
fn array_param_elem_and_bound(ast: &Ast, mut q: QualType) -> Option<(QualType, Option<ExprId>)> {
    for _ in 0..UNWRAP_BOUND {
        match ast.types.view(q.ty()) {
            TypeView::ConstantArray(a) => return Some((a.elem, a.size_expr)),
            TypeView::IncompleteArray(elem) => return Some((elem, None)),
            TypeView::VariableArray { elem, size } => return Some((elem, Some(size))),
            TypeView::DependentSizedArray { elem, size } => {
                let bound = match size {
                    ExprOperand::Expr(e) => Some(e),
                    ExprOperand::Profile(p) => ast.types.profile_expr(p),
                };
                return Some((elem, bound));
            }
            TypeView::QualifiedArray { base, .. } => q = QualType::new(base, 0),
            TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::Paren(x)
            | TypeView::Elaborated { named: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::ExtQual { base: x, .. } => q = x,
            _ => return None,
        }
    }
    None
}

/// When `ty` (under references/sugar) is `std::initializer_list<P'>`, returns
/// the element type `P'` against which a braced-init-list argument can deduce
/// template parameters (`[temp.deduct.call]/1`, `[temp.deduct.type]/5.7`).
fn std_initializer_list_elem_type(ast: &Ast, mut q: QualType) -> Option<QualType> {
    for _ in 0..UNWRAP_BOUND {
        match ast.types.view(q.ty()) {
            TypeView::TemplateSpecialization { name, args, .. } => {
                let tmpl = resolve_template_name(ast, name)?;
                if ast.is_std_named(tmpl, "initializer_list")
                    && let Some(ArgView::Type(elem)) =
                        ast.types.args(args).first().map(TemplateArg::view)
                {
                    return Some(elem);
                }
                return None;
            }
            TypeView::Record(r) => {
                if ast.is_std_named(r, "initializer_list")
                    && let Some((_, spec)) = ast.spec_info(r)
                    && let Some(ArgView::Type(elem)) =
                        ast.types.args(spec.args).first().map(TemplateArg::view)
                {
                    return Some(elem);
                }
                return None;
            }
            TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::Paren(x)
            | TypeView::Elaborated { named: x, .. }
            | TypeView::Using { underlying: x, .. }
            | TypeView::Typedef { underlying: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::ExtQual { base: x, .. } => q = x,
            _ => return None,
        }
    }
    None
}

fn unwrap_using_shadow(ast: &Ast, mut d: DeclId) -> DeclId {
    for _ in 0..UNWRAP_BOUND {
        if matches!(
            ast.decls.get(d).kind(),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
        ) && let Some(t) = ast.using_target(d)
            && t != d
        {
            d = t;
            continue;
        }
        break;
    }
    d
}

/// Collects template parameters deducible from a function template declaration's
/// full signature (parameter types and return type, `[temp.deduct.decl]`), used
/// for explicit specializations, explicit instantiations, and friend
/// specializations.
fn collect_deducible_from_fn_decl(ast: &Ast, ft_ent: DeclId) -> FxHashSet<(u16, u16)> {
    let mut out = FxHashSet::default();
    let Some(pat_fn) = fn_decl_of_any(ast, ft_ent) else { return out };
    if let Some(fty) = ast.decls.get(pat_fn).ty()
        && let TypeView::Function(p) = ast.types.view(fty.ty())
    {
        collect_deducible_in_type(ast, p.ret(), &mut out, 0);
    }
    let Some(fd) = ast.decls.function(pat_fn) else { return out };
    for p in ast.lists.iter::<DeclId>(fd.params) {
        if let Some(ty) = ast.decls.get(p).ty() {
            collect_deducible_in_type(ast, ty, &mut out, 0);
        }
    }
    out
}

/// Collects template parameters `(depth, index)` that appear in deducible
/// positions of pattern type `q` (`[temp.deduct.type]/5`). Non-deduced
/// contexts (nested-name-specifiers, `decltype`, non-trivial NTTP expressions)
/// are intentionally skipped so we never over-approximate deducibility.
fn collect_deducible_in_type(
    ast: &Ast,
    q: QualType,
    out: &mut FxHashSet<(u16, u16)>,
    depth: usize,
) {
    if depth > UNWRAP_BOUND {
        return;
    }
    match ast.types.view(q.ty()) {
        TypeView::TemplateTypeParm(d) => {
            if let Some(tp) = ast.template_parm(d) {
                out.insert((tp.depth, tp.index));
            }
        }
        TypeView::CanonTemplateTypeParm { depth: d, index, .. } => {
            out.insert((d as u16, index as u16));
        }
        TypeView::Pointer(x)
        | TypeView::LValueRef(x)
        | TypeView::RValueRef(x)
        | TypeView::IncompleteArray(x)
        | TypeView::Paren(x)
        | TypeView::Complex(x)
        | TypeView::Atomic(x)
        | TypeView::ExtQual { base: x, .. }
        | TypeView::PackExpansion { pattern: x, .. }
        | TypeView::Attributed { modified: x, .. }
        | TypeView::Decayed { original: x, .. }
        | TypeView::Using { underlying: x, .. }
        | TypeView::Elaborated { named: x, .. } => {
            collect_deducible_in_type(ast, x, out, depth + 1);
        }
        TypeView::QualifiedArray { base, .. } => {
            collect_deducible_in_type(ast, QualType::new(base, 0), out, depth + 1);
        }
        TypeView::ConstantArray(a) => {
            collect_deducible_in_type(ast, a.elem, out, depth + 1);
            if let Some(e) = a.size_expr {
                collect_deducible_nttp_expr(ast, e, out);
            }
        }
        TypeView::DependentSizedArray { elem, size } => {
            collect_deducible_in_type(ast, elem, out, depth + 1);
            if let ExprOperand::Expr(e) = size {
                collect_deducible_nttp_expr(ast, e, out);
            }
        }
        TypeView::MemberPointer { pointee, class } => {
            collect_deducible_in_type(ast, pointee, out, depth + 1);
            collect_deducible_in_type(ast, QualType::new(class, 0), out, depth + 1);
        }
        TypeView::Function(p) => {
            collect_deducible_in_type(ast, p.ret(), out, depth + 1);
            for &param in ast.types.params(&p) {
                collect_deducible_in_type(ast, param, out, depth + 1);
            }
        }
        TypeView::TemplateSpecialization { name, args, alias, underlying } => {
            if alias {
                if let Some(u) = underlying {
                    collect_deducible_in_type(ast, u, out, depth + 1);
                }
            } else {
                collect_deducible_template_name(ast, name, out);
                collect_deducible_in_args(ast, args, out, depth + 1);
            }
        }
        TypeView::Typedef { underlying, .. } => {
            collect_deducible_in_type(ast, underlying, out, depth + 1);
        }
        _ => {}
    }
}

fn collect_deducible_template_name(
    ast: &Ast,
    mut tn: TemplateNameId,
    out: &mut FxHashSet<(u16, u16)>,
) {
    for _ in 0..UNWRAP_BOUND {
        match ast.types.template_name_view(tn) {
            TemplateName::TemplateTemplateParm { depth, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                out.insert((depth as u16, index as u16));
                break;
            }
            TemplateName::Qualified { underlying, .. } | TemplateName::Using { underlying, .. } => {
                tn = underlying;
            }
            _ => break,
        }
    }
}

fn collect_deducible_in_args(
    ast: &Ast,
    args: ArgListId,
    out: &mut FxHashSet<(u16, u16)>,
    depth: usize,
) {
    if depth > UNWRAP_BOUND {
        return;
    }
    for &a in ast.types.args(args) {
        match a.view() {
            ArgView::Type(q) => collect_deducible_in_type(ast, q, out, depth + 1),
            ArgView::Expr { expr, .. } => collect_deducible_nttp_expr(ast, expr, out),
            ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                collect_deducible_template_name(ast, tn, out);
            }
            ArgView::Pack(inner) => collect_deducible_in_args(ast, inner, out, depth + 1),
            ArgView::Profile(_) | ArgView::Value { .. } | ArgView::Null => {}
        }
    }
}

fn collect_deducible_nttp_expr(ast: &Ast, mut e: ExprId, out: &mut FxHashSet<(u16, u16)>) {
    for _ in 0..UNWRAP_BOUND {
        let k = ast.exprs.get(e).kind();
        if matches!(k, ExprKind::ParenExpr | ExprKind::ConstantExpr) || k.is_cast() {
            e = ast.exprs.operand(e);
            continue;
        }
        break;
    }
    if ast.exprs.get(e).kind() == ExprKind::DeclRefExpr {
        let d = ast.exprs.decl(e);
        if ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm
            && let Some(tp) = ast.template_parm(d)
        {
            out.insert((tp.depth, tp.index));
        }
    }
}
