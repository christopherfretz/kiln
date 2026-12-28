//! The operands of a concept definition's constraint-expression, for the
//! walk that makes the definition the holder of its non-dependent reads
//! (spec/ast.md §18.14.11 "Concept bits", WP-5125).
//!
//! [`Sema::constraint_operands`] is a closed visitor: one arm per
//! [`ExprKind`], [`TypeView`], [`ArgView`], [`Nns`] and [`TemplateName`]
//! variant, with no catch-all, so a new kind does not compile until it is
//! listed. It hands back every expression written in a node: its
//! sub-expressions, and the expressions written in its types, names,
//! explicit template arguments, nested-name-specifiers, requirements and
//! lambda declarator (a parameter's default argument, the parameter types,
//! the return type, the exception specification, the trailing
//! requires-clause and an explicit template head), plus the statements of
//! a lambda's body or a statement-expression. A part it cannot enumerate
//! (a canonical profile standing for an expression, an exception
//! specification not parsed yet, a kind no constraint can hold) makes it
//! return `false`, and the caller charges the definition (fail closed).

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprKind, GenericControl, OffsetofComponent, OffsetofStep, TypeidOperand};
use kiln_ast::reflect::Reflectee;
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeOfOperand, TypeView,
};
use kiln_ast::{ArgListId, DeclId, ExprId, NnsId, QualType, StmtId, TemplateNameId};

use crate::Sema;

/// How deep [`Sema::type_operands`] descends into one written type before
/// it fails closed (a written type is never this deep).
const MAX_TYPE_DEPTH: u32 = 128;

impl Sema<'_, '_> {
    /// The operands of node `e` of a concept's constraint-expression
    /// (spec/ast.md §18.14.11 "Concept bits"): its sub-expressions go to
    /// `kids`, the expressions written in its types, names, requirements
    /// and lambda declarator go to `held`, and the statements of a body it
    /// holds go to `stmts`. `dependent` is whether `e` is walked as a
    /// dependent node: a non-dependent one was already accounted by the
    /// constant-evaluation root walk, which does not enter types, so only
    /// the expressions written in its types and names are new roots.
    /// `false` when a part cannot be enumerated: the caller charges.
    #[allow(clippy::too_many_lines, reason = "one arm per ExprKind, no catch-all")]
    pub(crate) fn constraint_operands(
        &self,
        e: ExprId,
        dependent: bool,
        kids: &mut Vec<ExprId>,
        held: &mut Vec<ExprId>,
        stmts: &mut Vec<StmtId>,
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
                    ok &= self.type_operands(t, held, 0);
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
                ok &= self.type_operands(t, held, 0);
            }
            // The arguments and the written type of `T(args)`, `T()`.
            ExprKind::CXXTemporaryObjectExpr | ExprKind::CXXScalarValueInitExpr => {
                children(kids);
                ok &= self.type_operands(written_ty.unwrap_or(x.ty()), held, 0);
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                children(kids);
                ok &= self.type_operands(ex.unresolved_construct_type(e), held, 0);
            }
            // The bound, initializer and placement arguments; the
            // allocated type as written.
            ExprKind::CXXNewExpr => {
                children(kids);
                ok &= self.type_operands(ex.new_extra(e).allocated_ty, held, 0);
            }
            // The object expression; the destroyed and qualifying types.
            ExprKind::CXXPseudoDestructorExpr => {
                children(kids);
                let (_, _, dty) = ex.pseudo_destructor(e);
                ok &= self.type_operands(dty, held, 0);
                if let Some(&(first, _)) = ast.templates.pseudo_dtor_first.get(e) {
                    ok &= self.type_operands(first, held, 0);
                }
            }
            // An expression operand, or a type operand.
            ExprKind::CXXTypeidExpr => match ex.typeid_operand(e) {
                TypeidOperand::Expr(_) => children(kids),
                TypeidOperand::Type(t) => ok &= self.type_operands(t, held, 0),
            },
            ExprKind::UnaryExprOrTypeTraitExpr => match ex.trait_type_arg(e) {
                Some(t) => ok &= self.type_operands(t, held, 0),
                None => children(kids),
            },
            ExprKind::TypeTraitExpr => {
                for t in ast.lists.iter::<QualType>(ex.type_trait_args(e)) {
                    ok &= self.type_operands(t, held, 0);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                ok &= self.type_operands(ex.array_trait_type(e), held, 0);
                held.extend(ex.array_trait(e).dim);
            }
            // The index operands; the designator's type and indices.
            ExprKind::OffsetOfExpr => {
                children(kids);
                if let Some((t, _)) = ex.offsetof_designator(e) {
                    ok &= self.type_operands(t, held, 0);
                }
                if let Some((t, comps)) = ex.cold.offsetof_pattern.get(e) {
                    ok &= self.type_operands(*t, held, 0);
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            held.push(index);
                        }
                    }
                }
                for s in ex.offsetof_layout(e).unwrap_or_default() {
                    if let OffsetofStep::Index { index, .. } = *s {
                        held.push(index);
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
                    ok &= self.local_decl_operands(p, held);
                }
                for r in ast.templates.requirements(req) {
                    match *r {
                        Requirement::Simple(c) | Requirement::Nested(c) => held.push(c),
                        Requirement::Type(t, _) => ok &= self.type_operands(t, held, 0),
                        Requirement::Compound { expr, constraint, .. } => {
                            held.push(expr);
                            held.extend(constraint);
                        }
                    }
                }
            }
            ExprKind::LambdaExpr => ok &= self.lambda_operands(e, kids, held, stmts),
            ExprKind::StmtExpr => stmts.push(ex.stmt_expr_body(e)),
            // The controlling expression or type, every association's type
            // and expression.
            ExprKind::GenericSelectionExpr => {
                children(kids);
                if let GenericControl::Type(t, _) = ex.generic_control(e, &ast.lists) {
                    ok &= self.type_operands(t, held, 0);
                }
                for a in ex.generic_assocs(e, &ast.lists) {
                    if let Some(t) = a.ty {
                        ok &= self.type_operands(t, held, 0);
                    }
                }
            }
            // A dependent name's operand, a reflected type.
            ExprKind::CXXReflectExpr => {
                children(kids);
                if x.aux() != Reflectee::DEPENDENT_NAME_TAG
                    && let Reflectee::Type(t) = ast.reflect_operand(e)
                {
                    ok &= self.type_operands(t, held, 0);
                }
            }
            // Shared with the declaration they come from: the root walk
            // accounts them through that declaration's proof where they are
            // not dependent; a dependent one has nothing written here to
            // walk.
            ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr
            // A literal operator call (literal operands; never dependent),
            // and an expansion statement's element (only in an expansion
            // statement's body, which a constraint's lambda reaches only
            // expanded).
            | ExprKind::UserDefinedLiteral | ExprKind::CXXExpansionSelectExpr => ok = !dependent,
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
            ok &= self.args_operands(l, held, 0);
        }
        if let Some(&l) = ast.templates.size_of_pack_partial.get(e) {
            ok &= self.args_operands(l, held, 0);
        }
        if let Some(t) = ex.conv_written_type(e) {
            ok &= self.type_operands(t, held, 0);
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
            ok &= self.type_operands(t, held, 0);
        }
        held.extend(ast.templates.pack_index_origin.get(e).copied());
        held.extend(ast.templates.pack_index_written.get(e).copied());
        let qualifier = match k {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => ast
                .member_access_name(e)
                .and_then(|m| m.qualifier)
                .or_else(|| ex.decl_ref_extra(e).and_then(|d| d.qualifier)),
            ExprKind::DependentScopeDeclRefExpr => NnsId::try_new(x.a()),
            _ => None,
        };
        for q in [qualifier, ast.templates.expr_nns.get(e).copied()].into_iter().flatten() {
            ok &= self.nns_operands(q, held, 0);
        }
        ok
    }

    /// The operands of lambda-expression `e` ([`Self::constraint_operands`]):
    /// the captures' initializers, the body's statements, and its
    /// declarator: the call operator's written type (parameter and return
    /// types, the exception specification's expression), each parameter's
    /// declared type and default argument, the trailing requires-clause,
    /// and a generic lambda's template head (type-constraints, non-type
    /// parameter types, default arguments, requires-clause).
    fn lambda_operands(
        &self,
        e: ExprId,
        kids: &mut Vec<ExprId>,
        held: &mut Vec<ExprId>,
        stmts: &mut Vec<StmtId>,
    ) -> bool {
        let ast = &self.ast;
        let data = ast.exprs.lambda(e);
        if let Some(l) = data.inits {
            kids.extend(ast.lists.iter::<ExprId>(l));
        }
        stmts.extend(data.body);
        let Some(op) = data.call_op else { return false };
        let mut ok = true;
        if let Some(t) = ast.decls.written_decl_type(op).or_else(|| ast.decls.get(op).ty()) {
            ok &= self.type_operands(t, held, 0);
        }
        if let Some(f) = ast.decls.function(op) {
            for p in ast.lists.iter::<DeclId>(f.params) {
                ok &= self.local_decl_operands(p, held);
            }
        }
        held.extend(ast.templates.trailing_requires.get(op).copied());
        if let Some(t) = ast.described_template(op) {
            let Some(info) = ast.template_info(t) else { return false };
            ok &= self.template_head_operands(info.params, held, 0);
        }
        ok
    }

    /// The expressions written in template-head `h`: per parameter its
    /// type-constraint, nested head, non-type parameter type and default
    /// argument, then the requires-clause.
    fn template_head_operands(
        &self,
        h: kiln_ast::ids::TemplateParamListId,
        held: &mut Vec<ExprId>,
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
                held.extend(info.constraint);
                if let Some(inner) = info.params {
                    ok &= self.template_head_operands(inner, held, depth + 1);
                }
            }
            if self.kind_of(p) == DeclKind::NonTypeTemplateParm
                && let Some(t) = ast.decls.get(p).ty()
            {
                ok &= self.type_operands(t, held, 0);
            }
            if let Some(&a) = ast.templates.defaults.get(p) {
                ok &= self.arg_operands(a, held, 0);
            }
        }
        held.extend(list.requires);
        ok
    }

    /// The expressions written in declaration `d` of a constraint (a
    /// lambda's or requires-expression's parameter, a local declaration of
    /// a lambda's body or statement-expression, a condition variable): its
    /// written type and default argument, a local alias's type, a local
    /// `static_assert`'s operands. An initializer is the statement walk's
    /// (`body_stmt_parts`). `false` for a declaration form no constraint
    /// walk lists (a local class, enumeration or function): the caller
    /// charges.
    pub(crate) fn local_decl_operands(&self, d: DeclId, held: &mut Vec<ExprId>) -> bool {
        let ast = &self.ast;
        match self.kind_of(d) {
            DeclKind::ParmVar | DeclKind::Var => {
                held.extend(ast.decls.param(d).and_then(|p| p.default_arg));
                let t = ast.decls.written_decl_type(d).or_else(|| ast.decls.get(d).ty());
                t.is_none_or(|t| self.type_operands(t, held, 0))
            }
            DeclKind::Binding
            | DeclKind::Using
            | DeclKind::UsingShadow
            | DeclKind::UsingDirective
            | DeclKind::NamespaceAlias => true,
            DeclKind::Typedef | DeclKind::TypeAlias => {
                ast.decls.typedef(d).is_none_or(|td| self.type_operands(td.underlying, held, 0))
            }
            DeclKind::StaticAssert => {
                let Some(sa) = ast.decls.static_assert(d) else { return false };
                held.push(sa.cond);
                held.extend(sa.message);
                true
            }
            _ => false,
        }
    }

    /// The declarations statement `s` declares outside its expressions (a
    /// declaration statement's, a condition variable, a range-based `for`'s
    /// variables), each through [`Self::local_decl_operands`].
    pub(crate) fn stmt_decl_operands(&self, s: StmtId, held: &mut Vec<ExprId>) -> bool {
        let st = &self.ast.stmts;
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
            _ => Vec::new(),
        };
        decls.into_iter().all(|d| self.local_decl_operands(d, held))
    }

    /// The expressions written in type `q` (one arm per [`TypeView`]):
    /// bounds, widths, sizes, `decltype` / `typeof` operands, a pack index,
    /// a splice, a function type's `noexcept` operand, and those in
    /// template arguments, qualifiers and template names; the types it is
    /// written of are walked in turn. What a name denotes (a typedef's or
    /// alias's type, a class, a substituted or deduced type) was formed
    /// where it was declared and is not walked. `false` for a canonical
    /// profile standing for an expression, a dependent or deferred
    /// exception specification, or past [`MAX_TYPE_DEPTH`].
    #[allow(clippy::too_many_lines, reason = "one arm per TypeView, no catch-all")]
    pub(crate) fn type_operands(&self, q: QualType, held: &mut Vec<ExprId>, depth: u32) -> bool {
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
            | TypeView::Enum(_)
            | TypeView::UnresolvedUsing(_)
            | TypeView::Typedef { .. }
            | TypeView::Using { .. }
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::InjectedClassName { .. } => true,
            TypeView::BitInt { width_expr, .. } => {
                held.extend(width_expr);
                true
            }
            TypeView::DependentBitInt { width, .. } => operand(width, held),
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
                self.type_operands(x, held, d)
            }
            TypeView::QualifiedArray { base, .. } => {
                self.type_operands(QualType::unqual(base), held, d)
            }
            TypeView::MemberPointer { pointee, class } => {
                self.type_operands(pointee, held, d)
                    && self.type_operands(QualType::unqual(class), held, d)
            }
            TypeView::ConstantArray(a) => {
                held.extend(a.size_expr);
                self.type_operands(a.elem, held, d)
            }
            TypeView::VariableArray { elem, size } => {
                if t.vla_star_bound != Some(size) {
                    held.push(size);
                }
                self.type_operands(elem, held, d)
            }
            TypeView::Vector { elem, size_expr, .. } => {
                held.extend(size_expr);
                self.type_operands(elem, held, d)
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                operand(size, held) && self.type_operands(elem, held, d)
            }
            TypeView::Function(p) => {
                let exc = match t.exc_spec(&p) {
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::DynamicNone
                    | ExcSpec::NothrowAttr
                    | ExcSpec::BasicNoexcept => true,
                    ExcSpec::NoexceptExpr { expr, .. } => {
                        held.push(expr);
                        true
                    }
                    ExcSpec::Dynamic(l) => {
                        t.type_list_types(l).iter().all(|&x| self.type_operands(x, held, d))
                    }
                    ExcSpec::DependentNoexcept(_) | ExcSpec::Deferred(_) => false,
                };
                exc && self.type_operands(p.ret(), held, d)
                    && t.params(&p).iter().all(|&x| self.type_operands(x, held, d))
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.nns_operands(n, held, d))
                    && self.type_operands(named, held, d)
            }
            TypeView::DependentName { nns, .. } => self.nns_operands(nns, held, d),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.nns_operands(nns, held, d) && self.args_operands(args, held, d)
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.template_name_operands(name, held, d) && self.args_operands(args, held, d)
            }
            TypeView::DeducedTemplateSpecialization { name, .. } => {
                self.template_name_operands(name, held, d)
            }
            TypeView::Auto { args, .. } => args.is_none_or(|l| self.args_operands(l, held, d)),
            TypeView::PackIndexing { pattern, index, .. } => {
                operand(index, held) && self.type_operands(pattern, held, d)
            }
            TypeView::Decltype { expr, .. }
            | TypeView::TypeOf { operand: TypeOfOperand::Expr(expr), .. } => {
                held.push(expr);
                true
            }
            TypeView::Splice { operand: o, .. } => operand(o, held),
            TypeView::DependentDecltype(_)
            | TypeView::TypeOf { operand: TypeOfOperand::Profile(_), .. } => false,
        }
    }

    /// [`Self::arg_operands`] of each argument of list `l`.
    fn args_operands(&self, l: ArgListId, held: &mut Vec<ExprId>, depth: u32) -> bool {
        depth <= MAX_TYPE_DEPTH
            && self.ast.types.args(l).iter().all(|&a| self.arg_operands(a, held, depth))
    }

    /// The expressions written in template argument `a`: an expression
    /// argument itself, those in a type argument, a template name's
    /// qualifier, a pack's elements. A converted value is a leaf. `false`
    /// for a canonical profile (no expression) and for a member template of a
    /// class template specialization that lost its qualifier: the default of
    /// a lambda's own template parameter. A written argument keeps it.
    fn arg_operands(&self, a: TemplateArg, held: &mut Vec<ExprId>, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        match a.view() {
            ArgView::Null | ArgView::Value { .. } => true,
            ArgView::Type(t) => self.type_operands(t, held, d),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                let parent = |&d: &DeclId| self.ast.semantic_parent(d);
                let lost = matches!(self.ast.types.template_name_view(n), TemplateName::Template(t)
                    if std::iter::successors(parent(&t), parent)
                        .any(|outer| self.ast.spec_info(outer).is_some()));
                !lost && self.template_name_operands(n, held, d)
            }
            ArgView::Expr { expr, .. } => {
                held.push(expr);
                true
            }
            ArgView::Pack(l) => self.args_operands(l, held, d),
            ArgView::Profile(_) => false,
        }
    }

    /// The expressions written in nested-name-specifier `n`: each prefix's,
    /// a type component's, a splice's operand.
    fn nns_operands(&self, n: NnsId, held: &mut Vec<ExprId>, depth: u32) -> bool {
        if depth > MAX_TYPE_DEPTH {
            return false;
        }
        let d = depth + 1;
        match self.ast.types.nns_view(n) {
            Nns::Global => true,
            Nns::Namespace { prefix, .. }
            | Nns::NamespaceAlias { prefix, .. }
            | Nns::Identifier { prefix, .. } => {
                prefix.is_none_or(|p| self.nns_operands(p, held, d))
            }
            Nns::Type { prefix, ty, .. } => {
                prefix.is_none_or(|p| self.nns_operands(p, held, d))
                    && self.type_operands(ty, held, d)
            }
            Nns::Splice(e) => {
                held.push(e);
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
        held: &mut Vec<ExprId>,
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
                self.nns_operands(nns, held, d) && self.template_name_operands(underlying, held, d)
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => self.nns_operands(nns, held, d),
            TemplateName::Using { underlying, .. } => {
                self.template_name_operands(underlying, held, d)
            }
            TemplateName::Splice { expr, .. } => {
                held.push(expr);
                true
            }
            TemplateName::SpliceProfile(_) => false,
        }
    }
}
