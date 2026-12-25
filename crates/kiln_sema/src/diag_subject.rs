//! The written subject of a diagnostic (spec/diag.md §10.6, WP-5447):
//! the helpers emit sites use to say which written name an error is
//! about, in the location the written-reference row of that name has
//! (spec/ast.md §18.2: the name's first token, as the expression that
//! names it stores it, §18.11.1).

use kiln_ast::DeclId;
use kiln_ast::ExprId;
use kiln_ast::expr::ExprKind;
use std::borrow::Cow;

use kiln_ast::names::{DeclName, DeclNameKind, OverloadedOperator};
use kiln_diag::{Diag, DiagId, SubjectRole};
use kiln_lex::TokKind;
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

    /// Whether the token spelled at `loc` is `text` (an identifier, or an
    /// operator or its alternative spelling): a name an implicit call or
    /// operator (the `begin` of a range-based `for`, a conversion) never
    /// wrote is not a subject. The token is lexed again and compared as
    /// the parser read it: an identifier by its name (`caf\u00e9` is
    /// `café`), any other token by its spelling with line splices
    /// removed. A location whose text cannot be read is taken as written;
    /// an empty `text` is never written (no name is expected there).
    pub(crate) fn written_at(&self, loc: Loc, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let Some((mut lx, at)) = self.lexer_at(loc) else { return true };
        let tok = lx.next();
        if tok.span.lo != at {
            return false;
        }
        let spelled = match tok.kind {
            TokKind::Identifier(name) => Cow::Borrowed(self.ast.symbols().as_str(name)),
            TokKind::Eof | TokKind::Eod => return false,
            _ => kiln_lex::spelling(self.diags.sm(), &tok, &self.lex_opts.unwrap_or_default()),
        };
        spelled == text || alternative_token(text).is_some_and(|a| spelled == a)
    }

    /// A lexer at the token spelled at `loc` (where its characters are,
    /// for a macro location), and that position; `None` when the text
    /// there cannot be read.
    pub(crate) fn lexer_at(&self, loc: Loc) -> Option<(kiln_lex::Lexer<'_>, Loc)> {
        let sm = self.diags.sm();
        let at = if loc.is_macro() { sm.spelling_loc(loc) } else { loc };
        if at.is_macro() {
            return None;
        }
        let (file, pos) = sm.offset_of(at)?;
        let text = sm.text(file);
        if pos as usize >= text.len() || !text.is_char_boundary(pos as usize) {
            return None;
        }
        let base = Loc::from_raw(at.to_raw() - pos);
        let len = u32::try_from(text.len()).ok()?;
        let mut opts = self.lex_opts.unwrap_or_default();
        opts.keep_comments = false;
        let mut lx =
            kiln_lex::Lexer::new_in_range(sm, self.ast.symbols(), file, pos..len, base, opts);
        lx.set_mode(kiln_lex::LexMode::Normal);
        Some((lx, at))
    }

    /// `d`, a use of the deleted function `f` at `loc`
    /// ([dcl.fct.def.delete]/2), about the name written there: the
    /// function's name (`d` of `ns::d`), the member name, the operator
    /// token of an operator use (`(` of a call of a deleted
    /// `operator()`), `operator` of an operator- or conversion-function-id,
    /// the type name of `~T`. A use that writes no name (a temporary's
    /// destructor, the allocation and deallocation functions of a
    /// new-expression or delete-expression) has no written subject. A
    /// constructor is not recorded (spec/diag.md §10.6).
    #[cold]
    #[inline(never)]
    pub(crate) fn about_deleted_use(&self, d: Diag, f: DeclId, loc: Loc) -> Diag {
        let n = self.ast.decls.get(f);
        let name = n.name();
        let role = if n.kind() == kiln_ast::decl::DeclKind::Function {
            SubjectRole::Callee
        } else {
            SubjectRole::Member
        };
        match name.kind() {
            DeclNameKind::Constructor | DeclNameKind::DeductionGuide => d,
            DeclNameKind::Identifier => self.about_name(d, role, loc, Some(f), name),
            // The type-name the parser read after the `~` of this member
            // access; none (an implicit destructor call, a temporary's):
            // no written subject.
            DeclNameKind::Destructor => match self.written_dtor_name {
                Some((tilde, name)) if tilde == loc && name.is_valid() && name != loc => {
                    self.about(d, role, name, Some(f))
                }
                _ => d.no_written_subject(),
            },
            DeclNameKind::Operator => {
                let op = name.as_operator();
                let new_delete = matches!(
                    op,
                    Some(
                        OverloadedOperator::New
                            | OverloadedOperator::Delete
                            | OverloadedOperator::ArrayNew
                            | OverloadedOperator::ArrayDelete
                    )
                );
                match op {
                    Some(op)
                        if !new_delete
                            && loc.is_valid()
                            && self.written_at(loc, operator_token(op.spelling())) =>
                    {
                        self.about(d, SubjectRole::Operator, loc, Some(f))
                    }
                    _ => self.about_text(d, role, loc, Some(f), "operator"),
                }
            }
            DeclNameKind::Conversion | DeclNameKind::LiteralOperator => {
                self.about_text(d, role, loc, Some(f), "operator")
            }
        }
    }

    /// `d` about the written name `name` at `loc`, as `role`: no written
    /// subject when the token there is not the first token of that name
    /// (an identifier; the operator token of an operator use; `operator`
    /// of an operator-, conversion-function- or literal-operator-id),
    /// when the name has no such token to check (a constructor,
    /// destructor or deduction-guide name), or, for a function or member
    /// name, when sema built the call for a use the source does not
    /// write ([`Sema::in_unwritten_use`]: the `begin` of a range-based
    /// `for` over a variable named `begin` is still not written).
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
        if matches!(role, SubjectRole::Callee | SubjectRole::Member) && self.in_unwritten_use() {
            return d.no_written_subject();
        }
        let text = match name.kind() {
            DeclNameKind::Identifier => match name.as_ident() {
                Some(s) => self.ast.symbols().as_str(s),
                None => "",
            },
            DeclNameKind::Operator if role == SubjectRole::Operator => {
                name.as_operator().map_or("", |op| operator_token(op.spelling()))
            }
            DeclNameKind::Operator | DeclNameKind::Conversion | DeclNameKind::LiteralOperator => {
                "operator"
            }
            _ => "",
        };
        self.about_text(d, role, loc, decl, text)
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
        if self.in_unwritten_use() {
            return d.no_written_subject();
        }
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::Ast;
    use kiln_ast::types::TypeContext;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use crate::Sema;
    use crate::target::{Arch, Target};

    /// The written-name guard never passes on an empty expected name (a
    /// name with no token to check: a constructor's, a destructor's), at
    /// any token; a written name still passes (spec/diag.md §10.6).
    #[test]
    fn written_at_empty_is_never_written() {
        let src = "c operator f";
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let target = Target::for_arch(Arch::X86_64);
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.types.clone()));
        let s = Sema::for_target(ast, &diags, target);
        for at in [0, 2, 11] {
            assert!(!s.written_at(sm.loc(file, at), ""), "empty name at {at}");
        }
        assert!(s.written_at(sm.loc(file, 0), "c"));
        assert!(s.written_at(sm.loc(file, 2), "operator"));
        assert!(!s.written_at(sm.loc(file, 0), "operator"));
    }
}
