//! Which declarations `g++` names as kiln's mangler does.
//!
//! The mangler is clang's, with one form written as g++ writes it
//! ([`mangle::AnonIds::with_gnu_qualifiers`]): the qualifier of a dependent
//! name in an expression. g++ is answered for the forms a differential
//! test proves equal for g++ 13, 14 and 16: functions, variables, structors
//! and the static locals of functions, declared in named namespaces and
//! classes, with fundamental, class and enumeration types, pointers and
//! references in their signatures, specializations over such types, and
//! signatures that name a member of a dependent class template
//! specialization in an expression ([`Form::expr`]). Forms known to differ
//! answer [`Reason::KnownDivergence`], any other [`Reason::NotModelled`].

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, ExprKind, UnaryOp};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, NnsId, QualType};
use kiln_ast::names::DeclNameView;
use kiln_ast::types::{
    ArgView, BuiltinType, Nns, PrintOptions, TagKeyword, TemplateName, TypeFlags, TypeView,
    print_type,
};
use kiln_source::fx::FxHashSet;
use kiln_source::symbol::Symbol;

use super::Reason;
use crate::mangle;

/// How deep a type is followed.
const DEPTH: u32 = 32;

/// Whether g++ `version` names `d` as kiln does. `apart` are the closure
/// types it is known to number otherwise.
pub(super) fn agrees(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    let local = ast.is_static_local(d);
    if !ast.modules.units.is_empty() || (local && ast.lang_c) {
        return Err(Reason::NotModelled);
    }
    if mangle::asm_label_bytes(ast, d).is_some()
        || (!local && mangle::is_unmangled(ast, d) && !mangle::is_regcall_fn(ast, d))
    {
        return Ok(());
    }
    let mut form = Form::new(ast, version, apart);
    form.entity(d, DEPTH);
    // Entities other units cannot name: g++ 16 marks those of an unnamed
    // namespace. A static local is named after its function.
    let named_after = mangle::enclosing_function(ast, d).filter(|_| local).unwrap_or(d);
    if mangle::is_internal_symbol(ast, named_after) {
        form.fail(Reason::NotModelled);
    }
    form.answer()
}

/// Whether g++ derives the names of the guard and the TLS functions of
/// variable `d` from the name kiln does. It mangles a variable with C
/// language linkage for them, its namespace included; clang and kiln write
/// the plain name. The caller refuses an asm label and abi tags.
pub(super) fn derives(
    ast: &Ast,
    version: u32,
    apart: &FxHashSet<DeclId>,
    d: DeclId,
) -> Result<(), Reason> {
    let mut scope = mangle::effective_ctx(ast, d);
    while let Some(c) = scope
        && ast.decls.get(c).kind() == DeclKind::LinkageSpec
    {
        scope = ast.decls.get(c).ctx();
    }
    if mangle::is_extern_c(ast, d)
        && scope.is_none_or(|c| ast.decls.get(c).kind() != DeclKind::TranslationUnit)
    {
        return Err(Reason::KnownDivergence);
    }
    agrees(ast, version, apart, d)
}

/// The walk of a declaration's name.
struct Form<'a> {
    ast: &'a Ast,
    version: u32,
    apart: &'a FxHashSet<DeclId>,
    verdict: Option<Reason>,
    /// A type of the signature names a member of a dependent type in an
    /// expression, whether the form is answered or not.
    scoped: bool,
    /// The same, in a form that is answered.
    named: bool,
    /// A type of the signature is a dependent specialization or a member of
    /// one: answered beside a scoped name only.
    specialized: bool,
    /// The members of dependent types that qualify a name (`X<T>::Y::`), and
    /// those that are types of the signature: one that is both is one
    /// substitution for g++, two for the mangler.
    qualifiers: Vec<(NnsId, Symbol)>,
    members: Vec<(NnsId, Symbol)>,
    /// The dependent specializations, canonical, and whether an expression
    /// has parentheses ([`Self::parted_by_parens`]).
    specializations: Vec<QualType>,
    parens: bool,
}

impl<'a> Form<'a> {
    fn new(ast: &'a Ast, version: u32, apart: &'a FxHashSet<DeclId>) -> Self {
        Form {
            ast,
            version,
            apart,
            verdict: None,
            scoped: false,
            named: false,
            specialized: false,
            qualifiers: Vec::new(),
            members: Vec::new(),
            specializations: Vec::new(),
            parens: false,
        }
    }

    /// The answer once the name is walked.
    fn answer(mut self) -> Result<(), Reason> {
        if (self.specialized && !self.named)
            || self.qualifiers.iter().any(|q| self.members.contains(q))
            || self.parted_by_parens()
        {
            self.fail(Reason::NotModelled);
        }
        match self.verdict {
            None => Ok(()),
            Some(_) if self.scoped => Err(Reason::KnownDivergence),
            Some(r) => Err(r),
        }
    }

    /// Whether two specializations differ in parentheses only
    /// (`I<X<T>::n>`, `I<(X<T>::n)>`): one type, so one substitution, for
    /// g++, two for the mangler.
    fn parted_by_parens(&self) -> bool {
        if !self.parens {
            return false;
        }
        let types = &self.ast.types;
        let mut spelled: Vec<(String, QualType)> = Vec::new();
        self.specializations.iter().any(|&q| {
            let mut text = print_type(types, self.ast, q, PrintOptions::default());
            text.retain(|c| !matches!(c, '(' | ')'));
            let parted = spelled.iter().any(|(t, o)| *t == text && !types.same_type(*o, q));
            spelled.push((text, q));
            parted
        })
    }

    /// Records that the name is not known to agree; that it is known to
    /// differ says more.
    fn fail(&mut self, r: Reason) {
        if self.verdict != Some(Reason::KnownDivergence) {
            self.verdict = Some(r);
        }
    }

    /// The name and the scopes of `d`.
    fn entity(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        let first = ast.first(d);
        let kind = ast.decls.get(first).kind();
        if ast.closure_lambda(first).is_some() {
            return self.closure(first, depth);
        }
        let named = match ast.names.view(ast.decls.get(first).name()) {
            DeclNameView::Identifier(_) | DeclNameView::Destructor(_) => true,
            DeclNameView::Operator(_) => kind.is_function(),
            DeclNameView::Constructor(_) => ast.decls.inherited_ctor(first).is_none(),
            _ => false,
        };
        if !named || mangle::abi_tags(ast, first).is_some() {
            self.fail(Reason::NotModelled);
        }
        if let Some((_, s)) = ast.spec_info(first) {
            self.constrained(s.template);
            if mangle::template_pattern_is_internal(ast, s.template) {
                // clang marks the explicit specializations of an internal
                // template with `L` too, g++ does not.
                self.fail(Reason::KnownDivergence);
            }
            self.args(s.args, None, depth);
        }
        if mangle::is_function_kind(kind) {
            self.signature(first, depth);
        } else if let Some(t) = ast.decls.get(first).ty()
            && matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
        {
            self.unnamed_type(t, depth);
        }
        match mangle::effective_ctx(ast, first) {
            Some(c) => self.scope(first, c, depth),
            None => self.fail(Reason::NotModelled),
        }
    }

    /// Scope `c` of `d`.
    fn scope(&mut self, d: DeclId, c: DeclId, depth: u32) {
        let ast = self.ast;
        match ast.decls.get(c).kind() {
            DeclKind::TranslationUnit => {}
            DeclKind::LinkageSpec => match ast.decls.get(c).ctx() {
                Some(up) => self.scope(d, up, depth),
                None => self.fail(Reason::NotModelled),
            },
            DeclKind::Namespace | DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                self.entity(c, depth);
            }
            k if mangle::is_function_kind(k) => {
                // A static local of a constructor or destructor: g++ names
                // the function `C4`, clang `C1`.
                if matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
                    self.fail(Reason::KnownDivergence);
                } else if !ast.is_static_local(d) {
                    self.fail(Reason::NotModelled);
                }
                self.entity(c, depth);
            }
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Closure type `d`.
    fn closure(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        self.fail(Reason::NotModelled);
        let Some(l) = ast.closure_lambda(d) else { return };
        let m = ast.exprs.lambdas.get(l).mangling;
        // `$_N` in clang; g++ numbers every closure type.
        let unnumbered = m.number == 0;
        // The member's name in front of the closure type of a default member
        // initializer of a class template.
        let member = m.context.is_none_or(|c| ast.decls.get(c).kind() == DeclKind::Field)
            && mangle::effective_ctx(ast, d).is_some_and(|c| {
                ast.decls.record(c).is_some()
                    && (ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some())
            });
        if unnumbered || member || self.apart.contains(&d) {
            self.fail(Reason::KnownDivergence);
        }
        if let Some(c) = mangle::effective_ctx(ast, d) {
            self.scope(d, c, depth);
        }
    }

    /// Whether template `t` is constrained: g++ writes no constraint into
    /// a name before 14.
    fn constrained(&mut self, t: DeclId) {
        let ast = self.ast;
        if ast.template_info(t).is_none() {
            self.fail(Reason::NotModelled);
        } else if mangle::is_constrained_template(ast, t) {
            self.constraint();
        }
    }

    fn constraint(&mut self) {
        self.fail(if self.version < 14 { Reason::KnownDivergence } else { Reason::NotModelled });
    }

    /// The types in the name of function `f`: those of the template for a
    /// specialization, whose return type is written too.
    fn signature(&mut self, f: DeclId, depth: u32) {
        let ast = self.ast;
        let template = ast.spec_info(f).map(|(_, s)| s.template);
        let written = match template {
            Some(t) => ast.template_info(t).and_then(|i| i.pattern),
            None => Some(f),
        };
        let Some(written) = written else { return self.fail(Reason::NotModelled) };
        // A member template of a class template specialization.
        if template.is_some()
            && mangle::effective_ctx(ast, f).is_some_and(|c| ast.spec_info(c).is_some())
        {
            self.fail(Reason::NotModelled);
        }
        for d in [Some(f), Some(written), ast.instantiated_from(f)].into_iter().flatten() {
            if ast.redecls_of(d).any(|r| ast.templates.trailing_requires.contains(r)) {
                self.constraint();
            }
        }
        if ast.decls.function(written).is_none_or(|x| x.spec.has_explicit_object()) {
            self.fail(Reason::NotModelled);
        }
        // The types as written, as the mangler reads them: clang spells out
        // an alias that names a dependent type, g++ its canonical type.
        let Some(p) = ast
            .decls
            .get(written)
            .ty()
            .and_then(|t| ast.types.proto_of(ast.types.desugar_top(t).ty()))
            .copied()
        else {
            return self.fail(Reason::NotModelled);
        };
        for &q in ast.types.params(&p) {
            self.ty(q, depth);
            self.scoped |= self.names_scoped_value(q, depth);
        }
        if template.is_some() {
            self.ty(p.ret(), depth);
            self.scoped |= self.names_scoped_value(p.ret(), depth);
        } else {
            self.unnamed_type(p.ret(), depth);
        }
    }

    /// A type that is not written into the name, but whose abi tags are.
    fn unnamed_type(&mut self, mut q: QualType, depth: u32) {
        while self.ast.types.is_array(q)
            && let Some(e) = self.ast.types.element(q)
        {
            q = e;
        }
        let mut inner = Form::new(self.ast, self.version, self.apart);
        inner.ty(q, depth);
        if inner.answer().is_err() {
            self.fail(Reason::NotModelled);
        }
    }

    /// The arguments `list`, those of template `of` where it is known.
    fn args(&mut self, list: ArgListId, of: Option<DeclId>, depth: u32) {
        for (i, a) in self.ast.types.args(list).iter().enumerate() {
            let expr = match a.view() {
                ArgView::Type(q) => {
                    self.ty(q, depth);
                    continue;
                }
                ArgView::Expr { expr, .. } => Some(expr),
                ArgView::Profile(p) => self.ast.types.profile_expr(p),
                _ => None,
            };
            match expr {
                Some(e) if of.is_none_or(|t| self.converted_alike(t, list, i, e)) => {
                    self.expr(e, depth);
                }
                _ => self.fail(Reason::NotModelled),
            }
        }
    }

    /// Whether g++ writes `e`, argument `i` of `list` for template `t`, as
    /// the mangler does. An expression without a scoped name is a constant,
    /// which g++ converts to the parameter's type once the other arguments
    /// make that type known: `C<T, long, 1 + 2>` is `Ll3E`. While the type is
    /// dependent the argument stays an expression, a literal too:
    /// `C<T, T, 3>` is `XLi3EE`. The mangler has the constant for a type that
    /// never depends on the arguments, else the expression, with a literal
    /// as `Li3E`.
    fn converted_alike(&self, t: DeclId, list: ArgListId, i: usize, mut e: ExprId) -> bool {
        let ast = self.ast;
        let Some(info) = ast.template_info(t) else { return false };
        let params = ast.templates.param_list(info.params).params;
        let param = ast.lists.iter::<DeclId>(params).nth(i);
        let Some(ty) = param.and_then(|p| ast.decls.get(p).ty()) else { return false };
        let ty = ast.types.canonical(ty);
        if !self.is_dependent(ty) {
            return true;
        }
        // The value of another template's parameter is converted already.
        let mut converted = false;
        loop {
            e = match ast.exprs.get(e).kind() {
                ExprKind::ParenExpr => ast.exprs.operand(e),
                ExprKind::ConstantExpr => {
                    converted = true;
                    ast.exprs.operand(e)
                }
                ExprKind::SubstNonTypeTemplateParmExpr => {
                    converted = true;
                    ast.exprs.subst_replacement(e)
                }
                _ => break,
            };
        }
        if self.is_scoped_value(e) {
            return true;
        }
        let literal = matches!(
            ast.exprs.get(e).kind(),
            ExprKind::IntegerLiteral | ExprKind::CXXBoolLiteralExpr
        );
        // `template <class T, T V>`: the argument for `T`.
        let TypeView::CanonTemplateTypeParm { index, pack: false, .. } =
            ast.types.canonical_view(ty)
        else {
            return false;
        };
        let Some(ArgView::Type(known)) = ast.types.args(list).get(index as usize).map(|a| a.view())
        else {
            return false;
        };
        let known = ast.types.canonical(known).without_quals();
        if self.is_dependent(known) {
            // An alias template passes the converted argument on.
            let alias = ast.decls.get(t).kind() == DeclKind::TypeAliasTemplate;
            !literal && !converted && !alias
        } else {
            literal && ast.types.same_type(known, ast.exprs.get(e).ty())
        }
    }

    fn is_dependent(&self, q: QualType) -> bool {
        self.ast
            .types
            .flags(q.ty())
            .intersects(TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT)
    }

    fn ty(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        let dependent = self.is_dependent(q);
        let view = if dependent { ast.types.view(q.ty()) } else { ast.types.canonical_view(q) };
        match view {
            TypeView::Builtin(b) => {
                if !plain_builtin(b) {
                    self.fail(Reason::NotModelled);
                }
            }
            TypeView::Pointer(t) | TypeView::LValueRef(t) | TypeView::RValueRef(t) => {
                self.ty(t, depth);
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.entity(d, depth),
            TypeView::TemplateTypeParm(p) => {
                if ast.template_parm(p).is_none_or(|x| x.pack) {
                    self.fail(Reason::NotModelled);
                }
            }
            TypeView::CanonTemplateTypeParm { pack: false, .. } => {}
            _ if dependent => self.dependent(q, depth),
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Dependent type `q` as written: a specialization of a class template
    /// of a namespace, a member of one, or the type of a scoped name.
    fn dependent(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        self.specialized = true;
        match ast.types.view(q.ty()) {
            TypeView::Elaborated { named: t, .. }
            | TypeView::Paren(t)
            | TypeView::SubstTemplateTypeParm { replacement: t, pack_index: None, .. } => {
                self.ty(t, depth);
            }
            TypeView::TemplateSpecialization { name, args, alias, .. } => {
                let name = ast.types.canonical_template_name(name);
                let TemplateName::Template(t) = ast.types.template_name_view(name) else {
                    return self.fail(Reason::NotModelled);
                };
                let in_namespace = mangle::effective_ctx(ast, t).is_some_and(|c| {
                    ast.decls.record(c).is_none()
                        && !mangle::is_function_kind(ast.decls.get(c).kind())
                });
                if !in_namespace || self.has_pack(t) {
                    return self.fail(Reason::NotModelled);
                }
                self.specializations.push(ast.types.canonical(q));
                self.args(args, Some(t), depth);
                if alias {
                    if !self.forwards(t) {
                        self.fail(Reason::NotModelled);
                    }
                    return self.ty(ast.types.desugar_once(q), depth);
                }
                self.entity(t, depth);
                // The default arguments, which are written too.
                let written = ast.types.args(args).len();
                if let TypeView::TemplateSpecialization { args: all, .. } =
                    ast.types.canonical_view(q)
                {
                    for a in ast.types.args(all).iter().skip(written) {
                        match a.view() {
                            ArgView::Type(t) => self.ty(t, depth),
                            _ => self.fail(Reason::NotModelled),
                        }
                    }
                }
            }
            TypeView::DependentName { keyword, nns, name } => {
                if !matches!(keyword, TagKeyword::Typename | TagKeyword::None) {
                    self.fail(Reason::NotModelled);
                }
                self.members.push((ast.types.canonical_nns(nns), name));
                self.qualifier(nns, depth);
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.specializations.push(ast.types.canonical(q));
                self.qualifier(nns, depth);
                self.args(args, None, depth);
            }
            TypeView::Decltype { expr, .. } => {
                // `decltype(X<T>::value)`, `decltype(X<T>::f())`.
                match ast.exprs.get(expr).kind() {
                    ExprKind::DependentScopeDeclRefExpr | ExprKind::CallExpr => {
                        self.expr(expr, depth);
                    }
                    _ => self.fail(Reason::NotModelled),
                }
            }
            _ => self.fail(Reason::NotModelled),
        }
    }

    fn has_pack(&self, t: DeclId) -> bool {
        let ast = self.ast;
        ast.template_info(t).is_none_or(|i| {
            ast.lists
                .iter::<DeclId>(ast.templates.param_list(i.params).params)
                .any(|p| ast.template_parm(p).is_none_or(|x| x.pack))
        })
    }

    /// Whether alias template `t` names a specialization over each of its
    /// parameters or a member of one (`std::enable_if_t`). g++ writes the
    /// type an alias stands for, as clang does, unless a parameter is not
    /// used.
    fn forwards(&self, t: DeclId) -> bool {
        let ast = self.ast;
        let Some(info) = ast.template_info(t) else { return false };
        let Some(named) = info.pattern.and_then(|p| ast.decls.get(p).ty()) else { return false };
        let mut view = ast.types.view(ast.types.desugar_top(named).ty());
        if let TypeView::DependentName { nns, .. } = view {
            let Nns::Type { ty, .. } = ast.types.nns_view(nns) else { return false };
            view = ast.types.view(ast.types.desugar_top(ty).ty());
        }
        let TypeView::TemplateSpecialization { args, alias: false, .. } = view else {
            return false;
        };
        let of = |a: &kiln_ast::types::TemplateArg| match a.view() {
            ArgView::Type(q) => match ast.types.canonical_view(q) {
                TypeView::CanonTemplateTypeParm { index, .. } => Some(index),
                _ => None,
            },
            ArgView::Expr { expr, .. } => (ast.exprs.get(expr).kind() == ExprKind::DeclRefExpr)
                .then(|| ast.template_parm(ast.exprs.decl(expr)))
                .flatten()
                .map(|p| u32::from(p.index)),
            _ => None,
        };
        let used: Vec<_> = ast.types.args(args).iter().filter_map(of).collect();
        let params = ast.templates.param_list(info.params).params;
        ast.lists.iter::<DeclId>(params).zip(0u32..).all(|(_, i)| used.contains(&i))
    }

    /// The qualifier of a dependent name.
    fn qualifier(&mut self, n: NnsId, depth: u32) {
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => {
                if self.is_allocator_of_first(ty) {
                    self.fail(Reason::NotModelled);
                }
                self.ty(ty, depth);
            }
            Nns::Identifier { prefix: Some(p), name } => {
                self.qualifiers.push((self.ast.types.canonical_nns(p), name));
                self.qualifier(p, depth);
            }
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Whether `ty` is `std::allocator<P>`, `P` the first parameter of its
    /// template. As a qualifier that can be the class template itself for
    /// g++, which it writes `Sa` without arguments: by the place in the
    /// declaration, the version, and what else the unit declares. The other
    /// standard abbreviations stand for whole types, or keep the arguments.
    fn is_allocator_of_first(&self, ty: QualType) -> bool {
        let ast = self.ast;
        let TypeView::TemplateSpecialization { name, args, .. } =
            ast.types.canonical_view(ast.types.canonical(ty))
        else {
            return false;
        };
        let TemplateName::Template(t) =
            ast.types.template_name_view(ast.types.canonical_template_name(name))
        else {
            return false;
        };
        let first = ast.types.args(args).first().is_some_and(|a| match a.view() {
            ArgView::Type(q) => {
                let q = ast.types.canonical(q);
                q.without_quals() == q
                    && matches!(
                        ast.types.canonical_view(q),
                        TypeView::CanonTemplateTypeParm { index: 0, .. }
                    )
            }
            _ => false,
        });
        first && mangle::is_std_allocator(ast, t)
    }

    /// Expression `e` of a dependent type: a member named through a
    /// dependent type (`X<T>::value`), a call of one without arguments, and
    /// `!`, `&&`, `||`, `+` and `==` over these and `int` and `bool`
    /// literals.
    fn expr(&mut self, e: ExprId, depth: u32) {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return self.fail(Reason::NotModelled) };
        let n = ast.exprs.get(e);
        match n.kind() {
            ExprKind::ParenExpr | ExprKind::ConstantExpr => {
                self.parens |= n.kind() == ExprKind::ParenExpr;
                self.expr(ast.exprs.operand(e), depth);
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                self.expr(ast.exprs.subst_replacement(e), depth);
            }
            ExprKind::DependentScopeDeclRefExpr => {
                let plain = ast.dependent_scope_ref_name(e).as_ident().is_some()
                    && !ast.templates.expr_targs.contains(e);
                match NnsId::try_new(n.a()) {
                    Some(nns) if plain => {
                        self.named = true;
                        self.qualifier(nns, depth);
                    }
                    _ => self.fail(Reason::NotModelled),
                }
            }
            ExprKind::CallExpr
                if ast.lists.iter::<ExprId>(ast.exprs.call_args(e)).next().is_none()
                    && ast.exprs.get(ast.exprs.callee(e)).kind()
                        == ExprKind::DependentScopeDeclRefExpr =>
            {
                self.expr(ast.exprs.callee(e), depth);
            }
            ExprKind::UnaryOperator if ast.exprs.unary_op(e) == UnaryOp::LNot => {
                self.expr(ast.exprs.operand(e), depth);
            }
            ExprKind::BinaryOperator
                if matches!(
                    ast.exprs.binary_op(e),
                    BinaryOp::LAnd | BinaryOp::LOr | BinaryOp::Add | BinaryOp::EQ
                ) =>
            {
                let [l, r] = ast.exprs.operands(e);
                self.expr(l, depth);
                self.expr(r, depth);
            }
            ExprKind::CXXBoolLiteralExpr => {}
            ExprKind::IntegerLiteral
                if matches!(
                    ast.types.canonical_view(n.ty()),
                    TypeView::Builtin(BuiltinType::Int)
                ) => {}
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Whether dependent type `q` holds an expression that names a member
    /// of a dependent type: g++ writes the type after `sr`, clang the
    /// qualifier as spelled.
    fn names_scoped_value(&self, q: QualType, depth: u32) -> bool {
        let ast = self.ast;
        let Some(depth) = depth.checked_sub(1) else { return false };
        match ast.types.view(q.ty()) {
            TypeView::DependentName { nns, .. } => self.scope_names_value(nns, depth),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.scope_names_value(nns, depth) || self.args_name_value(args, depth)
            }
            TypeView::TemplateSpecialization { args, .. } => self.args_name_value(args, depth),
            TypeView::Elaborated { named: t, .. }
            | TypeView::Paren(t)
            | TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t) => self.names_scoped_value(t, depth),
            _ => false,
        }
    }

    fn scope_names_value(&self, n: NnsId, depth: u32) -> bool {
        match self.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => self.names_scoped_value(ty, depth),
            _ => false,
        }
    }

    fn args_name_value(&self, list: ArgListId, depth: u32) -> bool {
        self.ast.types.args(list).iter().any(|a| match a.view() {
            ArgView::Type(t) => self.names_scoped_value(t, depth),
            ArgView::Expr { expr, .. } => self.is_scoped_value(expr),
            ArgView::Profile(p) => {
                self.ast.types.profile_expr(p).is_some_and(|e| self.is_scoped_value(e))
            }
            _ => false,
        })
    }

    fn is_scoped_value(&self, e: ExprId) -> bool {
        let ast = self.ast;
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            if ast.exprs.get(x).kind() == ExprKind::DependentScopeDeclRefExpr {
                return true;
            }
            ast.exprs.children_into(x, &ast.lists, &mut stack);
        }
        false
    }
}

/// The fundamental types both families have a letter for.
fn plain_builtin(b: BuiltinType) -> bool {
    use BuiltinType as B;
    matches!(
        b,
        B::Void
            | B::Bool
            | B::Char
            | B::SChar
            | B::UChar
            | B::WChar
            | B::Char8
            | B::Char16
            | B::Char32
            | B::Short
            | B::UShort
            | B::Int
            | B::UInt
            | B::Long
            | B::ULong
            | B::LongLong
            | B::ULongLong
            | B::Int128
            | B::UInt128
            | B::Float
            | B::Double
            | B::LongDouble
            | B::NullPtr
    )
}
