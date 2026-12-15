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
const POSITIONAL_NAME: u8 = 0xff;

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
        let kind = node.kind();
        if !matches!(kind, DeclKind::CXXRecord | DeclKind::Enum | DeclKind::Var)
            || node.has(DeclFlags::IMPLICIT)
            || !self.namespace_level(d)
        {
            return None;
        }
        let (file, _) = self.sm.offset_of(node.loc())?;
        #[expect(
            clippy::disallowed_methods,
            reason = "position: physical file for a post-parse comparison key, never a semantic input"
        )]
        let path = self.sm.file_name(file);
        if path.is_empty() || path.starts_with('<') {
            return None;
        }
        // Only same-kind, unnamed declarations in this physical file
        // contribute. Unrelated named declarations and location shifts
        // do not affect the ordinal. Redeclarations have one anchor.
        let ordinal = ast
            .decls
            .ids()
            .take_while(|&id| id != d)
            .filter(|&id| {
                let n = ast.decls.get(id);
                n.kind() == kind
                    && n.name().is_empty()
                    && !n.has(DeclFlags::IMPLICIT)
                    && self.sm.offset_of(n.loc()).is_some_and(|(f, _)| f == file)
                    && ast.decls.typedef_for_anon(id).is_none()
                    && self.namespace_level(id)
                    && ast.entity_key(id) == id
            })
            .count();
        self.identity.as_mut()?.positional = true;
        self.out.push(POSITIONAL_NAME);
        self.identity_symbol_text(path)?;
        put_u32(&mut self.out, u32::try_from(ordinal).ok()?);
        Some(())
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
