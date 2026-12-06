//! Exact namespace respelling of a kept out-of-line member definition.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::NsRef;
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_lex::{Punct, TokKind, Token};
use kiln_source::macro_history::MacroState;
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::scopes::written_parameter_shadow;
use super::{
    NamespaceSpelling, RequalReason, RequalSession, builtin_type_word,
    check_member_class_placement, check_namespace_spelling_impl, found_set,
    is_member_declarator_kind, lex_written_name, lexical_opening, member_declarator_class,
    respell_admissible, written_token_neighbors,
};

/// A spelling of the same qualified out-of-line member declarator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberDeclaratorForm {
    /// `R ns::X::f(...)`.
    Unrooted,
    /// `R (::ns::X::f)(...)`.
    ParenthesizedRooted,
    /// `auto ::ns::X::f(...) -> R`.
    TrailingReturn,
}

/// Evidence for one requested spelling of a member declarator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberDeclaratorEdit {
    /// The replacement namespace components. The caller writes a leading
    /// `::` for the two rooted forms, then retains the suffix after the
    /// replaced components, including the full class qualifier.
    pub namespace_prefix: Vec<Symbol>,
    /// The original qualified declarator-id. Wrap the edited id in
    /// parentheses for the parenthesized form.
    pub declarator_id: Span,
    /// For a trailing return, replace this original type with `auto`
    /// and insert its original spelling after ` -> ` at the given location.
    pub trailing_return: Option<(Span, Loc)>,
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
    if !is_member_declarator_kind(member_decl.kind()) || ast.decls.record(owner).is_none() {
        return Err(R::DeclaratorId);
    }
    let class = member_declarator_class(session, id, row)?.ok_or(R::DeclaratorId)?;
    let extent = ast.decl_extent(member).ok_or(R::NoEvidence)?;
    if !extent.qual.is_valid() {
        return Err(R::DeclaratorId);
    }
    let declarator_id = extent.qualified_name();
    if form == MemberDeclaratorForm::Unrooted {
        let namespace_prefix = respell_admissible(session, id, replaced, target, false)?;
        return Ok(MemberDeclaratorEdit { namespace_prefix, declarator_id, trailing_return: None });
    }

    let static_data = member_decl.kind() == DeclKind::Var;
    if !(static_data || member_decl.kind() == DeclKind::CXXMethod)
        || extent.own.lo != extent.qual
        || extent.name.lo != row.range.lo
        || member_decl.name().as_ident().is_none()
    {
        return Err(R::UnsupportedForm);
    }
    let suffix = if static_data {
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
    let namespace_prefix = check_namespace_spelling_impl(
        session,
        class,
        replaced,
        target,
        true,
        NamespaceSpelling::Member {
            member: (!session.cf.is_empty()).then_some(member),
            boundary: false,
        },
    )?;
    let mut trailing_return = None;
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        let (_, previous) = written_token_neighbors(session, declarator_id.lo)?;
        let previous = previous.ok_or(R::NoEvidence)?;
        if let TokKind::Identifier(word) = previous.kind {
            // The inserted parenthesis may start a function-like macro
            // invocation on the preceding token.
            check_macro(session, word, previous.span.lo)?;
        }
    } else {
        let at = trailing_return_site(session, &suffix)?;
        let owner_namespace =
            check_member_class_placement(session, owner, declarator_id.lo, false)?;
        let prefix = lex_written_name(
            session,
            Span::new(extent.full.lo, declarator_id.lo),
            declarator_id.lo,
        )?;
        let returning = check_return_type(session, member, owner_namespace, &prefix, at)?;
        trailing_return = Some((returning, at));
    }
    Ok(MemberDeclaratorEdit { namespace_prefix, declarator_id, trailing_return })
}

fn check_macro(session: &RequalSession<'_, '_>, name: Symbol, at: Loc) -> Result<(), RequalReason> {
    match session.ast.macro_state_at(name, at) {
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

fn check_return_type(
    session: &RequalSession<'_, '_>,
    member: kiln_ast::DeclId,
    owner_namespace: NsRef,
    tokens: &[Token],
    at: Loc,
) -> Result<Span, RequalReason> {
    use RequalReason as R;
    let ast = session.ast;
    let words = return_words(session, tokens)?;
    let start = words.first().ok_or(R::TrailingReturnForm)?.1.lo;
    let end = words.last().ok_or(R::TrailingReturnForm)?.1.hi;
    check_macro(session, ast.symbols().intern("auto"), start)?;
    for &(word, _) in &words {
        check_macro(session, word, at)?;
    }
    if !words.iter().all(|&(word, _)| builtin_type_word(word.as_str(ast.symbols()))) {
        let mut named = words
            .iter()
            .filter(|&&(word, _)| !matches!(word.as_str(ast.symbols()), "const" | "volatile"));
        let (word, span) =
            named.next().filter(|_| named.next().is_none()).ok_or(R::TrailingReturnForm)?;
        if matches!(word.as_str(ast.symbols()), "auto" | "decltype") {
            return Err(R::TrailingReturnForm);
        }
        let name = DeclName::ident(*word);
        if written_parameter_shadow(session, at, &[Some(*word)]) {
            return Err(R::TrailingReturnLookup);
        }
        let lexical = lexical_opening(session, start)?;
        let original = session.original_lookup()?;
        let edited = session.edited_lookup()?;
        let kind = LookupKind::Ordinary;
        let before = original
            .lookup(start, lexical, &[], false, name, kind)
            .map_err(|_| R::TrailingReturnLookup)?
            .ok_or(R::TrailingReturnLookup)?;
        let mut type_rows = ast.written_refs.iter().filter_map(|(_, row)| {
            (row.role == RefRole::Type && row.range == *span).then_some(row.entity).flatten()
        });
        let entity = type_rows
            .next()
            .filter(|_| type_rows.next().is_none())
            .ok_or(R::TrailingReturnLookup)?;
        let expected = found_set(ast, original, kind, &before.found)
            .filter(|found| found.len() == 1 && found[0].0 == ast.first(ast.strip_shadow(entity)))
            .ok_or(R::TrailingReturnLookup)?;
        let after = edited
            .lookup_reentered_member_type(at, lexical, member, owner_namespace, name)
            .map_err(|_| R::TrailingReturnLookup)?;
        if found_set(ast, edited, kind, &after).as_ref() != Some(&expected) {
            return Err(R::TrailingReturnLookup);
        }
    }
    Ok(Span::new(start, end))
}

/// A template head and fixed function specifiers remain in place. Place
/// the complete return word sequence after the declarator.
fn return_words(
    session: &RequalSession<'_, '_>,
    tokens: &[Token],
) -> Result<Vec<(Symbol, Span)>, RequalReason> {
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
    rest.iter()
        .skip_while(|token| matches!(text(token), Some("inline" | "constexpr" | "consteval")))
        .map(|token| match token.kind {
            TokKind::Identifier(word) => Ok((word, token.span)),
            _ => Err(R::TrailingReturnForm),
        })
        .collect()
}
