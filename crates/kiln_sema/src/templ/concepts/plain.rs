//! Which operands of a nested requirement can be substituted before it is
//! known whether they are reached (WP-6495, spec/sema-templates.md §8.5).
//!
//! In a member alias template of a class being instantiated,
//! `requires sizeof(U) == 4 && ft<T>()` stands behind an operand that only
//! the alias's own argument decides. Its type's mangled name shows `ft<T>()`
//! with the class's argument, so the operand is substituted when that cannot
//! instantiate anything: an operand that is skipped later must not have made
//! the program ill-formed ([temp.constr.op]/2, /3). The answer depends on the
//! forms and the arguments alone, not on what is instantiated already. One
//! thing remains that the place decides: a class argument still incomplete
//! when the class template is instantiated has no size, so the requirement
//! waits there and is substituted where the argument is complete.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::types::{ArgView, TemplateArg, TypeFlags, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};

use crate::templ::args::ArgLookup;
use crate::templ::subst::Substituter;

impl Substituter<'_, '_, '_> {
    /// Whether substituting the constraint operand `e` instantiates nothing.
    /// Every form that is not listed answers no.
    pub(super) fn substitutes_plainly(&self, e: ExprId) -> bool {
        if !self.needs_rebuild(e) {
            return true;
        }
        let ast = &self.sema.ast;
        let ex = &ast.exprs;
        match ex.get(e).kind() {
            ExprKind::ParenExpr => self.substitutes_plainly(ex.operand(e)),
            ExprKind::BinaryOperator => {
                let [l, r] = ex.operands(e);
                self.is_plain_operand(l) && self.is_plain_operand(r)
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                ex.trait_type_arg(e).is_some_and(|t| self.is_plain_type(t))
            }
            ExprKind::CallExpr => {
                ast.lists.iter::<ExprId>(ex.call_args(e)).next().is_none()
                    && self.names_plain_function(ex.callee(e))
            }
            _ => false,
        }
    }

    /// An operand of a built-in operator: no conversion or operator function
    /// is looked for.
    fn is_plain_operand(&self, e: ExprId) -> bool {
        let ast = &self.sema.ast;
        if self.needs_rebuild(e) {
            return self.substitutes_plainly(e);
        }
        ast.types.is_arithmetic(ast.exprs.get(e).ty())
    }

    /// Whether `t` is a type or a template type parameter whose argument is
    /// kept or is one whose size is known without an instantiation.
    fn is_plain_type(&self, t: QualType) -> bool {
        let types = &self.sema.ast.types;
        let TypeView::CanonTemplateTypeParm { depth, index, pack: false } = types.canonical_view(t)
        else {
            return self.is_plain_known_type(t);
        };
        let (Ok(depth), Ok(index)) = (u16::try_from(depth), u16::try_from(index)) else {
            return false;
        };
        match self.lookup(depth, index) {
            ArgLookup::Arg(a) => match a.view() {
                ArgView::Type(q) => {
                    matches!(types.canonical_view(q), TypeView::CanonTemplateTypeParm { .. })
                        || self.is_plain_known_type(q)
                }
                _ => false,
            },
            ArgLookup::Retain(_) => true,
            ArgLookup::Missing => false,
        }
    }

    fn is_plain_known_type(&self, t: QualType) -> bool {
        let types = &self.sema.ast.types;
        if types.qflags(t).intersects(Self::OPEN) {
            return false;
        }
        match types.canonical_view(t) {
            TypeView::Builtin(_) | TypeView::Pointer(_) => true,
            TypeView::Record(d) => self.sema.non_templated_record(d),
            _ => false,
        }
    }

    /// Whether `callee` is a template-id naming function templates whose
    /// declarations say nothing about their arguments: type parameters only,
    /// all given, no constraint, no function parameter (a default argument is
    /// instantiated by the call), an arithmetic result, not `consteval`. The
    /// body is not needed until the call is evaluated.
    fn names_plain_function(&self, callee: ExprId) -> bool {
        let ast = &self.sema.ast;
        if ast.exprs.get(callee).kind() != ExprKind::UnresolvedLookupExpr
            || ast.templates.expr_nns.get(callee).is_some()
        {
            return false;
        }
        let Some(&args) = ast.templates.expr_targs.get(callee) else { return false };
        let args = ast.types.args(args);
        let plain = |a: &TemplateArg| matches!(a.view(), ArgView::Type(t) if self.is_plain_type(t));
        let found = ast.unresolved_decls(callee);
        !found.is_empty()
            && args.iter().all(plain)
            && found.iter().all(|&d| self.is_plain_function_template(d, args.len()))
    }

    fn is_plain_function_template(&self, d: DeclId, args: usize) -> bool {
        let ast = &self.sema.ast;
        let Some(info) = ast.template_info(d) else { return false };
        let Some(f) = info.pattern.filter(|&f| ast.decls.get(f).kind().is_function()) else {
            return false;
        };
        let Some(ty) = ast.decls.get(f).ty() else { return false };
        let TypeView::Function(proto) = ast.types.canonical_view(ty) else { return false };
        let params = ast.templates.param_list(info.params).params;
        let mut n = 0;
        for p in ast.lists.iter::<DeclId>(params) {
            n += 1;
            if ast.decls.get(p).kind() != DeclKind::TemplateTypeParm
                || ast.template_parm(p).is_none_or(|i| i.pack)
            {
                return false;
            }
        }
        n == args
            && !ast.types.qflags(ty).intersects(Self::OPEN)
            && proto.num_params() == 0
            && ast.types.is_arithmetic(proto.ret())
            && !self.sema.is_consteval_kind(f)
            && self.sema.associated_constraints(d).is_empty()
    }

    const OPEN: TypeFlags =
        TypeFlags::DEPENDENT_INSTANTIATION.union(TypeFlags::INSTANTIATION_DEPENDENT);
}
