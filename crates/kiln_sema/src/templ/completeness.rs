//! A limited second point of instantiation for completeness assertions.
//! Inspect syntax only. Substitution, overload resolution and completion
//! here would themselves change which definitions are made first.

use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, FriendKind};
use kiln_ast::expr::{ExprKind, TraitKind};
use kiln_ast::stmt::StmtKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, TypeView};
use kiln_ast::{DeclId, ExprId, QualType, StmtId};

use super::args::ArgLookup;
use crate::Sema;

/// The parameter named by sizeof and the expression to diagnose.
#[derive(Clone, Copy, Debug)]
pub(super) struct Operand {
    depth: u16,
    index: u16,
    expr: ExprId,
}

impl Sema<'_, '_> {
    /// Called for an instantiated function without a definition. Match
    /// the pattern and levels used by `instantiate_function_definition_inner`.
    pub(super) fn constexpr_can_wait(&mut self, f: DeclId) -> bool {
        if !matches!(self.kind_of(f), DeclKind::Function | DeclKind::CXXMethod)
            // A non-template friend can have an instantiation pattern too.
            || (self.kind_of(f) == DeclKind::Function && !self.is_function_spec(f))
            // Fatal errors already stop the instantiation that would request this body.
            || self.instantiation_has_stopped()
            || !self.ast.decls.function(f).is_some_and(|x| {
                // Immediate calls already use the immediate evaluation path.
                x.spec.constexpr_kind() == ConstexprKind::Constexpr && !x.spec.return_deduced()
            })
            // A body made to deduce its return precedes the ordinary use.
            || self.undeduced_function_result(f)
            || self
                .ast
                .spec_info(f)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
            || self
                .ast
                .member_spec_info(f)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        {
            return false;
        }
        self.incomplete_operand(f).is_some()
    }

    /// Repeat the argument lookup at the drain. The pattern cache is
    /// transient, so a restored request can be its first user.
    pub(super) fn incomplete_operand(&mut self, f: DeclId) -> Option<(kiln_source::Loc, QualType)> {
        let pattern = self.ast.instantiated_from(f)?;
        let body = self.defined_body(pattern)?;
        if !self.inst.completeness_params.contains_key(&body) {
            let params = self.completeness_assert_params(body);
            self.inst.completeness_params.insert(body, params);
        }
        let params = &self.inst.completeness_params[&body];
        // An explicit instantiation declaration does not suppress a constexpr definition.
        if params.is_empty() || self.suppressed_by_explicit_inst_declaration(f, pattern) {
            return None;
        }
        let owner = if self.is_function_spec(f) { Some(f) } else { self.inst_owner(f) };
        let (_, args) = self.spec_args(owner?)?;
        params.iter().find_map(|&Operand { depth, index, expr }| {
            let ArgLookup::Arg(arg) =
                args.lookup(depth, index, |list, i| self.ast.types.args(list).get(i).copied())
            else {
                return None;
            };
            let ArgView::Type(q) = arg.view() else { return None };
            self.unavailable_class_definition(q).then(|| (self.ast.exprs.get(expr).loc(), q))
        })
    }

    fn unavailable_class_definition(&self, q: QualType) -> bool {
        let Some(r) = self.ast.types.as_record(q) else { return false };
        if self.is_complete(q) || self.ast.definition(r).is_some() {
            return false;
        }
        // A specialization may have a definition selectable only by
        // instantiating its enclosing class. Never try to predict that
        // selection. Check local and member classes all the way out too.
        let mut owner = Some(r);
        while let Some(d) = owner {
            let node = self.ast.decls.get(d);
            if matches!(node.kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                break;
            }
            let first = self.ast.first(d);
            if node.has(DeclFlags::DEPENDENT_CTX)
                || self.ast.described_template(first).is_some()
                || self.ast.spec_info(first).is_some()
                || self.ast.partial_spec_info(first).is_some()
                || self.ast.member_spec_info(first).is_some()
                || self.ast.instantiated_from(d).is_some()
            {
                return false;
            }
            owner = if node.misc().friend() == FriendKind::None {
                node.ctx()
            } else {
                self.ast.decls.lexical_ctx(d)
            };
        }
        true
    }

    /// Each qualifying assertion suffices independently. Other assertions
    /// (for example, a separate check for void) need no interpretation.
    fn completeness_assert_params(&self, body: StmtId) -> Vec<Operand> {
        let st = &self.ast.stmts;
        if st.get(body).kind() != StmtKind::CompoundStmt {
            return Vec::new();
        }
        let mut params = Vec::new();
        for item in self.ast.lists.iter::<StmtId>(st.compound_body(body)) {
            match st.get(item).kind() {
                StmtKind::NullStmt => {}
                StmtKind::ExprStmt if self.deletes_parameter(st.expr_stmt_expr(item)) => {}
                StmtKind::DeclStmt => {
                    for d in self.ast.lists.iter::<DeclId>(st.decl_stmt_decls(item)) {
                        let Some(assertion) = self.ast.decls.static_assert(d) else {
                            return Vec::new();
                        };
                        let prior = params.len();
                        if !self.assertion_operands(assertion.cond, &mut params) {
                            params.truncate(prior);
                        }
                    }
                }
                _ => return Vec::new(),
            }
        }
        params
    }

    fn assertion_operands(&self, cond: ExprId, params: &mut Vec<Operand>) -> bool {
        let ex = &self.ast.exprs;
        let mut stack = vec![cond];
        while let Some(e) = stack.pop() {
            match ex.get(e).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr if ex.trait_kind(e) == TraitKind::SizeOf => {
                    let Some(ty) = ex.trait_type_arg(e) else { return false };
                    let TypeView::TemplateTypeParm(d) = self.ast.types.view(ty.ty()) else {
                        return false;
                    };
                    let Some(p) = self.ast.template_parm(d) else { return false };
                    // A bare unexpanded pack cannot be the type operand of sizeof.
                    if p.pack {
                        return false;
                    }
                    params.push(Operand { depth: p.depth, index: p.index, expr: e });
                }
                ExprKind::IntegerLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CharacterLiteral
                | ExprKind::FloatingLiteral
                | ExprKind::CXXNullPtrLiteralExpr => {}
                ExprKind::ParenExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::UnaryOperator
                | ExprKind::BinaryOperator
                | ExprKind::ConditionalOperator => {
                    ex.children_into(e, &self.ast.lists, &mut stack);
                }
                _ => return false,
            }
        }
        true
    }

    fn deletes_parameter(&self, e: ExprId) -> bool {
        let ex = &self.ast.exprs;
        if ex.get(e).kind() != ExprKind::CXXDeleteExpr {
            return false;
        }
        let mut operand = ex.delete_operand(e);
        while matches!(ex.get(operand).kind(), ExprKind::ParenExpr | ExprKind::ImplicitCastExpr) {
            operand = ex.operand(operand);
        }
        ex.get(operand).kind() == ExprKind::DeclRefExpr
            && self.kind_of(ex.decl(operand)) == DeclKind::ParmVar
            && self.ast.types.is_pointer(ex.get(operand).ty())
    }
}
