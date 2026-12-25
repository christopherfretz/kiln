//! The declarations a constant value names (spec/ast.md §18.14.11,
//! WP-6362).
//!
//! The argument of a non-type template parameter is kept as a value. A
//! pointer, a reference, a pointer to member, a class object with such a
//! member and a reflection name declarations there that no expression
//! spells: the readers of an expression treat each as written in it.

use kiln_ast::consts::{ConstValue, PtrBase, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::ConstValueId;
use kiln_ast::reflected_entity::ReflectedEntity;
use kiln_ast::{DeclId, ExprId};
use kiln_source::fx::FxHashSet;

use crate::Sema;

impl Sema<'_, '_> {
    /// The variables and functions that `e` names through a value and not
    /// by a name of its own: `e` is the value a template parameter was
    /// replaced with, or a template parameter object. Empty for any other
    /// expression.
    pub(super) fn names_in_value_of(&self, e: ExprId) -> Vec<DeclId> {
        let ex = &self.ast.exprs;
        let mut names = ValueNames::default();
        match ex.get(e).kind() {
            ExprKind::ConstantExpr if ex.get(ex.operand(e)).kind() == ExprKind::OpaqueValueExpr => {
                if let Some(v) = ex.constant_value(e) {
                    self.value_names(v, &mut names);
                }
            }
            ExprKind::DeclRefExpr if self.kind_of(ex.decl(e)) == DeclKind::TemplateParamObject => {
                self.object_names(ex.decl(e), &mut names);
            }
            _ => {}
        }
        names.out
    }

    /// The variables and functions that the non-type template arguments in
    /// `e`, a substituted expression, name, by a name or in a value.
    pub(super) fn names_in_arguments_of(&self, e: ExprId) -> Vec<DeclId> {
        let mut out = Vec::new();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if self.ast.exprs.get(x).kind() == ExprKind::SubstNonTypeTemplateParmExpr {
                for d in self.names_in_argument(x) {
                    if !out.contains(&d) {
                        out.push(d);
                    }
                }
            } else {
                self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
            }
        }
        out
    }

    /// [`Sema::names_in_arguments_of`] for one argument, the
    /// `SubstNonTypeTemplateParmExpr` `e`.
    pub(super) fn names_in_argument(&self, e: ExprId) -> Vec<DeclId> {
        let ex = &self.ast.exprs;
        let mut out = Vec::new();
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match ex.get(x).kind() {
                ExprKind::DeclRefExpr | ExprKind::MemberExpr
                    if self.kind_of(ex.decl(x)) != DeclKind::TemplateParamObject =>
                {
                    out.push(ex.decl(x));
                }
                _ => out.extend(self.names_in_value_of(x)),
            }
            ex.children_into(x, &self.ast.lists, &mut stack);
        }
        out
    }

    /// Adds what the value of `d`, an object without a name in the source,
    /// names.
    fn object_names(&self, d: DeclId, names: &mut ValueNames) {
        if names.objects.insert(d)
            && let Some(v) = self.ast.object_value(d)
        {
            self.value_names(v, names);
        }
    }

    /// Adds the declarations that `v` names, in the order of the value. A
    /// variable is one of them; what its own value names is read with it.
    fn value_names(&self, v: ConstValueId, names: &mut ValueNames) {
        let scalar = match self.ast.consts.get(v) {
            ConstValue::Scalar(s) => s,
            // Only an aggregate (or an object) can be reached again.
            ConstValue::Aggregate(img) => {
                if names.values.insert(v) {
                    let parts: Vec<ConstValueId> = img.relocs.iter().map(|r| r.value).collect();
                    for p in parts {
                        self.value_names(p, names);
                    }
                }
                return;
            }
        };
        match scalar {
            Scalar::Pointer { base, .. } => match base {
                PtrBase::Function(f) => names.push(f),
                PtrBase::Decl(d) if self.kind_of(d) != DeclKind::TemplateParamObject => {
                    names.push(d);
                }
                PtrBase::Decl(d) | PtrBase::Temporary(d) => self.object_names(d, names),
                PtrBase::Const(c) => self.value_names(c, names),
                _ => {}
            },
            Scalar::MemberPtr { member, .. } => names.push(member),
            Scalar::Reflection { id, .. } => match self.ast.reflected_entity(id) {
                ReflectedEntity::Entity { entity, .. } => names.push(entity),
                ReflectedEntity::Value(c) | ReflectedEntity::Object(c) => {
                    self.value_names(c, names);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

/// The names found, each once, and the objects and aggregates already
/// walked (a constant may point to itself).
#[derive(Default)]
struct ValueNames {
    out: Vec<DeclId>,
    objects: FxHashSet<DeclId>,
    values: FxHashSet<ConstValueId>,
}

impl ValueNames {
    fn push(&mut self, d: DeclId) {
        if !self.out.contains(&d) {
            self.out.push(d);
        }
    }
}
