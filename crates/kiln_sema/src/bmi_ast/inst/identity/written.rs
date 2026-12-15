//! Names of written declarations shared by ordinary and specialization keys.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{ArgListId, ListId};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::FileId;

use super::{KeyCx, put_bytes, put_u32};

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
        // The semantic parent already distinguishes equal enumerator
        // spellings in different classes and template specializations.
        if node.kind() != DeclKind::Enum || node.has(DeclFlags::IMPLICIT) || ast.is_scoped_enum(d) {
            return None;
        }
        let first =
            ast.decls.members(d).find(|&m| ast.decls.get(m).kind() == DeclKind::EnumConstant)?;
        let enumerator = ast.decls.get(first).name();
        enumerator.as_ident()?;
        self.out.push(FIRST_ENUMERATOR);
        self.identity_name(enumerator)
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

    pub(super) fn written_arguments(&mut self, list: ListId, depth: u32) -> Option<()> {
        let args = self.ast.lists.iter::<ExprId>(list);
        put_u32(&mut self.out, u32::try_from(args.len()).ok()?);
        for arg in args {
            self.identity_expr(arg, depth)?;
        }
        Some(())
    }

    fn lookup_name(&mut self, name: DeclName, depth: u32) -> Option<()> {
        // Unlike a named function declaration, a dependent lookup has no
        // separate function signature to encode the conversion target.
        self.identity_name(name)?;
        match self.ast.names.view(name) {
            DeclNameView::Conversion(target) => self.ty(target, depth),
            DeclNameView::Destructor(t) => self.ty(QualType::unqual(t), depth),
            DeclNameView::Constructor(_) => None,
            _ => Some(()),
        }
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
                self.lookup_name(ast.unresolved_name(expr), depth)?;
            }
        } else {
            let base = ExprId::try_new(n.a());
            self.out.push(if base.is_some() { n.aux() & 1 } else { 0 });
            self.identity_optional_expr(base, depth)?;
            self.lookup_name(ast.dependent_member_name(expr), depth)?;
        }
        let qualifier = ast.templates.expr_nns.get(expr).copied();
        self.out.push(u8::from(qualifier.is_some()));
        if let Some(nns) = qualifier {
            self.identity_nns(ast.types.canonical_nns(nns), depth)?;
        }
        self.written_template_arguments(ast.templates.expr_targs.get(expr).copied(), depth)
    }

    fn member_reference(&mut self, expr: ExprId, depth: u32) -> Option<()> {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        let extra = ast.exprs.decl_ref_extra(expr);
        self.out.push(u8::from(node.has(ExprFlags::ARROW)));
        self.ent(ast.exprs.decl(expr), depth)?;
        self.identity_optional_expr(ExprId::try_new(node.a()), depth)?;
        let qualifier = extra.and_then(|x| x.qualifier);
        self.out.push(u8::from(qualifier.is_some()));
        if let Some(nns) = qualifier {
            self.identity_nns(ast.types.canonical_nns(nns), depth)?;
        }
        self.written_template_arguments(extra.and_then(|x| x.template_args), depth)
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
            K::CXXNewExpr => self.new_expression(expr, depth)?,
            K::RequiresExpr => self.requires_expression(expr, depth)?,
            K::CXXFoldExpr => self.fold_expression(expr, depth)?,
            K::CStyleCastExpr
            | K::CXXFunctionalCastExpr
            | K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr => {
                self.out.push(n.value_category() as u8);
                self.ty(exprs.cast_written_type(expr).unwrap_or_else(|| n.ty()), depth)?;
                self.identity_expr(exprs.operand(expr), depth)?;
            }
            K::CXXDeleteExpr => {
                self.out.push(u8::from(n.has(ExprFlags::GLOBAL)));
                self.out.push(u8::from(n.has(ExprFlags::ARRAY_FORM)));
                self.identity_expr(exprs.delete_operand(expr), depth)?;
            }
            K::CXXNullPtrLiteralExpr | K::GNUNullExpr => self.ty(n.ty(), depth)?,
            K::FloatingLiteral => {
                self.ty(n.ty(), depth)?;
                self.value(exprs.literal_const(expr)?, depth)?;
            }
            K::StringLiteral => {
                let (encoding, bytes) = self.ast.strings.get(exprs.string_lit(expr));
                self.out.push(encoding as u8);
                self.ty(n.ty(), depth)?;
                put_bytes(&mut self.out, bytes);
            }
            K::MemberExpr => self.member_reference(expr, depth)?,
            K::CXXThisExpr => {
                self.out.push(u8::from(exprs.this_is_implicit(expr)));
                self.ty(n.ty(), depth)?;
            }
            K::CompoundAssignOperator => {
                self.out.push(exprs.binary_op(expr) as u8);
                self.identity_expr(ExprId::try_new(n.a())?, depth)?;
                self.identity_expr(exprs.compound_assign(expr).rhs, depth)?;
            }
            K::ArraySubscriptExpr => {
                for operand in exprs.operands(expr) {
                    self.identity_expr(operand, depth)?;
                }
            }
            K::InitListExpr => {
                let list = exprs.syntactic_list(expr).unwrap_or(expr);
                self.written_arguments(exprs.init_list_inits(list), depth)?;
            }
            K::ParenListExpr => self.written_arguments(ListId::try_new(n.a())?, depth)?,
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
