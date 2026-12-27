//! Exact namespace respelling of a kept out-of-line member definition.

use std::fmt;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::decl_extents::DeclExtent;
use kiln_ast::linkage::LanguageLinkageRecord;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{Nns, TypeView};
use kiln_ast::written_refs::{
    QualLink, REF_BUILTIN, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT,
    RefRole, WrittenRef, WrittenRefId,
};
use kiln_lex::{Punct, TokFlags, TokKind, Token};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::scopes::written_parameter_shadow;
use super::{
    FoundKey, NamespaceSpelling, RequalReason, RequalSession, builtin_type_word,
    check_member_class_placement, check_namespace_spelling_impl, check_split_moving_ool_body,
    forwarded_found_set, found_set_matches, is_member_declarator_kind, lex_written_name,
    lexical_opening, member_declarator_class, positioned_found_set, respell_admissible,
    written_token_neighbors,
};

/// A spelling of an out-of-line class or namespace member declarator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberDeclaratorForm {
    /// `R ns::f(...)` or `R ns::X::f(...)`.
    Unrooted,
    /// `R (::ns::f)(...)` or `R (::ns::X::f)(...)`.
    ParenthesizedRooted,
    /// `auto ::ns::f(...) -> R` or `auto ::ns::X::f(...) -> R`.
    TrailingReturn,
}

/// Typed positive certificate that a declarator stays unchanged as written
/// with no requalification or declarator-shape edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnchangedDeclarator {
    /// Unchanged: C language linkage (`[dcl.link]/6-7`). The declaration and
    /// every redeclaration it pairs with carry C language linkage, so it names
    /// the same entity regardless of the enclosing namespace.
    CLanguageLinkage(LanguageLinkageRecord),
}

impl UnchangedDeclarator {
    /// Stable human-readable label for this certificate.
    pub const fn label(&self) -> &'static str {
        match self {
            Self::CLanguageLinkage(_) => "unchanged: C language linkage",
        }
    }

    /// Verbatim language-linkage record carried by this certificate.
    pub const fn linkage_record(&self) -> LanguageLinkageRecord {
        match self {
            Self::CLanguageLinkage(record) => *record,
        }
    }
}

impl fmt::Display for UnchangedDeclarator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Evidence for one requested spelling of a member declarator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberDeclaratorEdit {
    /// The replacement namespace components. Empty when `unchanged` is
    /// `Some(...)`; otherwise the caller writes a leading `::` for the two
    /// rooted forms, then retains the suffix after the replaced components,
    /// including any class qualifier.
    pub namespace_prefix: Vec<Symbol>,
    /// The original qualified declarator-id, or the unqualified declarator
    /// name when `unchanged` is `Some(...)`. Wrap the edited id in
    /// parentheses for the parenthesized form only when `unchanged` is `None`.
    pub declarator_id: Span,
    /// For a trailing return, replace this original type with `auto`
    /// and insert its original spelling after ` -> ` at the given location.
    /// The span ends after any ptr-operators written before a namespace
    /// declarator-id (WP-4968), so `R &ns::f(...)` becomes
    /// `auto ::ns::f(...) -> R &`; when no space separates them from the
    /// declarator-id, the caller may write `auto ` with a space (`auto` and
    /// `::` are separate tokens either way).
    /// Always `None` when `unchanged` is `Some(...)`.
    pub trailing_return: Option<(Span, Loc)>,
    /// Typed positive certificate when the declarator stays verbatim as
    /// written with no requalification or shape rewrite (for example, an
    /// unqualified declaration with C language linkage, `[dcl.link]/6-7`).
    pub unchanged: Option<UnchangedDeclarator>,
}

impl MemberDeclaratorEdit {
    /// True when the declarator is certified to stay unchanged as written
    /// (no qualifier, parenthesization, or trailing-return rewrite).
    pub const fn is_unchanged(&self) -> bool {
        self.unchanged.is_some()
    }
}

/// Certifies one out-of-line member declarator spelling under the proposed
/// edits. Query each form independently. The first `replaced` named
/// qualifier components are replaced, as in [`respell_admissible`].
///
/// Other retained names in the declaration can require separate checks.
/// # Errors
/// The spelling, original owner, exact namespace path, or the return
/// type's binding after re-entry cannot be certified.
pub fn respell_member_declarator_admissible(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    form: MemberDeclaratorForm,
) -> Result<MemberDeclaratorEdit, RequalReason> {
    super::object_lookup::settled(session, || {
        member_declarator(session, id, replaced, target, form)
    })
}

fn member_declarator(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
    target: NsRef,
    form: MemberDeclaratorForm,
) -> Result<MemberDeclaratorEdit, RequalReason> {
    super::require_layout(session.ast)?;
    session.require_forwarder_admission()?;
    // KM-3: only the unrooted form edits nothing but the namespace prefix.
    let _certified = if form == MemberDeclaratorForm::Unrooted {
        super::landing::certify(session, id, (replaced, target, false, true), None)?
    } else {
        None
    };
    let declarator = MemberDeclarator::new(session, id)?;
    declarator.edit(
        session,
        form,
        || {
            if form == MemberDeclaratorForm::Unrooted {
                return respell_admissible(session, id, replaced, target, false);
            }
            let path = check_namespace_spelling_impl(
                session,
                declarator.class,
                replaced,
                target,
                true,
                NamespaceSpelling::Member {
                    member: (!session.cf.is_empty()).then_some(declarator.member),
                    boundary: false,
                },
                None,
            )?;
            check_split_moving_ool_body(session, id, declarator.row)?;
            Ok(path)
        },
        |at| {
            let owner_namespace = check_member_class_placement(
                session,
                (declarator.member, declarator.class),
                declarator.extent.qual,
                false,
            )?;
            check_return_type(session, declarator.extent, at, |name, expected| {
                name.verify_reentry(session, (declarator.member, owner_namespace), at, expected)
            })
        },
    )
}

pub(super) struct MemberDeclarator<'a> {
    pub(super) member: DeclId,
    pub(super) owner: DeclId,
    pub(super) class: WrittenRefId,
    pub(super) row: &'a WrittenRef,
    pub(super) extent: DeclExtent,
}

impl<'a> MemberDeclarator<'a> {
    pub(super) fn new(
        session: &RequalSession<'a, '_>,
        id: WrittenRefId,
    ) -> Result<Self, RequalReason> {
        use RequalReason as R;
        let ast = session.ast;
        let refs = &ast.written_refs;
        let row = refs.slice(id.index()..id.index() + 1).first().ok_or(R::NoNameToken)?;
        let member = refs.declared(id).ok_or(R::DeclaratorId)?;
        let member_decl = ast.decls.get(member);
        if member_decl.kind() == DeclKind::Friend {
            return Err(R::FriendMemberDeclarator);
        }
        if !matches!(row.role, RefRole::Redecl | RefRole::SpecTarget) {
            return Err(R::DeclarativeRow);
        }
        let owner = member_decl.ctx().ok_or(R::DeclaratorId)?;
        let nested = session.opening_split
            && member_decl.kind() == DeclKind::CXXRecord
            && ast.definition(member) == Some(member)
            && ast.first(member) != member
            && ast.spec_info(owner).is_some_and(|(_, spec)| {
                spec.kind == SpecKind::ExplicitSpecialization && spec.from_args.is_none()
            });
        if !(nested || is_member_declarator_kind(member_decl.kind()))
            || ast.decls.record(owner).is_none()
        {
            return Err(R::DeclaratorId);
        }
        let class = member_declarator_class(session, id, row)?.ok_or(R::DeclaratorId)?;
        let extent = *ast.decl_extent(member).ok_or(R::NoEvidence)?;
        if !extent.qual.is_valid() {
            return Err(R::DeclaratorId);
        }
        Ok(Self { member, owner, class, row, extent })
    }

    pub(super) fn edit(
        &self,
        session: &RequalSession<'_, '_>,
        form: MemberDeclaratorForm,
        namespace: impl FnOnce() -> Result<Vec<Symbol>, RequalReason>,
        returning: impl FnOnce(Loc) -> Result<Span, RequalReason>,
    ) -> Result<MemberDeclaratorEdit, RequalReason> {
        declarator_edit(session, (self.member, self.row, self.extent), form, namespace, returning)
    }
}

/// The semantic parent selects the actual owner, including the matched
/// template-head of an out-of-line member of a partial specialization.
/// Only plain type parameters have no additional dependent head bindings.
fn specialized_primary(
    session: &RequalSession<'_, '_>,
    specialization: DeclId,
    member: DeclId,
    moved: bool,
) -> Option<DeclId> {
    let ast = session.ast;
    let kind = ast.decls.get(member).kind();
    let ordinary = matches!(kind, DeclKind::Var | DeclKind::CXXMethod);
    if ast.spec_info(member).is_some()
        || ast.partial_spec_info(member).is_some()
        || ast.member_spec_info(member).is_some()
        || ast.described_template(member).is_some()
    {
        return None;
    }
    if let Some((_, spec)) = ast.spec_info(specialization) {
        let nested = moved
            && kind == DeclKind::CXXRecord
            && ast.definition(member) == Some(member)
            && ast.first(member) != member;
        return (spec.kind == SpecKind::ExplicitSpecialization
            && spec.from_args.is_none()
            && (ordinary || nested))
            .then(|| ast.first(spec.template));
    }
    let (_, partial) = ast.partial_spec_info(specialization)?;
    let params = ast.templates.param_list(partial.params);
    (moved
        && ordinary
        && !partial.has_pack
        && params.requires.is_none()
        && ast.lists.iter::<DeclId>(params.params).all(|p| {
            ast.decls.get(p).kind() == DeclKind::TemplateTypeParm
                && ast.template_parm(p).is_some_and(|info| info.constraint.is_none())
        }))
    .then(|| ast.first(partial.template))
}

/// The namespace query replays lookup of the first class name, whose row
/// names the primary template. The written qualifier's type separately
/// proves which specialization that template-id selects.
pub(super) fn check_specialized_owner(
    session: &RequalSession<'_, '_>,
    (member, class): (DeclId, WrittenRefId),
    specialization: DeclId,
    moved: bool,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let node = ast.decls.get(member);
    let primary = specialized_primary(session, specialization, member, moved)
        .ok_or(R::MemberSpecialization)?;
    let terminal = session.written_terminal(class);
    if refs.declared(terminal) != Some(member) {
        return Err(R::MemberSpecialization);
    }
    let member_row = refs.get(terminal);
    if moved && member_row.entity.map(|d| ast.first(d)) != Some(ast.first(member)) {
        return Err(R::MemberSpecialization);
    }
    let mut written = member_row.qualifier.link();
    let mut qualifier = ast.decl_qualifier(member).ok_or(R::MemberSpecialization)?;
    let mut owner = node.ctx().ok_or(R::MemberSpecialization)?;
    let mut class_steps = Vec::new();
    loop {
        let QualLink::Entry(step) = written else { return Err(R::MemberSpecialization) };
        let row = refs.get(step);
        if row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
            return Err(R::MemberSpecialization);
        }
        if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
            return Err(R::DependentName);
        }
        let Nns::Type { ty, prefix, template_kw: false } = ast.types.nns_view(qualifier) else {
            return Err(R::MemberSpecialization);
        };
        let record = ast.types.as_record(ty).map(|d| ast.first(d));
        let ty = match ast.types.view(ty.ty()) {
            TypeView::Elaborated { named, .. } => ast.types.view(named.ty()),
            ty => ty,
        };
        if step == class {
            let TypeView::TemplateSpecialization { name, args, alias: false, .. } = ty else {
                return Err(R::MemberSpecialization);
            };
            // A dependent current instantiation may have no concrete record.
            // Its canonical arguments must match the semantic partial exactly.
            let matches = if let Some((_, partial)) = ast.partial_spec_info(specialization) {
                record.is_none_or(|d| d == specialization)
                    && ast.types.canonical_args(args) == partial.canonical
            } else {
                record == Some(specialization)
            };
            if !matches
                || ast.first(owner) != specialization
                || ast.types.template_decl(name).map(|d| ast.first(d)) != Some(primary)
                || row.entity.map(|d| ast.first(d)) != Some(primary)
            {
                return Err(R::MemberSpecialization);
            }
            break;
        }
        if record != Some(ast.first(owner))
            || !matches!(ty, TypeView::Record(_))
            || row.entity.map(|d| ast.first(d)) != Some(ast.first(owner))
        {
            return Err(R::MemberSpecialization);
        }
        let QualLink::Entry(parent) = row.qualifier.link() else {
            return Err(R::MemberSpecialization);
        };
        if parent.index() >= step.index() {
            return Err(R::MemberSpecialization);
        }
        class_steps.push(step);
        written = QualLink::Entry(parent);
        qualifier = prefix.ok_or(R::MemberSpecialization)?;
        owner = ast.decls.get(owner).ctx().ok_or(R::MemberSpecialization)?;
    }

    // Names in the retained template arguments are looked up at this same
    // lexical site. A split or companion directive can still change them.
    let arguments = Span::new(refs.get(class).range.hi, member_row.range.lo);
    check_retained_argument_bindings(session, member, arguments, &class_steps)?;
    check_retained_specialization_definition(session, specialization)
}

fn check_retained_specialization_definition(
    session: &RequalSession<'_, '_>,
    specialization: DeclId,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    // A definition outside the template's direct namespace can use a
    // qualified name or an inline-namespace member. Keep its own lookup
    // and declarative ownership, including through new using-directives.
    let ast = session.ast;
    let refs = &ast.written_refs;
    let definition = ast.definition(specialization).ok_or(R::NoEvidence)?;
    let extent = ast.decl_extent(definition).ok_or(R::NoEvidence)?;
    let rows = session.rows_covering(definition, extent.name).ok_or(R::NoEvidence)?;
    let head = rows
        .into_iter()
        .find(|&(_, id)| {
            let row = refs.get(id);
            refs.declared(id) == Some(definition)
                && row.role == RefRole::SpecTarget
                && row.range.lo == extent.name.lo
        })
        .ok_or(R::NoEvidence)?
        .1;
    respell_admissible(session, head, 0, NsRef::Real(ast.tu), false)?;
    let arguments = Span::new(refs.get(head).range.hi, extent.name.hi);
    check_retained_argument_bindings(session, definition, arguments, &[])
}

fn check_retained_argument_bindings(
    session: &RequalSession<'_, '_>,
    declaration: DeclId,
    arguments: Span,
    class_steps: &[WrittenRefId],
) -> Result<(), RequalReason> {
    let ast = session.ast;
    let rows = session.rows_covering(declaration, arguments).ok_or(RequalReason::NoEvidence)?;
    let tu = NsRef::Real(ast.tu);
    for (at, id) in rows {
        if super::position::contains(session.sm, arguments, at)
            && !class_steps.contains(&id)
            && ast.written_refs.get(id).flags & REF_BUILTIN == 0
        {
            let row = ast.written_refs.get(id);
            // An unqualified template type parameter is bound by the
            // enclosing head, independent of the namespace prefix.
            if row.role == RefRole::Type
                && row.qualifier.link() == QualLink::None
                && row.flags & (REF_UNRESOLVED | REF_INEXACT) == 0
                && row.entity.is_some_and(|d| ast.decls.get(d).kind() == DeclKind::TemplateTypeParm)
            {
                continue;
            }
            respell_admissible(session, id, 0, tu, false)?;
        }
    }
    Ok(())
}

pub(super) fn declarator_edit(
    session: &RequalSession<'_, '_>,
    (declaration, row, extent): (DeclId, &WrittenRef, DeclExtent),
    form: MemberDeclaratorForm,
    namespace: impl FnOnce() -> Result<Vec<Symbol>, RequalReason>,
    returning: impl FnOnce(Loc) -> Result<Span, RequalReason>,
) -> Result<MemberDeclaratorEdit, RequalReason> {
    use RequalReason as R;
    let declarator_id = extent.qualified_name();
    if form == MemberDeclaratorForm::Unrooted {
        return Ok(MemberDeclaratorEdit {
            namespace_prefix: namespace()?,
            declarator_id,
            trailing_return: None,
            unchanged: None,
        });
    }

    let member_decl = session.ast.decls.get(declaration);
    let variable = member_decl.kind() == DeclKind::Var;
    if !matches!(member_decl.kind(), DeclKind::Var | DeclKind::Function | DeclKind::CXXMethod)
        || extent.name.lo != row.range.lo
        || !rooted_declarator_name(member_decl.kind(), member_decl.name())
    {
        return Err(R::UnsupportedForm);
    }
    let ptr_operators = ptr_operators(session, declaration, extent, form)?;
    let suffix = if variable {
        if form == MemberDeclaratorForm::TrailingReturn {
            return Err(R::TrailingReturnForm);
        }
        Vec::new()
    } else {
        if !extent.body.is_valid() {
            return Err(R::UnsupportedForm);
        }
        let tokens =
            lex_written_name(session, Span::new(declarator_id.hi, extent.body.lo), extent.body.lo)?;
        if tokens.first().is_none_or(|t| t.kind != TokKind::Punct(Punct::LParen)) {
            return Err(R::UnsupportedForm);
        }
        tokens
    };
    let namespace_prefix = namespace()?;
    let mut trailing_return = None;
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        let (_, previous) = written_token_neighbors(session, declarator_id.lo)?;
        let previous = previous.ok_or(R::NoEvidence)?;
        if let TokKind::Identifier(word) = previous.kind {
            // The inserted parenthesis may start a function-like
            // macro invocation on the preceding token.
            check_macro(session, word, previous.span.lo)?;
        }
    } else {
        let at = trailing_return_site(session, &suffix)?;
        check_moved_ptr_operators(session, &ptr_operators, at)?;
        let mut moved = returning(at)?;
        if let Some(last) = ptr_operators.last() {
            // `R &ns::f(...)` becomes `auto ::ns::f(...) -> R &`.
            moved.hi = last.span.hi;
        }
        trailing_return = Some((moved, at));
    }
    Ok(MemberDeclaratorEdit { namespace_prefix, declarator_id, trailing_return, unchanged: None })
}

/// Names whose rooted spellings are certified. An identifier always is. A
/// namespace-scope function's operator-function-id or literal-operator-id
/// (`[over.oper]`, `[over.literal]`) is too (WP-4963): its tokens stay
/// verbatim inside the parentheses or after `auto`, and the namespace and
/// return-type checks are the identifier's. A class member's operator,
/// conversion function, constructor, destructor or deduction guide is
/// refused with `UnsupportedForm`.
fn rooted_declarator_name(kind: DeclKind, name: DeclName) -> bool {
    name.as_ident().is_some()
        || (kind == DeclKind::Function
            && (name.as_operator().is_some() || name.as_literal_operator().is_some()))
}

/// The ptr-operators written between the decl-specifier-seq and a namespace
/// declarator's qualified declarator-id (`[dcl.decl.general]`,
/// `[dcl.ptr]`, `[dcl.ref]`; WP-4968): each `*` with its attributes and
/// cv-qualifiers, `&` or `&&` with its attributes, as in `R &ns::f(...)`,
/// `R *const ns::f(...)` or `R &[[attr]] ns::f(...)`. Empty when the
/// declarator starts at its declarator-id. A retained explicit specialization
/// can also leave its member's ptr-operators before the new parentheses.
/// Other class members, a pointer to member (`R X::*ns::f()`), a parenthesized
/// declarator (a function returning a pointer to function or to an array,
/// `R (*ns::f())(int)`), an alternative token (`bitand`) or a
/// vendor qualifier refuse with `UnsupportedForm`; a comment or macro
/// expansion between them refuses as in the declarator-id.
fn ptr_operators(
    session: &RequalSession<'_, '_>,
    declaration: DeclId,
    extent: DeclExtent,
    form: MemberDeclaratorForm,
) -> Result<Vec<Token>, RequalReason> {
    use RequalReason as R;
    if extent.own.lo == extent.qual {
        return Ok(Vec::new());
    }
    let ast = session.ast;
    let decl = ast.decls.get(declaration);
    let owner = decl.ctx().ok_or(R::UnsupportedForm)?;
    if decl.kind() == DeclKind::CXXMethod || ast.decls.record(owner).is_some() {
        let outer_class = std::iter::successors(Some(owner), |&d| ast.decls.get(d).ctx())
            .take_while(|&d| ast.decls.record(d).is_some())
            .last();
        // MemberDeclarator::new has checked the exact retained specialization
        // for this split. This form leaves the operators in their old scope.
        if !session.opening_split
            || form != MemberDeclaratorForm::ParenthesizedRooted
            || !outer_class
                .and_then(|d| ast.spec_info(d))
                .is_some_and(|(_, spec)| spec.kind == SpecKind::ExplicitSpecialization)
        {
            return Err(R::UnsupportedForm);
        }
    }
    if !extent.own.lo.is_file() {
        return Err(R::InsideMacroInvocation);
    }
    if extent.own.lo > extent.qual {
        return Err(R::UnsupportedForm);
    }
    let tokens = lex_written_name(session, Span::new(extent.own.lo, extent.qual), extent.qual)?;
    let cv = |token: &Token| {
        matches!(token.kind, TokKind::Identifier(word)
            if matches!(word.as_str(ast.symbols()), "const" | "volatile"))
    };
    let mut rest = tokens.as_slice();
    while let [operator, tail @ ..] = rest {
        let pointer = match operator.kind {
            TokKind::Punct(Punct::Star) => true,
            TokKind::Punct(Punct::Amp | Punct::AmpAmp) => false,
            _ => return Err(R::UnsupportedForm),
        };
        rest = tail;
        while let Some(after) = attribute_specifier(rest)? {
            rest = after;
        }
        if pointer {
            rest = &rest[rest.iter().take_while(|token| cv(token)).count()..];
        }
    }
    if tokens.is_empty() {
        return Err(R::UnsupportedForm);
    }
    Ok(tokens)
}

/// Splits one `[[...]]` attribute-specifier from the front of `tokens`.
fn attribute_specifier(tokens: &[Token]) -> Result<Option<&[Token]>, RequalReason> {
    let square = |token: &Token, punct: Punct| token.kind == TokKind::Punct(punct);
    let [open, inner, rest @ ..] = tokens else { return Ok(None) };
    if !square(open, Punct::LSquare) || !square(inner, Punct::LSquare) {
        return Ok(None);
    }
    let mut depth = 0usize;
    for (index, token) in rest.iter().enumerate() {
        match token.kind {
            TokKind::Punct(Punct::LSquare | Punct::LParen | Punct::LBrace) => depth += 1,
            TokKind::Punct(Punct::RSquare | Punct::RParen | Punct::RBrace) if depth > 0 => {
                depth -= 1;
            }
            TokKind::Punct(Punct::RSquare) => {
                return match rest.get(index + 1) {
                    Some(close) if square(close, Punct::RSquare) => Ok(Some(&rest[index + 2..])),
                    _ => Err(RequalReason::UnsupportedForm),
                };
            }
            TokKind::Punct(Punct::RParen | Punct::RBrace) => {
                return Err(RequalReason::UnsupportedForm);
            }
            _ => {}
        }
    }
    Err(RequalReason::UnsupportedForm)
}

/// A trailing return moves the ptr-operators after the parameters, into
/// the scope of the parameters and the declarator's namespace
/// (`[basic.scope.param]`, `[basic.lookup.unqual]`). `*`, `&`, `&&` and
/// cv-qualifiers bind nothing, and an attribute's tokens are not looked up
/// outside its argument clause, so each moved word is checked only for a
/// macro at the insertion point. An argument clause that holds a name, a
/// pp-number or a literal with a ud-suffix (either could bind differently,
/// as `[[clang::annotate_type("t", N)]]` does once a parameter `N` is in
/// scope) refuses with `TrailingReturnLookup`; plain string and character
/// literals move.
fn check_moved_ptr_operators(
    session: &RequalSession<'_, '_>,
    tokens: &[Token],
    at: Loc,
) -> Result<(), RequalReason> {
    use RequalReason as R;
    let mut depth = 0usize;
    for token in tokens {
        match token.kind {
            TokKind::Punct(Punct::LParen | Punct::LBrace) => depth += 1,
            TokKind::Punct(Punct::RParen | Punct::RBrace) => depth = depth.saturating_sub(1),
            TokKind::Identifier(_) | TokKind::PpNumber if depth > 0 => {
                return Err(R::TrailingReturnLookup);
            }
            TokKind::Identifier(word) => check_macro(session, word, at)?,
            TokKind::CharLit(_) | TokKind::StringLit(_) | TokKind::RawStringLit(_) if depth > 0 => {
                if token.has(TokFlags::UD_SUFFIX) {
                    return Err(R::TrailingReturnLookup);
                }
            }
            TokKind::Punct(_) => {}
            _ => return Err(R::TrailingReturnForm),
        }
    }
    Ok(())
}

pub(super) fn check_macro(
    session: &RequalSession<'_, '_>,
    name: Symbol,
    at: Loc,
) -> Result<(), RequalReason> {
    match super::macro_state(session.ast, name, at)? {
        Some(MacroState::Undefined) => Ok(()),
        Some(MacroState::Defined(_)) => Err(RequalReason::QualifierIsMacro(name)),
        None => Err(RequalReason::NoEvidence),
    }
}

fn trailing_return_site(
    session: &RequalSession<'_, '_>,
    tokens: &[Token],
) -> Result<Loc, RequalReason> {
    use RequalReason as R;
    let tail = after_parens(tokens).ok_or(R::TrailingReturnForm)?;
    let cv_ref = |token: &Token| match token.kind {
        TokKind::Punct(Punct::Amp | Punct::AmpAmp) => true,
        TokKind::Identifier(word) => {
            matches!(word.as_str(session.ast.symbols()), "const" | "volatile")
        }
        _ => false,
    };
    let tail = &tail[tail.iter().take_while(|token| cv_ref(token)).count()..];
    let tail = match tail {
        [kw, expr @ ..] if matches!(kw.kind, TokKind::Identifier(word) if word.as_str(session.ast.symbols()) == "noexcept") => {
            if expr.is_empty() {
                expr
            } else {
                after_parens(expr).ok_or(R::TrailingReturnForm)?
            }
        }
        _ => tail,
    };
    if !tail.is_empty() {
        return Err(R::TrailingReturnForm);
    }
    tokens.last().map(|last| last.span.hi).ok_or(R::TrailingReturnForm)
}

fn after_parens(tokens: &[Token]) -> Option<&[Token]> {
    if tokens.first()?.kind != TokKind::Punct(Punct::LParen) {
        return None;
    }
    let mut parens = 0;
    let close = tokens.iter().position(|token| {
        match token.kind {
            TokKind::Punct(Punct::LParen) => parens += 1,
            TokKind::Punct(Punct::RParen) => parens -= 1,
            _ => {}
        }
        parens == 0
    })?;
    Some(&tokens[close + 1..])
}

pub(super) struct ReturnName {
    pub(super) name: DeclName,
    pub(super) kind: LookupKind,
    pub(super) qualifier: Vec<Symbol>,
    pub(super) rooted: bool,
    pub(super) scope: Option<NsRef>,
    lexical: DeclId,
    start: Loc,
}

impl ReturnName {
    pub(super) fn verify_reentry(
        &self,
        session: &RequalSession<'_, '_>,
        owner: (DeclId, NsRef),
        at: Loc,
        expected: &[FoundKey],
    ) -> Result<(), RequalReason> {
        let edited = session.edited_lookup()?;
        let refusal = RequalReason::TrailingReturnLookup;
        let after = edited
            .lookup_reentered_declarator_name(
                (at, self.lexical),
                owner,
                &self.qualifier,
                self.rooted,
                (self.name, self.kind),
            )
            .map_err(|_| refusal)?
            .ok_or(refusal)?;
        positioned_found_set(session.ast, edited, self.kind, &after)
            .and_then(|keys| forwarded_found_set(keys, RefRole::Redecl, true))
            .is_some_and(|after_set| found_set_matches(edited, self.kind, &after_set, expected))
            .then_some(())
            .ok_or(refusal)
    }
}

pub(super) fn check_return_type(
    session: &RequalSession<'_, '_>,
    extent: DeclExtent,
    at: Loc,
    mut verify: impl FnMut(&ReturnName, &[FoundKey]) -> Result<(), RequalReason>,
) -> Result<Span, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    // The decl-specifier-seq ends where the declarator starts, before any
    // ptr-operator (WP-4968).
    let prefix =
        lex_written_name(session, Span::new(extent.full.lo, extent.own.lo), extent.own.lo)?;
    let tokens = return_tokens(session, &prefix)?;
    let start = tokens.first().ok_or(R::TrailingReturnForm)?.span.lo;
    let end = tokens.last().ok_or(R::TrailingReturnForm)?.span.hi;
    check_macro(session, ast.symbols().intern("auto"), start)?;
    let words = return_identifiers(session, tokens, at)?;
    if words.is_empty() {
        return Ok(Span::new(start, end));
    }

    let mut names = std::collections::HashMap::new();
    for (id, row) in ast.written_refs.iter() {
        if matches!(row.role, RefRole::Type | RefRole::Template | RefRole::Nns)
            && row.range.lo >= start
            && row.range.hi <= end
            && names.insert(row.range, id).is_some()
        {
            return Err(R::TrailingReturnLookup);
        }
    }
    let original = session.original_lookup()?;
    for (span, word) in words {
        let id = *names.get(&span).ok_or(R::TrailingReturnLookup)?;
        let (mut name, entity) = return_name(session, id, word, tokens)?;
        let leader = name.qualifier.first().copied().unwrap_or(word);
        if !name.rooted && written_parameter_shadow(session, at, &[Some(leader)]) {
            return Err(R::TrailingReturnLookup);
        }
        let before = original
            .lookup(name.start, name.lexical, &name.qualifier, name.rooted, name.name, name.kind)
            .map_err(|_| R::TrailingReturnLookup)?
            .ok_or(R::TrailingReturnLookup)?;
        name.scope = before.namespace;
        let expected = positioned_found_set(ast, original, name.kind, &before)
            .filter(|found| found.len() == 1 && found[0].entity_decl() == Some(entity))
            .ok_or(R::TrailingReturnLookup)?;
        verify(&name, &expected)?;
    }
    Ok(Span::new(start, end))
}

fn return_identifiers(
    session: &RequalSession<'_, '_>,
    tokens: &[Token],
    at: Loc,
) -> Result<Vec<(Span, Symbol)>, RequalReason> {
    use RequalReason as R;
    let mut words = Vec::new();
    for token in tokens {
        match token.kind {
            TokKind::Punct(
                Punct::ColonColon
                | Punct::Less
                | Punct::Greater
                | Punct::GreaterGreater
                | Punct::Comma,
            ) => {}
            TokKind::Identifier(word) => {
                let spelling = word.as_str(session.ast.symbols());
                if matches!(spelling, "auto" | "decltype") {
                    return Err(R::TrailingReturnForm);
                }
                check_macro(session, word, at)?;
                if !builtin_type_word(spelling) {
                    words.push((token.span, word));
                }
            }
            _ => return Err(R::TrailingReturnForm),
        }
    }
    Ok(words)
}

fn return_name(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
    word: Symbol,
    tokens: &[Token],
) -> Result<(ReturnName, DeclId), RequalReason> {
    let ast = session.ast;
    let refs = &ast.written_refs;
    let refusal = RequalReason::TrailingReturnLookup;
    let row = refs.get(id);
    let kind = if row.role == RefRole::Nns { LookupKind::Nested } else { LookupKind::Ordinary };
    let entity = ast.strip_shadow(row.entity.ok_or(refusal)?);
    let entity = if kind == LookupKind::Nested { ast.resolve_alias(entity) } else { entity };
    let mut component = id;
    let mut parts = Vec::new();
    let (start, rooted) = loop {
        let entry = refs.get(component);
        if entry.flags & (REF_DEPENDENT | REF_INEXACT | REF_UNRESOLVED) != 0
            || entry.extra_flags & REF_WOULD_BE_DEPENDENT != 0
        {
            return Err(refusal);
        }
        match entry.qualifier.link() {
            QualLink::None => break (entry.range.lo, false),
            QualLink::Global => break (refs.global_colon(component).ok_or(refusal)?, true),
            QualLink::Entry(parent) if parent < component => {
                let range = refs.get(parent).range;
                let Some(Token { kind: TokKind::Identifier(word), .. }) =
                    tokens.iter().find(|token| token.span == range)
                else {
                    return Err(refusal);
                };
                parts.push(*word);
                component = parent;
            }
            _ => return Err(refusal),
        }
    };
    parts.reverse();
    let lexical = lexical_opening(session, start)?;
    Ok((
        ReturnName {
            name: DeclName::ident(word),
            kind,
            qualifier: parts,
            rooted,
            scope: None,
            lexical,
            start,
        },
        ast.first(entity),
    ))
}

/// A template head and fixed function specifiers remain in place. Place
/// the complete return type after the declarator.
fn return_tokens<'a>(
    session: &RequalSession<'_, '_>,
    tokens: &'a [Token],
) -> Result<&'a [Token], RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let text = |token: &Token| match token.kind {
        TokKind::Identifier(word) => Some(word.as_str(ast.symbols())),
        _ => None,
    };
    let mut rest = tokens;
    while rest.first().and_then(text) == Some("template") {
        let [_, open, tail @ ..] = rest else { return Err(R::TrailingReturnForm) };
        if open.kind != TokKind::Punct(Punct::Less) {
            return Err(R::TrailingReturnForm);
        }
        let mut depth = 1;
        let end = tail
            .iter()
            .position(|token| {
                match token.kind {
                    TokKind::Punct(Punct::Less) => depth += 1,
                    TokKind::Punct(Punct::Greater) => depth -= 1,
                    TokKind::Punct(Punct::GreaterGreater) => depth -= 2,
                    _ => {}
                }
                depth <= 0
            })
            .ok_or(R::TrailingReturnForm)?;
        if depth != 0 {
            return Err(R::TrailingReturnForm);
        }
        rest = &tail[end + 1..];
    }
    let specifiers = rest
        .iter()
        .take_while(|token| matches!(text(token), Some("inline" | "constexpr" | "consteval")))
        .count();
    Ok(&rest[specifiers..])
}
