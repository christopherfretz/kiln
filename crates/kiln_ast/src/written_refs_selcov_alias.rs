//! Alias-template parameter-discard analysis for selection coverage
//! (spec/ast.md §18.18, WP-5165).
//!
//! When an alias template discards a template parameter (e.g.
//! `template<class> using Void = void;`), two things happen:
//!
//! 1. Canonical type identity and `Ast::exprs_equivalent` collapse
//!    `Void<typename T::a>` and `Void<typename T::b>` to `void`, so Leg 1
//!    of twin pairing must also compare written discarded dependent alias
//!    arguments.
//! 2. Dependent names written inside a discarded alias argument can go
//!    unsubstituted without a row or miss; with no row in the group they
//!    must fail closed as `Uncovered::DiscardedAliasArg`.

use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{SourceManager, Span};

use super::{PatternNode, PatternRoot, REF_DEPENDENT, WrittenRefs};
use crate::Ast;
use crate::decl::DeclKind;
use crate::expr::{ExprFlags, ExprKind, TypeidOperand};
use crate::ids::{ArgListId, DeclId, ExprId, NnsId, QualType, RawId, TemplateNameId, TypeId};
use crate::reflect::Reflectee;
use crate::templates::Requirement;
use crate::types::{
    ArgView, ExcSpec, ExprOperand, FIRST_USER_TYPE, Nns, TemplateArg, TemplateName, TypeFlags,
    TypeOfOperand, TypeView,
};

/// Step budget per AST walk; exceeding it fails closed.
const WALK_BUDGET: usize = 8192;

/// Which parameters of a `TypeAliasTemplate` are referenced by its RHS
/// (recursively ignoring slots discarded by nested alias templates).
#[derive(Clone, Debug)]
struct AliasParamUsage {
    /// Total number of template parameters in the alias template's head.
    num_params: u16,
    /// Minimum number of explicit arguments required before any pack or default.
    min_explicit_args: u16,
    /// Index of the trailing parameter pack, if any.
    pack_index: Option<u16>,
    /// Parameter indices at the alias template's own depth used by its RHS.
    used: FxHashSet<u16>,
    /// True if the alias could not be analyzed completely (fail closed).
    unknown: bool,
}

impl AliasParamUsage {
    fn fail_closed() -> Self {
        Self {
            num_params: 0,
            min_explicit_args: 0,
            pack_index: None,
            used: FxHashSet::default(),
            unknown: true,
        }
    }

    fn discards_any(&self) -> bool {
        self.unknown || self.used.len() < usize::from(self.num_params)
    }

    fn discards_all(&self) -> bool {
        self.unknown || self.used.is_empty()
    }

    fn arg_is_discarded(&self, arg_index: usize) -> bool {
        if self.unknown {
            return true;
        }
        let idx = u16::try_from(arg_index).unwrap_or(u16::MAX);
        let p = match self.pack_index {
            Some(pack) if idx >= pack => pack,
            _ => idx,
        };
        if p >= self.num_params {
            return true;
        }
        !self.used.contains(&p)
    }
}

/// Memoized [`AliasParamUsage`] per canonical `TypeAliasTemplate` declaration.
#[derive(Default)]
struct AliasUsageCache {
    map: FxHashMap<DeclId, AliasParamUsage>,
    visiting: FxHashSet<DeclId>,
}

impl AliasUsageCache {
    fn usage(&mut self, ast: &Ast, alias_tmpl: DeclId) -> AliasParamUsage {
        let first = ast.first(alias_tmpl);
        if let Some(u) = self.map.get(&first) {
            return u.clone();
        }
        if !self.visiting.insert(first) {
            return AliasParamUsage::fail_closed();
        }
        let computed = self.compute(ast, first);
        self.visiting.remove(&first);
        self.map.insert(first, computed.clone());
        computed
    }

    fn compute(&mut self, ast: &Ast, alias_tmpl: DeclId) -> AliasParamUsage {
        if ast.decls.get(alias_tmpl).kind() != DeclKind::TypeAliasTemplate {
            return AliasParamUsage::fail_closed();
        }
        let Some(info) = ast.template_info(alias_tmpl) else {
            return AliasParamUsage::fail_closed();
        };
        let Some(pattern) = info.pattern else {
            return AliasParamUsage::fail_closed();
        };
        let Some(td) = ast.decls.typedef(pattern) else {
            return AliasParamUsage::fail_closed();
        };
        let head = ast.templates.param_list(info.params);
        let params: Vec<DeclId> = ast.lists.iter::<DeclId>(head.params).collect();
        let Ok(num_params) = u16::try_from(params.len()) else {
            return AliasParamUsage::fail_closed();
        };
        if num_params == 0 {
            return AliasParamUsage {
                num_params: 0,
                min_explicit_args: 0,
                pack_index: None,
                used: FxHashSet::default(),
                unknown: false,
            };
        }
        let Some(first_parm) = ast.template_parm(params[0]) else {
            return AliasParamUsage::fail_closed();
        };
        let target_depth = u32::from(first_parm.depth);
        let pack_index = params.iter().enumerate().find_map(|(i, &p)| {
            ast.template_parm(p).filter(|pi| pi.pack).and_then(|_| u16::try_from(i).ok())
        });
        let mut min_explicit_args = num_params;
        for redecl in ast.redecls_of(alias_tmpl) {
            let Some(ri) = ast.template_info(redecl) else { continue };
            let rhead = ast.templates.param_list(ri.params);
            let req = ast
                .lists
                .iter::<DeclId>(rhead.params)
                .take_while(|&p| {
                    !ast.template_parm(p).is_some_and(|pi| pi.pack)
                        && ast.templates.defaults.get(p).is_none()
                        && ast.templates.inherited_defaults.get(p).is_none()
                })
                .count();
            if let Ok(req_u16) = u16::try_from(req) {
                min_explicit_args = min_explicit_args.min(req_u16);
            }
        }
        let mut used = FxHashSet::default();
        let mut budget = WALK_BUDGET;
        let ok =
            self.collect_used_in_type(ast, td.underlying, target_depth, &mut used, &mut budget);
        if !ok {
            return AliasParamUsage::fail_closed();
        }
        AliasParamUsage { num_params, min_explicit_args, pack_index, used, unknown: false }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
    fn collect_used_in_type(
        &mut self,
        ast: &Ast,
        q: QualType,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        match ast.types.view(q.ty()) {
            TypeView::Builtin(_)
            | TypeView::Invalid
            | TypeView::Record(_)
            | TypeView::Enum(_)
            | TypeView::UnresolvedUsing(_) => true,
            TypeView::BitInt { width_expr, .. } => {
                width_expr.is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget))
            }
            TypeView::DependentBitInt { width, .. } => {
                self.collect_used_in_expr_op(ast, width, depth, used, budget)
            }
            TypeView::Pointer(inner)
            | TypeView::LValueRef(inner)
            | TypeView::RValueRef(inner)
            | TypeView::IncompleteArray(inner)
            | TypeView::Paren(inner)
            | TypeView::Complex(inner)
            | TypeView::Atomic(inner)
            | TypeView::ExtQual { base: inner, .. }
            | TypeView::Typedef { underlying: inner, .. }
            | TypeView::Using { underlying: inner, .. }
            | TypeView::SubstTemplateTypeParm { replacement: inner, .. }
            | TypeView::InjectedClassName { injected: inner, .. }
            | TypeView::PackExpansion { pattern: inner, .. } => {
                self.collect_used_in_type(ast, inner, depth, used, budget)
            }
            TypeView::QualifiedArray { base, .. } => {
                self.collect_used_in_type(ast, QualType::unqual(base), depth, used, budget)
            }
            TypeView::MemberPointer { pointee, class } => {
                self.collect_used_in_type(ast, pointee, depth, used, budget)
                    && self.collect_used_in_type(ast, QualType::unqual(class), depth, used, budget)
            }
            TypeView::ConstantArray(ca) => {
                self.collect_used_in_type(ast, ca.elem, depth, used, budget)
                    && ca
                        .size_expr
                        .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget))
            }
            TypeView::VariableArray { elem, size } => {
                self.collect_used_in_type(ast, elem, depth, used, budget)
                    && self.collect_used_in_expr(ast, size, depth, used, budget)
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. } => {
                self.collect_used_in_type(ast, elem, depth, used, budget)
                    && self.collect_used_in_expr_op(ast, size, depth, used, budget)
            }
            TypeView::DependentAddrSpace { pointee, space } => {
                self.collect_used_in_type(ast, pointee, depth, used, budget)
                    && self.collect_used_in_expr_op(ast, space, depth, used, budget)
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.collect_used_in_type(ast, elem, depth, used, budget)
                    && size_expr
                        .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget))
            }
            TypeView::Function(p) => {
                if !self.collect_used_in_type(ast, p.ret(), depth, used, budget) {
                    return false;
                }
                for &pt in ast.types.params(&p) {
                    if !self.collect_used_in_type(ast, pt, depth, used, budget) {
                        return false;
                    }
                }
                match ast.types.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => {
                        self.collect_used_in_expr(ast, expr, depth, used, budget)
                    }
                    ExcSpec::DependentNoexcept(prof) => ast
                        .types
                        .profile_expr(prof)
                        .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
                    ExcSpec::Dynamic(tl) => ast
                        .types
                        .type_list_types(tl)
                        .iter()
                        .all(|&t| self.collect_used_in_type(ast, t, depth, used, budget)),
                    _ => true,
                }
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.collect_used_in_nns(ast, n, depth, used, budget))
                    && self.collect_used_in_type(ast, named, depth, used, budget)
            }
            TypeView::TemplateTypeParm(d) => {
                if let Some(p) = ast.template_parm(d)
                    && u32::from(p.depth) == depth
                {
                    used.insert(p.index);
                }
                true
            }
            TypeView::CanonTemplateTypeParm { depth: d, index, .. } => {
                if d == depth
                    && let Ok(i) = u16::try_from(index)
                {
                    used.insert(i);
                }
                true
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => {
                self.collect_used_in_args(ast, pack, depth, used, budget, None)
            }
            TypeView::TemplateSpecialization { name, args, alias, .. } => {
                if !self.collect_used_in_tname(ast, name, depth, used, budget) {
                    return false;
                }
                let inner_usage = if alias {
                    resolve_alias_template(ast, name).map(|t| self.usage(ast, t))
                } else {
                    None
                };
                self.collect_used_in_args(ast, args, depth, used, budget, inner_usage.as_ref())
            }
            TypeView::DependentName { nns, .. } => {
                self.collect_used_in_nns(ast, nns, depth, used, budget)
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.collect_used_in_nns(ast, nns, depth, used, budget)
                    && self.collect_used_in_args(ast, args, depth, used, budget, None)
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.collect_used_in_type(ast, pattern, depth, used, budget)
                    && self.collect_used_in_expr_op(ast, index, depth, used, budget)
            }
            TypeView::Decltype { expr, .. } => {
                self.collect_used_in_expr(ast, expr, depth, used, budget)
            }
            TypeView::DependentDecltype(prof) => ast
                .types
                .profile_expr(prof)
                .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.collect_used_in_expr(ast, e, depth, used, budget),
                TypeOfOperand::Type(t) => self.collect_used_in_type(ast, t, depth, used, budget),
                TypeOfOperand::Profile(prof) => ast
                    .types
                    .profile_expr(prof)
                    .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
            },
            TypeView::UnaryTransform { base, .. } => {
                self.collect_used_in_type(ast, base, depth, used, budget)
            }
            TypeView::Auto { deduced, args, .. } => {
                deduced.is_none_or(|t| self.collect_used_in_type(ast, t, depth, used, budget))
                    && args.is_none_or(|l| {
                        self.collect_used_in_args(ast, l, depth, used, budget, None)
                    })
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.collect_used_in_tname(ast, name, depth, used, budget)
                    && deduced
                        .is_none_or(|t| self.collect_used_in_type(ast, t, depth, used, budget))
            }
            TypeView::Attributed { modified, .. } => {
                self.collect_used_in_type(ast, modified, depth, used, budget)
            }
            TypeView::Splice { operand, .. } => {
                self.collect_used_in_expr_op(ast, operand, depth, used, budget)
            }
            TypeView::Decayed { original, .. } => {
                self.collect_used_in_type(ast, original, depth, used, budget)
            }
        }
    }

    fn collect_used_in_expr_op(
        &mut self,
        ast: &Ast,
        op: ExprOperand,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        match op {
            ExprOperand::Expr(e) => self.collect_used_in_expr(ast, e, depth, used, budget),
            ExprOperand::Profile(p) => ast
                .types
                .profile_expr(p)
                .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
        }
    }

    fn collect_used_in_nns(
        &mut self,
        ast: &Ast,
        nns: NnsId,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        match ast.types.nns_view(nns) {
            Nns::Global => true,
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => {
                prefix.is_none_or(|p| self.collect_used_in_nns(ast, p, depth, used, budget))
            }
            Nns::Type { prefix, ty, .. } => {
                prefix.is_none_or(|p| self.collect_used_in_nns(ast, p, depth, used, budget))
                    && self.collect_used_in_type(ast, ty, depth, used, budget)
            }
            Nns::Splice(e) => self.collect_used_in_expr(ast, e, depth, used, budget),
        }
    }

    fn collect_used_in_tname(
        &mut self,
        ast: &Ast,
        tn: TemplateNameId,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        match ast.types.template_name_view(tn) {
            TemplateName::Template(d) => {
                if let Some(p) = ast.template_parm(d)
                    && u32::from(p.depth) == depth
                {
                    used.insert(p.index);
                }
                true
            }
            TemplateName::TemplateTemplateParm { depth: d, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth: d, index, .. } => {
                if d == depth
                    && let Ok(i) = u16::try_from(index)
                {
                    used.insert(i);
                }
                true
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                self.collect_used_in_nns(ast, nns, depth, used, budget)
                    && self.collect_used_in_tname(ast, underlying, depth, used, budget)
            }
            TemplateName::Using { underlying, .. }
            | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
                self.collect_used_in_tname(ast, underlying, depth, used, budget)
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.collect_used_in_nns(ast, nns, depth, used, budget)
            }
            TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
                self.collect_used_in_args(ast, args, depth, used, budget, None)
            }
            TemplateName::Overloaded(_) => true,
            TemplateName::Splice { expr, .. } => {
                self.collect_used_in_expr(ast, expr, depth, used, budget)
            }
            TemplateName::SpliceProfile(p) => ast
                .types
                .profile_expr(p)
                .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
        }
    }

    fn collect_used_in_args(
        &mut self,
        ast: &Ast,
        list: ArgListId,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
        filter: Option<&AliasParamUsage>,
    ) -> bool {
        for (i, &arg) in ast.types.args(list).iter().enumerate() {
            if filter.is_some_and(|u| u.arg_is_discarded(i)) {
                continue;
            }
            if !self.collect_used_in_arg(ast, arg, depth, used, budget) {
                return false;
            }
        }
        true
    }

    fn collect_used_in_arg(
        &mut self,
        ast: &Ast,
        arg: TemplateArg,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        match arg.view() {
            ArgView::Null => true,
            ArgView::Type(t) | ArgView::Value { ty: t, .. } => {
                self.collect_used_in_type(ast, t, depth, used, budget)
            }
            ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                self.collect_used_in_tname(ast, tn, depth, used, budget)
            }
            ArgView::Expr { expr, .. } => self.collect_used_in_expr(ast, expr, depth, used, budget),
            ArgView::Profile(p) => ast
                .types
                .profile_expr(p)
                .is_none_or(|e| self.collect_used_in_expr(ast, e, depth, used, budget)),
            ArgView::Pack(inner) => {
                self.collect_used_in_args(ast, inner, depth, used, budget, None)
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind carrying types or args")]
    fn collect_used_in_expr(
        &mut self,
        ast: &Ast,
        root: ExprId,
        depth: u32,
        used: &mut FxHashSet<u16>,
        budget: &mut usize,
    ) -> bool {
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            let n = ast.exprs.get(e);
            match n.kind() {
                ExprKind::DeclRefExpr => {
                    let d = ast.exprs.decl(e);
                    if let Some(p) = ast.template_parm(d)
                        && u32::from(p.depth) == depth
                    {
                        used.insert(p.index);
                    }
                    if let Some(ex) = ast.exprs.decl_ref_extra(e) {
                        if let Some(q) = ex.qualifier
                            && !self.collect_used_in_nns(ast, q, depth, used, budget)
                        {
                            return false;
                        }
                        if let Some(l) = ex.template_args
                            && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                        {
                            return false;
                        }
                    }
                }
                ExprKind::MemberExpr => {
                    if let Some(ex) = ast.exprs.decl_ref_extra(e) {
                        if let Some(q) = ex.qualifier
                            && !self.collect_used_in_nns(ast, q, depth, used, budget)
                        {
                            return false;
                        }
                        if let Some(l) = ex.template_args
                            && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                        {
                            return false;
                        }
                    }
                }
                ExprKind::SizeOfPackExpr => {
                    if let Some(d) = DeclId::from_raw(n.a())
                        && let Some(p) = ast.template_parm(d)
                        && u32::from(p.depth) == depth
                    {
                        used.insert(p.index);
                    }
                }
                ExprKind::UnresolvedLookupExpr | ExprKind::CXXDependentScopeMemberExpr => {
                    if let Some(&nns) = ast.templates.expr_nns.get(e)
                        && !self.collect_used_in_nns(ast, nns, depth, used, budget)
                    {
                        return false;
                    }
                    if let Some(&l) = ast.templates.expr_targs.get(e)
                        && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                    {
                        return false;
                    }
                }
                ExprKind::DependentScopeDeclRefExpr => {
                    if let Some(nns) = NnsId::from_raw(n.a())
                        && !self.collect_used_in_nns(ast, nns, depth, used, budget)
                    {
                        return false;
                    }
                    if let Some(&l) = ast.templates.expr_targs.get(e)
                        && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                    {
                        return false;
                    }
                }
                ExprKind::ConceptSpecializationExpr => {
                    if let Some(c) = DeclId::from_raw(n.a())
                        && let Some(p) = ast.template_parm(c)
                        && u32::from(p.depth) == depth
                    {
                        used.insert(p.index);
                    }
                    if let Some(l) = ast.exprs.concept_spec_args(e)
                        && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                    {
                        return false;
                    }
                }
                ExprKind::UnaryExprOrTypeTraitExpr if n.has(ExprFlags::ARG_IS_TYPE) => {
                    if let Some(t) = ast.exprs.trait_type_arg(e)
                        && !self.collect_used_in_type(ast, t, depth, used, budget)
                    {
                        return false;
                    }
                }
                ExprKind::TypeTraitExpr => {
                    let l = ast.exprs.type_trait_args(e);
                    for t in ast.lists.iter::<QualType>(l) {
                        if !self.collect_used_in_type(ast, t, depth, used, budget) {
                            return false;
                        }
                    }
                }
                ExprKind::ArrayTypeTraitExpr => {
                    let t = ast.exprs.array_trait_type(e);
                    if !self.collect_used_in_type(ast, t, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CXXTypeidExpr => {
                    if let TypeidOperand::Type(t) = ast.exprs.typeid_operand(e)
                        && !self.collect_used_in_type(ast, t, depth, used, budget)
                    {
                        return false;
                    }
                }
                ExprKind::CXXUnresolvedConstructExpr => {
                    let t = ast.exprs.unresolved_construct_type(e);
                    if !self.collect_used_in_type(ast, t, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CompoundLiteralExpr => {
                    let t = ast.exprs.compound_literal_written_type(e);
                    if !self.collect_used_in_type(ast, t, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CXXNewExpr => {
                    let ne = ast.exprs.new_extra(e);
                    if !self.collect_used_in_type(ast, ne.allocated_ty, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CXXPseudoDestructorExpr => {
                    let (_, _, destroyed) = ast.exprs.pseudo_destructor(e);
                    if !self.collect_used_in_type(ast, destroyed, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CXXReflectExpr => {
                    if ast.exprs.reflect_dependent_name(e).is_none()
                        && ast.exprs.reflect_value(e).is_none()
                    {
                        match ast.reflect_operand(e) {
                            Reflectee::Type(q) => {
                                if !self.collect_used_in_type(ast, q, depth, used, budget) {
                                    return false;
                                }
                            }
                            Reflectee::Template(tn) => {
                                if !self.collect_used_in_tname(ast, tn, depth, used, budget) {
                                    return false;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ExprKind::CXXSpliceExpr => {
                    if let Some(l) = ast.exprs.splice_template_args(e)
                        && !self.collect_used_in_args(ast, l, depth, used, budget, None)
                    {
                        return false;
                    }
                }
                ExprKind::RequiresExpr => {
                    if let Some(r) = ast.requires_of(e) {
                        for p in ast.lists.iter::<DeclId>(r.params) {
                            if let Some(t) = ast.decls.get(p).ty()
                                && !self.collect_used_in_type(ast, t, depth, used, budget)
                            {
                                return false;
                            }
                        }
                        for req in ast.templates.requirements(r) {
                            match *req {
                                Requirement::Simple(s) | Requirement::Nested(s) => stack.push(s),
                                Requirement::Type(t, _) => {
                                    if !self.collect_used_in_type(ast, t, depth, used, budget) {
                                        return false;
                                    }
                                }
                                Requirement::Compound { expr, constraint, .. } => {
                                    stack.push(expr);
                                    if let Some(c) = constraint {
                                        stack.push(c);
                                    }
                                }
                            }
                        }
                    }
                }
                k if k.is_cast() => {
                    let t = ast.exprs.cast_written_type(e).unwrap_or(n.ty());
                    if !self.collect_used_in_type(ast, t, depth, used, budget) {
                        return false;
                    }
                }
                ExprKind::CXXScalarValueInitExpr
                | ExprKind::ImplicitValueInitExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXParenListInitExpr => {
                    if !self.collect_used_in_type(ast, n.ty(), depth, used, budget) {
                        return false;
                    }
                }
                _ => {}
            }
            ast.exprs.children_into(e, &ast.lists, &mut stack);
        }
        true
    }
}

/// Unwraps `Qualified`/`Using` sugar on a `TemplateNameId` to find its
/// `TypeAliasTemplate` declaration (first decl), if it names one.
fn resolve_alias_template(ast: &Ast, mut tn: TemplateNameId) -> Option<DeclId> {
    for _ in 0..32 {
        match ast.types.template_name_view(tn) {
            TemplateName::Template(d) => {
                let first = ast.first(d);
                return (ast.decls.get(first).kind() == DeclKind::TypeAliasTemplate)
                    .then_some(first);
            }
            TemplateName::Qualified { underlying, .. } | TemplateName::Using { underlying, .. } => {
                tn = underlying;
            }
            _ => return None,
        }
    }
    None
}

/// True if `arg` contains any dependent or instantiation-dependent construct,
/// including inside written alias-template arguments whose expansion dropped
/// the dependency.
fn arg_has_dependent(ast: &Ast, arg: TemplateArg, budget: &mut usize) -> bool {
    if *budget == 0 {
        return true;
    }
    *budget -= 1;
    match arg.view() {
        ArgView::Null => false,
        ArgView::Type(t) | ArgView::Value { ty: t, .. } => type_has_dependent(ast, t, budget),
        ArgView::Template(tn) => {
            ast.types.template_name_flags(tn).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        }
        ArgView::TemplateExpansion { .. } => true,
        ArgView::Expr { expr, .. } => expr_has_dependent(ast, expr, budget),
        ArgView::Profile(p) => {
            ast.types.profile_expr(p).is_none_or(|e| expr_has_dependent(ast, e, budget))
        }
        ArgView::Pack(l) => {
            ast.types.arg_list_flags(l).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
                || ast.types.args(l).iter().any(|&a| arg_has_dependent(ast, a, budget))
        }
    }
}

fn type_has_dependent(ast: &Ast, q: QualType, budget: &mut usize) -> bool {
    if ast.types.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
        return true;
    }
    if *budget == 0 {
        return true;
    }
    *budget -= 1;
    match ast.types.view(q.ty()) {
        TypeView::TemplateSpecialization { args, .. } => {
            ast.types.args(args).iter().any(|&a| arg_has_dependent(ast, a, budget))
        }
        TypeView::Pointer(inner)
        | TypeView::LValueRef(inner)
        | TypeView::RValueRef(inner)
        | TypeView::IncompleteArray(inner)
        | TypeView::Paren(inner)
        | TypeView::Complex(inner)
        | TypeView::Atomic(inner)
        | TypeView::ExtQual { base: inner, .. }
        | TypeView::Typedef { underlying: inner, .. }
        | TypeView::Using { underlying: inner, .. }
        | TypeView::Elaborated { named: inner, .. }
        | TypeView::Attributed { modified: inner, .. }
        | TypeView::Decayed { original: inner, .. }
        | TypeView::SubstTemplateTypeParm { replacement: inner, .. } => {
            type_has_dependent(ast, inner, budget)
        }
        TypeView::QualifiedArray { base, .. } => {
            type_has_dependent(ast, QualType::unqual(base), budget)
        }
        TypeView::MemberPointer { pointee, class } => {
            type_has_dependent(ast, pointee, budget)
                || type_has_dependent(ast, QualType::unqual(class), budget)
        }
        TypeView::ConstantArray(ca) => {
            type_has_dependent(ast, ca.elem, budget)
                || ca.size_expr.is_some_and(|e| expr_has_dependent(ast, e, budget))
        }
        TypeView::Function(p) => {
            type_has_dependent(ast, p.ret(), budget)
                || ast.types.params(&p).iter().any(|&pt| type_has_dependent(ast, pt, budget))
        }
        TypeView::Decltype { expr, .. } => expr_has_dependent(ast, expr, budget),
        _ => false,
    }
}

fn expr_has_dependent(ast: &Ast, e: ExprId, budget: &mut usize) -> bool {
    let n = ast.exprs.get(e);
    if n.is_type_dependent() || n.is_value_dependent() || n.is_instantiation_dependent() {
        return true;
    }
    if *budget == 0 {
        return true;
    }
    *budget -= 1;
    let mut stack = vec![e];
    while let Some(cur) = stack.pop() {
        let cn = ast.exprs.get(cur);
        if cn.is_type_dependent() || cn.is_value_dependent() || cn.is_instantiation_dependent() {
            return true;
        }
        if *budget == 0 {
            return true;
        }
        *budget -= 1;
        if let Some(ex) = ast.exprs.decl_ref_extra(cur)
            && let Some(l) = ex.template_args
            && ast.types.args(l).iter().any(|&a| arg_has_dependent(ast, a, budget))
        {
            return true;
        }
        if cn.kind() == ExprKind::UnaryExprOrTypeTraitExpr
            && cn.has(ExprFlags::ARG_IS_TYPE)
            && ast.exprs.trait_type_arg(cur).is_some_and(|t| type_has_dependent(ast, t, budget))
        {
            return true;
        }
        ast.exprs.children_into(cur, &ast.lists, &mut stack);
    }
    false
}

/// Collects every `(alias_first, arg)` where `alias_first` is a
/// `TypeAliasTemplate` that discards `arg` and `arg` is dependent, walking
/// the written AST of `root` without collapsing alias sugar. Returns `None`
/// if the walk budget is exceeded (fail closed).
fn discarded_alias_args_of_root(
    ast: &Ast,
    root: PatternRoot,
    cache: &mut AliasUsageCache,
) -> Option<Vec<(DeclId, TemplateArg)>> {
    let mut out = Vec::new();
    let mut budget = WALK_BUDGET;
    let ok = match root {
        PatternRoot::Type(t) => collect_discarded_in_type(ast, t, cache, &mut out, &mut budget),
        PatternRoot::Expr(e) => collect_discarded_in_expr(ast, e, cache, &mut out, &mut budget),
        PatternRoot::Exception(exc) => match exc {
            ExcSpec::NoexceptExpr { expr, .. } => {
                collect_discarded_in_expr(ast, expr, cache, &mut out, &mut budget)
            }
            ExcSpec::DependentNoexcept(prof) => ast
                .types
                .profile_expr(prof)
                .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, &mut out, &mut budget)),
            ExcSpec::Dynamic(tl) => ast
                .types
                .type_list_types(tl)
                .iter()
                .all(|&t| collect_discarded_in_type(ast, t, cache, &mut out, &mut budget)),
            _ => true,
        },
        PatternRoot::Contract(stmt) => collect_discarded_in_expr(
            ast,
            ast.stmts.contract_cond(stmt),
            cache,
            &mut out,
            &mut budget,
        ),
        PatternRoot::Arguments(_, args) => {
            collect_discarded_in_args(ast, args, cache, &mut out, &mut budget)
        }
        PatternRoot::Head(head) => {
            let h = *ast.templates.param_list(head);
            let mut ok = true;
            for p in ast.lists.iter::<DeclId>(h.params) {
                if let Some(t) = ast.decls.get(p).ty() {
                    ok &= collect_discarded_in_type(ast, t, cache, &mut out, &mut budget);
                }
                if let Some(info) = ast.template_parm(p) {
                    if let Some(c) = info.constraint {
                        ok &= collect_discarded_in_expr(ast, c, cache, &mut out, &mut budget);
                    }
                    if let Some(sub) = info.params {
                        let sub_out =
                            discarded_alias_args_of_root(ast, PatternRoot::Head(sub), cache)?;
                        out.extend(sub_out);
                    }
                }
            }
            if let Some(req) = h.requires {
                ok &= collect_discarded_in_expr(ast, req, cache, &mut out, &mut budget);
            }
            ok
        }
    };
    ok.then_some(out)
}

/// Compares two lists of discarded dependent alias arguments for structural
/// equivalence, recursively checking nested discarded alias arguments.
fn discarded_alias_args_equivalent(
    ast: &Ast,
    a: &[(DeclId, TemplateArg)],
    b: &[(DeclId, TemplateArg)],
    cache: &mut AliasUsageCache,
) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter()
        .zip(b)
        .all(|(&(da, aa), &(db, ab))| da == db && template_args_equivalent(ast, aa, ab, cache, 32))
}

fn template_args_equivalent(
    ast: &Ast,
    a: TemplateArg,
    b: TemplateArg,
    cache: &mut AliasUsageCache,
    depth: u8,
) -> bool {
    if depth == 0 {
        return false;
    }
    match (a.view(), b.view()) {
        (ArgView::Null, ArgView::Null) => true,
        (ArgView::Type(ta), ArgView::Type(tb)) => {
            if ast.types.canonical(ta) != ast.types.canonical(tb) {
                return false;
            }
            let (Some(da), Some(db)) = (
                discarded_alias_args_of_root(ast, PatternRoot::Type(ta), cache),
                discarded_alias_args_of_root(ast, PatternRoot::Type(tb), cache),
            ) else {
                return false;
            };
            da.len() == db.len()
                && da.iter().zip(&db).all(|(&(xa, ya), &(xb, yb))| {
                    xa == xb && template_args_equivalent(ast, ya, yb, cache, depth - 1)
                })
        }
        (ArgView::Value { ty: ta, value: va }, ArgView::Value { ty: tb, value: vb }) => {
            va == vb && ast.types.canonical(ta) == ast.types.canonical(tb)
        }
        (ArgView::Template(ta), ArgView::Template(tb)) => {
            ast.types.canonical_template_name(ta) == ast.types.canonical_template_name(tb)
        }
        (
            ArgView::TemplateExpansion { name: ta, num_expansions: na },
            ArgView::TemplateExpansion { name: tb, num_expansions: nb },
        ) => {
            na == nb
                && ast.types.canonical_template_name(ta) == ast.types.canonical_template_name(tb)
        }
        (ArgView::Expr { expr: ea, .. }, ArgView::Expr { expr: eb, .. }) => {
            if !ast.exprs_equivalent(ea, eb) {
                return false;
            }
            let (Some(da), Some(db)) = (
                discarded_alias_args_of_root(ast, PatternRoot::Expr(ea), cache),
                discarded_alias_args_of_root(ast, PatternRoot::Expr(eb), cache),
            ) else {
                return false;
            };
            da.len() == db.len()
                && da.iter().zip(&db).all(|(&(xa, ya), &(xb, yb))| {
                    xa == xb && template_args_equivalent(ast, ya, yb, cache, depth - 1)
                })
        }
        (ArgView::Profile(pa), ArgView::Profile(pb)) => {
            match (ast.types.profile_expr(pa), ast.types.profile_expr(pb)) {
                (Some(ea), Some(eb)) => {
                    ast.exprs_equivalent(ea, eb)
                        && match (
                            discarded_alias_args_of_root(ast, PatternRoot::Expr(ea), cache),
                            discarded_alias_args_of_root(ast, PatternRoot::Expr(eb), cache),
                        ) {
                            (Some(da), Some(db)) => {
                                da.len() == db.len()
                                    && da.iter().zip(&db).all(|(&(xa, ya), &(xb, yb))| {
                                        xa == xb
                                            && template_args_equivalent(
                                                ast,
                                                ya,
                                                yb,
                                                cache,
                                                depth - 1,
                                            )
                                    })
                            }
                            _ => false,
                        }
                }
                _ => pa == pb,
            }
        }
        (ArgView::Pack(la), ArgView::Pack(lb)) => {
            let (sa, sb) = (ast.types.args(la), ast.types.args(lb));
            sa.len() == sb.len()
                && sa
                    .iter()
                    .zip(sb)
                    .all(|(&x, &y)| template_args_equivalent(ast, x, y, cache, depth - 1))
        }
        _ => false,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
fn collect_discarded_in_type(
    ast: &Ast,
    q: QualType,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    match ast.types.view(q.ty()) {
        TypeView::Builtin(_)
        | TypeView::Invalid
        | TypeView::Record(_)
        | TypeView::Enum(_)
        | TypeView::UnresolvedUsing(_)
        | TypeView::TemplateTypeParm(_)
        | TypeView::CanonTemplateTypeParm { .. } => true,
        TypeView::BitInt { width_expr, .. } => {
            width_expr.is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget))
        }
        TypeView::DependentBitInt { width, .. } => {
            collect_discarded_in_expr_op(ast, width, cache, out, budget)
        }
        TypeView::Pointer(inner)
        | TypeView::LValueRef(inner)
        | TypeView::RValueRef(inner)
        | TypeView::IncompleteArray(inner)
        | TypeView::Paren(inner)
        | TypeView::Complex(inner)
        | TypeView::Atomic(inner)
        | TypeView::ExtQual { base: inner, .. }
        | TypeView::Typedef { underlying: inner, .. }
        | TypeView::Using { underlying: inner, .. }
        | TypeView::SubstTemplateTypeParm { replacement: inner, .. }
        | TypeView::InjectedClassName { injected: inner, .. }
        | TypeView::PackExpansion { pattern: inner, .. } => {
            collect_discarded_in_type(ast, inner, cache, out, budget)
        }
        TypeView::QualifiedArray { base, .. } => {
            collect_discarded_in_type(ast, QualType::unqual(base), cache, out, budget)
        }
        TypeView::MemberPointer { pointee, class } => {
            collect_discarded_in_type(ast, pointee, cache, out, budget)
                && collect_discarded_in_type(ast, QualType::unqual(class), cache, out, budget)
        }
        TypeView::ConstantArray(ca) => {
            collect_discarded_in_type(ast, ca.elem, cache, out, budget)
                && ca
                    .size_expr
                    .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget))
        }
        TypeView::VariableArray { elem, size } => {
            collect_discarded_in_type(ast, elem, cache, out, budget)
                && collect_discarded_in_expr(ast, size, cache, out, budget)
        }
        TypeView::DependentSizedArray { elem, size }
        | TypeView::DependentVector { elem, size, .. } => {
            collect_discarded_in_type(ast, elem, cache, out, budget)
                && collect_discarded_in_expr_op(ast, size, cache, out, budget)
        }
        TypeView::DependentAddrSpace { pointee, space } => {
            collect_discarded_in_type(ast, pointee, cache, out, budget)
                && collect_discarded_in_expr_op(ast, space, cache, out, budget)
        }
        TypeView::Vector { elem, size_expr, .. } => {
            collect_discarded_in_type(ast, elem, cache, out, budget)
                && size_expr.is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget))
        }
        TypeView::Function(p) => {
            if !collect_discarded_in_type(ast, p.ret(), cache, out, budget) {
                return false;
            }
            for &pt in ast.types.params(&p) {
                if !collect_discarded_in_type(ast, pt, cache, out, budget) {
                    return false;
                }
            }
            match ast.types.exc_spec(&p) {
                ExcSpec::NoexceptExpr { expr, .. } => {
                    collect_discarded_in_expr(ast, expr, cache, out, budget)
                }
                ExcSpec::DependentNoexcept(prof) => ast
                    .types
                    .profile_expr(prof)
                    .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
                ExcSpec::Dynamic(tl) => ast
                    .types
                    .type_list_types(tl)
                    .iter()
                    .all(|&t| collect_discarded_in_type(ast, t, cache, out, budget)),
                _ => true,
            }
        }
        TypeView::Elaborated { nns, named, .. } => {
            nns.is_none_or(|n| collect_discarded_in_nns(ast, n, cache, out, budget))
                && collect_discarded_in_type(ast, named, cache, out, budget)
        }
        TypeView::SubstTemplateTypeParmPack { pack, .. } => {
            collect_discarded_in_args(ast, pack, cache, out, budget)
        }
        TypeView::TemplateSpecialization { name, args, alias, .. } => {
            if !collect_discarded_in_tname(ast, name, cache, out, budget) {
                return false;
            }
            if alias && let Some(alias_first) = resolve_alias_template(ast, name) {
                let usage = cache.usage(ast, alias_first);
                for (i, &arg) in ast.types.args(args).iter().enumerate() {
                    if usage.arg_is_discarded(i) {
                        if arg_has_dependent(ast, arg, budget) {
                            out.push((alias_first, arg));
                        }
                    } else if !collect_discarded_in_arg(ast, arg, cache, out, budget) {
                        return false;
                    }
                }
                return true;
            }
            collect_discarded_in_args(ast, args, cache, out, budget)
        }
        TypeView::DependentName { nns, .. } => {
            collect_discarded_in_nns(ast, nns, cache, out, budget)
        }
        TypeView::DependentTemplateSpecialization { nns, args, .. } => {
            collect_discarded_in_nns(ast, nns, cache, out, budget)
                && collect_discarded_in_args(ast, args, cache, out, budget)
        }
        TypeView::PackIndexing { pattern, index, .. } => {
            collect_discarded_in_type(ast, pattern, cache, out, budget)
                && collect_discarded_in_expr_op(ast, index, cache, out, budget)
        }
        TypeView::Decltype { expr, .. } => collect_discarded_in_expr(ast, expr, cache, out, budget),
        TypeView::DependentDecltype(prof) => ast
            .types
            .profile_expr(prof)
            .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
        TypeView::TypeOf { operand, .. } => match operand {
            TypeOfOperand::Expr(e) => collect_discarded_in_expr(ast, e, cache, out, budget),
            TypeOfOperand::Type(t) => collect_discarded_in_type(ast, t, cache, out, budget),
            TypeOfOperand::Profile(prof) => ast
                .types
                .profile_expr(prof)
                .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
        },
        TypeView::UnaryTransform { base, .. } => {
            collect_discarded_in_type(ast, base, cache, out, budget)
        }
        TypeView::Auto { deduced, args, .. } => {
            deduced.is_none_or(|t| collect_discarded_in_type(ast, t, cache, out, budget))
                && args.is_none_or(|l| collect_discarded_in_args(ast, l, cache, out, budget))
        }
        TypeView::DeducedTemplateSpecialization { name, deduced } => {
            collect_discarded_in_tname(ast, name, cache, out, budget)
                && deduced.is_none_or(|t| collect_discarded_in_type(ast, t, cache, out, budget))
        }
        TypeView::Attributed { modified, .. } => {
            collect_discarded_in_type(ast, modified, cache, out, budget)
        }
        TypeView::Splice { operand, .. } => {
            collect_discarded_in_expr_op(ast, operand, cache, out, budget)
        }
        TypeView::Decayed { original, .. } => {
            collect_discarded_in_type(ast, original, cache, out, budget)
        }
    }
}

fn collect_discarded_in_expr_op(
    ast: &Ast,
    op: ExprOperand,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    match op {
        ExprOperand::Expr(e) => collect_discarded_in_expr(ast, e, cache, out, budget),
        ExprOperand::Profile(p) => ast
            .types
            .profile_expr(p)
            .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
    }
}

fn collect_discarded_in_nns(
    ast: &Ast,
    nns: NnsId,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    match ast.types.nns_view(nns) {
        Nns::Global => true,
        Nns::Namespace { prefix, .. }
        | Nns::NamespaceAlias { prefix, .. }
        | Nns::Identifier { prefix, .. } => {
            prefix.is_none_or(|p| collect_discarded_in_nns(ast, p, cache, out, budget))
        }
        Nns::Type { prefix, ty, .. } => {
            prefix.is_none_or(|p| collect_discarded_in_nns(ast, p, cache, out, budget))
                && collect_discarded_in_type(ast, ty, cache, out, budget)
        }
        Nns::Splice(e) => collect_discarded_in_expr(ast, e, cache, out, budget),
    }
}

fn collect_discarded_in_tname(
    ast: &Ast,
    tn: TemplateNameId,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    match ast.types.template_name_view(tn) {
        TemplateName::Template(_)
        | TemplateName::TemplateTemplateParm { .. }
        | TemplateName::CanonTemplateTemplateParm { .. }
        | TemplateName::Overloaded(_) => true,
        TemplateName::Qualified { nns, underlying, .. } => {
            collect_discarded_in_nns(ast, nns, cache, out, budget)
                && collect_discarded_in_tname(ast, underlying, cache, out, budget)
        }
        TemplateName::Using { underlying, .. }
        | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
            collect_discarded_in_tname(ast, underlying, cache, out, budget)
        }
        TemplateName::DependentIdentifier { nns, .. }
        | TemplateName::DependentOperator { nns, .. } => {
            collect_discarded_in_nns(ast, nns, cache, out, budget)
        }
        TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
            collect_discarded_in_args(ast, args, cache, out, budget)
        }
        TemplateName::Splice { expr, .. } => {
            collect_discarded_in_expr(ast, expr, cache, out, budget)
        }
        TemplateName::SpliceProfile(p) => ast
            .types
            .profile_expr(p)
            .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
    }
}

fn collect_discarded_in_args(
    ast: &Ast,
    list: ArgListId,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    ast.types.args(list).iter().all(|&arg| collect_discarded_in_arg(ast, arg, cache, out, budget))
}

fn collect_discarded_in_arg(
    ast: &Ast,
    arg: TemplateArg,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    match arg.view() {
        ArgView::Null => true,
        ArgView::Type(t) | ArgView::Value { ty: t, .. } => {
            collect_discarded_in_type(ast, t, cache, out, budget)
        }
        ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
            collect_discarded_in_tname(ast, tn, cache, out, budget)
        }
        ArgView::Expr { expr, .. } => collect_discarded_in_expr(ast, expr, cache, out, budget),
        ArgView::Profile(p) => ast
            .types
            .profile_expr(p)
            .is_none_or(|e| collect_discarded_in_expr(ast, e, cache, out, budget)),
        ArgView::Pack(inner) => collect_discarded_in_args(ast, inner, cache, out, budget),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind carrying written types or args"
)]
fn collect_discarded_in_expr(
    ast: &Ast,
    root: ExprId,
    cache: &mut AliasUsageCache,
    out: &mut Vec<(DeclId, TemplateArg)>,
    budget: &mut usize,
) -> bool {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                if let Some(ex) = ast.exprs.decl_ref_extra(e) {
                    if let Some(q) = ex.qualifier
                        && !collect_discarded_in_nns(ast, q, cache, out, budget)
                    {
                        return false;
                    }
                    if let Some(l) = ex.template_args
                        && !collect_discarded_in_args(ast, l, cache, out, budget)
                    {
                        return false;
                    }
                }
            }
            ExprKind::UnresolvedLookupExpr | ExprKind::CXXDependentScopeMemberExpr => {
                if let Some(&nns) = ast.templates.expr_nns.get(e)
                    && !collect_discarded_in_nns(ast, nns, cache, out, budget)
                {
                    return false;
                }
                if let Some(&l) = ast.templates.expr_targs.get(e)
                    && !collect_discarded_in_args(ast, l, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(nns) = NnsId::from_raw(n.a())
                    && !collect_discarded_in_nns(ast, nns, cache, out, budget)
                {
                    return false;
                }
                if let Some(&l) = ast.templates.expr_targs.get(e)
                    && !collect_discarded_in_args(ast, l, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(l) = ast.exprs.concept_spec_args(e)
                    && !collect_discarded_in_args(ast, l, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr if n.has(ExprFlags::ARG_IS_TYPE) => {
                if let Some(t) = ast.exprs.trait_type_arg(e)
                    && !collect_discarded_in_type(ast, t, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::TypeTraitExpr => {
                let l = ast.exprs.type_trait_args(e);
                for t in ast.lists.iter::<QualType>(l) {
                    if !collect_discarded_in_type(ast, t, cache, out, budget) {
                        return false;
                    }
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                if !collect_discarded_in_type(
                    ast,
                    ast.exprs.array_trait_type(e),
                    cache,
                    out,
                    budget,
                ) {
                    return false;
                }
            }
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(t) = ast.exprs.typeid_operand(e)
                    && !collect_discarded_in_type(ast, t, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                if !collect_discarded_in_type(
                    ast,
                    ast.exprs.unresolved_construct_type(e),
                    cache,
                    out,
                    budget,
                ) {
                    return false;
                }
            }
            ExprKind::CompoundLiteralExpr => {
                if !collect_discarded_in_type(
                    ast,
                    ast.exprs.compound_literal_written_type(e),
                    cache,
                    out,
                    budget,
                ) {
                    return false;
                }
            }
            ExprKind::CXXNewExpr => {
                if !collect_discarded_in_type(
                    ast,
                    ast.exprs.new_extra(e).allocated_ty,
                    cache,
                    out,
                    budget,
                ) {
                    return false;
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                let (_, _, destroyed) = ast.exprs.pseudo_destructor(e);
                if !collect_discarded_in_type(ast, destroyed, cache, out, budget) {
                    return false;
                }
            }
            ExprKind::CXXReflectExpr => {
                if ast.exprs.reflect_dependent_name(e).is_none()
                    && ast.exprs.reflect_value(e).is_none()
                {
                    match ast.reflect_operand(e) {
                        Reflectee::Type(q) => {
                            if !collect_discarded_in_type(ast, q, cache, out, budget) {
                                return false;
                            }
                        }
                        Reflectee::Template(tn) => {
                            if !collect_discarded_in_tname(ast, tn, cache, out, budget) {
                                return false;
                            }
                        }
                        _ => {}
                    }
                }
            }
            ExprKind::CXXSpliceExpr => {
                if let Some(l) = ast.exprs.splice_template_args(e)
                    && !collect_discarded_in_args(ast, l, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::OffsetOfExpr => {
                if let Some((t, _)) = ast.exprs.offsetof_pattern(e)
                    && !collect_discarded_in_type(ast, t, cache, out, budget)
                {
                    return false;
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(r) = ast.requires_of(e) {
                    for p in ast.lists.iter::<DeclId>(r.params) {
                        if let Some(t) = ast.decls.get(p).ty()
                            && !collect_discarded_in_type(ast, t, cache, out, budget)
                        {
                            return false;
                        }
                    }
                    for req in ast.templates.requirements(r) {
                        match *req {
                            Requirement::Simple(s) | Requirement::Nested(s) => stack.push(s),
                            Requirement::Type(t, _) => {
                                if !collect_discarded_in_type(ast, t, cache, out, budget) {
                                    return false;
                                }
                            }
                            Requirement::Compound { expr, constraint, .. } => {
                                stack.push(expr);
                                if let Some(c) = constraint {
                                    stack.push(c);
                                }
                            }
                        }
                    }
                }
            }
            k if k.is_cast() => {
                let t = ast.exprs.cast_written_type(e).unwrap_or(n.ty());
                if !collect_discarded_in_type(ast, t, cache, out, budget) {
                    return false;
                }
            }
            ExprKind::CXXScalarValueInitExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXParenListInitExpr => {
                if !collect_discarded_in_type(ast, n.ty(), cache, out, budget) {
                    return false;
                }
            }
            _ => {}
        }
        let child_start = stack.len();
        ast.exprs.children_into(e, &ast.lists, &mut stack);
        // Reverse newly pushed children so LIFO pops visit left-to-right.
        stack[child_start..].reverse();
    }
    true
}

/// Dependent types, templates, and expressions found inside discarded
/// arguments of one alias template.
#[derive(Default)]
struct DiscardedTargets {
    types: FxHashSet<QualType>,
    templates: FxHashSet<TemplateNameId>,
    exprs: FxHashSet<ExprId>,
}

impl DiscardedTargets {
    fn add_arg(&mut self, ast: &Ast, arg: TemplateArg, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        match arg.view() {
            ArgView::Null => {}
            ArgView::Type(t) | ArgView::Value { ty: t, .. } => self.add_type(ast, t, budget),
            ArgView::Template(tn) | ArgView::TemplateExpansion { name: tn, .. } => {
                self.add_tname(ast, tn, budget);
            }
            ArgView::Expr { expr, .. } => self.add_expr(ast, expr, budget),
            ArgView::Profile(p) => {
                if let Some(e) = ast.types.profile_expr(p) {
                    self.add_expr(ast, e, budget);
                }
            }
            ArgView::Pack(l) => {
                for &a in ast.types.args(l) {
                    self.add_arg(ast, a, budget);
                }
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
    fn add_type(&mut self, ast: &Ast, q: QualType, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let unqual = q.without_quals();
        if ast.types.flags(unqual.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            self.types.insert(unqual);
        }
        match ast.types.view(unqual.ty()) {
            TypeView::Pointer(i)
            | TypeView::LValueRef(i)
            | TypeView::RValueRef(i)
            | TypeView::IncompleteArray(i)
            | TypeView::Paren(i)
            | TypeView::Complex(i)
            | TypeView::Atomic(i)
            | TypeView::ExtQual { base: i, .. }
            | TypeView::Typedef { underlying: i, .. }
            | TypeView::Using { underlying: i, .. }
            | TypeView::Attributed { modified: i, .. }
            | TypeView::Decayed { original: i, .. }
            | TypeView::PackExpansion { pattern: i, .. }
            | TypeView::SubstTemplateTypeParm { replacement: i, .. } => {
                self.add_type(ast, i, budget);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.add_type(ast, QualType::unqual(base), budget);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.add_type(ast, pointee, budget);
                self.add_type(ast, QualType::unqual(class), budget);
            }
            TypeView::ConstantArray(ca) => {
                self.add_type(ast, ca.elem, budget);
                if let Some(e) = ca.size_expr {
                    self.add_expr(ast, e, budget);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.add_type(ast, elem, budget);
                self.add_expr(ast, size, budget);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. } => {
                self.add_type(ast, elem, budget);
                self.add_expr_op(ast, size, budget);
            }
            TypeView::DependentAddrSpace { pointee, space } => {
                self.add_type(ast, pointee, budget);
                self.add_expr_op(ast, space, budget);
            }
            TypeView::Function(p) => {
                self.add_type(ast, p.ret(), budget);
                for &pt in ast.types.params(&p) {
                    self.add_type(ast, pt, budget);
                }
                match ast.types.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => self.add_expr(ast, expr, budget),
                    ExcSpec::DependentNoexcept(prof) => {
                        if let Some(e) = ast.types.profile_expr(prof) {
                            self.add_expr(ast, e, budget);
                        }
                    }
                    ExcSpec::Dynamic(tl) => {
                        for &t in ast.types.type_list_types(tl) {
                            self.add_type(ast, t, budget);
                        }
                    }
                    _ => {}
                }
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.add_nns(ast, n, budget);
                }
                self.add_type(ast, named, budget);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.add_tname(ast, name, budget);
                for &a in ast.types.args(args) {
                    self.add_arg(ast, a, budget);
                }
            }
            TypeView::DependentName { nns, .. } => self.add_nns(ast, nns, budget),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.add_nns(ast, nns, budget);
                for &a in ast.types.args(args) {
                    self.add_arg(ast, a, budget);
                }
            }
            TypeView::PackIndexing { pattern, index, .. } => {
                self.add_type(ast, pattern, budget);
                self.add_expr_op(ast, index, budget);
            }
            TypeView::Decltype { expr, .. } => self.add_expr(ast, expr, budget),
            TypeView::DependentDecltype(p) => {
                if let Some(e) = ast.types.profile_expr(p) {
                    self.add_expr(ast, e, budget);
                }
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.add_expr(ast, e, budget),
                TypeOfOperand::Type(t) => self.add_type(ast, t, budget),
                TypeOfOperand::Profile(p) => {
                    if let Some(e) = ast.types.profile_expr(p) {
                        self.add_expr(ast, e, budget);
                    }
                }
            },
            TypeView::UnaryTransform { base, .. } => self.add_type(ast, base, budget),
            TypeView::Splice { operand, .. } => self.add_expr_op(ast, operand, budget),
            _ => {}
        }
    }

    fn add_expr_op(&mut self, ast: &Ast, op: ExprOperand, budget: &mut usize) {
        match op {
            ExprOperand::Expr(e) => self.add_expr(ast, e, budget),
            ExprOperand::Profile(p) => {
                if let Some(e) = ast.types.profile_expr(p) {
                    self.add_expr(ast, e, budget);
                }
            }
        }
    }

    fn add_nns(&mut self, ast: &Ast, nns: NnsId, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        match ast.types.nns_view(nns) {
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.add_nns(ast, p, budget);
                }
                self.add_type(ast, ty, budget);
            }
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => {
                if let Some(p) = prefix {
                    self.add_nns(ast, p, budget);
                }
            }
            Nns::Splice(e) => self.add_expr(ast, e, budget),
            Nns::Global => {}
        }
    }

    fn add_tname(&mut self, ast: &Ast, tn: TemplateNameId, budget: &mut usize) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        if ast.types.template_name_flags(tn).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            self.templates.insert(tn);
        }
        match ast.types.template_name_view(tn) {
            TemplateName::Qualified { nns, underlying, .. } => {
                self.add_nns(ast, nns, budget);
                self.add_tname(ast, underlying, budget);
            }
            TemplateName::Using { underlying, .. }
            | TemplateName::SubstTemplateTemplateParm { replacement: underlying, .. } => {
                self.add_tname(ast, underlying, budget);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => self.add_nns(ast, nns, budget),
            TemplateName::Splice { expr, .. } => self.add_expr(ast, expr, budget),
            TemplateName::SpliceProfile(p) => {
                if let Some(e) = ast.types.profile_expr(p) {
                    self.add_expr(ast, e, budget);
                }
            }
            _ => {}
        }
    }

    fn add_expr(&mut self, ast: &Ast, root: ExprId, budget: &mut usize) {
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            if !self.exprs.insert(e) {
                continue;
            }
            let n = ast.exprs.get(e);
            if let Some(ex) = ast.exprs.decl_ref_extra(e) {
                if let Some(q) = ex.qualifier {
                    self.add_nns(ast, q, budget);
                }
                if let Some(l) = ex.template_args {
                    for &a in ast.types.args(l) {
                        self.add_arg(ast, a, budget);
                    }
                }
            }
            if let Some(&nns) = ast.templates.expr_nns.get(e) {
                self.add_nns(ast, nns, budget);
            }
            if let Some(&l) = ast.templates.expr_targs.get(e) {
                for &a in ast.types.args(l) {
                    self.add_arg(ast, a, budget);
                }
            }
            if n.kind() == ExprKind::UnaryExprOrTypeTraitExpr
                && n.has(ExprFlags::ARG_IS_TYPE)
                && let Some(t) = ast.exprs.trait_type_arg(e)
            {
                self.add_type(ast, t, budget);
            } else if n.kind() == ExprKind::TypeTraitExpr {
                for t in ast.lists.iter::<QualType>(ast.exprs.type_trait_args(e)) {
                    self.add_type(ast, t, budget);
                }
            } else if n.kind() == ExprKind::ConceptSpecializationExpr
                && let Some(l) = ast.exprs.concept_spec_args(e)
            {
                for &a in ast.types.args(l) {
                    self.add_arg(ast, a, budget);
                }
            } else if n.kind() == ExprKind::CXXUnresolvedConstructExpr {
                self.add_type(ast, ast.exprs.unresolved_construct_type(e), budget);
            } else if n.kind().is_cast() {
                self.add_type(ast, ast.exprs.cast_written_type(e).unwrap_or(n.ty()), budget);
            }
            ast.exprs.children_into(e, &ast.lists, &mut stack);
        }
    }

    /// Matches `node` against this target set. Returns `None` for node kinds
    /// that cannot be classified against the set (callers fail closed).
    fn matches_node(&self, ast: &Ast, node: PatternNode) -> Option<bool> {
        match node {
            PatternNode::Type(q, _) => Some(self.types.contains(&q.without_quals())),
            PatternNode::Template(tn, _) => Some(self.templates.contains(&tn)),
            PatternNode::Expr(e)
            | PatternNode::Oper(e, _)
            | PatternNode::ExprType(e)
            | PatternNode::ExprRow(e) => Some(self.exprs.contains(&e)),
            PatternNode::DeclType(d) => {
                let ty = ast.decls.written_decl_type(d).or_else(|| ast.decls.get(d).ty())?;
                Some(self.types.contains(&ty.without_quals()))
            }
            PatternNode::Decl(_) | PatternNode::Base(..) | PatternNode::MemInit(..) => None,
        }
    }
}

/// Discarded and retained argument targets observed across uses of one
/// discarding alias template.
#[derive(Default)]
struct AliasArgTargets {
    discarded: DiscardedTargets,
    retained: DiscardedTargets,
}

/// Skips whitespace and C/C++ comments starting at `pos` in `bytes`. Returns
/// `None` if an unterminated block comment is encountered.
fn skip_ws_and_comments(bytes: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'/' {
            pos += 2;
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
            pos += 2;
            let mut closed = false;
            while pos + 1 < bytes.len() {
                if bytes[pos] == b'*' && bytes[pos + 1] == b'/' {
                    pos += 2;
                    closed = true;
                    break;
                }
                pos += 1;
            }
            if !closed {
                return None;
            }
            continue;
        }
        return Some(pos);
    }
}

/// Returns true if the spelling buffer immediately after `span.hi` starts with
/// punctuation that cannot begin a template argument list (e.g., an alias
/// template passed as a template-template argument `Foo<First>`).
fn definitely_not_template_id(sm: &SourceManager, span: Span) -> bool {
    let Some((file, hi)) = sm.offset_of(sm.spelling_loc(span.hi)) else {
        return false;
    };
    let bytes = sm.text(file).as_bytes();
    let Some(pos) = skip_ws_and_comments(bytes, hi as usize) else {
        return false;
    };
    matches!(bytes.get(pos), Some(b',' | b'>' | b')' | b']' | b'}' | b';' | b'=' | b':'))
}

/// Splits the written template-argument list `<arg0, arg1, ...>` immediately
/// following a file-spelled alias template name into per-argument byte ranges
/// and the closing `>` offset. Returns `None` on any syntax that cannot be
/// scanned with certainty (macro tokens, raw strings, unbalanced delimiters).
#[allow(clippy::too_many_lines, reason = "conservative lexer for C++ template argument lists")]
fn scan_template_arg_ranges(sm: &SourceManager, span: Span) -> Option<(Vec<(u32, u32)>, u32)> {
    if !span.lo.is_file() || !span.hi.is_file() {
        return None;
    }
    let (file, lo) = sm.offset_of(span.lo)?;
    let (hi_file, hi) = sm.offset_of(span.hi)?;
    if hi_file != file || hi < lo {
        return None;
    }
    let bytes = sm.text(file).as_bytes();
    let mut pos = skip_ws_and_comments(bytes, hi as usize)?;
    // Must start with `<`, not `<<`, `<=`, `<=>`, or `<:`.
    if bytes.get(pos) != Some(&b'<') || matches!(bytes.get(pos + 1), Some(b'<' | b'=' | b':')) {
        return None;
    }
    pos += 1;
    let mut arg_start = pos;
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    let mut paren = 0u32;
    let mut bracket = 0u32;
    let mut brace = 0u32;
    let mut angle = 0u32;

    while pos < bytes.len() {
        match bytes[pos] {
            b'/' if bytes.get(pos + 1) == Some(&b'/') => {
                pos += 2;
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
            }
            b'/' if bytes.get(pos + 1) == Some(&b'*') => {
                pos += 2;
                let mut closed = false;
                while pos + 1 < bytes.len() {
                    if bytes[pos] == b'*' && bytes[pos + 1] == b'/' {
                        pos += 2;
                        closed = true;
                        break;
                    }
                    pos += 1;
                }
                if !closed {
                    return None;
                }
            }
            b'"' => {
                // Bail out on raw string literals `R"..."` to fail closed.
                if pos > 0 && bytes[pos - 1] == b'R' {
                    return None;
                }
                pos += 1;
                let mut closed = false;
                while pos < bytes.len() {
                    if bytes[pos] == b'\\' {
                        pos += 2;
                        continue;
                    }
                    if bytes[pos] == b'"' {
                        pos += 1;
                        closed = true;
                        break;
                    }
                    pos += 1;
                }
                if !closed {
                    return None;
                }
            }
            b'\'' => {
                // Digit separator inside numeric literal (e.g. `1'000`).
                if pos > 0 && bytes[pos - 1].is_ascii_hexdigit() {
                    pos += 1;
                    continue;
                }
                pos += 1;
                let mut closed = false;
                while pos < bytes.len() {
                    if bytes[pos] == b'\\' {
                        pos += 2;
                        continue;
                    }
                    if bytes[pos] == b'\'' {
                        pos += 1;
                        closed = true;
                        break;
                    }
                    pos += 1;
                }
                if !closed {
                    return None;
                }
            }
            b'(' => {
                paren += 1;
                pos += 1;
            }
            b')' => {
                paren = paren.checked_sub(1)?;
                pos += 1;
            }
            b'[' => {
                bracket += 1;
                pos += 1;
            }
            b']' => {
                bracket = bracket.checked_sub(1)?;
                pos += 1;
            }
            b'{' => {
                brace += 1;
                pos += 1;
            }
            b'}' => {
                brace = brace.checked_sub(1)?;
                pos += 1;
            }
            b'-' if paren == 0
                && bracket == 0
                && brace == 0
                && bytes.get(pos + 1) == Some(&b'>') =>
            {
                // Trailing return type `->` inside a function-type template argument.
                pos += 2;
            }
            b',' if paren == 0 && bracket == 0 && brace == 0 && angle == 0 => {
                ranges.push((u32::try_from(arg_start).ok()?, u32::try_from(pos).ok()?));
                pos += 1;
                arg_start = pos;
            }
            b'<' if paren == 0 && bracket == 0 && brace == 0 => {
                if bytes.get(pos + 1) == Some(&b'<') {
                    pos += 2;
                } else if bytes.get(pos + 1) == Some(&b'=') {
                    pos += if bytes.get(pos + 2) == Some(&b'>') { 3 } else { 2 };
                } else {
                    angle += 1;
                    pos += 1;
                }
            }
            b'>' if paren == 0 && bracket == 0 && brace == 0 => {
                if angle == 0 {
                    ranges.push((u32::try_from(arg_start).ok()?, u32::try_from(pos).ok()?));
                    return Some((ranges, u32::try_from(pos).ok()?));
                }
                angle -= 1;
                pos += 1;
            }
            b';' | b'#' if paren == 0 && bracket == 0 && brace == 0 => return None,
            _ => pos += 1,
        }
    }
    None
}

/// Returns true only when `entry_nodes` positively prove the entry belongs
/// strictly to a retained (non-discarded) argument of the alias and not to any
/// discarded argument. Unclassified or absent nodes fail closed (`false`).
fn positively_retained_by_nodes(
    ast: &Ast,
    usage: &AliasParamUsage,
    targets: Option<&AliasArgTargets>,
    entry_nodes: Option<&[PatternNode]>,
) -> bool {
    if usage.discards_all() {
        return false;
    }
    let (Some(targets), Some(nodes)) = (targets, entry_nodes) else {
        return false;
    };
    if nodes.is_empty() {
        return false;
    }
    nodes.iter().all(|&node| {
        targets.discarded.matches_node(ast, node) == Some(false)
            && targets.retained.matches_node(ast, node) == Some(true)
    })
}

/// Marks every dependent entry in `refs` that sits inside a discarded
/// argument of a `TypeAliasTemplate` (failing closed whenever an entry inside
/// a discarding alias's argument list cannot be positively proven strictly
/// retained).
#[allow(
    clippy::too_many_lines,
    reason = "scans discarding alias specializations and classifies their written entries"
)]
pub(super) fn collect_discarded_alias_entries(
    refs: &WrittenRefs,
    ast: &Ast,
    sm: &SourceManager,
) -> Vec<bool> {
    let mut out = vec![false; refs.len()];
    let entries = refs.slice(0..refs.len());
    let mut cache = AliasUsageCache::default();

    let mut alias_entries: Vec<(usize, DeclId, AliasParamUsage)> = Vec::new();
    for (j, entry) in entries.iter().enumerate() {
        let Some(d) = entry.entity else { continue };
        let alias_first = ast.first(d);
        if ast.decls.get(alias_first).kind() != DeclKind::TypeAliasTemplate {
            continue;
        }
        let usage = cache.usage(ast, alias_first);
        if usage.discards_any() {
            alias_entries.push((j, alias_first, usage));
        }
    }
    if alias_entries.is_empty() {
        return out;
    }

    let mut nodes_by_entry: FxHashMap<usize, Vec<PatternNode>> = FxHashMap::default();
    for (node, id) in refs.pattern_nodes() {
        let idx = id.index();
        if entries.get(idx).is_some_and(|e| e.flags & REF_DEPENDENT != 0) {
            nodes_by_entry.entry(idx).or_default().push(node);
        }
    }

    let mut targets_by_alias: FxHashMap<DeclId, AliasArgTargets> = FxHashMap::default();
    let mut all_discarded_exprs: FxHashSet<ExprId> = FxHashSet::default();
    let total_types = ast.types.len() as u32;
    for raw in FIRST_USER_TYPE..total_types {
        let tid = TypeId::new(raw);
        let TypeView::TemplateSpecialization { name, args, underlying: Some(_), alias: true } =
            ast.types.view(tid)
        else {
            continue;
        };
        let Some(alias_first) = resolve_alias_template(ast, name) else { continue };
        let usage = cache.usage(ast, alias_first);
        if !usage.discards_any() {
            continue;
        }
        let targets = targets_by_alias.entry(alias_first).or_default();
        for (i, &arg) in ast.types.args(args).iter().enumerate() {
            let mut dep_budget = WALK_BUDGET;
            if !arg_has_dependent(ast, arg, &mut dep_budget) {
                continue;
            }
            let mut add_budget = WALK_BUDGET;
            if usage.arg_is_discarded(i) {
                targets.discarded.add_arg(ast, arg, &mut add_budget);
            } else {
                targets.retained.add_arg(ast, arg, &mut add_budget);
            }
        }
    }
    for t in targets_by_alias.values() {
        all_discarded_exprs.extend(t.discarded.exprs.iter().copied());
    }

    // Expressions have unique `ExprId`s, so any dependent pattern node naming
    // a discarded expression is matched directly regardless of macro layout.
    if !all_discarded_exprs.is_empty() {
        for (&idx, nodes) in &nodes_by_entry {
            if nodes.iter().any(|node| {
                matches!(
                    *node,
                    PatternNode::Expr(e)
                        | PatternNode::Oper(e, _)
                        | PatternNode::ExprType(e)
                        | PatternNode::ExprRow(e)
                        if all_discarded_exprs.contains(&e)
                )
            }) {
                out[idx] = true;
            }
        }
    }

    // Pair each discarding alias template `WrittenRef` entry `j` with the
    // dependent entries parsed inside its template argument list (`i < j`,
    // same expansion file, offset >= alias).
    for (j, alias_first, usage) in alias_entries {
        let entry = &entries[j];
        if definitely_not_template_id(sm, entry.range) {
            continue;
        }
        let Some((alias_file, alias_lo)) = sm.offset_of(sm.expansion_loc(entry.range.lo)) else {
            continue;
        };
        let alias_spell = sm.offset_of(sm.spelling_loc(entry.range.lo));
        let scanned = scan_template_arg_ranges(sm, entry.range)
            .filter(|(ranges, _)| ranges.len() >= usize::from(usage.min_explicit_args));
        let targets = targets_by_alias.get(&alias_first);
        let mut i = j;
        while i > 0 {
            i -= 1;
            let cur = &entries[i];
            let Some((f, off)) = sm.offset_of(sm.expansion_loc(cur.range.lo)) else {
                break;
            };
            if f != alias_file || off < alias_lo {
                break;
            }
            if cur.flags & REF_DEPENDENT == 0 {
                continue;
            }
            if off == alias_lo {
                // Inside one macro expansion: skip tokens spelled before the
                // alias name in the same buffer (they precede `Alias<...>`).
                if let (Some((sf, so)), Some((af, ao))) =
                    (sm.offset_of(sm.spelling_loc(cur.range.lo)), alias_spell)
                    && sf == af
                    && so < ao
                {
                    continue;
                }
                if !positively_retained_by_nodes(
                    ast,
                    &usage,
                    targets,
                    nodes_by_entry.get(&i).map(Vec::as_slice),
                ) {
                    out[i] = true;
                }
                continue;
            }
            if let Some((ref ranges, close_gt)) = scanned
                && cur.range.lo.is_file()
                && off < close_gt
            {
                let slot = ranges.iter().position(|&(lo, hi)| lo <= off && off < hi);
                match slot {
                    Some(k) if !usage.arg_is_discarded(k) => {}
                    _ => out[i] = true,
                }
                continue;
            }
            if !positively_retained_by_nodes(
                ast,
                &usage,
                targets,
                nodes_by_entry.get(&i).map(Vec::as_slice),
            ) {
                out[i] = true;
            }
        }
    }
    out
}

/// Checks whether a `NoexceptExpr`'s operand or any type root contains
/// mismatched discarded alias arguments.
pub(super) fn roots_discarded_aliases_match(ast: &Ast, a: PatternRoot, b: PatternRoot) -> bool {
    let mut cache = AliasUsageCache::default();
    let (Some(da), Some(db)) = (
        discarded_alias_args_of_root(ast, a, &mut cache),
        discarded_alias_args_of_root(ast, b, &mut cache),
    ) else {
        return false;
    };
    discarded_alias_args_equivalent(ast, &da, &db, &mut cache)
}
