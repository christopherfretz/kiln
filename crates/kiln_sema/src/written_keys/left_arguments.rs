//! The arguments of a call that a failed satisfaction left out (spec/ast.md
//! §18.14.15, "What was reached" and `parameter-only`, WP-6247).

use kiln_ast::decl::{DeclKind, ParamData};
use kiln_ast::expr::{ExprKind, ValueCategory};
use kiln_ast::templates::Requirement;
use kiln_ast::types::{ArgView, BuiltinType, TemplateArg, TypeView};
use kiln_ast::written_refs::{
    QualLink, REF_UNRESOLVED, ROUTES_AMBIGUOUS, ROUTES_COMPLETE, RefRole, RegionPart, RouteKind,
    SkipReason, SubstKind, SubstRef, WrittenRefId,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::{Loc, Span};

use super::KeyScope;
use crate::Sema;

impl Sema<'_, '_> {
    /// The place that requires-expression `e` of satisfaction `s` left out
    /// behind `from`, the start of its last requirement, and its word.
    /// `open`: the names in it that no lookup needed. `None` when no
    /// template parameter stands there.
    pub(super) fn left_in_requirement(
        &self,
        s: &KeyScope,
        e: ExprId,
        from: Option<Loc>,
        open: &[WrittenRefId],
    ) -> Option<(Loc, SkipReason)> {
        let at = self.parameter_behind(open.iter().copied(), None, from)?;
        let plain = from.map_or_else(Vec::new, |_| self.plain_arguments(s, e));
        let refs = &self.ast.written_refs;
        let other = open.iter().copied().filter(|&w| {
            let r = refs.get(w).range;
            !plain.iter().any(|p| p.lo <= r.lo && r.hi <= p.hi)
        });
        let only = !plain.is_empty() && self.parameter_behind(other, None, from).is_none();
        Some((at, if only { SkipReason::ParameterOnly } else { SkipReason::Unknown }))
    }

    /// The arguments of the call that is the last requirement of
    /// requires-expression `e` that are nothing but a parameter of `e`
    /// ([`Self::is_plain_argument`]), if the name called was looked up in
    /// the type or object in front of it and nothing was found.
    fn plain_arguments(&self, s: &KeyScope, e: ExprId) -> Vec<Span> {
        let ast = &self.ast;
        if s.kind != SubstKind::Satisfaction {
            return Vec::new();
        }
        let Some(data) = ast.requires_of(e) else { return Vec::new() };
        let call = match ast.templates.requirements(data).last() {
            Some(&(Requirement::Simple(x) | Requirement::Compound { expr: x, .. })) => {
                self.ignore_parens(x)
            }
            _ => return Vec::new(),
        };
        if ast.exprs.get(call).kind() != ExprKind::CallExpr {
            return Vec::new();
        }
        let parts = ast.exprs.children(call, &ast.lists);
        let Some((&callee, args)) = parts.split_first() else {
            return Vec::new();
        };
        let within = self.whole_range(callee);
        let refs = &ast.written_refs;
        let nothing_found = s.rows.iter().any(|row| {
            let r = refs.get(row.entry);
            row.flags & REF_UNRESOLVED != 0
                && row.found.is_none()
                && row.routes.is_none()
                && r.role == RefRole::Member
                && within.lo <= r.range.lo
                && r.range.hi <= within.hi
        });
        if !nothing_found {
            return Vec::new();
        }
        let params: Vec<DeclId> = ast.lists.iter(data.params).collect();
        args.iter()
            .filter(|&&a| self.is_plain_argument(s, a, &params))
            .map(|&a| self.whole_range(a))
            .collect()
    }

    /// Whether argument `e` is one of `params` and no pack, or a
    /// `static_cast` of one to a reference to its own declared type, which
    /// is a type parameter that stands for a scalar other than a pointer to
    /// member. Substituting it looks up no name and instantiates nothing:
    /// the type of the parameter was substituted before. (A cast between
    /// class types looks for conversions, and completes the class.)
    fn is_plain_argument(&self, s: &KeyScope, e: ExprId, params: &[DeclId]) -> bool {
        let ast = &self.ast;
        let e = self.ignore_parens(e);
        let named = |e: ExprId| {
            let e = self.ignore_parens(e);
            (ast.exprs.get(e).kind() == ExprKind::DeclRefExpr)
                .then(|| ast.exprs.decl(e))
                .filter(|p| params.contains(p))
                .filter(|&p| ast.decls.param(p).is_some_and(|x| x.flags & ParamData::PACK == 0))
        };
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr => named(e).is_some(),
            ExprKind::CXXStaticCastExpr => {
                let Some(p) = named(ast.exprs.operand(e)) else { return false };
                let node = ast.exprs.get(e);
                let target = match ast.exprs.cast_written_type(e) {
                    Some(t) => self.referred_type(t),
                    None => (node.value_category() != ValueCategory::PRValue).then_some(node.ty()),
                };
                let declared = ast.decls.get(p).ty().map(|t| self.referred_type(t).unwrap_or(t));
                target.is_some() && target == declared && {
                    target.is_some_and(|t| self.stands_for_scalar(s, t))
                }
            }
            _ => false,
        }
    }

    /// What reference type `t` refers to, as written.
    fn referred_type(&self, t: QualType) -> Option<QualType> {
        match self.ast.types.view(t.ty()) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => Some(x),
            _ => None,
        }
    }

    /// Whether `t` is written as a type parameter of the outermost template
    /// `s.template`, and its argument is an arithmetic type, an enumeration,
    /// `std::nullptr_t`, a pointer (not one to a member), or a reference to
    /// one of these.
    fn stands_for_scalar(&self, s: &KeyScope, t: QualType) -> bool {
        let ast = &self.ast;
        let TypeView::TemplateTypeParm(p) = ast.types.view(t.ty()) else { return false };
        let (Some(parm), Some(info)) = (ast.template_parm(p), ast.template_info(s.template)) else {
            return false;
        };
        let list = ast.templates.param_list(info.params);
        let args = ast.types.args(s.args);
        let index = usize::from(parm.index);
        if parm.pack
            || parm.depth != 0
            || list.depth != 0
            || args.len() != ast.lists.len(list.params)
            || ast.lists.iter::<DeclId>(list.params).nth(index).map(|d| ast.first(d))
                != Some(ast.first(p))
        {
            return false;
        }
        let Some(ArgView::Type(arg)) = args.get(index).map(TemplateArg::view) else { return false };
        let arg = ast.types.canonical(arg);
        let arg = self.referred_type(arg).map_or(arg, |x| ast.types.canonical(x));
        ast.types.is_arithmetic(arg)
            || ast.types.as_enum(arg).is_some()
            || ast.types.is_pointer(arg)
            || ast.types.builtin(arg) == Some(BuiltinType::NullPtr)
    }

    /// Whether overload resolution of the call `call` failed after every
    /// argument was substituted, by the row `row` of a qualified name: its
    /// lookup at the definition found functions and function templates
    /// alone, and each template among them is out by the number of the
    /// arguments ([`Self::is_out_by_count`]).
    pub(super) fn is_failed_qualified_call(&self, row: &SubstRef, call: ExprId) -> bool {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let r = refs.get(row.entry);
        if row.flags & REF_UNRESOLVED == 0
            || matches!(r.qualifier.link(), QualLink::None)
            || self.template_args_end(r.range.hi).is_some()
        {
            return false;
        }
        let Some(set) = row.routes else { return false };
        if refs.route_flags_of(set) & (ROUTES_COMPLETE | ROUTES_AMBIGUOUS) != ROUTES_COMPLETE {
            return false;
        }
        let args = ast.exprs.children(call, &ast.lists);
        let args = args.get(1..).unwrap_or_default();
        if args.iter().any(|&a| ast.exprs.get(a).kind() == ExprKind::PackExpansionExpr) {
            return false;
        }
        let Ok(nargs) = u32::try_from(args.len()) else { return false };
        let routes = refs.routes_of(set);
        !routes.is_empty()
            && routes.iter().all(|route| {
                let kind = self.kind_of(ast.strip_shadow(route.found));
                matches!(route.kind, RouteKind::Qualified { .. })
                    && (kind.is_function()
                        || (kind == DeclKind::FunctionTemplate
                            && self.is_out_by_count(ast.strip_shadow(route.found), nargs)))
            })
    }

    /// Whether function template `template` cannot take `nargs` arguments,
    /// and no compiler looks at anything of a call with that many before it
    /// sees that. A template that can take them may have a constraint that a
    /// level checks or leaves out without a record. And g++ 13 deduces from
    /// the arguments before it counts them, which completes the class of an
    /// argument for a parameter `Z<T>`: each parameter has to be nothing but
    /// a type parameter ([`Self::is_parameter_only`]) or not dependent.
    fn is_out_by_count(&self, template: DeclId, nargs: u32) -> bool {
        let ast = &self.ast;
        let Some(f) = self.templated_function(template).and_then(|f| ast.decls.function(f)) else {
            return false;
        };
        self.arity_discards_candidate(template, nargs)
            && ast.lists.iter::<DeclId>(f.params).zip(0..).all(|(p, i)| {
                ast.decls.get(p).ty().is_some_and(|t| !ast.types.is_dependent(t))
                    || self.is_parameter_only(template, RegionPart::ParamType, i)
            })
    }
}
