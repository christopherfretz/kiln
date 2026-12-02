//! Strictly deny-by-default structural semantic compatibility comparator for
//! moved declarations in [`crate::exact_map::DeclMap`] (spec/ast.md §4.3.3,
//! WP-3994).
//!
//! Compares a candidate declaration pair `(old_d in P, new_d in P')` directly
//! on canonical AST structure (types, qualifiers, template parameter lists,
//! constraints, specialization arguments, using targets/qualifiers, constant
//! values, and constraint expressions) using the already-committed `forward`
//! map (`P -> P'`) for referenced declaration identity — never relying on
//! printed text equality or verbatim source bytes, and denying every kind or
//! construct without an explicit proof of semantic equivalence.
#![warn(missing_docs)]

use std::collections::BTreeMap;

use crate::Ast;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::{DeclKind, EnumData, FnStorage, FriendTarget};
use crate::expr::{ExprFlags, ExprKind as EK, TypeidOperand};
use crate::ids::{
    ArgListId, ConstValueId, DeclId, ExprId, ListId, NnsId, ProfileId, QualType, RawId,
    TemplateNameId, TemplateParamListId,
};
use crate::names::DeclNameView;
use crate::templates::Requirement;
use crate::types::{ArgView, ExprOperand, Nns, TemplateName, TypeOfOperand, TypeView};

const MAX_DEPTH: u32 = 48;

/// Returns `true` iff moved declaration `old_d` in `old_ast` (`P`) is
/// semantically compatible with candidate `new_d` in `new_ast` (`P'`) under
/// the already-committed entity mapping `forward` (`P -> P'`).
///
/// Strictly deny-by-default: every [`DeclKind`] is handled exhaustively,
/// referenced declarations (including unnamed/anonymous structs/enums,
/// concepts, namespaces, and tags) must resolve to the same entity via
/// `forward` (or canonical template/specialization structure), and unknown or
/// unresolvable constructs return `false`.
pub(crate) fn moved_decl_compatible(
    old_ast: &Ast,
    new_ast: &Ast,
    forward: &BTreeMap<DeclId, DeclId>,
    old_d: DeclId,
    new_d: DeclId,
) -> bool {
    let mut eq = SemEquiv { old_ast, new_ast, forward, active_fn: None, active_pairs: Vec::new() };
    eq.decl_compatible(old_d, new_d, 0)
}

struct SemEquiv<'a> {
    old_ast: &'a Ast,
    new_ast: &'a Ast,
    forward: &'a BTreeMap<DeclId, DeclId>,
    /// The function pair currently being compared, so references to its own
    /// `ParmVar`s inside trailing `requires`-clauses or `decltype(param)`
    /// match by parameter index.
    active_fn: Option<(DeclId, DeclId)>,
    /// Scoped local parameter pairs currently in scope (e.g. `requires (T x)`
    /// parameters inside a `RequiresExpr`).
    active_pairs: Vec<(DeclId, DeclId)>,
}

impl SemEquiv<'_> {
    #[allow(clippy::too_many_lines, reason = "exhaustive deny-by-default match over all DeclKinds")]
    fn decl_compatible(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let old_n = self.old_ast.decls.get(old_d);
        let new_n = self.new_ast.decls.get(new_d);
        if old_n.kind() != new_n.kind() {
            return false;
        }
        match old_n.kind() {
            // ---- Functions and member functions ----
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return false;
                };
                if old_n.kind() == DeclKind::CXXMethod {
                    let (Some(ofn), Some(nfn)) =
                        (self.old_ast.decls.function(old_d), self.new_ast.decls.function(new_d))
                    else {
                        return false;
                    };
                    if (ofn.spec.storage() == FnStorage::Static)
                        != (nfn.spec.storage() == FnStorage::Static)
                    {
                        return false;
                    }
                }
                if old_n.kind() == DeclKind::CXXDeductionGuide {
                    let (Some(ofn), Some(nfn)) =
                        (self.old_ast.decls.function(old_d), self.new_ast.decls.function(new_d))
                    else {
                        return false;
                    };
                    if ofn.spec.is_explicit() != nfn.spec.is_explicit() {
                        return false;
                    }
                }
                let prev_fn = self.active_fn.replace((old_d, new_d));
                let ok = self.same_type(ot, nt, depth + 1)
                    && self.same_opt_expr(
                        self.old_ast.templates.trailing_requires.get(old_d).copied(),
                        self.new_ast.templates.trailing_requires.get(new_d).copied(),
                        depth + 1,
                    )
                    && self.same_opt_spec_info(old_d, new_d, depth + 1);
                self.active_fn = prev_fn;
                ok
            }

            // ---- Primary templates ----
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => {
                let (Some(oti), Some(nti)) =
                    (self.old_ast.template_info(old_d), self.new_ast.template_info(new_d))
                else {
                    return false;
                };
                if !self.same_template_param_list(oti.params, nti.params, depth + 1) {
                    return false;
                }
                let (Some(opat), Some(npat)) = (oti.pattern, nti.pattern) else {
                    return false;
                };
                self.decl_compatible(opat, npat, depth + 1)
            }

            // ---- Concepts ----
            DeclKind::Concept => {
                let (Some(oti), Some(nti)) =
                    (self.old_ast.template_info(old_d), self.new_ast.template_info(new_d))
                else {
                    return false;
                };
                let (Some(oc), Some(nc)) = (oti.constraint, nti.constraint) else {
                    return false;
                };
                self.same_template_param_list(oti.params, nti.params, depth + 1)
                    && self.same_expr(oc, nc, depth + 1)
            }

            // ---- Partial specializations ----
            DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::VarTemplatePartialSpecialization => {
                if !self.same_partial_spec_info(old_d, new_d, depth + 1) {
                    return false;
                }
                if old_n.kind() == DeclKind::VarTemplatePartialSpecialization {
                    let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                        return false;
                    };
                    return self.same_type(ot, nt, depth + 1);
                }
                true
            }

            // ---- Explicit / full specializations ----
            DeclKind::ClassTemplateSpecialization | DeclKind::VarTemplateSpecialization => {
                if !self.same_spec_info_required(old_d, new_d, depth + 1) {
                    return false;
                }
                if old_n.kind() == DeclKind::VarTemplateSpecialization {
                    let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                        return false;
                    };
                    return self.same_type(ot, nt, depth + 1);
                }
                true
            }

            // ---- Template parameters ----
            DeclKind::TemplateTypeParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return false;
                };
                otp.depth == ntp.depth
                    && otp.index == ntp.index
                    && otp.pack == ntp.pack
                    && self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1)
            }
            DeclKind::NonTypeTemplateParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return false;
                };
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return false;
                };
                otp.depth == ntp.depth
                    && otp.index == ntp.index
                    && otp.pack == ntp.pack
                    && self.same_type(ot, nt, depth + 1)
                    && self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1)
            }
            DeclKind::TemplateTemplateParm => {
                let (Some(otp), Some(ntp)) =
                    (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
                else {
                    return false;
                };
                otp.depth == ntp.depth
                    && otp.index == ntp.index
                    && otp.pack == ntp.pack
                    && otp.ttp_kind == ntp.ttp_kind
                    && self.same_opt_template_param_list(otp.params, ntp.params, depth + 1)
                    && self.same_opt_expr(otp.constraint, ntp.constraint, depth + 1)
            }

            // ---- Using family and namespace aliases ----
            DeclKind::Using => {
                let (Some(oq), Some(nq)) =
                    (self.old_ast.using_qualifier(old_d), self.new_ast.using_qualifier(new_d))
                else {
                    return false;
                };
                if !self.same_nns(oq, nq, depth + 1) {
                    return false;
                }
                let old_shadows: Vec<DeclId> = self.old_ast.using_shadows(old_d).collect();
                let new_shadows: Vec<DeclId> = self.new_ast.using_shadows(new_d).collect();
                if old_shadows.len() != new_shadows.len() {
                    return false;
                }
                for (&os, &ns) in old_shadows.iter().zip(&new_shadows) {
                    let (Some(ot), Some(nt)) =
                        (self.old_ast.using_target(os), self.new_ast.using_target(ns))
                    else {
                        return false;
                    };
                    if !self.same_entity(ot, nt, depth + 1) {
                        return false;
                    }
                }
                true
            }
            DeclKind::UsingEnum | DeclKind::UsingDirective => {
                let (Some(ot), Some(nt)) =
                    (self.old_ast.using_target(old_d), self.new_ast.using_target(new_d))
                else {
                    return false;
                };
                self.same_entity(ot, nt, depth + 1)
            }
            DeclKind::NamespaceAlias => {
                if self.old_ast.using_target(old_d).is_none()
                    || self.new_ast.using_target(new_d).is_none()
                {
                    return false;
                }
                self.same_entity(
                    self.old_ast.resolve_alias(old_d),
                    self.new_ast.resolve_alias(new_d),
                    depth + 1,
                )
            }
            DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename => {
                let (Some(oq), Some(nq)) =
                    (self.old_ast.using_qualifier(old_d), self.new_ast.using_qualifier(new_d))
                else {
                    return false;
                };
                self.same_nns(oq, nq, depth + 1)
            }
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                let (Some(ou), Some(nu)) =
                    (self.old_ast.shadow_using(old_d), self.new_ast.shadow_using(new_d))
                else {
                    return false;
                };
                let (Some(ot), Some(nt)) =
                    (self.old_ast.using_target(old_d), self.new_ast.using_target(new_d))
                else {
                    return false;
                };
                self.same_entity(ou, nu, depth + 1) && self.same_entity(ot, nt, depth + 1)
            }

            // ---- Typed value and alias declarations ----
            DeclKind::Var => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return false;
                };
                // Kiln stores variable template partial and explicit
                // specializations as `DeclKind::Var` with `TemplLink`.
                if self.old_ast.partial_spec_info(old_d).is_some()
                    || self.new_ast.partial_spec_info(new_d).is_some()
                {
                    return self.same_partial_spec_info(old_d, new_d, depth + 1)
                        && self.same_type(ot, nt, depth + 1);
                }
                if self.old_ast.spec_info(old_d).is_some()
                    || self.new_ast.spec_info(new_d).is_some()
                {
                    return self.same_spec_info_required(old_d, new_d, depth + 1)
                        && self.same_type(ot, nt, depth + 1);
                }
                self.same_type(ot, nt, depth + 1)
            }
            DeclKind::Field
            | DeclKind::ParmVar
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::Binding => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return false;
                };
                self.same_type(ot, nt, depth + 1)
            }
            DeclKind::EnumConstant => {
                let (Some(ot), Some(nt)) = (old_n.ty(), new_n.ty()) else {
                    return false;
                };
                if !self.same_type(ot, nt, depth + 1) {
                    return false;
                }
                let (Some(oe), Some(ne)) =
                    (self.old_ast.decls.enumerator(old_d), self.new_ast.decls.enumerator(new_d))
                else {
                    return false;
                };
                match (oe.value, ne.value) {
                    (Some(ov), Some(nv)) => self.same_const_value(ov, nv, depth + 1),
                    (None, None) => self.same_opt_expr(oe.init, ne.init, depth + 1),
                    _ => false,
                }
            }

            // ---- Explicit allow-list for primary named tags & structural scopes ----
            DeclKind::CXXRecord => {
                if self.old_ast.closure_lambda(old_d).is_some()
                    || self.new_ast.closure_lambda(new_d).is_some()
                {
                    return false;
                }
                // Kiln stores class template partial and explicit
                // specializations as `DeclKind::CXXRecord` with `TemplLink`.
                if self.old_ast.partial_spec_info(old_d).is_some()
                    || self.new_ast.partial_spec_info(new_d).is_some()
                {
                    return self.same_partial_spec_info(old_d, new_d, depth + 1);
                }
                if self.old_ast.spec_info(old_d).is_some()
                    || self.new_ast.spec_info(new_d).is_some()
                {
                    return self.same_spec_info_required(old_d, new_d, depth + 1);
                }
                if old_n.name().is_empty() || new_n.name().is_empty() {
                    return false;
                }
                if self.old_ast.described_template(old_d).is_some()
                    != self.new_ast.described_template(new_d).is_some()
                {
                    return false;
                }
                let (Some(or), Some(nr)) =
                    (self.old_ast.decls.record(old_d), self.new_ast.decls.record(new_d))
                else {
                    return false;
                };
                or.tag == nr.tag
            }
            DeclKind::Enum => {
                if old_n.name().is_empty() || new_n.name().is_empty() {
                    return false;
                }
                let (Some(oe), Some(ne)) =
                    (self.old_ast.decls.enumeration(old_d), self.new_ast.decls.enumeration(new_d))
                else {
                    return false;
                };
                let mask = EnumData::SCOPED | EnumData::FIXED;
                if (oe.flags & mask) != (ne.flags & mask) {
                    return false;
                }
                if (oe.flags & EnumData::FIXED) != 0 {
                    self.same_opt_type(oe.int_type, ne.int_type, depth + 1)
                } else {
                    true
                }
            }
            DeclKind::Namespace => {
                if old_n.name().is_empty() || new_n.name().is_empty() {
                    return false;
                }
                let (Some(ons), Some(nns)) =
                    (self.old_ast.decls.namespace(old_d), self.new_ast.decls.namespace(new_d))
                else {
                    return false;
                };
                ons.is_inline() == nns.is_inline()
            }
            DeclKind::LinkageSpec => {
                self.old_ast.decls.scope(old_d).map(|s| s.aux)
                    == self.new_ast.decls.scope(new_d).map(|s| s.aux)
            }
            DeclKind::Export => true,
            DeclKind::AccessSpec => old_n.misc().access() == new_n.misc().access(),
            DeclKind::StaticAssert => {
                let (Some(osa), Some(nsa)) = (
                    self.old_ast.decls.static_assert(old_d),
                    self.new_ast.decls.static_assert(new_d),
                ) else {
                    return false;
                };
                self.same_expr(osa.cond, nsa.cond, depth + 1)
            }
            DeclKind::Friend => match (
                self.old_ast.decls.friend_target(old_d),
                self.new_ast.decls.friend_target(new_d),
            ) {
                (FriendTarget::Decl(od), FriendTarget::Decl(nd)) => {
                    self.same_entity(od, nd, depth + 1)
                }
                (FriendTarget::Type { ty: ot, .. }, FriendTarget::Type { ty: nt, .. }) => {
                    self.same_type(ot, nt, depth + 1)
                }
                _ => false,
            },

            // ---- Strictly denied by default ----
            DeclKind::TranslationUnit
            | DeclKind::Empty
            | DeclKind::FileScopeAsm
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::IndirectField
            | DeclKind::FriendTemplate
            | DeclKind::ImplicitParam
            | DeclKind::BuiltinTemplate
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::Label
            | DeclKind::ContractResultName
            | DeclKind::ConstevalBlock => false,
        }
    }

    fn same_partial_spec_info(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        let (Some((_, ops)), Some((_, nps))) =
            (self.old_ast.partial_spec_info(old_d), self.new_ast.partial_spec_info(new_d))
        else {
            return false;
        };
        self.same_entity(ops.template, nps.template, depth + 1)
            && self.same_template_param_list(ops.params, nps.params, depth + 1)
            && self.same_arg_list(ops.canonical, nps.canonical, depth + 1)
    }

    fn same_spec_info_required(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        let (Some((_, osp)), Some((_, nsp))) =
            (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d))
        else {
            return false;
        };
        osp.kind == nsp.kind
            && self.same_entity(osp.template, nsp.template, depth + 1)
            && self.same_arg_list(
                self.old_ast.types.canonical_args(osp.args),
                self.new_ast.types.canonical_args(nsp.args),
                depth + 1,
            )
    }

    fn same_opt_spec_info(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        match (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d)) {
            (None, None) => true,
            (Some(_), Some(_)) => self.same_spec_info_required(old_d, new_d, depth + 1),
            _ => false,
        }
    }

    fn map_entity_first(&self, old_d: DeclId) -> Option<DeclId> {
        let first = self.old_ast.first(old_d);
        if let Some(&mapped) = self.forward.get(&first) {
            return Some(self.new_ast.first(mapped));
        }
        if old_d != first
            && let Some(&mapped) = self.forward.get(&old_d)
        {
            return Some(self.new_ast.first(mapped));
        }
        let mut found: Option<DeclId> = None;
        for r in self.old_ast.redecls_of(old_d) {
            if let Some(&mapped) = self.forward.get(&r) {
                let nf = self.new_ast.first(mapped);
                if let Some(prev) = found
                    && prev != nf
                {
                    return None;
                }
                found = Some(nf);
            }
        }
        found
    }

    /// True iff `old_d` (in `P`) and `new_d` (in `P'`) designate the same
    /// semantic entity under `self.forward`.
    fn same_entity(&mut self, old_d: DeclId, new_d: DeclId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let ok = self.old_ast.decls.get(old_d).kind();
        let nk = self.new_ast.decls.get(new_d).kind();
        if ok != nk {
            return false;
        }

        // Template parameters referenced inside types or constraint expressions
        // compare by canonical position `(kind, depth, index, pack)` (and
        // `ttp_kind` for TTPs) without re-entering `tp.constraint`, avoiding
        // cycles like `template<C auto N>` whose constraint is `C<decltype(N)>`
        // (the parameter's own type & constraint are checked at the template
        // parameter list level in `decl_compatible`).
        if matches!(
            ok,
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) {
            let (Some(otp), Some(ntp)) =
                (self.old_ast.template_parm(old_d), self.new_ast.template_parm(new_d))
            else {
                return false;
            };
            return otp.depth == ntp.depth
                && otp.index == ntp.index
                && otp.pack == ntp.pack
                && otp.ttp_kind == ntp.ttp_kind;
        }

        // Scoped parameter pairs (e.g. `RequiresExpr` parameters).
        if self.active_pairs.iter().rev().any(|&(oa, na)| oa == old_d && na == new_d) {
            return true;
        }

        // Function parameters of the active function compare by position and type.
        if ok == DeclKind::ParmVar
            && let Some((ofn, nfn)) = self.active_fn
            && let (Some(ofd), Some(nfd)) =
                (self.old_ast.decls.function(ofn), self.new_ast.decls.function(nfn))
        {
            let ops = self.old_ast.lists.get(ofd.params);
            let nps = self.new_ast.lists.get(nfd.params);
            if let (Some(oi), Some(ni)) = (
                ops.iter().position(|&raw| DeclId::new(raw) == old_d),
                nps.iter().position(|&raw| DeclId::new(raw) == new_d),
            ) {
                return oi == ni
                    && self.same_opt_type(
                        self.old_ast.decls.get(old_d).ty(),
                        self.new_ast.decls.get(new_d).ty(),
                        depth + 1,
                    );
            }
        }

        // Primary check: entity identity via `forward`.
        if let Some(mapped_first) = self.map_entity_first(old_d) {
            return mapped_first == self.new_ast.first(new_d);
        }

        // Template pattern whose enclosing template is already mapped (e.g.
        // InjectedClassName referencing its template's CXXRecord pattern).
        if let (Some(ot), Some(nt)) =
            (self.old_ast.described_template(old_d), self.new_ast.described_template(new_d))
        {
            return self.same_entity(ot, nt, depth + 1);
        }

        // Implicit or synthesized template specialization: compare by primary
        // template entity + canonical template arguments.
        if let (Some((_, osp)), Some((_, nsp))) =
            (self.old_ast.spec_info(old_d), self.new_ast.spec_info(new_d))
        {
            return self.same_entity(osp.template, nsp.template, depth + 1)
                && self.same_arg_list(
                    self.old_ast.types.canonical_args(osp.args),
                    self.new_ast.types.canonical_args(nsp.args),
                    depth + 1,
                );
        }

        // Member of a template specialization: compare by enclosing
        // specialization + pattern member it was instantiated from.
        if let (Some((_, oms)), Some((_, nms))) =
            (self.old_ast.member_spec_info(old_d), self.new_ast.member_spec_info(new_d))
            && let (Some(oc), Some(nc)) =
                (self.old_ast.decls.get(old_d).ctx(), self.new_ast.decls.get(new_d).ctx())
        {
            return self.same_entity(oc, nc, depth + 1)
                && self.same_entity(oms.instantiated_from, nms.instantiated_from, depth + 1);
        }

        // Unmapped entity (including unmapped unnamed structs/enums): deny!
        false
    }

    fn same_opt_template_param_list(
        &mut self,
        old_l: Option<TemplateParamListId>,
        new_l: Option<TemplateParamListId>,
        depth: u32,
    ) -> bool {
        match (old_l, new_l) {
            (None, None) => true,
            (Some(ol), Some(nl)) => self.same_template_param_list(ol, nl, depth + 1),
            _ => false,
        }
    }

    fn same_template_param_list(
        &mut self,
        old_l: TemplateParamListId,
        new_l: TemplateParamListId,
        depth: u32,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let ol = *self.old_ast.templates.param_list(old_l);
        let nl = *self.new_ast.templates.param_list(new_l);
        let op = self.old_ast.lists.get(ol.params);
        let np = self.new_ast.lists.get(nl.params);
        if op.len() != np.len() {
            return false;
        }
        for (&raw_o, &raw_n) in op.iter().zip(np) {
            if !self.decl_compatible(DeclId::new(raw_o), DeclId::new(raw_n), depth + 1) {
                return false;
            }
        }
        self.same_opt_expr(ol.requires, nl.requires, depth + 1)
    }

    fn same_opt_type(
        &mut self,
        old_t: Option<QualType>,
        new_t: Option<QualType>,
        depth: u32,
    ) -> bool {
        match (old_t, new_t) {
            (None, None) => true,
            (Some(ot), Some(nt)) => self.same_type(ot, nt, depth + 1),
            _ => false,
        }
    }

    #[allow(clippy::too_many_lines, reason = "exhaustive canonical TypeView comparator")]
    fn same_type(&mut self, old_t: QualType, new_t: QualType, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let oc = self.old_ast.types.canonical(old_t);
        let nc = self.new_ast.types.canonical(new_t);
        if oc.quals() != nc.quals() {
            return false;
        }
        match (self.old_ast.types.view(oc.ty()), self.new_ast.types.view(nc.ty())) {
            (TypeView::Builtin(a), TypeView::Builtin(b)) => a == b,
            (
                TypeView::BitInt { signed: sa, width: wa, .. },
                TypeView::BitInt { signed: sb, width: wb, .. },
            ) => sa == sb && wa == wb,
            (
                TypeView::DependentBitInt { signed: sa, width: wa },
                TypeView::DependentBitInt { signed: sb, width: wb },
            ) => sa == sb && self.same_expr_operand(wa, wb, depth + 1),
            (TypeView::Pointer(a), TypeView::Pointer(b))
            | (TypeView::LValueRef(a), TypeView::LValueRef(b))
            | (TypeView::RValueRef(a), TypeView::RValueRef(b))
            | (TypeView::IncompleteArray(a), TypeView::IncompleteArray(b))
            | (TypeView::Complex(a), TypeView::Complex(b))
            | (TypeView::Atomic(a), TypeView::Atomic(b))
            | (TypeView::Paren(a), TypeView::Paren(b)) => self.same_type(a, b, depth + 1),
            (
                TypeView::MemberPointer { pointee: pa, class: ca },
                TypeView::MemberPointer { pointee: pb, class: cb },
            ) => {
                self.same_type(pa, pb, depth + 1)
                    && self.same_type(QualType::unqual(ca), QualType::unqual(cb), depth + 1)
            }
            (TypeView::ConstantArray(a), TypeView::ConstantArray(b)) => {
                a.size == b.size && self.same_type(a.elem, b.elem, depth + 1)
            }
            (
                TypeView::VariableArray { elem: ea, size: sa },
                TypeView::VariableArray { elem: eb, size: sb },
            ) => self.same_type(ea, eb, depth + 1) && self.same_expr(sa, sb, depth + 1),
            (
                TypeView::DependentSizedArray { elem: ea, size: sa },
                TypeView::DependentSizedArray { elem: eb, size: sb },
            ) => self.same_type(ea, eb, depth + 1) && self.same_expr_operand(sa, sb, depth + 1),
            (TypeView::Function(fa), TypeView::Function(fb)) => {
                let ia = fa.info();
                let ib = fb.info();
                // Compare all semantic FuncInfo bits (ignoring trailing_return sugar).
                let semantic_bits = |i: crate::types::FuncInfo| {
                    (
                        i.variadic(),
                        i.no_proto(),
                        i.ref_qual(),
                        i.this_quals(),
                        i.cc(),
                        i.noreturn(),
                        i.no_caller_saved_regs(),
                        i.regparm(),
                        i.sme(),
                    )
                };
                if semantic_bits(ia) != semantic_bits(ib) {
                    return false;
                }
                if !self.same_type(fa.ret(), fb.ret(), depth + 1) {
                    return false;
                }
                let pa = self.old_ast.types.params(&fa);
                let pb = self.new_ast.types.params(&fb);
                if pa.len() != pb.len() {
                    return false;
                }
                for (idx, (&a, &b)) in pa.iter().zip(pb).enumerate() {
                    if self.old_ast.types.param_abi(ia, idx)
                        != self.new_ast.types.param_abi(ib, idx)
                    {
                        return false;
                    }
                    if !self.same_type(a, b, depth + 1) {
                        return false;
                    }
                }
                self.same_exc_spec(
                    self.old_ast.types.exc_spec(&fa),
                    self.new_ast.types.exc_spec(&fb),
                    depth + 1,
                )
            }
            (TypeView::Record(a), TypeView::Record(b))
            | (TypeView::Enum(a), TypeView::Enum(b))
            | (TypeView::UnresolvedUsing(a), TypeView::UnresolvedUsing(b))
            | (TypeView::TemplateTypeParm(a), TypeView::TemplateTypeParm(b)) => {
                self.same_entity(a, b, depth + 1)
            }
            (
                TypeView::Vector { elem: ea, count: ca, kind: ka, .. },
                TypeView::Vector { elem: eb, count: cb, kind: kb, .. },
            ) => ca == cb && ka == kb && self.same_type(ea, eb, depth + 1),
            (
                TypeView::DependentVector { elem: ea, size: sa, kind: ka },
                TypeView::DependentVector { elem: eb, size: sb, kind: kb },
            ) => {
                ka == kb
                    && self.same_type(ea, eb, depth + 1)
                    && self.same_expr_operand(sa, sb, depth + 1)
            }
            (
                TypeView::ExtQual { base: ba, word: wa },
                TypeView::ExtQual { base: bb, word: wb },
            ) => wa == wb && self.same_type(ba, bb, depth + 1),
            (
                TypeView::DependentAddrSpace { pointee: pa, space: sa },
                TypeView::DependentAddrSpace { pointee: pb, space: sb },
            ) => self.same_type(pa, pb, depth + 1) && self.same_expr_operand(sa, sb, depth + 1),
            (
                TypeView::QualifiedArray { quals: qa, base: ba },
                TypeView::QualifiedArray { quals: qb, base: bb },
            ) => qa == qb && self.same_type(QualType::unqual(ba), QualType::unqual(bb), depth + 1),
            (
                TypeView::CanonTemplateTypeParm { depth: da, index: ia, pack: pa },
                TypeView::CanonTemplateTypeParm { depth: db, index: ib, pack: pb },
            ) => da == db && ia == ib && pa == pb,
            (
                TypeView::SubstTemplateTypeParmPack { index: ia, pack: pa, .. },
                TypeView::SubstTemplateTypeParmPack { index: ib, pack: pb, .. },
            ) => ia == ib && self.same_arg_list(pa, pb, depth + 1),
            (
                TypeView::TemplateSpecialization { name: na, args: aa, .. },
                TypeView::TemplateSpecialization { name: nb, args: ab, .. },
            ) => {
                self.same_template_name(na, nb, depth + 1)
                    && self.same_arg_list(
                        self.old_ast.types.canonical_args(aa),
                        self.new_ast.types.canonical_args(ab),
                        depth + 1,
                    )
            }
            (
                TypeView::InjectedClassName { pattern: pa, injected: ia },
                TypeView::InjectedClassName { pattern: pb, injected: ib },
            ) => self.same_entity(pa, pb, depth + 1) && self.same_type(ia, ib, depth + 1),
            (
                TypeView::DependentName { nns: na, name: sa, .. },
                TypeView::DependentName { nns: nb, name: sb, .. },
            ) => {
                self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb)
                    && self.same_nns(na, nb, depth + 1)
            }
            (
                TypeView::DependentTemplateSpecialization { nns: na, name: sa, args: aa, .. },
                TypeView::DependentTemplateSpecialization { nns: nb, name: sb, args: ab, .. },
            ) => {
                self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb)
                    && self.same_nns(na, nb, depth + 1)
                    && self.same_arg_list(
                        self.old_ast.types.canonical_args(aa),
                        self.new_ast.types.canonical_args(ab),
                        depth + 1,
                    )
            }
            (
                TypeView::PackExpansion { pattern: pa, num_expansions: na },
                TypeView::PackExpansion { pattern: pb, num_expansions: nb },
            ) => na == nb && self.same_type(pa, pb, depth + 1),
            (
                TypeView::PackIndexing { pattern: pa, index: ia, .. },
                TypeView::PackIndexing { pattern: pb, index: ib, .. },
            ) => self.same_type(pa, pb, depth + 1) && self.same_expr_operand(ia, ib, depth + 1),
            (TypeView::DependentDecltype(pa), TypeView::DependentDecltype(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (TypeView::Decltype { expr: ea, .. }, TypeView::Decltype { expr: eb, .. }) => {
                self.same_expr(ea, eb, depth + 1)
            }
            (
                TypeView::TypeOf { operand: oa, unqual: ua, .. },
                TypeView::TypeOf { operand: ob, unqual: ub, .. },
            ) => {
                ua == ub
                    && match (oa, ob) {
                        (TypeOfOperand::Type(a), TypeOfOperand::Type(b)) => {
                            self.same_type(a, b, depth + 1)
                        }
                        (TypeOfOperand::Expr(a), TypeOfOperand::Expr(b)) => {
                            self.same_expr(a, b, depth + 1)
                        }
                        _ => false,
                    }
            }
            (
                TypeView::UnaryTransform { kind: ka, base: ba, .. },
                TypeView::UnaryTransform { kind: kb, base: bb, .. },
            ) => ka == kb && self.same_type(ba, bb, depth + 1),
            (
                TypeView::Auto { keyword: ka, deduced: da, concept: ca, args: aa, pack: pa },
                TypeView::Auto { keyword: kb, deduced: db, concept: cb, args: ab, pack: pb },
            ) => {
                ka == kb
                    && pa == pb
                    && self.same_opt_type(da, db, depth + 1)
                    && match (ca, cb) {
                        (None, None) => true,
                        (Some(a), Some(b)) => self.same_entity(a, b, depth + 1),
                        _ => false,
                    }
                    && self.same_opt_arg_list(aa, ab, depth + 1)
            }
            (
                TypeView::DeducedTemplateSpecialization { name: na, deduced: da },
                TypeView::DeducedTemplateSpecialization { name: nb, deduced: db },
            ) => {
                self.same_template_name(na, nb, depth + 1) && self.same_opt_type(da, db, depth + 1)
            }
            (TypeView::Splice { operand: oa, .. }, TypeView::Splice { operand: ob, .. }) => {
                self.same_expr_operand(oa, ob, depth + 1)
            }
            // Sugar forms should already have been canonicalized; deny any mismatch/unexpected form.
            _ => false,
        }
    }

    fn same_exc_spec(
        &mut self,
        a: crate::types::ExcSpec,
        b: crate::types::ExcSpec,
        depth: u32,
    ) -> bool {
        use crate::types::{ExcSpec, NoexceptValue};
        match (a, b) {
            (ExcSpec::None, ExcSpec::None)
            | (ExcSpec::Nothrow, ExcSpec::Nothrow)
            | (ExcSpec::DynamicNone, ExcSpec::DynamicNone)
            | (ExcSpec::NothrowAttr, ExcSpec::NothrowAttr)
            | (ExcSpec::BasicNoexcept, ExcSpec::BasicNoexcept) => true,
            (ExcSpec::DependentNoexcept(pa), ExcSpec::DependentNoexcept(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (
                ExcSpec::NoexceptExpr { expr: ea, value: va },
                ExcSpec::NoexceptExpr { expr: eb, value: vb },
            ) => match (va, vb) {
                (NoexceptValue::True, NoexceptValue::True)
                | (NoexceptValue::False, NoexceptValue::False) => true,
                (NoexceptValue::Dependent(pa), NoexceptValue::Dependent(pb)) => {
                    self.same_profile(pa, pb, depth + 1)
                }
                _ => self.same_expr(ea, eb, depth + 1),
            },
            _ => false,
        }
    }

    fn same_expr_operand(&mut self, a: ExprOperand, b: ExprOperand, depth: u32) -> bool {
        match (a, b) {
            (ExprOperand::Expr(ea), ExprOperand::Expr(eb)) => self.same_expr(ea, eb, depth + 1),
            (ExprOperand::Profile(pa), ExprOperand::Profile(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (ExprOperand::Expr(ea), ExprOperand::Profile(pb)) => self
                .new_ast
                .types
                .profile_expr(pb)
                .is_some_and(|eb| self.same_expr(ea, eb, depth + 1)),
            (ExprOperand::Profile(pa), ExprOperand::Expr(eb)) => self
                .old_ast
                .types
                .profile_expr(pa)
                .is_some_and(|ea| self.same_expr(ea, eb, depth + 1)),
        }
    }

    fn same_profile(&mut self, a: ProfileId, b: ProfileId, depth: u32) -> bool {
        let (Some(ea), Some(eb)) =
            (self.old_ast.types.profile_expr(a), self.new_ast.types.profile_expr(b))
        else {
            return false;
        };
        self.same_expr(ea, eb, depth + 1)
    }

    fn same_nns(&mut self, a: NnsId, b: NnsId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let ca = self.old_ast.types.canonical_nns(a);
        let cb = self.new_ast.types.canonical_nns(b);
        match (self.old_ast.types.nns_view(ca), self.new_ast.types.nns_view(cb)) {
            (Nns::Global, Nns::Global) => true,
            (Nns::Namespace { ns: na, .. }, Nns::Namespace { ns: nb, .. })
            | (Nns::NamespaceAlias { ns: na, .. }, Nns::NamespaceAlias { ns: nb, .. })
            | (Nns::Namespace { ns: na, .. }, Nns::NamespaceAlias { ns: nb, .. })
            | (Nns::NamespaceAlias { ns: na, .. }, Nns::Namespace { ns: nb, .. }) => {
                self.same_entity(na, nb, depth + 1)
            }
            (Nns::Type { ty: ta, .. }, Nns::Type { ty: tb, .. }) => {
                self.same_type(ta, tb, depth + 1)
            }
            (
                Nns::Identifier { prefix: pa, name: sa },
                Nns::Identifier { prefix: pb, name: sb },
            ) => {
                self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb)
                    && self.same_opt_nns(pa, pb, depth + 1)
            }
            (Nns::Splice(ea), Nns::Splice(eb)) => self.same_expr(ea, eb, depth + 1),
            _ => false,
        }
    }

    fn same_opt_nns(&mut self, a: Option<NnsId>, b: Option<NnsId>, depth: u32) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => self.same_nns(a, b, depth + 1),
            _ => false,
        }
    }

    fn same_template_name(&mut self, a: TemplateNameId, b: TemplateNameId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let ca = self.old_ast.types.canonical_template_name(a);
        let cb = self.new_ast.types.canonical_template_name(b);
        match (self.old_ast.types.template_name_view(ca), self.new_ast.types.template_name_view(cb))
        {
            (TemplateName::Template(da), TemplateName::Template(db)) => {
                self.same_entity(da, db, depth + 1)
            }
            (
                TemplateName::DependentIdentifier { nns: na, name: sa },
                TemplateName::DependentIdentifier { nns: nb, name: sb },
            ) => {
                self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb)
                    && self.same_nns(na, nb, depth + 1)
            }
            (
                TemplateName::DependentOperator { nns: na, op: oa },
                TemplateName::DependentOperator { nns: nb, op: ob },
            ) => oa == ob && self.same_nns(na, nb, depth + 1),
            (
                TemplateName::CanonTemplateTemplateParm { depth: da, index: ia, pack: pa },
                TemplateName::CanonTemplateTemplateParm { depth: db, index: ib, pack: pb },
            )
            | (
                TemplateName::TemplateTemplateParm { depth: da, index: ia, pack: pa, .. },
                TemplateName::TemplateTemplateParm { depth: db, index: ib, pack: pb, .. },
            ) => da == db && ia == ib && pa == pb,
            (
                TemplateName::SubstTemplateTemplateParmPack { index: ia, args: aa, .. },
                TemplateName::SubstTemplateTemplateParmPack { index: ib, args: ab, .. },
            ) => ia == ib && self.same_arg_list(aa, ab, depth + 1),
            (TemplateName::Overloaded(sa), TemplateName::Overloaded(sb)) => {
                let da = self.old_ast.types.name_decls(sa);
                let db = self.new_ast.types.name_decls(sb);
                da.len() == db.len()
                    && da.iter().zip(db).all(|(&x, &y)| self.same_entity(x, y, depth + 1))
            }
            (TemplateName::SpliceProfile(pa), TemplateName::SpliceProfile(pb)) => {
                self.same_profile(pa, pb, depth + 1)
            }
            (TemplateName::Splice { expr: ea, .. }, TemplateName::Splice { expr: eb, .. }) => {
                self.same_expr(ea, eb, depth + 1)
            }
            _ => false,
        }
    }

    fn same_opt_arg_list(
        &mut self,
        a: Option<ArgListId>,
        b: Option<ArgListId>,
        depth: u32,
    ) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => self.same_arg_list(
                self.old_ast.types.canonical_args(a),
                self.new_ast.types.canonical_args(b),
                depth + 1,
            ),
            _ => false,
        }
    }

    fn same_arg_list(&mut self, a: ArgListId, b: ArgListId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let aa = self.old_ast.types.args(a);
        let ab = self.new_ast.types.args(b);
        if aa.len() != ab.len() {
            return false;
        }
        for (&x, &y) in aa.iter().zip(ab) {
            let cx = self.old_ast.types.canonical_arg(x);
            let cy = self.new_ast.types.canonical_arg(y);
            let ok = match (cx.view(), cy.view()) {
                (ArgView::Null, ArgView::Null) => true,
                (ArgView::Type(ta), ArgView::Type(tb)) => self.same_type(ta, tb, depth + 1),
                (ArgView::Value { ty: ta, value: va }, ArgView::Value { ty: tb, value: vb }) => {
                    self.same_type(ta, tb, depth + 1) && self.same_const_value(va, vb, depth + 1)
                }
                (ArgView::Template(na), ArgView::Template(nb)) => {
                    self.same_template_name(na, nb, depth + 1)
                }
                (
                    ArgView::TemplateExpansion { name: na, num_expansions: xa },
                    ArgView::TemplateExpansion { name: nb, num_expansions: xb },
                ) => xa == xb && self.same_template_name(na, nb, depth + 1),
                (ArgView::Profile(pa), ArgView::Profile(pb)) => {
                    self.same_profile(pa, pb, depth + 1)
                }
                (ArgView::Expr { expr: ea, .. }, ArgView::Expr { expr: eb, .. }) => {
                    self.same_expr(ea, eb, depth + 1)
                }
                (ArgView::Expr { expr: ea, .. }, ArgView::Profile(pb)) => self
                    .new_ast
                    .types
                    .profile_expr(pb)
                    .is_some_and(|eb| self.same_expr(ea, eb, depth + 1)),
                (ArgView::Profile(pa), ArgView::Expr { expr: eb, .. }) => self
                    .old_ast
                    .types
                    .profile_expr(pa)
                    .is_some_and(|ea| self.same_expr(ea, eb, depth + 1)),
                (ArgView::Pack(pa), ArgView::Pack(pb)) => self.same_arg_list(pa, pb, depth + 1),
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    }

    fn same_const_value(&mut self, a: ConstValueId, b: ConstValueId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        match (self.old_ast.consts.get(a), self.new_ast.consts.get(b)) {
            (ConstValue::Scalar(sa), ConstValue::Scalar(sb)) => match (sa, sb) {
                (
                    Scalar::Int { ty: ta, signed: sga, bits: ba },
                    Scalar::Int { ty: tb, signed: sgb, bits: bb },
                ) => {
                    sga == sgb
                        && ba.width() == bb.width()
                        && ba.words() == bb.words()
                        && self.same_type(ta, tb, depth + 1)
                }
                (Scalar::Bool { ty: ta, value: va }, Scalar::Bool { ty: tb, value: vb }) => {
                    va == vb && self.same_type(ta, tb, depth + 1)
                }
                (
                    Scalar::Float { ty: ta, kind: ka, bits: ba },
                    Scalar::Float { ty: tb, kind: kb, bits: bb },
                ) => ka == kb && ba == bb && self.same_type(ta, tb, depth + 1),
                (Scalar::Null { ty: ta, kind: ka }, Scalar::Null { ty: tb, kind: kb }) => {
                    ka == kb && self.same_type(ta, tb, depth + 1)
                }
                (
                    Scalar::Pointer {
                        ty: ta,
                        base: ba,
                        offset: oa,
                        designated: da,
                        past: pa,
                        unions: ua,
                    },
                    Scalar::Pointer {
                        ty: tb,
                        base: bb,
                        offset: ob,
                        designated: db,
                        past: pb,
                        unions: ub,
                    },
                ) => {
                    oa == ob
                        && pa == pb
                        && ua.is_none() == ub.is_none()
                        && (ua.is_none()
                            || self
                                .old_ast
                                .consts
                                .union_path(ua)
                                .iter()
                                .zip(self.new_ast.consts.union_path(ub))
                                .all(|(&fa, &fb)| self.same_entity(fa, fb, depth + 1)))
                        && self.same_type(ta, tb, depth + 1)
                        && self.same_opt_type(da, db, depth + 1)
                        && self.same_ptr_base(ba, bb, depth + 1)
                }
                (
                    Scalar::MemberPtr { ty: ta, member: ma, kind: ka, derived: da, path: pa },
                    Scalar::MemberPtr { ty: tb, member: mb, kind: kb, derived: db, path: pb },
                ) => {
                    ka == kb
                        && da == db
                        && pa.len() == pb.len()
                        && self.same_type(ta, tb, depth + 1)
                        && self.same_entity(ma, mb, depth + 1)
                        && pa.iter().zip(pb).all(|(&x, &y)| self.same_entity(x, y, depth + 1))
                }
                _ => false,
            },
            (ConstValue::Aggregate(ia), ConstValue::Aggregate(ib)) => {
                ia.bytes == ib.bytes
                    && ia.padding == ib.padding
                    && ia.relocs.len() == ib.relocs.len()
                    && ia.unions.len() == ib.unions.len()
                    && self.same_type(ia.ty, ib.ty, depth + 1)
                    && ia.relocs.iter().zip(ib.relocs).all(|(ra, rb)| {
                        ra.at == rb.at && self.same_const_value(ra.value, rb.value, depth + 1)
                    })
                    && ia.unions.iter().zip(ib.unions).all(|(ua, ub)| {
                        ua.at == ub.at && self.same_entity(ua.field, ub.field, depth + 1)
                    })
            }
            _ => false,
        }
    }

    fn same_ptr_base(&mut self, a: PtrBase, b: PtrBase, depth: u32) -> bool {
        match (a, b) {
            (PtrBase::Decl(da), PtrBase::Decl(db))
            | (PtrBase::Function(da), PtrBase::Function(db)) => self.same_entity(da, db, depth + 1),
            (PtrBase::Const(ca), PtrBase::Const(cb)) => self.same_const_value(ca, cb, depth + 1),
            (PtrBase::TypeInfo(ta), PtrBase::TypeInfo(tb)) => self.same_type(ta, tb, depth + 1),
            (PtrBase::Absolute, PtrBase::Absolute) => true,
            _ => false,
        }
    }

    fn unwrap_transparent_expr(ast: &Ast, mut e: ExprId) -> ExprId {
        for _ in 0..32 {
            let n = ast.exprs.get(e);
            match n.kind() {
                EK::ImplicitCastExpr
                | EK::ConstantExpr
                | EK::MaterializeTemporaryExpr
                | EK::CXXBindTemporaryExpr
                | EK::ExprWithCleanups => {
                    let Some(inner) = ExprId::from_raw(n.a()) else { break };
                    e = inner;
                }
                EK::SubstNonTypeTemplateParmExpr => {
                    let Some(inner) = ExprId::from_raw(n.b()) else { break };
                    e = inner;
                }
                _ => break,
            }
        }
        e
    }

    fn same_opt_expr(&mut self, a: Option<ExprId>, b: Option<ExprId>, depth: u32) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => self.same_expr(a, b, depth + 1),
            _ => false,
        }
    }

    fn same_expr_list(&mut self, a: ListId, b: ListId, depth: u32) -> bool {
        let la = self.old_ast.lists.get(a);
        let lb = self.new_ast.lists.get(b);
        if la.len() != lb.len() {
            return false;
        }
        la.iter().zip(lb).all(|(&x, &y)| self.same_expr(ExprId::new(x), ExprId::new(y), depth + 1))
    }

    fn same_decl_name_raw(
        &self,
        a: Option<crate::names::DeclName>,
        b: Option<crate::names::DeclName>,
    ) -> bool {
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        match (self.old_ast.names.view(a), self.new_ast.names.view(b)) {
            (DeclNameView::Empty, DeclNameView::Empty) => true,
            (DeclNameView::Identifier(sa), DeclNameView::Identifier(sb))
            | (DeclNameView::LiteralOperator(sa), DeclNameView::LiteralOperator(sb)) => {
                self.old_ast.symbols().as_str(sa) == self.new_ast.symbols().as_str(sb)
            }
            (DeclNameView::Operator(oa), DeclNameView::Operator(ob)) => oa == ob,
            _ => false,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "structural expression comparator for constraints and dependent exprs"
    )]
    fn same_expr(&mut self, old_e: ExprId, new_e: ExprId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let oe = Self::unwrap_transparent_expr(self.old_ast, old_e);
        let ne = Self::unwrap_transparent_expr(self.new_ast, new_e);
        let ox = &self.old_ast.exprs;
        let nx = &self.new_ast.exprs;
        let on = *ox.get(oe);
        let nn = *nx.get(ne);
        if on.kind() != nn.kind() {
            return false;
        }
        match on.kind() {
            EK::ConceptSpecializationExpr => {
                let (Some(oc), Some(nc)) = (DeclId::from_raw(on.a()), DeclId::from_raw(nn.a()))
                else {
                    return false;
                };
                self.same_entity(oc, nc, depth + 1)
                    && self.same_opt_arg_list(
                        ArgListId::from_raw(on.b()),
                        ArgListId::from_raw(nn.b()),
                        depth + 1,
                    )
            }
            EK::DeclRefExpr => {
                self.same_entity(ox.decl(oe), nx.decl(ne), depth + 1)
                    && self.same_opt_arg_list(
                        ox.decl_ref_extra(oe).and_then(|r| r.template_args),
                        nx.decl_ref_extra(ne).and_then(|r| r.template_args),
                        depth + 1,
                    )
            }
            EK::MemberExpr => {
                on.has(ExprFlags::ARROW) == nn.has(ExprFlags::ARROW)
                    && self.same_entity(ox.decl(oe), nx.decl(ne), depth + 1)
                    && self.same_opt_arg_list(
                        ox.decl_ref_extra(oe).and_then(|r| r.template_args),
                        nx.decl_ref_extra(ne).and_then(|r| r.template_args),
                        depth + 1,
                    )
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
            }
            EK::DependentScopeDeclRefExpr => {
                self.same_opt_nns(NnsId::from_raw(on.a()), NnsId::from_raw(nn.a()), depth + 1)
                    && self.same_decl_name_raw(
                        crate::names::DeclName::from_raw(on.b()),
                        crate::names::DeclName::from_raw(nn.b()),
                    )
                    && self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
            }
            EK::UnresolvedLookupExpr => {
                (on.aux() & 1) == (nn.aux() & 1)
                    && self.same_decl_name_raw(
                        crate::names::DeclName::from_raw(on.a()),
                        crate::names::DeclName::from_raw(nn.a()),
                    )
                    && self.same_opt_nns(
                        self.old_ast.templates.expr_nns.get(oe).copied(),
                        self.new_ast.templates.expr_nns.get(ne).copied(),
                        depth + 1,
                    )
                    && self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
            }
            EK::CXXDependentScopeMemberExpr => {
                let ob = ExprId::from_raw(on.a());
                let nb = ExprId::from_raw(nn.a());
                let o_arrow = ob.is_some() && (on.aux() & 1) != 0;
                let n_arrow = nb.is_some() && (nn.aux() & 1) != 0;
                o_arrow == n_arrow
                    && self.same_decl_name_raw(
                        crate::names::DeclName::from_raw(on.b()),
                        crate::names::DeclName::from_raw(nn.b()),
                    )
                    && self.same_opt_nns(
                        self.old_ast.templates.expr_nns.get(oe).copied(),
                        self.new_ast.templates.expr_nns.get(ne).copied(),
                        depth + 1,
                    )
                    && self.same_opt_arg_list(
                        self.old_ast.templates.expr_targs.get(oe).copied(),
                        self.new_ast.templates.expr_targs.get(ne).copied(),
                        depth + 1,
                    )
                    && self.same_opt_expr(ob, nb, depth + 1)
            }
            EK::CXXThisExpr => ox.this_is_implicit(oe) == nx.this_is_implicit(ne),
            EK::IntegerLiteral => {
                if !self.same_type(on.ty(), nn.ty(), depth + 1) {
                    return false;
                }
                match (ox.int_value(oe), nx.int_value(ne)) {
                    (Some(a), Some(b)) => a == b,
                    (None, None) => match (ox.literal_const(oe), nx.literal_const(ne)) {
                        (Some(a), Some(b)) => self.same_const_value(a, b, depth + 1),
                        _ => false,
                    },
                    _ => false,
                }
            }
            EK::FloatingLiteral => {
                if !self.same_type(on.ty(), nn.ty(), depth + 1) {
                    return false;
                }
                match (ox.literal_const(oe), nx.literal_const(ne)) {
                    (Some(a), Some(b)) => self.same_const_value(a, b, depth + 1),
                    _ => false,
                }
            }
            EK::CharacterLiteral => {
                on.aux() == nn.aux()
                    && on.a() == nn.a()
                    && self.same_type(on.ty(), nn.ty(), depth + 1)
            }
            EK::CXXBoolLiteralExpr => ox.bool_value(oe) == nx.bool_value(ne),
            EK::CXXNullPtrLiteralExpr
            | EK::GNUNullExpr
            | EK::ImplicitValueInitExpr
            | EK::CXXScalarValueInitExpr => self.same_type(on.ty(), nn.ty(), depth + 1),
            EK::StringLiteral => {
                if !self.same_type(on.ty(), nn.ty(), depth + 1) {
                    return false;
                }
                let (Some(sa), Some(sb)) = (
                    crate::ids::StringLitId::try_new(on.a()),
                    crate::ids::StringLitId::try_new(nn.a()),
                ) else {
                    return false;
                };
                let la = self.old_ast.strings.get(sa);
                let lb = self.new_ast.strings.get(sb);
                la == lb
            }
            EK::UnaryOperator => {
                on.aux() == nn.aux()
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
            }
            EK::ParenExpr | EK::PackExpansionExpr | EK::CXXNoexceptExpr => {
                self.same_opt_expr(ExprId::from_raw(on.a()), ExprId::from_raw(nn.a()), depth + 1)
            }
            EK::BinaryOperator
            | EK::ArraySubscriptExpr
            | EK::PackIndexingExpr
            | EK::CXXFoldExpr => {
                on.aux() == nn.aux()
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                    && self.same_opt_expr(
                        ExprId::from_raw(on.b()),
                        ExprId::from_raw(nn.b()),
                        depth + 1,
                    )
            }
            EK::CompoundAssignOperator => {
                on.aux() == nn.aux()
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                    && self.same_expr(
                        ox.compound_assign(oe).rhs,
                        nx.compound_assign(ne).rhs,
                        depth + 1,
                    )
            }
            EK::ConditionalOperator => {
                let [ot, of_] = ox.cond_arms(oe);
                let [nt, nf_] = nx.cond_arms(ne);
                self.same_opt_expr(ExprId::from_raw(on.a()), ExprId::from_raw(nn.a()), depth + 1)
                    && self.same_expr(ot, nt, depth + 1)
                    && self.same_expr(of_, nf_, depth + 1)
            }
            EK::CallExpr | EK::CXXMemberCallExpr | EK::CXXOperatorCallExpr => {
                (on.kind() != EK::CXXOperatorCallExpr || on.aux() == nn.aux())
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                    && self.same_expr_list(ListId::new(on.b()), ListId::new(nn.b()), depth + 1)
            }
            EK::CXXRewrittenBinaryOperator => {
                let (oop, ow) = ox.rewritten_written(oe);
                let (nop, nw) = nx.rewritten_written(ne);
                oop == nop && self.same_expr_list(ow, nw, depth + 1)
            }
            EK::InitListExpr | EK::ParenListExpr | EK::BinaryConditionalOperator => {
                self.same_expr_list(ListId::new(on.a()), ListId::new(nn.a()), depth + 1)
            }
            EK::CStyleCastExpr
            | EK::CXXFunctionalCastExpr
            | EK::CXXStaticCastExpr
            | EK::CXXConstCastExpr
            | EK::CXXReinterpretCastExpr
            | EK::CXXDynamicCastExpr
            | EK::BuiltinBitCastExpr => {
                on.aux() == nn.aux()
                    && on.value_category() == nn.value_category()
                    && self.same_type(on.ty(), nn.ty(), depth + 1)
                    && self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
            }
            EK::CXXUnresolvedConstructExpr => {
                (on.aux() & 1) == (nn.aux() & 1)
                    && self.same_type(
                        ox.unresolved_construct_type(oe),
                        nx.unresolved_construct_type(ne),
                        depth + 1,
                    )
                    && self.same_expr_list(ListId::new(on.a()), ListId::new(nn.a()), depth + 1)
            }
            EK::CXXConstructExpr | EK::CXXTemporaryObjectExpr => {
                self.same_type(on.ty(), nn.ty(), depth + 1)
                    && self.same_entity(ox.constructor(oe), nx.constructor(ne), depth + 1)
                    && self.same_expr_list(ListId::new(on.b()), ListId::new(nn.b()), depth + 1)
            }
            EK::UnaryExprOrTypeTraitExpr => {
                if on.aux() != nn.aux()
                    || on.has(ExprFlags::ARG_IS_TYPE) != nn.has(ExprFlags::ARG_IS_TYPE)
                {
                    return false;
                }
                if on.has(ExprFlags::ARG_IS_TYPE) {
                    self.same_opt_type(ox.trait_type_arg(oe), nx.trait_type_arg(ne), depth + 1)
                } else {
                    self.same_opt_expr(
                        ExprId::from_raw(on.a()),
                        ExprId::from_raw(nn.a()),
                        depth + 1,
                    )
                }
            }
            EK::TypeTraitExpr => {
                if on.aux() != nn.aux() {
                    return false;
                }
                let oa: Vec<QualType> = self.old_ast.lists.iter(ox.type_trait_args(oe)).collect();
                let na: Vec<QualType> = self.new_ast.lists.iter(nx.type_trait_args(ne)).collect();
                oa.len() == na.len()
                    && oa.into_iter().zip(na).all(|(a, b)| self.same_type(a, b, depth + 1))
            }
            EK::ArrayTypeTraitExpr => {
                on.aux() == nn.aux()
                    && self.same_type(ox.array_trait_type(oe), nx.array_trait_type(ne), depth + 1)
                    && self.same_opt_expr(ox.array_trait(oe).dim, nx.array_trait(ne).dim, depth + 1)
            }
            EK::ExpressionTraitExpr => {
                on.aux() == nn.aux()
                    && self.same_expr(
                        ox.expression_trait_operand(oe),
                        nx.expression_trait_operand(ne),
                        depth + 1,
                    )
            }
            EK::SizeOfPackExpr => match (DeclId::from_raw(on.a()), DeclId::from_raw(nn.a())) {
                (Some(a), Some(b)) => self.same_entity(a, b, depth + 1),
                _ => false,
            },
            EK::CXXTypeidExpr => match (ox.typeid_operand(oe), nx.typeid_operand(ne)) {
                (TypeidOperand::Type(a), TypeidOperand::Type(b)) => self.same_type(a, b, depth + 1),
                (TypeidOperand::Expr(a), TypeidOperand::Expr(b)) => self.same_expr(a, b, depth + 1),
                _ => false,
            },
            EK::RequiresExpr => {
                let (Some(or), Some(nr)) =
                    (self.old_ast.requires_of(oe), self.new_ast.requires_of(ne))
                else {
                    return false;
                };
                let op: Vec<DeclId> = self.old_ast.lists.iter(or.params).collect();
                let np: Vec<DeclId> = self.new_ast.lists.iter(nr.params).collect();
                if op.len() != np.len() {
                    return false;
                }
                let saved_len = self.active_pairs.len();
                for (&a, &b) in op.iter().zip(&np) {
                    if !self.same_opt_type(
                        self.old_ast.decls.get(a).ty(),
                        self.new_ast.decls.get(b).ty(),
                        depth + 1,
                    ) {
                        self.active_pairs.truncate(saved_len);
                        return false;
                    }
                    self.active_pairs.push((a, b));
                }
                let oreqs = self.old_ast.templates.requirements(or);
                let nreqs = self.new_ast.templates.requirements(nr);
                if oreqs.len() != nreqs.len() {
                    self.active_pairs.truncate(saved_len);
                    return false;
                }
                let mut all_ok = true;
                for (a, b) in oreqs.iter().zip(nreqs) {
                    let ok = match (*a, *b) {
                        (Requirement::Simple(ea), Requirement::Simple(eb))
                        | (Requirement::Nested(ea), Requirement::Nested(eb)) => {
                            self.same_expr(ea, eb, depth + 1)
                        }
                        (Requirement::Type(ta, _), Requirement::Type(tb, _)) => {
                            self.same_type(ta, tb, depth + 1)
                        }
                        (
                            Requirement::Compound { expr: ea, noexcept: na, constraint: ca },
                            Requirement::Compound { expr: eb, noexcept: nb, constraint: cb },
                        ) => {
                            na.is_some() == nb.is_some()
                                && self.same_expr(ea, eb, depth + 1)
                                && self.same_opt_expr(ca, cb, depth + 1)
                        }
                        _ => false,
                    };
                    if !ok {
                        all_ok = false;
                        break;
                    }
                }
                self.active_pairs.truncate(saved_len);
                all_ok
            }
            // All remaining expression kinds (lambdas, recovery, stmt-exprs, etc.)
            // are strictly denied by default.
            _ => false,
        }
    }
}
