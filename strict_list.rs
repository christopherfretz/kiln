//! Whether the clause of an abbreviated function template or a generic
//! lambda is *plain*: nothing it names, but its template parameters, can
//! change its answer (spec/ast.md §18.14.4).
//!
//! A clause can name a variable, a function, an enumerator, an alias or the
//! member of a class, and use a concept that does so. What such a name means
//! can be made from a template (`constexpr int nn = n<int>;`), and the key of
//! the clause does not lead there. The key of a written template-head has
//! this limit as well (WP-5834, WP-6056, WP-6079), but these forms never had
//! an account before, so theirs is given only to a clause that is on a short
//! list. Any other form counts, and one added later does too.

use super::closed::{self, Need};
use crate::Ast;
use crate::decl::DeclKind;
use crate::expr::{ExprKind, TraitKind};
use crate::ids::{DeclId, ExprId, QualType};
use crate::types::{ArgView, TemplateArg, TypeView};

/// How many expressions, types and arguments the walk reads before it gives
/// up (and reports a clause that is not plain).
const MAX_STEPS: usize = 4096;

/// Whether each of `constraints` is plain, with the definition of every
/// concept that they use.
pub(super) fn plain(ast: &Ast, constraints: &[ExprId]) -> bool {
    let mut walk =
        Walk { ast, exprs: constraints.to_vec(), types: vec![], args: vec![], concepts: vec![] };
    for _ in 0..MAX_STEPS {
        let plain = if let Some(e) = walk.exprs.pop() {
            walk.expr(e)
        } else if let Some(t) = walk.types.pop() {
            walk.ty(t)
        } else if let Some(a) = walk.args.pop() {
            walk.arg(a)
        } else {
            return true;
        };
        if !plain {
            return false;
        }
    }
    false
}

struct Walk<'a> {
    ast: &'a Ast,
    exprs: Vec<ExprId>,
    types: Vec<QualType>,
    args: Vec<TemplateArg>,
    /// The concepts whose definitions were put on the list.
    concepts: Vec<DeclId>,
}

impl Walk<'_> {
    /// Whether the form of `e` is on the list; its operands are put on it.
    fn expr(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let ex = &ast.exprs;
        let n = ex.get(e);
        match n.kind() {
            ExprKind::ConceptSpecializationExpr => self.concept(e),
            _ if !n.is_instantiation_dependent() => closed::expression_closed(ast, e),
            ExprKind::ParenExpr | ExprKind::ConstantExpr | ExprKind::ImplicitCastExpr => {
                ex.children_into(e, &ast.lists, &mut self.exprs);
                true
            }
            // Between built-in types the operator is the built-in one.
            ExprKind::UnaryOperator | ExprKind::BinaryOperator | ExprKind::CXXFoldExpr => {
                let operands = ex.children(e, &ast.lists);
                let built_in = operands.iter().all(|&x| {
                    !ex.get(x).is_type_dependent() && self.built_in(ex.get(x).ty())
                });
                self.exprs.extend(operands);
                built_in
            }
            ExprKind::DeclRefExpr => {
                let d = ast.decls.get(ex.decl(e));
                d.kind() == DeclKind::NonTypeTemplateParm && self.constant(d.ty())
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                matches!(ex.trait_kind(e), TraitKind::SizeOf | TraitKind::AlignOf)
                    && match ex.trait_type_arg(e) {
                        Some(t) => self.need(t),
                        None => {
                            ex.first_child(e, &ast.lists).is_some_and(|x| self.parameter(x))
                        }
                    }
            }
            ExprKind::TypeTraitExpr => {
                self.types.extend(ast.lists.iter::<QualType>(ex.type_trait_args(e)));
                !matches!(super::trait_reads(ex.type_trait(e)), super::TraitReads::Functions)
            }
            _ => false,
        }
    }

    fn need(&mut self, t: QualType) -> bool {
        self.types.push(t);
        true
    }

    fn built_in(&self, t: QualType) -> bool {
        matches!(self.ast.types.view(self.ast.types.canonical(t).ty()), TypeView::Builtin(_))
    }

    /// Whether a constant template parameter declared with type `t` has a
    /// built-in one; what is written for it is put on the list.
    fn constant(&mut self, t: Option<QualType>) -> bool {
        t.is_some_and(|t| self.built_in(t) && self.need(t))
    }

    /// Whether `e` only names a function parameter; its type is put on the
    /// list.
    fn parameter(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let d = ast.decls.get(ast.exprs.decl(e));
        d.kind() == DeclKind::ParmVar && d.ty().is_some_and(|t| self.need(t))
    }

    /// Whether `t` is a closed type, or a template parameter, the type of a
    /// function parameter, or a pointer or reference to one.
    fn ty(&mut self, t: QualType) -> bool {
        if !self.ast.types.is_dependent(t) {
            return closed::closed(self.ast, t, Need::All);
        }
        match self.ast.types.view(t.ty()) {
            TypeView::TemplateTypeParm(_) => true,
            TypeView::Pointer(x) | TypeView::LValueRef(x) | TypeView::RValueRef(x) => self.need(x),
            TypeView::Decltype { expr, .. } => self.parameter(expr),
            _ => false,
        }
    }

    fn arg(&mut self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Type(t) => self.need(t),
            ArgView::Expr { expr, .. } => {
                self.exprs.push(expr);
                true
            }
            ArgView::Value { ty, .. } => self.built_in(ty),
            _ => false,
        }
    }

    /// Whether concept-id `e` names a concept, and writes each argument of
    /// it; they and the definition are put on the list.
    fn concept(&mut self, e: ExprId) -> bool {
        let ast = self.ast;
        let c = DeclId::new(ast.exprs.get(e).a());
        let Some(args) = ast.exprs.concept_spec_args(e) else { return false };
        self.args.extend(ast.types.args(args));
        if self.concepts.contains(&c) {
            return true;
        }
        self.concepts.push(c);
        let Some(info) = ast.template_info(c) else { return false };
        let Some(definition) = info.constraint else { return false };
        self.exprs.push(definition);
        let params = ast.templates.param_list(info.params).params;
        ast.lists.iter::<DeclId>(params).all(|p| {
            ast.templates.defaults.get(p).is_none()
                && match ast.decls.get(p).kind() {
                    DeclKind::TemplateTypeParm => true,
                    DeclKind::NonTypeTemplateParm => self.constant(ast.decls.get(p).ty()),
                    _ => false,
                }
        })
    }
}
