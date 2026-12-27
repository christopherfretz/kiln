//! The parser side of the written-reference table (spec/ast.md §18,
//! WP-1930): an id-expression or member access notes the span of the
//! name it consumed ([`Parser::note_wname`]) and records it once its
//! expression is built ([`Parser::with_written_name`]). Callers test
//! [`kiln_sema::Sema::records_written_refs`] first, so recording off
//! costs one branch per site.

use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::names::DeclName;
use kiln_ast::written_refs::{
    RefMark, RefQualifier, RefRole, TID_FOLLOWED_BY_LPAREN, TID_IN_TEMPLATE_ARG, TID_OPERATOR_NAME,
    TID_QUALIFIED, TemplateIdContext, TemplateIdRecognitionId, WrittenRefId,
};
use kiln_ast::{DeclId, QualType};
use kiln_lex::Punct;
use kiln_sema::declspec::{Declarator, SpecialName};
use kiln_sema::{MeasuredName, TemplateIdCapture, TemplateIdRecordSite};
use kiln_source::{Loc, Span};

use crate::parser::{PExpr, Parser};

impl Parser<'_, '_> {
    /// The name being parsed began at `lo` and ended at the last token
    /// consumed, after qualifier `q`. It is measured now, while its
    /// tokens are the newest consumed: the entry is made once the
    /// expression is built, after a template argument list that may be
    /// long (`d::operator^<T>`, spec/ast.md §18.2.1, WP-4973).
    #[inline]
    pub(crate) fn note_wname(&mut self, lo: Loc, q: RefQualifier) {
        if self.s.records_written_refs() {
            let at = self.s.measure_written_name(Span::new(lo, self.prev_end()));
            self.wname = Some((at, q, Loc::INVALID));
        }
    }

    /// [`note_wname`](Self::note_wname) for a destructor name `~T`
    /// whose `~` is at `tilde` and class name at `lo` (spec/ast.md §18.11.2).
    pub(crate) fn note_wname_dtor(&mut self, tilde: Loc, lo: Loc, q: RefQualifier) {
        if self.s.records_written_refs() {
            let at = self.s.measure_written_name(Span::new(lo, self.prev_end()));
            self.wname = Some((at, q, tilde));
        }
    }

    /// Collects selection attempts raised by a member-access sema call (never
    /// across qualifier or template-argument parsing) for attachment to the
    /// enclosing [`Self::with_written_name`] row.
    #[inline]
    pub(crate) fn collect_wname_attempts<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let collecting = self.s.push_attempt_collector();
        let res = f(self);
        if collecting {
            let attempts = self.s.pop_attempt_collector();
            self.push_wname_attempts(attempts);
        }
        res
    }

    /// Appends already-collected selection attempts (for example from a
    /// destructor template-id's own resolution) for attachment to the
    /// enclosing [`Self::with_written_name`] row.
    #[inline]
    pub(crate) fn push_wname_attempts(&mut self, attempts: kiln_sema::AttemptBuf) {
        for a in attempts {
            if !self.wname_attempts.contains(&a) {
                self.wname_attempts.push(a);
            }
        }
    }

    /// Runs `f` (an id-expression or member access parse) and records the
    /// name it noted with the expression it built; the site of an
    /// enclosing parse is kept across it.
    pub(crate) fn with_written_name(
        &mut self,
        role: RefRole,
        f: impl FnOnce(&mut Self) -> PExpr,
    ) -> PExpr {
        let outer = self.wname.take();
        let outer_role = self.wname_role.take();
        let outer_attempts = std::mem::take(&mut self.wname_attempts);
        let outer_tid = self.wname_tid.take();
        let outer_dtor_qual = std::mem::take(&mut self.wname_dtor_qual);
        let r = f(self);
        let member = role == RefRole::Member;
        let role = self.wname_role.take().unwrap_or(role);
        let attempts = std::mem::replace(&mut self.wname_attempts, outer_attempts);
        let tid = self.wname_tid.take();
        let dtor_qual = std::mem::replace(&mut self.wname_dtor_qual, outer_dtor_qual);
        let mut recorded = None;
        if let Some((at, q, tilde)) = self.wname.take()
            && let Some(id) = self.s.note_written_name(r, at, role, q, member)
        {
            recorded = Some((id, at.written.lo));
            self.s.link_template_id_expr_entry(tid, id, r);
            if tilde.is_valid() {
                self.s.ast.written_refs.set_tilde(id, tilde);
                self.s.note_written_dtor_type(r, id, at, q, tilde);
            }
        }
        if dtor_qual != RefQualifier::NONE {
            self.s.note_written_pseudo_dtor(r, dtor_qual, recorded.map(|(id, _)| id));
        }
        if !attempts.is_empty() {
            if let Some((id, head)) = recorded {
                self.s.attach_selection_attempts(
                    kiln_sema::performer::Performer::written_expr(id, head),
                    attempts,
                );
            } else {
                self.s.propagate_selection_attempts(attempts);
            }
        }
        self.wname = outer;
        self.wname_role = outer_role;
        self.wname_tid = outer_tid;
        r
    }

    /// Commits a captured template-id recognition record once its
    /// `<template-argument-list>` has been parsed (`spec/ast.md` §18.18).
    /// Returns `None` without allocating when keys are off.
    #[allow(clippy::too_many_arguments, reason = "forwards template-id site metadata")]
    pub(crate) fn record_template_id(
        &mut self,
        capture: Option<TemplateIdCapture>,
        name: Option<DeclName>,
        name_span: Span,
        (langle, rangle): (Loc, Loc),
        context: TemplateIdContext,
        qualified: bool,
        is_operator: bool,
    ) -> Option<TemplateIdRecognitionId> {
        let capture = capture?;
        let mut flags = 0u8;
        if qualified {
            flags |= TID_QUALIFIED;
        }
        if self.at(Punct::LParen) {
            flags |= TID_FOLLOWED_BY_LPAREN;
        }
        if !self.greater_is_op {
            flags |= TID_IN_TEMPLATE_ARG;
        }
        if is_operator {
            flags |= TID_OPERATOR_NAME;
        }
        self.s.record_template_id_recognition(
            Some(capture),
            TemplateIdRecordSite { name, name_span, langle, rangle, context, flags },
        )
    }

    /// Records the type or template name written at `name` (one token,
    /// or the tokens of the name) with qualifier `q`, naming `ty` (the
    /// template `tmpl` for a template name; spec/ast.md §18.4). Callers
    /// test [`kiln_sema::Sema::records_written_refs`] first.
    pub(crate) fn note_type_name(
        &mut self,
        name: Span,
        q: RefQualifier,
        ty: Option<QualType>,
        tmpl: Option<DeclId>,
        role: RefRole,
    ) -> Option<kiln_sema::performer::TypeHead> {
        if let Some(id) = self.s.note_written_type(name, ty, tmpl, role, q) {
            self.last_tname = Some(id);
            return Some(kiln_sema::performer::TypeHead::written(id, name.lo));
        }
        None
    }

    /// Records the unqualified type name at `name` (role `type`).
    pub(crate) fn note_unqualified_type_name(
        &mut self,
        name: Span,
        ty: QualType,
    ) -> Option<kiln_sema::performer::TypeHead> {
        if self.s.records_written_refs() {
            return self.note_type_name(name, RefQualifier::NONE, Some(ty), None, RefRole::Type);
        }
        None
    }

    /// The outermost type name recorded since `m` becomes the name of a
    /// base-specifier or mem-initializer-id (`role`).
    pub(crate) fn rerole_type_name(&mut self, m: Option<RefMark>, role: RefRole) -> bool {
        if let (Some(m), Some(id)) = (m, self.last_tname)
            && id.index() >= m.entries as usize
            && self.s.records_written_refs()
        {
            self.s.ast.written_refs.set_role(id, role);
            return true;
        }
        false
    }

    /// The one token starting at `lo`, as a span.
    pub(crate) fn token_span_at(&self, lo: Loc) -> Span {
        Span::new(lo, self.s.token_end_of(lo).unwrap_or(lo))
    }

    /// Records the declarator-id of declarator `d`, which declared `decl`
    /// (stage 3, spec/ast.md §18.4), when it names something declared
    /// elsewhere: a deduction guide's template name (`template`), the
    /// template of an explicit specialization or instantiation, or the
    /// member of a class template specialization one instantiates
    /// (`spec-target`), the earlier declaration a friend function
    /// redeclares (`elaborated`) or another declarator-id redeclares
    /// (`redecl`). A first declaration's own name is not recorded. Callers
    /// run it before the declaration claims its names. Returns the recorded
    /// `WrittenRefId`, if any.
    pub(crate) fn note_declarator_ref(
        &mut self,
        decl: Option<DeclId>,
        d: &Declarator,
    ) -> Option<kiln_sema::performer::TypeHead> {
        if !self.s.records_written_refs() {
            return None;
        }
        // The entry takes the redeclaration lookup's mark (spec/ast.md
        // §18.17.1).
        self.s.begin_declarator_ref(d.name_loc());
        let id = self.note_declarator_ref_entry(decl, d);
        self.s.end_declarator_ref();
        id
    }

    #[allow(
        clippy::too_many_lines,
        reason = "records declarator-id written refs across conversion, operator, destructor, and template names"
    )]
    fn note_declarator_ref_entry(
        &mut self,
        decl: Option<DeclId>,
        d: &Declarator,
    ) -> Option<kiln_sema::performer::TypeHead> {
        let instantiation = self.s.explicit_inst_named();
        if d.id_recorded {
            // A template-id's template name, recorded with lookup's first
            // template: an explicit specialization or instantiation names
            // the one it matched (a friend's is patched by sema, which
            // matches it).
            let id = d.id_ref?;
            let head = kiln_sema::performer::TypeHead::written(id, d.id_ref_loc);
            if let Some(declared) = decl.or(instantiation) {
                self.s.ast.written_refs.set_declared(id, declared);
            }
            if d.friend {
                return Some(head);
            }
            let t = self.s.ast.written_refs.take_inst_target(d.name_loc()).or_else(|| {
                let x = decl?;
                self.s.ast.spec_info(x).map(|(_, i)| i.template)
            });
            if let Some(t) = t {
                self.s.note_written_spec_template(id, t);
            }
            return Some(head);
        }
        let range = match d.special {
            Some((SpecialName::DeductionGuide(t), l)) => {
                let r = self.token_span_at(l);
                return self
                    .s
                    .note_written_decl_name(
                        r,
                        Some(t),
                        RefRole::Template,
                        RefQualifier::NONE,
                        false,
                    )
                    .map(|id| kiln_sema::performer::TypeHead::written(id, r.lo));
            }
            Some((SpecialName::Constructor(_), l)) => self.token_span_at(l),
            Some((SpecialName::Destructor(_), _)) if d.dtor_name.is_valid() => {
                self.token_span_at(d.dtor_name)
            }
            Some(_) if d.id_span.lo.is_valid() => d.id_span,
            Some(_) => return None,
            None => match d.name {
                Some((_, l)) => self.token_span_at(l),
                None => return None,
            },
        };
        // A name of more than one token (an operator-function-id,
        // literal-operator-id or conversion-function-id) as measured when
        // the parser finished it, before the parameters and body
        // (spec/ast.md §18.2.1, WP-4973); one token is measured from its
        // text, wherever the window is.
        let range = match d.id_written {
            Some(w) if w.written == range => w,
            _ => self.s.measure_written_name(range),
        };
        // The `~` of a destructor's declarator-id (§18.11.2).
        let tilde = match d.special {
            Some((SpecialName::Destructor(_), l)) if d.dtor_name.is_valid() => Some(l),
            _ => None,
        };
        let qualified = d.id_link != RefQualifier::NONE;
        let friend = d.friend;
        // An explicit instantiation declares nothing; sema says what it
        // named ([temp.explicit]/3).
        if let Some(t) = self.s.ast.written_refs.take_inst_target(d.name_loc()).or(instantiation) {
            let id = self.s.note_written_decl_name_at(
                range,
                Some(t),
                RefRole::SpecTarget,
                d.id_link,
                false,
            );
            if let (Some(id), Some(declared)) = (id, instantiation) {
                self.s.ast.written_refs.set_declared(id, declared);
            }
            self.note_decl_tilde(id, tilde);
            return id.map(|id| kiln_sema::performer::TypeHead::written(id, range.written.lo));
        }
        let Some(decl) = decl else {
            // A qualified declarator-id that named nothing (diagnosed).
            if qualified && !d.dropped {
                let dep = d.qualifier.is_some_and(|q| self.s.is_dependent_ctx(q));
                let id =
                    self.s.note_written_decl_name_at(range, None, RefRole::Redecl, d.id_link, dep);
                self.note_decl_tilde(id, tilde);
                return id.map(|id| kiln_sema::performer::TypeHead::written(id, range.written.lo));
            }
            return None;
        };
        let ast = &self.s.ast;
        let target = if ast.decls.get(decl).kind() == DeclKind::Friend {
            match self.friend_declarator_target(decl, d, range, tilde) {
                Ok(t) => t,
                Err(id) => {
                    return id
                        .map(|id| kiln_sema::performer::TypeHead::written(id, range.written.lo));
                }
            }
        } else {
            decl
        };
        let ast = &self.s.ast;
        let spec = ast.spec_info(target).map(|(_, i)| i.template);
        // A declarative name names its entity's key (`Ast::entity_key`).
        let first = ast.entity_key(target);
        let (entity, role) = if let Some(t) = spec {
            let friend_role = kiln_sema::Sema::deduced_friend_rows().0;
            (Some(t), if friend { friend_role } else { RefRole::SpecTarget })
        } else if qualified || first != target {
            let role = if friend { RefRole::Elaborated } else { RefRole::Redecl };
            (Some(first).filter(|&f| f != target), role)
        } else {
            return None;
        };
        let dep = entity.is_none() && d.qualifier.is_some_and(|q| self.s.is_dependent_ctx(q));
        let id = self.s.note_written_decl_name_at(range, entity, role, d.id_link, dep);
        if let Some(id) = id {
            self.s.ast.written_refs.set_declared(id, decl);
        }
        self.note_decl_tilde(id, tilde);
        id.map(|id| kiln_sema::performer::TypeHead::written(id, range.written.lo))
    }

    /// The declaration the declarator-id of friend `decl` (declarator
    /// `d`, written at `range`) redeclares, for `note_declarator_ref`;
    /// `Err(id)` when its entry is recorded here (a friend matched per
    /// specialization or kept with its type only) or there is none.
    fn friend_declarator_target(
        &mut self,
        decl: DeclId,
        d: &Declarator,
        range: MeasuredName,
        tilde: Option<Loc>,
    ) -> Result<DeclId, Option<WrittenRefId>> {
        let qualified = d.id_link != RefQualifier::NONE;
        let ast = &self.s.ast;
        // A friend matched per specialization names its row's candidate
        // (spec/ast.md §23.3): one source of truth.
        let (entity, dep) = if let Some(r) = ast.decls.friend_form_row(decl)
            && r.flags.contains(kiln_ast::friend_form::FriendFormFlags::DEPENDENT)
            && qualified
        {
            (r.entity.map(|e| ast.entity_key(e)), true)
        } else {
            match ast.decls.friend_target(decl) {
                FriendTarget::Decl(t) => return Ok(t),
                // A qualified friend kept with its type only: a member of
                // every specialization of a class template
                // ([temp.friend]/5) or of a dependent class.
                FriendTarget::Type { .. } if qualified => {
                    self.s.written_friend_type_target(decl, d)
                }
                FriendTarget::Type { .. } => return Err(None),
            }
        };
        let id =
            self.s.note_written_decl_name_at(range, entity, RefRole::Elaborated, d.id_link, dep);
        if let Some(id) = id {
            self.s.ast.written_refs.set_declared(id, decl);
            if dep {
                self.s.note_written_deduced_friend(id, decl);
            }
        }
        self.note_decl_tilde(id, tilde);
        Err(id)
    }

    fn note_decl_tilde(&mut self, id: Option<WrittenRefId>, tilde: Option<Loc>) {
        if let (Some(id), Some(t)) = (id, tilde) {
            self.s.ast.written_refs.set_tilde(id, t);
        }
    }
}
