//! Reflection syntax, `-freflection` only (WP-267 spike; P2996R13
//! [expr.reflect], [basic.splice]; spec/parse.md "Reflection tokens"):
//! the reflect operator `^^` and the type splice `[: r :]`. Without the
//! flag the lexer never forms `^^`, `[:` or `:]`, so none of this runs.

use kiln_lex::{Punct, TokKind};

use crate::keywords::Kw;
use crate::parser::{PExpr, Parser, is_template_class};
use crate::tentative::TypeIdContext;
use kiln_ast::written_refs::{RefQualifier, RefRole};
use kiln_ast::{ExprId, QualType};
use kiln_diag::DiagId;
use kiln_sema::DeclSite;
use kiln_sema::ReflectName;
use kiln_sema::decl::NameClass;
use kiln_sema::performer::{TypeHead, TypeHeadRow};
use kiln_sema::templ::actions::TemplateIdRef;
use kiln_sema::using::Qualifier;
use kiln_source::Loc;

impl Parser<'_, '_> {
    /// Marks the entry of the type-specifier `head` names as the name of a
    /// `^^` operand (spec/ast.md §18.4.1).
    fn mark_reflect_type_name(&mut self, head: Option<TypeHead>) {
        if let Some(TypeHeadRow::Written(id)) = head.map(|h| h.row) {
            self.s.mark_reflect_operand(Some(id));
        }
    }

    /// `^^ ::` / `^^ type-id` / `^^ reflection-name` / `^^ id-expression`
    /// ([expr.reflect]/1), at `^^`. A type-id wins when the operand can be
    /// one ([expr.reflect]/6); a template-name not followed by `<` names
    /// the template (/5); a template-id that is not a type names the
    /// variable or function specialization (/7).
    pub(crate) fn parse_reflect_expr(&mut self) -> PExpr {
        self.s.ast.written_refs.note_instantiation_gap();
        let loc = self.bump().span.lo;
        if self.at_reflect_global() {
            self.bump();
            let end = self.prev_end();
            return Some(self.s.act_on_reflect_global(loc, end));
        }
        // An operand that can be a type-id is one (as a trailing return
        // type: an ambiguous declarator such as `void (*)(int)` tips to it),
        // unless it is a bare template-name.
        let ahead = self.reflect_lookahead();
        if ahead.is_none()
            && !self.reflect_computed_scope_special_name()
            && self.is_cxx_type_id_at(self.pos(), TypeIdContext::InTrailingReturnType).0
        {
            let (ty, head) = self.parse_type_id_into_headed(None, DeclSite::Reflect)?;
            self.mark_reflect_type_name(head);
            let end = self.prev_end();
            return Some(self.s.act_on_reflect_type(ty, loc, end));
        }
        let operand = self.tok().span.lo;
        let qual = self.parse_nested_name_nns().ok()?;
        // `^^T::template m<U>` ([temp.names]/5), and the reflection-name
        // `^^nns template m` ([expr.reflect]/1-2: m shall denote a
        // template) after any qualifier.
        let dependent = qual.filter(|q| self.s.is_dependent_ctx(q.ctx));
        // The operand's written-reference entry (spec/ast.md §18.4.1).
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let template_kw = if qual.is_some() { self.eat_kw(Kw::Template) } else { None };
        let Some(name) = self.ident() else {
            return self.parse_reflect_special_name(
                loc,
                operand,
                (qual, link),
                dependent,
                template_kw,
            );
        };
        let name_loc = self.bump().span.lo;
        let written = self.reflect_name(name_loc, link);
        if let (Some(q), Some(_), None) = (qual, template_kw, dependent)
            && !self.s.names_template(name, Some(q.ctx))
        {
            return Some(self.s.reflect_template_kw_non_template(q, name, written, name_loc, loc));
        }
        // `^^S::S` names the constructors ([class.qual]/2): an overload
        // set, never the injected-class-name.
        if ahead == Some(ReflectAhead::Constructor) {
            self.s.note_written_reflect_unresolved(written);
            return Some(self.s.reflect_overload_set(name_loc, loc));
        }
        if let Some(q) = dependent {
            let targs = self.reflect_dependent_targs(template_kw).ok()?;
            let end = self.prev_end();
            let name = kiln_ast::names::DeclName::ident(name);
            return Some(self.s.act_on_reflect_dependent(
                (q.nns, q.loc),
                name,
                targs,
                template_kw,
                written,
                name_loc,
                loc,
                end,
            ));
        }
        if self.at(Punct::Less) {
            let class = self.s.classify_name(name, qual.map(|q| q.ctx));
            if is_template_class(class) {
                let cap =
                    self.s.capture_template_id_from_class(class, qual.map(|q| q.ctx), template_kw);
                let (res, attempts, angles) =
                    self.parse_template_id_rest_with_angles(class, name, name_loc);
                let tid = angles.and_then(|angles| {
                    self.record_template_id(
                        cap,
                        Some(kiln_ast::names::DeclName::ident(name)),
                        self.token_span_at(name_loc),
                        angles,
                        kiln_ast::written_refs::TemplateIdContext::Reflection,
                        qual.is_some(),
                        false,
                    )
                });
                if !attempts.is_empty() {
                    match res {
                        Ok(TemplateIdRef::Value(e)) => self.s.stash_expr_attempts(e, attempts),
                        _ => self.s.propagate_selection_attempts(attempts),
                    }
                }
                let mut r = res.ok()?;
                // The whole overload set the name finds, not just the
                // template classification picked ([over.over]/3).
                if let TemplateIdRef::Overload(e) = r {
                    let e = self.s.widen_function_template_id(e, name, qual.map(|q| q.ctx));
                    if let Some(q) = qual {
                        self.s.set_template_id_begin(e, operand, name_loc);
                        self.s.set_template_id_qualifier(e, q.nns);
                    }
                    r = TemplateIdRef::Overload(e);
                } else if let TemplateIdRef::Value(e) = r {
                    if let NameClass::VarTemplate(d) = class {
                        self.s.note_var_template_id_shadow(e, name, qual.map(|q| q.ctx), d);
                    }
                    if let Some(q) = qual {
                        // A variable template-id keeps its qualifier as an
                        // expression's does: `^^ns::v<T>` and `^^v<T>` are
                        // different dependent operands, in the signature's
                        // profile and its mangling (WP-1250).
                        self.s.set_template_id_begin(e, operand, name_loc);
                        self.s.set_template_id_qualifier(e, q.nns);
                    }
                }
                self.note_reflect_template_id(r, written, tid, name_loc);
                let end = self.prev_end();
                return Some(self.s.act_on_reflect_template_id(r, name_loc, loc, end));
            }
        }
        let end = self.prev_end();
        Some(self.s.act_on_reflect_name(qual, name, written, name_loc, loc, end))
    }

    /// Whether `^^::` ([expr.reflect]/4) is here, after the `^^`: nothing
    /// that continues a qualified name follows the `::`.
    fn at_reflect_global(&self) -> bool {
        self.at(Punct::ColonColon)
            && !matches!(self.tok_at(self.pos() + 1).kind, TokKind::Identifier(_))
            && !matches!(Self::punct_of(self.tok_at(self.pos() + 1)), Some(Punct::Tilde))
    }

    /// Records the operand name `written` (at `name_loc`) of the
    /// template-id `r`, whose recognition record is `tid`.
    fn note_reflect_template_id(
        &mut self,
        r: TemplateIdRef,
        written: Option<ReflectName>,
        tid: Option<kiln_ast::written_refs::TemplateIdRecognitionId>,
        name_loc: Loc,
    ) {
        let Some(ReflectName { q, .. }) = written else { return };
        match r {
            TemplateIdRef::Overload(e) | TemplateIdRef::Value(e) => {
                self.s.note_written_reflect_expr(e, written, tid);
            }
            TemplateIdRef::Type(t) => {
                let at = self.token_span_at(name_loc);
                let head = self.note_type_name(at, q, Some(t), None, RefRole::Template);
                self.mark_reflect_type_name(head);
            }
        }
    }

    /// The operand name that began at `lo` and ended at the last token
    /// consumed, after qualifier `q`, for its written-reference entry;
    /// `None` when none are recorded.
    #[inline]
    fn reflect_name(&self, lo: Loc, q: RefQualifier) -> Option<ReflectName> {
        self.s.records_written_refs().then(|| ReflectName {
            at: self.s.measure_written_name(kiln_source::Span::new(lo, self.prev_end())),
            q,
        })
    }

    /// After `^^ nns`, an operand that is not an identifier: an operator-,
    /// literal-operator- or conversion-function-id, an operator template-id,
    /// or a destructor name ([expr.reflect]/7), else the bad-operand error.
    fn parse_reflect_special_name(
        &mut self,
        loc: Loc,
        operand: Loc,
        (qual, link): (Option<Qualifier>, RefQualifier),
        dependent: Option<Qualifier>,
        template_kw: Option<Loc>,
    ) -> PExpr {
        if self.at_kw(Kw::Operator) {
            let nl = self.loc();
            let (name, conv_written) = self.parse_operator_function_name_written()?;
            let written = self.reflect_name(nl, link);
            if let Some(q) = dependent {
                let targs = self.reflect_dependent_targs(template_kw).ok()?;
                let end = self.prev_end();
                let r = self.s.act_on_reflect_dependent(
                    (q.nns, q.loc),
                    name,
                    targs,
                    template_kw,
                    written,
                    nl,
                    loc,
                    end,
                );
                if let Some(ty) = conv_written {
                    self.s.note_conv_written_type(r, ty);
                }
                return Some(r);
            }
            // `^^ns::operator== <int>`, `^^operator""_x<'1'>`: an
            // operator- or literal-operator-id template-id ([temp.names]/1)
            // names the specialization its arguments select, as an
            // identifier template-id does (/7, [over.over]/3).
            if self.at_operator_template_args(name, qual, None) {
                let name_span = kiln_source::Span::new(nl, self.prev_end());
                let cap =
                    self.s.capture_template_id_operator(name, qual.map(|q| q.ctx), template_kw);
                let (args, langle, rangle) = self.parse_template_arg_list()?;
                let tid = self.record_template_id(
                    cap,
                    Some(name),
                    name_span,
                    (langle, rangle),
                    kiln_ast::written_refs::TemplateIdContext::Reflection,
                    qual.is_some(),
                    true,
                );
                let ctx = qual.map(|q| q.ctx);
                let e = self.s.act_on_operator_template_id(name, &args, nl, ctx, false);
                if let Some(q) = qual {
                    self.s.set_template_id_begin(e, operand, nl);
                    self.s.set_template_id_qualifier(e, q.nns);
                }
                self.s.note_written_reflect_expr(e, written, tid);
                let end = self.prev_end();
                let r = TemplateIdRef::Overload(e);
                return Some(self.s.act_on_reflect_template_id(r, nl, loc, end));
            }
            let end = self.prev_end();
            let r = self.s.act_on_reflect_dn(qual, name, written, nl, loc, end);
            if let Some(ty) = conv_written {
                self.s.note_conv_written_type(r, ty);
            }
            return Some(r);
        }
        if self.at(Punct::Tilde) {
            let tilde = self.bump().span.lo;
            let Some(name) = self.ident() else {
                self.error_here(DiagId::parse_destructor_tilde_identifier);
                return None;
            };
            let nl = self.bump().span.lo;
            let written = self.reflect_name(nl, link);
            let end = self.prev_end();
            return Some(self.s.act_on_reflect_destructor(
                qual,
                name,
                written,
                (tilde, nl),
                loc,
                end,
            ));
        }
        let bad = self.s.reflect_bad_operand(operand, loc);
        // A literal or parenthesized operand is consumed whole, so the
        // rest of the expression parses ([expr.reflect]/1 has no such
        // form; `^^(x)` and `^^42` are one error each).
        if qual.is_none()
            && (self.at(Punct::LParen)
                || matches!(
                    self.tok().kind,
                    TokKind::PpNumber
                        | TokKind::CharLit(_)
                        | TokKind::StringLit(_)
                        | TokKind::RawStringLit(_)
                ))
        {
            let _ = self.parse_primary_expr();
        }
        Some(bad)
    }

    /// The template arguments after `^^T::template m` (none without the
    /// `template` keyword: `<` is then the less-than operator).
    fn reflect_dependent_targs(
        &mut self,
        template_kw: Option<Loc>,
    ) -> Result<Option<kiln_ast::ArgListId>, ()> {
        if template_kw.is_none() || !self.at(Punct::Less) {
            return Ok(None);
        }
        let (args, _, _) = self.parse_template_arg_list().ok_or(())?;
        Ok(Some(self.s.ast.types.arg_list(&args)))
    }

    /// At a computed nested-name-specifier (`decltype(e)::`, `T...[i]::`,
    /// `[: r :]::`, [expr.prim.id.qual]/1) whose qualified name ends in an
    /// operator-, literal-operator- or conversion-function-id or a
    /// destructor name (`^^decltype(a)::operator()`, `^^Ts...[0]::~X`):
    /// the operand is an id-expression ([expr.reflect]/1, /7), never a
    /// type-id. The scope is not parsed ahead here, so the type-id test
    /// alone cannot tell (it sees an unknown scope; WP-1660).
    fn reflect_computed_scope_special_name(&self) -> bool {
        let Some(cc) = self.decltype_scope_end(self.pos()) else { return false };
        let mut i = cc + 1;
        loop {
            if self.kw_of(self.tok_at(i)) == Some(Kw::Template) {
                i += 1;
            }
            if self.kw_of(self.tok_at(i)) == Some(Kw::Operator)
                || Self::punct_of(self.tok_at(i)) == Some(Punct::Tilde)
            {
                return true;
            }
            if self.ident_of(self.tok_at(i)).is_none() {
                return false;
            }
            i += 1;
            if Self::punct_of(self.tok_at(i)) == Some(Punct::Less) {
                match self.skip_template_args(i) {
                    Some((close, false)) => i = close + 1,
                    _ => return false,
                }
            }
            if Self::punct_of(self.tok_at(i)) != Some(Punct::ColonColon) {
                return false;
            }
            i += 1;
        }
    }

    /// At `name` / `nns name` not followed by `<`: whether it names a
    /// template itself (its reflection, never a type-id) or, as
    /// `nns C::C`, the constructors of class `C`.
    fn reflect_lookahead(&self) -> Option<ReflectAhead> {
        let mut i = self.pos();
        let mut ctx = None;
        if Self::punct_of(self.tok_at(i)) == Some(Punct::ColonColon) {
            ctx = Some(self.s.ast.tu);
            i += 1;
        }
        loop {
            // `nns template name` not followed by `<`: the
            // reflection-name form ([expr.reflect]/1), never a type-id
            // (the parse checks that `name` denotes a template).
            if ctx.is_some()
                && self.kw_of(self.tok_at(i)) == Some(Kw::Template)
                && matches!(self.tok_at(i + 1).kind, TokKind::Identifier(_))
                && !matches!(
                    Self::punct_of(self.tok_at(i + 2)),
                    Some(Punct::Less | Punct::ColonColon)
                )
            {
                return Some(ReflectAhead::Template);
            }
            let TokKind::Identifier(name) = self.tok_at(i).kind else { return None };
            let next = Self::punct_of(self.tok_at(i + 1));
            if next == Some(Punct::ColonColon) {
                // Only plain namespace / class qualifiers are followed.
                ctx = Some(self.s.lookup_nested_ctx(name, ctx)?);
                i += 2;
                continue;
            }
            if next == Some(Punct::Less) {
                // `C<args>::` (a class template specialization as a
                // qualifier, [expr.reflect]/1, [temp.names]/1): what
                // follows is looked up in the template's pattern, for
                // this lookahead only.
                let pattern = self.s.class_template_pattern(name, ctx)?;
                let (close, split) = self.skip_template_args(i + 1)?;
                if split || Self::punct_of(self.tok_at(close + 1)) != Some(Punct::ColonColon) {
                    return None;
                }
                ctx = Some(pattern);
                i = close + 2;
                continue;
            }
            if let Some(c) = ctx
                && self.s.is_class_named(c, name)
            {
                return Some(ReflectAhead::Constructor);
            }
            if self.s.names_template(name, ctx) {
                return Some(ReflectAhead::Template);
            }
            // A reflection-name (nothing continues it as a type-id) that
            // lookup finds through a using-declarator: /5.1 decides
            // before the type-id form does (/5, /6), so a type-name found
            // that way is the using-declarator error too.
            let ends =
                !matches!(
                    Self::punct_of(self.tok_at(i + 1)),
                    Some(
                        Punct::Star
                            | Punct::Amp
                            | Punct::AmpAmp
                            | Punct::LParen
                            | Punct::LSquare
                            | Punct::Ellipsis
                    )
                ) && !matches!(self.kw_of(self.tok_at(i + 1)), Some(Kw::Const | Kw::Volatile));
            return (ends && self.s.names_using_declarator(name, ctx))
                .then_some(ReflectAhead::UsingName);
        }
    }

    /// True at `[:` (only ever lexed under `-freflection`).
    pub(crate) fn at_splice(&self) -> bool {
        self.tok().kind == TokKind::Punct(Punct::SpliceOpen)
    }

    /// The token index just past the `:]` closing the `[:` at token
    /// index `i`, when `i` is a `[:` (lookahead; nested splices balance).
    pub(crate) fn splice_end(&self, i: usize) -> Option<usize> {
        if Self::punct_of(self.tok_at(i)) != Some(Punct::SpliceOpen) {
            return None;
        }
        let mut depth = 0usize;
        let mut j = i;
        loop {
            let t = self.tok_at(j);
            match Self::punct_of(t) {
                Some(Punct::SpliceOpen) => depth += 1,
                Some(Punct::SpliceClose) => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ if t.kind == TokKind::Eof => return None,
                _ => {}
            }
            j += 1;
        }
    }

    /// The token index past the splice-specialization-specifier
    /// `[: r :] < args >` at token `i` (past `[: r :]` when no `<`
    /// follows): lookahead for a type position.
    pub(crate) fn splice_spec_end(&self, i: usize) -> Option<usize> {
        let after = self.splice_end(i)?;
        if Self::punct_of(self.tok_at(after)) != Some(Punct::Less) {
            return Some(after);
        }
        self.skip_template_args(after).map(|(end, _)| end + 1)
    }

    /// `[: constant-expression :]` in a type position
    /// ([basic.splice], [dcl.type.splice]): the type the operand
    /// reflects, at `[:`. A `<` after it opens a template argument
    /// list (a type-only context or after `typename`, P2996
    /// [temp.names]/3): the specialization named.
    pub(crate) fn parse_splice_type(&mut self) -> Option<QualType> {
        let open = self.loc();
        let (e, close) = self.parse_splice_specifier()?;
        if self.at(Punct::Less) {
            let cap = self.s.capture_template_id_fixed(
                kiln_ast::written_refs::TemplateIdRecognitionBasis::SpliceTemplate,
            );
            let (args, l, r) = self.parse_template_arg_list()?;
            let _ = self.record_template_id(
                cap,
                None,
                kiln_source::Span::new(open, close),
                (l, r),
                kiln_ast::written_refs::TemplateIdContext::Reflection,
                false,
                false,
            );
            return self.s.act_on_splice_template_type(e, &args, open, r);
        }
        self.s.act_on_splice_type(e, open, close)
    }

    /// The splice-specifier `[: constant-expression :]` at `[:`
    /// ([basic.splice]): its operand and the `:]` location. `None` after
    /// an error (the `:]` is consumed when present).
    pub(crate) fn parse_splice_specifier(&mut self) -> Option<(ExprId, Loc)> {
        self.s.ast.written_refs.note_instantiation_gap();
        let open = self.bump().span.lo;
        let e = self.without_base_type_name(|p| p.with_greater_op(true, Self::parse_constant_expr));
        let close = self.expect_closing(Punct::SpliceClose, Punct::SpliceOpen, open);
        Some((e?, close))
    }

    /// [`Parser::parse_splice_specifier`]'s operand alone.
    pub(crate) fn parse_splice_operand(&mut self) -> Option<ExprId> {
        self.parse_splice_specifier().map(|(e, _)| e)
    }

    /// The splice-expression `[: r :]` at `[:` ([expr.prim.splice]); a
    /// `<` after a frozen operand that designates a template opens its
    /// argument list ([`kiln_sema::Sema::splice_names_template`]).
    pub(crate) fn parse_splice_expr(&mut self) -> Option<ExprId> {
        let open = self.loc();
        let (e, close) = self.parse_splice_specifier()?;
        if self.at(Punct::Less) && self.s.splice_names_template(e) {
            // [temp.names]/3: without `template` the `<` is less-than
            // and the splice designating a template is ill-formed
            // ([expr.prim.splice]/2.7); diagnosed, then read as the
            // template argument list GCC 16.1 also recovers with.
            self.s.missing_splice_template_kw(e);
            return self.parse_splice_template_args(e, open, open);
        }
        Some(self.s.act_on_splice_expr(e, false, open, close))
    }

    /// The splice-expression `template [: r :]` or
    /// `template [: r :] < args >` at `template` ([expr.prim.splice]/3,
    /// P2996): a function template's overload set, or the
    /// specialization of a variable template, concept or function
    /// template the template-id names.
    pub(crate) fn parse_template_splice_expr(&mut self) -> Option<ExprId> {
        let begin = self.bump().span.lo;
        let open = self.loc();
        let (e, close) = self.parse_splice_specifier()?;
        if self.at(Punct::Less) {
            return self.parse_splice_template_args(e, open, begin);
        }
        Some(self.s.act_on_splice_expr(e, true, open, close))
    }

    /// The `< args >` of the splice template-id whose splice operand is
    /// `e` (`open` its `[:`, `begin` its first token: `template` or
    /// `[:`): an overload set not called, directly or as the whole of a
    /// parenthesized callee (`(template [:r:]<A>)(x)`,
    /// [`Parser::template_id_is_callee`]), resolves to its single
    /// specialization ([over.over]).
    fn parse_splice_template_args(&mut self, e: ExprId, open: Loc, begin: Loc) -> Option<ExprId> {
        let cap = if begin == open {
            self.s.capture_template_id_fixed(
                kiln_ast::written_refs::TemplateIdRecognitionBasis::SpliceTemplate,
            )
        } else {
            self.s.capture_template_id_fixed(
                kiln_ast::written_refs::TemplateIdRecognitionBasis::ExplicitTemplateKeyword {
                    keyword_loc: begin,
                },
            )
        };
        let (args, l, r) = self.parse_template_arg_list()?;
        let _ = self.record_template_id(
            cap,
            None,
            kiln_source::Span::new(open, open),
            (l, r),
            kiln_ast::written_refs::TemplateIdContext::Reflection,
            false,
            false,
        );
        let x = self.s.act_on_splice_template_expr(e, &args, open, r);
        Some(if self.template_id_is_callee(begin) {
            x
        } else {
            self.s.resolve_single_template_id(x)
        })
    }
}

/// What [`Parser::reflect_lookahead`] found after `^^`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReflectAhead {
    /// A template-name not followed by `<`.
    Template,
    /// `nns C::C`.
    Constructor,
    /// A reflection-name lookup finds through a using-declarator
    /// ([expr.reflect]/5.1).
    UsingName,
}
