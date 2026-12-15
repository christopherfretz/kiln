//! The operands of a concept definition's constraint-expression, for the
//! walk that makes the definition the holder of its non-dependent reads
//! (spec/ast.md §18.14.11 "Concept bits", WP-5125, WP-5157).
//!
//! [`Sema::constraint_operands`] is a closed visitor: one arm per
//! [`ExprKind`], [`DeclKind`], [`TypeView`], [`ArgView`], [`Nns`] and
//! [`TemplateName`] variant, with no catch-all, so a new kind does not
//! compile until it is listed. It hands back every expression written in a
//! node: its sub-expressions, and the expressions written in its types,
//! names, explicit template arguments, nested-name-specifiers, requirements,
//! lambda declarator (a parameter's default argument, the parameter types,
//! the return type, the exception specification, the trailing
//! requires-clause and an explicit template head), and local declarations
//! (variables, structured bindings, functions, local classes and their
//! members, local enumerations and enumerators, aliases, `static_assert`,
//! `using`-declarations, `using`-directives, namespace aliases, attributes
//! and annotations), plus the statements of a lambda's, local member
//! function's or statement-expression's body. A part it cannot enumerate
//! (a canonical profile standing for an expression, an exception
//! specification not parsed or instantiated yet, a kind no constraint can
//! hold) makes it return `false`, and the caller charges the definition
//! (fail closed).

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{
    CtorInitKind, DeclFlags, DeclKind, Defaulted, FieldData, FriendTarget, ParamData,
    VarPlaceholder,
};
use kiln_ast::expr::{ExprKind, GenericControl, OffsetofComponent, OffsetofStep, TypeidOperand};
use kiln_ast::reflect::Reflectee;
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeOfOperand, TypeView,
};
use kiln_ast::{
    AnnId, ArgListId, AttrId, DeclId, ExprId, ListId, NnsId, QualType, StmtId, TemplateNameId,
    TypeId,
};
use kiln_source::fx::FxHashSet;

use crate::Sema;

/// How deep [`Sema::type_operands`] or [`Sema::local_decl_operands`]
/// descends before it fails closed (a written type or local class nesting
/// is never this deep).
const MAX_TYPE_DEPTH: u32 = 128;

/// Outputs accumulated by [`Sema::constraint_operands`] and
/// [`Sema::stmt_decl_operands`] for one constraint walk
/// ([`Sema::hold_constraint_expr`]).
#[derive(Default)]
pub(crate) struct ConceptWalkOut {
    /// Expressions written in types, names, requirements, declarators and
    /// local declarations: new roots for the walk.
    pub(crate) held: Vec<ExprId>,
    /// Statements of lambda bodies, statement-expressions and local-class
    /// member function bodies.
    pub(crate) stmts: Vec<StmtId>,
    /// Parameters and fields declared inside the walked constraint (used to
    /// verify that dependent `CXXDefaultArgExpr` / `CXXDefaultInitExpr`
    /// operands belong to this constraint rather than an external template).
    pub(crate) seen_locals: FxHashSet<DeclId>,
    /// Dependent `CXXDefaultArgExpr` parameters and `CXXDefaultInitExpr`
    /// fields encountered during the walk, checked against `seen_locals` at
    /// the walk's end.
    pub(crate) dep_defaults: Vec<DeclId>,
    /// Declarations named, redeclared, or carrying unobserved part-read bits
    /// (such as `ParmVar` default arguments, `Typedef`/`TypeAlias` names in
    /// type operands, `Enum`s, `Using` targets, prior `Function`/`Var`
    /// redeclarations) probed against `extent_miss` by the caller.
    pub(crate) probed: Vec<DeclId>,
    /// Local `CXXRecord` declarations probed via `probe_member_extent`.
    pub(crate) probed_records: Vec<DeclId>,
    /// Local functions and lambda call operators probed for `exc_spec_miss`
    /// and `body_miss` part-read bits.
    pub(crate) probed_fns: Vec<DeclId>,
}

impl Sema<'_, '_> {
    /// The operands of node `e` of a concept's constraint-expression
    /// (spec/ast.md §18.14.11 "Concept bits"): its sub-expressions go to
    /// `kids`, the expressions written in its types, names, requirements
    /// and lambda declarator go to `out.held`, and the statements of a body
    /// it holds go to `out.stmts`. `dependent` is whether `e` is walked as
    /// a dependent node: a non-dependent one was already accounted by the
    /// constant-evaluation root walk, which does not enter types, so only
    /// the expressions written in its types and names are new roots.
    /// `false` when a part cannot be enumerated: the caller charges.
    #[allow(clippy::too_many_lines, reason = "one arm per ExprKind, no catch-all")]
    pub(crate) fn constraint_operands(
        &self,
        e: ExprId,
        dependent: bool,
        kids: &mut Vec<ExprId>,
        out: &mut ConceptWalkOut,
    ) -> bool {
        let ast = &self.ast;
        let ex = &ast.exprs;
        let x = ex.get(e);
        let k = x.kind();
        // The sub-expressions `ExprArena::children` lists for `e`; each arm
        // below that uses it names the slots it covers for that kind.
        let children = |kids: &mut Vec<ExprId>| ex.children_into(e, &ast.lists, kids);
        let written_ty = self.ast.exprs.cast_written_type(e);
        let mut ok = true;
        match k {
            // No operand: a literal, `this`, a source location, a
            // substituted pack, and the implicit forms with nothing written.
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::EmbedExpr
            | ExprKind::GNUNullExpr
            | ExprKind::CXXThisExpr
            | ExprKind::SourceLocExpr
            | ExprKind::SubstNonTypeTemplateParmPackExpr
            | ExprKind::FunctionParmPackExpr
            | ExprKind::ImplicitValueInitExpr
            | ExprKind::NoInitExpr
            | ExprKind::ArrayInitIndexExpr
            | ExprKind::AddrLabelExpr
            | ExprKind::CXXInheritedCtorInitExpr
            // A name: its qualifier and explicit template arguments (the
            // generic slots below). An overload set's name reads nothing by
            // itself: the call's resolution is the satisfaction key's.
            | ExprKind::DeclRefExpr
            | ExprKind::UnresolvedLookupExpr
            | ExprKind::DependentScopeDeclRefExpr
            // The pack and its partial substitution (the generic slots).
            | ExprKind::SizeOfPackExpr
            // Its arguments as written (the generic slots).
            | ExprKind::ConceptSpecializationExpr => {}
            // The object expression; the destructor's written type.
            ExprKind::MemberExpr => {
                children(kids);
                if let Some(t) = ex.dtor_written_type(e) {
                    ok &= self.type_operands(t, out, 0);
                }
            }
            // The object expression (`a`).
            ExprKind::CXXDependentScopeMemberExpr
            // The one operand (`a`) of each.
            | ExprKind::SubstNonTypeTemplateParmExpr
            | ExprKind::PredefinedExpr
            | ExprKind::ImaginaryLiteral
            | ExprKind::UnaryOperator
            | ExprKind::ParenExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::CXXThrowExpr
            | ExprKind::CXXNoexceptExpr
            | ExprKind::ExpressionTraitExpr
            | ExprKind::CXXDeleteExpr
            | ExprKind::PackExpansionExpr
            | ExprKind::IntegerPackExpr
            | ExprKind::DependentCoawaitExpr
            // Two or more operands, all sub-expressions: both sides, the
            // condition and arms, the callee and arguments, a list's
            // elements and filler, a designator's indices and initializer,
            // the fold's operands, the coroutine parts, the recovery's
            // operands.
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXOperatorCallExpr
            | ExprKind::ParenListExpr
            | ExprKind::DesignatedInitExpr
            | ExprKind::CXXConstructExpr
            | ExprKind::CXXParenListInitExpr
            | ExprKind::ArrayInitLoopExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::CXXFoldExpr
            | ExprKind::CoawaitExpr
            | ExprKind::CoyieldExpr
            | ExprKind::ChooseExpr
            | ExprKind::AtomicExpr
            | ExprKind::ShuffleVectorExpr
            | ExprKind::PseudoObjectExpr
            | ExprKind::RecoveryExpr
            // An implicit conversion's operand (nothing written).
            | ExprKind::ImplicitCastExpr
            // The operand (and its template arguments, generic slots).
            | ExprKind::CXXSpliceExpr => children(kids),
            // Never built (an overloaded member access is a `MemberExpr` of
            // overload type): nothing to enumerate it by.
            ExprKind::UnresolvedMemberExpr => ok = false,
            // The written operator form's operands, and the rewritten form.
            ExprKind::CXXRewrittenBinaryOperator => {
                children(kids);
                let (_, written) = ex.rewritten_written(e);
                kids.extend(ast.lists.iter::<ExprId>(written));
            }
            // The elements; the syntactic form of a semantic list.
            ExprKind::InitListExpr => {
                children(kids);
                kids.extend(ex.syntactic_list(e));
            }
            // A bound value's source (its binder lists it too).
            ExprKind::OpaqueValueExpr => kids.extend(ex.opaque_source(e)),
            // The operand and the written type of each written cast.
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr
            | ExprKind::BuiltinBitCastExpr
            | ExprKind::VAArgExpr
            | ExprKind::ConvertVectorExpr
            | ExprKind::CompoundLiteralExpr => {
                children(kids);
                let t = if k == ExprKind::CompoundLiteralExpr {
                    ex.compound_literal_written_type(e)
                } else {
                    written_ty.unwrap_or(x.ty())
                };
                ok &= self.type_operands(t, out, 0);
            }
            // The arguments and the written type of `T(args)`, `T()`.
            ExprKind::CXXTemporaryObjectExpr | ExprKind::CXXScalarValueInitExpr => {
                children(kids);
                ok &= self.type_operands(written_ty.unwrap_or(x.ty()), out, 0);
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                children(kids);
                ok &= self.type_operands(ex.unresolved_construct_type(e), out, 0);
            }
            // The bound, initializer and placement arguments; the
            // allocated type as written.
            ExprKind::CXXNewExpr => {
                children(kids);
                ok &= self.type_operands(ex.new_extra(e).allocated_ty, out, 0);
            }
            // The object expression; the destroyed and qualifying types.
            ExprKind::CXXPseudoDestructorExpr => {
                children(kids);
                let (_, _, dty) = ex.pseudo_destructor(e);
                ok &= self.type_operands(dty, out, 0);
                if let Some(&(first, _)) = ast.templates.pseudo_dtor_first.get(e) {
                    ok &= self.type_operands(first, out, 0);
                }
            }
            // An expression operand, or a type operand.
            ExprKind::CXXTypeidExpr => match ex.typeid_operand(e) {
                TypeidOperand::Expr(_) => children(kids),
                TypeidOperand::Type(t) => ok &= self.type_operands(t, out, 0),
            },
            ExprKind::UnaryExprOrTypeTraitExpr => match ex.trait_type_arg(e) {
                Some(t) => ok &= self.type_operands(t, out, 0),
                None => children(kids),
            },
            ExprKind::TypeTraitExpr => {
                for t in ast.lists.iter::<QualType>(ex.type_trait_args(e)) {
                    ok &= self.type_operands(t, out, 0);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                ok &= self.type_operands(ex.array_trait_type(e), out, 0);
                out.held.extend(ex.array_trait(e).dim);
            }
            // The index operands; the designator's type and indices.
            ExprKind::OffsetOfExpr => {
                children(kids);
                if let Some((t, _)) = ex.offsetof_designator(e) {
                    ok &= self.type_operands(t, out, 0);
                }
                if let Some((t, comps)) = ex.cold.offsetof_pattern.get(e) {
                    ok &= self.type_operands(*t, out, 0);
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            out.held.push(index);
                        }
                    }
                }
                for s in ex.offsetof_layout(e).unwrap_or_default() {
                    if let OffsetofStep::Index { index, .. } = *s {
                        out.held.push(index);
                    }
                }
            }
            // The pack and the index.
            ExprKind::PackIndexingExpr => {
                kids.extend(ExprId::try_new(x.a()));
                kids.extend(ExprId::try_new(x.b()));
            }
            // The local parameters' types and every requirement: a simple
            // or nested requirement's expression, a type requirement's
            // type, a compound requirement's expression and the
            // immediately-declared constraint of its type-constraint.
            ExprKind::RequiresExpr => {
                let Some(req) = ast.requires_of(e) else { return false };
                for p in ast.lists.iter::<DeclId>(req.params) {
                    ok &= self.local_decl_operands(p, out, 0, false);
                }
                for r in ast.templates.requirements(req) {
                    match *r {
                        Requirement::Simple(c) | Requirement::Nested(c) => out.held.push(c),
                        Requirement::Type(t, _) => ok &= self.type_operands(t, out, 0),
                        Requirement::Compound { expr, constraint, .. } => {
                            out.held.push(expr);
                            out.held.extend(constraint);
                        }
                    }
                }
            }
            ExprKind::LambdaExpr => ok &= self.lambda_operands(e, kids, out),
            ExprKind::StmtExpr => out.stmts.push(ex.stmt_expr_body(e)),
            // The controlling expression or type, every association's type
            // and expression.
            ExprKind::GenericSelectionExpr => {
                children(kids);
                if let GenericControl::Type(t, _) = ex.generic_control(e, &ast.lists) {
                    ok &= self.type_operands(t, out, 0);
                }
                for a in ex.generic_assocs(e, &ast.lists) {
                    if let Some(t) = a.ty {
                        ok &= self.type_operands(t, out, 0);
                    }
                }
            }
            // A dependent name's operand, a reflected type.
            ExprKind::CXXReflectExpr => {
                children(kids);
                if x.aux() != Reflectee::DEPENDENT_NAME_TAG
                    && let Reflectee::Type(t) = ast.reflect_operand(e)
                {
                    ok &= self.type_operands(t, out, 0);
                }
            }
            // Shared with the declaration they come from: when not
            // dependent, the root walk accounts them through that
            // declaration's proof; when dependent, allowed iff their
            // parameter or field was declared and walked inside this
            // constraint (verified at the end of `hold_constraint_expr`).
            ExprKind::CXXDefaultArgExpr => {
                if dependent {
                    out.dep_defaults.push(ex.default_arg_param(e));
                }
            }
            ExprKind::CXXDefaultInitExpr => {
                if dependent {
                    out.dep_defaults.push(ex.default_init_field(e));
                }
            }
            // A literal operator call (literal operands; never dependent),
            // and an expansion statement's element (only in an expansion
            // statement's body, which a constraint's lambda reaches only
            // expanded).
            ExprKind::UserDefinedLiteral | ExprKind::CXXExpansionSelectExpr => ok = !dependent,
        }
        // The generic written slots: the qualifier and explicit template
        // arguments of a name, a concept-id's arguments, a splice's
        // arguments, a conversion function's written type, a pack's partial
        // substitution and a pack index's origin (spec/ast.md §5.11).
        let targs = match k {
            ExprKind::ConceptSpecializationExpr => ex.concept_spec_args(e),
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => ast
                .member_access_name(e)
                .and_then(|m| m.template_args)
                .or_else(|| ex.decl_ref_extra(e).and_then(|d| d.template_args)),
            _ => None,
        };
        for l in
            [targs, ast.templates.expr_targs.get(e).copied(), ex.cold.splice_args.get(e).copied()]
                .into_iter()
                .flatten()
        {
            ok &= self.args_operands(l, out, 0);
        }
        if let Some(&l) = ast.templates.size_of_pack_partial.get(e) {
            ok &= self.args_operands(l, out, 0);
        }
        if let Some(t) = ex.conv_written_type(e) {
            ok &= self.type_operands(t, out, 0);
        }
        if let Some(t) = written_ty
            && !matches!(
                k,
                ExprKind::CStyleCastExpr
                    | ExprKind::CXXFunctionalCastExpr
                    | ExprKind::CXXStaticCastExpr
                    | ExprKind::CXXConstCastExpr
                    | ExprKind::CXXReinterpretCastExpr
                    | ExprKind::CXXDynamicCastExpr
                    | ExprKind::BuiltinBitCastExpr
                    | ExprKind::VAArgExpr
                    | ExprKind::ConvertVectorExpr
                    | ExprKind::CXXTemporaryObjectExpr
                    | ExprKind::CXXScalarValueInitExpr
            )
        {
            ok &= self.type_operands(t, out, 0);
        }
        out.held.extend(ast.templates.pack_index_origin.get(e).copied());
        out.held.extend(ast.templates.pack_index_written.get(e).copied());
        let qualifier = match k {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => ast
                .member_access_name(e)
                .and_then(|m| m.qualifier)
                .or_else(|| ex.decl_ref_extra(e).and_then(|d| d.qualifier)),
            ExprKind::DependentScopeDeclRefExpr => NnsId::try_new(x.a()),
            _ => None,
        };
        for q in [qualifier, ast.templates.expr_nns.get(e).copied()].into_iter().flatten() {
            ok &= self.nns_operands(q, out, 0);
        }
        ok
    }

    /// The operands of lambda-expression `e` ([`Self::constraint_operands`]):
    /// the captures' initializers, the body's statements, and its
    /// declarator: the call operator's written type (parameter and return
    /// types, the exception specification's expression), each parameter's
    /// declared type and default argument, the trailing requires-clause,
    /// attributes/contracts, and a generic lambda's template head
    /// (type-constraints, non-type parameter types, default arguments,
    /// requires-clause).
    fn lambda_operands(&self, e: ExprId, kids: &mut Vec<ExprId>, out: &mut ConceptWalkOut) -> bool {
        let ast = &self.ast;
        let data = ast.exprs.lambda(e);
        if let Some(l) = data.inits {
            kids.extend(ast.lists.iter::<ExprId>(l));
        }
        out.stmts.extend(data.body);
        let Some(op) = data.call_op else { return false };
        out.probed_fns.push(op);
        let mut ok = self.decl_common_operands(op, out, 0);
        ok &= self.function_written_type_operands(op, out, 0);
        if let Some(f) = ast.decls.function(op) {
            for p in ast.lists.iter::<DeclId>(f.params) {
                ok &= self.local_decl_operands(p, out, 0, false);
            }
        }
        out.held.extend(ast.templates.trailing_requires.get(op).copied());
        if let Some(&c) = ast.decls.cold.contracts.get(op) {
            for s in ast.lists.iter::<StmtId>(c) {
                out.held.push(ast.stmts.contract_cond(s));
            }
        }
        if let Some(t) = ast.described_template(op) {
            let Some(info) = ast.template_info(t) else { return false };
            ok &= self.template_head_operands(info.params, out, 0);
        }
        ok
    }

    /// The expressions written in function `d`'s declared type: when `d`'s
    /// return type was deduced from a placeholder, walks only the return
    /// part of `written_decl_type` (if any) plus the parameters and
    /// exception specification of `ty`, never the deduced return type;
    /// otherwise walks `written_decl_type` or `ty` in full.
    fn function_written_type_operands(
        &self,
        d: DeclId,
        out: &mut ConceptWalkOut,
        depth: u32,
    ) -> bool {
        let ast = &self.ast;
        let deduced = ast.decls.function(d).is_some_and(|f| f.spec.return_deduced());
        if !deduced {
            let t = ast.decls.written_decl_type(d).or_else(|| ast.decls.get(d).ty());
            return t.is_none_or(|t| self.type_operands(t, out, depth));
        }
        let mut ok = true;
        let t = &ast.types;
        if let Some(mut w) = ast.decls.written_decl_type(d) {
            for step in 0..=MAX_TYPE_DEPTH {
                match t.view(w.ty()) {
                    TypeView::Attributed { modified: x, .. }
                    | TypeView::Paren(x)
                    | TypeView::ExtQual { base: x, .. } => w = x,
                    TypeView::Function(p) => {
                        ok &= self.type_operands(p.ret(), out, depth + step + 1);
                        break;
                    }
                    _ => break,
                }
            }
        }
        if let Some(mut q) = ast.decls.get(d).ty() {
            for step in 0..=MAX_TYPE_DEPTH {
                match t.view(q.ty()) {
                    TypeView::Attributed { modified: x, .. }
                    | TypeView::Paren(x)
                    | TypeView::ExtQual { base: x, .. } => q = x,
                    TypeView::Function(p) => {
                        let next = depth + step + 1;
                        ok &= self.exc_spec_operands(t.exc_spec(&p), out, next);
                        for &pt in t.params(&p) {
                            ok &= self.type_operands(pt, out, next);
                        }
                        break;
                    }
                    _ => break,
                }
            }
        }
        ok
    }

    /// The expressions written in exception specification `exc`. Fails
    /// closed on any deferred specification (`ExcSpec::Deferred`, whether
    /// unparsed, uninstantiated, or implicitly computed from subobject
    /// special members) or canonical dependent profile (`DependentNoexcept`).
    fn exc_spec_operands(&self, exc: ExcSpec, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        match exc {
            ExcSpec::None
            | ExcSpec::Nothrow
            | ExcSpec::DynamicNone
            | ExcSpec::NothrowAttr
            | ExcSpec::BasicNoexcept => true,
            ExcSpec::NoexceptExpr { expr, .. } => {
                out.held.push(expr);
                true
            }
            ExcSpec::Dynamic(l) => self
                .ast
                .types
                .type_list_types(l)
                .iter()
                .all(|&x| self.type_operands(x, out, depth)),
            ExcSpec::Deferred(_) | ExcSpec::DependentNoexcept(_) => false,
        }
    }

    /// Written expressions on declaration `d` outside its kind-specific
    /// payload: `alignas`, declarator or using qualifier, attributes and
    /// annotations.
    fn decl_common_operands(&self, d: DeclId, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let ast = &self.ast;
        let mut ok = true;
        if let Some(&e) = ast.decls.cold.alignment.get(d) {
            out.held.push(e);
        }
        if let Some(q) = ast.using_qualifier(d).or_else(|| ast.decls.decl_qualifier(d)) {
            ok &= self.nns_operands(q, out, depth);
        }
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            ok &= self.attr_operands(a, out, depth);
        }
        for a in ast.lists.iter::<AnnId>(ast.annots.of_decl(d)) {
            out.held.push(ast.annots.get(a).expr);
        }
        ok
    }

    /// Written expressions and type operands of attribute `a`. Fails closed
    /// on unnormalized parameter-index attributes (`WRITTEN_PARAMETER_INDICES`).
    fn attr_operands(&self, a: AttrId, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let ast = &self.ast;
        let n = ast.attrs.get(a);
        if n.flags & AttrNode::WRITTEN_PARAMETER_INDICES != 0 {
            return false;
        }
        let mut ok = true;
        match n.kind {
            AttrKind::ALIGNED => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
                if let Some(t) = QualType::from_raw(n.b) {
                    ok &= self.type_operands(t, out, depth);
                }
            }
            AttrKind::ASSUME
            | AttrKind::DEPRECATED
            | AttrKind::NODISCARD
            | AttrKind::UNAVAILABLE
            | AttrKind::ANNOTATION
            | AttrKind::VECTOR_SIZE
            | AttrKind::EXT_VECTOR_TYPE
            | AttrKind::NEON_VECTOR_TYPE
            | AttrKind::NEON_POLYVECTOR_TYPE
            | AttrKind::ARM_SVE_VECTOR_BITS
            | AttrKind::ALLOC_ALIGN
            | AttrKind::LOOP_HINT => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
            }
            AttrKind::ENABLE_IF | AttrKind::DIAGNOSE_IF | AttrKind::ALLOC_SIZE => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
                if let Some(e) = ExprId::try_new(n.b) {
                    out.held.push(e);
                }
            }
            AttrKind::PREFERRED_NAME => {
                if let Some(t) = QualType::from_raw(n.b) {
                    ok &= self.type_operands(t, out, depth);
                }
            }
            AttrKind::GSL_OWNER | AttrKind::GSL_POINTER
                if n.flags & AttrNode::GSL_HAS_TYPE != 0 =>
            {
                if let Some(t) = QualType::from_raw(n.b) {
                    ok &= self.type_operands(t, out, depth);
                }
            }
            AttrKind::NONNULL => {
                if let Some(l) = ListId::try_new(n.a) {
                    out.held.extend(ast.lists.iter::<ExprId>(l));
                }
            }
            AttrKind::ANNOTATE => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
                if let Some(l) = ListId::try_new(n.b) {
                    out.held.extend(ast.lists.iter::<ExprId>(l));
                }
            }
            AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR
                if n.flags & AttrNode::CHECKED != 0
                    && n.flags & AttrNode::PRIORITY_DEPENDENT != 0 =>
            {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
            }
            AttrKind::ALIGN_VALUE if n.flags & AttrNode::ALIGN_VALUE_DEPENDENT != 0 => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
            }
            AttrKind::ADDRESS_SPACE if n.flags & AttrNode::SPACE_DEPENDENT != 0 => {
                if let Some(e) = ExprId::try_new(n.a) {
                    out.held.push(e);
                }
            }
            _ => {}
        }
        ok
    }

    /// The expressions written in template-head `h`: per parameter its
    /// type-constraint, nested head, non-type parameter type and default
    /// argument, then the requires-clause.
    fn template_head_operands(
        &self,
        h: kiln_ast::ids::TemplateParamListId,
        out: &mut ConceptWalkOut,
        depth: u32,
    ) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let ast = &self.ast;
        let list = *ast.templates.param_list(h);
        let mut ok = true;
        for p in ast.lists.iter::<DeclId>(list.params) {
            if let Some(info) = ast.template_parm(p).copied() {
                out.held.extend(info.constraint);
                if let Some(inner) = info.params {
                    ok &= self.template_head_operands(inner, out, depth + 1);
                }
            }
            if self.kind_of(p) == DeclKind::NonTypeTemplateParm
                && let Some(t) = ast.decls.get(p).ty()
            {
                ok &= self.type_operands(t, out, 0);
            }
            if let Some(&a) = ast.templates.defaults.get(p) {
                ok &= self.arg_operands(a, out, 0);
            }
        }
        out.held.extend(list.requires);
        ok
    }

    /// The innermost enclosing namespace or translation unit of `d`, for
    /// probing namespace-scope redeclaration candidates of dependent
    /// block-scope function and `extern` variable declarations.
    fn local_target_ns_of(&self, mut d: DeclId) -> Option<DeclId> {
        for _ in 0..64 {
            let p = self.ast.decls.get(d).ctx()?;
            if matches!(self.kind_of(p), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return Some(p);
            }
            d = p;
        }
        None
    }

    /// The operands of a `Friend` declaration inside a local class.
    fn friend_decl_operands(&self, d: DeclId, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let ast = &self.ast;
        let mut ok = true;
        for h in ast.friend_own_heads(d) {
            ok &= self.template_head_operands(h, out, 0);
        }
        if let Some(&c) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(c) {
                out.held.push(ast.stmts.contract_cond(s));
            }
        }
        for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)) {
            ok &= self.attr_operands(a, out, depth);
        }
        for a in ast.lists.iter::<AnnId>(ast.annots.of_decl(d)) {
            out.held.push(ast.annots.get(a).expr);
        }
        let row = ast.decls.friend_form_row(d).copied();
        let qual = row.and_then(|r| r.qualifier).or_else(|| ast.decls.decl_qualifier(d));
        if let Some(q) = qual {
            ok &= self.nns_operands(q, out, 0);
        }
        match ast.decls.friend_target(d) {
            FriendTarget::Type { ty, .. } => {
                let target_ty = ast.decls.written_decl_type(d).unwrap_or(ty);
                ok &= self.type_operands(target_ty, out, 0);
            }
            FriendTarget::Decl(target) => {
                if let Some(w) = ast.decls.written_decl_type(d) {
                    ok &= self.type_operands(w, out, 0);
                }
                ok &= self.local_decl_operands(target, out, depth + 1, false);
            }
        }
        if let Some(r) = row {
            if let Some(args) = r.args {
                ok &= self.args_operands(args, out, 0);
            }
            out.held.extend(r.requires);
        }
        ok
    }

    /// The operands of local or member declaration `d` of a constraint (a
    /// lambda's or requires-expression's parameter, a block-scope
    /// declaration in a lambda's body or statement-expression, a condition
    /// or catch variable, a local class and its members, a local
    /// enumeration and its enumerators; one arm per [`DeclKind`], no
    /// catch-all). `walk_var_init` is `true` for variables whose
    /// initializer is not walked separately by `body_stmt_parts` (e.g. a
    /// structured binding's implicit holding variable or a local class's
    /// member variable). `false` for a declaration form no constraint walk
    /// lists or whose parts are not parsed yet: the caller charges.
    #[allow(clippy::too_many_lines, reason = "one arm per DeclKind, no catch-all")]
    pub(crate) fn local_decl_operands(
        &self,
        d: DeclId,
        out: &mut ConceptWalkOut,
        depth: u32,
        walk_var_init: bool,
    ) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let ast = &self.ast;
        let node = ast.decls.get(d);
        let next = depth + 1;
        match node.kind() {
            DeclKind::ParmVar => {
                out.seen_locals.insert(d);
                // Default arguments in templates are parsed under an
                // unobserved part extent whose miss or late wait lands on
                // the parameter's own bit (`extent_miss` / `LateNode::Extent`,
                // WP-5095). Probe `d` so any read miss in a local function,
                // local member, or lambda parameter default argument charges
                // the enclosing constraint.
                out.probed.push(d);
                let mut ok = self.decl_common_operands(d, out, next);
                if let Some(p) = ast.decls.param(d) {
                    if p.default_arg.is_none() && p.flags & ParamData::DEFAULT_ARG_PENDING != 0 {
                        return false;
                    }
                    out.held.extend(p.default_arg);
                    if let Some(orig) = p.original_ty {
                        ok &= self.type_operands(orig, out, 0);
                    }
                }
                let t = ast.decls.written_decl_type(d).or_else(|| node.ty());
                ok && t.is_none_or(|t| self.type_operands(t, out, 0))
            }
            DeclKind::Var => {
                let mut ok = self.decl_common_operands(d, out, next);
                if let Some(v) = ast.decls.var(d) {
                    if let Some(prev) = v.redecl.prev {
                        out.probed.push(prev);
                    } else if v.spec.storage() == kiln_ast::decl::VarStorage::Extern
                        && let Some(ns) = self.local_target_ns_of(d)
                    {
                        for cand in ast.lookup_local(ns, node.name()).iter() {
                            if ast.first(cand) != ast.first(d) {
                                out.probed.push(cand);
                            }
                        }
                    }
                    if walk_var_init {
                        out.held.extend(v.init);
                    }
                    if v.spec.placeholder() != VarPlaceholder::None {
                        if let Some(w) = ast.decls.written_decl_type(d) {
                            ok &= self.type_operands(w, out, 0);
                        }
                    } else if let Some(t) = ast.decls.written_decl_type(d).or_else(|| node.ty()) {
                        ok &= self.type_operands(t, out, 0);
                    }
                } else if let Some(t) = ast.decls.written_decl_type(d).or_else(|| node.ty()) {
                    ok &= self.type_operands(t, out, 0);
                }
                if let Some(bs) = ast.decls.decomp_bindings(d) {
                    for b in ast.lists.iter::<DeclId>(bs) {
                        ok &= self.local_decl_operands(b, out, next, true);
                    }
                }
                ok
            }
            DeclKind::Binding => {
                let mut ok = self.decl_common_operands(d, out, next);
                out.held.extend(ast.decls.binding_expr(d));
                if let Some(hv) = ast.decls.binding_var(d) {
                    ok &= self.local_decl_operands(hv, out, next, true);
                }
                ok
            }
            DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion => {
                // Implicitly declared or defaulted special members (and
                // destructors without a written exception specification)
                // compute their exception specification, deletion, and
                // triviality from base/member subobjects without written
                // operands: fail closed.
                if node.has(DeclFlags::IMPLICIT) {
                    return false;
                }
                let Some(f) = ast.decls.function(d) else { return false };
                if f.spec.defaulted() != Defaulted::No || f.spec.exc_spec_computed() {
                    return false;
                }
                if node.kind() == DeclKind::CXXDestructor
                    && (self.implicit_exc_dtors.contains(&ast.first(d))
                        || node.ty().is_none_or(|ty| {
                            matches!(self.written_exc_spec(ty), ExcSpec::None | ExcSpec::Deferred(_))
                        }))
                {
                    return false;
                }
                out.probed_fns.push(d);
                let mut ok = self.decl_common_operands(d, out, next);
                ok &= self.function_written_type_operands(d, out, 0);
                if let Some(prev) = f.redecl.prev {
                    out.probed.push(prev);
                } else if node.kind() == DeclKind::Function
                    && let Some(ns) = self.local_target_ns_of(d)
                {
                    // A dependent block-scope function declaration waits until
                    // instantiation to match namespace-scope redeclarations
                    // (`find_prev_function`); probe same-named entities in its
                    // target namespace now so a missed prior declaration whose
                    // signature can flip across worlds charges the concept bit.
                    for cand in ast.lookup_local(ns, node.name()).iter() {
                        if ast.first(cand) != ast.first(d) {
                            out.probed.push(cand);
                        }
                    }
                }
                for p in ast.lists.iter::<DeclId>(f.params) {
                    ok &= self.local_decl_operands(p, out, next, false);
                }
                out.held.extend(ast.templates.trailing_requires.get(d).copied());
                out.held.extend(ast.decls.cold.explicit_expr.get(d).copied());
                out.held.extend(ast.decls.cold.delete_message.get(d).copied());
                if let Some(&t) = ast.decls.cold.conversion_spec_target.get(d) {
                    ok &= self.type_operands(t, out, 0);
                }
                if let Some(&c) = ast.decls.cold.contracts.get(d) {
                    for s in ast.lists.iter::<StmtId>(c) {
                        out.held.push(ast.stmts.contract_cond(s));
                    }
                }
                for ci in ast.ctor_inits(d) {
                    if matches!(ci.kind, CtorInitKind::Base | CtorInitKind::VirtualBase)
                        && let Some(t) = TypeId::try_new(ci.target)
                    {
                        ok &= self.type_operands(QualType::unqual(t), out, 0);
                    }
                    if ci.is_written()
                        || ast.exprs.get(ci.init).kind() != ExprKind::CXXDefaultInitExpr
                    {
                        out.held.push(ci.init);
                    }
                }
                out.stmts.extend(f.body);
                ok
            }
            DeclKind::CXXRecord => {
                // Closure types are walked through their `LambdaExpr`; the
                // implicit injected-class-name has nothing written.
                if node.has(DeclFlags::IMPLICIT) || ast.closure_lambda(d).is_some() {
                    return true;
                }
                out.probed_records.push(d);
                let mut ok = self.decl_common_operands(d, out, next);
                for (i, b) in ast.decls.bases(d, &ast.lists).enumerate() {
                    ok &= self.type_operands(b.ty, out, 0);
                    let annots = ast.annots.of_base(d, i as u32);
                    for a in ast.lists.iter::<AnnId>(annots) {
                        out.held.push(ast.annots.get(a).expr);
                    }
                }
                for m in ast.members(d) {
                    ok &= self.local_decl_operands(m, out, next, true);
                }
                ok
            }
            DeclKind::Field => {
                out.seen_locals.insert(d);
                out.probed.push(d);
                let mut ok = self.decl_common_operands(d, out, next);
                if let Some(t) = node.ty() {
                    ok &= self.type_operands(t, out, 0);
                }
                let Some(f) = ast.decls.field(d) else { return false };
                if f.init.is_none() && f.flags & FieldData::HAS_DEFAULT_INIT != 0 {
                    return false;
                }
                out.held.extend(f.bit_width);
                out.held.extend(f.init);
                ok
            }
            DeclKind::Enum => {
                out.probed.push(d);
                let mut ok = self.decl_common_operands(d, out, next);
                let Some(ed) = ast.decls.enumeration(d) else { return false };
                if ed.is_fixed()
                    && let Some(t) = ed.int_type
                {
                    ok &= self.type_operands(t, out, 0);
                }
                for m in ast.members(d) {
                    ok &= self.local_decl_operands(m, out, next, false);
                }
                ok
            }
            DeclKind::EnumConstant => {
                out.probed.push(d);
                let ok = self.decl_common_operands(d, out, next);
                out.held.extend(ast.decls.enumerator(d).and_then(|e| e.init));
                ok
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let ok = self.decl_common_operands(d, out, next);
                ok && ast
                    .decls
                    .typedef(d)
                    .is_none_or(|td| self.type_operands(td.underlying, out, 0))
            }
            DeclKind::StaticAssert | DeclKind::ConstevalBlock => {
                let ok = self.decl_common_operands(d, out, next);
                let Some(sa) = ast.decls.static_assert(d) else { return false };
                out.held.push(sa.cond);
                out.held.extend(sa.message);
                ok
            }
            DeclKind::Using => {
                let ok = self.decl_common_operands(d, out, next);
                for s in ast.using_shadows(d) {
                    if let Some(target) = ast.using_target(s) {
                        out.probed.push(target);
                    }
                }
                ok
            }
            DeclKind::UsingEnum | DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                let ok = self.decl_common_operands(d, out, next);
                if let Some(target) = ast.using_target(d) {
                    out.probed.push(target);
                }
                ok
            }
            DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::UsingDirective
            | DeclKind::Label => self.decl_common_operands(d, out, next),
            DeclKind::NamespaceAlias => {
                let ok = self.decl_common_operands(d, out, next);
                if let Some(t) = ast.using_target(d)
                    && let Some(e) = self.dependent_alias_splice(t)
                {
                    out.held.push(e);
                }
                ok
            }
            DeclKind::Friend => self.friend_decl_operands(d, out, next),
            DeclKind::AccessSpec | DeclKind::Empty | DeclKind::IndirectField => true,
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::FileScopeAsm
            | DeclKind::UsingPack
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::FriendTemplate
            | DeclKind::CXXDeductionGuide
            | DeclKind::ImplicitParam
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
            | DeclKind::BuiltinTemplate
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::ContractResultName => false,
        }
    }

    /// The declarations statement `s` declares outside its expressions (a
    /// declaration statement's, a condition variable, a range-based `for`'s
    /// variables, a `catch` exception variable) and statement attributes,
    /// each through [`Self::local_decl_operands`] or [`Self::attr_operands`].
    pub(crate) fn stmt_decl_operands(&self, s: StmtId, out: &mut ConceptWalkOut) -> bool {
        let st = &self.ast.stmts;
        if st.get(s).kind() == StmtKind::AttributedStmt {
            return self
                .ast
                .lists
                .iter::<AttrId>(st.stmt_attrs(s))
                .all(|a| self.attr_operands(a, out, 0));
        }
        let decls: Vec<DeclId> = match st.get(s).kind() {
            StmtKind::DeclStmt => self.ast.lists.iter::<DeclId>(st.decl_stmt_decls(s)).collect(),
            StmtKind::IfStmt => st.if_data(s).cond_var.into_iter().collect(),
            StmtKind::SwitchStmt => st.switch_data(s).cond_var.into_iter().collect(),
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => {
                st.loop_data(s).cond_var.into_iter().collect()
            }
            StmtKind::CXXForRangeStmt => {
                let r = *st.range_for_data(s);
                [Some(r.range), r.begin, r.end, Some(r.loop_var)].into_iter().flatten().collect()
            }
            StmtKind::CXXCatchStmt => st.catch_var(s).into_iter().collect(),
            _ => Vec::new(),
        };
        decls.into_iter().all(|d| self.local_decl_operands(d, out, 0, false))
    }

    /// The expressions written in type `q` (one arm per [`TypeView`]):
    /// bounds, widths, sizes, `decltype` / `typeof` operands, a pack index,
    /// a splice, a function type's `noexcept` operand, and those in
    /// template arguments, qualifiers and template names; the types it is
    /// written of are walked in turn. Named typedefs, aliases, enumerations,
    /// and using-type targets are queued in `out.probed` so a missed
    /// underlying declaration charges the constraint. What a name denotes
    /// (a typedef's or alias's underlying type, a class, a substituted or
    /// deduced type) was formed where it was declared and is not walked.
    /// `false` for a canonical profile standing for an expression, a
    /// deferred or canonical dependent exception specification, or past
    /// [`MAX_TYPE_DEPTH`].
    #[allow(clippy::too_many_lines, reason = "one arm per TypeView, no catch-all")]
    pub(crate) fn type_operands(&self, q: QualType, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        let t = &self.ast.types;
        let operand = |o: ExprOperand, held: &mut Vec<ExprId>| match o {
            ExprOperand::Expr(e) => {
                held.push(e);
                true
            }
            ExprOperand::Profile(_) => false,
        };
        match t.view(q.ty()) {
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::Record(_)
            | TypeView::UnresolvedUsing(_)
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::InjectedClassName { .. } => true,
            TypeView::Typedef { decl, .. } | TypeView::Enum(decl) => {
                out.probed.push(decl);
                true
            }
            TypeView::Using { shadow, .. } => {
                if let Some(target) = self.ast.using_target(shadow) {
                    out.probed.push(target);
                }
                true
            }
            TypeView::BitInt { width_expr, .. } => {
                out.held.extend(width_expr);
                true
            }
            TypeView::DependentBitInt { width, .. } => operand(width, &mut out.held),
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Type(x), .. } => {
                self.type_operands(x, out, d)
            }
            TypeView::QualifiedArray { base, .. } => {
                self.type_operands(QualType::unqual(base), out, d)
            }
            TypeView::MemberPointer { pointee, class } => {
                self.type_operands(pointee, out, d)
                    && self.type_operands(QualType::unqual(class), out, d)
            }
            TypeView::ConstantArray(a) => {
                out.held.extend(a.size_expr);
                self.type_operands(a.elem, out, d)
            }
            TypeView::VariableArray { elem, size } => {
                if t.vla_star_bound != Some(size) {
                    out.held.push(size);
                }
                self.type_operands(elem, out, d)
            }
            TypeView::Vector { elem, size_expr, .. } => {
                out.held.extend(size_expr);
                self.type_operands(elem, out, d)
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                operand(size, &mut out.held) && self.type_operands(elem, out, d)
            }
            TypeView::Function(p) => {
                self.exc_spec_operands(t.exc_spec(&p), out, d)
                    && self.type_operands(p.ret(), out, d)
                    && t.params(&p).iter().all(|&x| self.type_operands(x, out, d))
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.nns_operands(n, out, d)) && self.type_operands(named, out, d)
            }
            TypeView::DependentName { nns, .. } => self.nns_operands(nns, out, d),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.nns_operands(nns, out, d) && self.args_operands(args, out, d)
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.template_name_operands(name, out, d) && self.args_operands(args, out, d)
            }
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                self.template_name_operands(name, out, d)
            }
            TypeView::Auto { args, .. } => args.is_none_or(|l| self.args_operands(l, out, d)),
            TypeView::PackIndexing { pattern, index, .. } => {
                operand(index, &mut out.held) && self.type_operands(pattern, out, d)
            }
            TypeView::Decltype { expr, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Expr(expr), .. } => {
                out.held.push(expr);
                true
            }
            TypeView::Splice { operand: o, .. } => operand(o, &mut out.held),
            TypeView::DependentDecltype(_)
            | TypeView::TypeOf { operand: TypeOfOperand::Profile(_), .. } => false,
        }
    }

    /// [`Self::arg_operands`] of each argument of list `l`.
    fn args_operands(&self, l: ArgListId, out: &mut ConceptWalkOut, depth: u32) -> bool {
        depth <= MAX_TYPE_DEPTH
            && self.ast.types.args(l).iter().all(|&a| self.arg_operands(a, out, depth))
    }

    /// The expressions written in template argument `a`: an expression
    /// argument itself, those in a type argument, a template name's
    /// qualifier, a pack's elements. A converted value is a leaf; a
    /// canonical profile (no expression) is `false`.
    fn arg_operands(&self, a: TemplateArg, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        match a.view() {
            ArgView::Null | ArgView::Value { .. } => true,
            ArgView::Type(t) => self.type_operands(t, out, d),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.template_name_operands(n, out, d)
            }
            ArgView::Expr { expr, .. } => {
                out.held.push(expr);
                true
            }
            ArgView::Pack(l) => self.args_operands(l, out, d),
            ArgView::Profile(_) => false,
        }
    }

    /// The expressions written in nested-name-specifier `n`: each prefix's,
    /// a type component's, a splice's operand.
    fn nns_operands(&self, n: NnsId, out: &mut ConceptWalkOut, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        match self.ast.types.nns_view(n) {
            Nns::Global => true,
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => {
                prefix.is_none_or(|p| self.nns_operands(p, out, d))
            }
            Nns::Type { prefix, ty, .. } => {
                prefix.is_none_or(|p| self.nns_operands(p, out, d))
                    && self.type_operands(ty, out, d)
            }
            Nns::Splice(e) => {
                out.held.push(e);
                true
            }
        }
    }

    /// The expressions written in template name `n`: a qualified or
    /// dependent name's qualifier, a splice's operand. A canonical splice
    /// profile is `false`.
    fn template_name_operands(
        &self,
        n: TemplateNameId,
        out: &mut ConceptWalkOut,
        depth: u32,
    ) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        match self.ast.types.template_name_view(n) {
            TemplateName::Template(_)
            | TemplateName::TemplateTemplateParm { .. }
            | TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. }
            | TemplateName::Overloaded(_) => true,
            TemplateName::Qualified { nns, underlying, .. } => {
                self.nns_operands(nns, out, d) && self.template_name_operands(underlying, out, d)
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => self.nns_operands(nns, out, d),
            TemplateName::Using { underlying, .. } => {
                self.template_name_operands(underlying, out, d)
            }
            TemplateName::Splice { expr, .. } => {
                out.held.push(expr);
                true
            }
            TemplateName::SpliceProfile(_) => false,
        }
    }
}
