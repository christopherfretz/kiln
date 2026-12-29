//! Names of written declarations shared by ordinary and specialization keys.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprFlags, ExprKind, TypeTrait};
use kiln_ast::ids::{ArgListId, ListId};
use kiln_ast::names::{DeclName, DeclNameKind, DeclNameView};
use kiln_ast::{DeclId, ExprId, QualType};

use super::{IdentityCx, UnkeyableReason, Work};

// Neither can occur as the leading DeclNameKind of an ordinary name.
const LINKAGE_TYPEDEF: u8 = 0xfe;
const FIRST_ENUMERATOR: u8 = 0xff;

impl IdentityCx<'_> {
    pub(super) fn step_written_name(&mut self, d: DeclId) -> Option<()> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let name = node.name();
        if let DeclNameView::DeductionGuide(template) = ast.names.view(name) {
            self.out.push(name.kind() as u8);
            self.work.push(Work::Ent { d: template, moved: None });
            return Some(());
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
            return self.fail(UnkeyableReason::UnnamedClass);
        }
        let Some(first) =
            ast.decls.members(d).find(|&m| ast.decls.get(m).kind() == DeclKind::EnumConstant)
        else {
            return self.fail(UnkeyableReason::UnnamedClass);
        };
        let enumerator = ast.decls.get(first).name();
        enumerator.as_ident()?;
        self.out.push(FIRST_ENUMERATOR);
        self.identity_name(enumerator)
    }

    pub(super) fn push_written_template_arguments(&mut self, args: Option<ArgListId>) {
        self.work.push(Work::Byte(u8::from(args.is_some())));
        if let Some(args) = args {
            self.work.push(Work::Args(self.ast.types.canonical_args(args)));
        }
    }

    pub(super) fn push_written_arguments(&mut self, list: ListId) -> Option<()> {
        let args = self.ast.lists.iter::<ExprId>(list);
        self.work.push(Work::U32(u32::try_from(args.len()).ok()?));
        for arg in args {
            self.work.push(Work::Expr(arg));
        }
        Some(())
    }

    fn push_lookup_name(&mut self, name: DeclName) -> Option<()> {
        // Unlike a named function declaration, a dependent lookup has no
        // separate function signature to encode the conversion target.
        self.push_identity_name(name)?;
        match self.ast.names.view(name) {
            DeclNameView::Conversion(target) => self.work.push(Work::Ty(target)),
            DeclNameView::Destructor(t) => self.work.push(Work::Ty(QualType::unqual(t))),
            DeclNameView::Constructor(_) => return None,
            _ => {}
        }
        Some(())
    }

    fn push_identity_name(&mut self, name: DeclName) -> Option<()> {
        self.work.push(Work::Byte(name.kind() as u8));
        match name.kind() {
            DeclNameKind::Identifier => self.work.push(Work::Sym(name.as_ident()?)),
            DeclNameKind::LiteralOperator => self.work.push(Work::Sym(name.as_literal_operator()?)),
            DeclNameKind::Operator => self.work.push(Work::Byte(name.payload() as u8)),
            DeclNameKind::Constructor | DeclNameKind::Destructor | DeclNameKind::Conversion => {}
            DeclNameKind::DeductionGuide => return None,
        }
        Some(())
    }

    // Dependent names describe a lookup, not its transient set of
    // candidates. Follow the canonical expression profile ([temp.over.link]).
    fn push_written_lookup(&mut self, expr: ExprId) -> Option<()> {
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
                self.push_lookup_name(ast.unresolved_name(expr))?;
            }
        } else {
            let base = ExprId::try_new(n.a());
            self.out.push(if base.is_some() { n.aux() & 1 } else { 0 });
            self.work.push(Work::OptExpr(base));
            self.push_lookup_name(ast.dependent_member_name(expr))?;
        }
        let qualifier = ast.templates.expr_nns.get(expr).copied();
        self.work.push(Work::Byte(u8::from(qualifier.is_some())));
        if let Some(nns) = qualifier {
            self.push_lookup_qualifier(expr, ast.types.canonical_nns(nns))?;
        }
        self.push_written_template_arguments(ast.templates.expr_targs.get(expr).copied());
        Some(())
    }

    fn push_member_reference(&mut self, expr: ExprId) {
        let ast = self.ast;
        let node = ast.exprs.get(expr);
        let extra = ast.exprs.decl_ref_extra(expr);
        self.out.push(u8::from(node.has(ExprFlags::ARROW)));
        self.work.push(Work::Ent { d: ast.exprs.decl(expr), moved: None });
        self.work.push(Work::OptExpr(ExprId::try_new(node.a())));
        let qualifier = extra.and_then(|x| x.qualifier);
        self.work.push(Work::Byte(u8::from(qualifier.is_some())));
        if let Some(nns) = qualifier {
            self.work.push(Work::Nns(ast.types.canonical_nns(nns)));
        }
        self.push_written_template_arguments(extra.and_then(|x| x.template_args));
    }

    pub(super) fn push_written_expression(&mut self, expr: ExprId) -> Option<()> {
        use ExprKind as K;
        let exprs = &self.ast.exprs;
        let n = exprs.get(expr);
        match n.kind() {
            K::UnresolvedLookupExpr | K::CXXDependentScopeMemberExpr => {
                self.push_written_lookup(expr)?;
            }
            K::CallExpr | K::CXXMemberCallExpr | K::CXXOperatorCallExpr => {
                if n.kind() == K::CXXOperatorCallExpr {
                    self.out.push(n.aux());
                }
                self.work.push(Work::Expr(exprs.callee(expr)));
                self.push_written_arguments(exprs.call_args(expr))?;
            }
            K::CXXNewExpr => self.push_new_expression(expr)?,
            K::RequiresExpr => self.push_requires_expression(expr)?,
            K::CXXFoldExpr => self.push_fold_expression(expr),
            K::CStyleCastExpr
            | K::CXXFunctionalCastExpr
            | K::CXXStaticCastExpr
            | K::CXXConstCastExpr
            | K::CXXReinterpretCastExpr
            | K::CXXDynamicCastExpr => {
                let braced = exprs.elided_list_element(expr).is_some();
                self.out.push(n.value_category() as u8 | (u8::from(braced) << 7));
                self.work.push(Work::Ty(exprs.cast_written_type(expr).unwrap_or_else(|| n.ty())));
                self.work.push(Work::Expr(exprs.operand(expr)));
            }
            K::CXXDeleteExpr => {
                self.out.push(u8::from(n.has(ExprFlags::GLOBAL)));
                self.out.push(u8::from(n.has(ExprFlags::ARRAY_FORM)));
                self.work.push(Work::Expr(exprs.delete_operand(expr)));
            }
            K::FloatingLiteral => {
                self.work.push(Work::Ty(n.ty()));
                self.work.push(Work::Value(exprs.literal_const(expr)?));
            }
            K::StringLiteral => {
                let id = exprs.string_lit(expr);
                let (encoding, _) = self.ast.strings.get(id);
                self.out.push(encoding as u8);
                self.work.push(Work::Ty(n.ty()));
                self.work.push(Work::StringLit(id));
            }
            K::MemberExpr => self.push_member_reference(expr),
            K::CXXThisExpr => {
                self.out.push(u8::from(exprs.this_is_implicit(expr)));
                self.work.push(Work::Ty(n.ty()));
            }
            K::CompoundAssignOperator => {
                self.out.push(exprs.binary_op(expr) as u8);
                self.work.push(Work::Expr(ExprId::try_new(n.a())?));
                self.work.push(Work::Expr(exprs.compound_assign(expr).rhs));
            }
            K::ArraySubscriptExpr => {
                for operand in exprs.operands(expr) {
                    self.work.push(Work::Expr(operand));
                }
            }
            K::InitListExpr => {
                let list = exprs.syntactic_list(expr).unwrap_or(expr);
                self.push_written_arguments(exprs.init_list_inits(list))?;
            }
            K::ParenListExpr => self.push_written_arguments(ListId::try_new(n.a())?)?,
            K::PackExpansionExpr => self.work.push(Work::Expr(exprs.operand(expr))),
            K::UnaryExprOrTypeTraitExpr => {
                self.out.push(n.aux());
                if let Some(ty) = exprs.trait_type_arg(expr) {
                    self.out.push(1);
                    self.work.push(Work::Ty(ty));
                } else {
                    self.out.push(0);
                    self.work.push(Work::Expr(ExprId::try_new(n.a())?));
                }
            }
            K::TypeTraitExpr => {
                let trait_kind = TypeTrait::from_u8(n.aux())?;
                self.out.push(trait_kind as u8);
                let args = self.ast.lists.iter::<QualType>(exprs.type_trait_args(expr));
                self.work.push(Work::U32(u32::try_from(args.len()).ok()?));
                for ty in args {
                    self.work.push(Work::Ty(ty));
                }
            }
            K::CXXNullPtrLiteralExpr
            | K::GNUNullExpr
            | K::CXXScalarValueInitExpr
            | K::ImplicitValueInitExpr => self.work.push(Work::Ty(n.ty())),
            K::CXXUnresolvedConstructExpr => {
                self.out.push(n.aux() & 1);
                self.work.push(Work::Ty(exprs.unresolved_construct_type(expr)));
                self.push_written_arguments(ListId::try_new(n.a())?)?;
            }
            _ => return None,
        }
        Some(())
    }
}
