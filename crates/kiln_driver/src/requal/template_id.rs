//! Projected-move template-id parse admissibility (`spec/ast.md` §18.18).
//!
//! Answers whether a written template-id recorded under `written_ref_keys`
//! still parses with the same template-id recognition under a [`RequalSession`]
//! namespace projection in an observer's C++ language standard (`[temp.names]/3`,
//! `[temp.names]/5`, `[temp.local]/1`, `[basic.lookup.unqual]`,
//! `[namespace.qual]`). Fails closed whenever evidence is missing, ambiguous,
//! or unsound.

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_ast::ns_lookup::{NamespaceLookupAt, NsViewError, PositionedLookup};
use kiln_ast::templates::TtpKind;
use kiln_ast::written_refs::{
    QualLink, REF_DEPENDENT, REF_INEXACT, REF_UNRESOLVED, REF_WOULD_BE_DEPENDENT, RefRole,
    TemplateDeclKind, TemplateIdContext, TemplateIdRecognition, TemplateIdRecognitionBasis,
    WrittenRef, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{Std, TokKind};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::scopes::{ScopeSet, scope_set, written_parameter_shadow};
use super::{
    RequalReason, RequalSession, has_redirected_namespace_opening, lex_written_name,
    lexical_opening,
};

/// Identifies a written template-id site for [`template_id_parse_admissible`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TemplateIdSite {
    /// The written-reference entry of the template-id's name.
    Ref(WrittenRefId),
    /// The source location of the template-id's name token.
    Loc(Loc),
}

impl From<WrittenRefId> for TemplateIdSite {
    fn from(id: WrittenRefId) -> Self {
        Self::Ref(id)
    }
}

impl From<Loc> for TemplateIdSite {
    fn from(loc: Loc) -> Self {
        Self::Loc(loc)
    }
}

/// Language-mode parameters of the observing compilation for
/// [`template_id_parse_admissible`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TemplateIdObserver {
    /// The observer's C++ language standard.
    pub std: Std,
}

impl TemplateIdObserver {
    /// C++11 observer mode.
    pub const CXX11: Self = Self { std: Std::Cxx11 };
    /// C++14 observer mode.
    pub const CXX14: Self = Self { std: Std::Cxx14 };
    /// C++17 observer mode.
    pub const CXX17: Self = Self { std: Std::Cxx17 };
    /// C++20 observer mode.
    pub const CXX20: Self = Self { std: Std::Cxx20 };
    /// C++23 observer mode.
    pub const CXX23: Self = Self { std: Std::Cxx23 };
    /// C++26 observer mode.
    pub const CXX26: Self = Self { std: Std::Cxx26 };

    /// Constructs an observer targeting C++ standard `std`.
    #[must_use]
    pub const fn new(std: Std) -> Self {
        Self { std }
    }

    /// Whether the observer's language mode enables `[temp.names]/3` (P0846)
    /// assumed-template-name parsing for unqualified calls.
    #[must_use]
    pub const fn assumes_unqualified_template_names(self) -> bool {
        matches!(self.std, Std::Cxx20 | Std::Cxx23 | Std::Cxx26)
    }
}

impl From<Std> for TemplateIdObserver {
    fn from(std: Std) -> Self {
        Self { std }
    }
}

/// Closed reason why a written template-id cannot be certified to keep its
/// template-id parse after the projected namespace edit (`spec/ast.md` §18.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TemplateIdParseRefusal {
    /// Keys were not recorded (`written_ref_keys` off), source/lookup evidence
    /// is missing or incomplete, or the projected namespace view cannot answer
    /// lookup at this site.
    NoEvidence,
    /// A synthetic using-declaration failed admission.
    Forwarder,
    /// The queried site does not correspond to a recorded written template-id.
    NotTemplateId,
    /// The template-id was parsed only via error recovery in the original unit.
    ErrorRecovery,
    /// The template-id (or its qualifier) lies in a macro expansion whose
    /// post-edit parse cannot be certified from file-scope lookup alone.
    MacroSite,
    /// Post-edit template-id recognition relies on `[temp.names]/3` (P0846)
    /// assumed-template-name parsing, which requires C++20 or later, but the
    /// observer is in C++17 or earlier.
    RequiresCxx20AssumedTemplate,
    /// Projected lookup found no template declaration (or a qualifier no longer
    /// resolves) and `[temp.names]/3` assumed-template parsing does not apply
    /// (for example: qualified template-id, alias/variable/class/concept
    /// template, non-expression context, or not immediately followed by `(`).
    NoTemplateFound,
    /// Projected lookup found a non-template, non-function declaration (such
    /// as a variable, type, enumerator, namespace, or ADL-suppressing member)
    /// that prevents template-id parsing (including P0846 in C++20+).
    ShadowedByNonTemplate,
    /// Projected lookup at the site is ambiguous.
    LookupAmbiguous,
    /// Projected lookup found a template of an incompatible kind (for example,
    /// a type or variable template where a function template was expected, or
    /// vice versa).
    IncompatibleTemplateKind,
    /// Recognition relies on a dependent member, splice, or uninstantiated
    /// template member without an explicit `template` disambiguator.
    DependentRecognition,
    /// The observer's C++ language mode is unsupported (below C++11, where
    /// `>>` splitting and modern template rules differ) or predates a C++
    /// language feature required by this template-id (variable templates
    /// require C++14+, concepts and type-constraints require C++20+, and
    /// reflection template-ids as well as variable/concept template template
    /// parameters require C++26+).
    UnsupportedLanguageMode,
    /// The unit was parsed with its namespace layout declined
    /// (`FrontEndOptions::ns_layout` off, WP-5457;
    /// `ast.written_refs.ns_layout_declined()`): nothing is certified or
    /// refused on its evidence. Says nothing about the source.
    LayoutNotRecorded,
}

/// Checks whether the written template-id at `site` still parses with the same
/// template-id recognition in `observer`'s language mode after the namespace
/// projection represented by `session` (`spec/ast.md` §18.18).
///
/// # Parse-only contract
/// `Ok(())` certifies **only that the written template-id still parses as a
/// template-id** in the observer's language mode (for example, in C++20+ under
/// `[temp.names]/3` / P0846, an unqualified call `read<int>(Tag{})` parses as a
/// template-id even when projected ordinary lookup is empty). It does **not**
/// by itself certify that ordinary lookup or ADL still binds the call or
/// selects the same declaration; binding and resolution must also be certified
/// by [`crate::respell_admissible`] (including its as-written check with
/// `replaced = 0`, `rooted = false`, and `target = NsRef::Real(tu)` for
/// ordinary lookup and ADL on non-dependent calls and operators),
/// [`crate::respell_admissible_projected`], or [`crate::requal_admissible`].
///
/// # Errors
/// Returns a closed [`TemplateIdParseRefusal`] whenever the template-id would
/// fail to parse as a template-id, requires a newer C++ standard than
/// `observer`, would change recognition kind, or lacks complete evidence.
pub fn template_id_parse_admissible(
    session: &RequalSession<'_, '_>,
    site: impl Into<TemplateIdSite>,
    observer: impl Into<TemplateIdObserver>,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if session.ast.written_refs.ns_layout_declined() {
        return Err(TemplateIdParseRefusal::LayoutNotRecorded);
    }
    session.require_forwarder_admission().map_err(map_requal_error)?;
    let site = site.into();
    let observer = observer.into();
    let refs = &session.ast.written_refs;
    if !refs.subst_keys_on() {
        return Err(R::NoEvidence);
    }
    let rec = resolve_record(session, site)?;
    if !rec.langle.is_valid() || !rec.rangle.is_valid() || !rec.name_span.lo.is_valid() {
        return Err(R::NoEvidence);
    }
    if !rec.name_span.lo.is_file() || !rec.langle.is_file() || !rec.rangle.is_file() {
        return Err(R::MacroSite);
    }
    check_observer_language_mode(session, rec, observer)?;
    let lookup = session.edited_lookup().map_err(map_requal_error)?;
    lookup.check_added_conflicts().map_err(map_view_error)?;

    match rec.basis {
        TemplateIdRecognitionBasis::ErrorRecovery => Err(R::ErrorRecovery),
        TemplateIdRecognitionBasis::SpliceTemplate => Err(R::DependentRecognition),
        TemplateIdRecognitionBasis::DependentMember => check_dependent_member(session, rec),
        TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { .. } => {
            Err(R::DependentRecognition)
        }
        TemplateIdRecognitionBasis::ExplicitTemplateKeyword { keyword_loc } => {
            check_explicit_template_keyword(session, lookup, rec, keyword_loc, observer)
        }
        TemplateIdRecognitionBasis::InjectedClassName { class_template } => {
            check_injected_class_name(session, lookup, rec, class_template)
        }
        TemplateIdRecognitionBasis::ClassMemberTemplate { .. } => {
            check_class_member_template(session, lookup, rec)
        }
        TemplateIdRecognitionBasis::AssumedTemplate { .. } => {
            check_assumed_template(session, lookup, rec, observer)
        }
        TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. } => {
            check_lookup_found_template(session, lookup, rec, kind, observer)
        }
    }
}

pub(super) fn check_observer_language_mode(
    session: &RequalSession<'_, '_>,
    rec: &TemplateIdRecognition,
    observer: TemplateIdObserver,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if observer.std < Std::Cxx11 {
        return Err(R::UnsupportedLanguageMode);
    }
    match rec.context {
        TemplateIdContext::TypeConstraint if observer.std < Std::Cxx20 => {
            return Err(R::UnsupportedLanguageMode);
        }
        TemplateIdContext::Reflection if observer.std < Std::Cxx26 => {
            return Err(R::UnsupportedLanguageMode);
        }
        _ => {}
    }
    let basis_kind = match rec.basis {
        TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. }
        | TemplateIdRecognitionBasis::ClassMemberTemplate { kind, .. }
        | TemplateIdRecognitionBasis::QualifiedMemberOfKnownTemplate { kind, .. } => Some(kind),
        _ => None,
    };
    if let Some(kind) = basis_kind
        && observer.std < required_std_for_template_kind(kind)
    {
        return Err(R::UnsupportedLanguageMode);
    }
    for &d in session.ast.written_refs.template_id_found_templates(rec) {
        if let Some(req) = required_std_for_decl(session.ast, d)
            && observer.std < req
        {
            return Err(R::UnsupportedLanguageMode);
        }
    }
    if let Some(entry_id) = rec.entry {
        let row = session.ast.written_refs.get(entry_id);
        for d in [row.entity, row.found].into_iter().flatten() {
            if let Some(req) = required_std_for_decl(session.ast, d)
                && observer.std < req
            {
                return Err(R::UnsupportedLanguageMode);
            }
        }
    }
    Ok(())
}

const fn required_std_for_template_kind(kind: TemplateDeclKind) -> Std {
    match kind {
        TemplateDeclKind::Variable => Std::Cxx14,
        TemplateDeclKind::Concept => Std::Cxx20,
        TemplateDeclKind::Class
        | TemplateDeclKind::TypeAlias
        | TemplateDeclKind::Function
        | TemplateDeclKind::TemplateTemplateParam => Std::Cxx11,
    }
}

pub(super) fn required_std_for_decl(ast: &Ast, d: DeclId) -> Option<Std> {
    let d = ast.strip_shadow(d);
    match ast.decls.get(d).kind() {
        DeclKind::VarTemplate
        | DeclKind::VarTemplateSpecialization
        | DeclKind::VarTemplatePartialSpecialization => Some(Std::Cxx14),
        DeclKind::Concept => Some(Std::Cxx20),
        DeclKind::TemplateTemplateParm => match ast.template_parm(d).map(|x| x.ttp_kind) {
            Some(TtpKind::Variable | TtpKind::Concept) => Some(Std::Cxx26),
            Some(TtpKind::Type) | None => None,
        },
        _ => None,
    }
}

fn resolve_record<'a>(
    session: &RequalSession<'a, '_>,
    site: TemplateIdSite,
) -> Result<&'a TemplateIdRecognition, TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    let refs = &session.ast.written_refs;
    match site {
        TemplateIdSite::Ref(id) => {
            if id.index() >= refs.len() {
                return Err(R::NoEvidence);
            }
            refs.template_id_recognition(id)
                .ok_or_else(|| missing_record_refusal_for_ref(session, id))
        }
        TemplateIdSite::Loc(loc) => {
            if !loc.is_valid() {
                return Err(R::NoEvidence);
            }
            refs.template_id_recognition_at(loc)
                .ok_or_else(|| missing_record_refusal_for_loc(session, loc))
        }
    }
}

fn missing_record_refusal_for_ref(
    session: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> TemplateIdParseRefusal {
    use TemplateIdParseRefusal as R;
    let refs = &session.ast.written_refs;
    if !refs.unrecorded().is_empty() {
        return R::NoEvidence;
    }
    let row = refs.get(id);
    if row.entity.is_some_and(|d| is_template_entity_kind(session.ast, d))
        || row.found.is_some_and(|d| is_template_entity_kind(session.ast, d))
    {
        return R::NoEvidence;
    }
    if !row.range.lo.is_file() || !row.range.hi.is_file() {
        return R::NoEvidence;
    }
    if source_immediately_followed_by_langle(session, row.range) {
        return R::NoEvidence;
    }
    R::NotTemplateId
}

fn missing_record_refusal_for_loc(
    session: &RequalSession<'_, '_>,
    loc: Loc,
) -> TemplateIdParseRefusal {
    use TemplateIdParseRefusal as R;
    let refs = &session.ast.written_refs;
    if !refs.unrecorded().is_empty() || !loc.is_file() {
        return R::NoEvidence;
    }
    for (id, row) in refs.iter() {
        if row.range.lo == loc {
            return missing_record_refusal_for_ref(session, id);
        }
    }
    R::NotTemplateId
}

fn is_template_entity_kind(ast: &Ast, d: DeclId) -> bool {
    matches!(
        ast.decls.get(ast.strip_shadow(d)).kind(),
        DeclKind::ClassTemplate
            | DeclKind::BuiltinTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::Concept
            | DeclKind::TemplateTemplateParm
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
    )
}

/// Returns `true` when the file source immediately after `range` (skipping
/// whitespace, comments, and line splices) starts with a `<` token: excludes
/// `<<`, `<=`, `<%`, and digraph `<:` except under `[lex.pptoken]/3.2` where
/// `<::` not followed by `:` or `>` lexes as `<` followed by `::` (for
/// example `X<::Y>`). Fails closed (`true`) if `range` cannot be mapped to
/// editable file bytes.
pub(super) fn source_immediately_followed_by_langle(
    session: &RequalSession<'_, '_>,
    range: Span,
) -> bool {
    let Some((file, _lo, hi)) = session.sm.editable_file_range(range) else {
        return true;
    };
    let Some(tail) = session.sm.text(file).as_bytes().get(hi as usize..) else {
        return true;
    };
    let mut i = 0;
    while i < tail.len() {
        match tail[i] {
            b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C => i += 1,
            b'\\' if tail.get(i + 1) == Some(&b'\n') => i += 2,
            b'\\' if tail.get(i + 1) == Some(&b'\r') && tail.get(i + 2) == Some(&b'\n') => {
                i += 3;
            }
            b'/' if tail.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < tail.len() && tail[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if tail.get(i + 1) == Some(&b'*') => {
                i += 2;
                let mut closed = false;
                while i + 1 < tail.len() {
                    if tail[i] == b'*' && tail[i + 1] == b'/' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    return true;
                }
            }
            b'<' => {
                return match tail.get(i + 1) {
                    Some(b'<' | b'=' | b'%') => false,
                    // `[lex.pptoken]/3.2`: `<::` not followed by `:` or `>`
                    // lexes as `<` followed by `::`; otherwise `<:` is the
                    // `[` digraph.
                    Some(b':') => {
                        tail.get(i + 2) == Some(&b':')
                            && !matches!(tail.get(i + 3), Some(b':' | b'>'))
                    }
                    _ => true,
                };
            }
            _ => return false,
        }
    }
    false
}

fn check_dependent_member(
    session: &RequalSession<'_, '_>,
    rec: &TemplateIdRecognition,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    // `this->f<args>` on the current instantiation (unqualified member access
    // on a dependent class object) stays a member of that class template across
    // namespace moves, provided the site is a clean file-scope member access.
    if rec.context == TemplateIdContext::MemberAccess && !rec.is_qualified() {
        let _ = session;
        return Ok(());
    }
    Err(R::DependentRecognition)
}

fn check_explicit_template_keyword(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    keyword_loc: Loc,
    observer: TemplateIdObserver,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if !keyword_loc.is_valid() {
        return Err(R::NoEvidence);
    }
    if !keyword_loc.is_file() {
        return Err(R::MacroSite);
    }
    // `x.template f<args>` / `p->template f<args>` (unqualified member access)
    // and `template [: r :]<args>`: syntactically forced by `[temp.names]/5`
    // and independent of namespace lookup.
    if !rec.is_qualified() {
        return Ok(());
    }
    // Qualified `Q::template f<args>`: inspect the written qualifier chain.
    match extract_qualifier_chain(session, rec)? {
        QualifierChain::Dependent => Ok(()),
        QualifierChain::Class { class, prefix, rooted, start } => {
            verify_class_qualifier(session, lookup, rec, class, &prefix, rooted, start)
        }
        QualifierChain::Namespace { qualifier, rooted, start } => {
            // `ns::template f<args>` in a non-dependent namespace still
            // requires qualified lookup in `ns` to find a template (both
            // clang 19 and clang 22 reject `no template named 'f' in 'ns'`).
            let name = rec.name.ok_or(R::NoEvidence)?;
            let scopes =
                lookup_scopes_for_rec(session, rec, start, rooted, qualifier.first().copied())?;
            for scope in scopes.iter() {
                let Some(after) = lookup
                    .lookup(start, scope, &qualifier, rooted, name, LookupKind::Ordinary)
                    .map_err(map_view_error)?
                else {
                    return Err(R::NoTemplateFound);
                };
                if !after.new_namespaces.is_empty() {
                    return Err(R::ShadowedByNonTemplate);
                }
                match &after.found {
                    NsLookupResult::NotFound => return Err(R::NoTemplateFound),
                    NsLookupResult::Ambiguous(_) => return Err(R::LookupAmbiguous),
                    NsLookupResult::Found(entries) => {
                        let mut has_template = false;
                        for e in entries {
                            let d = session.ast.strip_shadow(e.decl);
                            if let Some(tk) = template_decl_kind(session.ast, d) {
                                if observer.std < required_std_for_template_kind(tk)
                                    || required_std_for_decl(session.ast, d)
                                        .is_some_and(|req| observer.std < req)
                                {
                                    return Err(R::UnsupportedLanguageMode);
                                }
                                has_template = true;
                            }
                        }
                        if !has_template {
                            return Err(R::NoTemplateFound);
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

fn check_injected_class_name(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    class_template: DeclId,
) -> Result<(), TemplateIdParseRefusal> {
    if !rec.is_qualified() {
        // Injected-class-name inside the class template (or derived class) is
        // found in class scope before any enclosing namespace scope
        // ([temp.local]/1).
        return Ok(());
    }
    let class_pattern = session
        .ast
        .template_info(class_template)
        .and_then(|info| info.pattern)
        .unwrap_or(class_template);
    match extract_qualifier_chain(session, rec)? {
        QualifierChain::Dependent => Err(TemplateIdParseRefusal::DependentRecognition),
        QualifierChain::Class { class, prefix, rooted, start } => {
            let _ = class_pattern;
            verify_class_qualifier(session, lookup, rec, class, &prefix, rooted, start)
        }
        QualifierChain::Namespace { .. } => Err(TemplateIdParseRefusal::NoEvidence),
    }
}

fn check_class_member_template(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
) -> Result<(), TemplateIdParseRefusal> {
    // Unqualified class member inside class/member-function scope, or explicit
    // `x.f<args>` / `p->f<args>` member access: class scope lookup is unchanged
    // by namespace projection.
    if !rec.is_qualified() {
        return Ok(());
    }
    match extract_qualifier_chain(session, rec)? {
        QualifierChain::Dependent => Err(TemplateIdParseRefusal::DependentRecognition),
        QualifierChain::Class { class: q_class, prefix, rooted, start } => {
            verify_class_qualifier(session, lookup, rec, q_class, &prefix, rooted, start)
        }
        QualifierChain::Namespace { .. } => Err(TemplateIdParseRefusal::NoEvidence),
    }
}

fn check_assumed_template(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    observer: TemplateIdObserver,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if !observer.assumes_unqualified_template_names() {
        return Err(R::RequiresCxx20AssumedTemplate);
    }
    if !can_assume_template_syntactically(session.ast, rec) {
        return Err(R::NoTemplateFound);
    }
    let name = rec.name.ok_or(R::NoEvidence)?;
    let start = rec.name_span.lo;
    let leader = name.as_ident();
    let scopes = lookup_scopes_for_rec(session, rec, start, false, leader)?;
    check_redirected_openings(session, lookup, start, scopes.first, false)?;

    for scope in scopes.iter() {
        let Some(after) = lookup
            .lookup(start, scope, &[], false, name, LookupKind::Ordinary)
            .map_err(map_view_error)?
        else {
            return Err(R::NoEvidence);
        };
        check_assumed_template_after(session.ast, &after)?;
    }
    Ok(())
}

fn check_lookup_found_template(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    kind: TemplateDeclKind,
    observer: TemplateIdObserver,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    // Any template template parameter (type, variable, or concept) lives in
    // its enclosing template parameter list, inside every namespace scope.
    if is_template_template_param_rec(session.ast, rec, kind) {
        return if rec.is_qualified() { Err(R::NoEvidence) } else { Ok(()) };
    }
    let name = rec.name.ok_or(R::NoEvidence)?;
    if rec.is_qualified() {
        return check_qualified_lookup_found_template(session, lookup, rec, kind, name);
    }

    let start = rec.name_span.lo;
    let leader = name.as_ident();
    let scopes = lookup_scopes_for_rec(session, rec, start, false, leader)?;
    check_redirected_openings(session, lookup, start, scopes.first, false)?;

    for scope in scopes.iter() {
        let Some(after) = lookup
            .lookup(start, scope, &[], false, name, LookupKind::Ordinary)
            .map_err(map_view_error)?
        else {
            return Err(R::NoEvidence);
        };
        check_unqualified_found_after(session.ast, rec, kind, observer, &after)?;
    }
    Ok(())
}

/// Whether `rec` resolved to an in-scope template template parameter of any
/// kind (`TtpKind::Type`, `TtpKind::Variable`, or `TtpKind::Concept`).
fn is_template_template_param_rec(
    ast: &Ast,
    rec: &TemplateIdRecognition,
    kind: TemplateDeclKind,
) -> bool {
    if kind == TemplateDeclKind::TemplateTemplateParam {
        return true;
    }
    let found = ast.written_refs.template_id_found_templates(rec);
    !found.is_empty()
        && found
            .iter()
            .all(|&d| ast.decls.get(ast.strip_shadow(d)).kind() == DeclKind::TemplateTemplateParm)
}

fn check_qualified_lookup_found_template(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    kind: TemplateDeclKind,
    name: DeclName,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    match extract_qualifier_chain(session, rec)? {
        QualifierChain::Dependent => Err(R::DependentRecognition),
        QualifierChain::Class { class, prefix, rooted, start } => {
            verify_class_qualifier(session, lookup, rec, class, &prefix, rooted, start)
        }
        QualifierChain::Namespace { qualifier, rooted, start } => {
            let leader = (!rooted).then(|| qualifier.first().copied()).flatten();
            let scopes = lookup_scopes_for_rec(session, rec, start, rooted, leader)?;
            check_redirected_openings(session, lookup, start, scopes.first, rooted)?;

            for scope in scopes.iter() {
                let Some(after) = lookup
                    .lookup(start, scope, &qualifier, rooted, name, LookupKind::Ordinary)
                    .map_err(map_view_error)?
                else {
                    // Qualifier no longer resolves to a namespace.
                    return Err(R::NoTemplateFound);
                };
                // P0846 never applies to qualified template-ids.
                check_non_assumed_found_after(session.ast, kind, &after)?;
            }
            Ok(())
        }
    }
}

/// Checks projected ordinary lookup for an `AssumedTemplate` site in C++20+.
fn check_assumed_template_after(
    ast: &Ast,
    after: &PositionedLookup,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if !after.new_namespaces.is_empty() {
        return Err(R::ShadowedByNonTemplate);
    }
    match &after.found {
        NsLookupResult::Ambiguous(_) => Err(R::LookupAmbiguous),
        NsLookupResult::NotFound => Ok(()),
        NsLookupResult::Found(entries) => {
            let mut has_func_template = false;
            for entry in entries {
                let d = ast.strip_shadow(entry.decl);
                let dk = ast.decls.get(d).kind();
                match dk {
                    DeclKind::FunctionTemplate => has_func_template = true,
                    DeclKind::Function => {}
                    _ if template_decl_kind(ast, d).is_some() => {
                        return Err(R::IncompatibleTemplateKind);
                    }
                    _ => return Err(R::ShadowedByNonTemplate),
                }
            }
            // Note: non-member `Function`s allow ADL under P0846 in C++20+;
            // `CXXMethod` is rejected above as `ShadowedByNonTemplate` because
            // it suppresses ADL ([basic.lookup.argdep]/3).
            let _ = has_func_template;
            Ok(())
        }
    }
}

/// Checks projected ordinary lookup for an unqualified `LookupFoundTemplate`.
fn check_unqualified_found_after(
    ast: &Ast,
    rec: &TemplateIdRecognition,
    kind: TemplateDeclKind,
    observer: TemplateIdObserver,
    after: &PositionedLookup,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if !after.new_namespaces.is_empty() {
        return Err(R::ShadowedByNonTemplate);
    }
    let p0846_eligible =
        kind == TemplateDeclKind::Function && can_assume_template_syntactically(ast, rec);

    match &after.found {
        NsLookupResult::Ambiguous(_) => Err(R::LookupAmbiguous),
        NsLookupResult::NotFound => {
            if p0846_eligible {
                if observer.assumes_unqualified_template_names() {
                    Ok(())
                } else {
                    Err(R::RequiresCxx20AssumedTemplate)
                }
            } else {
                Err(R::NoTemplateFound)
            }
        }
        NsLookupResult::Found(entries) => {
            if kind == TemplateDeclKind::Function {
                let mut has_fn_template = false;
                for entry in entries {
                    let d = ast.strip_shadow(entry.decl);
                    match ast.decls.get(d).kind() {
                        DeclKind::FunctionTemplate => has_fn_template = true,
                        DeclKind::Function => {}
                        _ if template_decl_kind(ast, d).is_some() => {
                            return Err(R::IncompatibleTemplateKind);
                        }
                        _ => return Err(R::ShadowedByNonTemplate),
                    }
                }
                if has_fn_template {
                    return Ok(());
                }
                // Found only non-template namespace-scope functions.
                if p0846_eligible {
                    if observer.assumes_unqualified_template_names() {
                        Ok(())
                    } else {
                        Err(R::RequiresCxx20AssumedTemplate)
                    }
                } else {
                    Err(R::NoTemplateFound)
                }
            } else {
                check_non_function_template_entries(ast, kind, entries)
            }
        }
    }
}

/// Checks projected lookup where P0846 never applies (qualified template-ids).
pub(super) fn check_non_assumed_found_after(
    ast: &Ast,
    kind: TemplateDeclKind,
    after: &PositionedLookup,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if !after.new_namespaces.is_empty() {
        return Err(R::ShadowedByNonTemplate);
    }
    match &after.found {
        NsLookupResult::Ambiguous(_) => Err(R::LookupAmbiguous),
        NsLookupResult::NotFound => Err(R::NoTemplateFound),
        NsLookupResult::Found(entries) => {
            if kind == TemplateDeclKind::Function {
                let mut has_fn_template = false;
                for entry in entries {
                    let d = ast.strip_shadow(entry.decl);
                    match ast.decls.get(d).kind() {
                        DeclKind::FunctionTemplate => has_fn_template = true,
                        DeclKind::Function => {}
                        _ if template_decl_kind(ast, d).is_some() => {
                            return Err(R::IncompatibleTemplateKind);
                        }
                        _ => return Err(R::ShadowedByNonTemplate),
                    }
                }
                if has_fn_template { Ok(()) } else { Err(R::NoTemplateFound) }
            } else {
                check_non_function_template_entries(ast, kind, entries)
            }
        }
    }
}

/// Verifies projected lookup for non-function templates (class, alias,
/// variable, concept). Never falls back to P0846.
fn check_non_function_template_entries(
    ast: &Ast,
    expected: TemplateDeclKind,
    entries: &[kiln_ast::lookup::NsLookupEntry],
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    if entries.is_empty() {
        return Err(R::NoTemplateFound);
    }
    let mut unique_first: Option<DeclId> = None;
    for entry in entries {
        let d = ast.strip_shadow(entry.decl);
        let Some(found_kind) = template_decl_kind(ast, d) else {
            return Err(R::ShadowedByNonTemplate);
        };
        if !template_kinds_compatible(expected, found_kind) {
            return Err(R::IncompatibleTemplateKind);
        }
        let first = ast.first(d);
        if let Some(prev) = unique_first
            && prev != first
        {
            return Err(R::LookupAmbiguous);
        }
        unique_first = Some(first);
    }
    if unique_first.is_some() { Ok(()) } else { Err(R::NoTemplateFound) }
}

/// Whether `[temp.names]/3` (P0846) syntactically applies to `rec`:
/// unqualified name in an expression, immediately followed by `(` after `>`,
/// and not a conversion-function-id.
fn can_assume_template_syntactically(ast: &Ast, rec: &TemplateIdRecognition) -> bool {
    let _ = ast;
    rec.context == TemplateIdContext::Expr
        && !rec.is_qualified()
        && rec.is_followed_by_lparen()
        && rec.name.is_some_and(|n| n.kind() != DeclNameKind::Conversion)
}

fn template_decl_kind(ast: &Ast, d: DeclId) -> Option<TemplateDeclKind> {
    match ast.decls.get(d).kind() {
        DeclKind::ClassTemplate | DeclKind::BuiltinTemplate => Some(TemplateDeclKind::Class),
        DeclKind::TypeAliasTemplate => Some(TemplateDeclKind::TypeAlias),
        DeclKind::FunctionTemplate => Some(TemplateDeclKind::Function),
        DeclKind::VarTemplate => Some(TemplateDeclKind::Variable),
        DeclKind::Concept => Some(TemplateDeclKind::Concept),
        DeclKind::TemplateTemplateParm => {
            let k = ast.template_parm(d).map_or(TtpKind::Type, |x| x.ttp_kind);
            Some(match k {
                TtpKind::Type => TemplateDeclKind::TemplateTemplateParam,
                TtpKind::Variable => TemplateDeclKind::Variable,
                TtpKind::Concept => TemplateDeclKind::Concept,
            })
        }
        DeclKind::CXXRecord => {
            // Injected-class-name of a class template specialization.
            ast.spec_info(ast.first(d)).map(|_| TemplateDeclKind::Class)
        }
        _ => None,
    }
}

fn template_kinds_compatible(expected: TemplateDeclKind, found: TemplateDeclKind) -> bool {
    match (expected, found) {
        (
            TemplateDeclKind::Class | TemplateDeclKind::TypeAlias,
            TemplateDeclKind::Class
            | TemplateDeclKind::TypeAlias
            | TemplateDeclKind::TemplateTemplateParam,
        ) => true,
        (a, b) => a == b,
    }
}

/// Decoded written qualifier prefix of a qualified template-id.
enum QualifierChain {
    /// Dependent qualifier (`T::`, `decltype(e)::`, dependent template-id).
    Dependent,
    /// Qualifier ending at a non-dependent namespace (or global `::`).
    Namespace { qualifier: Vec<Symbol>, rooted: bool, start: Loc },
    /// Qualifier ending at a non-dependent class (`S::`, `ns::S::`), where
    /// `prefix` holds the full written qualifier symbols including the class
    /// name as its final element.
    Class { class: DeclId, prefix: Vec<Symbol>, rooted: bool, start: Loc },
}

fn extract_qualifier_chain(
    session: &RequalSession<'_, '_>,
    rec: &TemplateIdRecognition,
) -> Result<QualifierChain, TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    let ast = session.ast;
    let refs = &ast.written_refs;
    let Some(entry_id) = rec.entry else {
        return Err(R::NoEvidence);
    };
    let row = refs.get(entry_id);
    let mut chain_ids = Vec::new();
    let mut current = entry_id;
    let (start, rooted) = loop {
        let r = refs.get(current);
        match r.qualifier.link() {
            QualLink::None => break (r.range.lo, false),
            QualLink::Global => {
                let colon = refs.global_colon(current).ok_or(R::NoEvidence)?;
                break (colon, true);
            }
            QualLink::Specifier => {
                // `decltype(...)::` or splice qualifier: if dependent, report
                // `Dependent`; otherwise fail closed unless namespace known.
                if row.flags & REF_DEPENDENT != 0 || row.extra_flags & REF_WOULD_BE_DEPENDENT != 0 {
                    return Ok(QualifierChain::Dependent);
                }
                return Err(R::DependentRecognition);
            }
            QualLink::Entry(q) if q.index() < current.index() => {
                let q_row = refs.get(q);
                if !q_row.range.lo.is_file() || !q_row.range.hi.is_file() {
                    return Err(R::MacroSite);
                }
                if q_row.flags & REF_DEPENDENT != 0
                    || q_row.extra_flags & REF_WOULD_BE_DEPENDENT != 0
                    || q_row.entity.is_some_and(|e| {
                        matches!(
                            ast.decls.get(ast.strip_shadow(e)).kind(),
                            DeclKind::TemplateTypeParm
                                | DeclKind::TemplateTemplateParm
                                | DeclKind::UnresolvedUsingTypename
                        )
                    })
                {
                    return Ok(QualifierChain::Dependent);
                }
                if q_row.flags & (REF_UNRESOLVED | REF_INEXACT) != 0 {
                    return Err(R::NoEvidence);
                }
                chain_ids.push(q);
                current = q;
            }
            QualLink::Entry(_) => return Err(R::NoEvidence),
        }
    };
    if !start.is_file() {
        return Err(R::MacroSite);
    }
    if chain_ids.is_empty() {
        // Leading `::` only (`::f<int>()`).
        return Ok(QualifierChain::Namespace { qualifier: Vec::new(), rooted, start });
    }
    // `chain_ids[0]` is the rightmost qualifier component (immediately before `::`).
    let last_q = refs.get(chain_ids[0]);
    let last_entity = last_q.entity.map(|d| ast.resolve_alias(ast.strip_shadow(d)));
    let mut symbols = Vec::with_capacity(chain_ids.len());
    for &qid in chain_ids.iter().rev() {
        let q_row = refs.get(qid);
        // A template-id inside the qualifier (e.g. `A<int>::M<U>`) cannot be
        // replayed as a plain identifier chain.
        if refs.template_id_recognition(qid).is_some() {
            return Err(R::DependentRecognition);
        }
        let sym = single_ident_in_span(session, q_row.range)?;
        symbols.push(sym);
    }
    match last_entity.map(|d| ast.decls.get(d).kind()) {
        Some(DeclKind::Namespace | DeclKind::TranslationUnit) => {
            Ok(QualifierChain::Namespace { qualifier: symbols, rooted, start })
        }
        Some(
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization,
        ) => {
            let class = ast.first(last_entity.expect("matched Some"));
            Ok(QualifierChain::Class { class, prefix: symbols, rooted, start })
        }
        Some(DeclKind::Typedef | DeclKind::TypeAlias) => {
            let d = last_entity.expect("matched Some");
            if let Some(rec_decl) = ast.decls.get(d).ty().and_then(|t| ast.types.as_record(t)) {
                Ok(QualifierChain::Class {
                    class: ast.first(rec_decl),
                    prefix: symbols,
                    rooted,
                    start,
                })
            } else {
                Err(R::DependentRecognition)
            }
        }
        _ => Err(R::DependentRecognition),
    }
}

fn verify_class_qualifier(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    rec: &TemplateIdRecognition,
    expected_class: DeclId,
    prefix: &[Symbol],
    rooted: bool,
    start: Loc,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    let (&class_sym, ns_prefix) = prefix.split_last().ok_or(R::NoEvidence)?;
    // `x.B::f<int>()` in member access looks `B` up in the object's class first
    // and then in enclosing scope ([basic.lookup.qual.general]/2). Fail closed
    // when a namespace-qualified class prefix is present unless it resolves.
    let leader = (!rooted).then(|| prefix.first().copied()).flatten();
    let scopes = lookup_scopes_for_rec(session, rec, start, rooted, leader)?;
    check_redirected_openings(session, lookup, start, scopes.first, rooted)?;

    let ast = session.ast;
    let expected = ast.first(expected_class);
    for scope in scopes.iter() {
        let Some(after) = lookup
            .lookup(start, scope, ns_prefix, rooted, DeclName::ident(class_sym), LookupKind::Nested)
            .map_err(map_view_error)?
        else {
            return Err(R::NoTemplateFound);
        };
        if !after.new_namespaces.is_empty() {
            return Err(R::ShadowedByNonTemplate);
        }
        match &after.found {
            NsLookupResult::NotFound => return Err(R::NoTemplateFound),
            NsLookupResult::Ambiguous(_) => return Err(R::LookupAmbiguous),
            NsLookupResult::Found(entries) => {
                let matches_class = entries.iter().all(|e| {
                    let d = ast.resolve_alias(ast.strip_shadow(e.decl));
                    let target =
                        ast.decls.get(d).ty().and_then(|t| ast.types.as_record(t)).unwrap_or(d);
                    ast.first(target) == expected
                });
                if !matches_class {
                    return Err(R::ShadowedByNonTemplate);
                }
            }
        }
    }
    Ok(())
}

fn single_ident_in_span(
    session: &RequalSession<'_, '_>,
    span: Span,
) -> Result<Symbol, TemplateIdParseRefusal> {
    let tokens =
        lex_written_name(session, span, span.hi).map_err(|_| TemplateIdParseRefusal::NoEvidence)?;
    match tokens.as_slice() {
        [tok] => match tok.kind {
            TokKind::Identifier(sym) => Ok(sym),
            _ => Err(TemplateIdParseRefusal::NoEvidence),
        },
        _ => Err(TemplateIdParseRefusal::NoEvidence),
    }
}

fn lookup_scopes_for_rec(
    session: &RequalSession<'_, '_>,
    rec: &TemplateIdRecognition,
    start: Loc,
    rooted: bool,
    leader: Option<Symbol>,
) -> Result<ScopeSet, TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    let ast = session.ast;
    let leaders = [(!rooted).then_some(leader).flatten()];
    if let Some(entry_id) = rec.entry {
        let row = ast.written_refs.get(entry_id);
        let declared_head = matches!(row.role, RefRole::SpecTarget | RefRole::Redecl)
            .then(|| ast.written_refs.declared(entry_id))
            .flatten();
        scope_set(session, row, declared_head, start, rooted, &leaders).map_err(|e| match e {
            RequalReason::QualifierUnstable => R::ShadowedByNonTemplate,
            _ => R::NoEvidence,
        })
    } else {
        if written_parameter_shadow(session, start, &leaders) {
            return Err(R::ShadowedByNonTemplate);
        }
        let enclosing =
            rec.enclosing.or_else(|| lexical_opening(session, start).ok()).unwrap_or(ast.tu);
        let synth = WrittenRef {
            range: rec.name_span,
            entity: None,
            found: None,
            enclosing: Some(enclosing),
            qualifier: kiln_ast::written_refs::RefQualifier::NONE,
            role: RefRole::Expr,
            flags: 0,
            extra_flags: 0,
            how: kiln_ast::written_refs::RefLookup::None,
        };
        scope_set(session, &synth, None, start, rooted, &leaders).map_err(|e| match e {
            RequalReason::QualifierUnstable => R::ShadowedByNonTemplate,
            _ => R::NoEvidence,
        })
    }
}

fn check_redirected_openings(
    session: &RequalSession<'_, '_>,
    lookup: &NamespaceLookupAt<'_, '_>,
    start: Loc,
    scope: DeclId,
    rooted: bool,
) -> Result<(), TemplateIdParseRefusal> {
    use TemplateIdParseRefusal as R;
    let edit_at = lookup.edit_site(start, scope).map_err(map_view_error)?;
    if (!rooted && has_redirected_namespace_opening(session, edit_at).map_err(map_requal_error)?)
        || (!rooted
            && edit_at != start
            && has_redirected_namespace_opening(session, start).map_err(map_requal_error)?)
    {
        return Err(R::NoEvidence);
    }
    Ok(())
}

fn map_requal_error(reason: RequalReason) -> TemplateIdParseRefusal {
    match reason {
        RequalReason::Forwarder => TemplateIdParseRefusal::Forwarder,
        RequalReason::InsideMacroInvocation | RequalReason::QualifierIsMacro(_) => {
            TemplateIdParseRefusal::MacroSite
        }
        _ => TemplateIdParseRefusal::NoEvidence,
    }
}

fn map_view_error(err: NsViewError) -> TemplateIdParseRefusal {
    match err {
        NsViewError::InlineNamespaceCollision(_) => TemplateIdParseRefusal::LookupAmbiguous,
        _ => TemplateIdParseRefusal::NoEvidence,
    }
}
