//! Which declarations `g++` names as kiln's mangler does.
//!
//! The mangler is clang's, with a mode that writes some forms as g++ does
//! ([`mangle::AnonIds::with_gnu_qualifiers`],
//! [`mangle::AnonIds::with_gnu_names`]). g++ is answered for the forms a
//! differential test proves equal for g++ 13, 14 and 16:
//!
//! - functions, variables, structors and the static locals of functions,
//!   declared in named namespaces and classes, with fundamental, class and
//!   enumeration types, pointers and references in their signatures and
//!   specializations over such types;
//! - signatures that name a member of a dependent class template
//!   specialization in an expression ([`Form::expr`]);
//! - the forms g++ writes otherwise ([`Mark::Own`]): closure types clang
//!   does not number, those of a structor or an initializer, the static
//!   locals of a structor, specializations of `static` templates and, before
//!   g++ 14, constrained templates.
//!
//! Some more forms are answered beside one of the last two groups only
//! ([`Mark::Beside`], [`Mark::Specialized`]). Forms known to differ answer
//! [`Reason::KnownDivergence`], any other [`Reason::NotModelled`].

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, TagKind};
use kiln_ast::expr::{BinaryOp, CastKind, ExprKind, UnaryOp};
use kiln_ast::ids::{ArgListId, DeclId, ExprId, NnsId, QualType};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{
    ArgView, BuiltinType, ExcSpec, FuncInfo, FuncProto, Nns, PrintOptions, TagKeyword, TemplateArg,
    TemplateName, TypeFlags, TypeView, print_type,
};
use kiln_source::symbol::Symbol;

use super::Reason;
use crate::layout::props;
use crate::mangle::{self, AnonIds};

/// How deep a type is followed.
const DEPTH: u32 = 32;

/// Whether g++ `version` names `d` as the mangler does with table `anon`,
/// which holds the closure types g++ is known to number.
pub(super) fn agrees(ast: &Ast, version: u32, anon: &AnonIds, d: DeclId) -> Result<(), Reason> {
    agrees_with(Form::new(ast, version, anon), d)
}

/// The underlying function of a thunk or variable of a reference temporary.
pub(super) fn agrees_plain(
    ast: &Ast,
    version: u32,
    anon: &AnonIds,
    d: DeclId,
) -> Result<(), Reason> {
    agrees_with(Form::plain(ast, version, anon), d)
}

fn agrees_with(mut form: Form<'_>, d: DeclId) -> Result<(), Reason> {
    let ast = form.ast;
    let local = ast.is_static_local(d);
    if !ast.modules.units.is_empty() || (local && ast.lang_c) {
        return Err(Reason::NotModelled);
    }
    if mangle::asm_label_bytes(ast, d).is_some()
        || (!local && mangle::is_unmangled(ast, d) && !mangle::is_regcall_fn(ast, d))
    {
        return Ok(());
    }
    form.entity(d, DEPTH);
    // Entities other units cannot name: g++ 16 marks those of an unnamed
    // namespace. A static local is named after its function.
    let named_after = mangle::enclosing_function(ast, d).filter(|_| local).unwrap_or(d);
    if mangle::is_internal_symbol(ast, named_after) {
        form.mark(Mark::Beside);
    }
    form.answer()
}

/// Whether g++ derives the names of the guard and the TLS functions of
/// variable `d` from the name kiln does. It mangles a variable with C
/// language linkage for them, its namespace included; clang and kiln write
/// the plain name. The caller refuses an asm label and abi tags.
pub(super) fn derives(ast: &Ast, version: u32, anon: &AnonIds, d: DeclId) -> Result<(), Reason> {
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
    agrees(ast, version, anon, d)
}

/// What the walk found in a name.
#[derive(Clone, Copy)]
enum Mark {
    /// A form g++ writes otherwise than clang and the mangler writes as g++
    /// does.
    Own,
    /// A form that is answered beside one of those only.
    Beside,
    /// A type of the signature names a member of a dependent type in an
    /// expression, whether the form is answered or not.
    Scoped,
    /// The same, in a form that is answered.
    Named,
    /// A form that is answered beside a scoped name or an own form only: a
    /// dependent specialization or a member of one, a member template of a
    /// specialization, a value, a pack, a function type.
    Specialized,
}

/// Whether g++ names the tables and the type descriptor of class `d` as
/// kiln does.
pub(super) fn agrees_class(
    ast: &Ast,
    version: u32,
    anon: &AnonIds,
    d: DeclId,
) -> Result<(), Reason> {
    if !ast.modules.units.is_empty() {
        return Err(Reason::NotModelled);
    }
    let mut form = Form::plain(ast, version, anon);
    form.entity(d, DEPTH);
    if mangle::class_is_internal(ast, d) {
        form.fail(Reason::NotModelled);
    }
    form.answer()
}

/// Whether g++ names the type descriptor of type `q` as kiln does.
pub(super) fn agrees_type(
    ast: &Ast,
    version: u32,
    anon: &AnonIds,
    q: QualType,
) -> Result<(), Reason> {
    if !ast.modules.units.is_empty() || !mangle::type_externally_visible(ast, q) {
        return Err(Reason::NotModelled);
    }
    let mut form = Form::plain(ast, version, anon);
    form.ty(q, DEPTH);
    form.answer()
}

/// Whether g++ names a template parameter object of class type `ty` as
/// kiln does: a class without bases whose members are integers,
/// enumerators and such classes. g++ writes the value of a bit-field with a
/// type of its width (`La1E` for `int a : 3`).
pub(super) fn agrees_object(
    ast: &Ast,
    version: u32,
    anon: &AnonIds,
    ty: QualType,
) -> Result<(), Reason> {
    let mut left = DEPTH;
    let mut stack = vec![ty];
    while let Some(q) = stack.pop() {
        left = left.checked_sub(1).ok_or(Reason::NotModelled)?;
        match ast.types.canonical_view(q) {
            TypeView::Builtin(b) if b.is_integral() && plain_builtin(b) => {}
            TypeView::Enum(d) => agrees_class(ast, version, anon, d)?,
            TypeView::Record(d) => {
                agrees_class(ast, version, anon, d)?;
                let def = ast.definition(d).ok_or(Reason::NotModelled)?;
                let is_union = ast.decls.record(def).is_none_or(|r| r.tag == TagKind::Union);
                if is_union || ast.decls.bases(def, &ast.lists).next().is_some() {
                    return Err(Reason::NotModelled);
                }
                for m in ast.decls.members(def) {
                    if ast.decls.get(m).kind() == DeclKind::Field {
                        let f = ast.decls.field(m).ok_or(Reason::NotModelled)?;
                        if f.bit_width.is_some() {
                            return Err(Reason::KnownDivergence);
                        }
                        // g++ leaves out an empty one before 16.
                        if props::attrs(ast, m).any(|a| a.kind == AttrKind::NO_UNIQUE_ADDRESS) {
                            return Err(Reason::NotModelled);
                        }
                        stack.push(ast.decls.get(m).ty().ok_or(Reason::NotModelled)?);
                    }
                }
            }
            _ => return Err(Reason::NotModelled),
        }
    }
    Ok(())
}

/// Whether `d` is the default constructor of a class that declares other
/// constructors and inherits one a call without arguments can use
/// (`struct D : B { using B::B; D(D&&) = default; };`). clang and g++ from
/// 14 on declare one implicitly (`_ZN1DC1Ev`), g++ 13 uses the inherited
/// constructor (`_ZN1DCI11BEv`).
fn is_inherited_default(ast: &Ast, d: DeclId) -> bool {
    let n = ast.decls.get(d);
    n.kind() == DeclKind::CXXConstructor
        && n.has(DeclFlags::IMPLICIT)
        && ast.decls.inheriting_ctor_shadow(d).is_none()
        && n.ty().and_then(|t| ast.types.proto(t)).is_some_and(|p| p.num_params() == 0)
        && n.ctx().and_then(|c| ast.decls.record(ast.definition(c)?)).is_some_and(|r| {
            r.defn.contains(DefinitionBits::HAS_INHERITED_CTOR)
                && r.defn.contains(DefinitionBits::USER_DECLARED_CTOR)
        })
}

/// The walk of a declaration's name.
struct Form<'a> {
    ast: &'a Ast,
    version: u32,
    anon: &'a AnonIds,
    verdict: Option<Reason>,
    /// The tables, thunks, temporaries and parameter objects are proven
    /// only for the forms common to both manglers.
    plain: bool,
    /// What the name holds ([`Mark`]).
    marks: [bool; 5],
    /// The members of dependent types that qualify a name (`X<T>::Y::`), and
    /// those that are types of the signature: one that is both is one
    /// substitution for g++, two for the mangler.
    qualifiers: Vec<(NnsId, Symbol)>,
    members: Vec<(NnsId, Symbol)>,
    /// The dependent specializations, canonical
    /// ([`Self::parted_by_parens`]).
    specializations: Vec<QualType>,
}

impl<'a> Form<'a> {
    fn new(ast: &'a Ast, version: u32, anon: &'a AnonIds) -> Self {
        Form {
            ast,
            version,
            anon,
            verdict: None,
            plain: false,
            marks: [false; 5],
            qualifiers: Vec::new(),
            members: Vec::new(),
            specializations: Vec::new(),
        }
    }

    fn plain(ast: &'a Ast, version: u32, anon: &'a AnonIds) -> Self {
        Self { plain: true, ..Self::new(ast, version, anon) }
    }

    /// The answer once the name is walked.
    fn answer(mut self) -> Result<(), Reason> {
        // An internal class or a local scope may already have given
        // NotModelled. A known difference in the name takes precedence.
        if self.plain && self.has(Mark::Own) {
            return Err(Reason::KnownDivergence);
        }
        if (self.plain && self.has(Mark::Named))
            || (self.has(Mark::Beside) && !self.has(Mark::Own))
            || (self.has(Mark::Specialized) && !self.has(Mark::Named) && !self.has(Mark::Own))
            || self.qualifiers.iter().any(|q| self.members.contains(q))
            || self.parted_by_parens()
            || (self.has(Mark::Named) && self.grouped_differently())
        {
            self.fail(Reason::NotModelled);
        }
        match self.verdict {
            None => Ok(()),
            Some(_) if self.has(Mark::Scoped) => Err(Reason::KnownDivergence),
            Some(r) => Err(r),
        }
    }

    /// With a scoped name, also refuse arguments where parentheses change
    /// the grouping (`a && b || c`, `a && (b || c)`). Their manglings keep
    /// the grouping, so comparing mangled arguments alone misses this case.
    fn grouped_differently(&self) -> bool {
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

    /// Whether two specializations differ in parentheses only
    /// (`I<X<T>::n>`, `I<(X<T>::n)>`): one type, so one substitution, for
    /// g++, two for the mangler. Neither a mangled argument nor this
    /// comparison knows the parentheses or a parameter's name.
    fn parted_by_parens(&self) -> bool {
        let types = &self.ast.types;
        // What is specialized, and its arguments.
        let parts = |q| match types.canonical_view(q) {
            TypeView::TemplateSpecialization { name, args, .. } => {
                Some((Some(types.canonical_template_name(name)), None, args))
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. } => {
                Some((None, Some((types.canonical_nns(nns), name)), args))
            }
            _ => None,
        };
        let mut anon = AnonIds::default();
        let mut mangled = |args| mangle::mangle_template_args(self.ast, &mut anon, args);
        let mut seen: Vec<QualType> = Vec::new();
        for &named in &self.specializations {
            let named = self.specialization_named(named);
            if seen.iter().any(|&other| types.same_type(other, named)) {
                continue;
            }
            if let Some((template, member, args)) = parts(named)
                && seen.iter().filter_map(|&other| parts(other)).any(|other| {
                    (other.0, other.1) == (template, member) && mangled(other.2) == mangled(args)
                })
            {
                return true;
            }
            seen.push(named);
        }
        false
    }

    /// The specialization that `q` is or is a member type of, without
    /// qualifiers.
    fn specialization_named(&self, q: QualType) -> QualType {
        let types = &self.ast.types;
        let mut q = types.canonical(q).without_quals();
        while let TypeView::DependentName { nns, .. } = types.canonical_view(q)
            && let Nns::Type { ty, .. } = types.nns_view(nns)
        {
            q = types.canonical(ty).without_quals();
        }
        q
    }

    /// Records that the name is not known to agree; that it is known to
    /// differ says more.
    fn fail(&mut self, r: Reason) {
        if self.verdict != Some(Reason::KnownDivergence) {
            self.verdict = Some(r);
        }
    }

    fn mark(&mut self, m: Mark) {
        self.marks[m as usize] = true;
    }

    fn has(&self, m: Mark) -> bool {
        self.marks[m as usize]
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
            // The function a generic lambda converts to is not answered.
            DeclNameView::Identifier(_) => {
                mangle::is_closure_invoker(ast, first)
                    || ast.decls.get(first).ctx().is_none_or(|c| ast.closure_lambda(c).is_none())
            }
            DeclNameView::Destructor(_) => true,
            DeclNameView::Operator(_) => kind.is_function(),
            DeclNameView::Constructor(_) => ast.decls.inherited_ctor(first).is_none(),
            // The conversion of a lambda without captures: its function type
            // is that of the call operator.
            DeclNameView::Conversion(_) => self.converts_closure(first, depth),
            _ => false,
        };
        // An unnamed namespace, whose members g++ 16 marks.
        let unnamed = kind == DeclKind::Namespace
            && self.version < 16
            && matches!(ast.names.view(ast.decls.get(first).name()), DeclNameView::Empty);
        if unnamed {
            self.mark(Mark::Beside);
        }
        if self.marked_unnamed(first) {
            self.fail(Reason::NotModelled);
        }
        let named = named || unnamed;
        if !named || mangle::abi_tags(ast, first).is_some() {
            self.fail(Reason::NotModelled);
        }
        if self.version == 13 && is_inherited_default(ast, first) {
            self.fail(Reason::KnownDivergence);
        }
        if let Some((_, s)) = ast.spec_info(first) {
            self.constrained(s.template);
            if mangle::template_pattern_is_internal(ast, s.template) {
                self.internal_template(first, s.template);
            }
            self.args_of(s.template, s.args, depth);
        }
        if kind == DeclKind::CXXConversion {
            // Written into the name: [`Self::converts_closure`].
        } else if mangle::is_function_kind(kind) {
            self.signature(first, depth);
        } else if let Some(t) = ast.decls.get(first).ty()
            && matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
        {
            self.unnamed_type(t, depth);
        }
        match self.scope_of(first) {
            Some(c) => self.scope(first, c, depth),
            None => self.fail(Reason::NotModelled),
        }
    }

    /// Whether `d` or its template is `static`, or `d` a constant, in an
    /// unnamed namespace: g++ marks it with `L` there too, clang does not.
    fn marked_unnamed(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let marked = match ast.spec_info(d) {
            Some((_, s)) => mangle::template_pattern_is_internal(ast, s.template),
            None => ast.internal_by_storage(d),
        };
        marked && mangle::in_anon_ns(ast, d)
    }

    /// The scope that names `d`: a constrained friend's is the class for
    /// clang and its namespace for g++ before 14.
    fn scope_of(&self, d: DeclId) -> Option<DeclId> {
        if self.version < 14 && mangle::constrained_friend_class(self.ast, d).is_some() {
            return self.ast.decls.get(d).ctx();
        }
        mangle::effective_ctx(self.ast, d)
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
                // A local entity of a constructor or destructor: g++ names
                // the function `C4`, clang `C1`.
                if matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
                    self.mark(Mark::Own);
                }
                if !ast.is_static_local(d) && ast.closure_lambda(d).is_none() {
                    self.fail(Reason::NotModelled);
                }
                self.entity(c, depth);
            }
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// The specialization `d` of a `static` template `t` of a namespace.
    /// clang marks it with `L`, g++ behind the name of a namespace only, and
    /// not an explicit specialization.
    fn internal_template(&mut self, d: DeclId, t: DeclId) {
        let ast = self.ast;
        self.mark(Mark::Own);
        let mut c = mangle::effective_ctx(ast, t);
        while let Some(x) = c
            && ast.decls.get(x).kind() == DeclKind::LinkageSpec
        {
            c = ast.decls.get(x).ctx();
        }
        let unscoped = c.is_some_and(|c| ast.decls.get(c).kind() == DeclKind::TranslationUnit);
        let explicit =
            ast.spec_info(d).is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
        if (explicit && !unscoped) || ast.has_internal_linkage_attr(ast.first(t)) {
            self.fail(Reason::KnownDivergence);
        }
    }

    /// Closure type `d`.
    fn closure(&mut self, d: DeclId, depth: u32) {
        let ast = self.ast;
        let Some(l) = ast.closure_lambda(d) else { return };
        let data = ast.exprs.lambdas.get(l);
        // `$_N` in clang; g++ numbers every closure type.
        let unnumbered = data.mangling.number == 0;
        let Some(place) = self.anon.gnu_closure(ast, d) else {
            // The member's name in front of the closure type of a default
            // member initializer of a class template.
            let member =
                data.mangling.context.is_none_or(|c| ast.decls.get(c).kind() == DeclKind::Field)
                    && mangle::effective_ctx(ast, d).is_some_and(|c| {
                        ast.decls.record(c).is_some()
                            && (ast.spec_info(c).is_some() || ast.instantiated_from(c).is_some())
                    });
            let apart = self.anon.is_counted_apart(ast, d);
            return self.fail(if unnumbered || apart || member || self.structor_around(d) {
                Reason::KnownDivergence
            } else {
                Reason::NotModelled
            });
        };
        if unnumbered || place.owner.is_some() {
            self.mark(Mark::Own);
        } else {
            self.mark(Mark::Beside);
        }
        match data.call_op {
            Some(op) => self.closure_signature(op, depth),
            None => self.fail(Reason::NotModelled),
        }
        if let Some(o) = place.owner {
            self.initialized(o, depth);
        } else if let Some(c) = mangle::effective_ctx(ast, d) {
            self.scope(d, c, depth);
        }
    }

    /// Whether a constructor or destructor is around `d`.
    fn structor_around(&self, d: DeclId) -> bool {
        let up = |&c: &DeclId| mangle::effective_ctx(self.ast, c);
        std::iter::successors(Some(d), up).any(|c| {
            matches!(
                self.ast.decls.get(c).kind(),
                DeclKind::CXXConstructor | DeclKind::CXXDestructor
            )
        })
    }

    /// The variable or data member `o` whose initializer holds a closure
    /// type, which the name of that type starts with.
    fn initialized(&mut self, o: DeclId, depth: u32) {
        let ast = self.ast;
        let named = matches!(ast.names.view(ast.decls.get(o).name()), DeclNameView::Identifier(_));
        if !named || mangle::abi_tags(ast, o).is_some() {
            self.fail(Reason::NotModelled);
        }
        if self.marked_unnamed(ast.first(o)) {
            self.fail(Reason::NotModelled);
        }
        if ast.decls.get(o).kind() != DeclKind::Field {
            if let Some((_, s)) = ast.spec_info(o) {
                if mangle::template_pattern_is_internal(ast, s.template)
                    && s.kind == SpecKind::ExplicitSpecialization
                {
                    self.fail(Reason::KnownDivergence);
                }
                self.constrained(s.template);
                self.args_of(s.template, s.args, depth);
            }
            // The type is that of the lambda itself, or may have abi tags.
            let own = |t: QualType| match ast.types.canonical_view(t) {
                TypeView::Record(r) => ast.closure_owner(r).is_some_and(|x| ast.first(x) == o),
                _ => false,
            };
            match ast.decls.get(o).ty() {
                Some(t) if own(t) => {}
                Some(t) => self.unnamed_type(t, depth),
                None => self.fail(Reason::NotModelled),
            }
        }
        match mangle::effective_ctx(ast, o) {
            Some(c) => self.scope(o, c, depth),
            None => self.fail(Reason::NotModelled),
        }
    }

    /// The parameters of call operator `op`, which the name of its closure
    /// type holds.
    fn closure_signature(&mut self, op: DeclId, depth: u32) {
        let ast = self.ast;
        let proto =
            ast.decls.get(op).ty().and_then(|t| ast.types.proto(ast.types.canonical(t))).copied();
        let explicit = ast.decls.function(op).is_none_or(|x| x.spec.has_explicit_object());
        let Some(p) = proto.filter(|_| !explicit) else { return self.fail(Reason::NotModelled) };
        if let Some(t) = ast.described_template(op) {
            self.constrained(t);
        } else if mangle::has_trailing_requires(ast, op) {
            self.constraint();
        }
        for &q in ast.types.params(&p) {
            self.ty(q, depth);
        }
    }

    /// Whether `d` is the conversion function of a closure type that is not
    /// generic, to a pointer to function over types that are answered.
    fn converts_closure(&mut self, d: DeclId, depth: u32) -> bool {
        let ast = self.ast;
        let lambda = ast.decls.get(d).ctx().and_then(|r| ast.closure_lambda(r));
        let op = lambda.and_then(|l| ast.exprs.lambdas.get(l).call_op);
        let Some(op) = op.filter(|&o| ast.described_template(o).is_none()) else { return false };
        let Some(p) = ast.decls.get(op).ty().and_then(|t| ast.types.proto(ast.types.canonical(t)))
        else {
            return false;
        };
        self.ty(p.ret(), depth);
        true
    }

    /// Whether template `t` is constrained.
    fn constrained(&mut self, t: DeclId) {
        let ast = self.ast;
        if ast.template_info(t).is_none() {
            self.fail(Reason::NotModelled);
        } else if mangle::is_constrained_template(ast, t) {
            self.constraint();
        }
    }

    /// A constraint of the name: g++ writes none before 14, later versions
    /// write some otherwise than clang.
    fn constraint(&mut self) {
        if self.version < 14 {
            self.mark(Mark::Own);
        } else {
            self.fail(Reason::NotModelled);
        }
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
            self.mark(Mark::Specialized);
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
            if self.names_scoped_value(q, depth) {
                self.mark(Mark::Scoped);
            }
        }
        if template.is_some() {
            if ast.types.flags(p.ret().ty()).intersects(TypeFlags::UNDEDUCED) {
                let real =
                    ast.decls.get(f).ty().and_then(|t| ast.types.proto(ast.types.canonical(t)));
                match real {
                    Some(real) => self.unnamed_type(real.ret(), depth),
                    None => self.fail(Reason::NotModelled),
                }
            }
            self.ty(p.ret(), depth);
            if self.names_scoped_value(p.ret(), depth) {
                self.mark(Mark::Scoped);
            }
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
        let mut inner = Form::new(self.ast, self.version, self.anon);
        inner.plain = self.plain;
        inner.ty(q, depth);
        if !self.plain {
            inner.mark(Mark::Own);
        }
        if inner.answer().is_err() {
            self.fail(Reason::NotModelled);
        }
    }

    /// The arguments `list` of template `t`.
    fn args_of(&mut self, t: DeclId, list: ArgListId, depth: u32) {
        let ast = self.ast;
        let params: Vec<DeclId> = ast.template_info(t).map_or_else(Vec::new, |i| {
            ast.lists.iter(ast.templates.param_list(i.params).params).collect()
        });
        let function = ast.decls.get(t).kind() == DeclKind::FunctionTemplate;
        for (i, a) in ast.types.args(list).iter().enumerate() {
            // clang writes the declaration of a parameter of a function
            // template whose type is dependent or deduced, as g++ 16 does.
            let typed = params.get(i).or(params.last()).is_some_and(|&p| {
                !function
                    || self.version < 14
                    || ast.decls.get(p).ty().is_none_or(|q| {
                        !ast.types.flags(q.ty()).intersects(
                            TypeFlags::DEPENDENT
                                | TypeFlags::INSTANTIATION_DEPENDENT
                                | TypeFlags::UNDEDUCED,
                        )
                    })
            });
            match a.view() {
                ArgView::Value { ty, .. } if typed => self.value(ty, depth),
                ArgView::Pack(l) if typed => {
                    self.mark(Mark::Specialized);
                    for x in ast.types.args(l) {
                        match x.view() {
                            ArgView::Type(q) => self.ty(q, depth),
                            ArgView::Value { ty, .. } => self.value(ty, depth),
                            _ => self.fail(Reason::NotModelled),
                        }
                    }
                }
                ArgView::Type(q) => self.ty(q, depth),
                _ => self.fail(Reason::NotModelled),
            }
        }
    }

    /// A value of type `q` as an argument: an integer or an enumerator.
    fn value(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        self.mark(Mark::Specialized);
        match ast.types.canonical_view(q) {
            TypeView::Builtin(b)
                if plain_builtin(b)
                    && !matches!(
                        b,
                        BuiltinType::Void
                            | BuiltinType::NullPtr
                            | BuiltinType::Float
                            | BuiltinType::Double
                            | BuiltinType::LongDouble
                    ) => {}
            TypeView::Enum(d) => self.entity(d, depth),
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// A function type without qualifiers, attributes or an exception
    /// specification.
    fn function_type(&mut self, p: &FuncProto, depth: u32) {
        let ast = self.ast;
        self.mark(Mark::Specialized);
        if p.info().with_trailing_return(false) != FuncInfo::new()
            || !matches!(ast.types.exc_spec(p), ExcSpec::None)
        {
            self.fail(Reason::NotModelled);
        }
        self.ty(p.ret(), depth);
        for &q in ast.types.params(p) {
            self.ty(q, depth);
        }
        // A scoped name in a function type is not looked into.
        if std::iter::once(&p.ret())
            .chain(ast.types.params(p))
            .any(|&q| self.names_scoped_value(q, depth))
        {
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
                ArgView::Value { ty, .. } => {
                    self.value(ty, depth);
                    continue;
                }
                _ => self.argument_expr(a),
            };
            match expr {
                Some(e) if of.is_none_or(|t| self.converted_alike(t, list, i, e)) => {
                    self.expr(e, depth);
                }
                _ => self.fail(Reason::NotModelled),
            }
        }
    }

    /// The expression that dependent argument `a` is.
    fn argument_expr(&self, a: &TemplateArg) -> Option<ExprId> {
        match a.view() {
            ArgView::Expr { expr, .. } => Some(expr),
            ArgView::Profile(p) => self.ast.types.profile_expr(p),
            _ => None,
        }
    }

    /// Whether g++ writes `e`, argument `i` of `list` for template `t`, as
    /// the mangler does. An expression without a scoped name is a constant,
    /// which g++ converts to the parameter's type once the other arguments
    /// make that type known: `C<T, long, 1 + 2>` is `Ll3E`; not so a template
    /// parameter, whose value is not known. While the type is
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
        // `template <class T, T V>`: the argument for `T`.
        let known = match ast.types.canonical_view(ty) {
            TypeView::CanonTemplateTypeParm { index, pack: false, .. } => {
                match ast.types.args(list).get(index as usize).map(TemplateArg::view) {
                    Some(ArgView::Type(known)) => Some(ast.types.canonical(known).without_quals()),
                    _ => None,
                }
            }
            _ => None,
        };
        if self.is_compared_with_zero(known.unwrap_or(ty), e) {
            return false;
        }
        if !self.is_dependent(ty) {
            return true;
        }
        // The argument of another template's parameter (`C<T, (V)>` in a
        // default argument): what that template made of it is not looked
        // into.
        let mut converted = false;
        loop {
            e = match ast.exprs.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ConstantExpr => ast.exprs.operand(e),
                ExprKind::SubstNonTypeTemplateParmExpr => {
                    converted = true;
                    ast.exprs.subst_replacement(e)
                }
                _ => break,
            };
        }
        if self.is_scoped_value(e) || (!converted && self.names_parameter(e)) {
            return true;
        }
        let literal = matches!(
            ast.exprs.get(e).kind(),
            ExprKind::IntegerLiteral | ExprKind::CXXBoolLiteralExpr
        );
        let Some(known) = known else { return false };
        if self.is_dependent(known) {
            // Through an alias template the argument can end at a parameter
            // of another type (`K2<T, V>`, `int N`).
            let alias = ast.decls.get(t).kind() == DeclKind::TypeAliasTemplate;
            !literal && !converted && !alias
        } else {
            literal && ast.types.same_type(known, ast.exprs.get(e).ty())
        }
    }

    /// Whether g++ writes the conversion of `e` to `to`: `N != 0` for an
    /// integer `N` as a `bool`. It writes no other conversion of a value that
    /// depends on a parameter.
    fn is_compared_with_zero(&self, to: QualType, mut e: ExprId) -> bool {
        let ast = self.ast;
        let is_bool = |q: QualType| {
            matches!(ast.types.canonical_view(q), TypeView::Builtin(BuiltinType::Bool))
        };
        if !is_bool(to) {
            return false;
        }
        loop {
            e = match ast.exprs.get(e).kind() {
                ExprKind::ParenExpr | ExprKind::ConstantExpr | ExprKind::ImplicitCastExpr => {
                    ast.exprs.operand(e)
                }
                ExprKind::SubstNonTypeTemplateParmExpr => ast.exprs.subst_replacement(e),
                _ => break,
            };
        }
        let e = ast.exprs.get(e);
        e.is_value_dependent() && !self.is_dependent(e.ty()) && !is_bool(e.ty())
    }

    /// Whether `e` names a template parameter that is not a pack.
    fn names_parameter(&self, e: ExprId) -> bool {
        let ast = self.ast;
        ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
            && ast.template_parm(ast.exprs.decl(e)).is_some_and(|p| !p.pack)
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
            // A placeholder, whose constraint g++ leaves out before 14.
            TypeView::Auto { concept: Some(_), .. } => self.constraint(),
            TypeView::Auto { concept: None, .. } => self.mark(Mark::Beside),
            TypeView::Function(p) => self.function_type(&p, depth),
            _ if dependent => self.dependent(q, depth),
            _ => self.fail(Reason::NotModelled),
        }
    }

    /// Dependent type `q` as written: a specialization of a class template
    /// of a namespace, a member of one, or the type of a scoped name.
    fn dependent(&mut self, q: QualType, depth: u32) {
        let ast = self.ast;
        self.mark(Mark::Specialized);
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
                if !in_namespace {
                    return self.fail(Reason::NotModelled);
                }
                self.specializations.push(ast.types.canonical(q));
                let packed = self.has_pack(t);
                if packed && !alias {
                    return self.packed(q, t, depth);
                }
                self.args(args, Some(t), depth);
                if alias {
                    if packed || !self.forwards(t) {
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
                            ArgView::Value { ty, .. } => self.value(ty, depth),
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

    /// Specialization `q` of class template `t` with a parameter pack, whose
    /// arguments both families write as `J`...`E` once the type is canonical.
    fn packed(&mut self, q: QualType, t: DeclId, depth: u32) {
        let ast = self.ast;
        self.mark(Mark::Specialized);
        self.entity(t, depth);
        let TypeView::TemplateSpecialization { args, .. } = ast.types.canonical_view(q) else {
            return self.fail(Reason::NotModelled);
        };
        for (i, a) in ast.types.args(args).iter().enumerate() {
            match a.view() {
                ArgView::Type(x) => self.ty(x, depth),
                ArgView::Value { ty, .. } => self.value(ty, depth),
                ArgView::Pack(l) => {
                    let elements = ast.types.args(l).iter();
                    if !elements
                        .filter_map(|x| self.argument_expr(x))
                        .all(|e| self.converted_alike(t, args, i, e))
                    {
                        self.fail(Reason::NotModelled);
                    }
                    self.args(l, None, depth);
                }
                _ => self.fail(Reason::NotModelled),
            }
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
        let of = |a: &TemplateArg| match a.view() {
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
                        self.mark(Mark::Named);
                        self.qualifier(nns, depth);
                    }
                    _ => self.fail(Reason::NotModelled),
                }
            }
            // `f<T>()`, looked up again where it is instantiated.
            ExprKind::UnresolvedLookupExpr => {
                let named = DeclName::from_raw(n.a()).is_some_and(|x| x.as_ident().is_some());
                let Some(&args) = ast.templates.expr_targs.get(e).filter(|_| named) else {
                    return self.fail(Reason::NotModelled);
                };
                match ast.templates.expr_nns.get(e) {
                    // clang writes the namespace, g++ the name alone.
                    Some(&nns) if mangle::gnu::names_namespace(ast, nns) => self.mark(Mark::Own),
                    Some(_) => self.fail(Reason::NotModelled),
                    None => self.mark(Mark::Beside),
                }
                self.args(args, None, depth);
            }
            ExprKind::CallExpr => {
                self.expr(ast.exprs.callee(e), depth);
                for a in ast.lists.iter::<ExprId>(ast.exprs.call_args(e)) {
                    self.mark(Mark::Specialized);
                    self.expr(a, depth);
                }
            }
            // A template parameter, or a function or static data member
            // that does not depend on one.
            ExprKind::DeclRefExpr => self.referenced(e, depth),
            ExprKind::ImplicitCastExpr
                if ast.exprs.cast_kind(e) == CastKind::FunctionToPointerDecay =>
            {
                self.expr(ast.exprs.operand(e), depth);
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

    /// The declaration `DeclRefExpr` `e` names.
    fn referenced(&mut self, e: ExprId, depth: u32) {
        let ast = self.ast;
        self.mark(Mark::Specialized);
        let d = ast.exprs.decl(e);
        if let Some(p) = ast.template_parm(d) {
            if p.pack {
                self.fail(Reason::NotModelled);
            }
            return;
        }
        // A qualifier that depends on a parameter is written as spelled.
        let settled = |n: NnsId| match ast.types.nns_view(n) {
            Nns::Type { ty, .. } => !ast
                .types
                .flags(ty.ty())
                .intersects(TypeFlags::DEPENDENT | TypeFlags::INSTANTIATION_DEPENDENT),
            Nns::Identifier { .. } => false,
            _ => true,
        };
        let qualifier = ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier);
        let member = mangle::effective_ctx(ast, d).is_some_and(|c| ast.decls.record(c).is_some());
        let kind = ast.decls.get(d).kind();
        if qualifier.is_none_or(settled)
            && ((kind == DeclKind::Var && member)
                || (kind == DeclKind::Function && ast.spec_info(d).is_some()))
        {
            self.entity(d, depth);
        } else {
            self.fail(Reason::NotModelled);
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
