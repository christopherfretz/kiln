//! Failed requirements at which every supported compiler stops
//! (spec/ast.md §18.14.15, `later-requirement`).
//!
//! The kind of a failure does not carry that claim: g++ takes the partial
//! specialization `template <Z T> struct Tr<T>` for an unsatisfied `Z` where
//! `Z` needs `sizeof(T[0])`, and so finds a member, a type or an operator
//! that kiln and clang do not. So the list here names a kind and what the
//! failed lookup rested on, and everything not on it says no.

use kiln_ast::decl::{DeclKind, DefinitionBits, ParamData};
use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::ids::{ArgListId, RawId};
use kiln_ast::templates::Requirement;
use kiln_ast::types::{ArgView, Nns, TypeFlags, TypeView, UnaryTransformKind};
use kiln_ast::written_refs::WrittenRef;
use kiln_ast::{DeclId, ExprId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::fx::FxHashSet;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::templ::args::ArgLookup;
use crate::templ::subst::Substituter;

/// Why the substitution of a requirement failed: its first diagnostic and
/// where. None when that is not known, or it was no substitution that
/// failed (a value, a return constraint, an exception specification).
pub(super) type Failed = Option<(DiagId, Loc)>;

/// What a type is written from ([`Sema::written_plainly`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Written {
    Parameter,
    Builtin,
}

/// The types of the parameters of a requires-expression: as written, and
/// substituted.
pub(super) struct RequiresParams<'a> {
    pub(super) written: &'a [DeclId],
    pub(super) formed: &'a [DeclId],
}

impl Substituter<'_, '_, '_> {
    /// Where the substitution of requirement `r` failed and where `next`,
    /// the one behind it, begins, when every supported compiler stops there,
    /// whatever it chose before. A closed list, each entry shown by a
    /// program for each compiler:
    ///
    /// - a name that is not found, `T::n`, `typename T::n` or `t.n`, in a
    ///   type that is no class or in an ordinary class
    ///   ([`Sema::is_ordinary_class`]);
    /// - a comparison of a number with a pointer
    ///   ([`Self::is_mismatched_comparison`]).
    pub(super) fn every_compiler_stops(
        &self,
        r: Requirement,
        failed: Failed,
        params: &RequiresParams<'_>,
        next: Option<&Requirement>,
    ) -> Option<Span> {
        let (id, lo) = failed?;
        let stop = Span { lo, hi: self.sema.requirement_begin(*next?, true) };
        let e = match r {
            Requirement::Type(t, _) => {
                let TypeView::DependentName { nns, .. } = self.sema.ast.types.view(t.ty()) else {
                    return None;
                };
                let missing = id == DiagId::sema_typename_nested_not_found;
                return self.has_no_such_member(self.qualifier_type(nns)?, missing).then_some(stop);
            }
            Requirement::Simple(e) | Requirement::Compound { expr: e, .. } => e,
            Requirement::Nested(_) => return None,
        };
        let missing = |loc: Loc| id == DiagId::sema_no_member && loc == lo;
        (self.misses_a_name(e, &missing, params) || self.is_mismatched_comparison(e, params))
            .then_some(stop)
    }

    /// Whether `e` has a name that no supported compiler finds. Looks only
    /// into expressions that substitute all their operands; `missing` says
    /// whether kiln did not find the name at a place.
    fn misses_a_name(
        &self,
        e: ExprId,
        missing: &dyn Fn(Loc) -> bool,
        params: &RequiresParams<'_>,
    ) -> bool {
        let ast = &self.sema.ast;
        let loc = ast.exprs.get(e).loc();
        let object = match ast.exprs.get(e).kind() {
            ExprKind::ParenExpr
            | ExprKind::UnaryOperator
            | ExprKind::BinaryOperator
            | ExprKind::CallExpr => None,
            ExprKind::DependentScopeDeclRefExpr => ast
                .dependent_scope_ref_name(e)
                .as_ident()
                .and_then(|_| self.qualifier_type(NnsId::try_new(ast.exprs.get(e).a())?)),
            ExprKind::CXXDependentScopeMemberExpr
                if ast.exprs.get(e).aux() == 0
                    && ast.templates.expr_nns.get(e).is_none()
                    && ast.dependent_member_name(e).as_ident().is_some() =>
            {
                ast.exprs
                    .first_child(e, &ast.lists)
                    .and_then(|x| self.parameter_type(self.sema.ignore_parens(x), params))
            }
            _ => return false,
        };
        object.is_some_and(|t| self.has_no_such_member(t, missing(loc)))
            || ast
                .exprs
                .children(e, &ast.lists)
                .into_iter()
                .any(|kid| self.misses_a_name(kid, missing, params))
    }

    /// The type a qualifier `T::` names, `T` being a type in the form of
    /// [`Sema::written_plainly`].
    fn qualifier_type(&self, nns: NnsId) -> Option<QualType> {
        let types = &self.sema.ast.types;
        let Nns::Type { prefix: None, ty, .. } = types.nns_view(nns) else { return None };
        let TypeView::CanonTemplateTypeParm { depth, index, pack: false } =
            types.canonical_view(ty)
        else {
            return None;
        };
        self.sema.written_plainly(ty)?;
        let arg = |l, i| types.args(l).get(i).copied();
        match self.args.lookup(depth.try_into().ok()?, index.try_into().ok()?, arg) {
            ArgLookup::Arg(a) => match a.view() {
                ArgView::Type(t) => Some(t),
                _ => None,
            },
            _ => None,
        }
    }

    /// The type of `e`, a parameter of the requires-expression, when that is
    /// in the form of [`Sema::written_plainly`].
    fn parameter_type(&self, e: ExprId, params: &RequiresParams<'_>) -> Option<QualType> {
        let ast = &self.sema.ast;
        let pack = |&p: &DeclId| ast.decls.param(p).is_none_or(|x| x.flags & ParamData::PACK != 0);
        if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr
            || params.written.len() != params.formed.len()
            || params.written.iter().any(pack)
        {
            return None;
        }
        let d = DeclId::from_raw(ast.exprs.get(e).a())?;
        let i = params.written.iter().position(|&p| p == d)?;
        self.sema.written_plainly(ast.decls.get(d).ty()?)?;
        ast.decls.get(params.formed[i]).ty()
    }

    /// Whether no supported compiler finds a certain name in `t`; `missing`:
    /// kiln did not.
    fn has_no_such_member(&self, t: QualType, missing: bool) -> bool {
        let types = &self.sema.ast.types;
        match types.canonical_view(self.sema.non_reference(t)) {
            TypeView::Record(d) => missing && self.sema.is_ordinary_class(d),
            TypeView::Enum(d) => missing && !self.sema.is_in_specialization(d),
            TypeView::Builtin(_)
            | TypeView::Pointer(_)
            | TypeView::MemberPointer { .. }
            | TypeView::ConstantArray(_)
            | TypeView::Function(_) => true,
            _ => false,
        }
    }

    /// Whether `e` compares, by a built-in operator, a number with a pointer,
    /// a member pointer, `nullptr`, an array or a function, in either order.
    /// Both operands are parameters ([`Self::parameter_type`]): no
    /// overloaded operator can exist, nothing was chosen to form their
    /// types, and neither is a null pointer constant (g++ takes `T()` for
    /// one).
    fn is_mismatched_comparison(&self, e: ExprId, params: &RequiresParams<'_>) -> bool {
        use BinaryOp as B;
        let ast = &self.sema.ast;
        let e = self.sema.ignore_parens(e);
        if ast.exprs.get(e).kind() != ExprKind::BinaryOperator
            || !matches!(
                ast.exprs.binary_op(e),
                B::EQ | B::NE | B::LT | B::GT | B::LE | B::GE | B::Cmp
            )
        {
            return false;
        }
        let is_number = |x: ExprId| {
            let t = self.parameter_type(self.sema.ignore_parens(x), params)?;
            let t = self.sema.non_reference(t);
            match ast.types.canonical_view(t) {
                TypeView::Pointer(_)
                | TypeView::MemberPointer { .. }
                | TypeView::ConstantArray(_)
                | TypeView::Function(_) => Some(false),
                TypeView::Complex(_) => Some(true),
                TypeView::Builtin(_) if self.sema.is_nullptr_type(t) => Some(false),
                TypeView::Builtin(_) if ast.types.is_arithmetic(t) => Some(true),
                _ => None,
            }
        };
        let kids = ast.exprs.children(e, &ast.lists);
        matches!(kids[..], [l, r] if is_number(l).zip(is_number(r)).is_some_and(|(l, r)| l != r))
    }
}

impl Sema<'_, '_> {
    /// Whether type `t` is written from a template type parameter or a
    /// built-in type with nothing but cv, `&`, `&&` and `*` around it, so
    /// that no compiler chose a specialization or a candidate to form it.
    ///
    /// A typedef is looked through, and an alias template that only names
    /// its one parameter in such a form. So are `std::remove_reference`,
    /// `remove_const`, `remove_volatile`, `remove_cv` and `remove_cvref`
    /// (their `::type`, the `_t` form and the built-in one): the standard
    /// gives their specializations, and a program may not add one
    /// ([meta.rqmts]/4).
    fn written_plainly(&self, t: QualType) -> Option<Written> {
        let types = &self.ast.types;
        match types.view(t.ty()) {
            TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { pack: false, .. } => {
                Some(Written::Parameter)
            }
            TypeView::Builtin(_) => Some(Written::Builtin),
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::Paren(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Elaborated { named: x, .. } => self.written_plainly(x),
            TypeView::Typedef { decl: d, underlying }
            | TypeView::Using { shadow: d, underlying }
                if !self.is_in_specialization(d) =>
            {
                self.written_plainly(underlying)
            }
            TypeView::UnaryTransform { kind, base, .. } if removes_qualifiers(kind) => {
                self.written_plainly(base)
            }
            TypeView::TemplateSpecialization { name, args, alias: true, .. } => {
                let alias = types.template_decl(name)?;
                let text = self.ast.template_info(alias)?.pattern?;
                let text = self.ast.decls.typedef(text)?.underlying;
                let inside = self.ast.decls.get(alias).ctx();
                let one = self.template_param_count(alias) == 1
                    && !inside.is_some_and(|c| self.is_in_specialization(c));
                (one && self.written_plainly(text)? == Written::Parameter)
                    .then(|| self.only_argument(args))?
            }
            // `typename std::remove_reference<T>::type`.
            TypeView::DependentName { nns, name, .. } => {
                let Nns::Type { ty, .. } = types.nns_view(nns) else { return None };
                let TypeView::TemplateSpecialization { name: class, args, alias: false, .. } =
                    types.view(types.desugar_top(ty).ty())
                else {
                    return None;
                };
                let std_trait = self.removes_qualifiers_in_std(types.template_decl(class)?);
                (std_trait && name == self.intern("type")).then(|| self.only_argument(args))?
            }
            _ => None,
        }
    }

    /// [`Self::written_plainly`] of the one type in `args`.
    fn only_argument(&self, args: ArgListId) -> Option<Written> {
        match self.ast.types.args(args) {
            [a] => match a.view() {
                ArgView::Type(t) => self.written_plainly(t),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether class template `d` is one of the five of
    /// [`Self::written_plainly`], declared in namespace `std`.
    fn removes_qualifiers_in_std(&self, d: DeclId) -> bool {
        const TRAITS: [&str; 5] =
            ["remove_reference", "remove_const", "remove_volatile", "remove_cv", "remove_cvref"];
        self.kind_of(d) == DeclKind::ClassTemplate
            && self.is_in_std_namespace(d)
            && self
                .ast
                .decls
                .get(d)
                .name()
                .as_ident()
                .is_some_and(|n| TRAITS.contains(&crate::decl::sym_str(self, n).as_str()))
    }

    /// Whether every compiler sees the same members in class `d`: complete,
    /// no closure type, without a using-enum-declaration (which can name the
    /// enumeration through a template), and neither it nor a base of it, at
    /// any depth, is formed from a template, stands inside one or is named
    /// through one.
    fn is_ordinary_class(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        let Some(def) = ast.definition_unaudited(d) else { return false };
        let complete =
            ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::COMPLETE));
        complete
            && ast.closure_lambda(d).is_none()
            && !self.is_in_specialization(d)
            && !ast.members(def).any(|m| self.kind_of(m) == DeclKind::UsingEnum)
            && ast
                .decls
                .bases(def, &ast.lists)
                .all(|b| self.class_named(b.ty).is_some_and(|b| self.is_ordinary_class(b)))
    }

    /// Whether every part of requires-expression `e` that stands behind
    /// `from` depends on a template parameter. The compilers substitute such
    /// a part only when they come to it; any other (`sizeof(B<int>)`, an
    /// alias template that drops its argument) they instantiate at the
    /// definition, whatever fails later. `names` are the names on record of
    /// the constraint.
    ///
    /// Closed in both directions: each expression is dependent or a literal,
    /// and each name is a parameter, dependent, or one of
    /// [`Self::is_dependent_name`], the function of a dependent call, or the
    /// concept that a dependent `{ expression } ->` is checked with.
    pub(crate) fn rest_is_dependent(&self, e: ExprId, from: Loc, names: &[&WrittenRef]) -> bool {
        let Some(q) = self.ast.requires_of(e) else { return false };
        let mut used: FxHashSet<Loc> = FxHashSet::default();
        let rest = Span { lo: from, hi: self.whole_range(e).hi };
        self.ast.templates.requirements(q).iter().all(|&r| {
            let begin = match r {
                Requirement::Type(_, at) => at,
                Requirement::Simple(x)
                | Requirement::Nested(x)
                | Requirement::Compound { expr: x, .. } => self.whole_range(x).lo,
            };
            begin < from || self.is_dependent_requirement(r, names, &mut used)
        }) && names
            .iter()
            .filter(|r| rest.lo <= r.range.lo && r.range.lo < rest.hi)
            .all(|r| used.contains(&r.range.lo) || self.is_dependent_name(r, names))
    }

    /// The part of [`Self::rest_is_dependent`] that looks at the expressions
    /// of `r`. `used` gets the places of the called functions and of the
    /// concepts behind `->`.
    fn is_dependent_requirement(
        &self,
        r: Requirement,
        names: &[&WrittenRef],
        used: &mut FxHashSet<Loc>,
    ) -> bool {
        // The first name in a range (without an end: from a place on) that
        // names a declaration of one of these kinds.
        let first = |lo: Loc, hi: Option<Loc>, of: &[DeclKind]| {
            let kind = |r: &WrittenRef| r.entity.map(|d| self.ast.decls.get(d).kind());
            names
                .iter()
                .filter(|r| lo <= r.range.lo && hi.is_none_or(|hi| r.range.lo < hi))
                .filter(|r| kind(r).is_some_and(|k| of.contains(&k)))
                .map(|r| r.range.lo)
                .min()
        };
        let e = match r {
            Requirement::Type(t, _) => {
                return self.ast.types.qflags(t).contains(TypeFlags::DEPENDENT);
            }
            Requirement::Simple(e) | Requirement::Nested(e) => e,
            Requirement::Compound { expr: e, constraint, .. } => {
                if constraint.is_some() {
                    if !self.ast.exprs.get(e).is_type_dependent() {
                        return false;
                    }
                    let end = self.whole_range(e).hi;
                    used.extend(first(end, None, &[DeclKind::Concept]));
                }
                e
            }
        };
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            let node = self.ast.exprs.get(x);
            let literal = matches!(
                node.kind(),
                ExprKind::IntegerLiteral
                    | ExprKind::CharacterLiteral
                    | ExprKind::CXXBoolLiteralExpr
                    | ExprKind::ImplicitCastExpr
                    | ExprKind::ParenExpr
                    | ExprKind::ConstantExpr
            );
            if !literal && !node.is_instantiation_dependent() {
                return false;
            }
            match node.kind() {
                ExprKind::CXXFoldExpr | ExprKind::LambdaExpr => return false,
                ExprKind::RequiresExpr => {
                    let Some(q) = self.ast.requires_of(x) else { return false };
                    let mut inner = self.ast.templates.requirements(q).iter();
                    if !inner.all(|&r| self.is_dependent_requirement(r, names, used)) {
                        return false;
                    }
                }
                ExprKind::CallExpr => {
                    let kids = self.ast.exprs.children(x, &self.ast.lists);
                    let Some((&callee, args)) = kids.split_first() else { return false };
                    // The name of a function has no dependence of its own.
                    if matches!(
                        self.ast.exprs.get(callee).kind(),
                        ExprKind::UnresolvedLookupExpr | ExprKind::DeclRefExpr
                    ) {
                        let at = self.whole_range(callee);
                        let function = [DeclKind::Function, DeclKind::FunctionTemplate];
                        used.extend(first(at.lo, Some(at.hi), &function));
                    } else {
                        stack.push(callee);
                    }
                    stack.extend(args);
                }
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        true
    }

    /// The class that `t` names by itself or by a typedef outside templates.
    fn class_named(&self, t: QualType) -> Option<DeclId> {
        match self.ast.types.view(t.ty()) {
            TypeView::Record(d) => Some(d),
            TypeView::Elaborated { named: x, .. } => self.class_named(x),
            TypeView::Typedef { decl: d, underlying }
            | TypeView::Using { shadow: d, underlying }
                if !self.is_in_specialization(d) =>
            {
                self.class_named(underlying)
            }
            _ => None,
        }
    }

    /// Whether `d` is formed from a template, or stands inside one.
    fn is_in_specialization(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        std::iter::successors(Some(d), |&c| ast.decls.get(c).ctx()).any(|c| {
            ast.spec_info(c).is_some()
                || ast.described_template(c).is_some()
                || ast.partial_spec_info(c).is_some()
        })
    }
}

/// The compiler's own form of a trait of [`Sema::written_plainly`].
fn removes_qualifiers(kind: UnaryTransformKind) -> bool {
    use UnaryTransformKind as K;
    matches!(
        kind,
        K::RemoveReference | K::RemoveConst | K::RemoveVolatile | K::RemoveCv | K::RemoveCvref
    )
}
