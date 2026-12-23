//! Statements ([stmt]; spec/parse.md §6).

use kiln_ast::attr::AttrKind;
use kiln_ast::decl::InitStyle;
use kiln_ast::stmt::{IfKind, StmtKind};
use kiln_ast::{DeclId, ExprId, StmtId};
use kiln_diag::DiagId;
use kiln_lex::{Punct, Std, TokKind};
use kiln_sema::{
    Chunk, DeclSpec, Declarator, DeclaratorContext, EmptyBodyStmt, ExpansionInit, RangeInit,
    ScopeKind, TypeSpecKind,
};
use kiln_source::Loc;

use crate::fp_pragma::FpAt;
use crate::keywords::Kw;
use crate::parser::Parser;

/// A parsed condition: the condition variable, if one was declared, and
/// the (unconverted) condition expression.
type Cond = (Option<DeclId>, ExprId);

impl Parser<'_, '_> {
    /// compound-statement ([stmt.block]). A function body shares the
    /// function's scope (`new_scope` false). Returns the statement and the
    /// location of the `}`.
    pub(crate) fn parse_compound(&mut self, new_scope: bool) -> (StmtId, Loc) {
        self.parse_compound_in(new_scope, false)
    }

    /// A compound statement; `stmt_expr`: it is a statement expression's
    /// body, whose statements are parsed in the `InStmtExpr` context.
    pub(crate) fn parse_compound_in(&mut self, new_scope: bool, stmt_expr: bool) -> (StmtId, Loc) {
        let lbrace = self.bump().span.lo;
        // A lead pending outside (a lambda in a template head's default
        // argument) waits for the block's end (spec/ast.md §19.3).
        let outer_lead = self.ext_lead.take();
        let saved_heads = stmt_expr.then(|| self.s.hide_open_heads());
        let saved_tmpl_kind = if stmt_expr { self.template_decl_kind.take() } else { None };
        if new_scope {
            self.s.push_scope(ScopeKind::Block);
        }
        // FP pragmas at the start apply to the compound statement
        // ([stmt.block]; C23 7.12.2/2), which restores the enclosing state
        // at its end.
        let fp_outer = self.s.fp_pragma_state();
        let eval_outer = self.fp_eval_pragma();
        self.take_fp_pragmas(FpAt::Compound);
        self.s.push_stmt_tag_frame();
        let mut stmts = Vec::new();
        self.parse_local_labels(&mut stmts);
        while !self.at(Punct::RBrace) && !self.at_eof() {
            self.take_unused_pragmas();
            self.in_stmt_expr = stmt_expr;
            if let Some(s) = self.parse_statement() {
                stmts.push(s);
            }
        }
        // Loop hints before the `}`: clang parses them and then finds no
        // statement.
        if let Some(h) = self.take_loop_hints() {
            let _ = self.loop_hint_attrs(h);
            self.expected_here("statement");
        }
        self.take_fp_pragmas(FpAt::Statement);
        self.take_unused_pragmas();
        let rbrace = self.expect_closing(Punct::RBrace, Punct::LBrace, lbrace);
        if new_scope {
            self.s.pop_scope();
        }
        self.note_fp_state();
        let fp = self.s.fp_pragma_state();
        self.s.set_fp_pragma_state(fp_outer);
        self.set_fp_eval_pragma(eval_outer);
        let block = self.s.act_on_compound_fp(&stmts, lbrace, rbrace, fp);
        let leftover_tags = self.s.pop_stmt_tag_frame();
        if !leftover_tags.is_empty() {
            self.s.attach_stmt_declared_classes(block, &leftover_tags);
        }
        self.s.check_empty_loop_bodies(&stmts);
        if let Some(h) = saved_heads {
            self.template_decl_kind = saved_tmpl_kind;
            self.s.restore_template_decl_state(&h);
        }
        self.ext_lead = outer_lead;
        (block, rbrace)
    }

    /// GNU local label declarations at the start of a block (clang
    /// `ParseCompoundStatementBody`): `__label__ name, name...;`, each a
    /// declaration statement of the new labels.
    fn parse_local_labels(&mut self, stmts: &mut Vec<StmtId>) {
        while let Some(at) = self.eat_kw(Kw::Label) {
            let mut decls = Vec::new();
            let mut names = Vec::new();
            loop {
                let Some(name) = self.ident() else {
                    self.expected_here("identifier");
                    break;
                };
                let span = self.bump().span;
                let l = self.s.act_on_local_label(name, span.lo);
                decls.push(l);
                names.push((l, span));
                if self.eat(Punct::Comma).is_none() {
                    break;
                }
            }
            let semi = self.eat(Punct::Semi);
            if semi.is_none() {
                self.s.error(DiagId::parse_expected_semi_declaration, self.prev_end());
            }
            self.ext_local_labels(&names, at);
            if !decls.is_empty() {
                let s = self.s.act_on_decl_stmt(&decls, at);
                self.record_stmt_end(s, semi);
                stmts.push(s);
            }
        }
    }

    /// A sub-statement in its own block scope ([stmt.pre]/1); a dropped
    /// statement becomes a null statement. A compound statement is that
    /// block itself, so it sits directly in the control statement's scope
    /// (clang's `InnerScope`, skipped before a `{`).
    fn parse_sub_statement(&mut self) -> StmtId {
        let loc = self.loc();
        let implicit = !self.at(Punct::LBrace);
        if implicit {
            self.s.push_scope(ScopeKind::Block);
        }
        let s = self.parse_statement();
        if implicit {
            self.s.pop_scope();
        }
        s.unwrap_or_else(|| self.s.act_on_null_stmt(loc))
    }

    /// A labeled statement's sub-statement: a label at the end of a block
    /// labels a null statement (C++23 [stmt.label]).
    fn parse_labeled_sub(&mut self, in_stmt_expr: bool) -> StmtId {
        let loc = self.loc();
        if self.reject_unused_pragmas_expected("expression") {
            return self.s.act_on_null_stmt(loc);
        }
        if self.at(Punct::RBrace) {
            return self.s.act_on_null_stmt(loc);
        }
        self.in_stmt_expr = in_stmt_expr;
        self.parse_statement().unwrap_or_else(|| self.s.act_on_null_stmt(loc))
    }

    /// Runs `f` with a fresh statement tag frame (WP-5596). Any block-scope
    /// elaborated tags still unclaimed when `f` returns attach to the returned
    /// statement (innermost statement), or re-queue into the enclosing frame if
    /// the statement was dropped.
    fn with_stmt_tag_frame(
        &mut self,
        f: impl FnOnce(&mut Self) -> Option<StmtId>,
    ) -> Option<StmtId> {
        self.s.push_stmt_tag_frame();
        let res = f(self);
        let tags = self.s.pop_stmt_tag_frame();
        if !tags.is_empty() {
            if let Some(s) = res {
                self.s.attach_stmt_declared_classes(s, &tags);
            } else {
                self.s.requeue_stmt_tags(tags);
            }
        }
        res
    }

    /// statement ([stmt.pre]). `None` if the statement was dropped after a
    /// syntax error.
    pub fn parse_statement(&mut self) -> Option<StmtId> {
        if !self.stack_ok() {
            return None;
        }
        self.take_fp_pragmas(FpAt::Statement);
        if self.reject_unused_pragmas_expected("expression") {
            return None;
        }
        self.with_stmt_tag_frame(|p| {
            // Loop-hint pragmas before the statement (clang
            // `ParsePragmaLoopHint`): attributes of it, before any `[[...]]`.
            let (mut hints, hints_at) = match p.take_loop_hints() {
                Some(h) => {
                    let at = h[0].start;
                    (p.loop_hint_attrs(h), at)
                }
                None => (Vec::new(), Loc::INVALID),
            };
            let s = p.parse_statement_hinted(&mut hints);
            if hints.is_empty() {
                return s;
            }
            // A statement with no other statement attributes.
            let s = s?;
            Some(p.s.act_on_attributed_stmt(&hints, s, hints_at, p.std))
        })
    }

    /// A statement after its loop hints `hints`: one with statement
    /// attributes takes the hints into its `AttributedStmt` (clearing
    /// `hints`).
    #[allow(clippy::too_many_lines, reason = "leading statement/decl/asm attribute dispatch")]
    fn parse_statement_hinted(&mut self, hints: &mut Vec<kiln_ast::AttrId>) -> Option<StmtId> {
        if self.at_attrs_before_asm() {
            let amark = self.s.ast.clause_extents.attr_mark();
            self.parse_asm_decl_attrs(true);
            let amark_end = self.s.ast.clause_extents.attr_mark();
            let s = self.parse_asm_statement()?;
            self.s.ast.clause_extents.bind_attrs_range(
                amark,
                amark_end,
                kiln_ast::clause_extents::AttrTarget::Stmt(s),
            );
            return Some(s);
        }
        if self.at_cxx11_attr()
            || self.at_kw(Kw::Alignas)
            || self.at_gnu_attr_null_stmt()
            || self.at_gnu_attr_before_using()
        {
            let amark = self.s.ast.clause_extents.attr_mark();
            let mut start = self.loc();
            let mut attrs = Vec::new();
            let dropped_using_alias =
                self.using_after_attrs(true).is_some_and(|u| self.at_using_alias_at(u));
            if dropped_using_alias {
                let first = self.loc();
                let mut cxx11_at = None;
                loop {
                    if self.at_kw(Kw::Attribute) {
                        self.parse_gnu_attr_seq_dropped();
                    } else if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
                        cxx11_at = Some(self.loc());
                        self.parse_cxx11_attr_seq_dropped(None);
                    } else {
                        break;
                    }
                }
                start = cxx11_at.unwrap_or(first);
            } else {
                let held = self.s.hold_unknown_attrs();
                let mark = self.s.held_attr_diag_mark();
                if self.at_kw(Kw::Attribute) {
                    self.parse_gnu_attr_seq(&mut attrs);
                    if self.at_attributed_using() {
                        start = self.loc();
                    }
                }
                self.parse_attributes(&mut attrs);
                if self.at_using_alias() {
                    self.s.discard_held_attr_diags_from(mark);
                }
                self.s.release_unknown_attrs(held);
            }
            let amark_end = self.s.ast.clause_extents.attr_mark();
            let using_alias = dropped_using_alias || self.at_using_alias();
            // Statement attributes are applied once the statement is
            // parsed (clang's `ProcessStmtAttributes`); `[[assume]]`,
            // `[[likely]]`, `[[unlikely]]` and `[[fallthrough]]` are kept
            // (spec/parse.md §6).
            if !using_alias
                && attrs.iter().any(|&a| {
                    matches!(
                        self.s.ast.attrs.get(a).kind,
                        AttrKind::ASSUME
                            | AttrKind::LIKELY
                            | AttrKind::UNLIKELY
                            | AttrKind::FALLTHROUGH
                            | AttrKind::MUSTTAIL
                    )
                })
            {
                let sub = self.parse_statement_after_attrs()?;
                let mut all = std::mem::take(hints);
                all.extend_from_slice(&attrs);
                let s = self.s.act_on_attributed_stmt(&all, sub, start, self.std);
                self.s.ast.clause_extents.bind_attrs_range(
                    amark,
                    amark_end,
                    kiln_ast::clause_extents::AttrTarget::Stmt(s),
                );
                return Some(s);
            }
            // Otherwise they appertain to a declaration's entities; on any
            // other statement they are errors (clang
            // `ProcessStmtAttributes`).
            let n = attrs.len();
            self.stmt_attrs = attrs.clone();
            self.stmt_attrs_loc = Some(start);
            let s = self.parse_statement_after_attrs()?;
            let asm = match self.s.ast.stmts.get(s).kind() {
                StmtKind::DeclStmt => {
                    self.s.act_on_decl_stmt_attrs(s, &attrs);
                    let list = self.s.ast.stmts.decl_stmt_decls(s);
                    let target = self
                        .s
                        .ast
                        .lists
                        .iter::<DeclId>(list)
                        .find(|&d| {
                            !matches!(
                                self.s.ast.decls.get(d).kind(),
                                kiln_ast::decl::DeclKind::CXXRecord
                                    | kiln_ast::decl::DeclKind::Enum
                            ) || self.s.ast.definition(d) == Some(d)
                        })
                        .or_else(|| self.s.ast.lists.iter::<DeclId>(list).next())
                        .map_or(
                            kiln_ast::clause_extents::AttrTarget::Stmt(s),
                            kiln_ast::clause_extents::AttrTarget::Decl,
                        );
                    self.s.ast.clause_extents.bind_attrs_range(amark, amark_end, target);
                    return Some(s);
                }
                StmtKind::LabelStmt => {
                    self.s.reject_annotations_in(&attrs, Some("a label"));
                    let label = self.s.ast.stmts.label_decl(s);
                    self.s.check_alignas_subject(label, &mut attrs);
                    self.s.ast.clause_extents.bind_attrs_range(
                        amark,
                        amark_end,
                        kiln_ast::clause_extents::AttrTarget::Stmt(s),
                    );
                    return Some(s);
                }
                StmtKind::GCCAsmStmt => true,
                _ => false,
            };
            if n > 0 {
                self.s.act_on_stmt_decl_attrs(&attrs, asm);
            }
            // WP-813: `[[clang::noinline]]`, `[[clang::always_inline]]`,
            // `[[clang::nomerge]]` and `[[clang::code_align]]` are also
            // statement attributes (on a declaration they stay the
            // declaration's).
            let stmt_attrs: Vec<kiln_ast::AttrId> = attrs
                .iter()
                .copied()
                .filter(|&a| {
                    matches!(
                        self.s.ast.attrs.get(a).kind,
                        AttrKind::NOINLINE
                            | AttrKind::ALWAYS_INLINE
                            | AttrKind::NOMERGE
                            | AttrKind::CODE_ALIGN
                    )
                })
                .collect();
            if !asm && !stmt_attrs.is_empty() {
                let mut all = std::mem::take(hints);
                all.extend_from_slice(&stmt_attrs);
                let wrapped = self.s.act_on_attributed_stmt(&all, s, start, self.std);
                self.s.ast.clause_extents.bind_attrs_range(
                    amark,
                    amark_end,
                    kiln_ast::clause_extents::AttrTarget::Stmt(wrapped),
                );
                return Some(wrapped);
            }
            self.s.ast.clause_extents.bind_attrs_range(
                amark,
                amark_end,
                kiln_ast::clause_extents::AttrTarget::Stmt(s),
            );
            return Some(s);
        }
        self.parse_statement_after_attrs()
    }

    /// A statement after its attribute-specifier-seq.
    /// [temp.pre]/2: a template-declaration appears only in namespace or
    /// class scope (clang 22 `CheckTemplateDeclScope`; clang 19 parses
    /// `template` as an expression). The declaration is skipped, as clang
    /// drops it.
    ///
    /// A function template definition there is clang 22's "function
    /// definition is not allowed here" at its body's `{` instead (clang
    /// `ParseSingleDeclarationAfterTemplate` rejects the definition before
    /// the declaration reaches `CheckTemplateDeclScope`); the definition
    /// is skipped through its body.
    fn block_scope_template(&mut self, loc: Loc) -> Option<StmtId> {
        if self.s.clang_compat >= 22 {
            if let Some(body) = self.block_template_function_body() {
                while self.pos() < body && !self.at_eof() {
                    self.bump();
                }
                let at = self.loc();
                self.s.error(DiagId::parse_function_definition_not_allowed, at);
                let end = self.skip_balanced(body).unwrap_or(body + 1);
                while self.pos() < end && !self.at_eof() {
                    self.bump();
                }
                return None;
            }
            self.s.error(DiagId::sema_template_outside_namespace_or_class, loc);
        } else {
            self.s.error(DiagId::parse_expected_expression, loc);
        }
        self.skip_statement();
        None
    }

    /// A namespace alias or an invalid namespace definition at block scope.
    /// For a definition, diagnose at the `{` and skip the body
    /// ([namespace.def.general]/2). If `{` is missing, parsing resumes there.
    fn block_scope_namespace(&mut self, lead_loc: Option<Loc>) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let mut attrs = Vec::new();
        if let Some((name, prefix_attr)) = self.parse_namespace_prefix_attrs(&mut attrs) {
            self.prohibit_attrs_at(lead_loc);
            let d = self.parse_namespace_alias_definition(name, prefix_attr)?;
            self.ext_finish(&[d], lead_loc.unwrap_or(loc));
            let s = self.s.act_on_decl_stmt(&[d], loc);
            self.record_stmt_end(s, self.prev_semi());
            return Some(s);
        }
        let mut named = false;
        if self.ident().is_some() {
            self.bump();
            named = true;
            while self.at(Punct::ColonColon) {
                self.bump();
                let _ = self.eat_kw(Kw::Inline);
                if self.ident().is_none() {
                    self.error_here(DiagId::parse_expected_namespace_name);
                    self.skip_statement();
                    return None;
                }
                self.bump();
            }
            self.parse_attributes(&mut attrs);
        }
        if !self.at(Punct::LBrace) {
            let what = if named { "'{'" } else { "identifier or '{'" };
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg(what);
            self.s.emit(d);
            return None;
        }
        self.error_here(DiagId::parse_namespace_nonnamespace_scope);
        let open = self.pos();
        let end = self.skip_balanced(open).unwrap_or(open + 1);
        while self.pos() < end && !self.at_eof() {
            self.bump();
        }
        None
    }

    /// `template` with no `<` at block scope: an explicit instantiation,
    /// which [temp.explicit]/3 allows only in namespace scope. clang 22
    /// (`ParseDeclarationStartingWithTemplate` at block scope) wants the
    /// template head's `<`; clang 19 reads an expression.
    fn block_scope_explicit_instantiation(&mut self, loc: Loc) {
        if self.s.clang_compat >= 22 {
            self.bump();
            let d = self.s.diag(DiagId::parse_expected_less_after, self.loc());
            self.s.emit(d.arg("template"));
        } else {
            self.s.error(DiagId::parse_expected_expression, loc);
        }
        self.skip_statement();
    }

    /// At a block-scope `template <`: the index of the `{` opening the
    /// function body if the template-declaration is a function definition
    /// (a declarator with a parenthesized group followed by `{`, no `=`,
    /// `,`, `;` or `try` before it at bracket depth 0), by a token scan.
    fn block_template_function_body(&self) -> Option<usize> {
        let kind = |i: usize| self.tok_at(i).kind;
        let mut i = self.pos();
        // The template-heads.
        while self.kw_of(self.tok_at(i)) == Some(Kw::Template)
            && kind(i + 1) == TokKind::Punct(Punct::Less)
        {
            i += 2;
            let mut angle = 1u32;
            while angle > 0 {
                match kind(i) {
                    TokKind::Eof
                    | TokKind::Punct(
                        Punct::Semi | Punct::RParen | Punct::RSquare | Punct::RBrace,
                    ) => return None,
                    TokKind::Punct(Punct::LParen | Punct::LSquare | Punct::LBrace) => {
                        i = self.skip_balanced(i)?;
                        continue;
                    }
                    TokKind::Punct(Punct::Less) => angle += 1,
                    TokKind::Punct(Punct::Greater) => angle -= 1,
                    TokKind::Punct(Punct::GreaterGreater) => angle = angle.checked_sub(2)?,
                    _ => {}
                }
                i += 1;
            }
        }
        if i == self.pos() {
            return None;
        }
        if matches!(
            self.kw_of(self.tok_at(i)),
            Some(
                Kw::Struct
                    | Kw::Class
                    | Kw::Union
                    | Kw::Enum
                    | Kw::Concept
                    | Kw::Using
                    | Kw::Typedef
                    | Kw::Template
            )
        ) {
            return None;
        }
        // The declaration, up to its first `{` at depth 0.
        let mut paren = false;
        loop {
            match kind(i) {
                TokKind::Eof
                | TokKind::Punct(
                    Punct::Semi
                    | Punct::Equal
                    | Punct::Comma
                    | Punct::RParen
                    | Punct::RSquare
                    | Punct::RBrace,
                ) => return None,
                TokKind::Punct(Punct::LParen | Punct::LSquare) => {
                    paren |= kind(i) == TokKind::Punct(Punct::LParen);
                    i = self.skip_balanced(i)?;
                }
                TokKind::Punct(Punct::LBrace) => return paren.then_some(i),
                // clang does not take a function-try-block for a body here.
                _ if self.kw_of(self.tok_at(i)) == Some(Kw::Try) => return None,
                // `requires requires (params) { requirements }`: the
                // requirement-body is no function body.
                _ if self.kw_of(self.tok_at(i)) == Some(Kw::Requires)
                    && self.kw_of(self.tok_at(i + 1)) == Some(Kw::Requires) =>
                {
                    i += 2;
                    if kind(i) == TokKind::Punct(Punct::LParen) {
                        i = self.skip_balanced(i)?;
                    }
                    if kind(i) != TokKind::Punct(Punct::LBrace) {
                        return None;
                    }
                    i = self.skip_balanced(i)?;
                }
                _ => i += 1,
            }
        }
    }

    fn parse_statement_after_attrs(&mut self) -> Option<StmtId> {
        // `__extension__` before a declaration-statement silences the
        // whole declaration (clang `ParseCompoundStatementBody`); before
        // an expression it is the unary operator, which silences its
        // operand ([`Parser::parse_cast_expr`]).
        if self.at_kw(Kw::Extension) && self.extension_declaration_follows() {
            let entered = self.enter_extension();
            let s = self.parse_statement_after_attrs_inner();
            self.leave_extension(entered);
            return s;
        }
        self.parse_statement_after_attrs_inner()
    }

    /// At `__extension__`: whether a declaration follows the run of
    /// them (an alias-declaration, a using-declaration, a template
    /// declaration, or a declaration-statement by [stmt.ambig] other
    /// than an asm-declaration).
    fn extension_declaration_follows(&mut self) -> bool {
        let mut n = 0;
        while self.kw_of(self.peek(n)) == Some(Kw::Extension) {
            n += 1;
        }
        match self.kw_of(self.peek(n)) {
            Some(Kw::Using | Kw::Template) => true,
            // An asm-declaration in a block takes no `__extension__`
            // (clang; GCC accepts it).
            Some(Kw::Asm) => false,
            _ => self.is_cxx_declaration_statement(false),
        }
    }

    /// A using-declaration, using-directive or alias declaration at block
    /// scope, its first token `ext_lead` (spec/ast.md §19.3).
    fn parse_block_using(
        &mut self,
        attrs: &[kiln_ast::AttrId],
        lead_loc: Option<Loc>,
        ext_lead: Loc,
        _loc: Loc,
    ) -> Option<StmtId> {
        self.ext_lead = Some(ext_lead);
        let ds = self.parse_using_leading(attrs, lead_loc);
        let mut decls = self.s.take_pending_stmt_tags();
        for d in ds {
            if !decls.contains(&d) {
                decls.push(d);
            }
        }
        if decls.is_empty() {
            return None;
        }
        let s = self.s.act_on_decl_stmt(&decls, ext_lead);
        self.record_stmt_end(s, self.prev_semi());
        Some(s)
    }

    /// Records the written last-token location `end` on statement `s`
    /// (spec/ast.md §26, WP-3702).
    pub(crate) fn record_stmt_end(&mut self, s: StmtId, end: Option<Loc>) {
        if let Some(end) = end {
            self.s.ast.stmts.set_end_loc(s, end);
        }
    }

    /// The location of the previously consumed token if it was a `;`.
    fn prev_semi(&self) -> Option<Loc> {
        let prev = self.pos().checked_sub(1)?;
        (self.tok_at(prev).kind == TokKind::Punct(Punct::Semi)).then(|| self.tok_at(prev).span.lo)
    }

    fn parse_statement_after_attrs_inner(&mut self) -> Option<StmtId> {
        self.with_stmt_tag_frame(Self::parse_statement_after_attrs_body)
    }

    fn parse_statement_after_attrs_body(&mut self) -> Option<StmtId> {
        let lead_attrs = std::mem::take(&mut self.stmt_attrs);
        let lead_loc = self.stmt_attrs_loc.take();
        let in_stmt_expr = std::mem::take(&mut self.in_stmt_expr);
        let loc = self.loc();
        // A block declaration starts at its attributes (spec/ast.md
        // §19.3); the lead is only set where one is parsed.
        let ext_lead = lead_loc.unwrap_or(loc);
        match Self::punct_of(self.tok()) {
            Some(Punct::LBrace) => return Some(self.parse_compound(true).0),
            Some(Punct::Semi) => {
                self.bump();
                let s = self.s.act_on_null_stmt(loc);
                self.record_stmt_end(s, Some(loc));
                return Some(s);
            }
            _ => {}
        }
        if let Some(k) = self.kw() {
            match k {
                Kw::If => return self.parse_if(),
                Kw::Switch => return self.parse_switch(),
                Kw::While => return self.parse_while(),
                Kw::Do => return self.parse_do(),
                Kw::For => return self.parse_for(),
                Kw::Case => return self.parse_case(),
                Kw::Default if self.peek_is(1, Punct::Colon) => {
                    return Some(self.parse_default_label(loc));
                }
                Kw::ContractAssert => return self.parse_contract_assert(),
                Kw::Break | Kw::Continue => return Some(self.parse_break_continue(k, loc)),
                Kw::Return => return self.parse_return(),
                Kw::Goto => return self.parse_goto(),
                Kw::Try => return self.parse_try_stmt(),
                Kw::Asm => return self.parse_asm_statement(),
                Kw::CoReturn => return self.parse_coreturn(),
                // [dcl.pre]/5: static_assert, a consteval block (P3289R1), an
                // alias or a namespace alias definition takes no attributes.
                Kw::StaticAssert => {
                    self.prohibit_attrs_at(lead_loc);
                    self.ext_lead = Some(ext_lead);
                    let d = self.parse_static_assert()?;
                    let mut decls = self.s.take_pending_stmt_tags();
                    decls.push(d);
                    let s = self.s.act_on_decl_stmt(&decls, loc);
                    self.record_stmt_end(s, self.prev_semi());
                    return Some(s);
                }
                Kw::Consteval if self.at_consteval_block() => {
                    self.ext_lead = Some(ext_lead);
                    return Some(self.parse_consteval_block_stmt(lead_loc, loc));
                }
                Kw::Using => return self.parse_block_using(&lead_attrs, lead_loc, ext_lead, loc),
                Kw::Namespace => return self.block_scope_namespace(lead_loc),
                Kw::Template if self.kw_of(self.peek(1)) == Some(Kw::For) => {
                    return self.parse_expansion_stmt();
                }
                // `template [: r :] ...`: a splice template-id
                // ([expr.prim.splice], [expr.prim.id.qual]).
                Kw::Template if self.peek_is(1, Punct::SpliceOpen) => {}
                // A template-declaration or an explicit specialization
                // ([temp.pre]/2: only in namespace or class scope).
                Kw::Template if self.peek_is(1, Punct::Less) => {
                    return self.block_scope_template(loc);
                }
                Kw::Template => {
                    self.block_scope_explicit_instantiation(loc);
                    return None;
                }
                _ => {}
            }
        }
        if let Some(name) = self.ident()
            && self.peek_is(1, Punct::Colon)
        {
            return Some(self.parse_ident_label(name, loc, ext_lead, in_stmt_expr));
        }
        if self.skip_ambiguous_name_stmt(loc) || self.skip_failed_scope_stmt() {
            return None;
        }
        if self.is_cxx_declaration_statement(false) {
            self.lead_decl_attrs = lead_attrs;
            self.stmt_attrs_loc = lead_loc;
            self.ext_lead = Some(ext_lead);
            let decls = self.parse_simple_declaration(DeclaratorContext::Block, false);
            self.ext_drop_lead();
            if decls.is_empty() {
                return None;
            }
            let s = self.s.act_on_decl_stmt(&decls, ext_lead);
            self.record_stmt_end(s, self.prev_semi());
            return Some(s);
        }
        self.parse_expression_statement(in_stmt_expr)
    }

    /// `default :` ([stmt.label]).
    fn parse_default_label(&mut self, loc: Loc) -> StmtId {
        self.bump();
        let colon = self.bump().span.lo;
        self.s.act_on_default_label(loc);
        let trailing = self.at(Punct::RBrace);
        let sub = self.parse_labeled_sub(false);
        let s = self.s.act_on_default(sub, loc);
        if trailing {
            self.record_stmt_end(s, Some(colon));
        }
        s
    }

    /// `identifier :` ([stmt.label]).
    fn parse_ident_label(
        &mut self,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        ext_lead: Loc,
        in_stmt_expr: bool,
    ) -> StmtId {
        let name_span = self.bump().span;
        let colon = self.bump().span.lo;
        // GNU attributes after the colon are the label's (kiln keeps none,
        // after the subject checks of `act_on_label_attrs`); a
        // C++11 attribute-specifier-seq there starts the sub-statement and
        // appertains to it or to the declaration it declares ([stmt.pre]/1,
        // [stmt.label]; clang `ParseLabeledStatement`), so an annotation there
        // is checked like any other, never dropped (WP-830).
        let label_amark = self.s.ast.clause_extents.attr_mark();
        let mut label_attrs = Vec::new();
        while self.at_kw(Kw::Attribute) {
            self.parse_gnu_attributes(&mut label_attrs);
        }
        let label_amark_end = self.s.ast.clause_extents.attr_mark();
        let l = self.s.act_on_label(name, loc);
        self.s.act_on_label_attrs(l, label_attrs);
        self.ext_label(l, ext_lead, name_span);
        let trailing = self.at(Punct::RBrace);
        let sub = self.parse_labeled_sub(in_stmt_expr);
        let s = self.s.act_on_label_stmt(l, sub, loc);
        self.s.ast.clause_extents.bind_attrs_range(
            label_amark,
            label_amark_end,
            kiln_ast::clause_extents::AttrTarget::Stmt(s),
        );
        if trailing {
            self.record_stmt_end(s, Some(colon));
        }
        s
    }

    /// An unqualified name whose lookup is ambiguous starts neither a
    /// declaration nor an expression: reported, and the statement
    /// skipped ([basic.lookup.general]/1; clang's `ClassifyName` error
    /// in `ParseStatementOrDeclaration`). True when skipped.
    fn skip_ambiguous_name_stmt(&mut self, loc: Loc) -> bool {
        let Some(name) = self.ident() else { return false };
        if self.peek_is(1, Punct::ColonColon) || !self.s.diagnose_ambiguous_name(name, None, loc) {
            return false;
        }
        self.skip_to_semi();
        true
    }

    /// A statement `Q::name ...` whose qualifier failed
    /// ([`Parser::at_failed_scope_declaration`]) is skipped silently.
    /// True when skipped.
    fn skip_failed_scope_stmt(&mut self) -> bool {
        if !self.at_failed_scope_declaration() {
            return false;
        }
        self.skip_to_semi();
        true
    }

    /// `goto identifier ;` ([stmt.goto]); GNU `goto * expression ;`
    /// (clang `ParseGotoStatement`: "use of GNU indirect-goto extension"
    /// at the `*`, the operand is a full-expression; an `IndirectGotoStmt`).
    fn parse_goto(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        if self.at(Punct::Star) {
            let star = self.bump().span.lo;
            let d = self.s.diag(DiagId::parse_gnu_indirect_goto, star);
            self.emit(d);
            let Some(e) = self.parse_expression() else {
                self.skip_to_semi();
                return None;
            };
            let s = self.s.act_on_indirect_goto(e, loc, star);
            let semi = self.expect_semi_after_stmt("goto");
            if let Some(s) = s {
                self.record_stmt_end(s, semi);
            }
            return s;
        }
        let Some(name) = self.ident() else {
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("identifier");
            self.emit(d);
            self.skip_to_semi();
            return None;
        };
        let span = self.bump().span;
        let s = self.s.act_on_goto(name, span.lo, loc);
        let label = self.s.ast.stmts.label_decl(s);
        self.s.note_written_label(span, Some(label));
        let semi = self.expect_semi_after_stmt("goto");
        self.record_stmt_end(s, semi);
        Some(s)
    }

    /// Skips a statement kiln does not parse.
    fn skip_statement(&mut self) {
        self.skip_unsupported_declaration();
    }

    /// expression-statement ([stmt.expr]).
    /// `in_stmt_expr`: directly in a statement expression, where the
    /// statement before the closing `})` (null statements aside) yields
    /// the statement expression's value (clang's `handleExprStmt`).
    fn parse_expression_statement(&mut self, in_stmt_expr: bool) -> Option<StmtId> {
        let mark = self.s.begin_delayed_typos();
        let outer_invalid = std::mem::replace(&mut self.expr_invalid, false);
        let parsed = self.parse_expression();
        // clang's `ParseExprStatement`: an invalid expression skips to the
        // `;` (`a = g(S::nom x)` with no `;` reports no "expected ';'").
        let invalid = std::mem::replace(&mut self.expr_invalid, outer_invalid);
        let Some(e) = parsed.filter(|_| !invalid) else {
            self.s.end_delayed_typos(mark);
            self.skip_until(&[Punct::RBrace], true, false);
            self.eat(Punct::Semi);
            return None;
        };
        let result = in_stmt_expr && self.ends_stmt_expr();
        let semi = if self.eat_extraneous_before_semi() {
            None
        } else if let Some(semi) = self.eat(Punct::Semi) {
            Some(semi)
        } else {
            // clang's `ExpectAndConsumeSemi`: nothing is skipped; the next
            // statement starts at the current token (`X<T>::m b;` goes on
            // with `b;`).
            let at = self.expected_loc();
            let d = self
                .s
                .diag(DiagId::parse_expected_semi_after_expr, at)
                .fixit(kiln_diag::FixIt::insert(at, ";"));
            self.emit(d);
            None
        };
        // clang's `handleExprStmt` finishes the full-expression after the
        // `;` (its delayed typo corrections report then: `S::nom y;`).
        self.s.end_delayed_typos(mark);
        let s = if result { self.s.act_on_stmt_expr_result(e) } else { self.s.act_on_expr_stmt(e) };
        self.record_stmt_end(s, semi);
        Some(s)
    }

    /// Whether the tokens from here are `;`s followed by `})`. Under
    /// `-fclang-compat=22` only the statement's own `;` may come before
    /// the `})`: a trailing null statement is the last statement, and the
    /// statement expression is `void` (clang 22; clang 19 skipped null
    /// statements).
    fn ends_stmt_expr(&self) -> bool {
        let max = if self.s.clang_compat >= 22 { 1 } else { usize::MAX };
        let mut n = 0;
        while n < max && self.peek_is(n, Punct::Semi) {
            n += 1;
        }
        self.peek_is(n, Punct::RBrace) && self.peek_is(n + 1, Punct::RParen)
    }

    /// clang's `ExpectAndConsumeSemi`: a stray `)` or `]` before the `;`
    /// is reported (with a removal fix-it) and taken with it
    /// (`f(u<int> 7; x);`, WP-399; `a[1]];`, WP-420).
    pub(crate) fn eat_extraneous_before_semi(&mut self) -> bool {
        let Some(p) = [Punct::RParen, Punct::RSquare].into_iter().find(|&p| self.at(p)) else {
            return false;
        };
        if !self.peek_is(1, Punct::Semi) {
            return false;
        }
        let text = if p == Punct::RParen { ")" } else { "]" };
        let d = self
            .s
            .diag(DiagId::parse_extraneous_token_before_semi, self.loc())
            .arg(text)
            .fixit(kiln_diag::FixIt::remove(self.tok().span));
        self.emit(d);
        self.bump();
        self.bump();
        true
    }

    /// `break;` or `continue;` (`k`) at `loc`.
    fn parse_break_continue(&mut self, k: Kw, loc: Loc) -> StmtId {
        self.bump();
        let s = if k == Kw::Break { self.s.act_on_break(loc) } else { self.s.act_on_continue(loc) };
        let semi = self.expect_semi_after_stmt(k.spelling());
        self.record_stmt_end(s, semi);
        s
    }

    /// Expects the `;` ending a `what` statement, returning its location when
    /// present without error recovery.
    pub(crate) fn expect_semi_after_stmt(&mut self, what: &str) -> Option<Loc> {
        if let Some(semi) = self.eat(Punct::Semi) {
            return Some(semi);
        }
        let at = self.expected_loc();
        let d = self
            .s
            .diag(DiagId::parse_expected_semi_after_stmt, at)
            .arg(what)
            .fixit(kiln_diag::FixIt::insert(at, ";"));
        self.emit(d);
        self.skip_until(&[Punct::RBrace], true, false);
        self.eat(Punct::Semi);
        None
    }

    /// `( [init-statement] condition )` for `if` and `switch`. Returns
    /// the init-statement and the condition expression; with `constant`
    /// (`if constexpr`) the condition, not the init-statement, is parsed
    /// as manifestly constant-evaluated.
    fn parse_paren_condition(
        &mut self,
        what: &str,
        constant: bool,
    ) -> Option<(Option<StmtId>, Cond)> {
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg(format!("'{what}'"))
                .arg("'('");
            self.emit(d);
            self.skip_until(&[Punct::RBrace], true, false);
            return None;
        };
        let mut init = None;
        if self.condition_has_init_statement() {
            init = if self.at_kw(Kw::Using) {
                self.parse_alias_init_statement()
            } else {
                self.parse_statement()
            };
        }
        if constant {
            self.s.enter_constant_evaluated();
        }
        let c = self.parse_condition();
        if constant {
            self.s.exit_constant_evaluated(None);
        }
        let Some(c) = c else {
            self.skip_until(&[Punct::RParen], false, true);
            return None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        Some((init, c))
    }

    /// An alias-declaration as the init-statement of an `if`, `switch` or
    /// `for` ([stmt.pre]/1, C++23 P2360), at `using` (clang
    /// `ParseAliasDeclarationInInitStatement`): a C++23 extension before
    /// C++23, reported at `using` once the declaration parsed.
    fn parse_alias_init_statement(&mut self) -> Option<StmtId> {
        self.with_stmt_tag_frame(|p| {
            let loc = p.loc();
            let ds = p.parse_using();
            let mut decls = p.s.take_pending_stmt_tags();
            for d in ds {
                if !decls.contains(&d) {
                    decls.push(d);
                }
            }
            if decls.is_empty() {
                return None;
            }
            if p.std < Std::Cxx23 {
                let w = p.s.diag(DiagId::parse_ext_alias_in_init_statement, loc);
                p.emit(w);
            }
            let s = p.s.act_on_decl_stmt(&decls, loc);
            p.record_stmt_end(s, p.prev_semi());
            Some(s)
        })
    }

    /// Whether a `;` comes before the `)` closing a condition, skipping
    /// nested brackets and braces (clang's `SkipUntil(r_paren, semi)` in
    /// `isCXXConditionDeclarationOrInitStatement`): then the condition
    /// has an init-statement, which may hold braces (`if (int n{1}; n)`,
    /// `if (auto g = [] { return 1; }; g())`).
    fn condition_has_init_statement(&self) -> bool {
        let mut depth = 0u32;
        let mut i = self.pos();
        loop {
            let t = self.tok_at(i);
            match t.kind {
                TokKind::Eof => return false,
                TokKind::Punct(Punct::LParen | Punct::LSquare | Punct::LBrace) => depth += 1,
                TokKind::Punct(Punct::RParen | Punct::RSquare | Punct::RBrace) => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                TokKind::Punct(Punct::Semi) if depth == 0 => return true,
                _ => {}
            }
            i += 1;
        }
    }

    /// condition ([stmt.pre]/1): an expression, or a declaration of a
    /// single variable with a brace-or-equal-initializer. Returns the
    /// condition variable (if any) and the condition expression -- for a
    /// declaration, a reference to the variable -- not yet converted.
    fn parse_condition(&mut self) -> Option<Cond> {
        self.parse_condition_in(false)
    }

    /// A condition; `for_cond` for the condition of a `for` loop, where a
    /// `continue` in a condition variable's declaration is an error
    /// (clang `ForConditionScopeRAII`).
    fn parse_condition_in(&mut self, for_cond: bool) -> Option<Cond> {
        if !self.is_cxx_condition_declaration() {
            // clang 19 corrects the condition's delayed typos when it
            // finishes the condition's full-expression (WP-399).
            let typos = (self.s.clang_compat < 22).then(|| self.s.begin_delayed_typos());
            let e = self.parse_expression();
            if let Some(m) = typos {
                if let Some(e) = e {
                    self.s.note_condition_typo(e);
                }
                self.s.end_delayed_typos(m);
            }
            return e.map(|e| (None, e));
        }
        let saved = for_cond.then(|| self.s.begin_for_cond_var());
        let r = self.parse_condition_decl();
        if let Some(saved) = saved {
            self.s.end_for_cond_var(saved);
        }
        r
    }

    /// A condition that declares a variable ([stmt.pre]/1).
    fn parse_condition_decl(&mut self) -> Option<Cond> {
        let ctx = DeclaratorContext::Condition;
        // Its own first token, never a pending lead (spec/ast.md §19.3).
        let (begin, specs_pos) = (self.loc(), self.pos());
        let mut ds = self.parse_decl_specifiers(ctx);
        let ds_place = self.s.performer_from_type_head(ds.type_head);
        let specs_end = self.ext_specs_end(specs_pos);
        // [stmt.pre]: only type-specifiers and `constexpr`.
        self.reject_type_name_specifiers(&mut ds, true);
        if ds.is_empty() {
            self.error_here(DiagId::parse_expected_expression);
            return None;
        }
        let mut d = Declarator::new(ctx, self.loc());
        d.direct_init = true;
        self.parse_declarator_in_group(&ds, &mut d);
        let base = self.s.type_from_declspec_at(&ds, d.name_loc());
        if self.at_attr() {
            self.parse_attributes(&mut d.attrs);
        }
        if !d.has_name() {
            if !d.invalid {
                self.error_here(DiagId::parse_expected_unqualified_id);
            }
            return None;
        }
        let name_loc = d.name_loc();
        d.init_style = match Self::punct_of(self.tok()) {
            Some(Punct::Equal) => Some(InitStyle::C),
            Some(Punct::LBrace) => Some(InitStyle::List),
            Some(Punct::LParen) => {
                self.s.error(DiagId::parse_expected_init_in_condition_lparen, name_loc);
                return None;
            }
            _ => {
                // clang reports at the declarator's name.
                self.s.error(DiagId::parse_expected_init_in_condition, name_loc);
                return None;
            }
        };
        let decl_locus = self.prev_end();
        let decl_place = Some(ds_place.unwrap_or(kiln_sema::performer::Performer::unswept(
            kiln_sema::performer::SiteKind::TypeHead,
        )));
        let v = self.s.with_selection_place(decl_place, |s| s.act_on_declarator(&ds, base, &d));
        if let Some(vd) = v
            && ds_place.is_some()
        {
            self.s.note_decl_type_place(vd, ds_place);
        }
        self.ext_locus_with_bindings(v, decl_locus);
        // clang 19 corrects a condition declaration's delayed typos in
        // `AddInitializerToDecl`, with the initialization as the filter,
        // as for any other initializer (WP-408).
        // An undeduced variable is corrected unfiltered before deduction.
        let typos = (self.s.clang_compat < 22).then(|| self.s.begin_delayed_typos());
        let c = self.finish_condition_decl(v, d.init_style, name_loc, typos, ds_place);
        if let Some(v) = v {
            self.ext_declarator(Some(v), &d, specs_end);
            self.ext_finish_inner(Some(v), begin);
            self.ext_bindings_inner(v);
        }
        c
    }

    /// The initializer of condition variable `v` and the reference to it;
    /// closes the compat-19 correction scope `typos`.
    fn finish_condition_decl(
        &mut self,
        v: Option<DeclId>,
        style: Option<InitStyle>,
        name_loc: Loc,
        typos: Option<usize>,
        ds_place: Option<kiln_sema::performer::Performer>,
    ) -> Option<Cond> {
        let init = self.parse_initializer(style, false);
        let typos = match (typos, v) {
            (Some(m), Some(v)) if self.s.has_undeduced_type(v) => {
                self.s.flush_delayed_typos(m);
                None
            }
            (t, _) => t,
        };
        let r = match (init, v) {
            (Ok(Some(init)), Some(v)) => {
                self.s.with_selection_place(ds_place, |s| s.act_on_init(v, init));
                Some(self.s.act_on_condition_var(v, name_loc))
            }
            _ => None,
        };
        if let Some(m) = typos {
            self.s.end_delayed_typos(m);
        }
        r
    }

    /// try-block ([except.pre]/1): `try compound-statement handler-seq`,
    /// at `try` (clang `ParseCXXTryBlock`).
    fn parse_try_stmt(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        if !self.at(Punct::LBrace) {
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("'{'");
            self.emit(d);
            self.skip_statement();
            return None;
        }
        self.parse_try_block_common(loc, false)
    }

    /// The compound statement and handlers of a try-block or a
    /// function-try-block (clang `ParseCXXTryBlockCommon`), at `{`.
    /// `fn_try`: the function-try-block of a function definition.
    pub(crate) fn parse_try_block_common(&mut self, loc: Loc, fn_try: bool) -> Option<StmtId> {
        self.s.push_try_scope(fn_try);
        let (block, _) = self.parse_compound(false);
        self.s.pop_scope();
        if self.at_attr() {
            // clang `DiagnoseAndSkipCXX11Attributes`.
            self.skip_attributes();
        }
        if !self.at_kw(Kw::Catch) {
            self.error_here(DiagId::parse_expected_catch);
            return None;
        }
        let mut handlers = Vec::new();
        while self.at_kw(Kw::Catch) {
            if let Some(h) = self.parse_handler(fn_try) {
                handlers.push(h);
            }
        }
        if handlers.is_empty() {
            return None;
        }
        self.s.act_on_try(loc, block, &handlers)
    }

    /// handler ([except.pre]/1): `catch ( exception-declaration )
    /// compound-statement`, at `catch` (clang `ParseCXXCatchBlock`). The
    /// exception variable lives in the handler's own scope, which the
    /// compound statement's outermost block may not redeclare
    /// ([basic.scope.block]/2).
    fn parse_handler(&mut self, fn_try: bool) -> Option<StmtId> {
        self.with_stmt_tag_frame(|p| p.parse_handler_inner(fn_try))
    }

    fn parse_handler_inner(&mut self, fn_try: bool) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let Some(lparen) = self.eat(Punct::LParen) else {
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("'('");
            self.emit(d);
            return None;
        };
        self.s.push_catch_scope(fn_try);
        let var = if self.eat(Punct::Ellipsis).is_some() {
            None
        } else {
            let wmark = self.s.written_ref_mark();
            let mut attrs = Vec::new();
            if self.at_attr() {
                self.parse_attributes(&mut attrs);
            }
            // The leading attributes appertain to the exception variable
            // ([except.pre]/1, [dcl.pre]/5).
            self.lead_decl_attrs = attrs;
            let ctx = DeclaratorContext::Block;
            // A class definition here is rejected by the declarator
            // (clang's `CXXCatch` context, [dcl.type.general]/3).
            self.next_tag_site = Some(kiln_sema::TagSite::TypeId);
            let begin = self.loc();
            let specs_pos = self.pos();
            let mut ds = self.parse_decl_specifiers(ctx);
            let specs_end = self.ext_specs_end(specs_pos);
            // A type-specifier-seq: no storage class.
            self.reject_type_name_specifiers(&mut ds, false);
            let mut d = Declarator::new(ctx, self.loc());
            self.catch_declarator = true;
            self.in_exception_decl = true;
            self.parse_declarator_in_group(&ds, &mut d);
            self.catch_declarator = false;
            self.in_exception_decl = false;
            self.set_abstract_loc(&mut d);
            let base = self.s.type_from_declspec_at(&ds, d.name_loc());
            let ds_place = self.s.performer_from_type_head(ds.type_head);
            let collecting = ds_place.is_none() && self.s.push_attempt_collector();
            let v =
                self.s.with_selection_place(ds_place, |s| s.act_on_exception_decl(&ds, base, &d));
            let exc_attempts = if collecting {
                self.s.pop_attempt_collector()
            } else {
                kiln_sema::AttemptBuf::new()
            };
            if let Some(vd) = v {
                self.s.note_decl_type_place(vd, ds_place);
            }
            if !exc_attempts.is_empty() {
                self.s.finish_decl_init_attempts(v, d.name_loc(), exc_attempts);
            }
            self.s.claim_written_refs(wmark, v);
            // The exception declaration's row, as a parameter's
            // (spec/ast.md §19.1).
            if self.ext_on() {
                self.ext_locus(v, self.prev_end());
                self.ext_declarator(v, &d, specs_end);
                self.ext_finish_inner(v, begin);
            }
            v
        };
        if self.eat(Punct::RParen).is_none() {
            self.expect_closing(Punct::RParen, Punct::LParen, lparen);
            if !self.at(Punct::LBrace) {
                self.s.pop_scope();
                return None;
            }
        }
        if !self.at(Punct::LBrace) {
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("'{'");
            self.emit(d);
            self.s.pop_scope();
            return None;
        }
        let (block, _) = self.parse_compound(true);
        self.s.pop_scope();
        Some(self.s.act_on_catch(var, block, loc))
    }

    /// if-statement ([stmt.if]): `if constexpr? ( init-statement?
    /// condition ) statement (else statement)?` and `if !? consteval
    /// compound-statement (else statement)?`.
    fn parse_if(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let constexpr_tok = self.eat_kw(Kw::Constexpr);
        let constexpr = constexpr_tok.is_some();
        if let Some(cl) = constexpr_tok
            && self.std < Std::Cxx17
        {
            // clang (ext_constexpr_if): at the `constexpr` keyword.
            let w = self.s.diag(DiagId::parse_ext_constexpr_if, cl);
            self.emit(w);
        }
        let negated = self.eat(Punct::Exclaim).is_some();
        if !constexpr && self.at_kw(Kw::Consteval) {
            return self.parse_if_consteval(loc, negated);
        }
        if (constexpr || negated) && !self.at(Punct::LParen) {
            // clang: at the current token, then skip to the next `;`.
            let d = self.s.diag(DiagId::parse_expected_after, self.loc()).arg("'if'").arg("'('");
            self.emit(d);
            self.skip_until(&[Punct::Semi], false, true);
            return None;
        }
        self.s.push_scope(ScopeKind::Control);
        // An `if constexpr` condition is manifestly constant-evaluated;
        // its init-statement is not ([stmt.if]/2, [expr.const.defns]):
        // `if constexpr (auto r = ^^int; ...)` declares a run-time `r`.
        let cond = self.parse_paren_condition("if", constexpr);
        let Some((init, (var, c))) = cond else {
            self.s.pop_scope();
            self.skip_if_rest_after_cond();
            return None;
        };
        self.note_non_gluing_rparen();
        let rparen = self.prev_end();
        let (kind, cond) = if constexpr {
            (IfKind::Constexpr, self.s.act_on_constexpr_condition(c, loc))
        } else {
            (IfKind::Ordinary, self.s.act_on_condition_at(c, loc))
        };
        // The branch a non-dependent `if constexpr` condition discards
        // is a discarded statement ([stmt.if]/2).
        let taken = if constexpr { self.s.constexpr_condition_value(cond) } else { None };
        let then = self.parse_branch(taken == Some(false));
        let els = if self.eat_kw(Kw::Else).is_some() {
            Some(self.parse_branch(taken == Some(true)))
        } else {
            None
        };
        self.s.pop_scope();
        let s = self.s.act_on_if(kind, init, var, Some(cond), then, els, loc);
        if els.is_none() {
            self.s.check_empty_body(EmptyBodyStmt::If, rparen, then);
        }
        Some(s)
    }

    /// A sub-statement of an if-statement, `discarded` or not.
    fn parse_branch(&mut self, discarded: bool) -> StmtId {
        if !discarded {
            return self.parse_sub_statement();
        }
        self.s.enter_discarded_statement();
        let s = self.parse_sub_statement();
        self.s.exit_discarded_statement();
        s
    }

    /// `if !? consteval compound-statement (else statement)?`
    /// ([stmt.if]/4), at `consteval`. Both sub-statements must be compound
    /// statements (checked after parsing them, as clang does); the one
    /// that runs during constant evaluation is an immediate function
    /// context ([expr.const]/16).
    fn parse_if_consteval(&mut self, loc: Loc, negated: bool) -> Option<StmtId> {
        let consteval_loc = self.bump().span.lo;
        let then_ok = self.at(Punct::LBrace);
        if !negated {
            self.s.enter_immediate_context();
        }
        let then = self.parse_sub_statement();
        if !negated {
            self.s.exit_immediate_context();
        }
        let mut else_bad = None;
        let els = if let Some(else_loc) = self.eat_kw(Kw::Else) {
            if !self.at(Punct::LBrace) {
                else_bad = Some(else_loc);
            }
            if negated {
                self.s.enter_immediate_context();
            }
            let e = self.parse_sub_statement();
            if negated {
                self.s.exit_immediate_context();
            }
            Some(e)
        } else {
            None
        };
        let bad = if then_ok {
            else_bad.map(|l| (l, "else"))
        } else {
            Some((consteval_loc, "consteval"))
        };
        if let Some((at, what)) = bad {
            let d = self.s.diag(DiagId::parse_expected_after, at).arg(what).arg("{");
            self.emit(d);
            return None;
        }
        let kind = if negated { IfKind::NotConsteval } else { IfKind::Consteval };
        Some(self.s.act_on_if(kind, None, None, None, then, els, loc))
    }

    /// Recovery after an unsupported `if` head: skip the condition and
    /// the sub-statements.
    fn skip_if_rest(&mut self) {
        while !self.at(Punct::LParen) && !self.at_eof() && !self.at(Punct::LBrace) {
            self.bump();
        }
        if self.eat(Punct::LParen).is_some() {
            self.skip_until(&[Punct::RParen], false, true);
        }
        self.skip_if_rest_after_cond();
    }

    fn skip_if_rest_after_cond(&mut self) {
        self.s.push_scope(ScopeKind::Block);
        self.skip_sub_statement();
        if self.eat_kw(Kw::Else).is_some() {
            self.skip_sub_statement();
        }
        self.s.pop_scope();
    }

    /// Skips one statement without building it.
    fn skip_sub_statement(&mut self) {
        if self.at(Punct::LBrace) {
            self.bump();
            self.skip_until(&[Punct::RBrace], false, true);
        } else if self.at_kw(Kw::If) {
            self.bump();
            self.skip_if_rest();
        } else {
            self.skip_until(&[Punct::RBrace], true, false);
            self.eat(Punct::Semi);
        }
    }

    /// switch-statement ([stmt.switch]).
    fn parse_switch(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        self.s.push_scope(ScopeKind::Control);
        let Some((init, (var, c))) = self.parse_paren_condition("switch", false) else {
            self.skip_sub_statement();
            self.s.pop_scope();
            return None;
        };
        self.note_non_gluing_rparen();
        let rparen = self.prev_end();
        let cond = self.s.act_on_start_switch(c, loc);
        let body = self.parse_sub_statement();
        let s = self.s.act_on_finish_switch(init, var, cond, body, loc);
        self.s.check_empty_switch_body(cond, rparen, body);
        self.s.pop_scope();
        Some(s)
    }

    /// `case constant-expression :` ([stmt.label]).
    fn parse_case(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let Some(v) = self.parse_constant_expr() else {
            self.skip_until(&[Punct::Colon, Punct::RBrace], true, false);
            self.eat(Punct::Colon);
            return None;
        };
        // GNU `case lo ... hi:`.
        let (v, rhs) = if let Some(dots) = self.eat(Punct::Ellipsis) {
            let d = self.s.diag(DiagId::parse_gnu_case_range, dots);
            self.emit(d);
            let Some(hi) = self.parse_constant_expr() else {
                self.skip_until(&[Punct::Colon, Punct::RBrace], true, false);
                self.eat(Punct::Colon);
                return None;
            };
            let (v, hi) = self.s.act_on_case_range(v, hi, loc);
            (v, Some(hi))
        } else {
            (self.s.act_on_case_value(v, loc), None)
        };
        let colon = self.eat(Punct::Colon);
        if colon.is_none() {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("'case'")
                .arg("':'");
            self.emit(d);
        }
        let trailing = self.at(Punct::RBrace);
        let sub = self.parse_labeled_sub(false);
        let s = self.s.act_on_case(v, rhs, sub, loc);
        if trailing {
            self.record_stmt_end(s, colon);
        }
        Some(s)
    }

    /// A loop condition `( condition )` of the statement whose keyword is
    /// at `kw`; `do` takes only an expression.
    fn parse_loop_condition(&mut self, what: &str, allow_decl: bool, kw: Loc) -> Option<Cond> {
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg(format!("'{what}'"))
                .arg("'('");
            self.emit(d);
            return None;
        };
        let c = if allow_decl {
            self.parse_condition()
        } else {
            self.parse_expression().map(|e| (None, e))
        };
        let Some((var, c)) = c else {
            self.skip_until(&[Punct::RParen], false, true);
            return None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        Some((var, self.s.act_on_condition_at(c, kw)))
    }

    /// while-statement ([stmt.while]).
    fn parse_while(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        self.s.push_scope(ScopeKind::Control);
        // A jump in the condition targets this loop (spec/sema.md §7.4a).
        self.s.act_on_start_loop();
        let cond = self.parse_loop_condition("while", true, loc);
        if cond.is_some() {
            self.note_non_gluing_rparen();
        }
        let rparen = self.prev_end();
        let body = self.parse_sub_statement();
        self.s.act_on_end_loop();
        self.s.pop_scope();
        let (var, cond) = cond?;
        let s = self.s.act_on_while(var, cond, body, loc);
        self.s.note_loop_body(EmptyBodyStmt::While, s, rparen, body);
        Some(s)
    }

    /// do-statement ([stmt.do]).
    fn parse_do(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        // clang's `ParseDoStatement` opens a scope (it numbers the
        // implicit variables of a nested range-based for).
        self.s.push_scope(ScopeKind::Control);
        self.s.act_on_start_loop();
        let body = self.parse_sub_statement();
        self.s.pop_scope();
        if self.eat_kw(Kw::While).is_none() {
            self.s.act_on_end_loop();
            self.error_here(DiagId::parse_expected_while);
            self.skip_until(&[Punct::RBrace], true, false);
            self.eat(Punct::Semi);
            return None;
        }
        // A jump in the condition targets this loop (spec/sema.md §7.4a).
        let cond = self.parse_loop_condition("while", false, loc);
        self.s.act_on_end_loop();
        let Some((_, cond)) = cond else {
            self.skip_until(&[Punct::RBrace], true, false);
            self.eat(Punct::Semi);
            return None;
        };
        let s = self.s.act_on_do(body, cond, loc, self.prev_lo());
        let semi = self.expect_semi_after_stmt("do/while");
        self.record_stmt_end(s, semi);
        Some(s)
    }

    /// for-statement ([stmt.for]) or range-based for ([stmt.ranged]).
    fn parse_for(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("'for'")
                .arg("'('");
            self.emit(d);
            self.skip_until(&[Punct::RBrace], true, false);
            return None;
        };
        self.s.push_scope(ScopeKind::Control);
        let r = if self.at_for_range_head() {
            self.parse_for_range(open, loc, None)
        } else {
            self.parse_for_rest(open, loc)
        };
        self.s.pop_scope();
        r
    }

    /// True if the tokens from the current one up to the next top-level
    /// `;` or the closing `)` contain a top-level `:` (not the `:` of a
    /// conditional expression): a for-range-declaration follows
    /// (clang's `ForRangeInit` detection in `ParseForStatement`).
    fn at_for_range_head(&self) -> bool {
        let mut depth = 0u32;
        let mut questions = 0u32;
        let mut i = self.pos();
        loop {
            let p = match self.tok_at(i).kind {
                TokKind::Eof => return false,
                TokKind::Punct(p) => p,
                _ => {
                    i += 1;
                    continue;
                }
            };
            match p {
                Punct::LParen | Punct::LSquare | Punct::LBrace => depth += 1,
                Punct::RParen | Punct::RSquare | Punct::RBrace => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                Punct::Semi if depth == 0 => return false,
                Punct::Question if depth == 0 => questions += 1,
                Punct::Colon if depth == 0 => {
                    if questions == 0 {
                        return true;
                    }
                    questions -= 1;
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// The rest of a range-based for statement ([stmt.ranged]) after
    /// `(` and the optional init-statement `init`: the
    /// for-range-declaration, `:`, the for-range-initializer, `)` and the
    /// body. The range is parsed before the loop variable is declared,
    /// as clang does (`for (auto x : x)` names an outer `x`).
    fn parse_for_range(&mut self, open: Loc, loc: Loc, init: Option<StmtId>) -> Option<StmtId> {
        let ctx = DeclaratorContext::ForInit;
        if let Some(name) = self.ident()
            && Self::punct_of(self.peek(1)) == Some(Punct::Colon)
        {
            // `for (x : r)` (clang `isForRangeIdentifier`): diagnosed after
            // the range, then declared as `auto&& x` (clang
            // `ActOnCXXForRangeIdentifier`).
            let nloc = self.bump().span.lo;
            let colon = self.bump().span.lo;
            let range = self.parse_for_range_initializer();
            self.s.error(DiagId::parse_for_range_identifier, nloc);
            let mut ds = DeclSpec::new(nloc);
            ds.from_parser = true;
            let _ = ds.set_base(TypeSpecKind::Auto, None, nloc);
            let mut d = Declarator::new(ctx, nloc);
            d.name = Some((name, nloc));
            d.chunks.push(Chunk::RRef { loc: nloc });
            d.init_style = Some(InitStyle::C);
            let base = self.s.type_from_declspec_at(&ds, nloc);
            let v = self.s.act_on_declarator(&ds, base, &d);
            let v = v.filter(|&v| self.s.act_on_for_range_decl(&ds, v));
            return self.finish_for_range(open, loc, init, v, range, Vec::new(), colon);
        }
        // Its own first token, never a pending lead (spec/ast.md §19.3).
        let (begin, specs_pos) = (self.loc(), self.pos());
        let ds = self.parse_decl_specifiers(ctx);
        let ds_place = self.s.performer_from_type_head(ds.type_head);
        let specs_end = self.ext_specs_end(specs_pos);
        if ds.is_empty() {
            // `for (expr : r)`: clang `err_for_range_expected_decl` at the
            // `:` after the expression.
            let _ = self.parse_expression();
            if self.at(Punct::Colon) {
                self.error_here(DiagId::parse_for_range_expected_decl);
            } else {
                let e = self.s.diag(DiagId::parse_expected, self.loc()).arg("';'");
                self.emit(e);
            }
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        }
        let mut d = Declarator::new(ctx, self.loc());
        self.parse_declarator(&mut d);
        let base = self.s.type_from_declspec_at(&ds, d.name_loc());
        if self.at_attr() {
            self.parse_attributes(&mut d.attrs);
        }
        if !d.has_name() || !self.at(Punct::Colon) {
            if !d.invalid {
                if d.has_name() {
                    let e = self.s.diag(DiagId::parse_expected, self.loc()).arg("';'");
                    self.emit(e);
                } else {
                    self.error_here(DiagId::parse_expected_unqualified_id);
                }
            }
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        }
        let decl_end = self.prev_end();
        let colon = self.bump().span.lo;
        let collect = self.s.begin_for_range_init(self.s.range_lifetime_extension);
        let range = self.parse_for_range_initializer();
        let temps = self.s.end_for_range_init(collect);
        d.init_style = Some(InitStyle::C);
        let decl_place = Some(ds_place.unwrap_or(kiln_sema::performer::Performer::unswept(
            kiln_sema::performer::SiteKind::TypeHead,
        )));
        let v = self.s.with_selection_place(decl_place, |s| s.act_on_declarator(&ds, base, &d));
        if let Some(vd) = v
            && ds_place.is_some()
        {
            self.s.note_decl_type_place(vd, ds_place);
        }
        self.ext_for_range_var(v, &d, (begin, specs_end, decl_end));
        let v = v.filter(|&v| self.s.act_on_for_range_decl(&ds, v));
        self.finish_for_range(open, loc, init, v, range, temps, colon)
    }

    /// The for-range-initializer: an expression or a braced-init-list.
    fn parse_for_range_initializer(&mut self) -> Option<RangeInit> {
        if self.at(Punct::LBrace) {
            self.parse_init_list().ok().map(RangeInit::List)
        } else {
            self.parse_expression().map(RangeInit::Expr)
        }
    }

    /// The `)` and the body of a range-based for whose loop variable `v`
    /// (`None` after an error) and range were parsed.
    #[allow(clippy::too_many_arguments, reason = "the parsed parts of the head")]
    fn finish_for_range(
        &mut self,
        open: Loc,
        loc: Loc,
        init: Option<StmtId>,
        v: Option<DeclId>,
        range: Option<RangeInit>,
        temps: Vec<ExprId>,
        colon: Loc,
    ) -> Option<StmtId> {
        let Some(range) = range else {
            if let Some(v) = v {
                self.s.act_on_for_range_error(v);
            }
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        self.note_non_gluing_rparen();
        let rparen = self.prev_end();
        let head = v.and_then(|v| self.s.act_on_for_range(init, v, range, temps, colon, loc));
        self.s.act_on_start_loop();
        let body = self.parse_sub_statement();
        self.s.act_on_end_loop();
        let s = head.map(|h| self.s.act_on_finish_for_range(h, body));
        if s.is_some() {
            self.s.check_empty_body(EmptyBodyStmt::RangeFor, rparen, body);
        }
        s
    }

    /// expansion-statement ([stmt.expand], P1306R5): `template for (
    /// init-statement_opt for-range-declaration : expansion-initializer )
    /// compound-statement`, the `template` keyword current. Any other
    /// statement as the body is an extension (spec/sema.md §7.6a).
    fn parse_expansion_stmt(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        if self.std < Std::Cxx26 {
            let w = self.s.diag(DiagId::parse_ext_expansion_statements, loc);
            self.emit(w);
        }
        self.bump();
        let Some(open) = self.eat(Punct::LParen) else {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("'for'")
                .arg("'('");
            self.emit(d);
            self.skip_until(&[Punct::RBrace], true, false);
            return None;
        };
        self.s.push_scope(ScopeKind::Control);
        let r = self.parse_expansion_rest(open, loc);
        self.s.pop_scope();
        r
    }

    /// The expansion-initializer or expansion-init-list after the `:`,
    /// parsed in a lifetime-extending context.
    fn parse_expansion_initializer(&mut self) -> Option<ExpansionInit> {
        // An expansion-init-list `{ a, b }` is not a braced-init-list
        // ([stmt.expand]/1): its expressions are the elements.
        if self.at(Punct::LBrace) {
            // [class.temporary]/8 (CWG3043): the elements are a
            // lifetime-extending context (a discarded class prvalue is
            // materialized, to be extended with the element's
            // declaration); the collected temporaries are not needed.
            let collect = self.s.begin_for_range_init(true);
            let mark = self.s.expansion_init_mark();
            let l = self.parse_init_list().ok().map(ExpansionInit::List);
            self.s.act_on_expansion_initializer_captures(mark);
            let _ = self.s.end_for_range_init(collect);
            l
        } else {
            // [class.temporary]/9: an iterating or destructuring
            // statement's expansion-initializer is a lifetime-extending
            // context too (its temporaries persist with the reference
            // it initializes), so a discarded class prvalue is
            // materialized here as well; `extend_init_temporaries`
            // extends them once the form is known.
            let collect = self.s.begin_for_range_init(true);
            let mark = self.s.expansion_init_mark();
            let e = self.parse_expression().map(ExpansionInit::Expr);
            self.s.act_on_expansion_initializer_captures(mark);
            let _ = self.s.end_for_range_init(collect);
            e
        }
    }

    /// The head and body of an expansion statement after its `(`.
    #[allow(
        clippy::too_many_lines,
        reason = "init, declaration, initializer, and body of one expansion statement"
    )]
    fn parse_expansion_rest(&mut self, open: Loc, loc: Loc) -> Option<StmtId> {
        let init = if self.at_for_range_head() {
            None
        } else {
            let first = self.loc();
            let init = if self.at(Punct::Semi) {
                self.bump();
                None
            } else if self.at_kw(Kw::Using) {
                self.parse_alias_init_statement()
            } else if self.is_cxx_declaration_statement(true) {
                self.with_stmt_tag_frame(|p| {
                    let decls = p.parse_simple_declaration(DeclaratorContext::ForInit, false);
                    let s = p.s.act_on_decl_stmt(&decls, first);
                    p.record_stmt_end(s, p.prev_semi());
                    Some(s)
                })
            } else {
                self.with_stmt_tag_frame(|p| p.parse_expression_statement(false))
            };
            if !self.at_for_range_head() {
                let e = self.s.diag(DiagId::parse_expected, self.loc()).arg("':'");
                self.emit(e);
                self.skip_until(&[Punct::RParen], false, true);
                self.parse_dead_loop_body();
                return None;
            }
            init
        };
        let ctx = DeclaratorContext::ForInit;
        let (begin, specs_pos) = (self.loc(), self.pos());
        let ds = self.parse_decl_specifiers(ctx);
        let ds_place = self.s.performer_from_type_head(ds.type_head);
        let specs_end = self.ext_specs_end(specs_pos);
        if ds.is_empty() {
            let _ = self.parse_expression();
            if self.at(Punct::Colon) {
                self.error_here(DiagId::parse_for_range_expected_decl);
            } else {
                let e = self.s.diag(DiagId::parse_expected, self.loc()).arg("':'");
                self.emit(e);
            }
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        }
        let mut d = Declarator::new(ctx, self.loc());
        self.parse_declarator(&mut d);
        let base = self.s.type_from_declspec_at(&ds, d.name_loc());
        if self.at_attr() {
            self.parse_attributes(&mut d.attrs);
        }
        if !d.has_name() || !self.at(Punct::Colon) {
            if !d.invalid {
                if d.has_name() {
                    let e = self.s.diag(DiagId::parse_expected, self.loc()).arg("':'");
                    self.emit(e);
                } else {
                    self.error_here(DiagId::parse_expected_unqualified_id);
                }
            }
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        }
        let decl_end = self.prev_end();
        let colon = self.bump().span.lo;
        let range = self.parse_expansion_initializer();
        let Some(range) = range else {
            self.skip_until(&[Punct::RParen], false, true);
            self.parse_dead_loop_body();
            return None;
        };
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        d.init_style = Some(InitStyle::C);
        let head = self.s.with_selection_place(ds_place, |s| {
            s.act_on_expansion_head(init, &ds, base, &d, range, colon, loc)
        });
        if let Some(h) = &head
            && ds_place.is_some()
        {
            self.s.note_decl_type_place(h.decl(), ds_place);
        }
        self.ext_for_range_var(head.map(|h| h.decl()), &d, (begin, specs_end, decl_end));
        // [stmt.expand]/1: the body is a compound-statement; any other
        // statement is accepted as an extension (clang 23
        // `ext_expansion_stmt_body_not_compound_stmt`; GCC accepts it).
        let body_loc = self.loc();
        let attr = self.at(Punct::LSquare) || self.at_kw(Kw::Attribute);
        self.s.act_on_start_loop();
        let body = self.parse_sub_statement();
        self.s.act_on_end_loop();
        let mut inner = body;
        while matches!(
            self.s.ast.stmts.get(inner).kind(),
            StmtKind::LabelStmt | StmtKind::AttributedStmt
        ) {
            inner = self.s.ast.stmts.sub_stmt(inner);
        }
        let ext = if self.s.ast.stmts.get(inner).kind() != StmtKind::CompoundStmt {
            Some(DiagId::parse_ext_expansion_stmt_body_not_compound_stmt)
        } else if attr {
            Some(DiagId::parse_ext_expansion_stmt_body_attr)
        } else {
            None
        };
        if let Some(id) = ext {
            let w = self.s.diag(id, body_loc);
            self.emit(w);
        }
        head.and_then(|h| {
            self.s.with_selection_place(ds_place, |s| s.act_on_finish_expansion(h, body))
        })
    }

    /// The body of a loop whose head was in error: analysed (clang keeps
    /// parsing it) and dropped.
    fn parse_dead_loop_body(&mut self) {
        self.s.act_on_start_loop();
        let _ = self.parse_sub_statement();
        self.s.act_on_end_loop();
    }

    fn parse_for_rest(&mut self, open: Loc, loc: Loc) -> Option<StmtId> {
        let first = self.loc();
        let init = if self.at(Punct::Semi) {
            self.bump();
            None
        } else if self.at_kw(Kw::Using) {
            self.parse_alias_init_statement()
        } else if self.is_cxx_declaration_statement(true) {
            self.with_stmt_tag_frame(|p| {
                let decls = p.parse_simple_declaration(DeclaratorContext::ForInit, false);
                let s = p.s.act_on_decl_stmt(&decls, first);
                p.record_stmt_end(s, p.prev_semi());
                Some(s)
            })
        } else {
            self.with_stmt_tag_frame(|p| p.parse_expression_statement(false))
        };
        if self.at_for_range_head() {
            if self.std < Std::Cxx20 {
                // clang reports at the start of the init-statement.
                let w = self.s.diag(DiagId::parse_ext_for_range_init_stmt, first);
                self.emit(w);
            }
            return self.parse_for_range(open, loc, init);
        }
        // The condition, the increment and the body: a jump in the
        // condition or the increment targets this loop (spec/sema.md
        // §7.4a).
        self.s.act_on_start_loop();
        let r = self.parse_for_tail(open, loc, init);
        self.s.act_on_end_loop();
        r
    }

    /// The condition, increment, `)` and body of a for-statement whose
    /// loop is open.
    fn parse_for_tail(&mut self, open: Loc, loc: Loc, init: Option<StmtId>) -> Option<StmtId> {
        let (mut var, mut cond) = (None, None);
        if !self.at(Punct::Semi) {
            let Some((v, c)) = self.parse_condition_in(true) else {
                self.skip_until(&[Punct::RParen], false, true);
                self.skip_sub_statement();
                return None;
            };
            var = v;
            cond = Some(self.s.act_on_condition_at(c, loc));
        }
        if self.eat(Punct::Semi).is_none() {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.expected_loc())
                .arg("for-statement condition")
                .arg("';'");
            self.emit(d);
            self.skip_until(&[Punct::RParen], false, true);
            self.skip_sub_statement();
            return None;
        }
        let mut inc = None;
        if !self.at(Punct::RParen) {
            let Some(e) = self.parse_expression() else {
                self.skip_until(&[Punct::RParen], false, true);
                self.skip_sub_statement();
                return None;
            };
            inc = Some(e);
        }
        self.expect_closing(Punct::RParen, Punct::LParen, open);
        self.note_non_gluing_rparen();
        let rparen = self.prev_end();
        let body = self.parse_sub_statement();
        let s = self.s.act_on_for(init, var, cond, inc, body, loc);
        self.s.note_loop_body(EmptyBodyStmt::For, s, rparen, body);
        Some(s)
    }

    /// `co_return expr-or-braced-init-list? ;` ([stmt.return.coroutine];
    /// clang's `ParseReturnStatement` for `kw_co_return`).
    fn parse_coreturn(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let mut value = None;
        if self.at(Punct::LBrace) {
            let Ok(l) = self.parse_init_list() else {
                self.skip_to_semi();
                return None;
            };
            value = Some(self.s.act_on_braced_arg(l));
        } else if !self.at(Punct::Semi) {
            let Some(e) = self.parse_expression() else {
                self.skip_until(&[Punct::RBrace], true, false);
                self.eat(Punct::Semi);
                return None;
            };
            value = Some(e);
        }
        let s = self.s.act_on_coreturn(value, loc);
        let semi = self.expect_semi_after_stmt("co_return");
        self.record_stmt_end(s, semi);
        Some(s)
    }

    /// return-statement ([stmt.return]).
    fn parse_return(&mut self) -> Option<StmtId> {
        let loc = self.bump().span.lo;
        let mut value = None;
        if self.at(Punct::LBrace) {
            let Ok(l) = self.parse_init_list() else {
                self.skip_to_semi();
                return None;
            };
            let s = self.s.act_on_return_list(&l, loc);
            let semi = self.expect_semi_after_stmt("return");
            self.record_stmt_end(s, semi);
            return Some(s);
        }
        if !self.at(Punct::Semi) {
            // clang 19's `ActOnReturnStmt` corrects the delayed typos of
            // the operand first, before the `;` and the return's own
            // checks (`return val<int>;` with `int val(int)` in `int f()`:
            // "did you mean '::val'?", then "cannot initialize return
            // object", WP-399).
            let typos = (self.s.clang_compat < 22).then(|| self.s.begin_delayed_typos());
            let parsed = self.parse_expression();
            if let Some(m) = typos {
                self.s.end_delayed_typos(m);
            }
            let Some(e) = parsed else {
                self.skip_until(&[Punct::RBrace], true, false);
                self.eat(Punct::Semi);
                return None;
            };
            // An uncorrected speculation leaves clang an `ExprError`
            // operand: no return checks.
            value = Some(if self.s.holds_uncorrected_typo(e) {
                self.s.act_on_error_expr(&[], self.s.expr_loc(e))
            } else {
                e
            });
        }
        let s = self.s.act_on_return(value, loc);
        let semi = self.expect_semi_after_stmt("return");
        self.record_stmt_end(s, semi);
        Some(s)
    }
}
