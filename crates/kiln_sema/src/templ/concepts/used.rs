//! The template parameters an atomic constraint's expression names
//! ([temp.constr.atomic]/1, spec/sema-templates.md §8.2): an atom's
//! parameter mapping covers only those, so `sizeof(T) > 1` in
//! `C<T, int>` and in `C<T, long>` is one atom (clang
//! `MarkUsedTemplateParameters` over the atom's expression).
//!
//! The walk names every expression, statement, type, template-name and
//! nested-name-specifier kind (WP-776, WP-821): splices walk their
//! operand, a type's expression operand is walked, and sugar walks what
//! it wraps. A lambda walks its captures, its call operator's template
//! head, parameters, type and requires-clauses, and its body; a
//! statement expression walks its statements, and a closure type or a
//! local class or enumeration declared in a walked body is accounted for
//! there.
//! A member class or enumeration walks its enclosing classes, whose
//! template parameters are implicit in it (WP-883).
//! Only what it cannot see answers `None` and keeps the whole mapping
//! (two atoms then compare as before, never more loosely): a local class
//! declared outside the walk, an unresolved using-declaration, a
//! declaration kind a body cannot be seen through (a friend, a
//! using-declaration), and a parameter index past 64.

use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprDeps, ExprKind, OffsetofComponent, TypeidOperand};

use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::reflect::Reflectee;
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeFlags, TypeOfOperand,
    TypeView,
};
use kiln_ast::{
    ArgListId, DeclId, ExprId, LambdaId, NnsId, QualType, RawId, StmtId, TemplateNameId,
    TemplateParamListId,
};

use crate::Sema;

/// Deeper than this, the walk gives up (`None`).
const MAX_DEPTH: u32 = 256;

/// How many expressions and types a walk of unmarked expressions visits.
const MAX_STEPS: u32 = 1 << 16;

/// The parameters of one depth found so far, one bit per index.
/// With no depth, the walk stops at nodes that can need dependent lookup.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches and findings of one walk")]
struct Used {
    level: Option<u32>,
    mask: u64,
    /// The lambdas walked (each once: its closure type may recur).
    lambdas: Vec<LambdaId>,
    /// The local classes and enumerations whose declarations were walked.
    locals: Vec<DeclId>,
    /// With no depth: walk types too, and take a `decltype` of an operand
    /// that is not type-dependent for a known type.
    known_decltype: bool,
    /// One of those `decltype` operands names a template parameter.
    decltype_param: bool,
    /// Stop at the first parameter of any depth.
    any: bool,
    /// Walk expressions that are not marked dependent too: a call of
    /// `f<Always<T>>` for an alias template that ignores its argument.
    unmarked: bool,
    /// The expressions and types looked at with `unmarked`.
    steps: u32,
}

impl Used {
    fn mark(&mut self, depth: u32, index: u32) -> Option<()> {
        if self.any {
            return None;
        }
        if depth == self.level? {
            if index >= 64 {
                return None;
            }
            self.mask |= 1 << index;
        }
        Some(())
    }
}

impl Sema<'_, '_> {
    /// The parameters of depth `level` expression `e` names, one bit per
    /// index; `None` when the walk cannot tell (cached per expression).
    pub(crate) fn used_template_params(&mut self, e: ExprId, level: u16) -> Option<u64> {
        if let Some(&r) = self.inst.concepts.used_params.get(&(e, level)) {
            return r;
        }
        let mut u = Used { level: Some(u32::from(level)), ..Used::default() };
        let r = self.used_in_expr(e, &mut u, 0).map(|()| u.mask);
        self.inst.concepts.used_params.insert((e, level), r);
        r
    }

    /// Whether a dependent lambda-expression stands in `e`, or the walk
    /// cannot tell (`e` is nested deeper than [`MAX_DEPTH`]).
    pub(crate) fn may_hold_lambda(&self, e: ExprId) -> bool {
        let mut u = Used { level: Some(u32::MAX), ..Used::default() };
        self.used_in_expr(e, &mut u, 0).is_none() || !u.lambdas.is_empty()
    }

    /// The parameters of depth `level` template argument `a` names
    /// (uncached); `None` when the walk cannot tell.
    pub(crate) fn used_template_params_in_arg(&self, a: TemplateArg, level: u16) -> Option<u64> {
        let mut u = Used { level: Some(u32::from(level)), ..Used::default() };
        self.used_in_arg(a, &mut u, 0).map(|()| u.mask)
    }

    /// Whether substituting a function body can need dependent lookup.
    /// Unhandled nodes also leave the caller without a completeness proof.
    pub(crate) fn body_may_need_dependent_lookup(&self, body: StmtId) -> bool {
        self.used_in_stmt(body, &mut Used::default(), 0).is_none()
    }

    /// Whether specifier `n` is dependent only through a `decltype` whose
    /// operand is not type-dependent (`M<decltype(sizeof(T))>::`): such a
    /// type is not dependent ([temp.dep.type]/7), though its canonical
    /// type waits for the instantiation as in clang.
    /// Then whether an operand names a template parameter
    /// ([`Sema::names_template_param`]); `None` for any other specifier.
    pub(crate) fn only_known_decltypes(&self, n: NnsId) -> Option<bool> {
        let mut u = Used { known_decltype: true, ..Used::default() };
        let mut cur = Some(n);
        while let Some(n) = cur {
            cur = match self.ast.types.nns_view(n) {
                Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. } => None,
                Nns::Type { prefix, ty, .. } => {
                    self.used_in_type(self.ast.types.canonical(ty), &mut u, 0)?;
                    prefix
                }
                Nns::Identifier { .. } | Nns::Splice(_) => return None,
            };
        }
        Some(u.decltype_param)
    }

    /// Whether `decltype` operand `e` names a template parameter, its value
    /// waits for one, or the walk cannot tell. Else `e` waits only because it
    /// names a member of the current instantiation (`decltype(n)` with a
    /// `static constexpr int n = 1;` of the class template), and its type is
    /// known in the pattern.
    fn names_template_param(&self, e: ExprId, steps: &mut u32) -> bool {
        // No parameter has that depth: `mark` reports every other one.
        let mut u = Used {
            level: Some(u32::MAX),
            any: true,
            unmarked: true,
            steps: *steps,
            ..Used::default()
        };
        let r = self.expr_is_value_dependent(e) || self.used_in_expr(e, &mut u, 0).is_none();
        *steps = u.steps;
        r
    }

    /// Whether a `decltype` in specifier `n`, as written, has an operand that
    /// names a template parameter, be `n` marked dependent or not
    /// (`M<decltype(f<Always<T>>())>::`), or the walk cannot tell.
    pub(crate) fn decltype_names_template_param(&self, n: NnsId) -> bool {
        let mut steps = 0;
        let mut cur = Some(n);
        while let Some(n) = cur {
            cur = match self.ast.types.nns_view(n) {
                Nns::Type { prefix, ty, .. } => {
                    if self.type_decltype_names_param(ty, &mut steps, 0) {
                        return true;
                    }
                    prefix
                }
                Nns::Identifier { prefix, .. } => prefix,
                _ => None,
            };
        }
        false
    }

    /// [`Sema::decltype_names_template_param`] for type `q`. An argument
    /// that an alias template ignores is no part of the type
    /// (`M<Always<decltype(e)>>` is `M<Y>`).
    fn type_decltype_names_param(&self, q: QualType, steps: &mut u32, depth: u32) -> bool {
        let t = &self.ast.types;
        if depth > MAX_DEPTH || *steps > MAX_STEPS {
            return true;
        }
        *steps += 1;
        match t.view(q.ty()) {
            TypeView::Decltype { expr, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Expr(expr), .. } => {
                self.names_template_param(expr, steps)
            }
            TypeView::ConstantArray(a) => {
                self.type_decltype_names_param(a.elem, steps, depth + 1)
                    || a.size_expr.is_some_and(|e| self.expr_decltype_names_param(e, steps))
            }
            TypeView::QualifiedArray { base, .. } => {
                self.type_decltype_names_param(QualType::unqual(base), steps, depth + 1)
            }
            TypeView::Function(p) => {
                self.type_decltype_names_param(p.ret(), steps, depth + 1)
                    || t.params(&p)
                        .iter()
                        .any(|&x| self.type_decltype_names_param(x, steps, depth + 1))
            }
            TypeView::MemberPointer { pointee, class } => {
                self.type_decltype_names_param(pointee, steps, depth + 1)
                    || self.type_decltype_names_param(QualType::unqual(class), steps, depth + 1)
            }
            TypeView::TemplateSpecialization { args, alias: false, .. } => {
                self.args_decltype_names_param(args, steps, depth + 1)
            }
            // clang 19 substitutes an alias with canonical arguments, which
            // name no parameter any more.
            TypeView::TemplateSpecialization { name, args, alias: true, .. }
                if self.alias_arg_decltype_names_param(name, args, steps, depth + 1) =>
            {
                true
            }
            TypeView::Elaborated { nns: Some(n), named, .. } => {
                let prefix = |n: NnsId| match t.nns_view(n) {
                    Nns::Type { ty, .. } => Some(ty),
                    _ => None,
                };
                prefix(n).is_some_and(|x| self.type_decltype_names_param(x, steps, depth + 1))
                    || self.type_decltype_names_param(named, steps, depth + 1)
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::Vector { elem: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::ExtQual { base: x, .. } => {
                self.type_decltype_names_param(x, steps, depth + 1)
            }
            _ => {
                let u = t.desugar_once(q);
                u.ty() != q.ty() && self.type_decltype_names_param(u, steps, depth + 1)
            }
        }
    }

    /// Whether a `decltype` in type `q`, as written, names a template
    /// parameter, also where its operand is not marked dependent.
    pub(crate) fn type_names_param_in_decltype(&self, q: QualType) -> bool {
        self.type_decltype_names_param(q, &mut 0, 0)
    }

    /// [`Sema::decltype_names_template_param`] for the arguments of alias
    /// `name<args>` that its aliased type uses.
    fn alias_arg_decltype_names_param(
        &self,
        name: TemplateNameId,
        args: ArgListId,
        steps: &mut u32,
        depth: u32,
    ) -> bool {
        let t = &self.ast.types;
        let mut u = None;
        t.args(args).iter().enumerate().any(|(i, &a)| {
            if !self.arg_decltype_names_param(a, steps, depth) {
                return false;
            }
            let mask = *u.get_or_insert_with(|| {
                let d = t.template_decl(name)?;
                let info = self.ast.template_info(d)?;
                let aliased = self.ast.decls.typedef(info.pattern?)?.underlying;
                let mut u = Used {
                    level: Some(u32::from(self.template_param_depth(d))),
                    ..Used::default()
                };
                self.used_in_type(t.canonical(aliased), &mut u, 0)?;
                Some((
                    u.mask,
                    self.ast.lists.get(self.ast.templates.param_list(info.params).params).len(),
                ))
            });
            // A default argument that is used may name any parameter.
            mask.is_none_or(|(mask, n)| {
                mask >> i.min(n.max(1) - 1) & 1 != 0 || mask >> t.args(args).len().min(63) != 0
            })
        })
    }

    fn args_decltype_names_param(&self, l: ArgListId, steps: &mut u32, depth: u32) -> bool {
        self.ast.types.args(l).iter().any(|&a| self.arg_decltype_names_param(a, steps, depth))
    }

    /// The same for a constant (`I<sizeof(decltype(e))>`). A parameter that
    /// only the constant itself names leaves the class known.
    fn expr_decltype_names_param(&self, e: ExprId, steps: &mut u32) -> bool {
        let mut u =
            Used { level: Some(u32::MAX), unmarked: true, steps: *steps, ..Used::default() };
        let r = self.used_in_expr(e, &mut u, 0).is_none();
        *steps = u.steps;
        r
    }

    fn arg_decltype_names_param(&self, a: TemplateArg, steps: &mut u32, depth: u32) -> bool {
        match a.view() {
            ArgView::Type(q) => self.type_decltype_names_param(q, steps, depth),
            ArgView::Pack(l) => self.args_decltype_names_param(l, steps, depth + 1),
            ArgView::Expr { expr, .. } => self.expr_decltype_names_param(expr, steps),
            ArgView::Null
            | ArgView::Value { .. }
            | ArgView::Profile(_)
            | ArgView::Template(_)
            | ArgView::TemplateExpansion { .. } => false,
        }
    }

    /// Whether substituting an initializer can need dependent lookup.
    pub(crate) fn initializer_may_need_dependent_lookup(&self, init: ExprId) -> bool {
        self.used_in_expr(init, &mut Used::default(), 0).is_none()
    }

    fn used_decl(&self, d: DeclId, u: &mut Used) -> Option<()> {
        match self.ast.template_parm(d) {
            Some(i) => u.mark(u32::from(i.depth), u32::from(i.index)),
            None => Some(()),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn used_in_expr(&self, e: ExprId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let n = *self.ast.exprs.get(e);
        // The types of a chain of `decltype(a + a)` name each expression twice.
        u.steps += u32::from(u.unmarked);
        if u.steps > MAX_STEPS {
            return None;
        }
        if !u.unmarked
            && !n.deps().intersects(ExprDeps::TYPE_VALUE_INST)
            && !n.deps().contains(ExprDeps::UNEXPANDED_PACK)
        {
            return Some(());
        }
        if u.level.is_none()
            && (self.expr_is_value_dependent(e) || n.deps().contains(ExprDeps::UNEXPANDED_PACK))
        {
            return None;
        }
        let d = depth + 1;
        let ex = &self.ast.exprs;
        // Every kind is listed: what a node holds besides its children,
        // its type and its written template arguments and qualifier (all
        // walked below) is walked here.
        match n.kind() {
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
            | ExprKind::MemberExpr
            | ExprKind::CXXThisExpr
            | ExprKind::PredefinedExpr
            | ExprKind::SourceLocExpr
            | ExprKind::UnresolvedMemberExpr
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::ParenExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::ParenListExpr
            | ExprKind::InitListExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXInheritedCtorInitExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::ArrayInitIndexExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::NoInitExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXDeleteExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::IntegerPackExpr
            | ExprKind::PackExpansionExpr
            | ExprKind::CXXFoldExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CoawaitExpr
            | ExprKind::DependentCoawaitExpr
            | ExprKind::CoyieldExpr
            | ExprKind::ConstantExpr
            | ExprKind::AddrLabelExpr
            | ExprKind::ChooseExpr
            | ExprKind::AtomicExpr
            | ExprKind::ShuffleVectorExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::RecoveryExpr
            | ExprKind::PseudoObjectExpr
            // The default is the parameter's or member's, already
            // substituted: what it names is not this expression's.
            | ExprKind::CXXDefaultArgExpr
            | ExprKind::CXXDefaultInitExpr => {}
            ExprKind::ImplicitCastExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr => {
                if let Some(t) = ex.cast_written_type(e) {
                    self.used_in_type(t, u, d)?;
                }
            }
            ExprKind::DeclRefExpr => self.used_decl(ex.decl(e), u)?,
            ExprKind::SizeOfPackExpr => self.used_decl(DeclId::from_raw(n.a())?, u)?,
            ExprKind::UnresolvedLookupExpr => {
                let l = kiln_ast::ids::ListId::new(n.b());
                for p in self.ast.lists.iter::<DeclId>(l) {
                    self.used_decl(p, u)?;
                }
                if let Some(p) = self.var_ttp_ref(e) {
                    self.used_decl(p, u)?;
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.used_in_nns(q, u, d)?;
                }
                self.used_in_name(self.ast.dependent_scope_ref_name(e), u, d)?;
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                self.used_in_name(self.ast.dependent_member_name(e), u, d)?;
            }
            ExprKind::SubstNonTypeTemplateParmPackExpr => {
                self.used_in_args(ex.subst_pack_args(e), u, d)?;
            }
            ExprKind::FunctionParmPackExpr => {
                for p in self.ast.lists.iter::<DeclId>(ex.parm_pack_params(e)) {
                    if let Some(t) = self.ast.decls.get(p).ty() {
                        self.used_in_type(t, u, d)?;
                    }
                }
            }
            ExprKind::OpaqueValueExpr => {
                if let Some(s) = ex.opaque_source(e) {
                    self.used_in_expr(s, u, d)?;
                }
            }
            ExprKind::PackIndexingExpr => {
                for k in [n.a(), n.b()].into_iter().filter_map(ExprId::from_raw) {
                    self.used_in_expr(k, u, d)?;
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                self.used_in_type(ex.pseudo_destructor(e).2, u, d)?;
            }
            ExprKind::CXXNewExpr => self.used_in_type(ex.new_extra(e).allocated_ty, u, d)?,
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(t) = ex.typeid_operand(e) {
                    self.used_in_type(t, u, d)?;
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = ex.trait_type_arg(e) {
                    self.used_in_type(t, u, d)?;
                }
            }
            ExprKind::TypeTraitExpr => {
                for t in self.ast.lists.iter::<QualType>(ex.type_trait_args(e)) {
                    self.used_in_type(t, u, d)?;
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                self.used_in_type(ex.array_trait_type(e), u, d)?;
                if let Some(dim) = ex.array_trait(e).dim {
                    self.used_in_expr(dim, u, d)?;
                }
            }
            ExprKind::OffsetOfExpr => {
                if u.unmarked
                    && let Some(&(t, _)) = ex.cold.offsetof_designator.get(e)
                {
                    self.used_in_type(t, u, d)?;
                }
                if let Some((t, comps)) = ex.offsetof_pattern(e) {
                    self.used_in_type(t, u, d)?;
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            self.used_in_expr(index, u, d)?;
                        }
                    }
                }
            }
            ExprKind::VAArgExpr => self.used_in_type(ex.va_arg(e).1, u, d)?,
            ExprKind::GenericSelectionExpr => {
                let lists = &self.ast.lists;
                if let kiln_ast::expr::GenericControl::Type(t, _) = ex.generic_control(e, lists) {
                    self.used_in_type(t, u, d)?;
                }
                for a in ex.generic_assocs(e, lists) {
                    if let Some(t) = a.ty {
                        self.used_in_type(t, u, d)?;
                    }
                }
            }
            ExprKind::CXXReflectExpr => match ex.reflect_operand(e) {
                Reflectee::Type(t) => self.used_in_type(t, u, d)?,
                Reflectee::Decl(p) => self.used_decl(p, u)?,
                Reflectee::Template(t) => self.used_in_template_name(t, u, d)?,
                // A dependent qualified name is the child; the others
                // are values naming no parameter.
                Reflectee::Null
                | Reflectee::Namespace(_)
                | Reflectee::NamespaceAlias(_)
                | Reflectee::Value(_)
                | Reflectee::Object(_)
                | Reflectee::BaseSpec(..)
                | Reflectee::DataMemberSpec(_)
                | Reflectee::Annotation(_)
                | Reflectee::FnParam(..) => {}
            },
            ExprKind::CXXSpliceExpr => {
                if let Some(l) = ex.splice_template_args(e) {
                    self.used_in_args(l, u, d)?;
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                self.used_decl(DeclId::from_raw(n.a())?, u)?;
                self.used_in_args(ArgListId::from_raw(n.b())?, u, d)?;
            }
            ExprKind::RequiresExpr => {
                let rq = self.ast.requires_of(e)?;
                for p in self.ast.lists.iter::<DeclId>(rq.params) {
                    if let Some(t) = self.ast.decls.get(p).ty() {
                        self.used_in_type(t, u, d)?;
                    }
                }
                for r in self.ast.templates.requirements(rq) {
                    match *r {
                        Requirement::Simple(x) | Requirement::Nested(x) => {
                            self.used_in_expr(x, u, d)?;
                        }
                        Requirement::Compound { expr, constraint, .. } => {
                            self.used_in_expr(expr, u, d)?;
                            if let Some(c) = constraint {
                                self.used_in_expr(c, u, d)?;
                            }
                        }
                        Requirement::Type(t, _) => self.used_in_type(t, u, d)?,
                    }
                }
                return Some(());
            }
            // The closure type is the lambda's own: walking the lambda
            // covers it.
            ExprKind::LambdaExpr => return self.used_in_lambda(ex.lambda_id(e), u, d),
            ExprKind::StmtExpr => self.used_in_stmt(ex.stmt_expr_body(e), u, d)?,
            // An expansion statement's element names its synthetic
            // template level (deeper than any concept's), whose range the
            // statement walks ([stmt.expand]).
            ExprKind::CXXExpansionSelectExpr => {
                if Some(n.a()) == u.level {
                    return None;
                }
            }
        }
        if let Some(t) = ex.conv_written_type(e) {
            self.used_in_type(t, u, d)?;
        }
        // `Always<T>::n` for an alias template that ignores its argument:
        // the declaration found does not name `T`.
        if u.any
            && let Some(&x) = ex.decl_ref_extra(e)
        {
            if let Some(q) = x.qualifier {
                self.used_in_nns(q, u, d)?;
            }
            if let Some(l) = x.template_args {
                self.used_in_args(l, u, d)?;
            }
        }
        if let Some(&l) = self.ast.templates.expr_targs.get(e) {
            self.used_in_args(l, u, d)?;
        }
        if let Some(&q) = self.ast.templates.expr_nns.get(e) {
            self.used_in_nns(q, u, d)?;
        }
        for k in ex.children(e, &self.ast.lists) {
            self.used_in_expr(k, u, d)?;
        }
        // A written type the node keeps as its own (`T()`, `T{}`), or a
        // declaration's type.
        self.used_in_type(n.ty(), u, d)
    }

    /// The types a member or qualified name holds: `operator T`, `~T`.
    fn used_in_name(&self, name: DeclName, u: &mut Used, depth: u32) -> Option<()> {
        match self.ast.names.view(name) {
            DeclNameView::Conversion(t) => self.used_in_type(t, u, depth + 1),
            DeclNameView::Constructor(t) | DeclNameView::Destructor(t) => {
                self.used_in_type(QualType::unqual(t), u, depth + 1)
            }
            DeclNameView::Empty
            | DeclNameView::Identifier(_)
            | DeclNameView::Operator(_)
            | DeclNameView::LiteralOperator(_)
            | DeclNameView::DeductionGuide(_) => Some(()),
        }
    }

    fn used_in_args(&self, l: ArgListId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        for &a in self.ast.types.args(l) {
            self.used_in_arg(a, u, depth)?;
        }
        Some(())
    }

    fn used_in_arg(&self, a: TemplateArg, u: &mut Used, depth: u32) -> Option<()> {
        match a.view() {
            ArgView::Null | ArgView::Value { .. } => Some(()),
            ArgView::Type(q) => self.used_in_type(q, u, depth + 1),
            ArgView::Expr { expr, .. } => self.used_in_expr(expr, u, depth + 1),
            ArgView::Profile(p) => self.used_in_expr(self.ast.types.profile_expr(p)?, u, depth + 1),
            ArgView::Template(t) | ArgView::TemplateExpansion { name: t, .. } => {
                self.used_in_template_name(t, u, depth + 1)
            }
            ArgView::Pack(l) => self.used_in_args(l, u, depth + 1),
        }
    }

    fn used_in_template_name(&self, t: TemplateNameId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        match self.ast.types.template_name_view(t) {
            TemplateName::Template(p) => self.used_decl(p, u),
            TemplateName::TemplateTemplateParm { depth: pd, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth: pd, index, .. } => u.mark(pd, index),
            TemplateName::Qualified { nns, underlying, .. } => {
                self.used_in_nns(nns, u, d)?;
                self.used_in_template_name(underlying, u, d)
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => self.used_in_nns(nns, u, d),
            TemplateName::SubstTemplateTemplateParm { replacement: x, .. }
            | TemplateName::Using { underlying: x, .. } => self.used_in_template_name(x, u, d),
            TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
                self.used_in_args(args, u, d)
            }
            TemplateName::Overloaded(_) => Some(()),
            TemplateName::Splice { expr, .. } => self.used_in_expr(expr, u, d),
            TemplateName::SpliceProfile(p) => {
                self.used_in_expr(self.ast.types.profile_expr(p)?, u, d)
            }
        }
    }

    fn used_in_nns(&self, n: NnsId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        match self.ast.types.nns_view(n) {
            Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. } => Some(()),
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.used_in_nns(p, u, depth + 1)?;
                }
                self.used_in_type(ty, u, depth + 1)
            }
            Nns::Identifier { prefix, .. } => match prefix {
                Some(p) => self.used_in_nns(p, u, depth + 1),
                None => Some(()),
            },
            // `[: r :]::` names what its operand names.
            Nns::Splice(e) => self.used_in_expr(e, u, depth + 1),
        }
    }

    /// An expression operand of a type (a sugar node's expression or the
    /// canonical node's profile).
    fn used_in_operand(&self, o: ExprOperand, u: &mut Used, depth: u32) -> Option<()> {
        let e = match o {
            ExprOperand::Expr(e) => e,
            ExprOperand::Profile(p) => self.ast.types.profile_expr(p)?,
        };
        self.used_in_expr(e, u, depth)
    }

    #[allow(clippy::too_many_lines)]
    fn used_in_type(&self, q: QualType, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let t = &self.ast.types;
        if u.unmarked && self.type_decltype_names_param(q, &mut u.steps, 0) {
            return None;
        }
        if !t.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return Some(());
        }
        // A pack expansion, a pack index or a member of another type is
        // dependent whatever it names.
        let compound = matches!(
            t.view(q.ty()),
            TypeView::Pointer(_)
                | TypeView::LValueRef(_)
                | TypeView::RValueRef(_)
                | TypeView::MemberPointer { .. }
                | TypeView::IncompleteArray(_)
                | TypeView::ConstantArray(_)
                | TypeView::QualifiedArray { .. }
                | TypeView::ExtQual { .. }
                | TypeView::Function(_)
                | TypeView::TemplateSpecialization { .. }
                | TypeView::DependentDecltype(_)
                | TypeView::Decltype { .. }
        );
        if u.level.is_none() && !(u.known_decltype && compound) {
            return None;
        }
        let d = depth + 1;
        match t.view(q.ty()) {
            TypeView::Builtin(_) | TypeView::BitInt { .. } => Some(()),
            TypeView::Record(r) | TypeView::Enum(r) => self.used_in_tag(r, u, d),
            // An unresolved using-declaration depends on its enclosing
            // template's parameters, which the type does not name.
            TypeView::Invalid | TypeView::UnresolvedUsing(_) => None,
            TypeView::TemplateTypeParm(p) => self.used_decl(p, u),
            TypeView::CanonTemplateTypeParm { depth: pd, index, .. } => u.mark(pd, index),
            TypeView::InjectedClassName { .. } if u.any => Some(()),
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Vector { elem: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::InjectedClassName { injected: x, .. }
            | TypeView::Decayed { original: x, .. } => self.used_in_type(x, u, d),
            TypeView::QualifiedArray { base, .. } => {
                self.used_in_type(QualType::unqual(base), u, d)
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.used_in_nns(n, u, d)?;
                }
                self.used_in_type(named, u, d)
            }
            // `using A = Always<T>;`: the canonical type does not name `T`.
            TypeView::Typedef { .. } | TypeView::Using { .. } if u.any => {
                self.used_in_type(t.desugar_once(q), u, d)
            }
            TypeView::Typedef { .. } | TypeView::Using { .. } => {
                self.used_in_type(t.canonical(q), u, d)
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => self.used_in_args(pack, u, d),
            TypeView::MemberPointer { pointee, class } => {
                self.used_in_type(QualType::unqual(class), u, d)?;
                self.used_in_type(pointee, u, d)
            }
            // A kept bound (WP-2720) like a variable one; a bound kept
            // only as written uses no parameter (WP-3015).
            TypeView::ConstantArray(a) => {
                self.used_in_type(a.elem, u, d)?;
                match self.ast.types.inst_bound(&a) {
                    Some(size) => self.used_in_expr(size, u, d),
                    None => Some(()),
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.used_in_type(elem, u, d)?;
                self.used_in_expr(size, u, d)
            }
            // A substituted pack index is sugar for its element
            // (WP-3582).
            TypeView::PackIndexing { selected: Some(s), .. } => self.used_in_type(s, u, d),
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size }
            | TypeView::PackIndexing { pattern: elem, index: size, .. } => {
                self.used_in_type(elem, u, d)?;
                self.used_in_operand(size, u, d)
            }
            TypeView::DependentBitInt { width, .. } => self.used_in_operand(width, u, d),
            TypeView::DependentDecltype(p) if u.known_decltype => {
                self.used_in_known_decltype(t.profile_expr(p)?, u)
            }
            TypeView::Decltype { expr, .. } if u.known_decltype => {
                self.used_in_known_decltype(expr, u)
            }
            TypeView::DependentDecltype(p) => self.used_in_operand(ExprOperand::Profile(p), u, d),
            TypeView::Decltype { expr, .. } => self.used_in_expr(expr, u, d),
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.used_in_expr(e, u, d),
                TypeOfOperand::Type(x) => self.used_in_type(x, u, d),
                TypeOfOperand::Profile(p) => self.used_in_operand(ExprOperand::Profile(p), u, d),
            },
            TypeView::Function(p) => {
                self.used_in_type(p.ret(), u, d)?;
                for &x in t.params(&p) {
                    self.used_in_type(x, u, d)?;
                }
                match t.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => self.used_in_expr(expr, u, d),
                    ExcSpec::DependentNoexcept(p) => {
                        self.used_in_operand(ExprOperand::Profile(p), u, d)
                    }
                    ExcSpec::Dynamic(l) => {
                        for &x in t.type_list_types(l) {
                            self.used_in_type(x, u, d)?;
                        }
                        Some(())
                    }
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::NothrowAttr
                    | ExcSpec::DynamicNone
                    | ExcSpec::BasicNoexcept
                    // Computed from the declaration's members, not written.
                    | ExcSpec::Deferred(_) => Some(()),
                }
            }
            TypeView::DependentName { nns, .. } => self.used_in_nns(nns, u, d),
            // `F<T>` in `F` is the current instantiation, as the plain `F`.
            TypeView::TemplateSpecialization { name, args, alias: false, .. }
                if u.any && t.template_decl(name).is_some_and(|c| self.names_own_args(c, args)) =>
            {
                Some(())
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.used_in_template_name(name, u, d)?;
                self.used_in_args(args, u, d)
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.used_in_nns(nns, u, d)?;
                self.used_in_args(args, u, d)
            }
            TypeView::Auto { deduced, concept, args, .. } => {
                if let Some(x) = deduced {
                    return self.used_in_type(x, u, d);
                }
                if let Some(c) = concept {
                    self.used_decl(c, u)?;
                }
                match args {
                    Some(l) => self.used_in_args(l, u, d),
                    None => Some(()),
                }
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.used_in_template_name(name, u, d)?;
                match deduced {
                    Some(x) => self.used_in_type(x, u, d),
                    None => Some(()),
                }
            }
            TypeView::Splice { operand, designated } => {
                self.used_in_operand(operand, u, d)?;
                match designated {
                    Some(x) => self.used_in_type(x, u, d),
                    None => Some(()),
                }
            }
        }
    }

    /// A `decltype(e)` of a specifier walked with `known_decltype`.
    fn used_in_known_decltype(&self, e: ExprId, u: &mut Used) -> Option<()> {
        if self.expr_is_type_dependent(e) {
            return None;
        }
        u.decltype_param |= self.names_template_param(e, &mut u.steps);
        Some(())
    }

    /// A dependent class or enumeration type `r`: a closure type walks
    /// its lambda; a local enumeration or class whose declaration a
    /// walked body holds was accounted for there; a class template
    /// specialization walks its arguments, a partial specialization its
    /// written arguments and a class template's pattern marks its
    /// parameters. A member class or enumeration then walks its
    /// enclosing class the same way (its enclosing templates' parameters
    /// are implicit in it; WP-883), up to namespace scope. A local class
    /// declared outside the walk depends on parameters the type does not
    /// name: `None`.
    fn used_in_tag(&self, r: DeclId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let first = self.ast.first(r);
        if u.locals.contains(&first) {
            return Some(());
        }
        // A class of the pattern itself names no parameter.
        if u.any && self.ast.closure_lambda(r).is_none() {
            return Some(());
        }
        if let Some(l) = self.ast.closure_lambda(r) {
            return self.used_in_lambda(l, u, depth);
        }
        if let Some((_, s)) = self.ast.spec_info(r) {
            self.used_in_args(s.args, u, depth + 1)?;
        } else if let Some((_, p)) = self.ast.partial_spec_info(r) {
            self.used_in_args(p.args, u, depth + 1)?;
        } else if let Some(t) = self.ast.described_template(r) {
            let list = *self.ast.templates.param_list(self.ast.template_info(t)?.params);
            for p in self.ast.lists.iter::<DeclId>(list.params) {
                self.used_decl(p, u)?;
            }
        }
        let ctx = self.ast.decls.get(r).ctx()?;
        match self.ast.decls.get(ctx).kind() {
            DeclKind::Namespace
            | DeclKind::TranslationUnit
            | DeclKind::LinkageSpec
            | DeclKind::Export => Some(()),
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => self.used_in_tag(ctx, u, depth + 1),
            _ => None,
        }
    }

    /// A lambda ([expr.prim.lambda]): its captures (an init-capture's
    /// variable, a simple capture's initializer), its call operator's
    /// template head, parameters, type and trailing requires-clause,
    /// then its body (clang's `RecursiveASTVisitor::TraverseLambdaExpr`).
    fn used_in_lambda(&self, l: LambdaId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        if u.lambdas.contains(&l) {
            return Some(());
        }
        u.lambdas.push(l);
        let d = depth + 1;
        let data = self.ast.exprs.lambdas.get(l);
        if let Some(inits) = data.inits {
            for e in self.ast.lists.iter::<ExprId>(inits) {
                self.used_in_expr(e, u, d)?;
            }
        }
        for c in &data.captures {
            let Some(v) = c.var else { continue };
            if c.init {
                self.used_in_local_decl(v, u, d)?;
            } else if let Some(t) = self.ast.decls.get(v).ty() {
                self.used_in_type(t, u, d)?;
            }
        }
        if let Some(op) = data.call_op {
            if let Some(t) = self.ast.described_template(op) {
                let params = self.ast.template_info(t)?.params;
                self.used_in_template_params(params, u, d)?;
            }
            if let Some(f) = self.ast.decls.function(op) {
                for p in self.ast.lists.iter::<DeclId>(f.params) {
                    self.used_in_local_decl(p, u, d)?;
                }
            }
            if let Some(&r) = self.ast.templates.trailing_requires.get(op) {
                self.used_in_expr(r, u, d)?;
            }
        }
        if let Some(b) = data.body {
            self.used_in_stmt(b, u, d)?;
        }
        // The type last: a deduced return type may name a local class
        // of the body.
        if let Some(t) = data.call_op.and_then(|op| self.ast.decls.get(op).ty()) {
            self.used_in_type(t, u, d)?;
        }
        Some(())
    }

    /// A template head: each parameter's type, immediately-declared
    /// constraint, default and own parameters, and the requires-clause.
    fn used_in_template_params(
        &self,
        l: TemplateParamListId,
        u: &mut Used,
        depth: u32,
    ) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        let list = *self.ast.templates.param_list(l);
        for p in self.ast.lists.iter::<DeclId>(list.params) {
            let info = *self.ast.template_parm(p)?;
            if let Some(c) = info.constraint {
                self.used_in_expr(c, u, d)?;
            }
            if let Some(nested) = info.params {
                self.used_in_template_params(nested, u, d)?;
            }
            if self.ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                && let Some(t) = self.ast.decls.get(p).ty()
            {
                self.used_in_type(t, u, d)?;
            }
            if let Some(&a) = self.ast.templates.defaults.get(p) {
                self.used_in_arg(a, u, d)?;
            }
        }
        match list.requires {
            Some(r) => self.used_in_expr(r, u, d),
            None => Some(()),
        }
    }

    /// A declaration in a walked body (or a lambda's parameter or
    /// init-capture): a variable's or parameter's type and initializer, a
    /// typedef's type, a static assertion, a local enumeration's
    /// enumerators, a local class's bases and members (a member
    /// function's type, parameters, requires-clause, ctor-initializers
    /// and body). A kind not listed answers `None`.
    fn used_in_local_decl(&self, v: DeclId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        let decls = &self.ast.decls;
        match decls.get(v).kind() {
            DeclKind::Var | DeclKind::Binding | DeclKind::ParmVar => {
                if let Some(t) = decls.get(v).ty() {
                    self.used_in_type(t, u, d)?;
                }
                let init = match decls.get(v).kind() {
                    DeclKind::Var => decls.var(v).and_then(|x| x.init),
                    DeclKind::ParmVar => decls.param(v).and_then(|x| x.default_arg),
                    _ => decls.binding_expr(v),
                };
                match init {
                    Some(e) => self.used_in_expr(e, u, d),
                    None => Some(()),
                }
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                self.used_in_type(decls.typedef(v)?.underlying, u, d)
            }
            DeclKind::StaticAssert | DeclKind::ConstevalBlock => {
                let x = *decls.static_assert(v)?;
                self.used_in_expr(x.cond, u, d)?;
                match x.message {
                    Some(m) => self.used_in_expr(m, u, d),
                    None => Some(()),
                }
            }
            DeclKind::Enum => {
                if let Some(t) = decls.enumeration(v)?.int_type {
                    self.used_in_type(t, u, d)?;
                }
                for m in self.ast.members(v) {
                    if let Some(e) = decls.enumerator(m).and_then(|x| x.init) {
                        self.used_in_expr(e, u, d)?;
                    }
                }
                u.locals.push(self.ast.first(v));
                Some(())
            }
            // A closure type is walked with its lambda-expression.
            DeclKind::CXXRecord if self.ast.closure_lambda(v).is_some() => Some(()),
            // A local class: its bases and members (it cannot have member
            // templates, [temp.mem]/2).
            DeclKind::CXXRecord => {
                u.locals.push(self.ast.first(v));
                for b in decls.bases(v, &self.ast.lists) {
                    self.used_in_type(b.ty, u, d)?;
                }
                for m in self.ast.members(v) {
                    self.used_in_local_decl(m, u, d)?;
                }
                Some(())
            }
            DeclKind::Field => {
                if let Some(t) = decls.get(v).ty() {
                    self.used_in_type(t, u, d)?;
                }
                let f = *decls.field(v)?;
                for e in [f.bit_width, f.init].into_iter().flatten() {
                    self.used_in_expr(e, u, d)?;
                }
                Some(())
            }
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => {
                if let Some(t) = decls.get(v).ty() {
                    self.used_in_type(t, u, d)?;
                }
                let f = *decls.function(v)?;
                for p in self.ast.lists.iter::<DeclId>(f.params) {
                    self.used_in_local_decl(p, u, d)?;
                }
                if let Some(&r) = self.ast.templates.trailing_requires.get(v) {
                    self.used_in_expr(r, u, d)?;
                }
                for i in self.ast.ctor_inits(v) {
                    self.used_in_expr(i.init, u, d)?;
                }
                match f.body {
                    Some(b) => self.used_in_stmt(b, u, d),
                    None => Some(()),
                }
            }
            DeclKind::Empty
            | DeclKind::AccessSpec
            | DeclKind::IndirectField
            | DeclKind::UsingDirective
            | DeclKind::NamespaceAlias => Some(()),
            _ => None,
        }
    }

    /// The statements of a lambda's body or a statement expression
    /// (every kind is listed; a dependent coroutine's synthesized parts
    /// come from its function's type, walked with the lambda).
    #[allow(clippy::too_many_lines)]
    fn used_in_stmt(&self, s: StmtId, u: &mut Used, depth: u32) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let d = depth + 1;
        let st = &self.ast.stmts;
        let lists = &self.ast.lists;
        let stmt = |x: Option<StmtId>, u: &mut Used| match x {
            Some(x) => self.used_in_stmt(x, u, d),
            None => Some(()),
        };
        let expr = |x: Option<ExprId>, u: &mut Used| match x {
            Some(x) => self.used_in_expr(x, u, d),
            None => Some(()),
        };
        let var = |x: Option<DeclId>, u: &mut Used| match x {
            Some(x) => self.used_in_local_decl(x, u, d),
            None => Some(()),
        };
        match st.get(s).kind() {
            StmtKind::NullStmt
            | StmtKind::BreakStmt
            | StmtKind::ContinueStmt
            | StmtKind::GotoStmt => Some(()),
            StmtKind::CompoundStmt => {
                for c in lists.iter::<StmtId>(st.compound_body(s)) {
                    self.used_in_stmt(c, u, d)?;
                }
                Some(())
            }
            StmtKind::DeclStmt => {
                for v in lists.iter::<DeclId>(st.decl_stmt_decls(s)) {
                    self.used_in_local_decl(v, u, d)?;
                }
                Some(())
            }
            StmtKind::ExprStmt => self.used_in_expr(st.expr_stmt_expr(s), u, d),
            StmtKind::IfStmt => {
                let i = *st.if_data(s);
                stmt(i.init, u)?;
                var(i.cond_var, u)?;
                expr(i.cond, u)?;
                stmt(i.then, u)?;
                stmt(i.els, u)
            }
            StmtKind::SwitchStmt => {
                let w = *st.switch_data(s);
                stmt(w.init, u)?;
                var(w.cond_var, u)?;
                expr(Some(w.cond), u)?;
                stmt(Some(w.body), u)
            }
            StmtKind::CaseStmt => {
                let c = *st.case_data(s);
                expr(Some(c.lhs), u)?;
                expr(c.rhs, u)?;
                stmt(Some(c.sub), u)
            }
            StmtKind::DefaultStmt => stmt(Some(st.default_sub(s)), u),
            StmtKind::LabelStmt => stmt(Some(st.sub_stmt(s)), u),
            StmtKind::AttributedStmt => {
                // An assumption and a loop hint's value are expressions.
                for a in lists.iter::<kiln_ast::AttrId>(st.stmt_attrs(s)) {
                    let node = self.ast.attrs.get(a);
                    if matches!(node.kind, AttrKind::ASSUME | AttrKind::LOOP_HINT) {
                        expr(ExprId::from_raw(node.a), u)?;
                    }
                }
                stmt(Some(st.sub_stmt(s)), u)
            }
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                let l = *st.loop_data(s);
                stmt(l.init, u)?;
                var(l.cond_var, u)?;
                expr(l.cond, u)?;
                expr(l.inc, u)?;
                stmt(l.body, u)
            }
            StmtKind::CXXForRangeStmt => {
                let r = *st.range_for_data(s);
                stmt(r.init, u)?;
                var(Some(r.range), u)?;
                var(r.begin, u)?;
                var(r.end, u)?;
                expr(r.cond, u)?;
                expr(r.inc, u)?;
                var(Some(r.loop_var), u)?;
                stmt(Some(r.body), u)
            }
            StmtKind::CXXExpansionStmt => {
                let x = *st.expansion_data(s);
                stmt(x.init, u)?;
                if st.expansion_expanded(s) {
                    for c in
                        lists.iter::<StmtId>(x.prelude).chain(lists.iter::<StmtId>(x.expansions))
                    {
                        self.used_in_stmt(c, u, d)?;
                    }
                    return Some(());
                }
                for e in lists.iter::<ExprId>(x.exprs) {
                    self.used_in_expr(e, u, d)?;
                }
                expr(x.range_init, u)?;
                var(Some(x.decl), u)?;
                stmt(Some(x.body), u)
            }
            StmtKind::ReturnStmt => expr(st.return_value(s), u),
            StmtKind::IndirectGotoStmt => expr(Some(st.indirect_goto_target(s)), u),
            StmtKind::ContractAssertStmt => {
                var(st.contract_result_name(s), u)?;
                expr(Some(st.contract_cond(s)), u)
            }
            StmtKind::CoreturnStmt => {
                expr(st.coreturn_operand(s), u)?;
                expr(st.coreturn_promise_call(s), u)
            }
            StmtKind::CoroutineBodyStmt => stmt(Some(st.coroutine_body(s).body), u),
            StmtKind::GCCAsmStmt => {
                for op in st.asm_operands(s) {
                    self.used_in_expr(op.expr, u, d)?;
                }
                Some(())
            }
            StmtKind::CXXTryStmt => {
                stmt(Some(st.try_block(s)), u)?;
                for h in lists.iter::<StmtId>(st.try_handlers(s)) {
                    self.used_in_stmt(h, u, d)?;
                }
                Some(())
            }
            StmtKind::CXXCatchStmt => {
                var(st.catch_var(s), u)?;
                stmt(Some(st.catch_block(s)), u)
            }
        }
    }
}
