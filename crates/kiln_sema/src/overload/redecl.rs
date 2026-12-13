//! Which previous declaration a function declaration redeclares
//! ([basic.scope.scope]/4, [over.load]; clang's `IsOverload`), so that
//! declarations that do not correspond declare overloads
//! (spec/sema-overload.md §2).

use kiln_ast::decl::{DeclFlags, DeclKind, FnStorage, PayloadClass};
use kiln_ast::templates::is_template_kind;
use kiln_ast::types::{CallConv, DepthShift, FuncInfo, ProfileRemap, Quals, RefQual};
use kiln_ast::{DeclId, ExprId, QualType, TemplateParamListId};

use crate::Sema;
use crate::lookup::is_tag_kind;

/// The new declaration being matched against previous ones.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent facts of one declaration")]
pub(crate) struct NewFn {
    /// Its (declared) function type.
    pub ty: QualType,
    /// Declared `static` (a member function).
    pub is_static: bool,
    /// Its template head, for a function template.
    pub head: Option<TemplateParamListId>,
    /// Its trailing requires-clause.
    pub requires: Option<ExprId>,
    /// Its `enable_if` conditions (`Sema::enable_if_list`).
    pub enable_if: kiln_ast::ids::ListId,
    /// Compare under the member using-declaration rules (clang's
    /// `UseMemberUsingDeclRules`, [namespace.udecl]/14): the return types
    /// of function templates do not take part.
    pub member_using: bool,
    /// Some parameter has `pass_object_size` (clang `IsOverload`: a
    /// function with such parameters and one without do not correspond;
    /// WP-803).
    pub pass_object_size: bool,
    /// Its first parameter is an explicit object parameter (P0847).
    pub explicit_object: bool,
}

impl Sema<'_, '_> {
    /// Picks, among the declarations `cands` found by redeclaration lookup
    /// (declaration order), the one the new function declaration `new`
    /// redeclares: the newest function (or the latest pattern of a
    /// function template) that corresponds to it; else the newest
    /// non-function entity of that name (a conflict); else none (`new`
    /// declares an overload). A corresponding declaration that is invalid
    /// is not on any redeclaration chain: the newest valid one is preferred
    /// and an invalid one is returned only when no valid one corresponds
    /// (the caller then makes `new` silently invalid, clang's
    /// `MergeFunctionDecl` "if the old declaration is invalid, just give
    /// up here").
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub(crate) fn pick_prev_function(&mut self, cands: &[DeclId], new: NewFn) -> Option<DeclId> {
        self.pick_prev_function_dir(cands, new, false)
    }

    /// [`Self::pick_prev_function`] scanning `cands` in first-declaration order
    /// (first match wins): qualified namespace lookup (`LookupQualifiedName` +
    /// `CheckFunctionDeclaration`) sees both a namespace and its inline
    /// namespace set in order of first declaration, and clang binds to the
    /// first corresponding declaration ([dcl.meaning]/1, [namespace.qual]).
    #[cfg_attr(feature = "op-stats", track_caller)]
    pub(crate) fn pick_prev_function_first(
        &mut self,
        cands: &[DeclId],
        new: NewFn,
    ) -> Option<DeclId> {
        self.pick_prev_function_dir(cands, new, true)
    }

    #[cfg_attr(feature = "op-stats", track_caller)]
    fn pick_prev_function_dir(
        &mut self,
        cands: &[DeclId],
        new: NewFn,
        first: bool,
    ) -> Option<DeclId> {
        #[cfg(feature = "op-stats")]
        let (at, before) =
            (std::panic::Location::caller(), crate::templ::deduce_stats::prev_begin());
        let r = self.pick_prev_function_in(cands, new, first);
        #[cfg(feature = "op-stats")]
        {
            let scope = cands.first().and_then(|&d| self.ast.decls.get(d).ctx());
            let scope = scope.map_or_else(|| "-".to_owned(), |c| format!("{:?}", self.kind_of(c)));
            if cands.len() >= 32 {
                let name = self.decl_name_str(self.ast.decls.get(cands[0]).name());
                let head = if new.head.is_some() { "template" } else { "function" };
                crate::templ::deduce_stats::tally("prev-long", format!("{scope} {head} {name}"));
            }
            crate::templ::deduce_stats::prev_end(at, &scope, cands.len(), before);
        }
        r
    }

    fn pick_prev_function_in(
        &mut self,
        cands: &[DeclId],
        new: NewFn,
        first: bool,
    ) -> Option<DeclId> {
        let mut other = None;
        let mut invalid = None;
        let mut found = |s: &Self, d: DeclId| {
            if s.ast.decls.get(d).has(DeclFlags::INVALID) {
                invalid = invalid.or(Some(d));
                false
            } else {
                true
            }
        };
        let len = cands.len();
        for i in 0..len {
            let d = if first { cands[i] } else { cands[len - 1 - i] };
            // The position of a hit; cleared below when there is none.
            #[cfg(feature = "op-stats")]
            crate::templ::deduce_stats::prev_hit(Some(i));
            #[cfg(not(feature = "op-stats"))]
            let _ = i;
            let k = self.kind_of(d);
            // A dependent using-declarator (`using T::f;`) is checked
            // against the class's functions only at instantiation
            // ([namespace.udecl]/14; clang's `CheckUsingShadowDecl`).
            if is_tag_kind(k) || k == DeclKind::UnresolvedUsingValue {
                continue;
            }
            if is_template_kind(k) {
                if new.head.is_none() {
                    continue;
                }
                let Some(p) = self.pattern_of(d).map(|p| self.ast.latest(p)) else { continue };
                if k == DeclKind::FunctionTemplate {
                    let head = self.ast.template_info(d).map(|i| i.params);
                    if self.fn_corresponds(p, head, new) && found(self, p) {
                        return Some(p);
                    }
                } else if other.is_none() {
                    other = Some(p);
                }
                continue;
            }
            if new.head.is_some() {
                continue;
            }
            if k.payload() == PayloadClass::Function {
                if self.fn_corresponds(d, None, new) && found(self, d) {
                    return Some(d);
                }
            } else if other.is_none() {
                other = Some(d);
            }
        }
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::prev_hit(None);
        invalid.or(other)
    }

    /// Whether function `old` (with template head `old_head`) and `new`
    /// correspond ([basic.scope.scope]/4): same parameter-type-lists,
    /// object parameters and trailing requires-clauses, and for templates
    /// the same return type and equivalent template heads
    /// ([temp.over.link]/6).
    pub(crate) fn fn_corresponds(
        &mut self,
        old: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
    ) -> bool {
        let r = self.fn_corresponds_in(old, old_head, new, false);
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::compared(r);
        r
    }

    /// Read-only shifted [`Self::fn_corresponds`]: compares `old` (at
    /// `shift.target`) with `new` (at `shift.source`) without allocating AST
    /// types, expressions, or declarations (WP-5193). Returns `false` if `new`
    /// references any template parameter in `shift.target..shift.source`.
    pub(crate) fn fn_corresponds_shifted(
        &mut self,
        old: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        shift: DepthShift,
    ) -> bool {
        if !shift.is_active() {
            return self.fn_corresponds(old, old_head, new);
        }
        let Some(oty) = self.ast.decls.get(old).ty() else { return false };
        let (Some(po), Some(pn)) =
            (self.ast.types.proto(oty).copied(), self.ast.types.proto(new.ty).copied())
        else {
            return true;
        };
        let old_params = self.ast.types.params(&po).to_vec();
        let new_params = self.ast.types.params(&pn).to_vec();
        let old_eo = self.has_explicit_object(old);
        let ((oo, ao), (on, an)) =
            (split(&old_params, old_eo), split(&new_params, new.explicit_object));
        if ao.len() != an.len()
            || po.info().variadic() != pn.info().variadic()
            || ao.iter().zip(an).any(|(&x, &y)| !self.types_equivalent_shifted(x, y, shift))
        {
            return false;
        }
        let old_static =
            self.ast.decls.function(old).is_some_and(|f| f.spec.storage() == FnStorage::Static);
        let both_non_static =
            self.kind_of(old) == DeclKind::CXXMethod && !old_static && !new.is_static;
        if oo.is_some() || on.is_some() {
            let eo_ok = match (oo, on) {
                (Some(x), Some(y)) => self.types_equivalent_shifted(x, y, shift),
                _ => self.object_params_correspond(old, (oo, po.info()), (on, pn.info())),
            };
            if both_non_static && !eo_ok {
                return false;
            }
        } else if both_non_static
            && (po.info().this_quals() - Quals::RESTRICT
                != pn.info().this_quals() - Quals::RESTRICT
                || po.info().ref_qual() != pn.info().ref_qual())
        {
            return false;
        }
        match (old_head, new.head) {
            (None, None) => {}
            (Some(_), Some(_)) => {
                if !new.member_using {
                    let oret = self
                        .declared_fn_type(old)
                        .and_then(|t| self.ast.types.proto(t).map(kiln_ast::types::FuncProto::ret))
                        .unwrap_or(po.ret());
                    if !self.types_equivalent_shifted(oret, pn.ret(), shift) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
        let old_req = self.ast.templates.trailing_requires.get(old).copied();
        if !old_head.zip(new.head).is_none_or(|(a, b)| self.heads_equivalent_shifted(a, b, shift))
            || !self.opt_exprs_equivalent_shifted(old_req, new.requires, shift)
        {
            return false;
        }
        self.same_enable_if_shifted(old, new.enable_if, shift)
            && self.ast.pass_object_size_params(old).is_empty() != new.pass_object_size
    }

    /// Read-only shifted [`Self::same_ignoring_exc_spec`] (WP-5193).
    pub(crate) fn same_ignoring_exc_spec_shifted(
        &self,
        a: QualType,
        b: QualType,
        shift: DepthShift,
    ) -> bool {
        let t = &self.ast.types;
        let (Some(pa), Some(pb)) = (t.proto(a).copied(), t.proto(b).copied()) else {
            return false;
        };
        let plain = |i: FuncInfo| {
            i.with_noreturn(false)
                .with_cc(CallConv::Default)
                .with_no_caller_saved_regs(false)
                .with_sme(0)
                .with_trailing_return(false)
        };
        if plain(pa.info()) != plain(pb.info()) {
            return false;
        }
        let ra = t.params(&pa);
        let rb = t.params(&pb);
        if ra.len() != rb.len() {
            return false;
        }
        self.types_equivalent_shifted(pa.ret(), pb.ret(), shift)
            && ra.iter().zip(rb).all(|(&x, &y)| self.types_equivalent_shifted(x, y, shift))
    }

    /// The member function among `cands` (redeclaration lookup in the
    /// class, declaration order; conversion functions included) that the
    /// non-static member function
    /// `new` would correspond to but for its ref-qualifier: same
    /// parameter-type-list, template head and requires-clause, ref-
    /// qualifiers differing with one of them absent ([over.load]/2.3 of
    /// C++20; clang `IsOverload`'s `DiagnoseInconsistentRefQualifiers`).
    /// Neither has an explicit object parameter; cv-qualifiers are not
    /// compared (the caller does, by language mode).
    pub(crate) fn ref_qualifier_mix_prev(
        &mut self,
        cands: &[DeclId],
        new: NewFn,
    ) -> Option<DeclId> {
        for &d in cands {
            let k = self.kind_of(d);
            let (p, head) = if k == DeclKind::FunctionTemplate {
                if new.head.is_none() {
                    continue;
                }
                let Some(p) = self.pattern_of(d) else { continue };
                (p, self.ast.template_info(d).map(|i| i.params))
            } else if matches!(k, DeclKind::CXXMethod | DeclKind::CXXConversion)
                && new.head.is_none()
            {
                (d, None)
            } else {
                continue;
            };
            if !matches!(self.kind_of(p), DeclKind::CXXMethod | DeclKind::CXXConversion)
                || self.has_explicit_object(p)
                || self.ast.decls.get(p).has(DeclFlags::INVALID)
            {
                continue;
            }
            if self.fn_corresponds_in(p, head, new, true) {
                return Some(p);
            }
        }
        None
    }

    /// `ref_mix`: compare as [`Sema::ref_qualifier_mix_prev`] does
    /// (object parameters ignored but for a ref-qualifier present on
    /// exactly one side) instead of requiring corresponding ones.
    fn fn_corresponds_in(
        &mut self,
        old: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        ref_mix: bool,
    ) -> bool {
        // The parameters are those of the declared type, whose return type
        // only differs from it when deduced: that is formed (interned)
        // only for the template return-type comparison below (WP-657).
        let Some(oty) = self.ast.decls.get(old).ty() else { return false };
        let t = &self.ast.types;
        let (Some(po), Some(pn)) = (t.proto(oty).copied(), t.proto(new.ty).copied()) else {
            // A non-prototype (error) type: treat as the same entity.
            return true;
        };
        let (ao, an) = (t.params(&po), t.params(&pn));
        // An explicit object parameter is the object parameter, not part
        // of the non-object-parameter-type-list ([basic.scope.scope]/4).
        let old_eo = self.has_explicit_object(old);
        let ((oo, ao), (on, an)) = (split(ao, old_eo), split(an, new.explicit_object));
        if ao.len() != an.len()
            || po.info().variadic() != pn.info().variadic()
            || ao.iter().zip(an).any(|(x, y)| !t.same_type(*x, *y))
        {
            return false;
        }
        let old_static =
            self.ast.decls.function(old).is_some_and(|f| f.spec.storage() == FnStorage::Static);
        let both_non_static =
            self.kind_of(old) == DeclKind::CXXMethod && !old_static && !new.is_static;
        if oo.is_some() || on.is_some() {
            if ref_mix
                || (both_non_static
                    && !self.object_params_correspond(old, (oo, po.info()), (on, pn.info())))
            {
                return false;
            }
        } else if ref_mix {
            // Conversion functions are non-static members too (only
            // compared here; their redeclarations match by type).
            let both_non_static =
                both_non_static || (self.kind_of(old) == DeclKind::CXXConversion && !new.is_static);
            let (ro, rn) = (po.info().ref_qual(), pn.info().ref_qual());
            if !both_non_static || ro == rn || (ro != RefQual::None && rn != RefQual::None) {
                return false;
            }
        } else if both_non_static
            // No overloading on a GNU `__restrict` method qualifier
            // (clang `IsOverloadOrOverrideImpl`'s `removeRestrict`).
            && (po.info().this_quals() - Quals::RESTRICT != pn.info().this_quals() - Quals::RESTRICT
                || po.info().ref_qual() != pn.info().ref_qual())
        {
            return false;
        }
        match (old_head, new.head) {
            (None, None) => {}
            (Some(_), Some(_)) => {
                if !new.member_using {
                    let oret = self
                        .declared_fn_type(old)
                        .and_then(|t| self.ast.types.proto(t).map(kiln_ast::types::FuncProto::ret))
                        .unwrap_or(po.ret());
                    if !self.ast.types.same_type(oret, pn.ret()) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
        let old_req = self.ast.templates.trailing_requires.get(old).copied();
        let direct = old_head.zip(new.head).is_none_or(|(a, b)| self.heads_equivalent(a, b))
            && self.opt_exprs_equivalent(old_req, new.requires);
        if !direct && !self.fn_corresponds_constraints_fallback(old, old_head, new, old_req) {
            return false;
        }
        self.same_enable_if(old, new.enable_if)
            && self.ast.pass_object_size_params(old).is_empty() != new.pass_object_size
    }

    /// Fallback constraint comparison for [`Self::fn_corresponds_in`] when
    /// direct comparison failed: rejects mismatched constraint slots upfront,
    /// tries read-only depth-shifted + remapped comparison for both
    /// `pending_friend_cmp` and `member_constraints`, and only substitutes as
    /// a last resort when expression shapes are compatible (WP-1145, WP-5193).
    fn fn_corresponds_constraints_fallback(
        &mut self,
        old: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        old_req: Option<ExprId>,
    ) -> bool {
        if old_req.is_some() != new.requires.is_some()
            || !old_head.zip(new.head).is_none_or(|(a, b)| self.heads_same_constraint_slots(a, b))
        {
            return false;
        }
        if self.pending_friend_cmp.is_some() && self.try_pending_friend_cmp(old_head, new, old_req)
        {
            return true;
        }
        let Some(x) = old_head.and_then(|_| self.template_of(old)) else { return false };
        if (!self.inst.stack.is_empty() && !self.instantiating_friend_template)
            || !self.inst.concepts.member_constraints.contains_key(&x)
        {
            return false;
        }
        // Two enclosing-dependent friend templates instantiated inside the
        // same specialization both carry unsubstituted pattern constraints at
        // the pattern's depth, already compared directly above (WP-5207).
        if self.instantiating_friend_template
            && self.friend_template_apart
            && self.ast.templates.member_like_friend.get(x).copied() == Some(self.ctx)
        {
            return false;
        }
        self.try_member_constraints_cmp(x, old_head, new, old_req)
    }

    fn pending_friend_parm_remap(&self, new: NewFn, target_depth: u16) -> Vec<(DeclId, QualType)> {
        let Some(pending) = &self.pending_friend_cmp else { return Vec::new() };
        if !self.ast.templates.trailing_requires.contains(pending.pattern) {
            return Vec::new();
        }
        let new_head_depth = new.head.map_or(0, |h| self.ast.templates.param_list(h).depth);
        if target_depth != new_head_depth {
            return Vec::new();
        }
        let Some(fd) = self.ast.decls.function(pending.pattern) else { return Vec::new() };
        let Some(pn) = self.ast.types.proto(new.ty) else { return Vec::new() };
        let old_ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(fd.params).collect();
        let new_ps = self.ast.types.params(pn);
        if old_ps.len() != new_ps.len() {
            return Vec::new();
        }
        let max_depth = u32::from(pending.old_depth);
        let mut out = Vec::new();
        for (p, &sub_ty) in old_ps.into_iter().zip(new_ps) {
            let Some(orig_ty) = self.ast.decls.get(p).ty() else { continue };
            if !self.type_names_enclosing(orig_ty, max_depth, &[], 0) {
                continue;
            }
            let mapped = if self.ast.types.is_reference(sub_ty) || self.ast.types.is_array(sub_ty) {
                sub_ty
            } else {
                QualType::new(sub_ty.ty(), sub_ty.quals_bits() | orig_ty.quals_bits())
            };
            out.push((p, mapped));
        }
        out
    }

    fn try_pending_friend_cmp(
        &mut self,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        old_req: Option<ExprId>,
    ) -> bool {
        let Some(old_depth) = self.pending_friend_cmp.as_ref().map(|p| p.old_depth) else {
            return false;
        };
        let target_depth = old_head.map_or(0, |h| self.ast.templates.param_list(h).depth);
        let shift = DepthShift::new(target_depth, old_depth);
        let roots = self.collect_pending_friend_constraints();
        let decl_map = self
            .pending_friend_cmp
            .as_ref()
            .map(|p| self.collect_enclosing_decl_remap(&p.pairs, &roots))
            .unwrap_or_default();
        let parm_types = self.pending_friend_parm_remap(new, target_depth);
        let remap = ProfileRemap { decls: &decl_map, parms: &parm_types, type_args: &[] };
        if (shift.is_active() || !remap.is_empty())
            && old_head.zip(new.head).is_none_or(|(a, b)| {
                self.heads_equivalent_constraints_shifted_remapped(a, b, shift, remap)
            })
            && self.opt_exprs_equivalent_shifted_remapped(old_req, new.requires, shift, remap)
        {
            return true;
        }
        if self.pending_friend_cmp_needs_subst(&decl_map, &parm_types)
            && self.constraints_shape_compatible(old_head, old_req, new.head, new.requires)
        {
            return self.with_pending_friend_cmp_constraints(|s| {
                old_head.zip(new.head).is_none_or(|(a, b)| s.heads_equivalent(a, b))
                    && s.opt_exprs_equivalent(old_req, new.requires)
            });
        }
        false
    }

    fn try_member_constraints_readonly(
        &self,
        x: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        old_req: Option<ExprId>,
    ) -> Option<bool> {
        let (pt, outer) = self.inst.concepts.member_constraints.get(&x)?;
        let pt = *pt;
        let pt_head = self.ast.template_info(pt)?.params;
        let pt_pat = self.pattern_of(pt).unwrap_or(pt);
        let pt_trailing = self.ast.templates.trailing_requires.get(pt_pat).copied();
        let pt_depth = self.ast.templates.param_list(pt_head).depth;
        let new_depth = self.pending_friend_cmp.as_ref().map_or_else(
            || new.head.map_or(0, |h| self.ast.templates.param_list(h).depth),
            |p| p.old_depth,
        );
        let mut old_roots = Vec::new();
        self.collect_param_list_constraints(pt_head, &mut old_roots, 0);
        old_roots.extend(pt_trailing);
        let pairs = self
            .ast
            .decls
            .lexical_ctx(x)
            .or_else(|| self.ast.decls.get(x).ctx())
            .map(|ctx| self.inst_context_pairs(ctx))
            .unwrap_or_default();
        let old_decl_map = self.collect_enclosing_decl_remap(&pairs, &old_roots);
        let old_unmapped = self.exprs_have_unmapped_enclosing_ref(&old_roots, &old_decl_map);
        let old_has_tparam = self.constraints_name_enclosing_tparam(pt_head, pt_trailing);
        if self.pending_friend_cmp.is_none() && pt_depth >= new_depth {
            let old_type_args = if old_has_tparam {
                self.collect_enclosing_type_arg_remap(outer, pt_depth)
            } else {
                Vec::new()
            };
            let shift = DepthShift::new(new_depth, pt_depth);
            let remap =
                ProfileRemap { decls: &old_decl_map, parms: &[], type_args: &old_type_args };
            if new.head.zip(old_head).is_none_or(|(a, b)| {
                self.heads_equivalent_constraints_shifted_remapped(a, b, shift, remap)
            }) && self.opt_exprs_equivalent_shifted_remapped(new.requires, old_req, shift, remap)
            {
                return Some(true);
            }
            if !old_unmapped && !old_has_tparam {
                return Some(false);
            }
        } else if !old_unmapped
            && !old_has_tparam
            && new_depth >= pt_depth
            && (old_decl_map.is_empty()
                || self.pending_friend_cmp.as_ref().is_some_and(|p| p.pairs == pairs))
        {
            let shift = DepthShift::new(pt_depth, new_depth);
            let roots = self.collect_pending_friend_constraints();
            let new_decl_map = self
                .pending_friend_cmp
                .as_ref()
                .map(|p| self.collect_enclosing_decl_remap(&p.pairs, &roots))
                .unwrap_or_default();
            let parm_types = self.pending_friend_parm_remap(new, pt_depth);
            let same_enclosing = !old_decl_map.is_empty();
            let remap = ProfileRemap {
                decls: if same_enclosing { &[] } else { &new_decl_map },
                parms: &parm_types,
                type_args: &[],
            };
            if old_head.zip(new.head).is_none_or(|(a, b)| {
                self.heads_equivalent_constraints_shifted_remapped(a, b, shift, remap)
            }) && self.opt_exprs_equivalent_shifted_remapped(old_req, new.requires, shift, remap)
            {
                return Some(true);
            }
            if !self.pending_friend_cmp_needs_subst(&new_decl_map, &parm_types) {
                return Some(false);
            }
        }
        None
    }

    fn try_member_constraints_cmp(
        &mut self,
        x: DeclId,
        old_head: Option<TemplateParamListId>,
        new: NewFn,
        old_req: Option<ExprId>,
    ) -> bool {
        if let Some(ans) = self.try_member_constraints_readonly(x, old_head, new, old_req) {
            return ans;
        }
        if !self.constraints_shape_compatible(old_head, old_req, new.head, new.requires) {
            return false;
        }
        // A member template of a class template specialization keeps its
        // pattern's constraints, whose own parameters are deeper than an
        // out-of-line redeclaration's (`template<> template<class U> void
        // A<short>::f(U) requires C<U>;`, [temp.expl.spec]/16): compare them
        // substituted. So does a deferred friend member template instantiated
        // with its class (`template <C U> friend int A<T>::f(U);` in W<T>
        // naming A<int>::f, [temp.friend]/1, WP-1145).
        let rb = self.expr_rollback_mark();
        let mut cmp = self.member_cmp_constraints(x);
        if cmp.is_empty() {
            self.try_rollback_exprs(&rb);
            return false;
        }
        for (&k, &v) in &self.friend_cmp_constraints {
            cmp.entry(k).or_insert(v);
        }
        let pending_shift = self.pending_friend_cmp.as_ref().map(|p| {
            let target_depth = old_head.map_or(0, |h| self.ast.templates.param_list(h).depth);
            DepthShift::new(target_depth, p.old_depth)
        });
        let saved = std::mem::replace(&mut self.friend_cmp_constraints, cmp);
        let ok = match pending_shift {
            Some(shift) if shift.is_active() => {
                old_head
                    .zip(new.head)
                    .is_none_or(|(a, b)| self.heads_equivalent_constraints_shifted(a, b, shift))
                    && self.opt_exprs_equivalent_shifted(old_req, new.requires, shift)
            }
            _ => {
                old_head.zip(new.head).is_none_or(|(a, b)| self.heads_equivalent(a, b))
                    && self.opt_exprs_equivalent(old_req, new.requires)
            }
        };
        self.friend_cmp_constraints = saved;
        self.try_rollback_exprs(&rb);
        ok
    }

    /// [basic.scope.scope]/4.3: the object parameters of two non-static
    /// member functions of the class of `old`, at least one with an
    /// explicit object parameter (each side: the explicit object
    /// parameter's type, else `None` and the implicit object member
    /// function's qualifiers), correspond when their types are the same,
    /// or when exactly one is an implicit object member function without
    /// a ref-qualifier and the types are the same after removing
    /// references (`void f();` and `void f(this S&&);` correspond).
    fn object_params_correspond(
        &mut self,
        old: DeclId,
        a: (Option<QualType>, FuncInfo),
        b: (Option<QualType>, FuncInfo),
    ) -> bool {
        let t = &self.ast.types;
        let (explicit, info) = match (a, b) {
            ((Some(x), _), (Some(y), _)) => return t.same_type(x, y),
            ((Some(x), _), (None, i)) | ((None, i), (Some(x), _)) => (x, i),
            _ => return true,
        };
        let refq = match t.canonical_kind(explicit) {
            kiln_ast::types::TypeKind::LValueRef => RefQual::LValue,
            kiln_ast::types::TypeKind::RValueRef => RefQual::RValue,
            _ => RefQual::None,
        };
        // Sugared: an injected-class-name type names its class only
        // before canonicalization.
        let obj = if refq == RefQual::None {
            explicit
        } else {
            t.pointee_sugared(explicit).unwrap_or(explicit)
        };
        let Some(cls) = self.ast.decls.get(old).ctx() else { return false };
        let same_class = t.as_record(obj).is_some_and(|r| self.ast.first(r) == self.ast.first(cls))
            || {
                let this = self.this_class_type(cls);
                self.ast.types.same_unqualified(obj, this)
            };
        let t = &self.ast.types;
        let ref_ok = match info.ref_qual() {
            RefQual::None => true,
            RefQual::LValue => refq == RefQual::LValue,
            RefQual::RValue => refq == RefQual::RValue,
        };
        same_class
            && ref_ok
            && t.canonical(obj).quals() - Quals::RESTRICT == info.this_quals() - Quals::RESTRICT
    }

    /// The constraints of member template `x` of a class template
    /// specialization (its pattern's, `member_constraints`) mapped to
    /// their substitution with the specialization's arguments, `x`'s own
    /// parameters retained at their depth there: what an out-of-line
    /// redeclaration of `x` is compared with (clang's
    /// `AreConstraintExpressionsEqual` substituting each side's
    /// enclosing arguments). A constraint that fails to substitute is
    /// left out.
    pub(crate) fn member_cmp_constraints(
        &mut self,
        x: DeclId,
    ) -> kiln_source::fx::FxHashMap<ExprId, ExprId> {
        let Some((pt, outer)) = self.inst.concepts.member_constraints.get(&x).cloned() else {
            return kiln_source::fx::FxHashMap::default();
        };
        self.cmp_constraints_of(x, pt, outer)
    }

    /// [`Self::member_cmp_constraints`] for member `x` whose kept
    /// constraints are those of `pt` with the class's levels `outer`; a
    /// non-template member's are its trailing requires-clause.
    pub(crate) fn cmp_constraints_of(
        &mut self,
        x: DeclId,
        pt: DeclId,
        outer: crate::templ::args::MultiLevelArgs,
    ) -> kiln_source::fx::FxHashMap<ExprId, ExprId> {
        use crate::templ::args::LevelMode;
        let mut m = kiln_source::fx::FxHashMap::default();
        let Some(ctx) = self.ast.decls.get(x).ctx() else { return m };
        let is_template = self.ast.template_info(pt).is_some();
        let mut cs = self.associated_constraints(pt);
        if !is_template {
            cs.extend(self.ast.templates.trailing_requires.get(pt).copied());
        }
        let mut levels = outer;
        if is_template {
            levels.push(kiln_ast::ids::ArgListId::EMPTY, pt, LevelMode::Retain);
        }
        let pairs = self.inst_context_pairs(ctx);
        let loc = self.ast.decls.get(x).loc();
        let func = if is_template { self.templated_function(pt) } else { Some(pt) };
        let fparams: Vec<DeclId> = func
            .filter(|&f| self.ast.templates.trailing_requires.contains(f))
            .and_then(|f| self.ast.decls.function(f))
            .map(|f| self.ast.lists.iter::<DeclId>(f.params).collect())
            .unwrap_or_default();
        let kind = crate::templ::stack::FrameKind::ConstraintSubstitution;
        let _ = self.in_sfinae(kind, x, None, loc, |s| {
            s.in_inst_context(ctx, |s| {
                let mut sub = crate::templ::subst::Substituter::new(s, &levels);
                sub.map_contexts(&pairs);
                // A trailing requires-clause naming the function's
                // parameters (`requires (sizeof(u) > 1)`): parameters
                // with the substituted types stand for them, as for the
                // redeclaration's own ([temp.over.link]/5; WP-1146).
                for &p in &fparams {
                    let _ = sub.nested_prototype_param(p, loc);
                }
                for c in cs {
                    if let Ok(e) = sub.expr(c) {
                        m.insert(c, e);
                    }
                }
            });
        });
        m
    }

    /// Runs `f` with `self.friend_cmp_constraints` populated from
    /// `self.pending_friend_cmp` if needed, rolling back any scratch
    /// expressions built for the comparison when no persistent table retains
    /// them (WP-5216).
    pub(crate) fn with_pending_friend_cmp_constraints<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if !self.friend_cmp_constraints.is_empty() || self.pending_friend_cmp.is_none() {
            return f(self);
        }
        let saved_pending = self.pending_friend_cmp.clone();
        let refs_on = self.ast.written_refs.is_on();
        self.ast.written_refs.set_on(false);
        let mark = self.expr_rollback_mark();
        self.ensure_friend_cmp_constraints();
        let out = f(self);
        let saved_cmp = std::mem::take(&mut self.friend_cmp_constraints);
        if self.try_rollback_exprs(&mark) {
            self.pending_friend_cmp = saved_pending;
        } else {
            self.friend_cmp_constraints = saved_cmp;
        }
        self.ast.written_refs.set_on(refs_on);
        out
    }

    /// Lazily populates `self.friend_cmp_constraints` from
    /// `self.pending_friend_cmp` the first time redeclaration matching of an
    /// instantiated friend function template (whose constraints do not depend
    /// on an enclosing template) encounters a prior candidate with
    /// non-identical constraints ([temp.over.link]/6, [temp.friend],
    /// [temp.constr.decl]; WP-4386).
    pub(crate) fn ensure_friend_cmp_constraints(&mut self) {
        let cs = self.collect_pending_friend_constraints();
        let Some(pending) = self.pending_friend_cmp.take() else {
            return;
        };
        if cs.is_empty() {
            return;
        }
        let trailing = self.ast.templates.trailing_requires.get(pending.pattern).copied();
        let loc = self.ast.decls.get(pending.pattern).loc();
        let fparams: Vec<DeclId> = if trailing.is_some() {
            self.ast
                .decls
                .function(pending.pattern)
                .map(|f| self.ast.lists.iter::<DeclId>(f.params).collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let refs_on = self.ast.written_refs.is_on();
        self.ast.written_refs.set_on(false);
        let pattern_nodes = self.ast.written_refs.set_pattern_nodes(false);
        let mut m = kiln_source::fx::FxHashMap::default();
        self.in_inst_context(pending.inst_ctx, |s| {
            let mut scope = crate::scope::Scope::new(crate::scope::ScopeKind::TemplateParams, None);
            for &p in &pending.new_params {
                if let Some(n) = s.ast.decls.get(p).name().as_ident() {
                    scope.locals.push((n, p, crate::scope::Ns::Ordinary));
                }
            }
            s.scopes.push(scope);
            // Save/restore `dependent_depth` so lazy redeclaration substitution
            // sees the same depth (+1 for the friend's own template head)
            // regardless of the caller's nesting depth.
            let prev_dep_depth = s.ast.templates.dependent_depth;
            s.ast.templates.dependent_depth = prev_dep_depth + 1;
            {
                let mut sub = crate::templ::subst::Substituter::new(s, &pending.args);
                sub.record_copy_origins = true;
                sub.map_contexts(&pending.pairs);
                for (&old_p, &new_p) in pending.old_params.iter().zip(&pending.new_params) {
                    sub.locals.insert(old_p, crate::templ::subst::DeclOrPack::Decl(new_p));
                }
                for &p in &fparams {
                    let _ = sub.nested_prototype_param(p, loc);
                }
                for c in cs {
                    if let Ok(e) = sub.expr(c)
                        && sub
                            .sema
                            .ast
                            .exprs
                            .get(e)
                            .deps()
                            .intersects(kiln_ast::expr::ExprDeps::TYPE_VALUE_INST)
                    {
                        m.insert(c, e);
                    }
                }
            }
            s.ast.templates.dependent_depth = prev_dep_depth;
            let _ = s.scopes.pop();
        });
        self.ast.written_refs.set_pattern_nodes(pattern_nodes);
        self.ast.written_refs.set_on(refs_on);
        self.friend_cmp_constraints = m;
    }

    /// True if `a` and `b` have the same parameter kinds, packs, and presence
    /// of constraints (head requires-clauses, parameter constraints, and
    /// nested template template parameter heads; WP-5193). Read-only.
    pub(crate) fn heads_same_constraint_slots(
        &self,
        a: TemplateParamListId,
        b: TemplateParamListId,
    ) -> bool {
        if a == b {
            return true;
        }
        let (la, lb) = (*self.ast.templates.param_list(a), *self.ast.templates.param_list(b));
        let pa = self.ast.lists.iter::<DeclId>(la.params);
        let pb = self.ast.lists.iter::<DeclId>(lb.params);
        if pa.len() != pb.len() || la.requires.is_some() != lb.requires.is_some() {
            return false;
        }
        pa.zip(pb).all(|(x, y)| {
            let (kx, ky) = (self.kind_of(x), self.kind_of(y));
            if kx != ky || self.ttp_kind(x) != self.ttp_kind(y) {
                return false;
            }
            let (ix, iy) = (self.ast.template_parm(x).copied(), self.ast.template_parm(y).copied());
            let (Some(ix), Some(iy)) = (ix, iy) else { return ix.is_none() && iy.is_none() };
            if ix.pack != iy.pack || ix.constraint.is_some() != iy.constraint.is_some() {
                return false;
            }
            if kx == DeclKind::TemplateTemplateParm {
                match (ix.params, iy.params) {
                    (Some(a), Some(b)) => self.heads_same_constraint_slots(a, b),
                    (a, b) => a.is_none() && b.is_none(),
                }
            } else {
                true
            }
        })
    }

    fn strip_transparent_expr(&self, mut e: ExprId) -> ExprId {
        use kiln_ast::expr::ExprKind as K;
        use kiln_ast::ids::RawId;
        for _ in 0..64 {
            let n = *self.ast.exprs.get(e);
            let next = match n.kind() {
                K::ImplicitCastExpr
                | K::ConstantExpr
                | K::MaterializeTemporaryExpr
                | K::CXXBindTemporaryExpr
                | K::ExprWithCleanups => ExprId::from_raw(n.a()),
                K::SubstNonTypeTemplateParmExpr => ExprId::from_raw(n.b()),
                _ => None,
            };
            match next {
                Some(inner) => e = inner,
                None => break,
            }
        }
        e
    }

    fn exprs_shape_compatible(&self, a: ExprId, b: ExprId, depth: u32) -> bool {
        use kiln_ast::expr::ExprKind as K;
        use kiln_ast::ids::RawId;
        if depth > 64 {
            return true;
        }
        let a = self.strip_transparent_expr(a);
        let b = self.strip_transparent_expr(b);
        let (na, nb) = (*self.ast.exprs.get(a), *self.ast.exprs.get(b));
        let (ka, kb) = (na.kind(), nb.kind());
        if ka == K::RequiresExpr || kb == K::RequiresExpr {
            return ka == kb;
        }
        if ka == K::ConceptSpecializationExpr || kb == K::ConceptSpecializationExpr {
            return ka == kb;
        }
        if ka == K::ParenExpr || kb == K::ParenExpr {
            if ka != kb {
                return false;
            }
            return match (ExprId::from_raw(na.a()), ExprId::from_raw(nb.a())) {
                (Some(ia), Some(ib)) => self.exprs_shape_compatible(ia, ib, depth + 1),
                (x, y) => x.is_none() && y.is_none(),
            };
        }
        if ka == K::BinaryOperator && kb == K::BinaryOperator {
            if na.aux() != nb.aux() {
                return false;
            }
            let lhs = match (ExprId::from_raw(na.a()), ExprId::from_raw(nb.a())) {
                (Some(la), Some(lb)) => self.exprs_shape_compatible(la, lb, depth + 1),
                (x, y) => x.is_none() && y.is_none(),
            };
            let rhs = match (ExprId::from_raw(na.b()), ExprId::from_raw(nb.b())) {
                (Some(ra), Some(rb)) => self.exprs_shape_compatible(ra, rb, depth + 1),
                (x, y) => x.is_none() && y.is_none(),
            };
            return lhs && rhs;
        }
        true
    }

    fn opt_exprs_shape_compatible(&self, a: Option<ExprId>, b: Option<ExprId>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => self.exprs_shape_compatible(a, b, 0),
            _ => false,
        }
    }

    fn heads_shape_compatible(&self, a: TemplateParamListId, b: TemplateParamListId) -> bool {
        let (la, lb) = (*self.ast.templates.param_list(a), *self.ast.templates.param_list(b));
        if !self.opt_exprs_shape_compatible(la.requires, lb.requires) {
            return false;
        }
        let pa = self.ast.lists.iter::<DeclId>(la.params);
        let pb = self.ast.lists.iter::<DeclId>(lb.params);
        if pa.len() != pb.len() {
            return false;
        }
        pa.zip(pb).all(|(x, y)| {
            let (Some(ix), Some(iy)) =
                (self.ast.template_parm(x).copied(), self.ast.template_parm(y).copied())
            else {
                return true;
            };
            if !self.opt_exprs_shape_compatible(ix.constraint, iy.constraint) {
                return false;
            }
            if self.kind_of(x) == DeclKind::TemplateTemplateParm
                && let (Some(ia), Some(ib)) = (ix.params, iy.params)
            {
                return self.heads_shape_compatible(ia, ib);
            }
            true
        })
    }

    /// Conservative read-only structural pre-filter before falling back to
    /// constraint substitution (WP-5193): returns `false` only when two
    /// constraint trees have top-level shapes that substitution can never make
    /// equivalent (e.g. `ParenExpr` vs `RequiresExpr`).
    pub(crate) fn constraints_shape_compatible(
        &self,
        old_head: Option<TemplateParamListId>,
        old_req: Option<ExprId>,
        new_head: Option<TemplateParamListId>,
        new_req: Option<ExprId>,
    ) -> bool {
        self.opt_exprs_shape_compatible(old_req, new_req)
            && old_head.zip(new_head).is_none_or(|(a, b)| self.heads_shape_compatible(a, b))
    }

    /// [temp.over.link]/6: equivalent template heads (same kinds, packs,
    /// non-type parameter types, type-constraints and requires-clauses).
    pub(crate) fn heads_equivalent(&self, a: TemplateParamListId, b: TemplateParamListId) -> bool {
        self.heads_equivalent_mode(a, b, DepthShift::NONE, DepthShift::NONE, ProfileRemap::NONE)
    }

    /// Shifted [`Self::heads_equivalent`]: compares `a` (at `shift.target`)
    /// with `b` (at `shift.source`) for both NTTP types and constraints
    /// (WP-5193).
    pub(crate) fn heads_equivalent_shifted(
        &self,
        a: TemplateParamListId,
        b: TemplateParamListId,
        shift: DepthShift,
    ) -> bool {
        self.heads_equivalent_mode(a, b, shift, shift, ProfileRemap::NONE)
    }

    /// [`Self::heads_equivalent`] when `b`'s parameters are already at
    /// `shift.target` (substituted by `Substituter::param_list`) while `b`'s
    /// unsubstituted constraints remain at `shift.source` (WP-5193).
    pub(crate) fn heads_equivalent_constraints_shifted(
        &self,
        a: TemplateParamListId,
        b: TemplateParamListId,
        shift: DepthShift,
    ) -> bool {
        self.heads_equivalent_mode(a, b, DepthShift::NONE, shift, ProfileRemap::NONE)
    }

    /// [`Self::heads_equivalent_constraints_shifted`] with a read-only
    /// [`ProfileRemap`] applied to `b`'s constraint expressions (WP-5193).
    pub(crate) fn heads_equivalent_constraints_shifted_remapped(
        &self,
        a: TemplateParamListId,
        b: TemplateParamListId,
        shift: DepthShift,
        remap: ProfileRemap<'_>,
    ) -> bool {
        self.heads_equivalent_mode(a, b, DepthShift::NONE, shift, remap)
    }

    fn heads_equivalent_mode(
        &self,
        a: TemplateParamListId,
        b: TemplateParamListId,
        type_shift: DepthShift,
        expr_shift: DepthShift,
        remap: ProfileRemap<'_>,
    ) -> bool {
        if a == b && !type_shift.is_active() && !expr_shift.is_active() && remap.is_empty() {
            return true;
        }
        let (la, lb) = (*self.ast.templates.param_list(a), *self.ast.templates.param_list(b));
        let pa = self.ast.lists.iter::<DeclId>(la.params);
        let pb = self.ast.lists.iter::<DeclId>(lb.params);
        if pa.len() != pb.len()
            || !self.opt_exprs_equivalent_shifted_remapped(
                la.requires,
                lb.requires,
                expr_shift,
                remap,
            )
        {
            return false;
        }
        pa.zip(pb).all(|(x, y)| {
            let (kx, ky) = (self.kind_of(x), self.kind_of(y));
            if kx != ky || self.ttp_kind(x) != self.ttp_kind(y) {
                return false;
            }
            let (ix, iy) = (self.ast.template_parm(x).copied(), self.ast.template_parm(y).copied());
            let (Some(ix), Some(iy)) = (ix, iy) else { return ix.is_none() && iy.is_none() };
            if ix.pack != iy.pack
                || !self.opt_exprs_equivalent_shifted_remapped(
                    ix.constraint,
                    iy.constraint,
                    expr_shift,
                    remap,
                )
            {
                return false;
            }
            match kx {
                DeclKind::NonTypeTemplateParm => {
                    let (tx, ty) = (self.ast.decls.get(x).ty(), self.ast.decls.get(y).ty());
                    match (tx, ty) {
                        (Some(tx), Some(ty)) => {
                            self.nttp_types_equivalent_shifted(tx, ty, type_shift)
                        }
                        _ => false,
                    }
                }
                DeclKind::TemplateTemplateParm => match (ix.params, iy.params) {
                    (Some(a), Some(b)) => {
                        self.heads_equivalent_mode(a, b, type_shift, expr_shift, remap)
                    }
                    (a, b) => a.is_none() && b.is_none(),
                },
                _ => true,
            }
        })
    }
}

/// A parameter-type-list split into the explicit object parameter (when
/// `eo`) and the non-object parameters.
fn split(ps: &[QualType], eo: bool) -> (Option<QualType>, &[QualType]) {
    match ps.split_first() {
        Some((&o, rest)) if eo => (Some(o), rest),
        _ => (None, ps),
    }
}
