//! Expressions: one arm per kind.

use kiln_abi::emission::EmissionOpts;
use kiln_abi::{CallSpellingContext, call_spelling_uses_dependent_lookup_in};
use kiln_ast::expr::{
    CoawaitParts, CompoundAssignExtra, DeclRefExtra, ExprDeps, ExprKind as K, ExprNode,
    InitListExtra, NewExtra, OffsetofStep, SourceLocKind, SourceLocValues, TraitKind,
    TypeidOperand,
};
use kiln_ast::fp::FpOverride;
use kiln_ast::ids::ListId;
use kiln_ast::roles::{ExprFlagRoles, Words, expr_roles};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::fx::{FxHashMap, FxHashSet};

use super::local::{Locals, closure};
use super::masks::{Masks, Site};
use super::names::sorted;
use super::stream::{Stream, Walker, Work, Written, fact, id, tag};
use super::{Digest, UnknownReason};

/// A pattern of kinds that are written the same way.
macro_rules! kinds {
    ($first:ident $($kind:ident)*) => { K::$first $(| K::$kind)* };
}

/// The digests of the default arguments and default member initializers
/// written in one run, by the tree their uses share. A digest depends on
/// nothing of the row that uses it.
#[derive(Debug, Default)]
pub(super) struct Defaults(FxHashMap<ExprId, Shared>);

#[derive(Debug)]
struct Shared {
    digest: Digest,
    /// The functions and variables its stream names.
    refs: Box<[DeclId]>,
    /// The block-scope definitions its stream holds.
    defined: Box<[DeclId]>,
    /// The local types its keys name.
    named: Box<[DeclId]>,
}

/// The default arguments and default member initializers a walk is inside
/// of.
#[derive(Debug, Default)]
pub(super) struct Uses {
    /// The outermost use that has source-location values: every
    /// source-location builtin and immediate call inside it takes its value
    /// there.
    located: Option<ExprId>,
    /// The trees being written, outermost first.
    active: Vec<ExprId>,
    /// The streams that wait for the end of a shared tree.
    outer: Vec<Outer>,
}

#[derive(Debug)]
struct Outer {
    out: Stream,
    masks: Masks,
    locals: Locals,
    /// How many references, definitions and named local types the walk had.
    refs: usize,
    defined: usize,
    named: usize,
    /// What the walk had discarded and reached. The references of a shared
    /// tree are all of its own, whichever use is met first.
    discarded: u32,
    reached_types: FxHashSet<(QualType, bool)>,
}

impl Walker<'_, '_> {
    /// Writes expression `e`; its operands are deferred.
    ///
    /// A kind whose operands are all header words is written by
    /// [`Self::node`]. The others have an arm each.
    pub(super) fn expr(&mut self, e: ExprId) -> Written {
        let x = &self.ast.exprs;
        let n = *x.get(e);
        // `LOCAL` spreads from a reference to every node around it:
        // `decl_ref_expr` decides whether the reference may have it.
        if !n.deps().without(ExprDeps::LOCAL).is_none() {
            return Err(UnknownReason::ErrorNode);
        }
        if x.fp_round(e).is_some() || x.fp_env(e) {
            return Err(fact("floating-point environment"));
        }
        match n.kind() {
            kinds![
                CXXBoolLiteralExpr CXXNullPtrLiteralExpr ImaginaryLiteral GNUNullExpr CXXThisExpr
                BinaryOperator ArraySubscriptExpr ImplicitValueInitExpr CXXConstructExpr
                CXXTemporaryObjectExpr CXXInheritedCtorInitExpr
                CXXScalarValueInitExpr ArrayInitIndexExpr
                CXXStdInitializerListExpr NoInitExpr DesignatedInitUpdateExpr
                MaterializeTemporaryExpr CXXBindTemporaryExpr ExprWithCleanups
                CXXDeleteExpr CXXPseudoDestructorExpr CXXThrowExpr VAArgExpr
                AtomicExpr ShuffleVectorExpr ConvertVectorExpr
                ExtVectorElementExpr StmtExpr AddrLabelExpr
            ] => self.node(e, &n),
            kinds![
                UnaryOperator ImplicitCastExpr CStyleCastExpr
                CXXFunctionalCastExpr CXXStaticCastExpr CXXConstCastExpr
                CXXReinterpretCastExpr CXXDynamicCastExpr BuiltinBitCastExpr
            ] => self.wrapper(e, &n),
            kinds![CallExpr CXXMemberCallExpr CXXOperatorCallExpr] => self.call(e, &n),
            kinds![IntegerLiteral CharacterLiteral FloatingLiteral] => self.literal(e, &n),
            K::DeclRefExpr => self.decl_ref_expr(e, &n),
            K::MemberExpr => self.member_expr(e, &n),
            kinds![
                UnresolvedLookupExpr UnresolvedMemberExpr
                DependentScopeDeclRefExpr CXXDependentScopeMemberExpr
                SubstNonTypeTemplateParmPackExpr FunctionParmPackExpr
                ParenListExpr DesignatedInitExpr PackExpansionExpr CXXFoldExpr
                CXXUnresolvedConstructExpr DependentCoawaitExpr RecoveryExpr
                CXXExpansionSelectExpr IntegerPackExpr
                // Substitution puts the length and the element in their place.
                SizeOfPackExpr PackIndexingExpr
                // No tree holds one: a call and a list of literals stand
                // for them.
                UserDefinedLiteral EmbedExpr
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
            K::StringLiteral => self.string_literal(e, &n),
            K::PredefinedExpr => self.predefined(e, &n),
            K::SourceLocExpr => self.source_loc(e, &n),
            K::CompoundAssignOperator => self.compound_assign(e, &n),
            K::ConditionalOperator => self.conditional(e, &n),
            K::CXXRewrittenBinaryOperator => {
                // Spelling: the operator and the operands as written. The
                // semantic form holds the selected call.
                self.header(e, &n)?;
                self.through(x.rewritten_semantic(e));
                Ok(())
            }
            K::InitListExpr => self.init_list(e, &n),
            K::CXXParenListInitExpr => self.paren_list(e, &n),
            K::CXXDefaultArgExpr => {
                let param = x.default_arg_param(e);
                let fp = self.ast.default_arg_fp(param);
                self.default_use(e, &n, param, self.ast.default_arg_expr(e), fp)
            }
            K::CXXDefaultInitExpr => {
                let field = x.default_init_field(e);
                let fp = self.ast.init_fp(field);
                self.default_use(e, &n, field, self.ast.default_init_expr(e), fp)
            }
            K::CompoundLiteralExpr => self.compound_literal(e, &n),
            K::CXXNewExpr => self.new_expr(e, &n),
            K::OffsetOfExpr => self.offsetof(e, &n),
            K::CoawaitExpr | K::CoyieldExpr => self.suspension(e, &n),
            K::ChooseExpr | K::GenericSelectionExpr => self.selection(e, &n),
            K::PseudoObjectExpr => self.pseudo_object(e, &n),
        }
    }

    /// Writes nothing for a node that only wraps `e`.
    fn through(&mut self, e: ExprId) {
        self.defer(&[Work::Expr(e)]);
    }

    /// The node's kind, its flags that are not spelling, its type.
    pub(super) fn header(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.expr_header(n.kind(), self.meaning_flags(e, n), n.ty())
    }

    /// The flags of a node that are not spelling.
    pub(super) fn meaning_flags(&self, e: ExprId, n: &ExprNode) -> u8 {
        let ExprFlagRoles { semantic, spelling_only: _, conditional_abi } =
            expr_roles(n.kind()).flag_roles;
        n.raw_bits() & semantic | self.abi_flags(e, n, conditional_abi)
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
        // `DESIGNATED`, the one flag of its mask, has no query: only the
        // extent as written reads it. The list holds what each designator
        // chose.
        if n.kind() == K::InitListExpr {
            return 0;
        }
        n.raw_bits() & mask
    }

    /// The header, then every header word by its role.
    pub(super) fn node(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.header(e, n)?;
        self.node_words(n)
    }

    pub(super) fn node_words(&mut self, n: &ExprNode) -> Written {
        let roles = expr_roles(n.kind());
        let words = Words { flags: n.raw_bits(), aux: u16::from(n.aux()), a: n.a(), b: n.b() };
        if n.kind() == K::IntegerLiteral {
            // Spelling: `aux`, the radix.
            return self.words(words, &[(&roles.a, n.a()), (&roles.b, n.b())]);
        }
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
    /// the alignment an `alignof` of a declaration keeps. The operand of an
    /// `alignof` without one is also written as the declaration it names,
    /// whose alignment its type does not have.
    fn unary_trait(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let fixed = x.fixed_alignof(e);
        let operand = match x.trait_type_arg(e) {
            Some(t) => t,
            // `operand()` does not take this kind.
            None => x.get(id(n.a())?).ty(),
        };
        self.result(e, n, fixed.unwrap_or(0))?;
        self.ty(operand)?;
        let kind = x.trait_kind(e);
        if fixed.is_some() || (kind != TraitKind::AlignOf && kind != TraitKind::PreferredAlignOf) {
            return Ok(());
        }
        if let Some(d) = kiln_oven::alignof_operand_decl(self.ast, e) {
            return self.declared_alignment(d);
        }
        self.none();
        Ok(())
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
        let d = x.decl(e);
        if n.deps().contains(ExprDeps::LOCAL) && !self.is_init_capture(d) {
            return Err(UnknownReason::ErrorNode);
        }
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.decl_ref(d)
    }

    /// Whether `d` is the variable of an init-capture.
    ///
    /// Substitution builds a reference to a local variable of a template
    /// anew, and the new one names the specialization's own variable, which
    /// has no mark. But the call operators instantiated from one generic
    /// lambda share the closure and so the variable of an init-capture with
    /// the pattern. It keeps `DEPENDENT_CTX`, and the new reference is marked
    /// `LOCAL` again: no dependence.
    fn is_init_capture(&self, d: DeclId) -> bool {
        let owner = self.ast.decls.get(d).ctx();
        owner.and_then(|f| self.ast.call_op_lambda(f)).is_some_and(|l| {
            let captures = &self.ast.exprs.lambdas.get(l).captures;
            // `c.init` says what is meant and decides nothing: the variable
            // of any other capture is declared outside the lambda, so its
            // context is not the lambda's call operator.
            captures.iter().any(|c| c.init && c.var == Some(d))
        })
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

    /// The stored value, then the operand. An immediate call in a default
    /// argument or default member initializer has its value at the use.
    fn constant_expr(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.node(e, n)?;
        let x = &self.ast.exprs;
        if x.constant_value(e).is_some() {
            return Ok(());
        }
        let at_use = match self.uses.located {
            Some(u) => x.use_immediate(u, e),
            None => x.default_immediate_value(e),
        };
        if let Some(v) = at_use {
            self.value(v)
        } else {
            self.none();
            Ok(())
        }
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
        let x = &self.ast.exprs;
        let source = x.opaque_source(e);
        let (index, first) = self.locals.opaque(source.unwrap_or(e));
        self.out.byte(if first { tag::OPAQUE } else { tag::OPAQUE_AGAIN });
        self.out.u32(index);
        if !first {
            return Ok(());
        }
        if let Some(source) = source {
            self.through(source);
            return Ok(());
        }
        // The exception object a handler's variable is initialized from.
        self.header(e, x.get(e))?;
        self.none();
        Ok(())
    }

    /// A reference to `d`, or nothing.
    fn opt_ref(&mut self, d: Option<DeclId>) -> Written {
        if let Some(d) = d {
            self.decl_ref(d)
        } else {
            self.none();
            Ok(())
        }
    }

    /// Defers the expressions of `list`, after its length; `after` follows
    /// them.
    fn exprs(&mut self, list: ListId, after: &[Work]) {
        let ast = self.ast;
        self.count(ast.lists.len(list));
        let mut items: Vec<Work> = ast.lists.iter::<ExprId>(list).map(Work::Expr).collect();
        items.extend(after);
        self.defer(&items);
    }

    /// A source-location builtin: its kind and its value here, or at the
    /// use of the default argument or default member initializer it is
    /// written in. It has none in the initializer itself.
    fn source_loc(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        self.header(e, n)?;
        self.out.byte(n.aux());
        let Some(values) = x.source_loc_values(self.uses.located.unwrap_or(e)) else {
            self.none();
            return Ok(());
        };
        // Location: where the values are for. The context decided the
        // function's name and nothing else.
        let SourceLocValues { file, file_name, function, line, column, location, at: _, ctx: _ } =
            *values;
        let value = match x.source_loc_kind(e) {
            SourceLocKind::Line => return self.position(Site::Line, line),
            SourceLocKind::Column => return self.position(Site::Column, column),
            SourceLocKind::File => Some(file),
            SourceLocKind::FileName => Some(file_name),
            SourceLocKind::Function => Some(function),
            SourceLocKind::SourceLocStruct => location,
        };
        match value {
            Some(v) => self.value(v),
            None => Err(UnknownReason::ErrorNode),
        }
    }

    /// A line or a column.
    fn position(&mut self, site: Site, value: u32) -> Written {
        self.masked(site, |w| {
            w.out.byte(tag::WORD);
            w.out.u32(value);
            Ok(())
        })
    }

    /// `a op= b`: the operator, the types it converts to and computes in.
    fn compound_assign(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let CompoundAssignExtra { rhs, lhs_ty, result_ty } = *self.ast.exprs.compound_assign(e);
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.ty(lhs_ty)?;
        self.ty(result_ty)?;
        self.defer(&[Work::Expr(id(n.a())?), Work::Expr(rhs)]);
        Ok(())
    }

    fn conditional(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let [yes, no] = self.ast.exprs.cond_arms(e);
        self.header(e, n)?;
        self.defer(&[Work::Expr(id(n.a())?), Work::Expr(yes), Work::Expr(no)]);
        Ok(())
    }

    /// The semantic form of a braced list: the member of a union it
    /// initializes, the initializers, the one of the elements after them.
    fn init_list(&mut self, e: ExprId, n: &ExprNode) -> Written {
        // Location: the closing brace.
        let InitListExtra { array_filler, union_field, rbrace: _ } = *self.ast.exprs.init_list(e);
        self.header(e, n)?;
        self.opt_ref(union_field)?;
        self.exprs(id(n.a())?, &[Work::OptExpr(array_filler)]);
        Ok(())
    }

    /// `T(a, b)` of an aggregate, as a braced list.
    fn paren_list(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        self.header(e, n)?;
        self.opt_ref(x.paren_list_union_field(e))?;
        self.exprs(x.paren_list_inits(e), &[Work::OptExpr(x.paren_list_filler(e))]);
        Ok(())
    }

    /// A default argument or default member initializer, written where it
    /// is used.
    ///
    /// The tree the uses share is written once in a run, as a stream of its
    /// own whose digest stands at each use. A tree sema rebuilt for one use
    /// can name the variable that extends a temporary, and one with
    /// source-location values has other values at each use: both are written
    /// in place. The block-scope types of `scope`, the parameter or the
    /// field, are defined in the stream the tree goes to.
    fn default_use(
        &mut self,
        e: ExprId,
        n: &ExprNode,
        scope: DeclId,
        tree: Option<ExprId>,
        fp: FpOverride,
    ) -> Written {
        let x = &self.ast.exprs;
        let Some(tree) = tree else { return Err(UnknownReason::ErrorNode) };
        if fp != FpOverride::NONE {
            return Err(fact("floating-point pragma"));
        }
        self.header(e, n)?;
        let rebuilt = x.default_arg_rewritten(e).is_some();
        let outer = self.uses.located;
        let located = outer.or_else(|| x.source_loc_values(e).map(|_| e));
        if !rebuilt
            && located.is_none()
            && let Some(Shared { digest, refs, defined, named }) = self.names.defaults.0.get(&tree)
        {
            if !self.is_discarded() {
                self.refs.extend(refs);
            }
            // The stream holds them through the digest, discarded or not.
            self.defined.extend(defined);
            self.names.named.extend(named);
            let digest = *digest;
            self.embed(digest);
            return Ok(());
        }
        if self.uses.active.contains(&tree) {
            return Err(fact("default initializer that contains itself"));
        }
        self.uses.active.push(tree);
        if rebuilt || located.is_some() {
            self.uses.located = located;
            self.out.bytes(&[tag::AT_USE, u8::from(rebuilt)]);
            self.defer(&[Work::Expr(tree), Work::EndUse(outer)]);
        } else {
            let out = std::mem::replace(&mut self.out, Stream::new());
            let locals = std::mem::take(&mut self.locals);
            let discarded = std::mem::take(&mut self.discarded);
            let reached_types = std::mem::take(&mut self.reached_types);
            let (refs, defined) = (self.refs.len(), self.defined.len());
            let named = self.names.named_mark();
            let masks = std::mem::take(&mut self.masks);
            self.uses.outer.push(Outer {
                out,
                masks,
                locals,
                refs,
                defined,
                named,
                discarded,
                reached_types,
            });
            self.defer(&[Work::Expr(tree), Work::EndShared]);
        }
        self.number_scope(scope);
        Ok(())
    }

    /// The tree of a use written in place is whole.
    pub(super) fn end_use(&mut self, located: Option<ExprId>) {
        self.uses.active.pop();
        self.uses.located = located;
    }

    /// The tree the uses share is whole: its digest goes to the stream that
    /// waited for it.
    pub(super) fn end_shared(&mut self) -> Written {
        let (Some(tree), Some(o)) = (self.uses.active.pop(), self.uses.outer.pop()) else {
            unreachable!("invariant: `default_use` pushes both before it defers the end")
        };
        self.check_numbered()?;
        let Outer { out, masks, locals, refs, defined, named, discarded, reached_types } = o;
        let digest = self.digest();
        self.out = out;
        self.masks = masks;
        self.locals = locals;
        self.discarded = discarded;
        self.reached_types = reached_types;
        let refs = sorted(self.refs.split_off(refs));
        if !self.is_discarded() {
            self.refs.extend(&refs);
        }
        self.embed(digest);
        let defined = self.defined[defined..].into();
        let named = self.names.named_since(named);
        self.names.defaults.0.insert(tree, Shared { digest, refs, defined, named });
        Ok(())
    }

    /// `(T){...}`: the initializer. An array literal of a default argument
    /// or default member initializer is a static variable without a name.
    /// No row could be paired for it: its facts and its initializer are
    /// written here.
    fn compound_literal(&mut self, e: ExprId, n: &ExprNode) -> Written {
        self.header(e, n)?;
        self.out.byte(n.aux());
        let x = &self.ast.exprs;
        if let Some(d) = x.compound_literal_var(e) {
            return self.variable(d);
        }
        self.through(x.compound_literal_init(e));
        Ok(())
    }

    /// `new`: the created type, the selected functions, then the placement
    /// arguments, the bound and the initializer.
    fn new_expr(&mut self, e: ExprId, n: &ExprNode) -> Written {
        // Location: the type's.
        let NewExtra {
            allocated_ty,
            array_size,
            init,
            placement,
            operator_new,
            operator_delete,
            type_loc: _,
        } = *self.ast.exprs.new_extra(e);
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.ty(allocated_ty)?;
        self.opt_ref(operator_new)?;
        self.opt_ref(operator_delete)?;
        let after = [Work::OptExpr(array_size), Work::OptExpr(init)];
        if let Some(list) = placement {
            self.exprs(list, &after);
        } else {
            self.none();
            self.defer(&after);
        }
        Ok(())
    }

    /// `offsetof`: the offset, or the steps that compute it when an index
    /// is not constant.
    fn offsetof(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let x = &self.ast.exprs;
        let Some(steps) = x.offsetof_layout(e) else {
            return self.result(e, n, x.offsetof_value(e));
        };
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.count(steps.len());
        let mut indices = Vec::new();
        for step in steps {
            match *step {
                OffsetofStep::Offset(bytes) => {
                    self.out.byte(0);
                    self.out.u64(bytes);
                }
                OffsetofStep::Index { index, elem_size } => {
                    self.out.byte(1);
                    self.out.u64(elem_size);
                    indices.push(Work::Expr(index));
                }
            }
        }
        self.defer(&indices);
        Ok(())
    }

    /// `co_await` and `co_yield`: how it suspends, the awaiter, and the
    /// three calls on it.
    fn suspension(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let ast = self.ast;
        let Some(parts) = ast.exprs.coawait_parts(e, &ast.lists) else {
            return Err(UnknownReason::ErrorNode);
        };
        // Spelling: the operand as written; the awaiter is made from it.
        // The opaque value stands for the awaiter in the calls.
        let CoawaitParts { operand: _, common, ready, suspend, resume, opaque: _ } = parts;
        self.header(e, n)?;
        self.out.byte(n.aux());
        self.locals.opaque(common);
        self.defer(&[
            Work::Expr(common),
            Work::Expr(ready),
            Work::Expr(suspend),
            Work::Expr(resume),
        ]);
        Ok(())
    }

    /// `__builtin_choose_expr` and `_Generic`: the selected operand. The
    /// others are not evaluated.
    fn selection(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let Some(selected) = self.ast.exprs.selected_operand(e) else {
            return Err(UnknownReason::ErrorNode);
        };
        self.header(e, n)?;
        self.through(selected);
        Ok(())
    }

    /// The semantic expressions in the order of their evaluation, and
    /// which of them is the value. The first of the list is the form as
    /// written.
    fn pseudo_object(&mut self, e: ExprId, n: &ExprNode) -> Written {
        let ast = self.ast;
        let semantic = ast.exprs.pseudo_semantics(e, &ast.lists);
        self.header(e, n)?;
        self.out.u32(n.b());
        self.count(semantic.len());
        let items: Vec<Work> = semantic.into_iter().map(Work::Expr).collect();
        self.defer(&items);
        Ok(())
    }
}
