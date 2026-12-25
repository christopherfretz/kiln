//! The arguments of a failed call in a constraint in which no class can take
//! part (spec/ast.md §18.14.15, "A call without a class", WP-6247). That
//! kiln substituted an argument, or left it out, shows nothing about another
//! compiler: overload resolution and the substitution of a call differ in how
//! far they go on behind the first thing that fails. So each form here is one
//! in which there is no class to complete, and the list is closed.

use kiln_ast::decl::{DeclKind, DefinitionBits, ParamData};
use kiln_ast::exact_map::is_before_in_tu;
use kiln_ast::expr::{ExprKind, ExprNode, ValueCategory};
use kiln_ast::names::DeclNameView;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{ArgView, BuiltinType, TemplateArg, TypeView};
use kiln_ast::written_refs::{SkipReason, SubstKind, WrittenRefId};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;

use super::KeyScope;
use crate::Sema;

impl Sema<'_, '_> {
    /// The place that requires-expression `e` of satisfaction `s` left out
    /// behind `from`, the start of its failed requirement, and its word.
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
        let only = from.is_some_and(|from| self.fails_at_member_without_class(s, e, from));
        Some((at, if only { SkipReason::ParameterOnly } else { SkipReason::Unknown }))
    }

    /// Whether the requirement of `e` that failed, which begins at `from`,
    /// is its last one and nothing but a call `x.f(...)` (alone or in
    /// `{ } noexcept`) in which `x` and each argument are class-free: a type
    /// that is no class has no member, so no name is looked up.
    fn fails_at_member_without_class(&self, s: &KeyScope, e: ExprId, from: Loc) -> bool {
        let ast = &self.ast;
        let Some((x, call)) = self.last_required_call(e) else { return false };
        if self.begin_loc(x) != from {
            return false;
        }
        let callee = ast.exprs.callee(call);
        // The name holds no type: no qualifier, no template arguments, no
        // conversion function. The node's flags are `->` and `template`.
        ast.exprs.get(callee).kind() == ExprKind::CXXDependentScopeMemberExpr
            && ast.exprs.get(callee).aux() == 0
            && !ast.templates.expr_nns.contains(callee)
            && !ast.templates.expr_targs.contains(callee)
            && matches!(
                ast.names.view(ast.dependent_member_name(callee)),
                DeclNameView::Identifier(_) | DeclNameView::Operator(_)
            )
            && ast
                .exprs
                .children(callee, &ast.lists)
                .first()
                .is_some_and(|&x| self.is_class_free_argument(s, x))
            && self.has_class_free_arguments(s, call)
    }

    /// The last requirement of requires-expression `e`, when it is nothing
    /// but a call (alone or in `{ }` or `{ } noexcept`), and that call.
    fn last_required_call(&self, e: ExprId) -> Option<(ExprId, ExprId)> {
        let ast = &self.ast;
        let last = ast.templates.requirements(ast.requires_of(e)?).last()?;
        let &(Requirement::Simple(x) | Requirement::Compound { expr: x, constraint: None, .. }) =
            last
        else {
            return None;
        };
        let call = self.without_parens(x);
        (ast.exprs.get(call).kind() == ExprKind::CallExpr).then_some((x, call))
    }

    /// Whether no class can take part in the overload resolution of `call`,
    /// a call in satisfaction `s` by a qualified name that no declaration was
    /// chosen for: every candidate is a plain function with class-free
    /// parameters, and each argument is class-free. Only for a call that is
    /// the whole last requirement of one of `roots`: a compiler goes on into
    /// an operand beside it, which can name a class without a template
    /// parameter that kiln sees.
    pub(super) fn is_failed_call_without_class(
        &self,
        s: &KeyScope,
        roots: &[ExprId],
        call: ExprId,
    ) -> bool {
        let ast = &self.ast;
        if !roots.iter().any(|&e| self.last_required_call(e).is_some_and(|(_, c)| c == call)) {
            return false;
        }
        let callee = ast.exprs.callee(call);
        if ast.exprs.get(callee).kind() != ExprKind::UnresolvedLookupExpr
            || !ast.templates.expr_nns.contains(callee)
        {
            return false;
        }
        let candidates = ast.unresolved_decls(callee);
        let given = ast.lists.len(ast.exprs.call_args(call));
        !candidates.is_empty()
            && candidates.iter().all(|&d| self.is_candidate_without_class(d, given))
            && self.has_class_free_arguments(s, call)
    }

    /// Whether candidate `d` of a call with `given` arguments that fits no
    /// candidate brings no class into it: a plain function with class-free
    /// parameters, no more of them than there are arguments (a later
    /// declaration can add a default argument, which g++ uses for the name
    /// looked up before it).
    ///
    /// When it takes that many arguments, another compiler can choose it
    /// although kiln finds that no function fits: the compilers do not agree
    /// on every conversion, nor on which attributes and deleted functions end
    /// a call. So choosing it must complete nothing, and it returns a
    /// class-free type or a plain class ([`Self::is_plain_class_before`]).
    fn is_candidate_without_class(&self, d: DeclId, given: usize) -> bool {
        let ast = &self.ast;
        let Some(f) = ast.decls.function(d).filter(|_| self.kind_of(d) == DeclKind::Function)
        else {
            return false;
        };
        let Some(TypeView::Function(ty)) = ast.decls.get(d).ty().map(|t| ast.types.view(t.ty()))
        else {
            return false;
        };
        let count = ast.lists.len(f.params);
        let takes = count == given || (count < given && ty.variadic());
        count <= given
            && ast
                .lists
                .iter::<DeclId>(f.params)
                .all(|p| ast.decls.get(p).ty().is_some_and(|t| self.is_class_free(None, t)))
            && (!takes
                || self.is_class_free(None, ty.ret())
                || self.is_plain_class_before(d, ty.ret()))
    }

    /// Whether `t` is a class that function `d` can return without a class
    /// being completed: it was defined before the first declaration of `d`,
    /// outside templates in a namespace, and has no base, no virtual function,
    /// no user-declared constructor or destructor, and only non-static data
    /// members of class-free types.
    ///
    /// The order is known only in the text of this translation unit, included
    /// files and a precompiled header among it. When the class or that first
    /// declaration comes from an imported module or header unit, the positions
    /// of the two do not tell which came first.
    ///
    /// Such a class is complete before the constraint and its implicit
    /// functions name no other class, so a call that returns it completes
    /// nothing. A member with a destructor would not do: g++ instantiates the
    /// exception specification of that destructor at the call.
    fn is_plain_class_before(&self, d: DeclId, t: QualType) -> bool {
        let ast = &self.ast;
        let TypeView::Record(class) = ast.types.canonical_view(t) else {
            return false;
        };
        let Some(def) = ast.definition(class) else {
            return false;
        };
        let first = ast.first(d);
        let is_imported = |d: DeclId| ast.modules.owner(d).unit != 0;
        if is_imported(def) || is_imported(first) {
            return false;
        }
        ast.decls.record(def).is_some_and(|r| {
            r.defn.contains(DefinitionBits::COMPLETE)
                && !r.defn.contains(DefinitionBits::POLYMORPHIC)
                && !r.defn.contains(DefinitionBits::USER_DECLARED_CTOR)
                && !r.defn.contains(DefinitionBits::USER_DECLARED_DTOR)
        }) && ast.spec_info(def).is_none()
            && self.is_namespace(ast.decls.get(def).ctx())
            && self.is_namespace(ast.decls.lexical_ctx(first))
            && is_before_in_tu(
                self.diags.sm(),
                ast.decls.get(def).loc(),
                ast.decls.get(first).loc(),
            )
            && ast.decls.bases(def, &ast.lists).next().is_none()
            && ast
                .members(def)
                .filter(|&m| self.kind_of(m) == DeclKind::Field)
                .all(|m| ast.decls.get(m).ty().is_some_and(|t| self.is_class_free(None, t)))
    }

    /// Whether `ctx` is a namespace, the global one included.
    fn is_namespace(&self, ctx: Option<DeclId>) -> bool {
        ctx.is_some_and(|c| {
            let c = self.ast.redecl_context(c);
            matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit)
        })
    }

    /// Whether each argument of `call` is class-free.
    fn has_class_free_arguments(&self, s: &KeyScope, call: ExprId) -> bool {
        let args = self.ast.exprs.call_args(call);
        self.ast.lists.iter::<ExprId>(args).all(|a| self.is_class_free_argument(s, a))
    }

    /// `e` without the parentheses around it, and nothing else that
    /// [`Sema::ignore_parens`] looks through: an operand not chosen by
    /// `__builtin_choose_expr` or `_Generic` can name a class.
    fn without_parens(&self, mut e: ExprId) -> ExprId {
        while self.ast.exprs.get(e).kind() == ExprKind::ParenExpr {
            e = self.ast.exprs.operand(e);
        }
        e
    }

    /// Whether argument `e` is one of these, in parentheses or not, with a
    /// class-free type ([`Self::is_class_free`]): a parameter of a
    /// requires-expression, a `static_cast` of one to a reference to its
    /// declared type, a literal that is no string, or the name of a variable,
    /// parameter or enumerator that is not dependent. Any other expression can
    /// complete a class whatever its own type is (`((void)x, 1)`). g++ converts
    /// a string literal to a pointer to plain characters of each kind, so it
    /// chooses a function that no other compiler finds to fit.
    fn is_class_free_argument(&self, s: &KeyScope, e: ExprId) -> bool {
        let exprs = &self.ast.exprs;
        let e = self.without_parens(e);
        let node = exprs.get(e);
        match node.kind() {
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr => true,
            ExprKind::DeclRefExpr => {
                self.declared_type_of_parameter(e).is_some_and(|t| self.is_class_free(Some(s), t))
                    || self.is_class_free_name(e, node)
            }
            ExprKind::CXXStaticCastExpr => {
                // The type as written is kept for some casts only.
                let target = match exprs.cast_written_type(e) {
                    Some(t) => self.referred_type(t),
                    None => (node.value_category() != ValueCategory::PRValue).then_some(node.ty()),
                };
                let operand = self.without_parens(exprs.operand(e));
                self.declared_type_of_parameter(operand).is_some_and(|t| {
                    target == Some(self.referred_type(t).unwrap_or(t))
                        && self.is_class_free(Some(s), t)
                })
            }
            _ => false,
        }
    }

    /// The declared type of the parameter of a requires-expression, no
    /// pack, that `e` names.
    fn declared_type_of_parameter(&self, e: ExprId) -> Option<QualType> {
        let ast = &self.ast;
        if ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return None;
        }
        let d = ast.exprs.decl(e);
        let p = ast.decls.param(d)?;
        let own = ast.decls.get(d).ctx().map(|c| self.kind_of(c));
        (p.flags & ParamData::PACK == 0 && own == Some(DeclKind::RequiresExprBody))
            .then(|| ast.decls.get(d).ty())
            .flatten()
    }

    /// Whether the name `e` (its node: `node`) is not dependent and names an
    /// enumerator, a parameter, or a variable that is neither a class member
    /// nor a specialization of a template, with a class-free type.
    fn is_class_free_name(&self, e: ExprId, node: &ExprNode) -> bool {
        let ast = &self.ast;
        let d = ast.exprs.decl(e);
        let decl = ast.decls.get(d);
        !(node.is_type_dependent()
            || node.is_value_dependent()
            || node.is_instantiation_dependent())
            && match decl.kind() {
                DeclKind::EnumConstant | DeclKind::ParmVar => true,
                DeclKind::Var => {
                    ast.spec_info(d).is_none()
                        && decl.ctx().is_some_and(|c| self.kind_of(c) != DeclKind::CXXRecord)
                }
                _ => false,
            }
            && self.is_class_free(None, decl.ty().unwrap_or_else(|| node.ty()))
    }

    /// What reference type `t` refers to, as written.
    fn referred_type(&self, t: QualType) -> Option<QualType> {
        match self.ast.types.view(t.ty()) {
            TypeView::LValueRef(x) | TypeView::RValueRef(x) => Some(x),
            _ => None,
        }
    }

    /// Whether `t` is built only from arithmetic types, `void`,
    /// `std::nullptr_t` and complete enumerations declared in a namespace,
    /// with pointers, references, arrays with a bound and cv-qualifiers. A
    /// type parameter of the template of `s` stands for its argument, any
    /// other dependent type says no. An array without a bound can get one in a
    /// later declaration, and the compilers do not agree what converts to it.
    ///
    /// An enumeration is in the list because no conversion from or to one
    /// looks at a class unless the other side is a class, and a qualified
    /// name has no argument-dependent lookup. The definition of an
    /// enumeration that is a member of a class belongs to that class.
    fn is_class_free(&self, s: Option<&KeyScope>, t: QualType) -> bool {
        let types = &self.ast.types;
        let t = if types.is_dependent(t) { t } else { types.canonical(t) };
        match types.view(t.ty()) {
            TypeView::Builtin(b) => {
                b == BuiltinType::Void || b == BuiltinType::NullPtr || types.is_arithmetic(t)
            }
            TypeView::Pointer(x) | TypeView::LValueRef(x) | TypeView::RValueRef(x) => {
                self.is_class_free(s, x)
            }
            TypeView::ConstantArray(a) => self.is_class_free(s, a.elem),
            TypeView::Enum(d) => {
                self.ast.definition(d).is_some() && self.is_namespace(self.ast.decls.get(d).ctx())
            }
            TypeView::TemplateTypeParm(p) => {
                s.and_then(|s| self.argument_of(s, p)).is_some_and(|x| self.is_class_free(None, x))
            }
            _ => false,
        }
    }

    /// The argument that satisfaction `s` has for type parameter `p` of its
    /// template. `None` for a parameter of another template, whose arguments
    /// `s` does not have at the same index, and for a pack.
    fn argument_of(&self, s: &KeyScope, p: DeclId) -> Option<QualType> {
        let ast = &self.ast;
        if s.kind != SubstKind::Satisfaction {
            return None;
        }
        let parm = ast.template_parm(p).filter(|x| !x.pack)?;
        let list = ast.templates.param_list(ast.template_info(s.template)?.params);
        let index = usize::from(parm.index);
        let own = ast.lists.iter::<DeclId>(list.params).nth(index)?;
        if ast.first(own) != ast.first(p) {
            return None;
        }
        let args = ast.types.args(s.args);
        match args.get(index).map(TemplateArg::view)? {
            ArgView::Type(t) if args.len() == ast.lists.len(list.params) => Some(t),
            _ => None,
        }
    }
}
