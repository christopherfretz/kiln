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
//! - an evaluation the language requires ([`Sema::ask_alignment_of`], from
//!   the evaluator's bridge);
//! - the checks at the end of a full-expression
//!   ([`Sema::ask_checked_alignments`]): an operand of an operator, or one
//!   converted implicitly to another type;
//! - code emitted where it is written ([`Sema::ask_emitted_body`],
//!   [`Sema::ask_variable`]): a function that is not inline, and the
//!   initializer of a variable with static storage duration.

use kiln_ast::decl::{ConstexprKind, DeclKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprKind, UnaryOp};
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

    /// The alignment of `ty` is needed here: records it for every opaque
    /// enumeration without a definition that `ty` holds by value.
    pub(crate) fn ask_alignment_of(&mut self, ty: QualType) {
        if !self.opaque_enum_uses.declared {
            return;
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
                TypeView::Enum(d) => self.ast.ask_enum_alignment(d),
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
    }

    /// `sizeof` or `alignof` `e` is evaluated.
    pub(crate) fn ask_trait(&mut self, e: ExprId) {
        if self.ast.exprs.get(e).is_value_dependent() {
            return;
        }
        let ty = match self.ast.exprs.trait_type_arg(e) {
            Some(t) => t,
            None => self.ast.exprs.get(ExprId::new(self.ast.exprs.get(e).a())).ty(),
        };
        self.ask_alignment_of(ty);
    }

    /// Whether the implicit cast `e` changes the type of its operand to one
    /// other than `bool`.
    fn converts(&self, e: ExprId) -> bool {
        let to = self.ast.types.canonical(self.ast.exprs.get(e).ty()).without_quals();
        let from =
            self.ast.types.canonical(self.ast.exprs.get(self.ast.exprs.operand(e)).ty());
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
                    if matches!(
                        op,
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::AddAssign | BinaryOp::SubAssign
                    ) {
                        for x in self.ast.exprs.operands(e) {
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
                    asked |= matches!(
                        op,
                        UnaryOp::Plus | UnaryOp::Minus | UnaryOp::Not | UnaryOp::LNot
                    );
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
                ExprKind::CallExpr => asked |= self.checks_arguments(e),
                k if k.is_explicit_cast() => {
                    let c = self.ast.types.canonical(self.ast.exprs.get(e).ty());
                    asked |= self.ast.types.as_enum(c).is_some()
                        && self.ast.exprs.cast_kind(e) == CastKind::IntegralCast;
                }
                _ => {}
            }
            kids.clear();
            self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
            work.extend(kids.iter().map(|&x| (x, asked)));
        }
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
    /// here unless it is inline or internal, and a `constexpr` function is
    /// evaluated here.
    pub(crate) fn ask_finished_function(&mut self, f: DeclId, body: StmtId) {
        if !self.asks_alignments() {
            return;
        }
        let constexpr = self.fn_spec(f).constexpr_kind() != ConstexprKind::None;
        let emitted = {
            let emit = kiln_abi::emission::Emit::new(&self.ast, self.emission_opts());
            matches!(emit.definition(f), kiln_abi::emission::Emission::Always(_))
                || emit.retained(f)
        };
        if !constexpr && !emitted {
            return;
        }
        if emitted {
            for p in self.param_decls(f) {
                if let Some(t) = self.ast.decls.get(p).ty() {
                    self.ask_alignment_of(t);
                }
            }
        }
        self.ask_emitted(vec![Walk::S(body)]);
    }

    /// The initializer `e` of variable `v` is finished.
    pub(crate) fn ask_variable(&mut self, v: DeclId, e: ExprId) {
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
            self.ask_emitted(vec![Walk::E(e)]);
        }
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
                    if self.ast.stmts.get(s).kind() == StmtKind::DeclStmt {
                        let ds: Vec<DeclId> =
                            self.ast.lists.iter(self.ast.stmts.decl_stmt_decls(s)).collect();
                        for d in ds {
                            let Some(v) = self.ast.decls.var(d) else { continue };
                            kids.extend(v.init.map(Walk::E));
                            if let Some(t) = self.ast.decls.get(d).ty() {
                                self.ask_alignment_of(t);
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
