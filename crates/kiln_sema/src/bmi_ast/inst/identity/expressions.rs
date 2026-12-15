//! Signature expressions that introduce binders or have optional operands.
use kiln_ast::decl::{DeclKind, ParamData};
use kiln_ast::expr::{ExprDeps, ExprFlags};
use kiln_ast::templates::Requirement;
use kiln_ast::{DeclId, ExprId};
use kiln_source::FileId;

use super::{KeyCx, put_u32};

impl<F: FnMut(FileId) -> Option<u32>> KeyCx<'_, F> {
    pub(super) fn new_expression(&mut self, e: ExprId, depth: u32) -> Option<()> {
        let exprs = &self.ast.exprs;
        let n = exprs.get(e);
        let x = exprs.new_extra(e);
        self.out.push(u8::from(n.has(ExprFlags::GLOBAL)));
        self.out.push(u8::from(n.has(ExprFlags::ARRAY_FORM)));
        self.out.push(exprs.new_init_style(e) as u8);
        self.ty(x.allocated_ty, depth)?;
        self.identity_optional_expr(x.array_size, depth)?;
        if let Some(args) = x.placement {
            self.written_arguments(args, depth)?;
        } else {
            put_u32(&mut self.out, 0);
        }
        self.identity_optional_expr(x.init, depth)
    }

    pub(super) fn fold_expression(&mut self, e: ExprId, depth: u32) -> Option<()> {
        let exprs = &self.ast.exprs;
        let node = exprs.get(e);
        let lhs = ExprId::try_new(node.a());
        let rhs = ExprId::try_new(node.b());
        // A binary fold also needs to identify which side contains the pack.
        let right = lhs.is_some_and(|x| exprs.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
        self.out.push(node.aux());
        self.out.push(u8::from(right));
        self.identity_optional_expr(lhs, depth)?;
        self.identity_optional_expr(rhs, depth)
    }

    pub(super) fn requirement_parameter(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        for (up, &params) in self.identity.as_ref()?.requirements.iter().rev().enumerate() {
            if let Some(slot) = ast.lists.iter::<DeclId>(params).position(|p| p == d) {
                // Distinct from a template, global or ordinary parameter reference.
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

    pub(super) fn requires_expression(&mut self, e: ExprId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let data = ast.requires_of(e)?;
        let params = ast.lists.iter::<DeclId>(data.params);
        put_u32(&mut self.out, u32::try_from(params.len()).ok()?);
        self.identity.as_mut()?.requirements.push(data.params);
        for d in params {
            let p = ast.decls.param(d)?;
            self.out.push(u8::from(p.flags & ParamData::PACK != 0));
            self.ty(ast.decls.get(d).ty()?, depth)?;
        }
        let reqs = ast.templates.requirements(data);
        put_u32(&mut self.out, u32::try_from(reqs.len()).ok()?);
        for req in reqs {
            match *req {
                Requirement::Simple(x) => {
                    self.out.push(0);
                    self.identity_expr(x, depth)?;
                }
                Requirement::Type(t, _) => {
                    self.out.push(1);
                    self.ty(t, depth)?;
                }
                Requirement::Compound { expr, noexcept, constraint } => {
                    self.out.push(2);
                    self.identity_expr(expr, depth)?;
                    self.out.push(u8::from(noexcept.is_some()));
                    self.identity_optional_expr(constraint, depth)?;
                }
                Requirement::Nested(x) => {
                    self.out.push(3);
                    self.identity_expr(x, depth)?;
                }
            }
        }
        self.identity.as_mut()?.requirements.pop();
        Some(())
    }
}
