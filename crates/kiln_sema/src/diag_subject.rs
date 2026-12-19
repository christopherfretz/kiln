//! The written subject of a diagnostic (spec/diag.md §10.6, WP-5447):
//! the helpers emit sites use to say which written name an error is
//! about, in the location the written-reference row of that name has
//! (spec/ast.md §18.2: the name's first token, as the expression that
//! names it stores it, §18.11.1).

use kiln_ast::DeclId;
use kiln_ast::ExprId;
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_diag::{Diag, DiagId, SubjectRole};
use kiln_source::{Loc, Span};

use crate::Sema;

impl Sema<'_, '_> {
    /// The written name whose first token is at `loc`: to the end of that
    /// token (the join with a written-reference row is by the start).
    pub(crate) fn name_span(&self, loc: Loc) -> Span {
        Span::new(loc, self.token_end(loc).filter(|&e| e != loc).unwrap_or(loc))
    }

    /// `d` with the written name at `loc` as its subject, as `role`
    /// (`decl`: the declaration it names or declares); a diagnostic with
    /// no valid name says it has no written subject.
    #[cold]
    #[inline(never)]
    pub(crate) fn about(&self, d: Diag, role: SubjectRole, loc: Loc, decl: Option<DeclId>) -> Diag {
        if !loc.is_valid() {
            return d.no_written_subject();
        }
        d.subject(role, self.name_span(loc), decl.map(DeclId::index))
    }

    /// Whether the token spelled at `loc` is `text` (an identifier ending
    /// there, or an operator or its alternative spelling): a name an
    /// implicit call or operator (the `begin` of a range-based `for`, a
    /// conversion) never wrote is not a subject. A location whose text
    /// cannot be read is taken as written.
    pub(crate) fn written_at(&self, loc: Loc, text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        let sm = self.diags.sm();
        let at = if loc.is_macro() { sm.spelling_loc(loc) } else { loc };
        let Some((file, pos)) = sm.offset_of(at) else { return true };
        let rest = sm.text(file).as_bytes().get(pos as usize..).unwrap_or_default();
        let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
        let at_token = |t: &str| {
            rest.starts_with(t.as_bytes())
                && !(t.bytes().last().is_some_and(ident)
                    && rest.get(t.len()).is_some_and(|&b| ident(b)))
        };
        at_token(text) || alternative_token(text).is_some_and(at_token)
    }

    /// `d` about the written name `name` at `loc`, as `role`: no written
    /// subject when the token there is not that name (an implicit call).
    #[cold]
    #[inline(never)]
    pub(crate) fn about_name(
        &self,
        d: Diag,
        role: SubjectRole,
        loc: Loc,
        decl: Option<DeclId>,
        name: DeclName,
    ) -> Diag {
        let text = match (name.as_ident(), name.as_operator()) {
            (Some(s), _) => self.ast.symbols().as_str(s).to_owned(),
            (None, Some(op)) if role == SubjectRole::Operator => {
                operator_token(op.spelling()).to_owned()
            }
            (None, Some(_)) => "operator".to_owned(),
            (None, None) => String::new(),
        };
        self.about_text(d, role, loc, decl, &text)
    }

    /// `d` about the token `text` at `loc` ([`Self::about_name`]).
    #[cold]
    #[inline(never)]
    pub(crate) fn about_text(
        &self,
        d: Diag,
        role: SubjectRole,
        loc: Loc,
        decl: Option<DeclId>,
        text: &str,
    ) -> Diag {
        if loc.is_valid() && !self.written_at(loc, text) {
            return d.no_written_subject();
        }
        self.about(d, role, loc, decl)
    }

    /// `d` about the declarator-id of declaration `decl`.
    #[cold]
    #[inline(never)]
    pub(crate) fn about_decl(&self, d: Diag, decl: DeclId) -> Diag {
        let loc = self.ast.decls.get(decl).loc();
        self.about(d, SubjectRole::Declaration, loc, Some(decl))
    }

    /// The written name of callee expression `callee` and what it is: the
    /// name of a declaration reference or an unresolved lookup (`f` of
    /// `ns::f`), or the member name of a member access; `None` when the
    /// callee names nothing (`(*p)(x)`, a call of a call's result).
    pub(crate) fn callee_name(&self, callee: ExprId) -> Option<(SubjectRole, Loc)> {
        let e = self.ignore_paren_imp_casts(callee);
        let n = self.ast.exprs.get(e);
        let role = match n.kind() {
            ExprKind::DeclRefExpr | ExprKind::UnresolvedLookupExpr => SubjectRole::Callee,
            ExprKind::MemberExpr
            | ExprKind::UnresolvedMemberExpr
            | ExprKind::CXXDependentScopeMemberExpr => SubjectRole::Member,
            _ => return None,
        };
        let loc = n.loc();
        loc.is_valid().then_some((role, loc))
    }

    /// `d` with the subject its family has when its emit site states
    /// none (spec/diag.md §10.6): a redefinition or kind conflict is about
    /// the declarator-id at its caret; a failed `static_assert` and an
    /// ambiguous, deleted or missing conversion have no written subject.
    /// Any other diagnostic stays not recorded.
    #[cold]
    #[inline(never)]
    pub(crate) fn default_subject(&self, d: Diag, family: Family) -> Diag {
        if d.subject_stated() {
            return d;
        }
        match family {
            Family::Declarator => {
                let at = d.loc();
                self.about(d, SubjectRole::Declaration, at, None)
            }
            Family::Unwritten => d.no_written_subject(),
        }
    }

    /// `d`, the error that takes a failed operator's candidate notes,
    /// about the operator token `op` at `at` unless its site stated a
    /// subject.
    #[cold]
    #[inline(never)]
    pub(crate) fn trailing_operator_subject(&self, d: Diag, at: Loc, op: &'static str) -> Diag {
        if d.subject_stated() {
            return d;
        }
        self.about_text(d, SubjectRole::Operator, at, None, op)
    }

    /// `d` about the name of callee expression `callee` (no written
    /// subject when it names nothing).
    #[cold]
    #[inline(never)]
    pub(crate) fn about_callee(&self, d: Diag, callee: ExprId, decl: Option<DeclId>) -> Diag {
        match self.callee_name(callee) {
            Some((role, loc)) => match decl {
                Some(f) => self.about_name(d, role, loc, decl, self.ast.decls.get(f).name()),
                None => self.about(d, role, loc, None),
            },
            None => d.no_written_subject(),
        }
    }
}

/// The subject a diagnostic family has by default ([`Sema::default_subject`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Family {
    /// The declarator-id at the caret.
    Declarator,
    /// No written name is the subject.
    Unwritten,
}

/// The family of diagnostic `id` for [`Sema::default_subject`].
pub(crate) const fn subject_family(id: DiagId) -> Option<Family> {
    match id {
        DiagId::sema_redefinition
        | DiagId::sema_redefinition_different_concept
        | DiagId::sema_redefinition_different_kind
        | DiagId::sema_redefinition_different_namespace_alias
        | DiagId::sema_redefinition_different_type
        | DiagId::sema_redefinition_different_typedef
        | DiagId::sema_redefinition_extern_inline
        | DiagId::sema_redefinition_of_enumerator => Some(Family::Declarator),
        DiagId::sema_static_assert_failed
        | DiagId::sema_static_assert_failed_msg
        | DiagId::sema_static_assert_requirement_failed
        | DiagId::sema_static_assert_requirement_failed_msg
        | DiagId::sema_static_assert_not_ice
        | DiagId::sema_ovl_ambiguous_conversion
        | DiagId::sema_ovl_ambiguous_conversion_in_cast
        | DiagId::sema_ovl_deleted_conversion_in_cast
        | DiagId::sema_ovl_no_conversion_in_cast
        | DiagId::sema_ref_init_ambiguous => Some(Family::Unwritten),
        _ => None,
    }
}

/// The token an operator use is written with: the first of `[]` and `()`
/// (spec/ast.md §18.2), the operator itself otherwise.
pub(crate) fn operator_token(spelling: &str) -> &str {
    match spelling {
        "[]" => "[",
        "()" => "(",
        s => s,
    }
}

/// The alternative token ([lex.digraph]) for operator `text`.
const fn alternative_token(text: &str) -> Option<&'static str> {
    Some(match text.as_bytes() {
        b"&&" => "and",
        b"||" => "or",
        b"!" => "not",
        b"!=" => "not_eq",
        b"&" => "bitand",
        b"|" => "bitor",
        b"^" => "xor",
        b"~" => "compl",
        b"&=" => "and_eq",
        b"|=" => "or_eq",
        b"^=" => "xor_eq",
        b"[" => "<:",
        _ => return None,
    })
}
