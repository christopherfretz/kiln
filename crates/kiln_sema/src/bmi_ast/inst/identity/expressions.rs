//! Signature expressions that introduce binders or have optional operands.
use kiln_ast::decl::{DeclKind, ParamData};
use kiln_ast::expr::{ExprDeps, ExprFlags};
use kiln_ast::templates::Requirement;
use kiln_ast::{DeclId, ExprId};

use super::{IdentityCx, Work, put_u32};

impl IdentityCx<'_> {
    pub(super) fn push_new_expression(&mut self, e: ExprId) -> Option<()> {
        let exprs = &self.ast.exprs;
        let n = exprs.get(e);
        let x = exprs.new_extra(e);
        self.out.push(u8::from(n.has(ExprFlags::GLOBAL)));
        self.out.push(u8::from(n.has(ExprFlags::ARRAY_FORM)));
        self.out.push(exprs.new_init_style(e) as u8);
        self.work.push(Work::Ty(x.allocated_ty));
        self.work.push(Work::OptExpr(x.array_size));
        if let Some(args) = x.placement {
            self.push_written_arguments(args)?;
        } else {
            self.work.push(Work::U32(0));
        }
        self.work.push(Work::OptExpr(x.init));
        Some(())
    }

    pub(super) fn push_fold_expression(&mut self, e: ExprId) {
        let exprs = &self.ast.exprs;
        let node = exprs.get(e);
        let lhs = ExprId::try_new(node.a());
        let rhs = ExprId::try_new(node.b());
        // A binary fold also needs to identify which side contains the pack.
        let right = lhs.is_some_and(|x| exprs.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
        self.out.push(node.aux());
        self.out.push(u8::from(right));
        self.work.push(Work::OptExpr(lhs));
        self.work.push(Work::OptExpr(rhs));
    }

    pub(super) fn requirement_parameter(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        for (up, &params) in self.requirements.iter().rev().enumerate() {
            if let Some(slot) = ast.lists.iter::<DeclId>(params).position(|p| p == d) {
                // Distinct from a template, global or ordinary parameter reference.
                self.unmemoizable_hits = self.unmemoizable_hits.saturating_add(1);
                self.out.push(3);
                put_u32(&mut self.out, u32::try_from(up).ok()?);
                put_u32(&mut self.out, u32::try_from(slot).ok()?);
                return Some(true);
            }
        }
        if ast
            .decls
            .get(d)
            .ctx()
            .is_some_and(|p| ast.decls.get(p).kind() == DeclKind::RequiresExprBody)
        {
            return None;
        }
        Some(false)
    }

    pub(super) fn push_requires_expression(&mut self, e: ExprId) -> Option<()> {
        let ast = self.ast;
        let data = ast.requires_of(e)?;
        let params = ast.lists.iter::<DeclId>(data.params);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        self.requirements.push(data.params);
        for d in params {
            let p = ast.decls.param(d)?;
            self.work.push(Work::Byte(u8::from(p.flags & ParamData::PACK != 0)));
            self.work.push(Work::Ty(ast.decls.get(d).ty()?));
        }
        let reqs = ast.templates.requirements(data);
        self.work.push(Work::U32(u32::try_from(reqs.len()).ok()?));
        for req in reqs {
            match *req {
                Requirement::Simple(x) => {
                    self.work.push(Work::Byte(0));
                    self.work.push(Work::Expr(x));
                }
                Requirement::Type(t, _) => {
                    self.work.push(Work::Byte(1));
                    self.work.push(Work::Ty(t));
                }
                Requirement::Compound { expr, noexcept, constraint } => {
                    self.work.push(Work::Byte(2));
                    self.work.push(Work::Expr(expr));
                    self.work.push(Work::Byte(u8::from(noexcept.is_some())));
                    self.work.push(Work::OptExpr(constraint));
                }
                Requirement::Nested(x) => {
                    self.work.push(Work::Byte(3));
                    self.work.push(Work::Expr(x));
                }
            }
        }
        self.work.push(Work::PopRequirement);
        Some(())
    }
}
