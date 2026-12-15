//! Names of written declarations shared by ordinary and specialization keys.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, ListId};
use kiln_ast::names::DeclNameView;
use kiln_ast::{DeclId, ExprId};
use kiln_source::FileId;

use super::{KeyCx, put_u32};

// Neither can occur as the leading DeclNameKind of an ordinary name.
const LINKAGE_TYPEDEF: u8 = 0xfe;
const FIRST_ENUMERATOR: u8 = 0xff;

impl<F: FnMut(FileId) -> Option<u32>> KeyCx<'_, F> {
    pub(super) fn written_name(&mut self, d: DeclId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let name = node.name();
        if let DeclNameView::DeductionGuide(template) = ast.names.view(name) {
            self.out.push(name.kind() as u8);
            return self.ent(template, depth);
        }
        if !name.is_empty() {
            return self.identity_name(name);
        }
        // [dcl.typedef]/9. Sema records the first qualifying declarator,
        // not a later alias for the same type or a pointer declarator.
        if let Some(alias) = ast.decls.typedef_for_anon(d) {
            self.out.push(LINKAGE_TYPEDEF);
            return self.identity_name(ast.decls.get(alias).name());
        }
        // [dcl.enum] gives an unnamed unscoped enum without a
        // linkage typedef its first enumerator as a name for linkage.
        // A physical position cannot distinguish insertions from moves.
        if node.kind() != DeclKind::Enum
            || node.has(DeclFlags::IMPLICIT)
            || ast.is_scoped_enum(d)
            || !self.namespace_level(d)
        {
            return None;
        }
        let first =
            ast.decls.members(d).find(|&m| ast.decls.get(m).kind() == DeclKind::EnumConstant)?;
        let enumerator = ast.decls.get(first).name();
        enumerator.as_ident()?;
        self.out.push(FIRST_ENUMERATOR);
        self.identity_name(enumerator)
    }

    fn namespace_level(&self, d: DeclId) -> bool {
        self.ast.semantic_parent(d).is_some_and(|p| {
            matches!(self.ast.decls.get(p).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
        })
    }
}

impl<F: FnMut(FileId) -> Option<u32>> KeyCx<'_, F> {
    pub(super) fn written_template_arguments(
        &mut self,
        args: Option<ArgListId>,
        depth: u32,
    ) -> Option<()> {
        self.out.push(u8::from(args.is_some()));
        if let Some(args) = args {
            self.args(self.ast.types.canonical_args(args), depth)?;
        }
        Some(())
    }

    fn written_arguments(&mut self, list: ListId, depth: u32) -> Option<()> {
        let args = self.ast.lists.iter::<ExprId>(list);
        put_u32(&mut self.out, u32::try_from(args.len()).ok()?);
        for arg in args {
            self.identity_expr(arg, depth)?;
        }
        Some(())
    }

    // Dependent names describe a lookup, not its transient set of
    // candidates. Follow the canonical expression profile ([temp.over.link]).
    fn written_lookup(&mut self, expr: ExprId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let n = ast.exprs.get(expr);
        if n.kind() == ExprKind::UnresolvedLookupExpr {
            self.out.push(n.aux() & 1);
            let candidates = ListId::try_new(n.b())?;
            if let Some(d) = ast.lists.iter::<DeclId>(candidates).next()
                && ast.decls.get(d).kind() == DeclKind::TemplateTemplateParm
            {
                let p = ast.template_parm(d)?;
                self.out.push(1);
                self.identity_parameter(p.depth.into(), p.index.into(), p.pack);
            } else {
                self.out.push(0);
                self.identity_name(ast.unresolved_name(expr))?;
            }
        } else {
            let base = ExprId::try_new(n.a());
            self.out.push(if base.is_some() { n.aux() & 1 } else { 0 });
            self.identity_optional_expr(base, depth)?;
            self.identity_name(ast.dependent_member_name(expr))?;
        }
        let qualifier = ast.templates.expr_nns.get(expr).copied();
        self.out.push(u8::from(qualifier.is_some()));
        if let Some(nns) = qualifier {
            self.identity_nns(ast.types.canonical_nns(nns), depth)?;
        }
        self.written_template_arguments(ast.templates.expr_targs.get(expr).copied(), depth)
    }

    pub(super) fn written_expression(&mut self, expr: ExprId, depth: u32) -> Option<()> {
        use ExprKind as K;
        let exprs = &self.ast.exprs;
        let n = exprs.get(expr);
        match n.kind() {
            K::UnresolvedLookupExpr | K::CXXDependentScopeMemberExpr => {
                self.written_lookup(expr, depth)?;
            }
            K::CallExpr | K::CXXMemberCallExpr | K::CXXOperatorCallExpr => {
                if n.kind() == K::CXXOperatorCallExpr {
                    self.out.push(n.aux());
                }
                self.identity_expr(exprs.callee(expr), depth)?;
                self.written_arguments(exprs.call_args(expr), depth)?;
            }
            K::PackExpansionExpr => self.identity_expr(exprs.operand(expr), depth)?,
            K::UnaryExprOrTypeTraitExpr => {
                self.out.push(n.aux());
                if let Some(ty) = exprs.trait_type_arg(expr) {
                    self.out.push(1);
                    self.ty(ty, depth)?;
                } else {
                    self.out.push(0);
                    self.identity_expr(ExprId::try_new(n.a())?, depth)?;
                }
            }
            K::CXXScalarValueInitExpr | K::ImplicitValueInitExpr => self.ty(n.ty(), depth)?,
            K::CXXUnresolvedConstructExpr => {
                self.out.push(n.aux() & 1);
                self.ty(exprs.unresolved_construct_type(expr), depth)?;
                self.written_arguments(ListId::try_new(n.a())?, depth)?;
            }
            _ => return None,
        }
        Some(())
    }
}
