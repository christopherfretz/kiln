//! The odr-use verifier over definitions, V1 of `KILN_VERIFY_ODR_USES`
//! (spec/ast.md §29.6.10).
//!
//! [`verify_definitions`] walks every function body, mem-initializer list
//! and namespace- or class-scope variable initializer that is a definition
//! of this unit (not a template pattern, not owned by an imported unit;
//! instantiated and implicitly defined ones included). For every function
//! or variable a node carries in a potentially-evaluated position, the
//! query [`kiln_ast::Ast::odr_use`] must not answer `NotUsed`: each such
//! answer is an [`OdrFault`]. A block-scope declaration is walked with its
//! initializer, the positions its type keeps (an array bound, a template
//! argument, `TP<&gv>`) and its `cleanup` function: the positions an
//! instantiation keeps from the template definition (spec/ast.md §29.6.5
//! D3). In a definition an instantiation made, each block-scope
//! declaration of a new entity must also be linked to the declaration it
//! was declared from (a declared-from edge, `OdrUses::note_decl_edge`, or
//! a pattern step), else it is an [`OdrFault`] of site
//! [`OdrSite::Unlinked`].
//!
//! The walk is its own: the definition hash walk (`odr_def`) does not
//! track unevaluated operands or discarded branches, and its scheme is
//! frozen. Like it, the `match`es over expression and statement kinds
//! have no wildcard arm, so a new kind does not compile until it is
//! classified here.
//!
//! Skipped: the unevaluated operands of [expr.context] (`sizeof`,
//! `alignof`, `noexcept`, `typeid` of an operand that is not a polymorphic
//! glvalue, requires-expressions, concept-ids, the type traits),
//! references sema marked as not an odr-use, a pure virtual function not
//! named by a qualified name or named to form a pointer to member, a
//! trivial default constructor of a value-initialization (zero-initialization
//! only), the definition of an implicitly defined function that answers
//! `NotUsed` (sema defines a lambda's conversion function where a default
//! argument no call uses names it), the discarded branch of an
//! `if constexpr`, lambda bodies (their call operators are definitions of
//! their own), reflections (naming is not an odr-use), and the forms the
//! walk does not model yet: `_Generic` (a C form), expansion statements
//! and the attribute arguments other than `cleanup`'s function. In a
//! constant expression of a type (a template argument, an array bound),
//! a variable named other than by taking its address (read as a constant
//! or bound to a reference parameter, which the walk does not tell
//! apart). In a type: what was substituted for a template parameter
//! (written and checked where the argument is), the operands of
//! `decltype` and `typeof` (unevaluated), a deduced type, function types
//! and classes' members. A skipped form only lowers coverage: it can hide a fault,
//! never make one.

use kiln_ast::attr::AttrKind;
use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::decl::DeclFlags;
use kiln_ast::expr::{ExprKind as E, NonOdrUse, UnaryOp};
use kiln_ast::odr_uses::{OdrUseState, is_entity, pattern_step};
use kiln_ast::stmt::{IfKind, StmtKind as S};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, TypeView};
use kiln_ast::{ArgListId, Ast, AttrId, DeclId, ExprId, QualType, StmtId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;

use crate::odr::is_templated;

/// How a node carries the entity of an [`OdrFault`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OdrSite {
    /// A name: an id-expression or member access.
    Name,
    /// The constructor of a construct-expression.
    Constructor,
    /// The destructor of a bound temporary.
    Destructor,
    /// The allocation function of a new-expression.
    OperatorNew,
    /// The deallocation function of a new- or delete-expression.
    OperatorDelete,
    /// A template argument or array bound of a block-scope declaration's
    /// type.
    Type,
    /// The function of a `cleanup` attribute.
    Cleanup,
    /// A block-scope declaration of an instantiation that declares a new
    /// entity and is linked to no declaration it was declared from.
    Unlinked,
}

impl OdrSite {
    /// The spelling in a fault message.
    pub fn name(self) -> &'static str {
        match self {
            OdrSite::Name => "named",
            OdrSite::Constructor => "constructor",
            OdrSite::Destructor => "destructor of a temporary",
            OdrSite::OperatorNew => "operator new",
            OdrSite::OperatorDelete => "operator delete",
            OdrSite::Type => "in a declared type",
            OdrSite::Cleanup => "cleanup function",
            OdrSite::Unlinked => "declared by an instantiation",
        }
    }
}

/// An entity that a definition of this unit odr-uses while the query
/// answers `NotUsed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OdrFault {
    /// The entity (its first declaration).
    pub entity: DeclId,
    /// The node that carries it.
    pub loc: Loc,
    /// The definition being walked: a function or variable.
    pub holder: DeclId,
    /// How the node carries the entity.
    pub site: OdrSite,
}

/// The faults of every definition of this unit (module comment), in
/// declaration order of the holders. Run on the finished unit.
pub fn verify_definitions(ast: &Ast) -> Vec<OdrFault> {
    let mut v = Verifier {
        ast,
        holder: ast.tu,
        stack: Vec::new(),
        shared: FxHashSet::default(),
        faults: Vec::new(),
        reported: FxHashSet::default(),
        made: false,
        edges: ast.odr_uses.decl_edges().iter().map(|&(i, _)| i).collect(),
    };
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.has(DeclFlags::INVALID)
            || n.has(DeclFlags::DEPENDENT_CTX)
            || ast.modules.owner(d).unit != 0
        {
            continue;
        }
        let kind = n.kind();
        if kind.is_function() {
            let Some(body) = ast.decls.function(d).and_then(|f| f.body) else { continue };
            if is_templated(ast, d) || implicit_unused(ast, d) {
                continue;
            }
            v.holder = d;
            v.made = made_by_instantiation(ast, d);
            for i in ast.ctor_inits(d) {
                v.stack.push(Work::Expr(i.init));
            }
            v.stack.push(Work::Stmt(body));
            v.run();
        } else if is_entity(ast, d) && !local(ast, d) && !is_templated(ast, d) {
            let Some(init) = ast.decls.var(d).and_then(|x| x.init) else { continue };
            v.holder = d;
            v.made = false;
            v.stack.push(Work::Expr(init));
            v.run();
        }
    }
    v.faults
}

/// Whether function `d` is implicitly defined and answers `NotUsed`: sema
/// defined it eagerly from a context whose marks do not count (the
/// conversion function of a lambda in a default argument no call uses),
/// so the names its definition carries need not count either.
fn implicit_unused(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).has(DeclFlags::IMPLICIT)
        && ast.odr_use(ast.first(d)).is_some_and(|a| a.state == OdrUseState::NotUsed)
}

/// Whether the body of function `f` was made by an instantiation: `f`,
/// or a function or class around it, was instantiated or rebuilt from a
/// pattern (a local class member and a closure's call operator of an
/// instantiated function included). Not when one of them is an explicit
/// specialization (a member's included): its body is written
/// ([temp.expl.spec]); nor when the function's pattern has no body: a
/// friend declared in a class template and defined outside it is
/// written, and a defaulted function's body is synthesized.
pub(crate) fn made_by_instantiation(ast: &Ast, f: DeclId) -> bool {
    let mut cur = Some(f);
    for _ in 0..256 {
        let Some(decl) = cur else { break };
        let node = ast.decls.get(decl);
        let kind = node.kind();
        if kind.is_function() || kiln_ast::assoc::is_class_kind(kind) {
            let first = ast.first(decl);
            let explicit = ast.spec_info(first).map(|(_, s)| s.kind)
                == Some(SpecKind::ExplicitSpecialization)
                || ast.member_spec_info(first).map(|(_, s)| s.kind)
                    == Some(SpecKind::ExplicitSpecialization);
            if explicit {
                return false;
            }
            if let Some(pattern) = pattern_step(ast, first) {
                return !kind.is_function()
                    || ast
                        .redecls_of(pattern)
                        .any(|r| ast.decls.function(r).is_some_and(|f| f.body.is_some()));
            }
            if kind.is_function() && node.has(DeclFlags::DEPENDENT_CTX) {
                return false;
            }
        }
        cur = node.ctx();
    }
    false
}

/// Whether variable `d` is declared at block scope (its initializer is
/// walked with the enclosing function's body).
fn local(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).ctx().is_some_and(|c| ast.decls.get(c).kind().is_function())
}

enum Work {
    Expr(ExprId),
    Stmt(StmtId),
    Decl(DeclId),
}

struct Verifier<'a> {
    ast: &'a Ast,
    holder: DeclId,
    stack: Vec<Work>,
    /// Shared default arguments and default member initializers already
    /// walked: the answers do not depend on the holder.
    shared: FxHashSet<ExprId>,
    faults: Vec<OdrFault>,
    reported: FxHashSet<DeclId>,
    /// Whether the definition being walked was made by an instantiation
    /// (`made_by_instantiation`).
    made: bool,
    /// The entities with a declared-from edge.
    edges: FxHashSet<DeclId>,
}

impl Verifier<'_> {
    fn run(&mut self) {
        while let Some(w) = self.stack.pop() {
            match w {
                Work::Expr(e) => self.expr(e),
                Work::Stmt(s) => self.stmt(s),
                Work::Decl(d) => self.decl(d),
            }
        }
    }

    /// Faults if entity `d`, carried at `loc`, answers `NotUsed` (once per
    /// entity).
    fn check(&mut self, d: DeclId, loc: Loc, site: OdrSite) {
        let ast = self.ast;
        let first = ast.first(d);
        if !is_entity(ast, first)
            || ast.decls.builtin_id(first).is_some()
            || ast.decls.lib_builtin(first).is_some()
        {
            return;
        }
        if ast.odr_use(first).is_some_and(|a| a.state == OdrUseState::NotUsed)
            && self.reported.insert(first)
        {
            self.faults.push(OdrFault { entity: first, loc, holder: self.holder, site });
        }
    }

    /// Whether `e` names a pure virtual function other than by an
    /// explicitly qualified name, or forms a pointer to member to it: not
    /// an odr-use ([basic.def.odr]/7).
    fn pure_virtual_not_named(&self, e: ExprId) -> bool {
        let ast = self.ast;
        let d = ast.exprs.decl(e);
        if !ast.decls.function(d).is_some_and(|f| f.spec.is_pure()) {
            return false;
        }
        // A `DeclRefExpr` naming a non-static member function forms a
        // pointer to member; a member access names it qualified only
        // with a written nested-name-specifier.
        ast.exprs.get(e).kind() == E::DeclRefExpr
            || ast.exprs.decl_ref_extra(e).is_none_or(|x| x.qualifier.is_none())
    }

    fn children(&mut self, e: ExprId) {
        let ast = self.ast;
        let kids = ast.exprs.children(e, &ast.lists);
        self.stack.extend(kids.into_iter().rev().map(Work::Expr));
    }

    fn shared(&mut self, e: Option<ExprId>) {
        if let Some(e) = e
            && self.shared.insert(e)
        {
            self.stack.push(Work::Expr(e));
        }
    }

    #[allow(
        clippy::too_many_lines,
        clippy::match_same_arms,
        reason = "one arm per expression kind, grouped by why it is walked or skipped"
    )]
    fn expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let x = &ast.exprs;
        let n = x.get(e);
        let loc = n.loc();
        match n.kind() {
            E::DeclRefExpr | E::MemberExpr => {
                if x.non_odr_use(e) == NonOdrUse::None && !self.pure_virtual_not_named(e) {
                    self.check(x.decl(e), loc, OdrSite::Name);
                }
                self.children(e);
            }
            E::CXXConstructExpr | E::CXXTemporaryObjectExpr | E::CXXInheritedCtorInitExpr => {
                // Value-initialization by a trivial default constructor
                // only zero-initializes: the constructor is not invoked
                // ([dcl.init.general]/9).
                let zeroing = n.kind() != E::CXXInheritedCtorInitExpr
                    && x.construct_info(e).zeroing
                    && ast.is_trivial_default_construction(e);
                if !zeroing {
                    self.check(x.constructor(e), loc, OdrSite::Constructor);
                }
                self.children(e);
            }
            E::CXXNewExpr => {
                let extra = x.new_extra(e);
                let (new, delete) = (extra.operator_new, extra.operator_delete);
                if let Some(f) = new {
                    self.check(f, loc, OdrSite::OperatorNew);
                }
                if let Some(f) = delete {
                    self.check(f, loc, OdrSite::OperatorDelete);
                }
                self.children(e);
            }
            E::CXXDeleteExpr => {
                if let Some(f) = x.operator_delete(e) {
                    self.check(f, loc, OdrSite::OperatorDelete);
                }
                self.children(e);
            }
            E::CXXBindTemporaryExpr => {
                self.check(x.bound_destructor(e), loc, OdrSite::Destructor);
                self.children(e);
            }
            // The shared initializer behind the node: the parameter's
            // default argument, the field's default member initializer.
            E::CXXDefaultArgExpr => self.shared(ast.default_arg_expr(e)),
            E::CXXDefaultInitExpr => self.shared(ast.default_init_expr(e)),
            E::StmtExpr => self.stack.push(Work::Stmt(x.stmt_expr_body(e))),
            E::CXXTypeidExpr => {
                if x.typeid_potentially_evaluated(e) {
                    self.children(e);
                }
            }
            // Unevaluated operands ([expr.context]/1), reflections (not an
            // odr-use) and `_Generic` (not modelled: the controlling
            // operand is unevaluated and only the selected association is
            // evaluated).
            E::CXXNoexceptExpr
            | E::UnaryExprOrTypeTraitExpr
            | E::TypeTraitExpr
            | E::ArrayTypeTraitExpr
            | E::ExpressionTraitExpr
            | E::SizeOfPackExpr
            | E::RequiresExpr
            | E::ConceptSpecializationExpr
            | E::CXXReflectExpr
            | E::GenericSelectionExpr => {}
            // Owned by another node, which walks it: the source of an
            // `OpaqueValueExpr`.
            E::OpaqueValueExpr => {}
            // Everything else: the children (a lambda's are its
            // init-captures; its body is its call operator's definition).
            E::IntegerLiteral
            | E::FloatingLiteral
            | E::CharacterLiteral
            | E::StringLiteral
            | E::CXXBoolLiteralExpr
            | E::CXXNullPtrLiteralExpr
            | E::UserDefinedLiteral
            | E::ImaginaryLiteral
            | E::EmbedExpr
            | E::GNUNullExpr
            | E::CXXThisExpr
            | E::PredefinedExpr
            | E::SourceLocExpr
            | E::UnresolvedLookupExpr
            | E::UnresolvedMemberExpr
            | E::DependentScopeDeclRefExpr
            | E::CXXDependentScopeMemberExpr
            | E::SubstNonTypeTemplateParmExpr
            | E::SubstNonTypeTemplateParmPackExpr
            | E::FunctionParmPackExpr
            | E::UnaryOperator
            | E::BinaryOperator
            | E::CompoundAssignOperator
            | E::ConditionalOperator
            | E::BinaryConditionalOperator
            | E::ArraySubscriptExpr
            | E::ParenExpr
            | E::CallExpr
            | E::CXXMemberCallExpr
            | E::CXXOperatorCallExpr
            | E::CXXRewrittenBinaryOperator
            | E::ParenListExpr
            | E::ImplicitCastExpr
            | E::CStyleCastExpr
            | E::CXXFunctionalCastExpr
            | E::CXXStaticCastExpr
            | E::CXXConstCastExpr
            | E::CXXReinterpretCastExpr
            | E::CXXDynamicCastExpr
            | E::BuiltinBitCastExpr
            | E::InitListExpr
            | E::ImplicitValueInitExpr
            | E::DesignatedInitExpr
            | E::CXXScalarValueInitExpr
            | E::CXXParenListInitExpr
            | E::ArrayInitLoopExpr
            | E::ArrayInitIndexExpr
            | E::CXXStdInitializerListExpr
            | E::CompoundLiteralExpr
            | E::NoInitExpr
            | E::DesignatedInitUpdateExpr
            | E::MaterializeTemporaryExpr
            | E::ExprWithCleanups
            | E::CXXPseudoDestructorExpr
            | E::CXXThrowExpr
            | E::OffsetOfExpr
            | E::LambdaExpr
            | E::PackExpansionExpr
            | E::CXXFoldExpr
            | E::PackIndexingExpr
            | E::CXXUnresolvedConstructExpr
            | E::CoawaitExpr
            | E::DependentCoawaitExpr
            | E::CoyieldExpr
            | E::ConstantExpr
            | E::AddrLabelExpr
            | E::ChooseExpr
            | E::VAArgExpr
            | E::AtomicExpr
            | E::ShuffleVectorExpr
            | E::ConvertVectorExpr
            | E::ExtVectorElementExpr
            | E::CXXSpliceExpr
            | E::RecoveryExpr
            | E::CXXExpansionSelectExpr
            | E::PseudoObjectExpr
            | E::IntegerPackExpr => self.children(e),
        }
    }

    #[allow(
        clippy::too_many_lines,
        clippy::match_same_arms,
        reason = "one arm per statement kind, grouped by why it is walked or skipped"
    )]
    fn stmt(&mut self, s: StmtId) {
        let ast = self.ast;
        let st = &ast.stmts;
        let expr = |e: ExprId| Work::Expr(e);
        let push = |w: &mut Vec<Work>, items: [Option<Work>; 6]| {
            w.extend(items.into_iter().rev().flatten());
        };
        match st.get(s).kind() {
            S::CompoundStmt => {
                let l = st.compound_body(s);
                let items: Vec<StmtId> = ast.lists.iter::<StmtId>(l).collect();
                self.stack.extend(items.into_iter().rev().map(Work::Stmt));
            }
            S::DeclStmt => {
                let l = st.decl_stmt_decls(s);
                let items: Vec<DeclId> = ast.lists.iter::<DeclId>(l).collect();
                self.stack.extend(items.into_iter().rev().map(Work::Decl));
            }
            S::ExprStmt => self.stack.push(expr(st.expr_stmt_expr(s))),
            S::NullStmt | S::BreakStmt | S::ContinueStmt | S::GotoStmt => {}
            S::IfStmt => {
                let d = *st.if_data(s);
                // The discarded branch of an `if constexpr` is not walked;
                // with the value unknown, neither branch is.
                let (then, els) = if st.if_kind(s) == IfKind::Constexpr {
                    match d.cond.and_then(|c| self.constant_truth(c)) {
                        Some(true) => (d.then, None),
                        Some(false) => (None, d.els),
                        None => (None, None),
                    }
                } else {
                    (d.then, d.els)
                };
                push(
                    &mut self.stack,
                    [
                        d.init.map(Work::Stmt),
                        d.cond_var.map(Work::Decl),
                        d.cond.map(expr),
                        then.map(Work::Stmt),
                        els.map(Work::Stmt),
                        None,
                    ],
                );
            }
            S::SwitchStmt => {
                let d = *st.switch_data(s);
                push(
                    &mut self.stack,
                    [
                        d.init.map(Work::Stmt),
                        d.cond_var.map(Work::Decl),
                        Some(expr(d.cond)),
                        Some(Work::Stmt(d.body)),
                        None,
                        None,
                    ],
                );
            }
            S::CaseStmt => {
                let d = *st.case_data(s);
                push(
                    &mut self.stack,
                    [Some(expr(d.lhs)), d.rhs.map(expr), Some(Work::Stmt(d.sub)), None, None, None],
                );
            }
            S::DefaultStmt => self.stack.push(Work::Stmt(st.default_sub(s))),
            S::WhileStmt | S::DoStmt | S::ForStmt => {
                let d = *st.loop_data(s);
                push(
                    &mut self.stack,
                    [
                        d.init.map(Work::Stmt),
                        d.cond_var.map(Work::Decl),
                        d.cond.map(expr),
                        d.inc.map(expr),
                        d.body.map(Work::Stmt),
                        None,
                    ],
                );
            }
            S::CXXForRangeStmt => {
                let d = *st.range_for_data(s);
                push(
                    &mut self.stack,
                    [
                        d.init.map(Work::Stmt),
                        Some(Work::Decl(d.range)),
                        d.begin.map(Work::Decl),
                        d.end.map(Work::Decl),
                        d.cond.map(expr),
                        d.inc.map(expr),
                    ],
                );
                self.stack.push(Work::Stmt(d.body));
                self.stack.push(Work::Decl(d.loop_var));
            }
            S::ReturnStmt => {
                if let Some(e) = st.return_value(s) {
                    self.stack.push(expr(e));
                }
            }
            S::LabelStmt | S::AttributedStmt => self.stack.push(Work::Stmt(st.sub_stmt(s))),
            S::IndirectGotoStmt => self.stack.push(expr(st.indirect_goto_target(s))),
            S::CXXTryStmt => {
                let l = st.try_handlers(s);
                let items: Vec<StmtId> = ast.lists.iter::<StmtId>(l).collect();
                self.stack.extend(items.into_iter().rev().map(Work::Stmt));
                self.stack.push(Work::Stmt(st.try_block(s)));
            }
            S::CXXCatchStmt => {
                self.stack.push(Work::Stmt(st.catch_block(s)));
                if let Some(v) = st.catch_var(s) {
                    self.stack.push(Work::Decl(v));
                }
            }
            S::CoroutineBodyStmt => {
                let d = *st.coroutine_body(s);
                let moves: Vec<StmtId> = ast.lists.iter::<StmtId>(d.param_moves).collect();
                self.stack.extend(moves.into_iter().rev().map(Work::Stmt));
                push(
                    &mut self.stack,
                    [
                        Some(Work::Stmt(d.promise_stmt)),
                        Some(expr(d.allocate)),
                        Some(expr(d.init_suspend)),
                        Some(Work::Stmt(d.body)),
                        d.on_exception.map(Work::Stmt),
                        d.on_fallthrough.map(Work::Stmt),
                    ],
                );
                push(
                    &mut self.stack,
                    [
                        Some(expr(d.final_suspend)),
                        Some(expr(d.deallocate)),
                        Some(expr(d.return_value)),
                        d.result_decl.map(Work::Decl),
                        d.return_stmt.map(Work::Stmt),
                        d.return_on_alloc_failure.map(Work::Stmt),
                    ],
                );
            }
            S::CoreturnStmt => {
                push(
                    &mut self.stack,
                    [
                        st.coreturn_operand(s).map(expr),
                        st.coreturn_promise_call(s).map(expr),
                        None,
                        None,
                        None,
                        None,
                    ],
                );
            }
            S::GCCAsmStmt => {
                let ops: Vec<ExprId> = st.asm_operands(s).iter().map(|o| o.expr).collect();
                self.stack.extend(ops.into_iter().rev().map(expr));
            }
            S::ContractAssertStmt => self.stack.push(expr(st.contract_cond(s))),
            // Not modelled yet (module comment).
            S::CXXExpansionStmt => {}
        }
    }

    /// A declaration of a block: a variable's initializer, the positions
    /// its type keeps and its `cleanup` function; in a definition an
    /// instantiation made, the link of a new entity to the declaration it
    /// was declared from.
    fn decl(&mut self, d: DeclId) {
        let ast = self.ast;
        let n = ast.decls.get(d);
        if self.made && !n.has(DeclFlags::IMPLICIT) && ast.first(d) == d && is_entity(ast, d) {
            let linked = self.edges.contains(&d) || pattern_step(ast, d).is_some();
            if !linked {
                self.faults.push(OdrFault {
                    entity: d,
                    loc: n.loc(),
                    holder: self.holder,
                    site: OdrSite::Unlinked,
                });
            }
        }
        let Some(var) = ast.decls.var(d) else { return };
        let init = var.init;
        let loc = n.loc();
        if let Some(ty) = n.ty() {
            self.ty(ty, loc, 0);
        }
        let attrs: Vec<AttrId> = ast.lists.iter::<AttrId>(ast.attrs.of_decl(d)).collect();
        for a in attrs {
            let a = *ast.attrs.get(a);
            if a.kind == AttrKind::CLEANUP
                && let Some(f) = DeclId::try_new(a.a)
            {
                self.check(f, loc, OdrSite::Cleanup);
            }
        }
        if let Some(init) = init {
            self.stack.push(Work::Expr(init));
        }
    }

    /// The positions type `q` keeps as written, at depth `depth`: array
    /// bounds and template arguments (module comment).
    fn ty(&mut self, q: QualType, loc: Loc, depth: u32) {
        if depth > 64 {
            return;
        }
        let ast = self.ast;
        let d = depth + 1;
        match ast.types.view(q.ty()) {
            TypeView::ConstantArray(a) => {
                if let Some(e) = a.size_expr {
                    self.arg_expr(e);
                }
                self.ty(a.elem, loc, d);
            }
            TypeView::VariableArray { elem, size } => {
                // Evaluated at run time: every name counts.
                self.stack.push(Work::Expr(size));
                self.ty(elem, loc, d);
            }
            TypeView::BitInt { width_expr: Some(e), .. }
            | TypeView::Vector { size_expr: Some(e), .. } => self.arg_expr(e),
            TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t)
            | TypeView::IncompleteArray(t)
            | TypeView::Paren(t)
            | TypeView::Complex(t)
            | TypeView::Atomic(t)
            | TypeView::MemberPointer { pointee: t, .. }
            | TypeView::ExtQual { base: t, .. }
            | TypeView::Typedef { underlying: t, .. }
            | TypeView::Using { underlying: t, .. }
            | TypeView::Elaborated { named: t, .. }
            | TypeView::Attributed { modified: t, .. } => self.ty(t, loc, d),
            TypeView::QualifiedArray { base, .. } => self.ty(QualType::new(base, 0), loc, d),
            TypeView::TemplateSpecialization { args, underlying, .. } => {
                self.args(args, loc, d);
                if let Some(u) = underlying {
                    self.ty(u, loc, d);
                }
            }
            _ => {}
        }
    }

    /// The template arguments of list `l` (`ty`).
    fn args(&mut self, l: ArgListId, loc: Loc, depth: u32) {
        let ast = self.ast;
        for a in ast.types.args(l).to_vec() {
            match a.view() {
                ArgView::Type(t) => self.ty(t, loc, depth),
                ArgView::Expr { expr, .. } => self.arg_expr(expr),
                ArgView::Value { value, .. } => match ast.consts.scalar(value) {
                    Some(Scalar::Pointer {
                        base: PtrBase::Decl(x) | PtrBase::Function(x), ..
                    }) => self.check(x, loc, OdrSite::Type),
                    Some(Scalar::MemberPtr { member, .. }) => {
                        self.check(member, loc, OdrSite::Type);
                    }
                    _ => {}
                },
                ArgView::Pack(p) => self.args(p, loc, depth + 1),
                ArgView::Null
                | ArgView::Template(_)
                | ArgView::TemplateExpansion { .. }
                | ArgView::Profile(_) => {}
            }
        }
    }

    /// The names of constant expression `e` as written in a type (a
    /// template argument, an array bound): a function, and a variable or
    /// member whose address it takes. A variable named
    /// otherwise is read as a constant or bound to a reference parameter,
    /// which the walk does not tell apart, so it is not checked (module
    /// comment); nor are unevaluated operands. Nor is a reference whose
    /// referent the address is of: a constant expression names a
    /// reference only when it is usable in constant expressions, which
    /// is no odr-use ([basic.def.odr]/5).
    fn arg_expr(&mut self, e: ExprId) {
        let ast = self.ast;
        let x = &ast.exprs;
        let mut stack = vec![(e, false)];
        while let Some((e, addr)) = stack.pop() {
            let n = x.get(e);
            match n.kind() {
                E::DeclRefExpr | E::MemberExpr => {
                    let d = x.decl(e);
                    let node = ast.decls.get(d);
                    let addr = addr && !node.ty().is_some_and(|t| ast.types.is_reference(t));
                    if x.non_odr_use(e) == NonOdrUse::None
                        && (addr || node.kind().is_function())
                        && !self.pure_virtual_not_named(e)
                    {
                        self.check(d, n.loc(), OdrSite::Name);
                    }
                }
                E::CXXNoexceptExpr
                | E::UnaryExprOrTypeTraitExpr
                | E::TypeTraitExpr
                | E::RequiresExpr
                | E::ConceptSpecializationExpr
                | E::CXXReflectExpr
                | E::CXXTypeidExpr => continue,
                _ => {}
            }
            let addr = n.kind() == E::UnaryOperator && x.unary_op(e) == UnaryOp::AddrOf;
            for c in x.children(e, &ast.lists).into_iter().rev() {
                stack.push((c, addr));
            }
        }
    }

    /// The value of an `if constexpr` condition, when it was computed.
    fn constant_truth(&self, c: ExprId) -> Option<bool> {
        let ast = self.ast;
        if ast.exprs.get(c).kind() != E::ConstantExpr {
            return None;
        }
        match ast.consts.scalar(ast.exprs.constant_value(c)?)? {
            Scalar::Bool { value, .. } => Some(value),
            Scalar::Int { bits, .. } => Some(!bits.is_zero()),
            _ => None,
        }
    }
}
