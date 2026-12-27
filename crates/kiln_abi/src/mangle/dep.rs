//! Dependent signature types and template-argument expressions
//! (spec/abi.md §8.15): what a function template's signature needs when
//! its return or parameter types name members of dependent types
//! (`typename rr<T>::type`), dependent template specializations and
//! value-dependent template arguments (`en<is_i<T>::value, int>`).
//! Follows clang's `CXXNameMangler` (`manglePrefix(NestedNameSpecifier)`,
//! `mangleTemplatePrefix(TemplateName)`, `mangleUnresolvedPrefix`,
//! `mangleExpression`).

use super::{AnonIds, Mangler, Structor, Sub, gnu, is_function_kind};
use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprFlags, ExprKind, TraitKind, UnaryOp};
use kiln_ast::ids::{
    ArgListId, DeclId, ExprId, NnsId, QualType, TemplateNameId, TemplateParamListId,
};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::types::{
    ArgView, BuiltinType, ExprOperand, Nns, TagKeyword, TemplateArg, TemplateName, TypeFlags,
    TypeView,
};
use kiln_source::symbol::Symbol;

/// clang `UnknownArity`: an operator name outside a call.
pub(super) const UNKNOWN_ARITY: usize = usize::MAX;

type DepBaseElaborated = (TagKeyword, NnsId, Vec<DepBaseStep>, Symbol, Option<ArgListId>);

/// One intermediate qualifier step after a class with a dependent base
/// (`::Nested` in `typename D::Nested::NT2`, WP-4384).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum DepBaseStep {
    Ident(Symbol),
    TemplateSpec(Symbol, ArgListId),
}

impl DepBaseStep {
    fn name(&self) -> Symbol {
        match *self {
            Self::Ident(s) | Self::TemplateSpec(s, _) => s,
        }
    }
}

/// Canonical template-argument key for [`DepBaseTypeKey`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum DepBaseArgKey {
    Type(DepBaseTypeKey),
    Pack(Vec<DepBaseArgKey>),
    Raw(TemplateArg),
}

/// Canonical type key for types containing a dependent-base-inherited
/// `Elaborated` qualifier (WP-4384).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum DepBaseTypeKey {
    Plain(QualType),
    Qualified(u8, Box<DepBaseTypeKey>),
    DepName(NnsId, Vec<DepBaseStep>, Symbol),
    DepTemplateSpec(NnsId, Vec<DepBaseStep>, Symbol, Vec<DepBaseArgKey>),
    Pointer(Box<DepBaseTypeKey>),
    LValueRef(Box<DepBaseTypeKey>),
    RValueRef(Box<DepBaseTypeKey>),
    Function(Box<DepBaseTypeKey>, Vec<DepBaseTypeKey>, bool, u8, u8),
    ConstantArray(Box<DepBaseTypeKey>, u64),
    IncompleteArray(Box<DepBaseTypeKey>),
    MemberPointer(Box<DepBaseTypeKey>, Box<DepBaseTypeKey>),
    TemplateSpec(TemplateNameId, Vec<DepBaseArgKey>),
    PackExpansion(Box<DepBaseTypeKey>),
    Complex(Box<DepBaseTypeKey>),
    Atomic(Box<DepBaseTypeKey>),
    Opaque(QualType),
}

/// Interned substitution key for [`Sub::DepBase`] (WP-4384).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum DepBaseSub {
    Nns(NnsId, Vec<DepBaseStep>),
    DepTemplate(NnsId, Vec<DepBaseStep>, Symbol),
    Type(DepBaseTypeKey),
}

struct CallSpelling {
    name: ExprId,
    dependent_base_arguments: bool,
    dependent_lookup: bool,
}

/// Where a [`ExprKind::CallExpr`] appears for ABI call-spelling queries
/// (`spec/abi.md` §8.16, `spec/ast.md` §20.1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CallSpellingContext {
    /// A recorded enclosing declaration. Declarations known to contribute no
    /// ABI signature bytes (such as `StaticAssert`, `ConstevalBlock`,
    /// `EnumConstant`, `Field`, or a plain non-template `Var`) return `false`;
    /// declarations that may contribute to a mangled signature run the
    /// mangler's exact decision.
    Owner(DeclId),
    /// A recorded context known to contribute no ABI signature bytes
    /// (for example a `static_assert`, variable initializer, or a context
    /// whose innermost holder contributes no signature bytes).
    NonSignature,
    /// An unknown owner or context: keep the conservative fallback.
    Unknown,
}

/// Whether `d` is a recorded declaration that never contributes ABI signature
/// bytes through a call spelling.
fn is_non_signature_owner(ast: &Ast, d: DeclId) -> bool {
    match ast.decls.get(d).kind() {
        DeclKind::StaticAssert
        | DeclKind::ConstevalBlock
        | DeclKind::EnumConstant
        | DeclKind::Field
        | DeclKind::IndirectField
        | DeclKind::Binding
        | DeclKind::LifetimeExtendedTemporary
        | DeclKind::FileScopeAsm
        | DeclKind::Empty
        | DeclKind::AccessSpec
        | DeclKind::Label
        | DeclKind::NamespaceAlias
        | DeclKind::UsingDirective
        | DeclKind::UsingEnum => true,
        DeclKind::Var => {
            let first = ast.first(d);
            ast.described_template(d).is_none()
                && ast.described_template(first).is_none()
                && ast.spec_info(first).is_none()
                && ast.partial_spec_info(first).is_none()
        }
        _ => false,
    }
}

/// Whether to preserve the Itanium call spelling evidence for `call` in
/// `context`, covering both [`ExprFlags::DEPENDENT_CALLEE_LOOKUP`] and every
/// unqualified call deferred to instantiation
/// ([`Ast::call_lookup_deferred_to_instantiation`]).
///
/// - [`CallSpellingContext::NonSignature`] returns `false` because the
///   occurrence contributes no ABI signature bytes.
/// - [`CallSpellingContext::Owner`] returns `false` for recorded non-signature
///   declarations (such as class- or namespace-scope `static_assert`,
///   non-template variable initializers, enumerators, and fields). For
///   declarations that may contribute to a mangled signature, it returns `true`
///   for every call deferred to instantiation (matching Clang's unresolved
///   mangling `cl1ffp_E` vs `clL_Z1fS1_Efp_E`), and otherwise runs the
///   mangler's exact decision for [`ExprFlags::DEPENDENT_CALLEE_LOOKUP`].
/// - [`CallSpellingContext::Unknown`] returns `true` for every deferred call,
///   and conservatively returns `true` for a flagged call whose callee after
///   transparent wrappers is a `DeclRefExpr`.
///
/// A non-call expression returns `false`.
#[must_use]
pub fn call_spelling_uses_dependent_lookup_in(
    ast: &Ast,
    call: ExprId,
    context: CallSpellingContext,
    clang_compat: u32,
) -> bool {
    let node = ast.exprs.get(call);
    if node.kind() != ExprKind::CallExpr {
        return false;
    }
    let deferred = ast.call_lookup_deferred_to_instantiation(call);
    if !deferred && !node.has(ExprFlags::DEPENDENT_CALLEE_LOOKUP) {
        return false;
    }
    let owner = match context {
        CallSpellingContext::NonSignature => return false,
        CallSpellingContext::Owner(owner) => {
            if is_non_signature_owner(ast, owner) {
                return false;
            }
            Some(owner)
        }
        CallSpellingContext::Unknown => None,
    };
    if deferred {
        return true;
    }
    let mut anon = AnonIds::new().with_clang_compat(clang_compat);
    let mut mangler = Mangler::new_unsuppressed(ast, &mut anon, "");
    let Some(owner) = owner else {
        let callee = mangler.skip_transparent(ast.exprs.callee(call));
        return ast.exprs.get(callee).kind() == ExprKind::DeclRefExpr;
    };
    mangler.class_scope = mangler.class_scope_of(owner);
    mangler.enclosing_records = mangler.enclosing_records_of(owner);
    mangler.call_spelling(call).dependent_lookup
}

/// Whether to preserve the Itanium call spelling evidence for `call`, covering
/// both [`ExprFlags::DEPENDENT_CALLEE_LOOKUP`] and every unqualified call
/// deferred to instantiation ([`Ast::call_lookup_deferred_to_instantiation`]).
///
/// Convenience wrapper over [`call_spelling_uses_dependent_lookup_in`]:
/// `Some(owner)` maps to [`CallSpellingContext::Owner`] (returning `false`
/// for recorded non-signature declarations, `true` for every call deferred to
/// instantiation, and running the mangler's exact decision for flagged
/// non-deferred calls) and `None` maps to [`CallSpellingContext::Unknown`]
/// (returning `true` for every deferred call and conservatively for a flagged
/// `DeclRefExpr` callee). See [`call_spelling_uses_dependent_lookup_in`] for
/// the full contract.
#[must_use]
pub fn call_spelling_uses_dependent_lookup(
    ast: &Ast,
    call: ExprId,
    owner: Option<DeclId>,
    clang_compat: u32,
) -> bool {
    call_spelling_uses_dependent_lookup_in(
        ast,
        call,
        owner.map_or(CallSpellingContext::Unknown, CallSpellingContext::Owner),
        clang_compat,
    )
}

/// Whether qualifying `call` could change its candidate set through
/// argument-dependent lookup (`[basic.lookup.argdep]`, `[temp.dep.candidate]`),
/// either at the point of definition or at instantiation.
///
/// Callers MUST pass the **template-definition (pattern) `CallExpr`** to
/// evaluate a source spelling across all instantiations; passing an
/// instantiated `CallExpr` answers for that single instantiation only (for
/// example, in `template<auto N> bool f() { return isPow2(N); }`, the pattern
/// call returns `true` while the instantiated call in `f<8>()` returns
/// `false`).
///
/// Returns `false` only when kiln proves qualifying `call` cannot change its
/// candidate set through ADL:
/// - `call` is not a `CallExpr`, or ADL is already disabled by exact AST
///   evidence (member syntax, a parenthesized callee, a qualified callee, a
///   non-function / member / builtin callee, or an `UnresolvedLookupExpr`
///   whose recorded ADL flag is clear), or
/// - no written argument is type-dependent (nor an unexpanded pack,
///   initializer list, overload set, function or member-function template-id,
///   or error) and no written argument type has associated namespaces,
///   classes, or enumerations.
///
/// Both type-dependent arguments and non-dependent arguments whose types or
/// template-id arguments have associated namespaces, classes, or enumerations
/// (such as class/enum types, `std::meta::info`, member pointers, pointers/
/// references/arrays/functions built from them, and function/method
/// template-ids) return `true`, because qualifying disables ADL at both
/// definition and instantiation. Fails closed (`true`) when unsure.
///
/// For the narrower question — whether an unqualified `CallExpr`'s lookup
/// (including ADL) is deferred to instantiation (`[temp.dep]/2`,
/// `[temp.dep.candidate]`) rather than bound at definition time — see
/// [`kiln_ast::Ast::call_lookup_deferred_to_instantiation`].
#[must_use]
pub fn call_spelling_is_adl_open(ast: &Ast, call: ExprId) -> bool {
    let node = ast.exprs.get(call);
    if node.kind() != ExprKind::CallExpr {
        return false;
    }
    if node.deps().contains(ExprDeps::ERROR) {
        return true;
    }
    if node.has(ExprFlags::MEMBER_SYNTAX) {
        return false;
    }
    if node.has(ExprFlags::ADL) {
        return true;
    }
    let mut callee = ast.exprs.callee(call);
    while ast.exprs.get(callee).kind() == ExprKind::ImplicitCastExpr {
        callee = ast.exprs.operand(callee);
    }
    let callee_node = ast.exprs.get(callee);
    if callee_node.deps().contains(ExprDeps::ERROR) {
        return true;
    }
    match callee_node.kind() {
        ExprKind::ParenExpr
        | ExprKind::MemberExpr
        | ExprKind::CXXDependentScopeMemberExpr
        | ExprKind::UnresolvedMemberExpr
        | ExprKind::CXXPseudoDestructorExpr
        | ExprKind::DependentScopeDeclRefExpr => return false,
        ExprKind::DeclRefExpr => {
            if ast.exprs.decl_ref_extra(callee).is_some_and(|x| x.qualifier.is_some()) {
                return false;
            }
            let target = ast.strip_shadow(ast.exprs.decl(callee));
            let kind = ast.decls.get(target).kind();
            if !matches!(kind, DeclKind::Function | DeclKind::FunctionTemplate)
                || ast.decls.builtin_id(target).is_some()
            {
                return false;
            }
        }
        ExprKind::UnresolvedLookupExpr => {
            if callee_node.aux() == 0 || ast.templates.expr_nns.contains(callee) {
                return false;
            }
        }
        ExprKind::RecoveryExpr => return true,
        _ => {}
    }
    ast.lists.iter::<ExprId>(ast.exprs.call_args(call)).any(|arg| {
        ast.exprs.get(arg).kind() != ExprKind::CXXDefaultArgExpr && arg_is_adl_open(ast, arg, 0)
    })
}

fn arg_is_adl_open(ast: &Ast, arg: ExprId, depth: u32) -> bool {
    if depth > kiln_ast::assoc::MAX_ASSOC_DEPTH {
        return true;
    }
    let node = ast.exprs.get(arg);
    if node.deps().intersects(ExprDeps::TYPE | ExprDeps::UNEXPANDED_PACK | ExprDeps::ERROR) {
        return true;
    }
    match node.kind() {
        ExprKind::ParenExpr
        | ExprKind::ConstantExpr
        | ExprKind::MaterializeTemporaryExpr
        | ExprKind::CXXBindTemporaryExpr
        | ExprKind::ExprWithCleanups => arg_is_adl_open(ast, ast.exprs.operand(arg), depth + 1),
        ExprKind::ImplicitCastExpr => {
            if ast.exprs.cast_kind(arg) == CastKind::UserDefinedConversion {
                let mut inner = ast.exprs.operand(arg);
                for _ in 0..kiln_ast::assoc::MAX_ASSOC_DEPTH {
                    match ast.exprs.get(inner).kind() {
                        ExprKind::ImplicitCastExpr
                        | ExprKind::ConstantExpr
                        | ExprKind::MaterializeTemporaryExpr
                        | ExprKind::CXXBindTemporaryExpr
                        | ExprKind::ExprWithCleanups => inner = ast.exprs.operand(inner),
                        _ => break,
                    }
                }
                if ast.exprs.get(inner).kind() == ExprKind::CXXMemberCallExpr {
                    arg_is_adl_open(ast, ast.exprs.member_call_object(inner), depth + 1)
                } else {
                    true
                }
            } else {
                arg_is_adl_open(ast, ast.exprs.operand(arg), depth + 1)
            }
        }
        ExprKind::CXXConstructExpr => {
            if ast.exprs.construct_info(arg).list {
                return true;
            }
            let mut non_default = ast
                .lists
                .iter::<ExprId>(ast.exprs.construct_args(arg))
                .filter(|&a| ast.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr);
            match (non_default.next(), non_default.next()) {
                (Some(only), None) => arg_is_adl_open(ast, only, depth + 1),
                _ => true,
            }
        }
        ExprKind::PackExpansionExpr
        | ExprKind::InitListExpr
        | ExprKind::CXXStdInitializerListExpr
        | ExprKind::CXXParenListInitExpr
        | ExprKind::RecoveryExpr
        | ExprKind::UnresolvedLookupExpr
        | ExprKind::UnresolvedMemberExpr
        | ExprKind::DependentScopeDeclRefExpr
        | ExprKind::CXXDependentScopeMemberExpr => true,
        ExprKind::UnaryOperator if ast.exprs.unary_op(arg) == UnaryOp::AddrOf => {
            let mut sub = ast.exprs.operand(arg);
            for _ in 0..kiln_ast::assoc::MAX_ASSOC_DEPTH {
                if ast.exprs.get(sub).kind() == ExprKind::ParenExpr {
                    sub = ast.exprs.operand(sub);
                } else {
                    break;
                }
            }
            match ast.exprs.get(sub).kind() {
                ExprKind::UnresolvedLookupExpr
                | ExprKind::UnresolvedMemberExpr
                | ExprKind::DependentScopeDeclRefExpr
                | ExprKind::CXXDependentScopeMemberExpr => true,
                ExprKind::DeclRefExpr | ExprKind::MemberExpr => {
                    type_is_adl_open(ast, node.ty(), 0) || decl_ref_arg_is_adl_open(ast, sub)
                }
                _ => type_is_adl_open(ast, node.ty(), 0),
            }
        }
        ExprKind::DeclRefExpr | ExprKind::MemberExpr => decl_ref_arg_is_adl_open(ast, arg),
        _ => type_is_adl_open(ast, node.ty(), 0),
    }
}

fn decl_ref_arg_is_adl_open(ast: &Ast, decl_ref: ExprId) -> bool {
    let node = ast.exprs.get(decl_ref);
    if node.has(ExprFlags::HAD_MULTIPLE_CANDIDATES) {
        return true;
    }
    if node.kind() == ExprKind::MemberExpr && ast.exprs.member_overload(decl_ref).is_some() {
        return true;
    }
    if type_is_adl_open(ast, node.ty(), 0) {
        return true;
    }
    // [basic.lookup.argdep]/3: an argument naming a function or member
    // function (or its address) may carry explicit template arguments in a
    // template-id or have been resolved from an overload set whose other
    // overloads contributed their associated entities before overload
    // resolution.
    let decl = ast.strip_shadow(ast.exprs.decl(decl_ref));
    let kind = ast.decls.get(decl).kind();
    if matches!(kind, DeclKind::Function | DeclKind::FunctionTemplate | DeclKind::CXXMethod) {
        if ast.exprs.decl_ref_extra(decl_ref).and_then(|x| x.template_args).is_some()
            || ast.spec_info(decl).is_some()
            || ast.spec_info(ast.first(decl)).is_some()
        {
            return true;
        }
        let name = ast.decls.get(decl).name();
        let found = ast.exprs.decl_ref_extra(decl_ref).and_then(|x| x.found_decl);
        for d in [Some(decl), found].into_iter().flatten() {
            if let Some(ctx) = ast.decls.get(d).ctx() {
                let primary = ast.primary_context(ctx);
                for cand in ast.lookup_local(primary, name).iter() {
                    let target = ast.strip_shadow(cand);
                    let target_decl = match ast.decls.get(target).kind() {
                        DeclKind::Function | DeclKind::CXXMethod => target,
                        DeclKind::FunctionTemplate => {
                            let Some(pat) =
                                ast.template_info(ast.first(target)).and_then(|i| i.pattern)
                            else {
                                return true;
                            };
                            pat
                        }
                        _ => continue,
                    };
                    if ast.decls.get(target_decl).ty().is_none_or(|t| type_is_adl_open(ast, t, 0)) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn type_is_adl_open(ast: &Ast, ty: QualType, depth: u32) -> bool {
    if depth > kiln_ast::assoc::MAX_ASSOC_DEPTH {
        return true;
    }
    let open_flags = TypeFlags::DEPENDENT
        | TypeFlags::UNEXPANDED_PACK
        | TypeFlags::CONTAINS_ERROR
        | TypeFlags::UNDEDUCED;
    if ast.types.flags(ty.ty()).intersects(open_flags) {
        return true;
    }
    let canon = ast.types.canonical(ty);
    if ast.types.flags(canon.ty()).intersects(open_flags) {
        return true;
    }
    match ast.types.view(canon.ty()) {
        TypeView::Builtin(b) => {
            !(b.is_integral()
                || b.is_floating()
                || b.is_sizeless()
                || matches!(b, BuiltinType::Void | BuiltinType::NullPtr | BuiltinType::MFloat8))
        }
        TypeView::BitInt { .. } => false,
        TypeView::Pointer(p)
        | TypeView::LValueRef(p)
        | TypeView::RValueRef(p)
        | TypeView::IncompleteArray(p)
        | TypeView::Atomic(p)
        | TypeView::Complex(p)
        | TypeView::ExtQual { base: p, .. } => type_is_adl_open(ast, p, depth + 1),
        TypeView::ConstantArray(a) => type_is_adl_open(ast, a.elem, depth + 1),
        TypeView::VariableArray { elem, .. } | TypeView::Vector { elem, .. } => {
            type_is_adl_open(ast, elem, depth + 1)
        }
        TypeView::Function(f) => {
            f.info().no_proto()
                || type_is_adl_open(ast, f.ret(), depth + 1)
                || ast.types.params(&f).iter().any(|&p| type_is_adl_open(ast, p, depth + 1))
        }
        _ => true,
    }
}

impl Mangler<'_, '_> {
    /// A dependent `TemplateSpecialization` type (clang `mangleType(const
    /// TemplateSpecializationType *)`): the unscoped template name at
    /// namespace scope or directly in `std`, else a nested name; a
    /// template template parameter is `T_` (a template substitution).
    pub(super) fn dependent_tst(&mut self, name: TemplateNameId, args: ArgListId) {
        let ast = self.ast;
        let n = ast.types.canonical_template_name(name);
        match ast.types.template_name_view(n) {
            TemplateName::Template(t) => {
                let parent = self.parent(t);
                let top =
                    parent.is_none_or(|p| ast.decls.get(p).kind() == DeclKind::TranslationUnit);
                let std = parent.is_some_and(|p| self.is_std(p));
                if top || std {
                    self.unscoped_template(t, std);
                    self.converted_args(t, args);
                } else {
                    self.out.push('N');
                    self.template_prefix(t, None, Structor::Complete);
                    self.converted_args(t, args);
                    self.out.push('E');
                }
            }
            TemplateName::TemplateTemplateParm { depth, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                self.template_template_parm(depth, index);
                self.grouped_args(self.ttp_head(depth, index), args);
            }
            TemplateName::DependentIdentifier { nns, name } => {
                self.dependent_template_spec(nns, name, args);
            }
            // A template template parameter pack substituted into a
            // pattern that still names an unexpanded dependent pack
            // (`Z<TTs<Us>...>` in a member template of
            // `S<template<class> class... TTs>`): the vendor token
            // `_SUBSTPACK_` that clang writes for the template name
            // (`mangleType(TemplateName)`, `SubstTemplateTemplateParmPack`;
            // clang 19 and 22 crash before reaching it here), then the
            // arguments, as for the type pack (WP-1214, WP-1359).
            TemplateName::SubstTemplateTemplateParmPack { .. } => {
                self.out.push_str("_SUBSTPACK_");
                self.template_args(args);
            }
            // No specialization type has any other canonical name: an
            // operator template or an overload set names functions. The
            // splice forms are reflection mangling.
            _ => self.unknown_type(),
        }
    }

    // An identifier after a dependent *type* qualifier is a member of
    // that type, not an independently movable namespace declaration.
    // A concrete specialization (or primary class-template member whose
    // concrete origins are visited) encodes the identifier literally from
    // its primary signature. Its actual arguments and the qualifier are
    // still walked normally and every visited key must be available.
    fn bound_member(&mut self, nns: NnsId) -> bool {
        if !self.in_bound_signature() {
            return false;
        }
        let nns = self.ast.types.canonical_nns(nns);
        if !matches!(self.ast.types.nns_view(nns), Nns::Type { .. }) {
            return false;
        }
        let Some(member) = self.bound_signature else { return false };
        if self.spec_of(member).is_some() {
            return true;
        }
        let Some(origins) = self.class_member_origins(member) else { return false };
        for origin in origins {
            self.anon.visit(origin);
        }
        true
    }

    fn in_bound_signature(&self) -> bool {
        self.bound_signature.is_some()
            && self.bound_signature == self.encoding_stack.last().copied()
    }

    // The instantiated member must come from the selected class pattern,
    // not an arbitrary declaration of another specialization. Only the
    // direct primary case is covered here ([temp.inst], [temp.class.spec]).
    fn class_member_origins(&self, member: DeclId) -> Option<[DeclId; 3]> {
        use kiln_ast::templates::SpecKind;
        let ast = self.ast;
        let owner = ast.semantic_parent(member)?;
        let (_, spec) = ast.spec_info(owner)?;
        let pattern = ast.instantiated_from(member)?;
        let primary = ast.template_info(spec.template)?.pattern?;
        let kind = ast.decls.get(member).kind();
        (matches!(kind, DeclKind::CXXMethod | DeclKind::CXXConstructor)
            && ast.decls.get(pattern).kind() == kind
            && matches!(
                ast.decls.get(owner).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            )
            && ast.decls.get(spec.template).kind() == DeclKind::ClassTemplate
            && matches!(
                spec.kind,
                SpecKind::ImplicitInstantiation
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            )
            && ast.first(spec.from) == ast.first(primary)
            && ast.first(ast.semantic_parent(pattern)?) == ast.first(primary))
        .then_some([owner, spec.template, pattern])
    }

    // A template-id with dependent arguments uses an UnresolvedLookupExpr
    // even if ordinary lookup gives exactly one template. Do not guess
    // which candidate provides an overload or an ADL-dependent call.
    fn bound_lookup(&mut self, e: ExprId, name: DeclName) -> Option<DeclId> {
        let ast = self.ast;
        let n = ast.exprs.get(e);
        if !self.in_bound_signature() || n.aux() != 0 {
            return None;
        }
        let mut found = ast.lists.iter::<DeclId>(kiln_ast::ids::ListId::try_new(n.b())?);
        let d = found.next()?;
        let decl = ast.decls.get(d);
        if found.next().is_some()
            || decl.name() != name
            || !matches!(decl.kind(), DeclKind::VarTemplate | DeclKind::FunctionTemplate)
        {
            return None;
        }
        let member = self.bound_signature?;
        if self.spec_of(member).is_none() {
            if decl.kind() != DeclKind::VarTemplate || !ast.templates.expr_targs.contains(e) {
                return None;
            }
            for origin in self.class_member_origins(member)? {
                self.anon.visit(origin);
            }
        }
        Some(d)
    }

    /// A `DependentName` type: `[Ts|Tu|Te] N <prefix> <source-name> E`.
    pub(super) fn dependent_name(&mut self, keyword: TagKeyword, nns: NnsId, name: Symbol) {
        match keyword {
            TagKeyword::Struct | TagKeyword::Class | TagKeyword::Interface => {
                self.out.push_str("Ts");
            }
            TagKeyword::Union => self.out.push_str("Tu"),
            TagKeyword::Enum => self.out.push_str("Te"),
            _ => {}
        }
        self.out.push('N');
        self.nns_prefix(nns);
        if self.bound_member(nns) {
            self.source_name(self.ast.symbols().as_str(name));
        } else {
            self.symbol(name);
        }
        self.out.push('E');
    }

    /// A `DependentTemplateSpecialization` type:
    /// `N <dependent template prefix> <template-args> E`.
    pub(super) fn dependent_template_spec(&mut self, nns: NnsId, name: Symbol, args: ArgListId) {
        self.anon.unresolved();
        self.out.push('N');
        self.dependent_template_prefix(nns, name);
        self.template_args(args);
        self.out.push('E');
    }

    /// `<prefix> <source-name>` of the dependent template name
    /// `nns::template name`, a substitution candidate (clang ≥ 12).
    fn dependent_template_prefix(&mut self, nns: NnsId, name: Symbol) {
        let key = Sub::DepTemplate(self.ast.types.canonical_nns(nns), name);
        if self.try_sub(key) {
            return;
        }
        self.nns_prefix(nns);
        self.symbol(name);
        self.subs.push(key);
    }

    /// <prefix> for a nested-name-specifier (clang
    /// `manglePrefix(NestedNameSpecifier *)`).
    fn nns_prefix(&mut self, nns: NnsId) {
        let ast = self.ast;
        let nns = ast.types.canonical_nns(nns);
        match ast.types.nns_view(nns) {
            Nns::Global => {}
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => self.prefix(ns, None),
            Nns::Type { ty, .. } => self.type_prefix(ty),
            Nns::Identifier { prefix, name } => {
                // Substitutable since clang 15.
                let key = Sub::Nns(nns);
                if self.try_sub(key) {
                    return;
                }
                if let Some(p) = prefix {
                    self.nns_prefix(p);
                }
                self.symbol(name);
                self.subs.push(key);
            }
            Nns::Splice { .. } => self.unknown_type(),
        }
    }

    /// clang `manglePrefix(QualType)`: a template specialization is its
    /// template prefix and arguments (the specialization type being the
    /// candidate), anything else the type itself.
    fn type_prefix(&mut self, ty: QualType) {
        let ast = self.ast;
        // An injected-class-name qualifier (`D::NT`, `D<T>::NT`, `P<T*>::NT`)
        // is canonical `InjectedClassNameType` in clang, which hits the
        // `default: mangleType(T)` arm of `manglePrefix(QualType)` — emitting
        // `N ... E` for nested names (`NNS0_IT_EE2NTE`) and recording the
        // injected type's substitution candidate (WP-4384).
        if self.injected_template(ty).is_some() {
            self.ty(ty);
            return;
        }
        let q = ast.types.canonical(ty);
        // The creating spelling's expressions, as in `Mangler::compound`.
        let origin = ast.types.arg_origin(q.ty());
        match ast.types.canonical_view(q) {
            TypeView::TemplateSpecialization { name, args, .. } => {
                let args = origin.unwrap_or(args);
                let key = Sub::Type(q);
                if self.try_sub(key) {
                    return;
                }
                let n = ast.types.canonical_template_name(name);
                match ast.types.template_name_view(n) {
                    TemplateName::Template(t) => {
                        self.template_prefix(t, None, Structor::Complete);
                        self.converted_args(t, args);
                        self.subs.push(key);
                        return;
                    }
                    TemplateName::TemplateTemplateParm { depth, index, .. }
                    | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                        self.template_template_parm(depth, index);
                        self.grouped_args(self.ttp_head(depth, index), args);
                        self.subs.push(key);
                        return;
                    }
                    TemplateName::DependentIdentifier { nns, name } => {
                        self.dependent_template_prefix(nns, name);
                    }
                    // Unreachable, as in `dependent_tst`.
                    _ => self.unknown_type(),
                }
                self.template_args(args);
                self.subs.push(key);
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                let args = origin.unwrap_or(args);
                let key = Sub::Type(q);
                if self.try_sub(key) {
                    return;
                }
                self.dependent_template_prefix(nns, name);
                self.template_args(args);
                self.subs.push(key);
            }
            _ => self.ty(q),
        }
    }

    /// The arguments of a dependent specialization of `t` as clang's
    /// converted (canonical) list has them: those for a trailing
    /// parameter pack are grouped into one `J ... E` argument pack.
    fn converted_args(&mut self, t: DeclId, args: ArgListId) {
        let params = self.ast.template_info(self.ast.first(t)).map(|i| i.params);
        self.grouped_args(params, args);
    }

    /// [`Self::converted_args`] against the parameter list `params`.
    fn grouped_args(&mut self, params: Option<TemplateParamListId>, args: ArgListId) {
        let ast = self.ast;
        let list: Vec<_> = ast.types.args(args).to_vec();
        let pack_at = params.and_then(|pl| {
            let params = ast.templates.param_list(pl).params;
            ast.lists
                .iter::<DeclId>(params)
                .position(|p| ast.template_parm(p).is_some_and(|x| x.pack))
        });
        let is_expansion = |a: TemplateArg| match a.view() {
            ArgView::TemplateExpansion { .. } => true,
            ArgView::Type(q) => {
                ast.types.canonical_kind(q) == kiln_ast::types::TypeKind::PackExpansion
            }
            ArgView::Expr { expr, .. } => ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr,
            ArgView::Profile(p) => ast
                .types
                .profile_expr(p)
                .is_some_and(|e| ast.exprs.get(e).kind() == ExprKind::PackExpansionExpr),
            _ => false,
        };
        let Some(k) = pack_at.filter(|&k| {
            k <= list.len()
                && !list.get(k).is_some_and(|a| matches!(a.view(), ArgView::Pack(_)))
                && !list[..k].iter().any(|&a| is_expansion(a))
        }) else {
            self.template_args(args);
            return;
        };
        self.out.push('I');
        for a in &list[..k] {
            self.template_arg(a.view());
        }
        self.out.push('J');
        for a in &list[k..] {
            self.template_arg(a.view());
        }
        self.out.push_str("EE");
    }

    /// A template template parameter as a template prefix: `T_`, a
    /// substitution candidate.
    fn template_template_parm(&mut self, depth: u32, index: u32) {
        let key = Sub::TemplateParm(depth, index);
        if !self.try_sub(key) {
            self.template_param_at(depth, index);
            self.subs.push(key);
        }
    }

    fn declared_symbol(&mut self, d: DeclId, s: Symbol) {
        self.anon.visit(d);
        self.source_name(self.ast.symbols().as_str(s));
    }

    pub(super) fn symbol(&mut self, s: Symbol) {
        self.anon.unresolved();
        let name = self.ast.symbols().as_str(s);
        self.source_name(name);
    }

    /// A dependent `decltype(e)`: `Dt <expression> E` for an
    /// id-expression or member access, else `DT <expression> E`.
    pub(super) fn dependent_decltype(&mut self, e: Option<ExprId>) {
        let (len, subs) = (self.out.len(), self.subs.len());
        if let Some(e) = e {
            let id = matches!(
                self.ast.exprs.get(e).kind(),
                ExprKind::DeclRefExpr
                    | ExprKind::MemberExpr
                    | ExprKind::UnresolvedLookupExpr
                    | ExprKind::DependentScopeDeclRefExpr
                    | ExprKind::CXXDependentScopeMemberExpr
                    | ExprKind::UnresolvedMemberExpr
            );
            self.out.push_str(if id { "Dt" } else { "DT" });
            let saved_failed = self.failed.take();
            if self.expression(e) {
                self.out.push('E');
                self.failed = saved_failed;
                return;
            }
            // As in a template argument: a hard error, never a shared
            // placeholder name (WP-593).
            let at = self.failed.unwrap_or(e);
            self.anon.unmangleable.push(at);
            self.failed = saved_failed;
        }
        self.out.truncate(len);
        self.subs.truncate(subs);
        self.unknown_type();
    }

    /// The `<tag> <expression>` part of a type encoding, such as a
    /// dependent dimension or exception specification. An unencodable
    /// operand is a hard error. The vendor placeholder keeps the name
    /// well formed until the diagnostic is reported.
    pub(super) fn dependent_type_expression(&mut self, tag: &str, operand: ExprOperand) {
        let (len, subs) = (self.out.len(), self.subs.len());
        let e = match operand {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => self.ast.types.profile_expr(p),
        };
        self.out.push_str(tag);
        if let Some(e) = e {
            let saved_failed = self.failed.take();
            if self.expression(e) {
                self.failed = saved_failed;
                return;
            }
            let at = self.failed.unwrap_or(e);
            self.anon.unmangleable.push(at);
            self.failed = saved_failed;
        }
        self.out.truncate(len);
        self.subs.truncate(subs);
        self.out.push_str(tag);
        self.unknown_type();
    }

    /// `DB <expression> _` (`_BitInt(N)`) or `DU <expression> _`
    /// (`unsigned _BitInt(N)`) of a dependent width. A width expression
    /// the mangler cannot spell is a hard error, as a dependent array
    /// bound's (clang `cannot yet mangle expression type`).
    pub(super) fn dependent_bitint(&mut self, q: QualType, signed: bool, width: ExprOperand) {
        let tag = if signed { "DB" } else { "DU" };
        let expr = match width {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => self.ast.types.expr_origin(q.ty(), p),
        };
        if let Some(e) = expr {
            self.dependent_type_expression(tag, ExprOperand::Expr(e));
        } else {
            // A profile always keeps its first expression; never reached.
            self.out.push_str(tag);
            self.unknown_type();
        }
        self.out.push('_');
    }

    /// `Dv <dimension expression> _ <element type>` of the canonical
    /// dependent vector type `q`: a vector whose size is value-dependent,
    /// or a `vector_size` vector of a dependent element type (its byte
    /// size expression; clang `mangleType(const DependentVectorType *)` /
    /// `DependentSizedExtVectorType`). Sema forms one only for the generic
    /// and ext kinds (a dependent Neon count is rejected; clang cannot
    /// mangle one either). The size is the creating spelling's
    /// expression, as a dependent array bound's.
    pub(super) fn dependent_vector(&mut self, q: QualType, elem: QualType, size: ExprOperand) {
        let size = match size {
            ExprOperand::Profile(p) => {
                self.ast.types.expr_origin(q.ty(), p).map_or(size, ExprOperand::Expr)
            }
            ExprOperand::Expr(_) => size,
        };
        self.dependent_type_expression("Dv", size);
        self.out.push('_');
        self.ty(elem);
    }

    /// `U2ASI <expression> E <CV-qualifiers> <type>` of the canonical
    /// `cv DependentAddrSpace{pointee, space}` `q` (clang
    /// `mangleQualifiers` with a `DependentAddressSpaceType`,
    /// `PU2ASIT_Ei`; WP-1811): the vendor qualifier, then the pointee's
    /// own cv-qualifiers and type. The node's outer cv-qualifiers are not
    /// spelled (clang mangles `const int __attribute__((address_space(N)))`
    /// as the unqualified one); the type is one candidate. The expression
    /// is the creating spelling's, as a dependent vector's size.
    pub(super) fn dependent_addr_space(
        &mut self,
        q: QualType,
        pointee: QualType,
        space: ExprOperand,
    ) {
        let key = Sub::Type(q);
        if self.try_sub(key) {
            return;
        }
        let space = match space {
            ExprOperand::Profile(p) => {
                self.ast.types.expr_origin(q.ty(), p).map_or(space, ExprOperand::Expr)
            }
            ExprOperand::Expr(_) => space,
        };
        self.out.push_str("U2ASI");
        self.dependent_type_expression("", space);
        self.out.push('E');
        let quals = pointee.quals();
        if quals.is_restrict() {
            self.out.push('r');
        }
        if quals.is_volatile() {
            self.out.push('V');
        }
        if quals.is_const() {
            self.out.push('K');
        }
        self.ty(pointee.without_quals());
        self.subs.push(key);
    }

    // ---- template-argument expressions -----------------------------------

    /// A value-dependent template argument (clang `mangleExpression` with
    /// `AsTemplateArg`): a primary expression as is, anything else
    /// wrapped in `X ... E`. An expression with no encoding is a hard
    /// error at its innermost unsupported subexpression (clang's "cannot
    /// yet mangle expression type", WP-593): two overloads differing only
    /// in such an expression would otherwise share one name. The
    /// placeholder `XLi0EE` keeps the name well formed (spec/abi.md
    /// §8.15).
    pub(super) fn template_arg_expr(&mut self, e: Option<ExprId>) {
        let (len, subs) = (self.out.len(), self.subs.len());
        if let Some(e) = e {
            if self.substituted_value(e) {
                return;
            }
            let saved_failed = self.failed.take();
            let e = self.skip_transparent(e);
            let primary = self.is_primary(e);
            if !primary {
                self.out.push('X');
            }
            if self.expression(e) {
                if !primary {
                    self.out.push('E');
                }
                self.failed = saved_failed;
                return;
            }
            let at = self.failed.unwrap_or(e);
            self.anon.unmangleable.push(at);
            self.failed = saved_failed;
        }
        self.out.truncate(len);
        self.subs.truncate(subs);
        self.out.push_str("XLi0EE");
    }

    /// A substituted non-type template parameter whose replacement is an
    /// integral or enumeration constant mangles as that template argument,
    /// `L <parameter type> <value> E` (clang `mangleExpression`,
    /// `SubstNonTypeTemplateParmExprClass`): `LS2_2E`, not the cast
    /// `XcvS2_Lj2EE` the replacement spells. Returns false, writing
    /// nothing, for any other expression.
    fn substituted_value(&mut self, mut e: ExprId) -> bool {
        let ast = self.ast;
        let ex = &ast.exprs;
        loop {
            if ast.templates.pack_index_origin.contains(e) {
                return false;
            }
            e = match ex.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ImplicitCastExpr | ExprKind::ConstantExpr => {
                    ex.operand(e)
                }
                ExprKind::SubstNonTypeTemplateParmExpr => break,
                _ => return false,
            };
        }
        let ty = ex.get(e).ty();
        if ast.types.as_enum(ty).is_none() {
            return false;
        }
        let mut r = ex.subst_replacement(e);
        let value = loop {
            r = match ex.get(r).kind() {
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::ConstantExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::CXXStaticCastExpr => ex.operand(r),
                ExprKind::IntegerLiteral => match ex.int_value(r) {
                    Some(v) if i64::try_from(v).is_ok() => break v,
                    _ => return false,
                },
                _ => return false,
            };
        };
        self.out.push('L');
        self.ty(ty);
        self.out.push_str(&value.to_string());
        self.out.push('E');
        true
    }

    /// The type of the innermost implicit conversion among the
    /// transparent nodes over `e` (clang `ImplicitlyConvertedToType`).
    fn implicitly_converted_to(&self, mut e: ExprId) -> Option<QualType> {
        let ex = &self.ast.exprs;
        let mut ty = None;
        loop {
            e = match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr => {
                    ty = Some(ex.get(e).ty());
                    ex.operand(e)
                }
                ExprKind::ParenExpr | ExprKind::ConstantExpr => ex.operand(e),
                ExprKind::SubstNonTypeTemplateParmExpr => ex.subst_replacement(e),
                _ => return ty,
            };
        }
    }

    /// The integer literal a non-dependent `sizeof`/`alignof`/
    /// `__alignof__`/`__datasizeof` stands for (clang `mangleExpression`,
    /// `UnaryExprOrTypeTraitExprClass`, `EvaluateKnownConstInt`).
    fn trait_value(&mut self, e: ExprId, converted: Option<QualType>) -> bool {
        let ast = self.ast;
        let kind = ast.exprs.trait_kind(e);
        let target = crate::Target::for_types(ast.types.target());
        let (operand, sub) = match ast.exprs.trait_type_arg(e) {
            Some(t) => (t, None),
            None => match ast.exprs.first_child(e, &ast.lists) {
                Some(sub) => (ast.exprs.get(sub).ty(), Some(sub)),
                None => return false,
            },
        };
        // `alignof e` naming a variable or data member is that
        // declaration's alignment, an `alignas` on it included (clang
        // `GetAlignOfExpr`).
        let decl = sub.and_then(|sub| {
            let op = self.skip_transparent(sub);
            matches!(ast.exprs.get(op).kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr)
                .then(|| ast.exprs.decl(op))
                .filter(|&d| matches!(ast.decls.get(d).kind(), DeclKind::Var | DeclKind::Field))
        });
        // `sizeof` and `alignof` of a reference are those of the referee.
        let c = ast.types.canonical(operand);
        let operand = match ast.types.view(c.ty()) {
            TypeView::LValueRef(r) | TypeView::RValueRef(r) => r,
            _ => operand,
        };
        // Not the alignment an `alignof` keeps (`ExprArena::fixed_alignof`): a
        // name is made at the end of the unit, in clang too.
        let layout = || crate::layout::type_size_align(ast, operand, &target);
        let value = match kind {
            TraitKind::SizeOf => layout().size,
            // The preferred alignment is the ABI one on every supported
            // target (aarch64, x86-64).
            TraitKind::AlignOf | TraitKind::PreferredAlignOf => match decl {
                Some(d) => crate::layout::decl_align(ast, d, &target, true),
                None => layout().align,
            },
            // A class's `dsize` (without the tail padding a derived class
            // may reuse), any other type's size (clang
            // `getTypeInfoDataSizeInChars`).
            TraitKind::DataSizeOf => {
                match ast.types.as_record(operand).and_then(|r| ast.definition(r)) {
                    Some(def) => crate::layout::record_layout(ast, def, &target).data_size,
                    None => layout().size,
                }
            }
            TraitKind::VecStep => return false,
        };
        let ty = converted
            .filter(|&t| ast.types.is_integral(t))
            .unwrap_or_else(|| ast.exprs.get(e).ty());
        self.out.push('L');
        self.ty(ty);
        self.out.push_str(&value.to_string());
        self.out.push('E');
        true
    }

    /// Parentheses, implicit casts, `ConstantExpr`, temporaries (clang
    /// `MaterializeTemporaryExpr`, `CXXBindTemporaryExpr`,
    /// `ExprWithCleanups`), substituted parameters and default arguments
    /// do not appear in the mangling.
    fn skip_transparent(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        loop {
            // A substituted pack index stops here: it writes nothing.
            if self.ast.templates.pack_index_origin.contains(e) {
                return e;
            }
            e = match ex.get(e).kind() {
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::ConstantExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups => ex.operand(e),
                ExprKind::SubstNonTypeTemplateParmExpr => ex.subst_replacement(e),
                // A default argument (member initializer) filled into a
                // non-dependent call (construction) in a dependent operand
                // mangles as the expression it stands for (clang
                // `mangleExpression`, `CXXDefaultArgExprClass` /
                // `CXXDefaultInitExprClass`: `getExpr`, recurse; WP-1214).
                ExprKind::CXXDefaultArgExpr => match self.ast.default_arg_expr(e) {
                    Some(d) => d,
                    None => return e,
                },
                ExprKind::CXXDefaultInitExpr => match self.ast.default_init_expr(e) {
                    Some(d) => d,
                    None => return e,
                },
                _ => return e,
            };
        }
    }

    fn is_primary(&self, e: ExprId) -> bool {
        let ast = self.ast;
        if ast.templates.pack_index_origin.contains(e) {
            return true;
        }
        match ast.exprs.get(e).kind() {
            // A substituted `sizeof...` is `sZ`, not a literal.
            ExprKind::IntegerLiteral => !ast.templates.size_of_pack_origin.contains(e),
            ExprKind::CXXBoolLiteralExpr
            | ExprKind::CharacterLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::ImaginaryLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::GNUNullExpr
            // A reflection is a literal (`L <info-type> <reflection> E`).
            | ExprKind::CXXReflectExpr
            // A pack index has no encoding and no `X…E` wrapper.
            | ExprKind::PackIndexingExpr => true,
            // An enumerator is its value's literal; an own init-capture
            // encodes as a member access (`dtdefpT <name>`), not a primary.
            ExprKind::DeclRefExpr => {
                let d = ast.exprs.decl(e);
                !self.is_own_init_capture(d)
                    && !self.unresolved_decl_ref(e)
                    && matches!(
                        ast.decls.get(d).kind(),
                        DeclKind::EnumConstant
                            | DeclKind::Var
                            | DeclKind::VarTemplateSpecialization
                            | DeclKind::Function
                            | DeclKind::CXXMethod
                            | DeclKind::TemplateParamObject
                    )
            }
            // A template parameter reference is wrapped (`XT_E`).
            _ => false,
        }
    }

    /// Whether `DeclRefExpr` `e` should mangle as an unresolved qualified name
    /// (`sr...`): either its qualifier ends at an unentered dependent tag
    /// (WP-4303), or its qualifier traverses a class with a dependent base to
    /// an inherited member (clang `CXXRecordDecl::hasAnyDependentBases`,
    /// WP-4384). A qualifier such as `WI<D::k>` also stays dependent
    /// when its template argument names that inherited member (WP-4413).
    fn unresolved_decl_ref_nns(&self, e: ExprId) -> Option<NnsId> {
        if let Some(nns) = self.unentered_dep_tag_nns(e) {
            return Some(nns);
        }
        let ast = self.ast;
        let extra = ast.exprs.decl_ref_extra(e)?;
        let nns = extra.qualifier?;
        let d = ast.exprs.decl(e);
        let name = ast.decls.get(d).name();
        (self.dep_base_inherited_nns(nns, name, false).is_some()
            || self.dep_base_qualifier_args(nns, 0))
        .then_some(nns)
    }

    fn unresolved_decl_ref(&self, e: ExprId) -> bool {
        self.unresolved_decl_ref_nns(e).is_some()
            || self
                .ast
                .exprs
                .decl_ref_extra(e)
                .and_then(|r| r.template_args)
                .is_some_and(|args| self.dep_base_expr_args(args, 0))
    }

    /// Whether the written qualifier contains a template-id whose
    /// argument depends on lookup through a dependent base (WP-4413).
    fn dep_base_qualifier_args(&self, mut nns: NnsId, depth: u32) -> bool {
        loop {
            let part = self.ast.types.nns_view(nns);
            if let Nns::Type { ty, .. } = part
                && self.written_args(ty).is_some_and(|a| self.dep_base_expr_args(a, depth))
            {
                return true;
            }
            let Some(prefix) = self.ast.types.nns_prefix(nns) else { return false };
            nns = prefix;
        }
    }

    fn dep_base_expr_args(&self, args: ArgListId, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        self.ast.types.args(args).iter().any(|a| match a.view() {
            ArgView::Expr { expr, .. } => self.dep_base_expr(expr, false, depth + 1),
            ArgView::Profile(p) => self
                .ast
                .types
                .profile_expr(p)
                .is_some_and(|e| self.dep_base_expr(e, false, depth + 1)),
            ArgView::Pack(p) => self.dep_base_expr_args(p, depth + 1),
            _ => false,
        })
    }

    /// Dependence from inherited qualified names for the Clang ABI only.
    /// A call becomes dependent through the *type* of an argument.
    /// Template-id arguments also retain value-dependent expressions,
    /// including those with a known type (`int(D::k)` or `sizeof(D::k)`).
    fn dep_base_expr(&self, e: ExprId, type_only: bool, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let ast = self.ast;
        let e = if type_only { self.call_arg_as_written(e) } else { e };
        let e = self.skip_transparent(e);
        let n = ast.exprs.get(e);
        if n.kind() == ExprKind::DeclRefExpr {
            let Some(extra) = ast.exprs.decl_ref_extra(e) else { return false };
            let name = ast.decls.get(ast.exprs.decl(e)).name();
            return extra.qualifier.is_some_and(|q| {
                self.dep_base_inherited_nns(q, name, false).is_some()
                    || self.dep_base_qualifier_args(q, depth + 1)
            }) || extra
                .template_args
                .is_some_and(|a| self.dep_base_expr_args(a, depth + 1));
        }
        if type_only
            && !matches!(
                n.kind(),
                ExprKind::CallExpr
                    | ExprKind::CXXMemberCallExpr
                    | ExprKind::CXXOperatorCallExpr
                    | ExprKind::BinaryOperator
                    | ExprKind::CompoundAssignOperator
                    | ExprKind::UnaryOperator
                    | ExprKind::ConditionalOperator
                    | ExprKind::ArraySubscriptExpr
                    | ExprKind::MemberExpr
                    | ExprKind::PackExpansionExpr
                    | ExprKind::InitListExpr
            )
        {
            return self.has_dep_base_type(n.ty());
        }
        ast.exprs
            .children(e, &ast.lists)
            .into_iter()
            .filter(|&child| {
                !type_only || ast.exprs.get(child).kind() != ExprKind::CXXDefaultArgExpr
            })
            .any(|child| self.dep_base_expr(child, type_only, depth + 1))
    }

    /// Recover the source operand of conversions performed on a call argument.
    /// Written constructions and explicit casts keep their own encoding.
    fn call_arg_as_written(&self, mut e: ExprId) -> ExprId {
        let ast = self.ast;
        let ex = &ast.exprs;
        loop {
            e = match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr
                    if ex.cast_kind(e) == CastKind::UserDefinedConversion =>
                {
                    let call = self.skip_implicit(ex.operand(e));
                    if ex.get(call).kind() == ExprKind::CXXMemberCallExpr {
                        ex.member_call_object(call)
                    } else {
                        return call;
                    }
                }
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => ex.operand(e),
                ExprKind::CXXConstructExpr if !ex.construct_info(e).list => {
                    let Some(arg) = ast.lists.iter::<ExprId>(ex.construct_args(e)).next() else {
                        return e;
                    };
                    arg
                }
                _ => return e,
            };
        }
    }

    /// Whether `DeclRefExpr` `e` has a qualifier ending at a dependent class
    /// or enumeration that does not enclose the current function (an unentered
    /// dependent tag, clang `computeDeclContext` returning null): `In::Q`,
    /// `C::In::Q`, `C::E::e1`, `Outer::OIn::oq` in a `requires`-clause mangle
    /// as unresolved names (`sr...`), not `L_Z...E` or enumerator literals.
    fn unentered_dep_tag_nns(&self, e: ExprId) -> Option<NnsId> {
        let ast = self.ast;
        let extra = ast.exprs.decl_ref_extra(e)?;
        let nns = extra.qualifier?;
        let Nns::Type { ty, .. } = ast.types.nns_view(nns) else {
            return None;
        };
        let (TypeView::Record(tag) | TypeView::Enum(tag)) = ast.types.canonical_view(ty) else {
            return None;
        };
        if !ast.decls.get(tag).has(DeclFlags::DEPENDENT_CTX) {
            return None;
        }
        if ast.decls.get(tag).kind() == DeclKind::CXXRecord
            && self.enclosing_records.contains(&ast.first(tag))
        {
            return None;
        }
        Some(nns)
    }

    /// A `DeclRefExpr` operand: a template or function parameter, an
    /// enumerator's value or a builtin function's name.
    fn decl_ref_expression(&mut self, e: ExprId, arity: usize) -> bool {
        let ast = self.ast;
        let d = ast.exprs.decl(e);
        if self.unresolved_decl_ref(e) {
            return self.unresolved_decl_ref_expression(e, arity);
        }
        match ast.decls.get(d).kind() {
            DeclKind::NonTypeTemplateParm => {
                let (depth, idx) = ast
                    .template_parm(d)
                    .map_or((0, 0), |p| (u32::from(p.depth), u32::from(p.index)));
                self.template_param_at(depth, idx);
            }
            DeclKind::ParmVar => return self.function_param_ref(d),
            // `L <enum-type> <value> E` (clang `mangleDeclRefExpr`).
            DeclKind::EnumConstant => {
                let Some(v) = ast.decls.enumerator(d).and_then(|x| x.value) else {
                    return false;
                };
                let Some(ty) = ast.decls.get(d).ty() else { return false };
                self.value_arg(ty, v);
            }
            // A builtin function called in a dependent call (WP-726,
            // clang `mangleDeclRefExpr`): `L_Z <source-name> E`.
            DeclKind::Function if ast.decls.builtin_id(d).is_some() => {
                let Some(name) = ast.decls.get(d).name().as_ident() else {
                    return false;
                };
                self.out.push_str("L_Z");
                self.symbol(name);
                self.out.push('E');
            }
            // An init-capture of the lambda whose call operator is currently
            // being encoded names the closure's member (`dtdefpT <name>`),
            // matching implicit-object member access and avoiding infinite
            // recursion through the call operator's requires-clause (WP-3926).
            DeclKind::Var if self.is_own_init_capture(d) => {
                let Some(name) = ast.decls.get(d).name().as_ident() else {
                    return false;
                };
                self.out.push_str("dtdefpT");
                self.symbol(name);
            }
            // Any other named entity, a variable, function, static data
            // member or non-static data member (`&R<int>::m`): `L
            // <mangled-name> E` (clang `mangleDeclRefExpr`'s external
            // name, its `default` case; the substitution table is shared).
            DeclKind::Field
            | DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConversion
            | DeclKind::TemplateParamObject => {
                if arity == UNKNOWN_ARITY
                    && is_function_kind(ast.decls.get(d).kind())
                    && ast.spec_info(d).is_some()
                {
                    // A template-id naming a function that is not called:
                    // clang leaves it unresolved beside a dependent operand.
                    self.anon.note_unsettled();
                }
                let before = self.out.len();
                let saved_cycle = std::mem::replace(&mut self.cycle_hit, false);
                self.out.push('L');
                self.entity(d);
                self.out.push('E');
                let hit = self.cycle_hit;
                self.cycle_hit = saved_cycle;
                if hit {
                    self.out.truncate(before);
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    fn unresolved_decl_ref_expression(&mut self, e: ExprId, arity: usize) -> bool {
        self.anon.unresolved();
        let ast = self.ast;
        let extra = ast.exprs.decl_ref_extra(e);
        if let Some(nns) = extra.and_then(|x| x.qualifier)
            && !self.unresolved_prefix(nns, false)
        {
            return false;
        }
        let name = ast.decls.get(ast.exprs.decl(e)).name();
        self.base_unresolved_name(name, extra.and_then(|x| x.template_args), arity)
    }

    /// One expression; `false` when it (or a subexpression) has no
    /// supported encoding.
    pub(super) fn expression(&mut self, e: ExprId) -> bool {
        self.expression_arity(e, UNKNOWN_ARITY)
    }

    /// One expression whose operator names, if any, are mangled for
    /// `arity` operands (clang `mangleExpression`'s `Arity`: a callee's
    /// argument count, [`UNKNOWN_ARITY`] elsewhere).
    fn expression_arity(&mut self, e: ExprId, arity: usize) -> bool {
        let ok = self.expression_node(e, arity);
        if !ok && self.failed.is_none() {
            self.failed = Some(self.skip_transparent(e));
        }
        ok
    }

    /// `L <type> <value> E`, or `sZ <param>` for a substituted
    /// `sizeof...` (a non-dependent `SizeOfPackExpr` in clang, which still
    /// names its pack).
    fn integer_literal(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        if let Some(&d) = ast.templates.size_of_pack_origin.get(e)
            && self.size_of_pack(d)
        {
            return true;
        }
        let ty = ast.exprs.get(e).ty();
        let Some(v) = ast.exprs.int_value(e) else {
            // A literal outside the 64-bit signed range
            // (`18446744073709551615ull`) keeps its value as a constant:
            // `L <type> <decimal> E` all the same (WP-980).
            let Some(c) = ast.exprs.literal_const(e) else { return false };
            self.value_in_arg(ty, c, super::ValueContext::Subvalue);
            return true;
        };
        self.out.push('L');
        self.ty(ty);
        self.out.push_str(&v.to_string());
        self.out.push('E');
        true
    }

    /// `sZ` and the pack `d` names: a template parameter pack
    /// (`<template-param>`) or a function parameter pack
    /// (`<function-param>`); false, writing nothing, for anything else.
    fn size_of_pack(&mut self, d: DeclId) -> bool {
        let ast = self.ast;
        let len = self.out.len();
        self.out.push_str("sZ");
        if let Some(p) = ast.template_parm(d) {
            self.template_param_at(u32::from(p.depth), u32::from(p.index));
            return true;
        }
        if ast.decls.get(d).kind() == DeclKind::ParmVar && self.function_param_ref(d) {
            return true;
        }
        self.out.truncate(len);
        false
    }

    /// A GNU imaginary literal `2i` / `2.0i` (clang `mangleExpression`,
    /// `ImaginaryLiteralClass`, "mangle as if a complex literal"):
    /// `L <complex type> <real> _ <imag> E`. The real part is a zero of
    /// the element type: `0` for an integer, the hex encoding of `+0.0`
    /// for a floating type; the imaginary part is the literal's number
    /// (decimal) or encoding (hex). `t + 2i` is `plfp_LCi0_2E`.
    fn imaginary_literal(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let sub = ast.exprs.operand(e);
        let ty = ast.exprs.get(e).ty();
        let mut imag = String::new();
        let mut zero_width = None;
        match ast.exprs.get(sub).kind() {
            ExprKind::FloatingLiteral => {
                let Some(c) = ast.exprs.literal_const(sub) else { return false };
                let kiln_ast::consts::ConstValue::Scalar(kiln_ast::consts::Scalar::Float {
                    kind,
                    bits,
                    ..
                }) = ast.consts.get(c)
                else {
                    return false;
                };
                zero_width = Some(kind.bits());
                let saved = std::mem::take(&mut self.out);
                self.float_hex(kind.bits(), bits);
                imag = std::mem::replace(&mut self.out, saved);
            }
            ExprKind::IntegerLiteral => {
                if let Some(v) = ast.exprs.int_value(sub) {
                    imag = v.to_string();
                } else {
                    let Some(c) = ast.exprs.literal_const(sub) else { return false };
                    let kiln_ast::consts::ConstValue::Scalar(kiln_ast::consts::Scalar::Int {
                        bits,
                        ..
                    }) = ast.consts.get(c)
                    else {
                        return false;
                    };
                    // A literal is never negative: its value as unsigned.
                    bits.write_decimal(false, &mut imag);
                }
            }
            _ => return false,
        }
        self.out.push('L');
        self.ty(ty);
        match zero_width {
            Some(w) => self.float_hex(w, 0),
            None => self.out.push('0'),
        }
        self.out.push('_');
        self.out.push_str(&imag);
        self.out.push('E');
        true
    }

    #[allow(
        clippy::too_many_lines,
        clippy::match_same_arms,
        reason = "one arm per expression kind; clang's unmangleable kinds and the kinds that never reach a mangled operand stay separate lists"
    )]
    fn expression_node(&mut self, e: ExprId, arity: usize) -> bool {
        let ast = self.ast;
        if self.substituted_value(e) {
            return true;
        }
        let converted = self.implicitly_converted_to(e);
        let e = self.skip_transparent(e);
        // The element a substituted `pack...[i]` selected: clang keeps a
        // `PackIndexingExpr` and writes nothing for it (WP-1060).
        if ast.templates.pack_index_origin.contains(e) {
            return true;
        }
        // A partially substituted `sizeof...`: `sP <template-arg>* E`
        // (clang `SizeOfPackExprClass`, `isPartiallySubstituted`).
        if let Some(&partial) = ast.templates.size_of_pack_partial.get(e) {
            self.out.push_str("sP");
            for a in ast.types.args(partial) {
                self.template_arg(a.view());
            }
            self.out.push('E');
            return true;
        }
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::IntegerLiteral => return self.integer_literal(e),
            ExprKind::ImaginaryLiteral => return self.imaginary_literal(e),
            // P2662 `pack...[i]`: clang 19 and 22 write nothing for it, in
            // a `decltype` (`DTE`, not `Dt`), an operand (`DTplfp_E`) and
            // a template argument (`1SIE`, without `X…E`), dependent or
            // substituted. The Itanium ABI has no production for it yet;
            // kiln matches clang's names (spec/landed/abi/WP-1029.md).
            ExprKind::PackIndexingExpr => {}
            // A pack of non-type arguments substituted into a pattern that
            // still names an unexpanded dependent pack (a member template
            // of a class template over `I...`, its signature naming `R<C,
            // I>...` with `C...` its own): the Itanium ABI has no
            // production; clang 19 and 22 write the vendor token
            // `_SUBSTPACK_` (`mangleExpression`,
            // `SubstNonTypeTemplateParmPackExprClass`), `X_SUBSTPACK_E` as a
            // template argument. Not a substitution candidate (WP-1214).
            ExprKind::SubstNonTypeTemplateParmPackExpr => self.out.push_str("_SUBSTPACK_"),
            ExprKind::CharacterLiteral => {
                self.out.push('L');
                self.ty(n.ty());
                self.out.push_str(&ast.exprs.char_value(e).to_string());
                self.out.push('E');
            }
            ExprKind::CXXBoolLiteralExpr => {
                self.out.push_str(if ast.exprs.bool_value(e) { "Lb1E" } else { "Lb0E" });
            }
            ExprKind::CXXNullPtrLiteralExpr => self.out.push_str("LDnE"),
            // `L <type> <hex bits> E` (clang `mangleFloat`: the encoding,
            // most significant nibble first, zero-padded to its width).
            ExprKind::FloatingLiteral => {
                let Some(c) = ast.exprs.literal_const(e) else { return false };
                let kiln_ast::consts::ConstValue::Scalar(kiln_ast::consts::Scalar::Float {
                    kind,
                    bits,
                    ..
                }) = ast.consts.get(c)
                else {
                    return false;
                };
                self.float_literal(n.ty(), kind.bits(), bits);
            }
            // `L <array type> E`: a string literal names only its type.
            // A lambda-expression (clang `mangleExpression`,
            // `LambdaExprClass`) has no ABI production either: clang
            // writes a literal of the closure type. A closure in a
            // template parameter's type has no mangling number, so it is
            // clang's `$_N` (`DTclL3$_0EEE`; WP-1062).
            ExprKind::StringLiteral | ExprKind::LambdaExpr => {
                self.out.push('L');
                self.ty(n.ty());
                self.out.push('E');
            }
            ExprKind::CXXReflectExpr => return self.reflect_expr(e),
            // clang mangles `__null` as the integer literal 0 of its type.
            ExprKind::GNUNullExpr => {
                self.out.push('L');
                self.ty(n.ty());
                self.out.push_str("0E");
            }
            ExprKind::DeclRefExpr => return self.decl_ref_expression(e, arity),
            ExprKind::ConceptSpecializationExpr => return self.concept_id_expr(e),
            ExprKind::CXXFoldExpr => return self.fold_expr(e),
            ExprKind::RequiresExpr => return self.requires_expr(e),
            ExprKind::DependentScopeDeclRefExpr => {
                let Some(nns) = NnsId::try_new(n.a()) else { return false };
                let written = if self.anon.gnu_qualifiers {
                    self.gnu_qualifier(nns)
                } else {
                    self.unresolved_prefix(nns, false)
                };
                if !written {
                    return false;
                }
                let args = ast.templates.expr_targs.get(e).copied();
                let name = ast.dependent_scope_ref_name(e);
                if self.bound_member(nns)
                    && let Some(s) = name.as_ident()
                {
                    self.source_name(ast.symbols().as_str(s));
                    if let Some(args) = args {
                        self.template_args(args);
                    }
                    return true;
                }
                return self.base_unresolved_name(name, args, arity);
            }
            ExprKind::UnresolvedLookupExpr => {
                let name = DeclName::from_raw(n.a()).unwrap_or_default();
                // g++ leaves the namespace out (`cl7declvalIT_EE`).
                if let Some(&nns) = ast.templates.expr_nns.get(e)
                    && !(self.anon.gnu_qualifiers && gnu::names_namespace(ast, nns))
                    && !self.unresolved_prefix(nns, false)
                {
                    return false;
                }
                let args = ast.templates.expr_targs.get(e).copied();
                if let Some(s) = name.as_ident()
                    && let Some(d) = self.bound_lookup(e, name)
                {
                    self.declared_symbol(d, s);
                    if let Some(args) = args {
                        self.template_args(args);
                    }
                    return true;
                }
                return self.base_unresolved_name(name, args, arity);
            }
            ExprKind::CXXThisExpr => self.out.push_str("fpT"),
            ExprKind::CXXDependentScopeMemberExpr | ExprKind::MemberExpr => {
                return self.member_expression(e, arity);
            }
            // `sZ <template-param>`, or `sZ <function-param>` for a
            // function parameter pack (clang `SizeOfPackExprClass`,
            // `mangleFunctionParam`).
            ExprKind::SizeOfPackExpr => {
                let Some(d) = DeclId::try_new(n.a()) else { return false };
                return self.size_of_pack(d);
            }
            // A vendor trait: `u <source-name> <type>* E`.
            ExprKind::TypeTraitExpr => {
                self.out.push('u');
                self.source_name(ast.exprs.type_trait(e).spelling());
                let tys: Vec<QualType> =
                    ast.lists.iter::<QualType>(ast.exprs.type_trait_args(e)).collect();
                for q in tys {
                    self.ty(q);
                }
                self.out.push('E');
            }
            ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::CXXRewrittenBinaryOperator
            | ExprKind::ConditionalOperator
            | ExprKind::UnaryExprOrTypeTraitExpr
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXNewExpr
            | ExprKind::CXXDeleteExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::InitListExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXTypeidExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::CXXScalarValueInitExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXSpliceExpr
            | ExprKind::IntegerPackExpr
            | ExprKind::PackExpansionExpr
            | ExprKind::FunctionParmPackExpr
            | ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::CoawaitExpr
            | ExprKind::DependentCoawaitExpr
            | ExprKind::CoyieldExpr => return self.operator_expression(e, converted),
            // clang has no encoding for these either and reports "cannot
            // yet mangle expression type {kind}" (`mangleExpression`, the
            // "invent manglings for all these" group), the GNU `?:` with
            // its own "?: operator with omitted middle operand cannot be
            // mangled": the same errors (spec/abi.md §8.15).
            ExprKind::ChooseExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::GenericSelectionExpr
            | ExprKind::OffsetOfExpr
            | ExprKind::PredefinedExpr
            | ExprKind::ShuffleVectorExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::StmtExpr
            | ExprKind::ArrayTypeTraitExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::VAArgExpr
            | ExprKind::PseudoObjectExpr
            | ExprKind::AtomicExpr
            | ExprKind::SourceLocExpr
            | ExprKind::EmbedExpr
            | ExprKind::BuiltinBitCastExpr
            | ExprKind::BinaryConditionalOperator => return false,
            // Never in a mangled operand: the transparent nodes
            // `skip_transparent` steps over (a default argument without
            // its expression is a malformed node); the forms of
            // initialization and recovery only a function body or a
            // variable's initializer holds (clang: `llvm_unreachable`,
            // "unexpected statement kind"); `UserDefinedLiteral` and
            // `UnresolvedMemberExpr`, which kiln builds as a `CallExpr`
            // and a `MemberExpr` of overloaded type; a `template for`
            // element selection, which only an expansion statement's
            // body holds; a label address, a statement-level GNU form.
            ExprKind::ParenExpr
            | ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::CXXDefaultArgExpr
            | ExprKind::CXXDefaultInitExpr
            | ExprKind::OpaqueValueExpr
            | ExprKind::ParenListExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::CXXInheritedCtorInitExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::ArrayInitIndexExpr
            | ExprKind::NoInitExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::RecoveryExpr
            | ExprKind::UserDefinedLiteral
            | ExprKind::UnresolvedMemberExpr
            | ExprKind::CXXExpansionSelectExpr
            | ExprKind::AddrLabelExpr => return false,
        }
        true
    }

    /// Determine the spelling before the encoder strips default arguments
    /// and implicit conversions. The public flag query uses this same decision.
    fn call_spelling(&self, call: ExprId) -> CallSpelling {
        let ast = self.ast;
        let name = self.skip_transparent(ast.exprs.callee(call));
        let dependent_base_arguments =
            ast.lists.iter::<ExprId>(ast.exprs.call_args(call)).any(|arg| {
                ast.exprs.get(arg).kind() != ExprKind::CXXDefaultArgExpr
                    && self.dep_base_expr(arg, true, 0)
            });
        let dependent_lookup = dependent_base_arguments
            && ast.exprs.get(call).has(ExprFlags::DEPENDENT_CALLEE_LOOKUP)
            && ast.exprs.get(name).kind() == ExprKind::DeclRefExpr;
        CallSpelling { name, dependent_base_arguments, dependent_lookup }
    }

    /// clang `CallExprClass`: `cl <callee> <arg>* E`; the callee's
    /// operator name takes the argument count as its arity (unknown with
    /// a pack expansion).
    fn call_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        self.out.push_str("cl");
        let mut args: Vec<ExprId> = ast.lists.iter::<ExprId>(ast.exprs.call_args(expr)).collect();
        let callee = ast.exprs.callee(expr);
        let CallSpelling { name, dependent_base_arguments, dependent_lookup } =
            self.call_spelling(expr);
        // A dependent call has neither default arguments nor implicit argument conversions.
        if dependent_base_arguments
            || (ast.exprs.get(name).kind() == ExprKind::DeclRefExpr
                && self.unresolved_decl_ref(name))
        {
            args.retain(|&a| ast.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr);
        }
        let packs = args.iter().any(|&a| ast.exprs.get(a).kind() == ExprKind::PackExpansionExpr);
        let arity = if packs { UNKNOWN_ARITY } else { args.len() };
        let ok = if dependent_lookup {
            self.unresolved_decl_ref_expression(name, arity)
        } else {
            self.expression_arity(callee, arity)
        };
        if !ok {
            return false;
        }
        for arg in args {
            let arg = if dependent_base_arguments { self.call_arg_as_written(arg) } else { arg };
            if !self.expression(arg) {
                return false;
            }
        }
        self.out.push('E');
        true
    }

    /// `sizeof`/`alignof` of a type (`st`/`at`) or an expression
    /// (`sz`/`az`), GNU `__alignof__` (`u11__alignof__ ... E`; spec/abi.md
    /// "Mangling", WP-1226). `converted` is the type `expr` is implicitly
    /// converted to.
    fn trait_expression(&mut self, expr: ExprId, converted: Option<QualType>) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        // A non-instantiation-dependent operand is encoded as the
        // integer result, typed as the integer type it is
        // implicitly converted to, else as its own `size_t`
        // ([abi] 5.1.6.1; `Lm4E` for `sizeof(wchar_t) == 2`).
        if !node.deps().intersects(ExprDeps::VALUE_INST) {
            return self.trait_value(expr, converted);
        }
        let (type_code, expr_code) = match ast.exprs.trait_kind(expr) {
            TraitKind::SizeOf => ("st", "sz"),
            TraitKind::AlignOf => ("at", "az"),
            // GNU `__alignof__` (the preferred alignment) is the vendor
            // extended expression `u11__alignof__ <type> E` or
            // `u11__alignof__ <template-arg> E` (clang 12 and later; both
            // oracles, every `-fclang-compat=` kiln accepts).
            TraitKind::PreferredAlignOf => {
                self.out.push_str("u11__alignof__");
                if let Some(arg) = ast.exprs.trait_type_arg(expr) {
                    self.ty(arg);
                } else {
                    let Some(sub) = ast.exprs.first_child(expr, &ast.lists) else {
                        return false;
                    };
                    if !self.vendor_template_arg(sub) {
                        return false;
                    }
                }
                self.out.push('E');
                return true;
            }
            // clang: "cannot yet mangle __datasizeof / vec_step
            // expression".
            TraitKind::DataSizeOf | TraitKind::VecStep => return false,
        };
        if let Some(arg) = ast.exprs.trait_type_arg(expr) {
            self.out.push_str(type_code);
            self.ty(arg);
        } else {
            let Some(sub) = ast.exprs.first_child(expr, &ast.lists) else {
                return false;
            };
            self.out.push_str(expr_code);
            return self.expression(sub);
        }
        true
    }

    /// A vendor extended expression's argument (clang
    /// `mangleTemplateArgExpr`): a primary expression as is, anything
    /// else wrapped in `X ... E`. Unlike [`Self::template_arg_expr`], a
    /// failure is the caller's.
    fn vendor_template_arg(&mut self, e: ExprId) -> bool {
        if self.substituted_value(e) {
            return true;
        }
        let e = self.skip_transparent(e);
        let primary = self.is_primary(e);
        if !primary {
            self.out.push('X');
        }
        if !self.expression(e) {
            return false;
        }
        if !primary {
            self.out.push('E');
        }
        true
    }

    /// `noexcept(e)` (`nx <expression>`), `throw e` / `throw`
    /// (`tw <expression>` / `tr`) and `typeid(type)` / `typeid(expr)`
    /// (`ti <type>` / `te <expression>`).
    fn keyword_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        if node.kind() == ExprKind::CXXNoexceptExpr {
            let Some(sub) = ExprId::try_new(node.a()) else { return false };
            self.out.push_str("nx");
            return self.expression(sub);
        }
        if node.kind() == ExprKind::CXXThrowExpr {
            let Some(sub) = ast.exprs.throw_operand(expr) else {
                self.out.push_str("tr");
                return true;
            };
            self.out.push_str("tw");
            return self.expression(sub);
        }
        match ast.exprs.typeid_operand(expr) {
            kiln_ast::expr::TypeidOperand::Type(t) => {
                self.out.push_str("ti");
                self.ty(t);
                true
            }
            kiln_ast::expr::TypeidOperand::Expr(sub) => {
                self.out.push_str("te");
                self.expression(sub)
            }
        }
    }

    /// An expression splice `[: r :]` (`template [: r :]<args>`): GCC 16's
    /// `DS <expression> [<template-args>] E` (P2996 has no Itanium
    /// encoding yet). A member splice `s.[: r :]` / `p->[: r :]` is the
    /// member access `dt` / `pt <expression>` with the splice as its
    /// name (GCC 16: `dtfp_DST_E`).
    fn splice_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        if let Some((base, arrow)) = ast.exprs.splice_base(expr) {
            self.out.push_str(if arrow { "pt" } else { "dt" });
            if !self.expression(base) {
                return false;
            }
        }
        self.out.push_str("DS");
        if !self.expression(ast.exprs.splice_operand(expr)) {
            return false;
        }
        if let Some(args) = ast.exprs.splice_template_args(expr) {
            self.template_args(args);
        }
        self.out.push('E');
        true
    }

    /// An operator, call, cast, `sizeof`/`alignof` or pack expansion.
    /// `converted` is the type `expr` is implicitly converted to.
    #[allow(clippy::too_many_lines, reason = "one arm per operator expression kind")]
    fn operator_expression(&mut self, expr: ExprId, converted: Option<QualType>) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        match node.kind() {
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => return self.call_expression(expr),
            ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator => return self.operator_operands(expr),
            ExprKind::ConditionalOperator => {
                let Some(cond) = ExprId::try_new(node.a()) else { return false };
                let [then, els] = ast.exprs.cond_arms(expr);
                self.out.push_str("qu");
                return self.expression(cond) && self.expression(then) && self.expression(els);
            }
            ExprKind::UnaryExprOrTypeTraitExpr => return self.trait_expression(expr, converted),
            ExprKind::ArraySubscriptExpr => {
                self.out.push_str("ix");
                let [lhs, rhs] = ast.exprs.operands(expr);
                return self.expression(lhs) && self.expression(rhs);
            }
            ExprKind::CXXPseudoDestructorExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CXXNewExpr => return self.member_or_construct_expression(expr),
            // clang `CXXOperatorCallExprClass`: the operator for its operand
            // count, then the operands (`->` is the enclosing member
            // access's).
            ExprKind::CXXOperatorCallExpr => {
                let args: Vec<ExprId> =
                    ast.lists.iter::<ExprId>(ast.exprs.call_args(expr)).collect();
                let op = ast.exprs.operator_call_op(expr);
                if op != kiln_ast::names::OverloadedOperator::Arrow {
                    self.out.push_str(super::operator_code(op, args.len()));
                }
                for a in args {
                    if !self.expression(a) {
                        return false;
                    }
                }
            }
            // A braced-init-list as an operand (a call argument,
            // `f({1, V...})`): `il <expression>* E` (clang
            // `mangleExpression` `InitListExprClass`).
            ExprKind::InitListExpr => return self.init_list(expr),
            ExprKind::CXXThrowExpr | ExprKind::CXXTypeidExpr | ExprKind::CXXNoexceptExpr => {
                return self.keyword_expression(expr);
            }
            ExprKind::CXXScalarValueInitExpr => {
                self.out.push_str("cv");
                self.ty(node.ty());
                self.out.push_str("_E");
            }
            ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXConstructExpr => return self.construct_expression(expr),
            // An expression splice `[: r :]` (`template [: r :]<args>`):
            // GCC 16's `DS <expression> [<template-args>] E` (P2996 has no
            // Itanium encoding yet).
            ExprKind::CXXSpliceExpr => return self.splice_expression(expr),
            // GCC's `__integer_pack(N)` (WP-1667): GCC mangles it as a
            // call of the builtin by name, `cl 14__integer_pack <N> E`.
            ExprKind::IntegerPackExpr => {
                self.out.push_str("cl14__integer_pack");
                if !self.expression(ast.exprs.integer_pack_operand(expr)) {
                    return false;
                }
                self.out.push('E');
            }
            ExprKind::PackExpansionExpr => {
                self.out.push_str("sp");
                return self.expression(ast.exprs.operand(expr));
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr => {
                self.out.push_str(match node.kind() {
                    ExprKind::CStyleCastExpr => "cv",
                    ExprKind::CXXStaticCastExpr => "sc",
                    ExprKind::CXXConstCastExpr => "cc",
                    ExprKind::CXXReinterpretCastExpr => "rc",
                    _ => "dc",
                });
                self.ty(node.ty());
                return self.expression(ast.exprs.operand(expr));
            }
            ExprKind::CXXDeleteExpr => return self.delete_expression(expr),
            // clang `CXXRewrittenBinaryOperatorClass`: the original syntax,
            // the written operator and operands (`a != b` is `ne`, not the
            // `nt (a == b)` it means).
            ExprKind::CXXRewrittenBinaryOperator => {
                let (op, list) = ast.exprs.rewritten_written(expr);
                let ops: Vec<ExprId> = ast.lists.iter::<ExprId>(list).collect();
                let [lhs, rhs] = ops[..] else { return false };
                self.out.push_str(binary_code(op));
                return self.expression(lhs) && self.expression(rhs);
            }
            // clang `DesignatedInitExprClass`: `di <source-name>` per field
            // designator, `dx <expression>` per index, `dX <expression>
            // <expression>` per GNU range, then the initializer.
            ExprKind::DesignatedInitExpr => return self.designated_init(expr),
            // clang `CXXStdInitializerListExprClass`: its sub-expression.
            ExprKind::CXXStdInitializerListExpr => {
                return self.expression(ast.exprs.operand(expr));
            }
            // A function parameter pack of an enclosing template expanded
            // in a pattern that still names an unexpanded pack: the
            // vendor token clang writes, `v110_SUBSTPACK`, then the
            // pattern's parameter (`mangleExpression`,
            // `FunctionParmPackExprClass`: "not clear how to mangle
            // this"; clang 19 and 22).
            ExprKind::FunctionParmPackExpr => {
                self.out.push_str("v110_SUBSTPACK");
                return self.function_param_ref(ast.exprs.parm_pack_parameter(expr));
            }
            // clang's vendor expressions (`CoawaitExprClass`,
            // `DependentCoawaitExprClass`, `CoyieldExprClass`):
            // `v18co_await <expression>` / `v18co_yield <expression>`.
            // [expr.await]/2 and [expr.yield]/1 keep both in a function
            // body, so no signature names one.
            ExprKind::CoawaitExpr | ExprKind::DependentCoawaitExpr | ExprKind::CoyieldExpr => {
                self.out.push_str(if node.kind() == ExprKind::CoyieldExpr {
                    "v18co_yield"
                } else {
                    "v18co_await"
                });
                return self.expression(ast.exprs.coawait_operand(expr, &ast.lists));
            }
            // `expression_node` sends no other kind here.
            _ => return false,
        }
        true
    }

    /// clang `DesignatedInitExprClass`.
    fn designated_init(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        for d in ast.exprs.designators(expr) {
            let ok = match *d {
                kiln_ast::expr::Designator::Field { name, .. } => {
                    self.out.push_str("di");
                    self.symbol(name);
                    true
                }
                kiln_ast::expr::Designator::Index { index, .. } => {
                    self.out.push_str("dx");
                    self.expression(index)
                }
                kiln_ast::expr::Designator::Range { first, last, .. } => {
                    self.out.push_str("dX");
                    self.expression(first) && self.expression(last)
                }
            };
            if !ok {
                return false;
            }
        }
        self.expression(ast.exprs.designated_init(expr))
    }

    /// A built-in unary or binary operator, compound assignments
    /// included: `<operator-name> <expression>+`.
    fn operator_operands(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        if node.kind() == ExprKind::UnaryOperator {
            let code = match ast.exprs.unary_op(expr) {
                UnaryOp::PostInc | UnaryOp::PreInc => "pp",
                UnaryOp::PostDec | UnaryOp::PreDec => "mm",
                UnaryOp::AddrOf => "ad",
                UnaryOp::Deref => "de",
                UnaryOp::Plus => "ps",
                UnaryOp::Minus => "ng",
                UnaryOp::Not => "co",
                UnaryOp::LNot => "nt",
                // clang has no operator name for these and mangles the
                // operand alone (WP-980).
                UnaryOp::Real | UnaryOp::Imag | UnaryOp::Extension => "",
                // clang `UO_Coawait`: the operator name `aw`.
                UnaryOp::Coawait => "aw",
            };
            self.out.push_str(code);
            return self.expression(ast.exprs.operand(expr));
        }
        self.out.push_str(binary_code(ast.exprs.binary_op(expr)));
        // A compound assignment is clang's `CompoundAssignOperator`, a
        // `BinaryOperator` to the mangler (`pL`, `mI`, ...; WP-980): its
        // left operand is `a`, the right in the side record.
        let [lhs, rhs] = if node.kind() == ExprKind::CompoundAssignOperator {
            let Some(lhs) = ExprId::try_new(node.a()) else { return false };
            [lhs, ast.exprs.compound_assign(expr).rhs]
        } else {
            ast.exprs.operands(expr)
        };
        self.expression(lhs) && self.expression(rhs)
    }

    /// `[gs] dl|da <expression>` (clang `CXXDeleteExprClass`; WP-980).
    fn delete_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        if node.has(ExprFlags::GLOBAL) {
            self.out.push_str("gs");
        }
        self.out.push_str(if node.has(ExprFlags::ARRAY_FORM) { "da" } else { "dl" });
        self.expression(ast.exprs.delete_operand(expr))
    }

    /// The member-access, pseudo-destructor, functional-cast and
    /// `new` forms of [`Self::operator_expression`].
    fn member_or_construct_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        match node.kind() {
            // `p.~T`: `dt <expression> dn <destructor-name>`.
            ExprKind::CXXPseudoDestructorExpr => {
                let (base, arrow, t) = ast.exprs.pseudo_destructor(expr);
                self.out.push_str(if arrow { "pt" } else { "dt" });
                if !self.expression(base) {
                    return false;
                }
                self.out.push_str("dn");
                self.ty(t);
            }
            // `T(args)` is `cv <type> <expression>` for one argument, else
            // `cv <type> _ <expression>* E`; `T{args}` is
            // `tl <type> <braced-expression>* E`.
            ExprKind::CXXUnresolvedConstructExpr => {
                let mut args: Vec<ExprId> = kiln_ast::ids::ListId::try_new(node.a())
                    .map(|l| ast.lists.iter::<ExprId>(l).collect())
                    .unwrap_or_default();
                let list = node.aux() != 0;
                // `T{a, b}` spells the braced list's elements.
                if list
                    && let [one] = args[..]
                    && ast.exprs.get(one).kind() == ExprKind::InitListExpr
                {
                    args = self.written_inits(one);
                }
                self.out.push_str(if list { "tl" } else { "cv" });
                self.ty(ast.exprs.unresolved_construct_type(expr));
                let wrap = !list && args.len() != 1;
                if wrap {
                    self.out.push('_');
                }
                for a in args {
                    if !self.expression(a) {
                        return false;
                    }
                }
                if list || wrap {
                    self.out.push('E');
                }
            }
            ExprKind::CXXNewExpr => return self.new_expression(expr),
            _ => return false,
        }
        true
    }

    /// clang `CXXNewExprClass`: `[gs] nw|na <expression>* _ <type>
    /// (pi <expression>* E | il <braced-expression>* E | E)`; an array
    /// new mangles its element type, not the bound (as clang 19).
    fn new_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        let x = *ast.exprs.new_extra(expr);
        let style = ast.exprs.new_init_style(expr);
        if node.has(ExprFlags::GLOBAL) {
            self.out.push_str("gs");
        }
        self.out.push_str(if x.array_size.is_some() { "na" } else { "nw" });
        let placement: Vec<ExprId> =
            x.placement.map(|l| ast.lists.iter::<ExprId>(l).collect()).unwrap_or_default();
        for p in placement {
            if !self.expression(p) {
                return false;
            }
        }
        self.out.push('_');
        self.ty(x.allocated_ty);
        // clang `mangleExpression`, `CXXNewExprClass`: any initializer,
        // the implicit construction of a default-initialized class
        // included, is `pi` (`il` when braced) with a constructor's
        // arguments inlined, default arguments too (`new B` is
        // `nw_1BpiLi1ELi2EE` for `B(int = 1, int = 2)`; WP-1214).
        let braces = style == kiln_ast::expr::NewInitStyle::Braces;
        // A default-initialized class has a (trivial) constructor call of
        // its own in clang, `new Q` is `nw_1QpiE`; `new int` is `nw_iE`.
        let implicit_ctor = style == kiln_ast::expr::NewInitStyle::None
            && !ast.types.is_dependent(x.allocated_ty)
            && ast.types.as_record(x.allocated_ty).is_some();
        if x.init.is_none() && (style != kiln_ast::expr::NewInitStyle::None || implicit_ctor) {
            self.out.push_str(if braces { "il" } else { "pi" });
        }
        if let Some(init) = x.init {
            self.out.push_str(if braces { "il" } else { "pi" });
            let i = self.skip_implicit(init);
            let args: Vec<ExprId> = match ast.exprs.get(i).kind() {
                ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr => {
                    ast.lists.iter::<ExprId>(ast.exprs.construct_args(i)).collect()
                }
                ExprKind::ParenListExpr => kiln_ast::ids::ListId::try_new(ast.exprs.get(i).a())
                    .map(|l| ast.lists.iter::<ExprId>(l).collect())
                    .unwrap_or_default(),
                ExprKind::InitListExpr if braces => self.written_inits(i),
                // `new int()`, `new Q()`: `piE`.
                ExprKind::ImplicitValueInitExpr => Vec::new(),
                _ => vec![init],
            };
            for a in args {
                if !self.braced_element(a) {
                    return false;
                }
            }
        }
        self.out.push('E');
        true
    }

    // [temp.dep.expr], [class.member.lookup]. For a direct parameter
    // of a concrete function specialization we can check a zero-argument
    // dot call against both the concrete class and its primary. Never
    // transfer a slot from a requires-expression or a nested prototype.
    fn parameter_dot(&self, base: ExprId, name: DeclName) -> Option<[DeclId; 4]> {
        if !self.in_bound_signature() {
            return None;
        }
        let ast = self.ast;
        let function = self.bound_signature?;
        let (template, _) = self.spec_of(function)?;
        let pattern = ast.template_info(template)?.pattern?;
        if ast.exprs.get(base).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        let param = ast.exprs.decl(base);
        let formals = ast.decls.function(pattern)?.params;
        let actuals = ast.decls.function(function)?.params;
        let mut params = ast.lists.iter::<DeclId>(formals);
        if params.len() != ast.lists.len(actuals)
            || ast.lists.iter::<DeclId>(formals).any(|p| {
                ast.decls.param(p).is_none_or(|p| p.flags & kiln_ast::decl::ParamData::PACK != 0)
            })
        {
            return None;
        }
        let index = params.position(|p| p == param)?;
        let actual = ast.lists.iter::<DeclId>(actuals).nth(index)?;
        let ty = ast.decls.get(actual).ty()?;
        let ty = if ast.types.is_reference(ty) { ast.types.pointee(ty)? } else { ty };
        if ast.types.is_dependent(ty) {
            return None;
        }
        let owner = ast.types.as_record(ty)?;
        let concrete = ast.definition(owner)?;
        let method = ast.lookup_local(concrete, name).single()?;
        let [record, primary, origin] = self.class_member_origins(method)?;
        let from = ast.definition(ast.template_info(primary)?.pattern?)?;
        if ast.first(record) != ast.first(owner)
            || ast.first(ast.lookup_local(from, name).single()?) != ast.first(origin)
            || ast.decls.get(method).kind() != DeclKind::CXXMethod
            || ast.decls.get(method).has(DeclFlags::INVALID)
            || ast.lists.len(ast.decls.function(method)?.params) != 0
        {
            return None;
        }
        Some([record, primary, origin, method])
    }

    /// clang `mangleMemberExpr`: `dt`/`pt <expression> <unresolved-name>`;
    /// a member of the implicit object is `dtdefpT` (as GCC), one named
    /// by implicit access in a dependent class has no base at all.
    fn member_expression(&mut self, expr: ExprId, arity: usize) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        let base = ExprId::try_new(node.a());
        let (arrow, nns, name, args) = if node.kind() == ExprKind::MemberExpr {
            let extra = ast.exprs.decl_ref_extra(expr);
            (
                node.has(ExprFlags::ARROW),
                extra.and_then(|x| x.qualifier),
                ast.decls.get(ast.exprs.decl(expr)).name(),
                extra.and_then(|x| x.template_args),
            )
        } else {
            (
                node.aux() & 1 != 0,
                ast.templates.expr_nns.get(expr).copied(),
                ast.dependent_member_name(expr),
                ast.templates.expr_targs.get(expr).copied(),
            )
        };
        // Behind an explicit object of dependent type, the qualifier's
        // first name cannot be looked up in the object's class yet
        // ([basic.lookup.qual.general]/2), so clang keeps it as the
        // identifier written: `t.T::f()` is `dtfp_sr1TE1f`, not
        // `dtfp_srT_1f` (spec/landed/abi/WP-1029.md).
        let mut spelled = false;
        let suppress_implicit_this = node.kind() == ExprKind::MemberExpr
            && base.is_some_and(|b| {
                let b = self.skip_transparent(b);
                ast.exprs.get(b).kind() == ExprKind::CXXThisExpr && ast.exprs.this_is_implicit(b)
            })
            && nns.is_some_and(|n| self.dep_base_inherited_nns(n, name, false).is_some());
        if !suppress_implicit_this && let Some(b) = base {
            let b = self.skip_transparent(b);
            let bn = ast.exprs.get(b);
            if bn.kind() == ExprKind::CXXThisExpr && ast.exprs.this_is_implicit(b) {
                if node.kind() != ExprKind::MemberExpr || node.ty() == QualType::OVERLOAD {
                    // clang writes the object of a resolved member only.
                    self.anon.note_divergence();
                }
                self.out.push_str("dtdefpT");
            } else {
                spelled = bn.is_type_dependent();
                self.out.push_str(if arrow { "pt" } else { "dt" });
                if !self.expression(b) {
                    return false;
                }
            }
        }
        if let Some(nns) = nns
            && !self.unresolved_prefix_in(nns, false, spelled)
        {
            return false;
        }
        if arity == 0
            && !arrow
            && nns.is_none()
            && args.is_none()
            && node.kind() == ExprKind::CXXDependentScopeMemberExpr
            && let Some(s) = name.as_ident()
            && let Some(origins) = base.and_then(|b| self.parameter_dot(b, name))
        {
            for origin in origins {
                self.anon.visit(origin);
            }
            self.source_name(ast.symbols().as_str(s));
            return true;
        }
        self.base_unresolved_name(name, args, arity)
    }

    /// clang `mangleUnresolvedName`'s <base-unresolved-name> and its
    /// optional template arguments: `<simple-id>`, `on <operator-name>`
    /// (an operator for `arity` operands, a conversion `cv <type>`, a
    /// literal operator `li <source-name>`) or `dn <destructor-name>`.
    fn base_unresolved_name(
        &mut self,
        name: DeclName,
        args: Option<ArgListId>,
        arity: usize,
    ) -> bool {
        let ast = self.ast;
        match ast.names.view(name) {
            DeclNameView::Identifier(s) => self.symbol(s),
            DeclNameView::Operator(op) => {
                self.out.push_str("on");
                self.out.push_str(super::operator_code(op, arity));
            }
            DeclNameView::Conversion(q) => {
                self.out.push_str("oncv");
                self.ty(q);
            }
            DeclNameView::LiteralOperator(s) => {
                self.out.push_str("onli");
                self.symbol(s);
            }
            DeclNameView::Destructor(t) => {
                self.out.push_str("dn");
                if self.unresolved_type_or_simple_id(QualType::unqual(t), false).is_none() {
                    return false;
                }
            }
            _ => return false,
        }
        if let Some(args) = args {
            self.template_args(args);
        }
        true
    }

    /// clang's `CXXFunctionalCastExprClass`, `CXXTemporaryObjectExprClass`
    /// and `CXXConstructExprClass`: `T(a)` is `cv <type> <expression>`,
    /// `T(a, b)` `cv <type> _ <expression>* E`, `T{a, b}` `tl <type>
    /// <braced-expression>* E`; an implicit construction is its operand.
    fn construct_expression(&mut self, expr: ExprId) -> bool {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        match node.kind() {
            // `T{y}` that is `y` itself (no `InitListExpr` between).
            ExprKind::CXXFunctionalCastExpr
                if let Some(element) = ast.exprs.elided_list_element(expr) =>
            {
                self.out.push_str("tl");
                self.ty(node.ty());
                if !self.expression(element) {
                    return false;
                }
                self.out.push('E');
                true
            }
            ExprKind::CXXFunctionalCastExpr => {
                let mut sub = self.skip_implicit(ast.exprs.operand(expr));
                if ast.exprs.get(sub).kind() == ExprKind::CXXConstructExpr
                    && !ast.exprs.construct_info(sub).list
                    && let Some(a) = ast.lists.iter::<ExprId>(ast.exprs.construct_args(sub)).next()
                {
                    sub = self.skip_implicit(a);
                }
                if ast.exprs.get(sub).kind() == ExprKind::CXXStdInitializerListExpr {
                    sub = self.skip_implicit(ast.exprs.operand(sub));
                }
                if ast.exprs.get(sub).kind() == ExprKind::InitListExpr {
                    self.out.push_str("tl");
                    self.ty(node.ty());
                    return self.braced_elements(sub);
                }
                self.out.push_str("cv");
                self.ty(node.ty());
                self.expression(sub)
            }
            ExprKind::CXXTemporaryObjectExpr => {
                let info = ast.exprs.construct_info(expr);
                let args: Vec<ExprId> =
                    ast.lists.iter::<ExprId>(ast.exprs.construct_args(expr)).collect();
                if info.list {
                    self.anon.note_braced_construction(ast, self.root_decl);
                }
                self.out.push_str(if info.list { "tl" } else { "cv" });
                self.ty(node.ty());
                let wrap = !info.list && args.len() != 1;
                if wrap {
                    self.out.push('_');
                }
                if info.std_init_list
                    && let Some(&a) = args.first()
                {
                    let mut il = self.skip_implicit(a);
                    if ast.exprs.get(il).kind() == ExprKind::CXXStdInitializerListExpr {
                        il = self.skip_implicit(ast.exprs.operand(il));
                    }
                    if ast.exprs.get(il).kind() != ExprKind::InitListExpr {
                        return false;
                    }
                    for e in self.written_inits(il) {
                        if !self.braced_element(e) {
                            return false;
                        }
                    }
                } else {
                    for a in args {
                        if !self.expression(a) {
                            return false;
                        }
                    }
                }
                if info.list || wrap {
                    self.out.push('E');
                }
                true
            }
            _ => {
                let info = ast.exprs.construct_info(expr);
                let args: Vec<ExprId> =
                    ast.lists.iter::<ExprId>(ast.exprs.construct_args(expr)).collect();
                if !info.list || info.std_init_list {
                    return args.first().is_some_and(|&a| self.expression(a));
                }
                self.out.push_str("il");
                for a in args {
                    if !self.expression(a) {
                        return false;
                    }
                }
                self.out.push('E');
                true
            }
        }
    }

    /// clang `IgnoreImplicit`: implicit casts, temporaries and cleanups.
    fn skip_implicit(&self, mut e: ExprId) -> ExprId {
        let ex = &self.ast.exprs;
        loop {
            e = match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => ex.operand(e),
                _ => return e,
            };
        }
    }

    /// `<braced-expression>* E` of braced list `list` (clang
    /// `mangleInitListElements`).
    fn braced_elements(&mut self, list: ExprId) -> bool {
        for e in self.written_inits(list) {
            if !self.braced_element(e) {
                return false;
            }
        }
        self.out.push('E');
        true
    }

    /// The elements of braced list `list` as written: clang mangles the
    /// syntactic form (`mangleInitListElements`), without the value- and
    /// default-member-initialized members the semantic form fills in
    /// (`A{}` is `tl1AE` whatever `A`'s members; WP-1214). A template's
    /// semantic designated list retains its written form, where each
    /// designator is still attached to its initializer (WP-4552).
    fn written_inits(&self, list: ExprId) -> Vec<ExprId> {
        let ex = &self.ast.exprs;
        let list = ex.syntactic_list(list).unwrap_or(list);
        self.ast
            .lists
            .iter::<ExprId>(ex.init_list_inits(list))
            .filter(|&e| {
                !matches!(
                    ex.get(e).kind(),
                    ExprKind::ImplicitValueInitExpr | ExprKind::CXXDefaultInitExpr
                )
            })
            .collect()
    }

    fn braced_element(&mut self, e: ExprId) -> bool {
        if self.ast.exprs.get(e).kind() == ExprKind::InitListExpr {
            self.init_list(e)
        } else {
            self.expression(e)
        }
    }

    /// `il <braced-expression>* E`: a braced-init-list's elements.
    fn init_list(&mut self, list: ExprId) -> bool {
        let ast = self.ast;
        self.out.push_str("il");
        for e in self.written_inits(list) {
            let ok = if ast.exprs.get(e).kind() == ExprKind::InitListExpr {
                self.init_list(e)
            } else {
                self.expression(e)
            };
            if !ok {
                return false;
            }
        }
        self.out.push('E');
        true
    }

    /// The qualifier of a dependent name as `g++` writes it: `sr <type>`,
    /// the type spelled and substituted as anywhere else in the name, its
    /// namespace included, and no closing `E`.
    fn gnu_qualifier(&mut self, nns: NnsId) -> bool {
        let ast = self.ast;
        match ast.types.nns_view(nns) {
            Nns::Type { ty, .. } => {
                self.out.push_str("sr");
                self.ty(ty);
                true
            }
            // `X<T>::Y::`: the member type of a dependent type.
            Nns::Identifier { prefix: Some(_), .. } => {
                self.out.push_str("sr");
                let key = Sub::Nns(ast.types.canonical_nns(nns));
                if !self.try_sub(key) {
                    self.out.push('N');
                    self.nns_prefix(nns);
                    self.out.push('E');
                }
                true
            }
            _ => false,
        }
    }

    /// clang `mangleUnresolvedPrefix`: `sr` levels of a dependent
    /// qualifier as written, closed by `E` unless the innermost level is
    /// an unresolved type (a template parameter or `decltype`).
    pub(super) fn unresolved_prefix(&mut self, nns: NnsId, recursive: bool) -> bool {
        self.unresolved_prefix_in(nns, recursive, false)
    }

    /// [`Self::unresolved_prefix`]; with `spelled`, a first level that
    /// names a type by a plain identifier is that identifier (the
    /// qualifier of a member access on a dependent object).
    fn unresolved_prefix_in(&mut self, nns: NnsId, recursive: bool, spelled: bool) -> bool {
        let ast = self.ast;
        if spelled && let Some(s) = ast.spelled_member_qualifier(nns) {
            self.out.push_str("sr");
            self.symbol(s);
            if !recursive {
                self.out.push('E');
            }
            return true;
        }
        let lead = |m: &mut Self, prefix: Option<NnsId>| {
            if let Some(p) = prefix {
                m.unresolved_prefix_in(p, true, spelled)
            } else {
                m.out.push_str("sr");
                true
            }
        };
        match ast.types.nns_view(nns) {
            Nns::Global => {
                self.out.push_str("gs");
                if recursive {
                    self.out.push_str("sr");
                }
                return true;
            }
            // A namespace alias keeps its own name, as clang's
            // `mangleUnresolvedPrefix` does: `na::P::` is `sr2na1PE`.
            Nns::Namespace { prefix, ns } | Nns::NamespaceAlias { prefix, alias: ns, .. } => {
                if !lead(self, prefix) {
                    return false;
                }
                let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(ns).name()) else {
                    return false;
                };
                self.declared_symbol(ns, s);
            }
            Nns::Type { prefix, ty, .. } => {
                if !lead(self, prefix) {
                    return false;
                }
                match self.unresolved_type_or_simple_id(ty, recursive) {
                    None => return false,
                    Some(true) => return true,
                    Some(false) => {}
                }
            }
            Nns::Identifier { prefix, name } => {
                if !lead(self, prefix) {
                    return false;
                }
                self.symbol(name);
            }
            Nns::Splice { .. } => return false,
        }
        if !recursive {
            self.out.push('E');
        }
        true
    }

    /// clang `mangleUnresolvedTypeOrSimpleId`: `Some(true)` after an
    /// unresolved type (no closing `E` follows), `Some(false)` after a
    /// simple id, `None` when unsupported.
    /// The template head of the template template parameter that `ty`,
    /// as written, specializes.
    fn written_ttp_params(&self, ty: QualType) -> Option<TemplateParamListId> {
        let ast = self.ast;
        let TypeView::TemplateSpecialization { name, .. } = ast.types.view(ty.ty()) else {
            return None;
        };
        let TemplateName::TemplateTemplateParm { decl, .. } = ast.types.template_name_view(name)
        else {
            return None;
        };
        ast.template_parm(decl).and_then(|x| x.params)
    }

    #[allow(clippy::too_many_lines, reason = "one arm per unresolved-type form")]
    fn unresolved_type_or_simple_id(&mut self, ty: QualType, recursive: bool) -> Option<bool> {
        let ast = self.ast;
        // An alias template specialization keeps its name as written
        // (clang mangles the qualifier's sugared type): `_And<T>::value`
        // is `sr4_AndIT_E5value`, not its expansion (WP-818).
        if let Some((t, args)) = self.written_alias(ty) {
            let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(t).name()) else {
                return None;
            };
            self.declared_symbol(t, s);
            self.template_args(args);
            return Some(false);
        }
        let q = ast.types.canonical(ty);
        // clang mangles a substituted template parameter (`T::m` in a
        // member of `C<P>`) as the type it became: an unresolved type
        // (`srS0_1m`), not the simple-id `1P` (WP-1029).
        let mut written = ty;
        while let TypeView::Elaborated { named, .. } = ast.types.view(written.ty()) {
            written = named;
        }
        // A typedef qualifier keeps its own name, as clang's
        // `case Type::Typedef` does: `P::Self::f` is `sr1P4SelfE1f`, not
        // the class it names (WP-1029). A using-declaration's type is its
        // target's.
        match ast.types.view(written.ty()) {
            TypeView::Typedef { decl, .. } => {
                let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(decl).name()) else {
                    return None;
                };
                self.declared_symbol(decl, s);
                return Some(false);
            }
            // A bare injected-class-name qualifier (`C::` inside `C<T>`,
            // as opposed to the written template-id `C<T>::`) is clang's
            // `case Type::InjectedClassName`: the bare class name without
            // template arguments (`sr1CE5value`, `sr1C2InE1Q`, WP-4303).
            // Likewise an injected-class-name written without template arguments
            // (`O::template In<int>::Q` inside `O<T>`) is a simple-id:
            // clang's `mangleUnresolvedTypeOrSimpleId` writes the bare
            // record name (`sr1O2InIiEE1Q`), not the specialization's
            // template arguments (`sr1OIT_E2InIiEE1Q`, WP-4385).
            TypeView::InjectedClassName { pattern, .. } => {
                let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(pattern).name())
                else {
                    return None;
                };
                self.declared_symbol(pattern, s);
                self.write_abi_tags(pattern);
                return Some(false);
            }
            TypeView::Using { .. } => {
                return self
                    .unresolved_type_or_simple_id(ast.types.desugar_once(written), recursive);
            }
            // A `decltype` or GNU `typeof` qualifier is an unresolved type
            // even when it is not dependent (clang's `unresolvedType`
            // group): the type it denotes, no closing `E`
            // (`decltype(ll)::operator()<T>` is `sr3$_0onclIT_E`).
            TypeView::Decltype { .. } | TypeView::TypeOf { .. } => {
                if recursive {
                    self.out.push('N');
                }
                self.ty(q);
                return Some(true);
            }
            _ => {}
        }
        let substituted =
            matches!(ast.types.view(written.ty()), TypeView::SubstTemplateTypeParm { .. });
        match ast.types.canonical_view(q) {
            _ if substituted => {
                if recursive {
                    self.out.push('N');
                }
                self.ty(q);
                Some(true)
            }
            TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::PackIndexing { .. }
            | TypeView::DependentDecltype(_) => {
                if recursive {
                    self.out.push('N');
                }
                self.ty(q);
                Some(true)
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                let n = ast.types.canonical_template_name(name);
                let t = match ast.types.template_name_view(n) {
                    TemplateName::Template(t) => t,
                    // A template template parameter's specialization is an
                    // unresolved type: `srT_IJ5is_ccIiEEE5value`.
                    // Its arguments are grouped as clang's converted list
                    // against the parameter's own template head.
                    TemplateName::TemplateTemplateParm { depth, index, .. }
                    | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                        if recursive {
                            self.out.push('N');
                        }
                        let key = Sub::Type(q);
                        if !self.try_sub(key) {
                            self.template_template_parm(depth, index);
                            let origin = ast.types.arg_origin(q.ty());
                            let params =
                                self.written_ttp_params(ty).or_else(|| self.ttp_head(depth, index));
                            self.grouped_args(params, origin.unwrap_or(args));
                            self.subs.push(key);
                        }
                        return Some(true);
                    }
                    _ => return None,
                };
                let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(t).name()) else {
                    return None;
                };
                self.declared_symbol(t, s);
                let origin = ast.types.arg_origin(q.ty());
                self.template_args(self.written_args(ty).or(origin).unwrap_or(args));
                Some(false)
            }
            TypeView::DependentTemplateSpecialization { name, args, .. } => {
                self.symbol(name);
                self.template_args(args);
                Some(false)
            }
            TypeView::Record(d) | TypeView::Enum(d) => {
                let DeclNameView::Identifier(s) = ast.names.view(ast.decls.get(d).name()) else {
                    return None;
                };
                self.declared_symbol(d, s);
                // A specialization written as a template-id keeps it:
                // `sr1BIiEE1f`. One the qualifier names without its
                // arguments (the current instantiation, `C::f` or
                // `C<X>::f` in a member of `C<int>`) is clang's
                // `Type::Record` case, the bare name `sr1CE1f` (WP-1169).
                if self.spec_of(d).is_some()
                    && let Some(args) = self.written_args(ty)
                {
                    self.template_args(args);
                }
                Some(false)
            }
            _ => None,
        }
    }
}

impl Mangler<'_, '_> {
    /// The arguments of the dependent class template specialization `ty`
    /// as its qualifier spells them: clang's `mangleUnresolvedTypeOrSimpleId`
    /// mangles the `TemplateSpecializationType` of the qualifier as
    /// written, so `R<T>::value` with `template <class, class = void>
    /// struct R` is `sr1RIT_EE5value`, without the defaulted `void` the
    /// canonical type carries ([temp.arg.general]/9; WP-783).
    fn written_args(&self, ty: QualType) -> Option<ArgListId> {
        let types = &self.ast.types;
        let mut q = ty;
        loop {
            if let TypeView::TemplateSpecialization { args, alias: false, .. } = types.view(q.ty())
            {
                return Some(args);
            }
            let n = types.desugar_once(q);
            if n == q {
                return None;
            }
            q = n;
        }
    }
}

impl Mangler<'_, '_> {
    /// The alias template and written arguments of qualifier type `ty`
    /// when its outermost template specialization, under elaboration,
    /// parentheses and typedefs, names an alias template.
    fn written_alias(&self, ty: QualType) -> Option<(DeclId, ArgListId)> {
        let types = &self.ast.types;
        let mut q = ty;
        loop {
            match types.view(q.ty()) {
                TypeView::TemplateSpecialization { name, args, alias: true, .. } => {
                    let n = types.canonical_template_name(name);
                    let TemplateName::Template(t) = types.template_name_view(n) else {
                        return None;
                    };
                    return Some((t, args));
                }
                TypeView::Elaborated { .. }
                | TypeView::Paren(_)
                | TypeView::Typedef { .. }
                | TypeView::Using { .. } => q = types.desugar_once(q),
                _ => return None,
            }
        }
    }

    // ---- dependent-base clang-compatible mangling (WP-4384) -------------

    /// Whether class `c` (or transitively any base of it) has a dependent base
    /// (clang `CXXRecordDecl::hasAnyDependentBases`).
    fn has_dependent_bases(&self, c: DeclId) -> bool {
        self.has_dependent_bases_in(c, 0)
    }

    fn has_dependent_bases_in(&self, c: DeclId, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        let Some(def) = self.ast.definition(c) else { return false };
        if !self.ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) {
            return false;
        }
        self.ast.decls.bases(def, &self.ast.lists).any(|b| {
            self.ast.types.is_dependent(b.ty)
                || self
                    .ast
                    .types
                    .as_record(b.ty)
                    .is_some_and(|r| self.has_dependent_bases_in(r, depth + 1))
        })
    }

    /// Whether `class` declares `name` directly (own member, direct using
    /// shadow, unscoped enum enumerator, anonymous-record member, or own
    /// injected-class-name) without searching base classes.
    fn has_direct_member(&self, class: DeclId, name: DeclName, tag_only: bool) -> bool {
        let Some(def) = self.ast.definition(class) else { return false };
        if self.ast.decls.get(def).name() == name {
            return true;
        }
        let mut it = self.ast.lookup_local(def, name).iter_ordinary();
        if tag_only {
            it.any(|d| {
                kiln_ast::lookup::is_tag_kind(self.ast.decls.get(self.ast.strip_shadow(d)).kind())
            })
        } else {
            it.next().is_some()
        }
    }

    /// The `CXXRecord` declaration named by qualifier type `ty` (unwrapping
    /// `Elaborated`/`Paren`/`Typedef`/`Using` sugar and mapping current
    /// instantiations to their pattern or partial-specialization record).
    fn nns_record_decl(&self, mut ty: QualType) -> Option<DeclId> {
        let ast = self.ast;
        for _ in 0..16 {
            match ast.types.view(ty.ty()) {
                TypeView::Elaborated { named, .. }
                | TypeView::Paren(named)
                | TypeView::Typedef { underlying: named, .. }
                | TypeView::Using { underlying: named, .. } => ty = named,
                TypeView::InjectedClassName { pattern, .. } => return Some(pattern),
                TypeView::Record(r) => return Some(r),
                _ => break,
            }
        }
        if let Some(entry) = self.matching_class_scope(ty) {
            return if entry.partial_args.is_some() {
                Some(entry.key)
            } else {
                ast.template_info(entry.key).and_then(|i| i.pattern)
            };
        }
        if let TypeView::TemplateSpecialization { name, args, .. } = ast.types.canonical_view(ty)
            && let TemplateName::Template(t) =
                ast.types.template_name_view(ast.types.canonical_template_name(name))
        {
            let t = ast.first(t);
            // A namespace-scope friend is lexically inside the partial
            // specialization even when its mangled parent is the namespace.
            let canonical_args = ast.types.canonical_args(args);
            if let Some(partial) = self.enclosing_records.iter().copied().find(|&r| {
                ast.partial_spec_info(r).is_some_and(|(_, p)| {
                    ast.first(p.template) == t && p.canonical == canonical_args
                })
            }) {
                return Some(partial);
            }
            let info = ast.template_info(t)?;
            let params: Vec<DeclId> =
                ast.lists.iter::<DeclId>(ast.templates.param_list(info.params).params).collect();
            let arg_slice = ast.types.args(args);
            if params.len() == arg_slice.len()
                && params.iter().zip(arg_slice).all(|(&p, a)| self.is_own_param_arg(p, a.view()))
            {
                return info.pattern;
            }
        }
        None
    }

    /// The written identifier (and optional template arguments) of a nested-name
    /// component following a dependent-base class.
    fn nns_step(&self, nns: NnsId) -> Option<DepBaseStep> {
        let ast = self.ast;
        match ast.types.nns_view(nns) {
            Nns::Identifier { name, .. } => Some(DepBaseStep::Ident(name)),
            Nns::Type { mut ty, .. } => {
                for _ in 0..8 {
                    match ast.types.view(ty.ty()) {
                        TypeView::Elaborated { nns: None, named, .. } | TypeView::Paren(named) => {
                            ty = named;
                        }
                        _ => break,
                    }
                }
                match ast.types.view(ty.ty()) {
                    TypeView::Record(d)
                    | TypeView::Enum(d)
                    | TypeView::Typedef { decl: d, .. }
                    | TypeView::InjectedClassName { pattern: d, .. } => {
                        ast.decls.get(d).name().as_ident().map(DepBaseStep::Ident)
                    }
                    TypeView::Using { shadow, .. } => {
                        ast.decls.get(shadow).name().as_ident().map(DepBaseStep::Ident)
                    }
                    TypeView::TemplateSpecialization { name, args, .. } => {
                        let d = self.template_name_decl(name)?;
                        let sym = ast.decls.get(d).name().as_ident()?;
                        Some(DepBaseStep::TemplateSpec(sym, args))
                    }
                    TypeView::DependentName { name, .. } => Some(DepBaseStep::Ident(name)),
                    TypeView::DependentTemplateSpecialization { name, args, .. } => {
                        Some(DepBaseStep::TemplateSpec(name, args))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The template declaration named by `name` (unwrapping `Qualified`).
    fn template_name_decl(&self, name: TemplateNameId) -> Option<DeclId> {
        let ast = self.ast;
        let canon = ast.types.canonical_template_name(name);
        match ast.types.template_name_view(canon) {
            TemplateName::Template(t) => Some(t),
            _ => match ast.types.template_name_view(name) {
                TemplateName::Template(t) => Some(t),
                TemplateName::Qualified { underlying, .. }
                | TemplateName::Using { underlying, .. } => self.template_name_decl(underlying),
                _ => None,
            },
        }
    }

    /// Whether qualified name `nns::final_name` traverses a class with a
    /// dependent base into a member inherited from a non-dependent base
    /// (standard lookup resolves it under `[temp.dep.type]/5.4`, whereas clang
    /// keeps it dependent via `CXXRecordDecl::hasAnyDependentBases`).
    /// Returns `(base_nns, mid_steps)` split at the first such class.
    fn dep_base_inherited_nns(
        &self,
        nns: NnsId,
        final_name: DeclName,
        tag_only: bool,
    ) -> Option<(NnsId, Vec<DepBaseStep>)> {
        let ast = self.ast;
        let mut chain = Vec::new();
        let mut cur = Some(nns);
        while let Some(id) = cur {
            chain.push(id);
            cur = match ast.types.nns_view(id) {
                Nns::Type { prefix, .. }
                | Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. }
                | Nns::Identifier { prefix, .. } => prefix,
                Nns::Global | Nns::Splice { .. } => None,
            };
        }
        chain.reverse();
        for (i, &step_nns) in chain.iter().enumerate() {
            let Nns::Type { ty, .. } = ast.types.nns_view(step_nns) else { continue };
            let Some(class) = self.nns_record_decl(ty) else { continue };
            if !self.has_dependent_bases(class) {
                continue;
            }
            if i + 1 < chain.len() {
                let next_step = self.nns_step(chain[i + 1])?;
                if !self.has_direct_member(class, DeclName::ident(next_step.name()), false) {
                    let mut mid = Vec::with_capacity(chain.len() - i - 1);
                    mid.push(next_step);
                    for &rest in &chain[i + 2..] {
                        mid.push(self.nns_step(rest)?);
                    }
                    return Some((step_nns, mid));
                }
            } else if !self.has_direct_member(class, final_name, tag_only) {
                return Some((step_nns, Vec::new()));
            }
        }
        None
    }

    /// If `q` is an `Elaborated` type whose qualifier traverses a class with a
    /// dependent base into an inherited type or alias template (`typename D::NT`,
    /// `typename D::template NTA<int>`, `typename D::Nested::NT2`), returns its
    /// split dependent-name components.
    fn dep_base_elaborated(&self, q: QualType) -> Option<DepBaseElaborated> {
        let ast = self.ast;
        let TypeView::Elaborated { keyword, nns: Some(nns), mut named } = ast.types.view(q.ty())
        else {
            return None;
        };
        let tag_only = matches!(
            keyword,
            TagKeyword::Struct
                | TagKeyword::Class
                | TagKeyword::Union
                | TagKeyword::Enum
                | TagKeyword::Interface
        );
        for _ in 0..8 {
            match ast.types.view(named.ty()) {
                TypeView::Elaborated { nns: None, named: inner, .. } | TypeView::Paren(inner) => {
                    named = inner;
                }
                _ => break,
            }
        }
        let (member, targs) = match ast.types.view(named.ty()) {
            TypeView::Typedef { decl, .. } | TypeView::Record(decl) | TypeView::Enum(decl) => {
                (ast.decls.get(decl).name().as_ident()?, None)
            }
            TypeView::Using { shadow, .. } => (ast.decls.get(shadow).name().as_ident()?, None),
            TypeView::TemplateSpecialization { name, args, .. } => {
                let d = self.template_name_decl(name)?;
                (ast.decls.get(d).name().as_ident()?, Some(args))
            }
            _ => return None,
        };
        let (base_nns, mid) =
            self.dep_base_inherited_nns(nns, DeclName::ident(member), tag_only)?;
        Some((keyword, base_nns, mid, member, targs))
    }

    /// Whether `q` is or contains a dependent-base-inherited `Elaborated` type.
    pub(super) fn has_dep_base_type(&self, q: QualType) -> bool {
        self.has_dep_base_type_in(q, 0)
    }

    fn has_dep_base_type_in(&self, q: QualType, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let ast = self.ast;
        if !ast.types.flags(q.ty()).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return false;
        }
        if self.dep_base_elaborated(q).is_some() {
            return true;
        }
        match ast.types.view(q.ty()) {
            TypeView::Typedef { .. }
            | TypeView::Using { .. }
            | TypeView::Elaborated { .. }
            | TypeView::Paren(_)
            | TypeView::SubstTemplateTypeParm { .. }
            | TypeView::Decayed { .. }
            | TypeView::TemplateSpecialization { alias: true, .. } => {
                let next = ast.types.desugar_once(q);
                next != q && self.has_dep_base_type_in(next, depth + 1)
            }
            TypeView::TemplateSpecialization { args, alias: false, .. } => {
                self.args_have_dep_base_type(args, depth + 1)
            }
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::Complex(p)
            | TypeView::Atomic(p)
            | TypeView::PackExpansion { pattern: p, .. }
            | TypeView::ExtQual { base: p, .. }
            | TypeView::DependentAddrSpace { pointee: p, .. }
            | TypeView::UnaryTransform { base: p, .. } => self.has_dep_base_type_in(p, depth + 1),
            TypeView::ConstantArray(a) => self.has_dep_base_type_in(a.elem, depth + 1),
            TypeView::IncompleteArray(e)
            | TypeView::VariableArray { elem: e, .. }
            | TypeView::DependentSizedArray { elem: e, .. }
            | TypeView::Vector { elem: e, .. }
            | TypeView::DependentVector { elem: e, .. } => self.has_dep_base_type_in(e, depth + 1),
            TypeView::MemberPointer { pointee, class } => {
                self.has_dep_base_type_in(pointee, depth + 1)
                    || self.has_dep_base_type_in(QualType::unqual(class), depth + 1)
            }
            TypeView::Function(p) => {
                self.has_dep_base_type_in(p.ret(), depth + 1)
                    || ast.types.params(&p).iter().any(|&t| self.has_dep_base_type_in(t, depth + 1))
            }
            TypeView::PackIndexing { pattern, selected, .. } => {
                self.has_dep_base_type_in(selected.unwrap_or(pattern), depth + 1)
            }
            _ => false,
        }
    }

    fn args_have_dep_base_type(&self, list: ArgListId, depth: u32) -> bool {
        self.ast.types.args(list).iter().any(|a| match a.view() {
            ArgView::Type(t) => self.has_dep_base_type_in(t, depth),
            ArgView::Pack(p) => self.args_have_dep_base_type(p, depth),
            _ => false,
        })
    }

    /// Interns `sub` in [`Mangler::dep_base_subs`] and returns its [`Sub`].
    fn intern_dep_base_sub(&mut self, sub: DepBaseSub) -> Sub {
        if let Some(i) = self.dep_base_subs.iter().position(|x| x == &sub) {
            return Sub::DepBase(i as u32);
        }
        let id = self.dep_base_subs.len() as u32;
        self.dep_base_subs.push(sub);
        Sub::DepBase(id)
    }

    /// Canonical key for a type `q` containing (or equal to) a dependent-base
    /// inherited type, so `typename D::NT`, `typename D<T>::NT`, and
    /// `typename AliasD::NT` share substitution candidates.
    fn dep_base_type_key(&self, mut q: QualType) -> DepBaseTypeKey {
        let ast = self.ast;
        if !self.has_dep_base_type(q) {
            return DepBaseTypeKey::Plain(ast.types.canonical(q));
        }
        for _ in 0..32 {
            let quals = ast.types.effective_quals(q);
            let is_array = matches!(
                ast.types.canonical_view(q),
                TypeView::ConstantArray(_)
                    | TypeView::IncompleteArray(_)
                    | TypeView::VariableArray { .. }
                    | TypeView::DependentSizedArray { .. }
            );
            if !quals.is_empty() && !is_array {
                return DepBaseTypeKey::Qualified(
                    quals.bits(),
                    Box::new(self.dep_base_type_key(q.without_quals())),
                );
            }
            if let Some((_, base_nns, mid, name, targs)) = self.dep_base_elaborated(q) {
                let canon_base = ast.types.canonical_nns(base_nns);
                return match targs {
                    None => DepBaseTypeKey::DepName(canon_base, mid, name),
                    Some(args) => DepBaseTypeKey::DepTemplateSpec(
                        canon_base,
                        mid,
                        name,
                        self.dep_base_args_key(args),
                    ),
                };
            }
            match ast.types.view(q.ty()) {
                TypeView::Typedef { .. }
                | TypeView::Using { .. }
                | TypeView::Elaborated { .. }
                | TypeView::Paren(_)
                | TypeView::SubstTemplateTypeParm { .. }
                | TypeView::Decayed { .. }
                | TypeView::TemplateSpecialization { alias: true, .. } => {
                    let next = ast.types.desugar_once(q);
                    if next == q {
                        break;
                    }
                    q = next;
                }
                _ => break,
            }
        }
        match ast.types.view(q.ty()) {
            TypeView::Pointer(p) => DepBaseTypeKey::Pointer(Box::new(self.dep_base_type_key(p))),
            TypeView::LValueRef(p) => {
                DepBaseTypeKey::LValueRef(Box::new(self.dep_base_type_key(p)))
            }
            TypeView::RValueRef(p) => {
                DepBaseTypeKey::RValueRef(Box::new(self.dep_base_type_key(p)))
            }
            TypeView::Complex(p) => DepBaseTypeKey::Complex(Box::new(self.dep_base_type_key(p))),
            TypeView::Atomic(p) => DepBaseTypeKey::Atomic(Box::new(self.dep_base_type_key(p))),
            TypeView::PackExpansion { pattern, .. } => {
                DepBaseTypeKey::PackExpansion(Box::new(self.dep_base_type_key(pattern)))
            }
            TypeView::ConstantArray(a) => {
                DepBaseTypeKey::ConstantArray(Box::new(self.dep_base_type_key(a.elem)), a.size)
            }
            TypeView::IncompleteArray(e) => {
                DepBaseTypeKey::IncompleteArray(Box::new(self.dep_base_type_key(e)))
            }
            TypeView::MemberPointer { pointee, class } => DepBaseTypeKey::MemberPointer(
                Box::new(self.dep_base_type_key(pointee)),
                Box::new(self.dep_base_type_key(QualType::unqual(class))),
            ),
            TypeView::Function(p) => {
                let params =
                    ast.types.params(&p).iter().map(|&t| self.dep_base_type_key(t)).collect();
                DepBaseTypeKey::Function(
                    Box::new(self.dep_base_type_key(p.ret())),
                    params,
                    p.variadic(),
                    p.info().this_quals().bits(),
                    p.info().ref_qual() as u8,
                )
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                DepBaseTypeKey::TemplateSpec(
                    ast.types.canonical_template_name(name),
                    self.dep_base_args_key(args),
                )
            }
            _ => DepBaseTypeKey::Opaque(q),
        }
    }

    fn dep_base_args_key(&self, list: ArgListId) -> Vec<DepBaseArgKey> {
        self.ast
            .types
            .args(list)
            .iter()
            .map(|&a| match a.view() {
                ArgView::Type(t) => DepBaseArgKey::Type(self.dep_base_type_key(t)),
                ArgView::Pack(p) => DepBaseArgKey::Pack(self.dep_base_args_key(p)),
                _ => DepBaseArgKey::Raw(a),
            })
            .collect()
    }

    /// Mangles `q` (which is or contains a dependent-base-inherited
    /// `Elaborated` type) with clang's dependent-name encoding and
    /// substitutions.
    pub(super) fn dep_base_ty(&mut self, mut q: QualType) {
        self.anon.unresolved();
        let ast = self.ast;
        for _ in 0..32 {
            let quals = ast.types.effective_quals(q);
            let is_array = matches!(
                ast.types.canonical_view(q),
                TypeView::ConstantArray(_)
                    | TypeView::IncompleteArray(_)
                    | TypeView::VariableArray { .. }
                    | TypeView::DependentSizedArray { .. }
            );
            if !quals.is_empty() && !is_array {
                let key = self.intern_dep_base_sub(DepBaseSub::Type(self.dep_base_type_key(q)));
                if self.try_sub(key) {
                    return;
                }
                self.write_cv(quals);
                self.dep_base_ty(q.without_quals());
                self.subs.push(key);
                return;
            }
            if let Some((keyword, base_nns, mid, name, targs)) = self.dep_base_elaborated(q) {
                let key = self.intern_dep_base_sub(DepBaseSub::Type(self.dep_base_type_key(q)));
                if self.try_sub(key) {
                    return;
                }
                match targs {
                    None => {
                        match keyword {
                            TagKeyword::Struct | TagKeyword::Class | TagKeyword::Interface => {
                                self.out.push_str("Ts");
                            }
                            TagKeyword::Union => self.out.push_str("Tu"),
                            TagKeyword::Enum => self.out.push_str("Te"),
                            _ => {}
                        }
                        self.out.push('N');
                        self.dep_base_nns_prefix(base_nns, &mid);
                        self.symbol(name);
                        self.out.push('E');
                    }
                    Some(args) => {
                        self.out.push('N');
                        self.dep_base_template_prefix(base_nns, &mid, name);
                        self.template_args(args);
                        self.out.push('E');
                    }
                }
                self.subs.push(key);
                return;
            }
            match ast.types.view(q.ty()) {
                TypeView::Typedef { .. }
                | TypeView::Using { .. }
                | TypeView::Elaborated { .. }
                | TypeView::Paren(_)
                | TypeView::SubstTemplateTypeParm { .. }
                | TypeView::Decayed { .. }
                | TypeView::TemplateSpecialization { alias: true, .. } => {
                    let next = ast.types.desugar_once(q);
                    if next == q {
                        break;
                    }
                    q = next;
                }
                _ => break,
            }
        }
        if let TypeView::ExtQual { base, word } = ast.types.view(q.ty()) {
            let key = self.intern_dep_base_sub(DepBaseSub::Type(self.dep_base_type_key(q)));
            if self.try_sub(key) {
                return;
            }
            let quals = ast.types.effective_quals(q);
            let name = kiln_ast::types::AddrSpace(word).mangled();
            if !name.is_empty() {
                self.out.push('U');
                self.source_name(&name);
            }
            self.write_cv(quals);
            self.ty(base.without_quals());
            self.subs.push(key);
            return;
        }
        if let TypeView::DependentAddrSpace { pointee, space } = ast.types.view(q.ty()) {
            self.dependent_addr_space(q, pointee, space);
            return;
        }
        let key = self.intern_dep_base_sub(DepBaseSub::Type(self.dep_base_type_key(q)));
        if self.try_sub(key) {
            return;
        }
        self.compound(q, ast.types.view(q.ty()));
        self.subs.push(key);
    }

    /// `<prefix>` for a dependent-base-inherited NNS (`D<T>::` followed by
    /// intermediate steps `mid`), emitting `Sub::DepBase(Nns)` candidates for
    /// intermediate identifier steps.
    fn dep_base_nns_prefix(&mut self, base_nns: NnsId, mid: &[DepBaseStep]) {
        if mid.is_empty() {
            self.nns_prefix(base_nns);
            return;
        }
        let canon_base = self.ast.types.canonical_nns(base_nns);
        let key = self.intern_dep_base_sub(DepBaseSub::Nns(canon_base, mid.to_vec()));
        if self.try_sub(key) {
            return;
        }
        let Some(last) = mid.last() else { return };
        match last {
            DepBaseStep::Ident(sym) => {
                self.dep_base_nns_prefix(base_nns, &mid[..mid.len() - 1]);
                self.symbol(*sym);
            }
            DepBaseStep::TemplateSpec(sym, args) => {
                self.dep_base_template_prefix(base_nns, &mid[..mid.len() - 1], *sym);
                self.template_args(*args);
            }
        }
        self.subs.push(key);
    }

    /// `<prefix> <source-name>` for a dependent-base-inherited template name
    /// (`D<T>::template NTA`), sharing `Sub::DepTemplate` when `mid` is empty.
    fn dep_base_template_prefix(&mut self, base_nns: NnsId, mid: &[DepBaseStep], name: Symbol) {
        let canon_base = self.ast.types.canonical_nns(base_nns);
        let key = if mid.is_empty() {
            Sub::DepTemplate(canon_base, name)
        } else {
            self.intern_dep_base_sub(DepBaseSub::DepTemplate(canon_base, mid.to_vec(), name))
        };
        if self.try_sub(key) {
            return;
        }
        self.dep_base_nns_prefix(base_nns, mid);
        self.symbol(name);
        self.subs.push(key);
    }
}

/// <operator-name> of a binary operator in an expression.
pub(super) const fn binary_code(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::PtrMemD => "ds",
        BinaryOp::PtrMemI => "pm",
        BinaryOp::Mul => "ml",
        BinaryOp::Div => "dv",
        BinaryOp::Rem => "rm",
        BinaryOp::Add => "pl",
        BinaryOp::Sub => "mi",
        BinaryOp::Shl => "ls",
        BinaryOp::Shr => "rs",
        BinaryOp::Cmp => "ss",
        BinaryOp::LT => "lt",
        BinaryOp::GT => "gt",
        BinaryOp::LE => "le",
        BinaryOp::GE => "ge",
        BinaryOp::EQ => "eq",
        BinaryOp::NE => "ne",
        BinaryOp::And => "an",
        BinaryOp::Xor => "eo",
        BinaryOp::Or => "or",
        BinaryOp::LAnd => "aa",
        BinaryOp::LOr => "oo",
        BinaryOp::Comma => "cm",
        BinaryOp::Assign => "aS",
        BinaryOp::MulAssign => "mL",
        BinaryOp::DivAssign => "dV",
        BinaryOp::RemAssign => "rM",
        BinaryOp::AddAssign => "pL",
        BinaryOp::SubAssign => "mI",
        BinaryOp::ShlAssign => "lS",
        BinaryOp::ShrAssign => "rS",
        BinaryOp::AndAssign => "aN",
        BinaryOp::XorAssign => "eO",
        BinaryOp::OrAssign => "oR",
    }
}
