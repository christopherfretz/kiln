//! Expressions: one arm per kind.

use kiln_abi::emission::EmissionOpts;
use kiln_abi::{CallSpellingContext, call_spelling_uses_dependent_lookup_in};
use kiln_ast::ExprId;
use kiln_ast::expr::{DeclRefExtra, ExprKind as K, ExprNode, TraitKind, TypeidOperand};
use kiln_ast::roles::{ExprFlagRoles, Words, expr_roles};

use super::local::closure;
use super::stream::{Walker, Work, Written, fact, id, not_covered, tag};
use super::{Uncovered, UnknownReason};

/// A pattern of kinds that are written the same way.
macro_rules! kinds {
    ($first:ident $($kind:ident)*) => { K::$first $(| K::$kind)* };
}

impl Walker<'_, '_> {
    /// Writes expression `e`; its operands are deferred.
    ///
    /// A kind whose operands are all header words is written by
    /// [`Self::node`]. One that is not covered has an arm of its own, so
    /// that covering it touches no other.
    pub(super) fn expr(&mut self, e: ExprId) -> Written {
        let x = &self.ast.exprs;
        let n = *x.get(e);
        if !n.deps().is_none() {
            return Err(UnknownReason::ErrorNode);
        }
        if x.fp_round(e).is_some() || x.fp_env(e) {
            return Err(fact("floating-point environment"));
        }
        match n.kind() {
            kinds![
                CharacterLiteral CXXBoolLiteralExpr
                CXXNullPtrLiteralExpr ImaginaryLiteral GNUNullExpr CXXThisExpr
                UnaryOperator BinaryOperator ArraySubscriptExpr
                CXXMemberCallExpr CXXOperatorCallExpr ImplicitCastExpr
                CStyleCastExpr CXXFunctionalCastExpr CXXStaticCastExpr
                CXXConstCastExpr CXXReinterpretCastExpr CXXDynamicCastExpr
                BuiltinBitCastExpr ImplicitValueInitExpr CXXConstructExpr
                CXXTemporaryObjectExpr CXXInheritedCtorInitExpr
                CXXScalarValueInitExpr ArrayInitIndexExpr
                CXXStdInitializerListExpr NoInitExpr DesignatedInitUpdateExpr
                MaterializeTemporaryExpr CXXBindTemporaryExpr ExprWithCleanups
                CXXDeleteExpr CXXPseudoDestructorExpr CXXThrowExpr VAArgExpr
                AtomicExpr ShuffleVectorExpr ConvertVectorExpr
                ExtVectorElementExpr
            ] => self.node(e, &n),
            K::CallExpr => self.call(e, &n),
            K::IntegerLiteral => self.integer_literal(e, &n),
            K::DeclRefExpr => self.decl_ref_expr(e, &n),
            K::MemberExpr => self.member_expr(e, &n),
            kinds![
                UnresolvedLookupExpr UnresolvedMemberExpr
                DependentScopeDeclRefExpr CXXDependentScopeMemberExpr
                SubstNonTypeTemplateParmPackExpr FunctionParmPackExpr
                ParenListExpr DesignatedInitExpr PackExpansionExpr CXXFoldExpr
                CXXUnresolvedConstructExpr DependentCoawaitExpr RecoveryExpr
                CXXExpansionSelectExpr IntegerPackExpr
            ] => Err(UnknownReason::ErrorNode),
            K::SubstNonTypeTemplateParmExpr => {
                self.through(x.subst_replacement(e));
                Ok(())
            }
            K::BinaryConditionalOperator => self.binary_conditional(e, &n),
            K::ParenExpr => {
                self.through(x.operand(e));
                Ok(())
            }
            K::ArrayInitLoopExpr => self.array_init_loop(e, &n),
            K::OpaqueValueExpr => self.opaque(e),
            K::CXXNoexceptExpr => self.result(e, &n, u64::from(x.noexcept_value(e))),
            K::CXXTypeidExpr => self.typeid(e, &n),
            K::UnaryExprOrTypeTraitExpr => self.unary_trait(e, &n),
            K::TypeTraitExpr | K::ExpressionTraitExpr => {
                self.result(e, &n, u64::from(x.type_trait_int(e)))
            }
            K::ArrayTypeTraitExpr => self.result(e, &n, x.array_trait(e).value),
            K::RequiresExpr | K::ConceptSpecializationExpr => self.satisfaction(e, &n),
            K::LambdaExpr => closure(self, e),
            K::ConstantExpr => self.constant_expr(e, &n),
            K::CXXReflectExpr | K::CXXSpliceExpr => Err(UnknownReason::Reflection),
            // Not covered yet, an arm each.
            K::FloatingLiteral => Err(not_covered(Uncovered::Expr(K::FloatingLiteral))),
            K::StringLiteral => Err(not_covered(Uncovered::Expr(K::StringLiteral))),
            K::UserDefinedLiteral => Err(not_covered(Uncovered::Expr(K::UserDefinedLiteral))),
            K::EmbedExpr => Err(not_covered(Uncovered::Expr(K::EmbedExpr))),
            K::PredefinedExpr => Err(not_covered(Uncovered::Expr(K::PredefinedExpr))),
            K::SourceLocExpr => Err(not_covered(Uncovered::Expr(K::SourceLocExpr))),
            K::CompoundAssignOperator => {
                Err(not_covered(Uncovered::Expr(K::CompoundAssignOperator)))
            }
            K::ConditionalOperator => Err(not_covered(Uncovered::Expr(K::ConditionalOperator))),
            K::CXXRewrittenBinaryOperator => {
                Err(not_covered(Uncovered::Expr(K::CXXRewrittenBinaryOperator)))
            }
            K::InitListExpr => Err(not_covered(Uncovered::Expr(K::InitListExpr))),
            K::CXXDefaultArgExpr => Err(not_covered(Uncovered::Expr(K::CXXDefaultArgExpr))),
            K::CXXDefaultInitExpr => Err(not_covered(Uncovered::Expr(K::CXXDefaultInitExpr))),
            K::CXXParenListInitExpr => Err(not_covered(Uncovered::Expr(K::CXXParenListInitExpr))),
            K::CompoundLiteralExpr => Err(not_covered(Uncovered::Expr(K::CompoundLiteralExpr))),
            K::CXXNewExpr => Err(not_covered(Uncovered::Expr(K::CXXNewExpr))),
            K::OffsetOfExpr => Err(not_covered(Uncovered::Expr(K::OffsetOfExpr))),
            K::SizeOfPackExpr => Err(not_covered(Uncovered::Expr(K::SizeOfPackExpr))),
            K::PackIndexingExpr => Err(not_covered(Uncovered::Expr(K::PackIndexingExpr))),
            K::CoawaitExpr => Err(not_covered(Uncovered::Expr(K::CoawaitExpr))),
            K::CoyieldExpr => Err(not_covered(Uncovered::Expr(K::CoyieldExpr))),
            K::StmtExpr => Err(not_covered(Uncovered::Expr(K::StmtExpr))),
            K::AddrLabelExpr => Err(not_covered(Uncovered::Expr(K::AddrLabelExpr))),
            K::ChooseExpr => Err(not_covered(Uncovered::Expr(K::ChooseExpr))),
            K::PseudoObjectExpr => Err(not_covered(Uncovered::Expr(K::PseudoObjectExpr))),
            K::GenericSelectionExpr => Err(not_covered(Uncovered::Expr(K::GenericSelectionExpr))),
        }
    }

    /// Writes nothing for a node that only wraps `e`.
    fn through(&mut self, e: ExprId) {
        self.defer(&[Work::Expr(e)]);
    }

    /// The node's kind, its flags that are not spelling, its type.
    pub(super) fn header(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let ExprFlagRoles { semantic, spelling_only: _, conditional_abi } =
            expr_roles(n.kind()).flag_roles;
        let flags = n.raw_bits() & semantic | self.abi_flags(e, n, conditional_abi);
        self.expr_header(n.kind(), flags, n.ty())
    }

    /// The flags of `mask`, which mean what an ABI query makes of them
    /// where `e` stands: the answer is written, not the flag.
    fn abi_flags(&self, e: ExprId, n: &ExprNode, mask: u8) -> u8 {
        // `DEPENDENT_CALLEE_LOOKUP`, the one flag of its mask. Only mangling
        // reads it, and a row's stream holds bodies and initializers, which
        // are no part of a signature: the types and template arguments that
        // are go into the keys.
        if n.kind() == K::CallExpr
            && !call_spelling_uses_dependent_lookup_in(
                self.ast,
                e,
                CallSpellingContext::NonSignature,
                EmissionOpts::default().clang_compat,
            )
        {
            return 0;
        }
        // `DESIGNATED` of an `InitListExpr` has no query.
        n.raw_bits() & mask
    }

    /// An integer literal by its value.
    fn integer_literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.header(e, n)?;
        // Spelling: `aux`, the radix.
        let roles = expr_roles(n.kind());
        let words = Words { flags: n.raw_bits(), aux: u16::from(n.aux()), a: n.a(), b: n.b() };
        self.words(words, &[(&roles.a, n.a()), (&roles.b, n.b())])
    }

    /// The header, then every header word by its role.
    pub(super) fn node(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.header(e, n)?;
        let roles = expr_roles(n.kind());
        let words = Words { flags: n.raw_bits(), aux: u16::from(n.aux()), a: n.a(), b: n.b() };
        self.words(words, &[(&roles.aux, u32::from(n.aux())), (&roles.a, n.a()), (&roles.b, n.b())])
    }

    /// An expression whose operand is not evaluated: what the compiler
    /// computed from it, never the operand.
    fn result(&mut self, e: ExprId, n: &ExprNode, value: u64) -> Written {
        self.header(e, n)?;
        self.out.bytes(&[tag::RESULT, n.aux()]);
        self.out.u64(value);
        Ok(())
    }

    fn satisfaction(&mut self, e: ExprId, n: &ExprNode) -> Written {
        match self.ast.exprs.satisfied(e) {
            Some(v) => {
                self.header(e, n)?;
                self.out.bytes(&[tag::RESULT, u8::from(v)]);
                Ok(())
            }
            None => Err(fact("satisfaction not computed")),
        }
    }

    /// `sizeof`, `alignof` and the like: the trait, the operand's type and
    /// the alignment an `alignof` of a declaration keeps.
    fn unary_trait(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let fixed = x.fixed_alignof(e);
        let operand = if let Some(t) = x.trait_type_arg(e) {
            t
        } else {
            // An `alignas` of the variable or field the operand names
            // counts, and its type does not have it.
            let kind = x.trait_kind(e);
            if fixed.is_none()
                && (kind == TraitKind::AlignOf || kind == TraitKind::PreferredAlignOf)
            {
                return Err(fact("alignment of an expression"));
            }
            // `operand()` does not take this kind.
            x.get(id(n.a())?).ty()
        };
        self.result(e, n, fixed.unwrap_or(0))?;
        self.ty(operand)
    }

    /// `typeid`: the operand when it is evaluated, else its type.
    fn typeid(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let evaluated = x.typeid_potentially_evaluated(e);
        self.result(e, n, u64::from(evaluated))?;
        match x.typeid_operand(e) {
            TypeidOperand::Type(t) => self.ty(t),
            TypeidOperand::Expr(o) if evaluated => {
                self.through(o);
                Ok(())
            }
            TypeidOperand::Expr(o) => self.ty(x.get(o).ty()),
        }
    }

    fn decl_ref_expr(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        if let Some(extra) = x.decl_ref_extra(e) {
            // Spelling: the qualifier and the arguments as written. A
            // `DeclRefExpr` never dispatches virtually, so the qualifier
            // decides nothing. Lookup provenance: the found declaration.
            let DeclRefExtra { qualifier: _, template_args: _, found_decl: _ } = *extra;
        }
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.decl_ref(x.decl(e))
    }

    fn member_expr(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let d = x.decl(e);
        let qualified = x.decl_ref_extra(e).is_some_and(|extra| {
            // Spelling: the arguments as written. Lookup provenance: the
            // found declaration.
            let DeclRefExtra { qualifier, template_args: _, found_decl: _ } = *extra;
            qualifier.is_some()
        });
        self.header(e, n)?;
        // A qualified name calls a virtual function without dispatch
        // ([class.virtual]/16): there the qualifier is not only spelling.
        let is_virtual = self.ast.decls.function(d).is_some_and(|f| f.spec.is_virtual());
        self.out.bytes(&[n.aux(), u8::from(qualified && is_virtual)]);
        self.decl_ref(d)?;
        self.through(id(n.a())?);
        Ok(())
    }

    fn constant_expr(&mut self, e: ExprId, n: &ExprNode) -> Written {
        if self.ast.exprs.default_immediate_value(e).is_some() {
            return Err(fact("value of an immediate call in a default argument"));
        }
        self.node(e, n)
    }

    /// GNU `a ?: b`: the common operand is written once.
    fn binary_conditional(&mut self, e: ExprId, n: &ExprNode) -> Written {
        if let Some(common) = self.ast.lists.at::<ExprId>(id(n.a())?, 0) {
            self.locals.opaque(common);
        }
        self.node(e, n)
    }

    /// The array being copied is written once.
    fn array_init_loop(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.locals.opaque(id(n.a())?);
        self.node(e, n)
    }

    /// A value computed once and named by several nodes: walked through at
    /// its first appearance, its index afterwards.
    fn opaque(&mut self, e: ExprId) -> Written {
        let Some(source) = self.ast.exprs.opaque_source(e) else {
            return Err(not_covered(Uncovered::Expr(K::OpaqueValueExpr)));
        };
        let (index, first) = self.locals.opaque(source);
        self.out.byte(if first { tag::OPAQUE } else { tag::OPAQUE_AGAIN });
        self.out.u32(index);
        if first {
            self.through(source);
        }
        Ok(())
    }
}
