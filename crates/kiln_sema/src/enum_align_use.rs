//! Whether the alignment of an opaque enumeration was asked for before its
//! definition (spec/sema.md §4.2, "Alignment of an enumeration declared
//! before its definition"; WP-6404).
//!
//! `enum E : char;`, an `alignof(E)`, then `enum __attribute__((aligned(8)))
//! E : char { X };`: the operand has the opaque declaration's alignment if
//! something evaluated the alignment before the definition, otherwise the
//! definition's ([`kiln_ast::Ast::kept_alignof`]). clang computes the
//! alignment of a type at the first need and keeps it, so a "need" here is
//! one of clang's, by the form of the code: never one of kiln's own (a
//! warning, a dump, a speculative fold). There are three:
//! - an evaluation the language requires, or the check before C++23 that a
//!   `constexpr` function can be constant ([`Sema::ask_alignment_of`], from
//!   the evaluator's bridge);
//! - the checks at the end of a full-expression
//!   ([`Sema::ask_checked_alignments`]): an operand of an operator, or one
//!   converted implicitly to another type;
//! - code emitted where it is written ([`Sema::ask_finished_function`],
//!   [`Sema::ask_variable`]): a function that is not inline, and the
//!   initializer of a variable with static storage duration.
//!
//! The last two evaluate a call there ([`Sema::ask_by_evaluation`]): a
//! `constexpr` function asks for what its evaluation reaches.

use kiln_abi::emission::{Emission, EmissionOpts, Emit};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, CastKind, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::stmt::StmtKind;
use kiln_ast::types::{BuiltinType, TypeView};
use kiln_ast::{DeclId, ExprId, QualType, StmtId};
use kiln_source::fx::FxHashSet;

use crate::Sema;
use crate::imported_used::Walk;

/// Bound on the nodes looked at in one walk.
const MAX_NODES: usize = 1_000_000;

impl Sema<'_, '_> {
    /// Whether anything below can matter: an enumeration was declared
    /// without its definition.
    fn asks_alignments(&self) -> bool {
        self.opaque_enum_uses.declared && !self.in_template()
    }

    /// The enumerations without a definition that `ty` holds by value.
    fn open_enums(&self, ty: QualType) -> Vec<DeclId> {
        let mut found = Vec::new();
        if !self.opaque_enum_uses.declared {
            return found;
        }
        let mut classes = FxHashSet::default();
        let mut todo = vec![ty];
        while let Some(t) = todo.pop() {
            match self.ast.types.canonical_view(t) {
                TypeView::ConstantArray(a) => todo.push(a.elem),
                TypeView::IncompleteArray(x)
                | TypeView::VariableArray { elem: x, .. }
                | TypeView::Atomic(x)
                | TypeView::LValueRef(x)
                | TypeView::RValueRef(x) => todo.push(x),
                TypeView::Enum(d) if self.ast.definition(d).is_none() => found.push(d),
                TypeView::Record(d) => {
                    let Some(def) = self.ast.definition(d) else { continue };
                    if !classes.insert(def) {
                        continue;
                    }
                    todo.extend(self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty));
                    todo.extend(
                        self.ast
                            .members(def)
                            .filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field)
                            .filter_map(|m| self.ast.decls.get(m).ty())
                            .filter(|&t| !self.ast.types.is_reference(t)),
                    );
                }
                _ => {}
            }
        }
        found
    }

    /// The alignment of `ty` is needed here: records it for every opaque
    /// enumeration without a definition that `ty` holds by value.
    pub(crate) fn ask_alignment_of(&mut self, ty: QualType) {
        for d in self.open_enums(ty) {
            self.ast.ask_enum_alignment(d);
        }
    }

    /// Code for an object of type `ty`; a reference does not need the
    /// alignment of what it refers to.
    fn ask_object_of(&mut self, ty: QualType) {
        if !self.ast.types.is_reference(ty) {
            self.ask_alignment_of(ty);
        }
    }

    /// Variable `v` is defined at namespace scope or as a static data
    /// member: it is emitted here unless it is inline or internal.
    pub(crate) fn ask_defined_variable(&mut self, v: DeclId) {
        if !self.asks_alignments()
            || !self.ast.is_var_definition(v)
            || self.ast.is_function_local(v)
            || self.ast.decls.var(v).is_none_or(|x| x.spec.is_inline())
            || kiln_abi::mangle::has_internal_linkage(&self.ast, v)
        {
            return;
        }
        if let Some(t) = self.ast.decls.get(v).ty() {
            self.ask_object_of(t);
        }
    }

    /// `return e;`: whether the copy of a local variable or parameter can be
    /// elided depends on its alignment. Also in a template.
    pub(crate) fn ask_returned_name(&mut self, e: ExprId) {
        if !self.opaque_enum_uses.declared {
            return;
        }
        let e = self.ignore_parens(e);
        if self.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
            && !self.ast.exprs.get(e).has(ExprFlags::REFERS_TO_ENCLOSING)
            && let d = self.ast.exprs.decl(e)
            && matches!(self.ast.decls.get(d).kind(), DeclKind::Var | DeclKind::ParmVar)
            && !self.has_static_storage(d)
            && let Some(t) = self.ast.decls.get(d).ty()
        {
            self.ask_object_of(t);
        }
    }

    /// The type operand of the `sizeof` or `alignof` `e`, or the type of its
    /// expression operand.
    fn trait_operand_type(&self, e: ExprId) -> QualType {
        match self.ast.exprs.trait_type_arg(e) {
            Some(t) => t,
            None => self.ast.exprs.get(ExprId::new(self.ast.exprs.get(e).a())).ty(),
        }
    }

    /// Whether evaluating the `sizeof` or `alignof` `e` asks for an
    /// alignment.
    pub(crate) fn trait_asks(&self, e: ExprId) -> bool {
        !self.open_enums(self.trait_operand_type(e)).is_empty()
    }

    /// Whether an evaluation can ask for one that is not asked for yet: an
    /// enumeration that still has no definition is the operand of a `sizeof`
    /// or `alignof`.
    fn operand_waits(&self) -> bool {
        self.opaque_enum_uses
            .operands
            .iter()
            .any(|&d| self.ast.definition(d).is_none() && !self.ast.enum_alignment_asked(d))
    }

    /// `sizeof` or `alignof` `e` is evaluated.
    pub(crate) fn ask_trait(&mut self, e: ExprId) {
        if self.ast.exprs.get(e).is_value_dependent() {
            return;
        }
        self.ask_alignment_of(self.trait_operand_type(e));
    }

    /// Whether the implicit cast `e` changes the type of its operand to one
    /// other than `bool`. A step of an explicit cast does not count, except
    /// one to a pointer.
    fn converts(&self, e: ExprId) -> bool {
        if self.ast.exprs.get(e).has(ExprFlags::PART_OF_EXPLICIT_CAST) {
            return false;
        }
        let to = self.ast.types.canonical(self.ast.exprs.get(e).ty()).without_quals();
        let from = self.ast.types.canonical(self.ast.exprs.get(self.ast.exprs.operand(e)).ty());
        to != from.without_quals() && self.ast.types.builtin(to) != Some(BuiltinType::Bool)
    }

    /// The end of full-expression `root`: the operands whose value the checks
    /// of a full-expression need (clang `CheckCompletedExpr`).
    pub(crate) fn ask_checked_alignments(&mut self, root: ExprId) {
        if !self.asks_alignments() || self.expr_is_value_dependent(root) {
            return;
        }
        // An expression, and whether its value is needed.
        let mut work = vec![(root, false)];
        let mut kids = Vec::new();
        for _ in 0..MAX_NODES {
            let Some((e, mut asked)) = work.pop() else { break };
            let kind = self.ast.exprs.get(e).kind();
            match kind {
                ExprKind::UnaryExprOrTypeTraitExpr => {
                    if asked {
                        self.ask_trait(e);
                    }
                    continue;
                }
                ExprKind::StmtExpr | ExprKind::LambdaExpr | ExprKind::CXXNoexceptExpr => continue,
                ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                    if asked {
                        work.extend(self.default_operand(e).map(|x| (x, true)));
                    }
                    continue;
                }
                ExprKind::ImplicitCastExpr => asked |= self.converts(e),
                ExprKind::BinaryOperator | ExprKind::CompoundAssignOperator => {
                    let op = self.ast.exprs.binary_op(e);
                    if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::AddAssign) {
                        kids.clear();
                        self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
                        for &x in &kids {
                            self.ask_pointee(x);
                        }
                    }
                    asked = true;
                }
                ExprKind::ArraySubscriptExpr => {
                    for x in self.ast.exprs.children(e, &self.ast.lists) {
                        self.ask_pointee(x);
                    }
                    asked = true;
                }
                ExprKind::UnaryOperator => {
                    let op = self.ast.exprs.unary_op(e);
                    asked |=
                        matches!(op, UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not | UnaryOp::LNot);
                }
                ExprKind::ConditionalOperator => {
                    let arms = self.ast.exprs.cond_arms(e);
                    for x in self.ast.exprs.children(e, &self.ast.lists) {
                        work.push((x, asked || !arms.contains(&x)));
                    }
                    continue;
                }
                ExprKind::CXXNewExpr => {
                    let n = *self.ast.exprs.new_extra(e);
                    self.ask_alignment_of(n.allocated_ty);
                    kids.clear();
                    self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
                    work.extend(kids.iter().map(|&x| (x, asked || Some(x) == n.array_size)));
                    continue;
                }
                ExprKind::BuiltinBitCastExpr => {
                    let ty = self.ast.exprs.get(e).ty();
                    self.ask_alignment_of(ty);
                }
                k if Self::is_call(k) => {
                    if asked && self.operand_waits() {
                        self.ask_by_evaluation(e);
                    }
                    asked |= kind == ExprKind::CallExpr && self.checks_arguments(e);
                }
                k if k.is_explicit_cast() => {
                    let c = self.ast.types.canonical(self.ast.exprs.get(e).ty());
                    let cast = self.ast.exprs.cast_kind(e);
                    asked |= cast == CastKind::IntegralToPointer
                        || self.ast.types.as_enum(c).is_some() && cast == CastKind::IntegralCast;
                }
                _ => {}
            }
            kids.clear();
            self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
            work.extend(kids.iter().map(|&x| (x, asked)));
        }
    }

    fn is_call(k: ExprKind) -> bool {
        matches!(
            k,
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr | ExprKind::CXXOperatorCallExpr
        )
    }

    /// Whether call `e` is one of a memory builtin whose sizes are checked.
    fn checks_arguments(&self, e: ExprId) -> bool {
        let Some(f) = self.callee_decl(e) else { return false };
        if self.ast.decls.builtin_id(self.ast.first(f)).is_none() {
            return false;
        }
        let name = kiln_abi::mangle::decl_name(&self.ast, f);
        let name = name.strip_prefix("__builtin_").unwrap_or(&name).to_owned();
        name.starts_with("mem") || name.starts_with("strn") || name == "assume_aligned"
    }

    /// The type `x` points to, whose size pointer arithmetic needs.
    fn ask_pointee(&mut self, x: ExprId) {
        let t = self.ast.types.canonical(self.ast.exprs.get(x).ty());
        if self.ast.types.is_pointer(t)
            && let Some(p) = self.ast.types.pointee(t)
        {
            self.ask_alignment_of(p);
        }
    }

    /// The initializer a default argument or default member initializer
    /// stands for.
    fn default_operand(&self, e: ExprId) -> Option<ExprId> {
        match self.ast.exprs.get(e).kind() {
            ExprKind::CXXDefaultArgExpr => self.ast.default_arg_expr(e),
            _ => self.ast.default_init_expr(e),
        }
    }

    /// The definition of `f` with `body` is finished: its code is emitted
    /// here unless it is inline or internal. (A `constexpr` function was
    /// evaluated before, where the language mode checks it:
    /// `never_constant.rs`.)
    pub(crate) fn ask_finished_function(&mut self, f: DeclId, body: StmtId) {
        if !self.asks_alignments() {
            return;
        }
        let emit = Emit::new(
            &self.ast,
            EmissionOpts {
                c: self.is_c(),
                gnu89_inline: self.gnu89_inline,
                clang_compat: self.clang_compat,
            },
        );
        if !matches!(emit.definition(f), Emission::Always(_)) && !emit.retained(f) {
            return;
        }
        let params = self.param_decls(f);
        let mut types: Vec<QualType> =
            params.iter().filter_map(|&p| self.ast.decls.get(p).ty()).collect();
        types.extend(self.func.as_ref().map(|x| x.ret));
        for t in types {
            // The attributes of a reference to a class, before clang 22 also
            // of one to an enumeration, hold what it refers to.
            let pointee = self.ast.types.non_reference(t);
            if self.clang_compat < 22 || pointee == t || self.ast.types.as_enum(pointee).is_none() {
                self.ask_alignment_of(pointee);
            }
        }
        if self.ast.decls.get(f).kind() != DeclKind::Function
            && let Some(class) = self.ast.decls.get(f).ctx()
            && self.ast.decls.get(class).kind().is_record()
        {
            let t = self.tag_type(class);
            self.ask_alignment_of(t);
        }
        self.ask_emitted(vec![Walk::S(body)]);
    }

    /// The initializer `e` of variable `v` is finished.
    pub(crate) fn ask_variable(&mut self, v: DeclId, e: ExprId) {
        self.ask_defined_variable(v);
        if !self.asks_alignments() || self.expr_is_value_dependent(e) {
            return;
        }
        let Some(ty) = self.ast.decls.get(v).ty() else { return };
        let q = self.ast.types.effective_quals(ty);
        let c = self.ast.types.canonical(ty);
        let constant = self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr())
            || self.ast.types.is_reference(c)
            || q.is_const()
                && !q.is_volatile()
                && (self.ast.types.is_integral(c) || self.ast.types.as_enum(c).is_some());
        if constant || self.has_static_storage(v) {
            if self.operand_waits() {
                self.ask_by_evaluation(e);
            }
            self.ask_emitted(vec![Walk::E(e)]);
        }
    }

    /// The expression in `s` that emitting `s` first tries as a constant: a
    /// returned value or a condition.
    fn folded_by_emission(&self, s: StmtId) -> Option<ExprId> {
        let stmts = &self.ast.stmts;
        let e = match stmts.get(s).kind() {
            StmtKind::ReturnStmt => stmts.return_value(s),
            StmtKind::IfStmt => stmts.if_data(s).cond,
            StmtKind::SwitchStmt => Some(stmts.switch_data(s).cond),
            StmtKind::WhileStmt | StmtKind::ForStmt | StmtKind::DoStmt => stmts.loop_data(s).cond,
            _ => None,
        };
        e.filter(|&e| !self.expr_is_value_dependent(e))
    }

    /// Every alignment that code for `work` needs.
    fn ask_emitted(&mut self, mut work: Vec<Walk>) {
        let mut kids = Vec::new();
        for _ in 0..MAX_NODES {
            let Some(n) = work.pop() else { break };
            match n {
                Walk::Ref(_) => continue,
                Walk::E(e) => {
                    let x = *self.ast.exprs.get(e);
                    match x.kind() {
                        ExprKind::UnaryExprOrTypeTraitExpr => {
                            self.ask_trait(e);
                            continue;
                        }
                        ExprKind::CXXNoexceptExpr => continue,
                        ExprKind::CXXDefaultArgExpr | ExprKind::CXXDefaultInitExpr => {
                            work.extend(self.default_operand(e).map(Walk::E));
                            continue;
                        }
                        ExprKind::ConditionalOperator if self.operand_waits() => {
                            self.ask_by_evaluation(ExprId::new(x.a()));
                        }
                        ExprKind::CXXNewExpr => {
                            let t = self.ast.exprs.new_extra(e).allocated_ty;
                            self.ask_alignment_of(t);
                        }
                        _ => {}
                    }
                    if x.value_category().is_glvalue() {
                        self.ask_alignment_of(x.ty());
                    }
                    self.body_expr_kids(e, &mut kids);
                }
                Walk::S(s) => {
                    if self.operand_waits()
                        && let Some(e) = self.folded_by_emission(s)
                    {
                        self.ask_by_evaluation(e);
                    }
                    if self.ast.stmts.get(s).kind() == StmtKind::DeclStmt {
                        let ds: Vec<DeclId> =
                            self.ast.lists.iter(self.ast.stmts.decl_stmt_decls(s)).collect();
                        for d in ds {
                            let Some(v) = self.ast.decls.var(d) else { continue };
                            kids.extend(v.init.map(Walk::E));
                            if let Some(t) = self.ast.decls.get(d).ty() {
                                self.ask_object_of(t);
                            }
                        }
                    }
                    self.body_stmt_kids(s, &mut kids);
                }
            }
            work.append(&mut kids);
        }
    }
}
