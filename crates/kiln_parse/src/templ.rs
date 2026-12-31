//! Templates ([temp]; spec/sema-templates.md §11, spec/parse.md §6):
//! template heads and their parameters, template argument lists,
//! requires-clauses, requires-expressions and concept definitions, and
//! the template forms recognised but deferred to the engine (explicit
//! instantiation and specialization, partial specialization).
//!
//! The parser keeps its no-rewind model: a `<` after a name is a
//! template argument list exactly when the name classifies as a template
//! ([temp.names]/3, [`crate::parser::is_template_class`]), and the end of
//! a list is found by [`Parser::skip_template_args`] lookahead. Inside a
//! list `>` is not an operator (`greater_is_op`), and the first `>` of a
//! `>>`-like token closes it ([`Parser::split_greater`]).

use kiln_ast::attr::AttrSyntax;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::BinaryOp;
use kiln_ast::names::DeclName;
use kiln_ast::templates::{Requirement, TtpKind};
use kiln_ast::types::{ArgView, TagKeyword, TemplateArg, TemplateName};
use kiln_ast::written_refs::{RefQualifier, RefRole};
use kiln_ast::{AttrId, DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_lex::{Punct, Std, TokKind, Token};
use kiln_sema::DeclSite;
use kiln_sema::templ::actions::TemplateIdRef;
use kiln_sema::using::Qualifier;
use kiln_sema::{Declarator, DeclaratorContext, NameClass};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::expr::prec;
use crate::keywords::Kw;
use crate::parser::{ParamTypename, Parser, is_template_class};
use crate::tentative::TypeIdContext;

/// Parsed `= type-id` of a template type parameter, together with its
/// written-ref span `[def_lo, def_hi)`.
#[derive(Clone, Copy)]
struct TypeParamDefault {
    ty: QualType,
    eq: Loc,
    at: Loc,
    def_lo: u32,
    def_hi: u32,
}

/// The template-declaration state of one declarator group
/// ([`Parser::template_group`], [`Parser::next_declarator`]).
pub(crate) struct TemplateGroup {
    /// What heads the declaration; `None` once its multiple declarators
    /// were reported (or for a plain declaration).
    kind: Option<TemplateDeclKind>,
    /// What each later declarator gets back.
    saved: Option<kiln_sema::templ::TemplateDeclState>,
}

/// The kind of declaration a template head, `template<>` or an
/// explicit-instantiation `template` introduces (clang's
/// `ParsedTemplateKind`), for "can only declare a single entity".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TemplateDeclKind {
    Template = 0,
    ExplicitSpecialization = 1,
    ExplicitInstantiation = 2,
}

/// The kind of a template-parameter ([temp.param]/1), decided from its
/// first tokens as clang's `isStartOfTemplateTypeParameter` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamKind {
    /// `class T`, `typename... Ts`, `typename = int`.
    Type,
    /// `template<...> class TT`.
    Template,
    /// `C T`, `N::C<int>... Ts`: a type-constraint naming concept `.0`;
    /// `.1` is the index just past the concept's name (and arguments).
    Constrained(DeclId, usize),
    /// Everything else: a parameter-declaration ([temp.param]/2).
    NonType,
}

/// True for a token that can end a type parameter's name
/// ([temp.param]/1): `=`, `,`, `>` or `>>`.
fn ends_type_param(p: Option<Punct>) -> bool {
    matches!(p, Some(Punct::Equal | Punct::Comma | Punct::Greater | Punct::GreaterGreater))
}

impl Parser<'_, '_> {
    /// True at a token whose first character is `>` (one that can close
    /// a template argument or parameter list).
    pub(crate) fn at_greater(&self) -> bool {
        matches!(
            Self::punct_of(self.tok()),
            Some(
                Punct::Greater
                    | Punct::GreaterGreater
                    | Punct::GreaterEqual
                    | Punct::GreaterGreaterEqual
            )
        )
    }

    // -- template declarations ---------------------------------------------------------

    /// Whether the `enum` at the current token declares or defines the
    /// enumeration (`enum class E : int;`, `enum E {`) rather than naming
    /// it in an elaborated-type-specifier.
    fn at_enum_declaration(&self) -> bool {
        let mut n = 1;
        if matches!(self.kw_of(self.peek(1)), Some(Kw::Class | Kw::Struct)) {
            n += 1;
        }
        if matches!(self.peek(n).kind, TokKind::Identifier(_)) {
            n += 1;
        }
        self.peek_is(n, Punct::LBrace)
            || self.peek_is(n, Punct::Semi)
            || self.peek_is(n, Punct::Colon)
    }

    /// Whether the `enum` at the current token names its enumeration with
    /// a nested-name-specifier (`enum class A<int>::E`).
    fn at_qualified_enum(&self) -> bool {
        let mut n = 1;
        if matches!(self.kw_of(self.peek(1)), Some(Kw::Class | Kw::Struct)) {
            n += 1;
        }
        self.peek_is(n, Punct::ColonColon)
            || (matches!(self.peek(n).kind, TokKind::Identifier(_))
                && (self.peek_is(n + 1, Punct::ColonColon) || self.peek_is(n + 1, Punct::Less)))
            || self.decltype_scope_end(self.pos() + n).is_some()
    }

    /// An unqualified `enum` after a template head, `template<>` or an
    /// explicit instantiation's `template`: like clang, "enumeration cannot be a
    /// template" at the token after the name and enum-base and
    /// "declaration does not declare anything" at `enum`; the declaration
    /// is skipped.
    fn enum_template_declaration(&mut self) {
        let enum_loc = self.loc();
        let mut n = 1;
        while !matches!(
            self.peek(n).kind,
            TokKind::Punct(Punct::Semi | Punct::LBrace | Punct::RBrace) | TokKind::Eof
        ) {
            n += 1;
        }
        self.s.error(DiagId::sema_enum_template, self.peek(n).span.lo);
        self.s.error(DiagId::sema_no_declarators_error, enum_loc);
        self.skip_unsupported_declaration();
    }

    /// Opens a template parameter list at `<` (`l_angle`) of the head at
    /// `loc`, returning the mark its declaration claims closures from
    /// (the head's requires-clause, spec/ast.md §5.9).
    fn template_params_start(
        &mut self,
        loc: Loc,
        l_angle: Loc,
    ) -> Option<kiln_ast::written_refs::RefMark> {
        let wmark = self.s.written_ref_mark();
        self.s.act_on_template_params_start(loc, l_angle);
        wmark
    }

    /// clang `ParseDeclarationAfterTemplate` (`ProhibitAttributes` of an
    /// explicit instantiation's leading attributes; WP-2541): a C++11
    /// attribute-specifier among the GNU attributes before the
    /// decl-specifiers is "an attribute list cannot appear here", once,
    /// at the first `[[` (`template [[gnu::weak]] void f<int>(int);`).
    /// An annotation-list is not one: an explicit instantiation adds its
    /// annotations ([dcl.attr.annotation]/3, P3394; as GCC), so a
    /// `[[=...]]` is skipped and the first other `[[` is the one.
    fn prohibit_explicit_inst_attrs(&mut self) {
        let mut i = self.pos();
        loop {
            if self.kw_of(self.tok_at(i)) == Some(Kw::Attribute) {
                let Some(j) = self.skip_balanced(i + 1) else { return };
                i = j;
                continue;
            }
            if Self::punct_of(self.tok_at(i)) == Some(Punct::LSquare)
                && Self::punct_of(self.tok_at(i + 1)) == Some(Punct::LSquare)
                && Self::punct_of(self.tok_at(i + 2)) == Some(Punct::Equal)
            {
                let Some(j) = self.skip_balanced(i) else { return };
                i = j;
                continue;
            }
            if self.after_cxx11_attrs_at(i).is_some_and(|j| j != i) {
                let at = self.tok_at(i).span.lo;
                self.prohibit_attrs_at(Some(at));
            }
            return;
        }
    }

    /// The declaration of an explicit-instantiation ([temp.explicit]/1)
    /// after its `template` at `loc` (and `extern` at `extern_loc`).
    fn parse_explicit_instantiation(
        &mut self,
        extern_loc: Option<Loc>,
        loc: Loc,
        ctx: DeclaratorContext,
    ) {
        self.prohibit_explicit_inst_attrs();
        self.s.act_explicit_inst_start(extern_loc, loc);
        self.template_decl_kind = Some(TemplateDeclKind::ExplicitInstantiation);
        self.parse_spec_declaration(ctx);
        self.template_decl_kind = None;
        self.s.act_explicit_inst_end();
        self.attr_ends.clear();
    }

    /// A declaration starting at `template` or `extern template`
    /// ([temp.pre]/1, [temp.explicit], [temp.expl.spec]) in namespace
    /// (`File`) or class (`Member`) scope.
    #[allow(
        clippy::too_many_lines,
        reason = "parses template header, requires-clause and declaration"
    )]
    pub(crate) fn parse_template_declaration(&mut self, ctx: DeclaratorContext) {
        let extern_loc = self.eat_kw(Kw::Extern);
        let loc = self.bump().span.lo;
        if extern_loc.is_some() || !self.at(Punct::Less) {
            // explicit-instantiation ([temp.explicit]/1).
            if !matches!(self.kw(), Some(Kw::Enum | Kw::Template)) {
                self.parse_explicit_instantiation(extern_loc, loc, ctx);
                return;
            }
            if self.at_kw(Kw::Enum) && !self.at_qualified_enum() {
                self.enum_template_declaration();
                return;
            }
            if self.at_kw(Kw::Enum) {
                // [temp.explicit]/3 names no enumerations (clang's
                // `err_explicit_instantiation_enum`).
                self.error_here(DiagId::sema_enum_explicit_instantiation);
            } else {
                // `template template<...> ...`: the declaration has no
                // template head ([temp.explicit]/1); `template` starts no
                // decl-specifier (clang's ParseDeclarationAfterTemplate).
                self.error_here(DiagId::parse_expected_unqualified_id);
            }
            self.skip_unsupported_declaration();
            return;
        }
        if self.peek_is(1, Punct::Greater) {
            // explicit-specialization ([temp.expl.spec]/1).
            self.bump();
            self.bump();
            // `template<> template<> R C<args>::f<args>(...)`: a member
            // template of a class template specialization.
            let mut empty_heads = vec![loc];
            while self.at_kw(Kw::Template)
                && self.peek_is(1, Punct::Less)
                && self.peek_is(2, Punct::Greater)
            {
                empty_heads.push(self.bump().span.lo);
                self.bump();
                self.bump();
            }
            if self.at_kw(Kw::Template) && self.peek_is(1, Punct::Less) {
                // `template<> template<class U> struct A<int>::B {...}`: a
                // member template of an implicitly instantiated class
                // specialized as a template ([temp.expl.spec]/16).
                self.s.act_member_template_spec_start(loc);
                self.s.act_explicit_spec_headers(&empty_heads);
                self.parse_template_declaration(ctx);
                self.s.act_member_template_spec_end();
                return;
            }
            if self.at_kw(Kw::Enum) && !self.at_qualified_enum() {
                self.enum_template_declaration();
                return;
            }
            // `template<> enum class A<int>::E : int { ... };` explicitly
            // specializes a member enumeration ([temp.expl.spec]/1).
            if self.at_kw(Kw::Template) {
                // `template<> template void f();`: a template head needs
                // its parameter list (clang's `err_expected_less_after`).
                self.bump();
                let d = self.s.diag(DiagId::parse_expected_less_after, self.loc()).arg("template");
                self.s.emit(d);
                self.skip_unsupported_declaration();
                return;
            }
            if !self.at_partial_specialization()
                && !self.at_spec_member_tag_decl()
                && !self.at_var_template_spec()
                && self.explicit_spec_of_non_template(loc, ctx)
            {
                return;
            }
            let spec_loc = empty_heads.last().copied().unwrap_or(loc);
            self.s.act_explicit_spec_start(spec_loc);
            self.s.act_explicit_spec_headers(&empty_heads);
            self.template_decl_kind = Some(TemplateDeclKind::ExplicitSpecialization);
            self.parse_spec_declaration(ctx);
            self.template_decl_kind = None;
            self.s.act_explicit_spec_end();
            return;
        }
        // [class.access]/7: the names in a namespace-scope template head
        // are checked in the context of the declared entity
        // (`template<A::I> struct A::Q`), closed by the declaration.
        // At class scope, `parse_member_declaration` has already opened
        // `member_depr` for the template head and member declaration.
        let level = self.s.delayed_access_level();
        let delays = ctx != DeclaratorContext::Member && self.template_delay_level.is_none();
        if delays {
            self.s.begin_delayed_access();
        }
        let l_angle = self.bump().span.lo;
        let wmark = self.template_params_start(loc, l_angle);
        let r_angle = self.parse_template_param_list_tail();
        let req_lo = self.s.written_ref_len();
        let requires = if self.at_kw(Kw::Requires) {
            self.bump();
            self.parse_requires_clause()
        } else {
            None
        };
        if requires.is_some() {
            self.s.note_head_constraint_span(req_lo);
        }
        let head = self.s.act_template_head(requires, r_angle);
        self.trace(|_| "template_head".to_owned());
        if self.failed_head_as_empty(head, loc, ctx) {
            if delays {
                self.s.end_delayed_access_to(level, None);
            }
            return;
        }
        if delays {
            self.template_delay_level = Some(level);
        }
        self.templated_decl = None;
        let is_alias = self.parse_templated_declaration(ctx, head, loc);
        self.s.note_primary_template_head_region(wmark, head, self.templated_decl);
        // The templated declaration claims the head's names (spec/ast.md
        // §18.3) and its requires-clause's closures (§5.9). An enclosing
        // head (`template<class T> template<class U>`) sees the same
        // declaration.
        self.s.claim_template_head(wmark, self.templated_decl);
        if delays {
            self.template_delay_level = None;
            if is_alias {
                // Clang's `ParseDeclarationStartingWithTemplate` never
                // completes its `ParsingDeclRAIIObject` for an alias
                // template, discarding delayed deprecation/availability
                // diagnostics collected across the template head and alias
                // type-id (both compat 19 and 22). Standard access checks
                // ([class.access.general]/4) still run.
                self.s.end_delayed_access_drop_deprecation_to(level);
            } else {
                self.s.end_delayed_access_to(level, None);
            }
        } else if is_alias
            && ctx == DeclaratorContext::Member
            && let Some(dlevel) = self.member_depr.take()
        {
            self.s.drop_delayed_deprecations_to(dlevel);
        }
        self.s.act_on_finish_template_decl();
    }

    /// `export` at the start of a declaration before C++20, or after a
    /// template head (clang `ParseTemplateDeclarationOrSpecialization`):
    /// C++98's exported templates ([temp]/6 in ISO/IEC 14882:1998,
    /// removed by C++11, [diff.cpp03.temp]), whose `export` the
    /// keyword `template` must follow. An exported template is parsed
    /// as a template, with clang's warning "exported templates are
    /// unsupported" (kiln, as clang, does not separate a template's
    /// definition from its instantiations); otherwise "expected
    /// template" at the next token, which starts the next declaration
    /// (a template head before `export` is dropped).
    pub(crate) fn parse_export_template(&mut self, ctx: DeclaratorContext) {
        let export = self.bump().span.lo;
        if !self.at_kw(Kw::Template) {
            self.error_here(DiagId::parse_expected_template);
            return;
        }
        if !self.peek_is(1, Punct::Less) {
            // clang `ParseTemplateParameters`: skipped to the `;`.
            self.bump();
            let d = self.s.diag(DiagId::parse_expected_less_after, self.loc()).arg("template");
            self.s.emit(d);
            self.skip_unsupported_declaration();
            return;
        }
        self.s.error(DiagId::parse_template_export_unsupported, export);
        self.parse_template_declaration(ctx);
    }

    /// `class-key identifier` then `{`, `:`, `;` or `final`: a class
    /// declaration whose name is not a template-id.
    fn at_plain_tag_decl(&self) -> bool {
        if !matches!(self.kw(), Some(Kw::Class | Kw::Struct | Kw::Union)) {
            return false;
        }
        let name = self.tok_at(self.pos() + 1);
        if !matches!(name.kind, TokKind::Identifier(_)) || self.kw_of(name).is_some() {
            return false;
        }
        let t = self.tok_at(self.pos() + 2);
        matches!(Self::punct_of(t), Some(Punct::LBrace | Punct::Colon | Punct::Semi))
            || self.is_final_tok(t)
    }

    /// `template<>` (at `loc`) before a class declaration that is no
    /// template-id, or a template-id on a non-template: parsed, with the
    /// head diagnosed as extraneous or (`template<> struct NT<int> {}`)
    /// the template-id by the class-specifier, which declares `NT`
    /// ([temp.expl.spec]/1; clang's
    /// `err_template_spec_needs_template_parameters` recovery). True
    /// when handled.
    fn explicit_spec_of_non_template(&mut self, loc: Loc, ctx: DeclaratorContext) -> bool {
        if self.at_plain_tag_decl() || self.at_namespace_member_tag_decl() {
            self.extraneous_empty_template_head(loc, ctx);
        } else if self.at_non_template_spec() {
            self.parse_spec_declaration(ctx);
        } else {
            return false;
        }
        true
    }

    /// `class-key N::...::identifier` then `{`, `:`, `;` or `final`, the
    /// qualifier naming a namespace: a class declaration whose name is no
    /// template-id (`template<> struct N::P {}`, [temp.expl.spec]/1). A
    /// class qualifier (`template<> struct AI::B {}`, a member of a
    /// specialization) is not this form.
    fn at_namespace_member_tag_decl(&self) -> bool {
        if !matches!(self.kw(), Some(Kw::Class | Kw::Struct | Kw::Union)) {
            return false;
        }
        let i = self.pos() + 1;
        let Some((end, _, _, _, Some(q))) = self.scan_name_qual_at(i) else { return false };
        if (i..end).any(|j| self.tok_at(j).kind == TokKind::Punct(Punct::Less))
            || !matches!(
                self.s.ast.decls.get(q).kind(),
                DeclKind::Namespace | DeclKind::TranslationUnit
            )
        {
            return false;
        }
        let t = self.tok_at(end);
        matches!(Self::punct_of(t), Some(Punct::LBrace | Punct::Colon | Punct::Semi))
            || self.is_final_tok(t)
    }

    /// `class-key Q::identifier` then `{`, `:`, `;` or `final`, the
    /// qualifier naming a class template specialization without spelling
    /// a template-id (`using P = X<int>; template<> class P::R {}`): an
    /// explicit specialization of a member class of `X<int>`
    /// ([temp.expl.spec]/1, /16), parsed as the `X<int>::R` spelling is.
    fn at_spec_member_tag_decl(&self) -> bool {
        if !matches!(self.kw(), Some(Kw::Class | Kw::Struct | Kw::Union)) {
            return false;
        }
        let i = self.pos() + 1;
        let Some((end, _, _, _, Some(q))) = self.scan_name_qual_at(i) else { return false };
        let ast = &self.s.ast;
        let q = match ast.decls.get(q).kind() {
            DeclKind::Typedef | DeclKind::TypeAlias => {
                match ast.decls.typedef(q).and_then(|t| ast.types.as_record(t.underlying)) {
                    Some(r) => r,
                    None => return false,
                }
            }
            _ => q,
        };
        if ast.spec_info(q).is_none()
            || (i..end).any(|j| self.tok_at(j).kind == TokKind::Punct(Punct::Less))
        {
            return false;
        }
        let t = self.tok_at(end);
        matches!(Self::punct_of(t), Some(Punct::LBrace | Punct::Colon | Punct::Semi))
            || self.is_final_tok(t)
    }

    /// `class-key [N::]identifier <` where the name is no template (or
    /// its qualifier names nothing): a template-id on a non-template,
    /// which the class-specifier diagnoses.
    fn at_non_template_spec(&self) -> bool {
        if !matches!(self.kw(), Some(Kw::Class | Kw::Struct | Kw::Union)) {
            return false;
        }
        let i = self.pos() + 1;
        if let Some((end, _, class, _, qual)) = self.scan_name_qual_at(i) {
            // When the qualifier is an unresolved specialization scope
            // (e.g. `O<1+2>::Regular::New<short>`), lookahead cannot tell
            // whether the final name is a template in the specialization;
            // let `parse_tag_specifier` parse the qualifier with `template<>`
            // intact (WP-4103).
            if qual.is_some_and(|q| self.unresolved_specialization_scope(q)) {
                return false;
            }
            // An unqualified name that names nothing but typo-corrects to a
            // class template is that template's explicit specialization
            // (clang's `TNK_Undeclared_template` recovery; WP-2547).
            let corrected = class == NameClass::Undeclared
                && end == i + 1
                && self.ident_of(self.tok_at(i)).is_some_and(|n| self.s.has_class_template_typo(n));
            return !matches!(class, NameClass::TypeTemplate(_))
                && !corrected
                && end > i
                && self.ident_of(self.tok_at(end - 1)).is_some()
                && self.tok_at(end).kind == TokKind::Punct(Punct::Less);
        }
        // A qualifier naming nothing (`template<> struct NS::Z<int>`):
        // `[::] identifier (:: identifier)* <`.
        let mut j = i + usize::from(self.tok_at(i).kind == TokKind::Punct(Punct::ColonColon));
        loop {
            if self.ident_of(self.tok_at(j)).is_none() || self.kw_of(self.tok_at(j)).is_some() {
                return false;
            }
            match self.tok_at(j + 1).kind {
                TokKind::Punct(Punct::ColonColon) => j += 2,
                TokKind::Punct(Punct::Less) => return j > i,
                _ => return false,
            }
        }
    }

    /// Every parameter of `head` failed (`template<template<class> static
    /// class TT> struct D`) before a plain class declaration: the head is
    /// an empty one, parsed as `extraneous_empty_template_head`.
    fn failed_head_as_empty(
        &mut self,
        head: kiln_ast::ids::TemplateParamListId,
        loc: Loc,
        ctx: DeclaratorContext,
    ) -> bool {
        let list = self.s.ast.templates.param_list(head).params;
        if !self.s.ast.lists.is_empty(list) || !self.at_plain_tag_decl() {
            return false;
        }
        self.s.act_on_finish_template_decl();
        self.extraneous_empty_template_head(loc, ctx);
        true
    }

    /// An empty template head on a class that is no template-id ([temp.pre]/1
    /// needs parameters, [temp.expl.spec]/1 a template-id): clang's
    /// `err_template_tag_noparams`, at the `template` keyword `loc`. The class
    /// is then declared as a non-template.
    fn extraneous_empty_template_head(&mut self, loc: Loc, ctx: DeclaratorContext) {
        let key = match self.kw() {
            Some(Kw::Class) => "class",
            Some(Kw::Union) => "union",
            _ => "struct",
        };
        // The declared name: the last component of a qualified one.
        let end = self.scan_name_at(self.pos() + 1).map_or(self.pos() + 2, |e| e.0);
        let name = self
            .ident_of(self.tok_at(end.max(self.pos() + 2) - 1))
            .map_or(String::new(), |n| self.s.ast.symbols().as_str(n).to_owned());
        let d = self.s.diag(DiagId::sema_template_tag_noparams, loc).arg(key).arg(name);
        self.s.extraneous_tag_head = Some(d);
        if ctx == DeclaratorContext::Member {
            self.parse_member_declaration_after_template();
        } else {
            self.parse_simple_declaration(DeclaratorContext::File, true);
        }
        // Not taken by a class declaration (none parsed): still reported.
        if let Some(d) = self.s.extraneous_tag_head.take() {
            self.emit(d);
        }
    }

    /// The class declaration of an explicit specialization or explicit
    /// instantiation ([temp.expl.spec]/1, [temp.explicit]/1).
    fn parse_spec_declaration(&mut self, ctx: DeclaratorContext) {
        if ctx == DeclaratorContext::Member {
            self.parse_member_declaration_after_template();
        } else {
            // [temp.spec.general]/6: its decl-specifiers and declarator
            // are not access checked.
            self.s.exempt_next_delayed_access(true);
            self.parse_simple_declaration(DeclaratorContext::File, true);
            self.s.exempt_next_delayed_access(false);
        }
    }

    /// The declaration after a template head ([temp.pre]/1: the
    /// template-head's declaration). Returns whether it parsed an alias
    /// template (`using name = type-id;`).
    fn parse_templated_declaration(
        &mut self,
        ctx: DeclaratorContext,
        head: kiln_ast::ids::TemplateParamListId,
        loc: Loc,
    ) -> bool {
        match self.kw() {
            Some(Kw::Template) => {
                self.parse_template_declaration(ctx);
                return false;
            }
            // `template<...> export ...`: an exported template head
            // after this one; anything else drops this head.
            Some(Kw::Export) => {
                self.parse_export_template(ctx);
                return false;
            }
            Some(Kw::Concept) => {
                self.parse_concept_definition(head);
                return false;
            }
            Some(Kw::Using) => {
                return self.parse_templated_using(ctx, &[], None);
            }
            _ if (ctx != DeclaratorContext::Member && self.at_attributed_using_with_gnu())
                || (ctx == DeclaratorContext::Member && self.at_attributed_using()) =>
            {
                return self.parse_attributed_templated_using(ctx);
            }
            Some(Kw::StaticAssert) => {
                self.error_here(DiagId::parse_expected_unqualified_id);
                self.skip_unsupported_declaration();
                return false;
            }
            // [temp.pre]/2: an enumeration is not a templated entity of
            // its own (`template<class T> enum E {};`); a member
            // enumeration of a class template (`A<T>::E`) is, and
            // `template<class T> enum E v;` is a variable template.
            Some(Kw::Enum) if !self.at_qualified_enum() && self.at_enum_declaration() => {
                self.enum_template_declaration();
                return false;
            }
            _ => {}
        }
        let _ = loc;
        if ctx != DeclaratorContext::Member && self.at_friend_template() {
            // [class.friend]/1: a friend declaration appears in a class
            // (clang: "'friend' used outside of class").
            self.s.templ_unimplemented("friend templates outside a class", self.loc());
            self.skip_unsupported_declaration();
            return false;
        }
        self.template_decl_kind = Some(TemplateDeclKind::Template);
        if ctx == DeclaratorContext::Member {
            self.parse_member_declaration_after_template();
        } else {
            let ds = self.parse_simple_declaration(DeclaratorContext::File, true);
            self.templated_decl = ds.last().copied();
        }
        self.template_decl_kind = None;
        false
    }

    /// A `using` declaration after a template head ([temp.pre]/2,
    /// [namespace.udir]/1, [class.mem.general]/1): only an alias-declaration
    /// (`using A = ...;`) can be templated; a class-scope using-directive
    /// (`using namespace N;`) is rejected first with clang's `'using namespace'
    /// is not allowed in classes` at `using`; a namespace-scope using-directive,
    /// using-declaration (`using N::x;`), or using-enum-declaration
    /// (`using enum E;`) is rejected with clang's `cannot template a using
    /// directive/declaration` at `using`. Returns whether delayed deprecation
    /// diagnostics from the template head should be discarded (matching clang's
    /// `ParseDeclarationStartingWithTemplate` + `ParseUsingDirectiveOrDeclaration`).
    fn parse_templated_using(
        &mut self,
        ctx: DeclaratorContext,
        attrs: &[AttrId],
        at: Option<Loc>,
    ) -> bool {
        if self.at_using_alias() {
            self.parse_using_leading(attrs, at);
            return true;
        }
        let using_loc = self.loc();
        let next = self.peek(1);
        if self.kw_of(next) == Some(Kw::Namespace) {
            if ctx == DeclaratorContext::Member {
                self.s.error(DiagId::parse_using_namespace_in_class, using_loc);
                self.skip_to_semi();
            } else {
                let d = self
                    .s
                    .diag(DiagId::parse_templated_using_directive_declaration, using_loc)
                    .arg(0u32);
                self.emit(d);
                self.parse_using_leading(attrs, at);
            }
            return true;
        }
        for &a in attrs {
            let node = *self.s.ast.attrs.get(a);
            if matches!(node.syntax, AttrSyntax::Cxx11 | AttrSyntax::Keyword) {
                self.s.error(DiagId::parse_cxx11_attr_placement, node.loc);
            }
        }
        let d =
            self.s.diag(DiagId::parse_templated_using_directive_declaration, using_loc).arg(1u32);
        self.emit(d);
        if self.kw_of(next) == Some(Kw::Enum) {
            self.skip_to_semi();
        } else {
            self.skip_templated_using_declarator();
        }
        true
    }

    /// `template<...> [[...]] / __attribute__((...)) using ...`: parses the
    /// leading attribute-specifier-seq, then dispatches to
    /// [`Self::parse_templated_using`].
    ///
    /// At namespace scope, clang's `ParseSingleDeclarationAfterTemplate` parses
    /// GNU `__attribute__((...))` specifiers into decl-specifier attributes
    /// (which are never forwarded to `ParseUsingDirectiveOrDeclaration` or
    /// `ProcessDeclAttributeList`, so they are parsed for syntax and
    /// parse-time arguments only and dropped without semantic attribute checks
    /// or unknown-attribute/subject warnings, and a GNU-only prefix before an
    /// alias template is accepted), while C++11 `[[...]]` / `alignas(...)`
    /// runs go into the prefix attributes passed to the `using` declaration
    /// (with each new C++11/`alignas` run after a GNU attribute updating the
    /// prefix-attribute start location, matching clang's
    /// `MaybeParseCXX11Attributes`). For alias templates and templated
    /// using-declarations/using-enum-declarations, C++11/`alignas` runs are
    /// likewise parsed without semantic attribute checks (recording attribute
    /// locations for placement warnings on non-alias using-declarations); only
    /// namespace-scope templated using-directives run semantic checks on
    /// C++11/`alignas` attributes after `cannot template a using directive`.
    /// At class scope, a templated using-directive goes to
    /// [`Self::parse_templated_using`], which rejects it with `'using namespace'
    /// is not allowed in classes` without checking its (dropped) attributes.
    fn parse_attributed_templated_using(&mut self, ctx: DeclaratorContext) -> bool {
        let allow_gnu = ctx != DeclaratorContext::Member;
        let keep_cxx11 = allow_gnu
            && self
                .using_after_attrs(true)
                .is_some_and(|u| self.kw_of(self.tok_at(u + 1)) == Some(Kw::Namespace));
        let held = keep_cxx11 && self.s.hold_unknown_attrs();
        let mut attrs = Vec::new();
        let mut cxx11_locs = Vec::new();
        let mut cxx11_at: Option<Loc> = None;
        loop {
            if self.at_kw(Kw::Attribute) {
                self.parse_gnu_attr_seq_dropped();
            } else if self.at_cxx11_attr() || self.at_kw(Kw::Alignas) {
                cxx11_at = Some(self.loc());
                if keep_cxx11 {
                    self.parse_cxx11_attr_seq(&mut attrs);
                } else {
                    self.parse_cxx11_attr_seq_dropped(Some(&mut cxx11_locs));
                }
            } else {
                break;
            }
        }
        if !self.at_kw(Kw::Using) {
            self.s.release_unknown_attrs(held);
            return false;
        }
        let is_alias = self.at_using_alias();
        let is_directive = self.kw_of(self.peek(1)) == Some(Kw::Namespace);
        if is_alias || (is_directive && ctx == DeclaratorContext::Member) {
            self.s.release_unknown_attrs(held);
            return self.parse_templated_using(ctx, &attrs, cxx11_at);
        }
        if !is_directive {
            self.s.release_unknown_attrs(held);
            for loc in cxx11_locs {
                self.s.error(DiagId::parse_cxx11_attr_placement, loc);
            }
            return self.parse_templated_using(ctx, &[], cxx11_at);
        }
        let using_loc = self.loc();
        let d =
            self.s.diag(DiagId::parse_templated_using_directive_declaration, using_loc).arg(0u32);
        self.emit(d);
        self.s.release_unknown_attrs(held);
        self.parse_using_leading(&attrs, cxx11_at);
        true
    }

    /// Skips the first declarator of an invalid templated using-declaration
    /// up to `,` (left unconsumed so the enclosing declaration loop reports
    /// the trailing comma, matching clang) or `;` (consumed), balancing
    /// brackets and template argument lists in its nested-name-specifier.
    fn skip_templated_using_declarator(&mut self) {
        self.bump(); // `using`
        let mut angles: u32 = 0;
        loop {
            match Self::punct_of(self.tok()) {
                _ if self.at_eof() => return,
                Some(Punct::Semi) => {
                    self.bump();
                    return;
                }
                Some(Punct::Comma) if angles == 0 => return,
                Some(Punct::RBrace) => return,
                Some(Punct::LParen) => {
                    self.bump();
                    self.skip_until(&[Punct::RParen], false, true);
                }
                Some(Punct::LSquare) => {
                    self.bump();
                    self.skip_until(&[Punct::RSquare], false, true);
                }
                Some(Punct::LBrace) => {
                    self.bump();
                    self.skip_until(&[Punct::RBrace], false, true);
                }
                Some(Punct::Less) => {
                    angles += 1;
                    self.bump();
                }
                Some(Punct::Greater) => {
                    angles = angles.saturating_sub(1);
                    self.bump();
                }
                Some(Punct::GreaterGreater) => {
                    angles = angles.saturating_sub(2);
                    self.bump();
                }
                _ => {
                    if self.at_kw(Kw::Operator) {
                        self.bump();
                        if self.at(Punct::Less) {
                            self.bump();
                        }
                    } else {
                        self.bump();
                    }
                }
            }
        }
    }

    /// The template-declaration state of a declarator group whose
    /// declaration is headed by `kind` (see [`Parser::next_declarator`]),
    /// taken after the decl-specifiers.
    pub(crate) fn template_group(&self, kind: Option<TemplateDeclKind>) -> TemplateGroup {
        TemplateGroup { kind, saved: kind.map(|_| self.s.save_template_decl_state()) }
    }

    /// After a declarator of a group: true if a `,` follows and the
    /// group goes on. [temp.pre]/5, [temp.expl.spec], [temp.explicit]: a
    /// template declaration, explicit specialization or explicit
    /// instantiation declares one entity; at the first `,` of such a
    /// group, clang's `err_multiple_template_declarators`. As in clang's
    /// `ParseDeclGroup`, the later declarators are still declared, each
    /// as the first one was (a template with the same heads, or the same
    /// kind of specialization or instantiation).
    pub(crate) fn next_declarator(&mut self, g: &mut TemplateGroup) -> bool {
        if !self.at(Punct::Comma) {
            return false;
        }
        if let Some(kind) = g.kind.take() {
            let d = self
                .s
                .diag(DiagId::parse_multiple_template_declarators, self.loc())
                .arg(kind as u8);
            self.emit(d);
        }
        self.bump();
        if let Some(saved) = &g.saved {
            self.s.restore_template_decl_state(saved);
        }
        true
    }

    /// A simple-declaration whose declarator-id is a template-id naming
    /// a variable template (`constexpr bool v<int> = true;`), scanned up
    /// to its initializer or `;` ([temp.expl.spec]/1).
    fn at_var_template_spec(&self) -> bool {
        let mut i = self.pos();
        loop {
            let t = self.tok_at(i);
            match t.kind {
                TokKind::Eof
                | TokKind::Punct(
                    Punct::Semi | Punct::Equal | Punct::LBrace | Punct::LParen | Punct::LSquare,
                ) => return false,
                TokKind::Identifier(_) if self.kw_of(t).is_some() => i += 1,
                TokKind::Identifier(_) | TokKind::Punct(Punct::ColonColon) => {
                    let Some((end, _, class, _)) = self.scan_name_at(i) else { return false };
                    if matches!(class, NameClass::VarTemplate(_))
                        && (i..end).any(|j| self.tok_at(j).kind == TokKind::Punct(Punct::Less))
                    {
                        return true;
                    }
                    i = end.max(i + 1);
                }
                _ => i += 1,
            }
        }
    }

    /// `class-key [attrs] name <` with `name` a class template (`attrs`
    /// including `_Nullable`): a partial
    /// specialization ([temp.spec.partial]/1).
    fn at_partial_specialization(&self) -> bool {
        if !matches!(self.kw(), Some(Kw::Class | Kw::Struct | Kw::Union)) {
            return false;
        }
        let mut i = self.pos() + 1;
        loop {
            // `class _Nullable X<int>` (clang nullability on classes).
            if self.kw_of(self.tok_at(i)) == Some(Kw::Nullable) {
                i += 1;
                continue;
            }
            // `[[attr]]`, `alignas(...)` or `__attribute__((...))`: skip to
            // the matching close.
            let (open, close) = if self.tok_at(i).kind == TokKind::Punct(Punct::LSquare) {
                (Punct::LSquare, Punct::RSquare)
            } else if matches!(self.kw_of(self.tok_at(i)), Some(Kw::Attribute | Kw::Alignas))
                && self.tok_at(i + 1).kind == TokKind::Punct(Punct::LParen)
            {
                i += 1;
                (Punct::LParen, Punct::RParen)
            } else {
                break;
            };
            let mut depth = 0usize;
            loop {
                match Self::punct_of(self.tok_at(i)) {
                    Some(p) if p == open => depth += 1,
                    Some(p) if p == close => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ if self.tok_at(i).kind == TokKind::Eof => return false,
                    _ => {}
                }
                i += 1;
            }
        }
        let Some((end, _, class, _)) = self.scan_name_at(i) else { return false };
        let _ = class;
        // The last component of the scanned name carries the `<`.
        // Misplaced attributes and `final` after the template-id
        // (`struct A<int> [[x]] final {`) are reported by the tag parser.
        let mut end = end;
        loop {
            if self.is_final_tok(self.tok_at(end)) {
                end += 1;
                continue;
            }
            match self.after_cxx11_attrs_at(end) {
                Some(e) if e > end => end = e,
                _ => break,
            }
        }
        (i..end).any(|j| self.tok_at(j).kind == TokKind::Punct(Punct::Less))
            && matches!(
                Self::punct_of(self.tok_at(end)),
                Some(Punct::LBrace | Punct::Colon | Punct::Semi)
            )
    }

    /// `friend` among the decl-specifiers of a templated declaration
    /// ([temp.friend]): WP-070a.
    fn at_friend_template(&self) -> bool {
        let mut i = self.pos();
        loop {
            let t = self.tok_at(i);
            match self.kw_of(t) {
                Some(Kw::Friend) => return true,
                Some(k) if crate::decl::is_decl_specifier_kw(k) => i += 1,
                _ => return false,
            }
        }
    }

    /// `concept name = constraint-expression ;` after a template head
    /// ([temp.concept]/1).
    fn parse_concept_definition(&mut self, head: kiln_ast::ids::TemplateParamListId) {
        let begin = self.ext_begin();
        self.bump();
        if self.at_kw(Kw::Bool) {
            // The Concepts TS form `concept bool`, diagnosed at the name
            // (clang's `err_concept_legacy_bool_keyword`).
            self.bump();
            self.error_here(DiagId::parse_concept_legacy_bool);
        }
        let Some(name) = self.ident() else {
            self.error_here(DiagId::parse_expected_unqualified_id);
            self.skip_unsupported_declaration();
            return;
        };
        let name_loc = self.bump().span.lo;
        let name_span = kiln_source::Span::new(name_loc, self.prev_end());
        let params = self.s.ast.templates.param_list(head);
        if params.requires.is_some()
            || self
                .s
                .ast
                .lists
                .iter::<DeclId>(params.params)
                .any(|p| self.s.ast.template_parm(p).is_some_and(|p| p.constraint.is_some()))
        {
            // [temp.concept]/4: either source of associated constraints
            // in the template head is diagnosed at the concept's name.
            let d = self.s.diag(DiagId::parse_concept_has_constraints, name_loc);
            self.emit(d);
        }
        if self.at_kw(Kw::Requires) {
            // [temp.concept]/4.
            self.error_here(DiagId::parse_concept_has_constraints);
            self.bump();
            let _ = self.parse_requires_clause();
        }
        if self.at_attr() {
            let mut attrs = Vec::new();
            self.parse_attributes(&mut attrs);
            self.s.reject_annotations_in(&attrs, Some("a concept"));
            self.s.reject_alignas_attrs(&mut attrs);
        }
        if self.eat(Punct::Equal).is_none() {
            let d = self.s.diag(DiagId::parse_expected, self.expected_loc()).arg("'='");
            self.emit(d);
            self.skip_unsupported_declaration();
            return;
        }
        self.s.act_on_concept_head();
        let c = self.s.act_concept_start(head, name, name_loc);
        let wmark = self.s.written_ref_mark();
        // The constraint-expression is an unevaluated operand (clang's
        // `ParseConceptDefinition`; [expr.prim.id.general]/4 lets it name
        // a non-static data member, `V || A::y`). What a non-dependent
        // atom needs for its evaluation is instantiated when its
        // satisfaction is decided, not here
        // (spec/sema-templates.md §4.6).
        self.s.enter_constraint();
        let e = self.parse_constraint_expr();
        self.s.exit_constraint();
        let Some(e) = e else {
            self.s.act_concept_failed(c, name_loc);
            self.skip_to_semi();
            return;
        };
        let c = self.s.act_concept(c, head, name, name_loc, e);
        self.s.claim_written_refs(wmark, Some(c));
        if let Some(m) = wmark {
            self.s.note_concept_region(c, head, m.entries);
        }
        self.expect_semi_after("concept definition");
        self.ext_name_span(c, Loc::INVALID, name_span);
        self.ext_locus(Some(c), name_span.hi);
        self.ext_finish(&[c], begin);
    }

    // -- template parameters -----------------------------------------------------------

    /// template-parameter-list `>` after the `<` ([temp.param]/1).
    /// Returns the `>`'s location; on an error, recovers to it.
    pub(crate) fn parse_template_param_list_tail(&mut self) -> Loc {
        // A template head is mangled with its template (spec/ast.md
        // §18.12.8).
        self.in_mangled_type(Self::parse_template_param_list_tail_in)
    }

    fn parse_template_param_list_tail_in(&mut self) -> Loc {
        if !self.at_greater() {
            loop {
                // A failed parameter is skipped to the next `,` or the
                // closing `>`; the list goes on after a `,` (clang's
                // `ParseTemplateParameterList`).
                let begin = self.loc();
                self.ext_tparam = None;
                // The parameter claims the closures of its type and
                // default argument (spec/ast.md §5.9).
                let wmark = self.s.written_ref_mark();
                let ok = self.parse_template_param();
                self.s.claim_template_param(wmark);
                // A template-parameter's range ends before its `,` or `>`
                // (spec/ast.md §19.3).
                if let Some(p) = self.ext_tparam.take()
                    && self.ext_on()
                {
                    self.ext_ident_name(p);
                    self.ext_finish_inner(Some(p), begin);
                }
                if !ok {
                    self.skip_until(
                        &[Punct::Comma, Punct::Greater, Punct::GreaterGreater],
                        true,
                        false,
                    );
                }
                if self.eat(Punct::Comma).is_none() {
                    break;
                }
            }
        }
        if self.at_greater() {
            return self.close_angle_list();
        }
        let d = self
            .s
            .diag(DiagId::parse_expected, self.loc())
            .arg("',' or '>' in template-parameter-list");
        self.emit(d);
        self.skip_until(&[Punct::Greater], true, false);
        if self.at_greater() { self.split_greater() } else { self.prev_end() }
    }

    /// The kind of the template-parameter starting at the current token.
    pub(crate) fn template_param_kind(&self) -> ParamKind {
        let next = Self::punct_of(self.peek(1));
        match self.kw() {
            Some(Kw::Template) => return ParamKind::Template,
            Some(Kw::Class) => {
                let named = self.ident_of(self.peek(1)).is_some()
                    && self.kw_of(self.peek(1)).is_none()
                    && ends_type_param(Self::punct_of(self.peek(2)));
                return if ends_type_param(next) || next == Some(Punct::Ellipsis) || named {
                    ParamKind::Type
                } else {
                    ParamKind::NonType
                };
            }
            Some(Kw::Typename) => {
                let mut after = self.peek(1);
                if self.ident_of(after).is_some() && self.kw_of(after).is_none() {
                    after = self.peek(2);
                }
                let p = Self::punct_of(after);
                return if ends_type_param(p)
                    || p == Some(Punct::Ellipsis)
                    || matches!(self.kw_of(after), Some(Kw::Typename | Kw::Class | Kw::Typedef))
                {
                    ParamKind::Type
                } else {
                    ParamKind::NonType
                };
            }
            Some(_) => return ParamKind::NonType,
            None => {}
        }
        // A type-constraint not followed by `auto`/`decltype` (which would
        // make it a placeholder of a non-type parameter).
        if let Some((end, _, NameClass::Concept(c), _)) = self.scan_name_at(self.pos())
            && !matches!(self.kw_of(self.tok_at(end)), Some(Kw::Auto | Kw::Decltype))
        {
            return ParamKind::Constrained(c, end);
        }
        ParamKind::NonType
    }

    /// One template-parameter ([temp.param]/1). False after a syntax
    /// error (the caller recovers to the list's `>`).
    fn parse_template_param(&mut self) -> bool {
        match self.template_param_kind() {
            ParamKind::Type => self.parse_type_param(),
            ParamKind::Template => self.parse_template_template_param(),
            ParamKind::Constrained(c, _) => self.parse_constrained_param(c),
            ParamKind::NonType => self.parse_non_type_param(),
        }
    }

    /// `...`? identifier? after a type parameter's key or constraint,
    /// and where the name is or would be (an unnamed parameter's
    /// location, clang's `NameLoc`).
    fn parse_param_pack_and_name(&mut self) -> (bool, Option<(Symbol, Loc)>, Loc) {
        let pack = self.eat(Punct::Ellipsis).is_some();
        let at = self.loc();
        let name = match self.ident() {
            Some(n) if self.kw().is_none() => Some((n, self.bump().span.lo)),
            _ => None,
        };
        (pack, name, at)
    }

    /// `class|typename ...? T? (= type-id)?` ([temp.param]/1).
    fn parse_type_param(&mut self) -> bool {
        let kw = self.bump();
        let typename_kw = self.kw_of(kw) == Some(Kw::Typename);
        let (pack, name, at) = self.parse_param_pack_and_name();
        self.parse_type_param_default(|s| {
            s.s.act_on_type_template_param(typename_kw, kw.span.lo, pack, name, at)
        })
    }

    /// `= type-id` of a type parameter ([temp.param]/10), then the
    /// parameter, made by `make`, and its end (its name is not in scope
    /// in its own default). The parameter is made after its default: its
    /// locus is after its complete template-parameter ([basic.scope.pdecl]/9),
    /// so the declarations in the default precede it (spec/ast.md §4.6).
    fn parse_type_param_default(&mut self, make: impl FnOnce(&mut Self) -> DeclId) -> bool {
        let default = self.parse_type_param_default_arg();
        let p = make(self);
        if let Ok(Some(d)) = default {
            self.s.act_on_template_param_default(p, TemplateArg::ty(d.ty), d.eq, d.at);
            self.s.note_default_arg_region(p, d.def_lo, d.def_hi);
        }
        self.s.act_on_template_param_end(p);
        self.ext_tparam = Some(p);
        default.is_ok()
    }

    /// `= type-id`: `Ok(None)` when there is none, `Err` when it failed
    /// (diagnosed); else the type, the `=`, the type's location, and the
    /// written-ref span `[lo, hi)`.
    fn parse_type_param_default_arg(&mut self) -> Result<Option<TypeParamDefault>, ()> {
        let Some(eq) = self.eat(Punct::Equal) else {
            return Ok(None);
        };
        let def_lo = self.s.written_ref_len();
        // The default argument's location (clang's diagnostics point there).
        let at = self.loc();
        let ty = self
            .with_greater_op(false, |p| p.parse_type_id_into(None, DeclSite::TypeParamDefault))
            .ok_or(())?;
        let def_hi = self.s.written_ref_len();
        Ok(Some(TypeParamDefault { ty, eq, at, def_lo, def_hi }))
    }

    /// `C ...? T? (= type-id)?`: a constrained type parameter
    /// ([temp.param]/4).
    fn parse_constrained_param(&mut self, concept: DeclId) -> bool {
        let loc = self.loc();
        let c_lo = self.s.written_ref_len();
        let Some((_, args, valid)) = self.parse_type_constraint(true) else { return false };
        if valid {
            self.s.note_head_constraint_span(c_lo);
        }
        let (pack, name, at) = self.parse_param_pack_and_name();
        // An invalid type-constraint (diagnosed) leaves the parameter
        // unconstrained, so its uses are not reported again.
        self.parse_type_param_default(|s| {
            if valid {
                s.s.act_on_constrained_template_param(concept, &args, loc, pack, (name, at))
            } else {
                s.s.act_on_type_template_param(false, loc, pack, name, at)
            }
        })
    }

    /// A (qualified) concept name with optional template arguments: a
    /// type-constraint ([temp.param]/2). Returns the concept, its explicit
    /// arguments, and whether they are valid as the concept-id with the
    /// constrained type first (`Sema::check_type_constraint_args`,
    /// WP-1610; false after a diagnostic).
    /// `full`: the list is checked now (`Sema::check_type_constraint_args`).
    pub(crate) fn parse_type_constraint(
        &mut self,
        full: bool,
    ) -> Option<(DeclId, Vec<TemplateArg>, bool)> {
        self.parse_type_constraint_or(DiagId::parse_expected_unqualified_id, full)
    }

    fn parse_type_constraint_or(
        &mut self,
        not_concept: DiagId,
        full: bool,
    ) -> Option<(DeclId, Vec<TemplateArg>, bool)> {
        let mut name_loc = self.loc();
        let mut i = self.pos();
        // The concept's name, after any qualifier (clang's location).
        while self.ident_of(self.tok_at(i)).is_some()
            && Self::punct_of(self.tok_at(i + 1)) == Some(Punct::ColonColon)
            || Self::punct_of(self.tok_at(i)) == Some(Punct::ColonColon)
        {
            i += if Self::punct_of(self.tok_at(i)) == Some(Punct::ColonColon) { 1 } else { 2 };
            name_loc = self.tok_at(i).span.lo;
        }
        let written = Self::punct_of(self.tok_at(i + 1)) == Some(Punct::Less);
        let (c, args) = self.parse_concept_name_or(not_concept)?;
        let valid = self.s.check_type_constraint_args(c, &args, written, full, name_loc);
        Some((c, args, valid))
    }

    /// [`Self::parse_type_constraint`]'s concept name and arguments,
    /// reporting `not_concept` at a name that is not a concept.
    fn parse_concept_name_or(&mut self, not_concept: DiagId) -> Option<(DeclId, Vec<TemplateArg>)> {
        let qual = self.parse_nested_name().ok()?;
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let name = self.ident()?;
        let NameClass::Concept(c) = self.s.classify_name(name, qual) else {
            self.error_here(not_concept);
            return None;
        };
        let name_span = self.bump().span;
        let mut args = Vec::new();
        let mut tid = None;
        if self.at(Punct::Less) {
            let cap = self.s.capture_template_id_from_class(NameClass::Concept(c), qual, None);
            let (parsed_args, langle, rangle) = self.parse_template_arg_list()?;
            tid = self.record_template_id(
                cap,
                Some(DeclName::ident(name)),
                name_span,
                (langle, rangle),
                kiln_ast::written_refs::TemplateIdContext::TypeConstraint,
                qual.is_some(),
                false,
            );
            args = parsed_args;
        }
        // A type-constraint's concept name (spec/ast.md §18.4), after its
        // arguments' names.
        if let Some(id) =
            self.s.note_written_decl_name(name_span, Some(c), RefRole::Concept, link, false)
        {
            self.s.link_template_id_entry(tid, id);
        }
        Some((c, args))
    }

    /// `template < params > class|typename ...? TT? (= id-expression)?`
    /// ([temp.param]/1).
    fn parse_template_template_param(&mut self) -> bool {
        let tloc = self.bump().span.lo;
        let Some(l_angle) = self.expect(Punct::Less) else { return false };
        let ttp_lo = self.s.written_ref_len();
        self.s.act_on_template_template_params_start(tloc, l_angle);
        let r_angle = self.parse_template_param_list_tail();
        let requires = if self.at_kw(Kw::Requires) {
            self.bump();
            self.parse_requires_clause()
        } else {
            None
        };
        let params = self.s.act_template_head(requires, r_angle);
        let ttp_hi = self.s.written_ref_len();
        let mut keyless = false;
        let mut kind = (TtpKind::Type, Loc::INVALID);
        let typename_kw = match self.kw() {
            Some(Kw::Class) => {
                self.bump();
                false
            }
            // P2841R7 [temp.param]/1: `concept` (concept-tt-parameter) or
            // `auto` (variable-tt-parameter), at clang compatibility 22
            // (clang 19 reports the missing key).
            Some(k @ (Kw::Concept | Kw::Auto)) if self.s.clang_compat >= 22 => {
                let concept = k == Kw::Concept;
                if self.std < Std::Cxx26 {
                    let id = if concept {
                        DiagId::parse_ext_concept_template_param
                    } else {
                        DiagId::parse_ext_variable_template_template_param
                    };
                    let d = self.s.diag(id, self.loc());
                    self.emit(d);
                }
                kind = (if concept { TtpKind::Concept } else { TtpKind::Variable }, self.loc());
                self.bump();
                false
            }
            Some(Kw::Typename) => {
                // [temp.param]/1 before C++17: only `class` (clang
                // ext_template_template_param_typename).
                if self.std < Std::Cxx17 {
                    let d = self.s.diag(DiagId::parse_template_template_param_typename, self.loc());
                    self.emit(d);
                }
                self.bump();
                true
            }
            _ => {
                self.missing_template_template_param_key();
                keyless = true;
                false
            }
        };
        // The parameter's name, or none before `= , > >> ...`; anything
        // else fails the parameter (clang: "expected identifier").
        let named = self.ident().is_some() && self.kw().is_none();
        if !named
            && !self.at(Punct::Ellipsis)
            && !self.at(Punct::Equal)
            && !self.at(Punct::Comma)
            && !self.at_greater()
        {
            let d = self.s.diag(DiagId::parse_expected, self.loc()).arg("identifier");
            self.emit(d);
            self.s.act_on_finish_template_decl();
            return false;
        }
        let (pack, name, at) = self.parse_param_pack_and_name();
        let p = self.s.act_on_template_template_param(params, typename_kw, pack, name, at);
        self.s.note_head_ttp_span(ttp_lo, ttp_hi, p);
        if kind.0 != TtpKind::Type {
            self.s.act_on_ttp_kind(p, kind.0, kind.1);
        }
        if keyless {
            self.s.act_on_keyless_template_template_param(p);
        }
        // Its name is not in scope in its own default
        // ([basic.scope.pdecl]/9).
        let ok = self.parse_template_template_param_default(p);
        self.s.act_on_template_param_end(p);
        self.ext_tparam = Some(p);
        ok
    }

    /// A template template parameter's head followed by neither `class`
    /// nor `typename` ([temp.param]/1). Clang 19 always reports it; clang
    /// 22 only where the user plausibly forgot the key: before a name, `,`,
    /// `>`, `>>` or `...`, or at `struct` (replaced, so consumed). Either
    /// way the parameter recovers as a type template template parameter.
    fn missing_template_template_param_key(&mut self) {
        let is_struct = self.at_kw(Kw::Struct);
        let next = if is_struct { self.pos() + 1 } else { self.pos() };
        let t = self.tok_at(next);
        let plausible = (matches!(t.kind, TokKind::Identifier(_)) && self.kw_of(t).is_none())
            || matches!(
                Self::punct_of(t),
                Some(Punct::Comma | Punct::Greater | Punct::GreaterGreater | Punct::Ellipsis)
            );
        if self.s.clang_compat < 22 || plausible {
            let keys = if self.std >= Std::Cxx17 { "'class' or 'typename'" } else { "'class'" };
            let d =
                self.s.diag(DiagId::parse_class_on_template_template_param, self.loc()).arg(keys);
            self.emit(d);
        }
        if is_struct {
            self.bump();
        }
    }

    /// `= id-expression` of template template parameter `p`
    /// ([temp.param]/10): the default must name a class template, an
    /// alias template or a template template parameter, written as a
    /// whole template argument (clang's `ParseTemplateTemplateArgument`).
    /// Anything else is "must be a class template" at the token after
    /// what was parsed, and the parameter is skipped to `,`/`>` (false).
    /// A variable template or concept is, at clang compatibility 22, a
    /// template argument of the wrong kind (clang 22 parses it as a
    /// template name for P2841's template template parameters).
    #[allow(
        clippy::too_many_lines,
        reason = "parses default template template argument and region"
    )]
    fn parse_template_template_param_default(&mut self, p: DeclId) -> bool {
        let Some(eq) = self.eat(Punct::Equal) else {
            return true;
        };
        let def_lo = self.s.written_ref_len();
        // The default argument's location (clang's diagnostics point there).
        let at = self.loc();
        // An invalid qualifier (`K::x` with `K` a class template) was
        // diagnosed; the name after it is still consumed, then rejected.
        let (qual, bad_qual) = match self.parse_nested_name_nns() {
            Ok(q) => (q, false),
            Err(()) => (None, true),
        };
        // `nns template name` ([temp.names]/5).
        let link = if qual.is_some() { self.nns_link } else { RefQualifier::NONE };
        let template_kw = qual.is_some() && self.eat_kw(Kw::Template).is_some();
        let dep = qual.as_ref().is_some_and(|q| self.s.is_dependent_ctx(q.ctx));
        // A template-id (`K<int>`) is one annotation token to clang, so the
        // error points at its start and the skip passes its arguments.
        if let Some(n) = self.ident()
            && self.kw().is_none()
            && Self::punct_of(self.peek(1)) == Some(Punct::Less)
            && !bad_qual
            && matches!(
                self.s.classify_name(n, qual.map(|q| q.ctx)),
                NameClass::TypeTemplate(_)
                    | NameClass::VarTemplate(_)
                    | NameClass::Concept(_)
                    | NameClass::FunctionTemplate(_)
            )
        {
            let d =
                self.s.diag(DiagId::parse_default_template_template_param_not_template, self.loc());
            self.bump();
            let _ = self.parse_template_arg_list();
            self.emit(d);
            return false;
        }
        let name = match self.ident() {
            Some(n) if self.kw().is_none() => Some((n, self.bump().span.lo)),
            _ => None,
        };
        let ellipsis = self.eat(Punct::Ellipsis);
        let at_end = matches!(
            Self::punct_of(self.tok()),
            Some(Punct::Comma | Punct::Greater | Punct::GreaterGreater)
        );
        let arg = match name {
            Some((n, nl)) if at_end && !bad_qual => {
                if let (true, true, Some(q)) = (dep, template_kw, qual) {
                    let tn = self
                        .s
                        .ast
                        .types
                        .template_name(TemplateName::DependentIdentifier { nns: q.nns, name: n });
                    Some(tn)
                } else {
                    match self.s.classify_name(n, qual.map(|q| q.ctx)) {
                        NameClass::TypeTemplate(d) => {
                            self.s.check_template_name_access(n, qual.map(|q| q.ctx), d, nl);
                            Some(self.s.template_name_for(d))
                        }
                        // A concept or variable template for a parameter
                        // of that kind (P2841R7); sema checks the kinds.
                        NameClass::VarTemplate(d) | NameClass::Concept(d)
                            if self.s.ttp_kind(p) != TtpKind::Type =>
                        {
                            self.s.check_template_name_access(n, qual.map(|q| q.ctx), d, nl);
                            Some(self.s.template_name_for(d))
                        }
                        NameClass::VarTemplate(d) | NameClass::Concept(d)
                            if self.s.clang_compat >= 22 =>
                        {
                            if ellipsis.is_none() {
                                self.s.act_on_wrong_kind_ttp_default(d, nl);
                                return true;
                            }
                            None
                        }
                        _ => None,
                    }
                }
            }
            _ => None,
        };
        // A pack expansion of a name that is not a pack makes the
        // argument invalid ([temp.variadic]/5).
        let arg = match (arg, ellipsis) {
            (Some(_), Some(l)) => {
                let d = self.s.diag(DiagId::sema_pack_expansion_without_packs, l);
                self.emit(d);
                None
            }
            (a, _) => a,
        };
        let Some(tn) = arg else {
            let d =
                self.s.diag(DiagId::parse_default_template_template_param_not_template, self.loc());
            self.emit(d);
            return false;
        };
        if self.s.records_written_refs()
            && let Some((n, nl)) = name
        {
            // The default's template name (spec/ast.md §18.4).
            let hi = self.s.token_end_of(nl).unwrap_or(nl);
            let lookup = (n, qual.map(|q| q.ctx));
            let span = kiln_source::Span::new(nl, hi);
            self.s.note_written_template_arg(span, TemplateArg::template(tn), link, lookup);
        }
        self.s.act_on_template_param_default(p, TemplateArg::template(tn), eq, at);
        let def_hi = self.s.written_ref_len();
        self.s.note_default_arg_region(p, def_lo, def_hi);
        true
    }

    /// A parameter-declaration as a non-type template parameter
    /// ([temp.param]/2).
    fn parse_non_type_param(&mut self) -> bool {
        let start = self.loc();
        let nttp_lo = self.s.written_ref_len();
        // [dcl.type.general]/3: clang's `IsTemplateParamOrArg`.
        self.next_tag_site = Some(kiln_sema::TagSite::TypeSpecifier);
        let ds = self.parse_decl_specifiers(DeclaratorContext::Prototype);
        if ds.is_empty() {
            self.error_here(DiagId::parse_expected_template_param);
            return false;
        }
        let mut d = Declarator::new(DeclaratorContext::Prototype, start);
        d.site = DeclSite::TemplateParam;
        // An unnamed `int...` / `int&...` is a pack here: a template
        // parameter list has no C variadic ellipsis ([temp.param]/1).
        let saved = std::mem::replace(&mut self.pack_hint, true);
        self.with_greater_op(false, |s| s.parse_declarator(&mut d));
        self.pack_hint = saved;
        // A `...` after the declarator is misplaced (`T a...`, `Ts......a`):
        // diagnosed before the parameter's Sema action (clang reports it
        // inside the declarator, ahead of its type diagnostics), and the
        // parameter is the pack.
        let mut pack = d.ellipsis.take().is_some();
        let end = self.loc();
        if self.at(Punct::Ellipsis) {
            let at = self.loc();
            self.bump();
            self.misplaced_declarator_ellipsis(&d, at);
            pack = true;
        }
        let mut info = self.s.act_on_param_declarator(&ds, &d);
        let nttp_hi = self.s.written_ref_len();
        // An unnamed parameter is located where its name would be
        // (clang's identifier location of an abstract declarator).
        if info.name.is_none() {
            info.loc = end;
        }
        let mut ok = true;
        // The default, then the parameter: its locus is after its complete
        // template-parameter ([basic.scope.pdecl]/9), so the declarations
        // in the default precede it (spec/ast.md §4.6).
        let mut default = None;
        if let Some(eq) = self.eat(Punct::Equal) {
            let def_lo = self.s.written_ref_len();
            let at = self.loc();
            // P2308R1: a braced-init-list default ([temp.param]/12).
            let saved_nttp = self.s.set_parsing_nttp_default(true);
            let e = if self.at(Punct::LBrace) {
                self.parse_init_list().ok().map(|l| self.s.act_on_braced_template_arg(&l))
            } else {
                self.with_greater_op(false, Self::parse_constant_expr)
            };
            self.s.set_parsing_nttp_default(saved_nttp);
            let def_hi = self.s.written_ref_len();
            match e {
                Some(e) => default = Some((e, eq, at, def_lo, def_hi)),
                None => ok = false,
            }
        }
        let place = self.s.performer_from_type_head(ds.type_head);
        let p = self.s.act_on_non_type_template_param(&info, pack, place);
        self.s.note_head_nttp_span(nttp_lo, nttp_hi, p);
        if let Some((e, eq, at, def_lo, def_hi)) = default {
            let a = self.s.builder().template_arg_expr(e);
            self.s.act_on_template_param_default(p, a, eq, at);
            self.s.note_default_arg_region(p, def_lo, def_hi);
        }
        // Its name is not in scope in its own default
        // ([basic.scope.pdecl]/9).
        self.s.act_on_template_param_end(p);
        self.ext_tparam = Some(p);
        ok
    }

    // -- template argument lists -------------------------------------------------------

    /// The `>` closing a template parameter or argument list. Before
    /// C++11 a `>>` there is two tokens' worth of brackets written as one
    /// (C++03 [temp.names]/3): clang's
    /// `err_two_right_angle_brackets_need_space`, then split as from C++11.
    fn close_angle_list(&mut self) -> Loc {
        if self.std < Std::Cxx11 && !self.s.is_c() && self.at(Punct::GreaterGreater) {
            self.error_here(DiagId::parse_two_right_angle_brackets_need_space);
        }
        self.split_greater()
    }

    /// `< template-argument-list? >` at the `<` ([temp.names]/1).
    /// Returns the arguments and the `<` and `>` locations; `None` after
    /// a syntax error, recovered past the list.
    pub(crate) fn parse_template_arg_list(&mut self) -> Option<(Vec<TemplateArg>, Loc, Loc)> {
        // The arguments of a template-id in a declarator qualifier are not
        // the scope being entered: in `F<T, typename X<T>::type>::f`,
        // `X<T>` is an ordinary dependent specialization, not the current
        // instantiation of `X` ([temp.dep.type]/1; clang parses template
        // arguments with `EnteringContext` false). Likewise, arguments
        // inside a base-specifier or mem-initializer are ordinary type-ids
        // or expressions, not the base-specifier's class-name.
        let saved = self.s.set_entering_context(false);
        // Template arguments are a type's (spec/ast.md §18.12.8).
        let r =
            self.in_mangled_type(|p| p.without_base_type_name(Self::parse_template_arg_list_in));
        self.s.set_entering_context(saved);
        r
    }

    fn parse_template_arg_list_in(&mut self) -> Option<(Vec<TemplateArg>, Loc, Loc)> {
        if !self.stack_ok() {
            return None;
        }
        let record_clauses = self.s.ast.clause_extents.is_on();
        let tmpl_name_loc = if record_clauses { self.prev_lo() } else { Loc::INVALID };
        let arg_head = self.prev_lo();
        // The argument-list span describes syntax even when substitution
        // keys are off. note_arg_list itself checks whether refs are on.
        let arg_lo = self.s.ast.written_refs.len() as u32;
        let end = self.skip_template_args(self.pos());
        let l = self.bump().span.lo;
        let mut args = Vec::new();
        let mut locs = Vec::new();
        let mut clause_items = Vec::new();
        let mut ok = true;
        self.template_arg_list_depth += 1;
        if !self.at_greater() {
            loop {
                let item_first = self.loc();
                locs.push(item_first);
                let bare = self.at_bare_var_or_concept_arg();
                let name_loc = self.template_arg_name_loc();
                let Some(a) = self.parse_template_argument() else {
                    ok = false;
                    break;
                };
                let item_last = self.prev_lo();
                args.push(a);
                if record_clauses {
                    clause_items.push(kiln_ast::clause_extents::TemplateArgItemExtent {
                        first: item_first,
                        last: item_last,
                        comma: Loc::INVALID,
                    });
                }
                // A template name argument is located at its name, after
                // any qualifier (clang's `TemplateArgumentLoc::getLocation`).
                if let (ArgView::Template(_), Some(n), Some(at)) =
                    (a.view(), name_loc, locs.last_mut())
                {
                    *at = n;
                }
                // An invalid argument ends the list (clang's
                // `ParseTemplateArgumentList`): a variable template or
                // concept named alone is invalid as an expression.
                if bare
                    && matches!(a.view(), ArgView::Expr { expr, .. } if self.s.is_error_expr(expr))
                    && let Some((close, _)) = end
                {
                    while self.pos() < close && !self.at_eof() {
                        self.bump();
                    }
                    break;
                }
                let Some(comma) = self.eat(Punct::Comma) else {
                    break;
                };
                if record_clauses && let Some(last) = clause_items.last_mut() {
                    last.comma = comma;
                }
            }
        }
        self.template_arg_list_depth -= 1;
        if ok && self.at_greater() {
            let r = self.close_angle_list();
            if record_clauses {
                self.s.ast.clause_extents.record_template_args(tmpl_name_loc, l, r, clause_items);
            }
            self.s.set_template_arg_locs(locs, r);
            let arg_hi = self.s.ast.written_refs.len() as u32;
            self.s.ast.written_refs.note_arg_list(arg_head, arg_lo, arg_hi, l, r);
            return Some((args, l, r));
        }
        if ok {
            self.error_here(DiagId::parse_template_args_expected_gt);
        }
        // Recover to the list's end found by lookahead.
        if let Some((close, _)) = end {
            while self.pos() < close && !self.at_eof() {
                self.bump();
            }
            if self.pos() == close && self.at_greater() {
                self.split_greater();
            }
        }
        None
    }

    /// One template-argument, with a trailing `...` ([temp.names]/1,
    /// [temp.arg]/2: a type-id wins an ambiguity).
    fn parse_template_argument(&mut self) -> Option<TemplateArg> {
        debug_assert!(
            self.template_arg_list_depth > 0,
            "parse_template_argument called outside parse_template_arg_list_in"
        );
        // `decltype(e)::name` (WP-119): the parenthesized operand is
        // parsed with `>` as an operator.
        self.with_greater_op(true, Self::annotate_decltype_scope_here);
        // A class template name alone is a template template argument,
        // not a deduced class type placeholder ([dcl.type.class.deduct]/2
        // allows no placeholder here). A name qualified by a namespace, or
        // by the class the template is a member of, is the template and
        // never an injected-class-name, even inside the template's own
        // definition (libstdc++ `_UnClos<__negate, std::_Expr, _Clos>`
        // in `_Expr`, [temp.local]/1).
        let ctad_name = matches!(
            self.scan_name_qual_at(self.pos()),
            Some((_, false, NameClass::TypeTemplate(d), _, q))
                if self.names_ctad_template(q, d)
        );
        let a = if ctad_name && let Some(t) = self.at_template_name_arg() {
            t
        } else if self.at_splice()
            && let Some(end) = self.splice_spec_end(self.pos())
            && self.at_template_arg_end(end)
            && !matches!(
                Self::punct_of(self.tok_at(end)),
                Some(Punct::GreaterEqual | Punct::GreaterGreaterEqual)
            )
        {
            // [temp.names]/1 (P2996): a splice-specifier (or
            // splice-specialization-specifier) forming the whole
            // template-argument is ill-formed; it must be written
            // `typename [:r:]`, `template [:r:]` or `([:r:])`. A splice
            // starting a longer argument (`[:r:] + 1`, `[:r:]::type`)
            // takes the paths below, and so does one followed by `>=` or
            // `>>=`: a single token that is an operator of the constant-
            // expression ([lex.pptoken], [temp.names]/4 splits only `>>`).
            // GCC 16.1 accepts `[:vt:]<2>` here; the draft does not
            // (WP-830).
            let loc = self.loc();
            self.error_here(DiagId::parse_splice_template_arg_unparenthesized);
            while self.pos() < end && !self.at_eof() {
                self.bump();
            }
            let e = self.s.act_on_error_expr(&[], loc);
            self.s.builder().template_arg_expr(e)
        } else if self.is_cxx_type_id_at(self.pos(), TypeIdContext::AsTemplateArgument).0 {
            // A template argument admits no class-specifier.
            self.next_tag_site = Some(kiln_sema::TagSite::NoDefinition);
            TemplateArg::ty(
                self.with_greater_op(false, |p| p.parse_type_id_into(None, DeclSite::TemplateArg))?,
            )
        } else if let Some(t) = self.at_template_name_arg() {
            t
        } else if self.at(Punct::LBrace) {
            // P2308R1 ([temp.arg.nontype]/1): a braced-init-list
            // initializes the template parameter.
            let l = self.parse_init_list().ok()?;
            let e = self.s.act_on_braced_template_arg(&l);
            self.s.builder().template_arg_expr(e)
        } else {
            let e = self.with_greater_op(false, Self::parse_template_argument_expr);
            self.s.builder().template_arg_expr(e?)
        };
        match self.eat(Punct::Ellipsis) {
            Some(l) => Some(self.s.act_pack_expansion_arg(a, l)),
            None => Some(a),
        }
    }

    /// Whether the next template-argument is a variable template or
    /// concept named alone (followed by the argument's end).
    fn at_bare_var_or_concept_arg(&self) -> bool {
        matches!(
            self.scan_name_qual_at(self.pos()),
            Some((end, false, NameClass::VarTemplate(_) | NameClass::Concept(_), _, _))
                if self.bare_name_ends_at(end) && self.at_template_arg_end(end)
        )
    }

    /// Where the template name of a qualified template-argument naming a
    /// template is (`N::K` is at `K`), if the next argument is one.
    fn template_arg_name_loc(&self) -> Option<Loc> {
        match self.scan_name_qual_at(self.pos())? {
            (
                end,
                false,
                NameClass::TypeTemplate(_) | NameClass::VarTemplate(_) | NameClass::Concept(_),
                _,
                Some(_),
            ) if end > self.pos() + 1 && self.bare_name_ends_at(end) => {
                Some(self.tok_at(end - 1).span.lo)
            }
            _ => None,
        }
    }

    /// Whether the name scanned up to token `end` ends with its
    /// identifier (no template arguments follow it).
    fn bare_name_ends_at(&self, end: usize) -> bool {
        end > 0 && self.ident_of(self.tok_at(end - 1)).is_some()
    }

    /// Whether token `i` ends a template-argument.
    fn at_template_arg_end(&self, i: usize) -> bool {
        matches!(
            Self::punct_of(self.tok_at(i)),
            Some(
                Punct::Comma
                    | Punct::Greater
                    | Punct::GreaterGreater
                    | Punct::Ellipsis
                    | Punct::GreaterEqual
                    | Punct::GreaterGreaterEqual
            )
        )
    }

    /// Whether qualified lookup in `q` found class template `d` itself:
    /// `q` is a namespace or `d`'s own class, never a class whose lookup
    /// finds an injected-class-name.
    fn names_member_template(&self, q: DeclId, d: DeclId) -> bool {
        let decls = &self.s.ast.decls;
        matches!(decls.get(q).kind(), DeclKind::Namespace | DeclKind::TranslationUnit)
            || decls.get(d).ctx() == Some(q)
    }

    /// Whether class template name `d` (qualified by `q`, if any) is a
    /// deduced class type placeholder here ([dcl.type.class.deduct]/1):
    /// unqualified outside its own definition, or qualified by a scope in
    /// which lookup finds the template itself, even inside its definition
    /// (`::n::X{a}` in `X`'s constructor, [temp.local]/1).
    pub(crate) fn names_ctad_template(&self, q: Option<DeclId>, d: DeclId) -> bool {
        self.s.is_ctad_template(d)
            || q.is_some_and(|q| {
                self.s.ast.decls.get(d).kind() == DeclKind::ClassTemplate
                    && self.names_member_template(q, d)
            })
    }

    /// A template-argument that is an id-expression naming a class or
    /// alias template or a template template parameter
    /// ([temp.arg.template]/1): consumed, as a template name.
    fn at_template_name_arg(&mut self) -> Option<TemplateArg> {
        if !self.s.records_written_refs() {
            return self.at_template_name_arg_inner();
        }
        let start = self.pos();
        // The name's tokens, read before the parse (the token window
        // keeps only a few tokens behind).
        let end = self.scan_name_qual_at(start).map_or(start, |x| x.0);
        let toks: Vec<Token> = (start..end).map(|i| self.tok_at(i)).collect();
        let m = self.s.written_ref_mark();
        let a = self.at_template_name_arg_inner()?;
        // The template name is the last token taken (spec/ast.md §18.4).
        let taken = self.pos().saturating_sub(start);
        if taken > 0
            && taken <= toks.len()
            && let Some(name) = self.ident_of(toks[taken - 1])
        {
            // A qualifier parsed as one left its link; one taken as
            // tokens (the lookahead classified it) is recorded here.
            let parsed = m.is_some_and(|m| self.s.ast.written_refs.len() > m.entries as usize);
            let (link, qual) = if taken == 1 {
                (RefQualifier::NONE, None)
            } else if parsed {
                (self.nns_link, None)
            } else {
                self.note_scanned_qualifier(&toks[..taken - 1])
            };
            self.s.note_written_template_arg(toks[taken - 1].span, a, link, (name, qual));
        }
        Some(a)
    }

    /// Records the components of the nested-name-specifier written as
    /// `toks` that the lookahead classified and the parse took without
    /// parsing (`N::M::` before a template template argument's name):
    /// the qualifier link after it, and its scope. A template-id
    /// component ends the walk (its arguments were not parsed).
    fn note_scanned_qualifier(&mut self, toks: &[Token]) -> (RefQualifier, Option<DeclId>) {
        let mut i = 0;
        let mut link = RefQualifier::NONE;
        let mut ctx = None;
        if let Some(t) = toks.first().filter(|&&t| Self::punct_of(t) == Some(Punct::ColonColon)) {
            link = self.s.ast.written_refs.global_link(t.span.lo);
            ctx = Some(self.s.ast.tu);
            i += 1;
        }
        while i + 1 < toks.len() {
            if self.kw_of(toks[i]) == Some(Kw::Template) {
                i += 1;
                continue;
            }
            let Some(n) = self.ident_of(toks[i]) else { break };
            if Self::punct_of(toks[i + 1]) != Some(Punct::ColonColon) {
                break;
            }
            let d = match self.s.classify_nested_name(n, ctx) {
                NameClass::Namespace(d) | NameClass::Type(_, d) => Some(d),
                _ => None,
            };
            link = self.s.note_written_nns_decl(toks[i].span, d, link);
            let Some(d) = d else { return (link, None) };
            ctx = Some(d);
            i += 2;
        }
        (link, ctx)
    }

    fn at_template_name_arg_inner(&mut self) -> Option<TemplateArg> {
        let (end, split, class, _, qual) = self.scan_name_qual_at(self.pos())?;
        // `nns template name` with a dependent `nns` ([temp.names]/5,
        // [temp.arg.template]/1). A member template of a dependent
        // specialization that is not the current instantiation (`X<T>::
        // template M`, found in `X`'s primary pattern by the lookahead)
        // is a dependent template name too: the member is looked up again
        // in the specialization `X<T>` becomes ([temp.dep.type]/6).
        let dep_qual = qual.is_some_and(|q| self.s.is_dependent_ctx(q));
        // A member template of a specialization not instantiated yet
        // (`Q::fn`, `Q` a typedef of `quote<int>`) was found in the
        // template's pattern by the lookahead; it is looked up again
        // below once the qualifier is parsed, which instantiates the
        // specialization ([temp.inst]/2, [basic.lookup.qual]/1).
        let via_pattern = qual.is_some_and(|q| self.s.uninstantiated_spec_template(q).is_some());
        let template_kw = end >= 2 && self.kw_of(self.tok_at(end - 2)) == Some(Kw::Template);
        let dep_name = (matches!(class, NameClass::Dependent) && template_kw)
            || ((dep_qual || via_pattern) && matches!(class, NameClass::TypeTemplate(_)));
        let d = match class {
            _ if dep_name => None,
            NameClass::TypeTemplate(d) => Some(d),
            // A variable template or concept alone is a template name at
            // clang 22 (P2841, `ParseTemplateTemplateArgument`); the
            // argument check reports it against its parameter.
            // (The scan takes a variable template's arguments: `v<T>`
            // is an expression.)
            NameClass::VarTemplate(_) | NameClass::Concept(_) if !self.bare_name_ends_at(end) => {
                return None;
            }
            NameClass::VarTemplate(d) | NameClass::Concept(d) if self.s.clang_compat >= 22 => {
                Some(d)
            }
            NameClass::Concept(_) => None,
            _ => return None,
        };
        if split || !self.at_template_arg_end(end) {
            return None;
        }
        // Before clang 22 a concept alone is a concept-id missing its
        // arguments: "too few template arguments for concept".
        if let NameClass::Concept(c) = class
            && d.is_none()
            && !dep_name
        {
            let loc = self.tok_at(end - 1).span.lo;
            while self.pos() < end {
                self.bump();
            }
            return Some(self.s.act_bare_concept_template_arg(c, loc));
        }
        let Some(d) = d else {
            let begin = self.loc();
            let qual = self.parse_nested_name_nns().ok()??;
            let template_kw = self.eat_kw(Kw::Template).is_some();
            let n = self.ident()?;
            let at = self.loc();
            self.bump();
            // Without `template`, a member of an unknown specialization
            // is not a template name ([temp.res.general]/3): `C<A<n>::B>`
            // passes an expression, which a template template parameter
            // rejects (clang `ParseTemplateTemplateArgument`; WP-1471).
            if !template_kw && self.s.is_dependent_ctx(qual.ctx) {
                let e =
                    self.s.act_dependent_scope_ref(qual.nns, DeclName::ident(n), None, begin, at);
                return Some(self.s.builder().template_arg_expr(e));
            }
            // `X<T>::template M` inside `X` names the current
            // instantiation's member ([temp.dep.type]/1), found now.
            if !self.s.is_dependent_ctx(qual.ctx)
                && let NameClass::TypeTemplate(d) = self.s.classify_name(n, Some(qual.ctx))
            {
                let underlying = self.s.template_name_for(d);
                let tn = self.s.ast.types.template_name(TemplateName::Qualified {
                    nns: qual.nns,
                    template_kw,
                    underlying,
                });
                return Some(TemplateArg::template(tn));
            }
            let tn = self
                .s
                .ast
                .types
                .template_name(TemplateName::DependentIdentifier { nns: qual.nns, name: n });
            return Some(TemplateArg::template(tn));
        };
        // Check the resolved template name where the argument is written.
        if let Some(n) = self.ident_of(self.tok_at(end - 1)) {
            let at = self.tok_at(end - 1).span.lo;
            self.s.check_template_name_access(n, qual, d, at);
        }
        // `nns template name` naming a member template found now keeps
        // its qualifier and keyword as written ([temp.names]/5).
        let template_kw = end >= 2 && self.kw_of(self.tok_at(end - 2)) == Some(Kw::Template);
        let underlying = self.s.template_name_for(d);
        // A qualified variable template or concept keeps its qualifier
        // for the argument check's "use of variable template 'N::v'".
        let var_or_concept = matches!(class, NameClass::VarTemplate(_) | NameClass::Concept(_));
        if (template_kw || var_or_concept)
            && qual.is_some()
            && let Ok(Some(q)) = self.parse_nested_name_nns()
        {
            self.eat_kw(Kw::Template);
            self.bump();
            let tn = self.s.ast.types.template_name(TemplateName::Qualified {
                nns: q.nns,
                template_kw,
                underlying,
            });
            return Some(TemplateArg::template(tn));
        }
        while self.pos() < end {
            self.bump();
        }
        Some(TemplateArg::template(underlying))
    }

    /// The template-id `name < args >` with `name` (already classified as
    /// `class`, at `name_loc`) at the current `<`, returning the selection
    /// attempts raised ONLY by this template-id's own `act_template_id_in_parse`
    /// and the `<`/`>` source locations of the parsed template-argument-list.
    pub(crate) fn parse_template_id_rest_with_angles(
        &mut self,
        class: NameClass,
        name: Symbol,
        name_loc: Loc,
    ) -> (Result<TemplateIdRef, ()>, kiln_sema::AttemptBuf, Option<(Loc, Loc)>) {
        let Some((args, langle, rangle)) = self.parse_template_arg_list() else {
            return (Err(()), kiln_sema::AttemptBuf::new(), None);
        };
        let (NameClass::TypeTemplate(d)
        | NameClass::VarTemplate(d)
        | NameClass::FunctionTemplate(d)
        | NameClass::Concept(d)) = class
        else {
            let text = self.s.ast.symbols().as_str(name).to_owned();
            let msg = self.s.diag(DiagId::sema_no_template_named, name_loc).arg(text);
            self.emit(msg);
            return (Err(()), kiln_sema::AttemptBuf::new(), Some((langle, rangle)));
        };
        let tn = self.s.template_name_for(d);
        let collecting = self.s.push_attempt_collector();
        let res =
            self.s.act_template_id_in_parse(tn, &args, name_loc, self.parsing_alias_template_rhs);
        let attempts =
            if collecting { self.s.pop_attempt_collector() } else { kiln_sema::AttemptBuf::new() };
        (res, attempts, Some((langle, rangle)))
    }

    /// At `typename name ;` or `typename name<args> ;` in a
    /// type-requirement: the type-name has no nested-name-specifier.
    /// At `typename` in a requirement-seq: whether the
    /// typename-specifier is followed by `(` or `{`, an explicit type
    /// conversion that starts a simple requirement (`typename T::type();`,
    /// [expr.prim.req.simple]) rather than a type-requirement (clang's
    /// tentative parse in `ParseRequiresExpression` takes the type
    /// requirement only before `;`).
    fn typename_requirement_is_expression(&self) -> bool {
        let mut p = self.pos() + 1;
        loop {
            let t = self.tok_at(p);
            match (t.kind, self.kw_of(t)) {
                (TokKind::Punct(Punct::ColonColon), _) | (_, Some(Kw::Template)) => p += 1,
                (_, Some(Kw::Decltype)) => match self.skip_balanced(p + 1) {
                    Some(after) => p = after,
                    None => return false,
                },
                (_, Some(_)) => return false,
                (TokKind::Punct(Punct::LParen | Punct::LBrace), _) => return true,
                _ if self.ident_of(t).is_some() => {
                    p += 1;
                    if self.tok_at(p).kind == TokKind::Punct(Punct::Less) {
                        match self.skip_template_args(p) {
                            Some((close, false)) => p = close + 1,
                            _ => return false,
                        }
                    }
                }
                _ => return false,
            }
        }
    }

    fn unqualified_type_requirement(&self) -> bool {
        let p = self.pos() + 1;
        if self.ident_of(self.tok_at(p)).is_none() {
            return false;
        }
        match self.tok_at(p + 1).kind {
            // A pack-index-specifier is no type-name: "expected a
            // qualified name after 'typename'".
            TokKind::Punct(Punct::ColonColon | Punct::Ellipsis) => false,
            TokKind::Punct(Punct::Less) => match self.skip_template_args(p + 1) {
                Some((close, false)) => {
                    self.tok_at(close + 1).kind != TokKind::Punct(Punct::ColonColon)
                }
                _ => false,
            },
            _ => true,
        }
    }

    // -- typename-specifiers -----------------------------------------------------------

    /// `typename nested-name-specifier template? name (< args >)?`
    /// ([temp.res.general]/3) at `typename`.
    pub(crate) fn parse_typename_specifier(&mut self) -> Option<QualType> {
        self.parse_typename_specifier_in(None).0
    }

    /// [`Self::parse_typename_specifier`] in the decl-specifier-seq of a
    /// declaration in context `ctx`, which selects clang's recovery from
    /// an unqualified name (spec/parse.md, typename-specifiers).
    pub(crate) fn parse_typename_specifier_in(
        &mut self,
        ctx: Option<DeclaratorContext>,
    ) -> (Option<QualType>, Option<kiln_sema::performer::TypeHead>) {
        self.bump();
        if self.at_splice() && self.typename_splice_scope_end().is_some() {
            // `typename [: r :] < args > :: name`: after `typename` the
            // `<` opens the splice's template arguments ([temp.names]/3)
            // without `template`, and the specialization is the scope
            // of the qualified name (the pending first component).
            let loc = self.loc();
            let (e, close) = self.parse_splice_specifier().unzip();
            let ty = e.and_then(|e| {
                let cap = self.s.capture_template_id_fixed(
                    kiln_ast::written_refs::TemplateIdRecognitionBasis::SpliceTemplate,
                );
                let (args, l, r) = self.parse_template_arg_list()?;
                let _ = self.record_template_id(
                    cap,
                    None,
                    kiln_source::Span::new(loc, close.unwrap_or(loc)),
                    (l, r),
                    kiln_ast::written_refs::TemplateIdContext::Reflection,
                    false,
                    false,
                );
                self.s.act_on_splice_template_type(e, &args, loc, r)
            });
            if self.at(Punct::ColonColon) {
                let qual = ty.and_then(|t| self.s.act_on_nested_name_decltype(t, loc, true));
                self.set_decltype_scope(qual, loc);
            }
        } else if self.at_splice() && self.decltype_scope_end(self.pos()).is_none() {
            // A bare splice has no terminal type name. Preserve the
            // cursor across names parsed inside its operand.
            let previous_type_name = self.last_tname;
            let ty = self.parse_splice_type();
            self.last_tname = previous_type_name;
            return (ty, None);
        }
        let Ok(qual) = self.parse_nested_name_nns() else {
            // clang annotates the whole (invalid) typename-specifier: the
            // components after a qualifier that failed (an incomplete
            // class, [temp.inst]/2) are consumed without a second error.
            self.skip_after_failed_qualifier();
            return (None, None);
        };
        let Some(q) = qual else {
            let at = self.loc();
            let d = self.s.diag(DiagId::parse_expected_qualified_after_typename, at);
            self.emit(d);
            if self.ident().is_none() {
                self.typename_failed = ctx.is_some();
                return (None, None);
            }
            let pack_index = self.peek_is(1, Punct::Ellipsis) && self.peek_is(2, Punct::LSquare);
            if ctx == Some(DeclaratorContext::Prototype)
                && let Some(first) = self.param_recovery
                && (pack_index || first)
            {
                // clang's tentative parse of the first parameter reports
                // the name once more; the parameter list ends at it.
                if first {
                    let d = self.s.diag(DiagId::parse_expected_qualified_after_typename, at);
                    self.emit(d.allow_duplicate());
                }
                self.param_abort = true;
                return (None, None);
            }
            if !pack_index && ctx.is_some() {
                // clang recovers by skipping the `typename` when the name
                // is a type; otherwise the name is left for the
                // declarator and the decl-specifier-seq ends
                // (`template <typename static U>`: "expected ',' or '>'").
                let Some(n) = self.ident() else {
                    return (None, None);
                };
                if let NameClass::Type(ty, _) = self.s.classify_name(n, None) {
                    self.bump();
                    return (Some(ty), None);
                }
                self.typename_failed = true;
                return (None, None);
            }
            self.bump();
            if pack_index {
                // clang consumes the pack-index-specifier `T...[i]` with
                // the name.
                self.bump();
                let mut depth = 0usize;
                while !self.at_eof() {
                    let p = Self::punct_of(self.tok());
                    self.bump();
                    match p {
                        Some(Punct::LSquare | Punct::LParen | Punct::LBrace) => depth += 1,
                        Some(Punct::RSquare | Punct::RParen | Punct::RBrace) => {
                            depth = depth.saturating_sub(1);
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                self.typename_pack_index = Some((at, self.expected_loc()));
            }
            return (None, None);
        };
        self.parse_qualified_type_rest(q, TagKeyword::Typename, None)
    }

    /// The `template? name (< args >)?` after qualifier `q` naming a type:
    /// a dependent name type (with keyword `kw`) when `q` is dependent,
    /// else the type found by qualified lookup.
    pub(crate) fn parse_qualified_type_rest(
        &mut self,
        q: Qualifier,
        kw: TagKeyword,
        friend_via: Option<&mut Option<DeclId>>,
    ) -> (Option<QualType>, Option<kiln_sema::performer::TypeHead>) {
        if !self.s.records_written_refs() {
            let mut unused = kiln_sema::AttemptBuf::new();
            let mut unused_tid = None;
            return (
                self.parse_qualified_type_rest_inner(
                    q,
                    kw,
                    friend_via,
                    &mut unused,
                    &mut unused_tid,
                ),
                None,
            );
        }
        // The name after the qualifier, and its qualifier link (the
        // qualifier was parsed just before; spec/ast.md §18.4).
        let link = self.nns_link;
        let at = self.pos() + usize::from(self.at_kw(Kw::Template));
        // Read before the parse: the token window keeps only a few
        // tokens behind.
        let name = self.ident_of(self.tok_at(at));
        let span = self.tok_at(at).span;
        let less = self.next_is_less(at + 1);
        let mut attempts = kiln_sema::AttemptBuf::new();
        let mut tid = None;
        let ty = self.parse_qualified_type_rest_inner(q, kw, friend_via, &mut attempts, &mut tid);
        let mut head = None;
        let mut place = None;
        if self.pos() > at
            && let Some(name) = name
        {
            let template_id = self.pos() > at + 1 && less;
            let ctad = ty.is_some_and(|t| self.s.written_is_ctad(t));
            let role = if template_id || ctad { RefRole::Template } else { RefRole::Type };
            let lookup = Some((name, Some(q.ctx)));
            if let Some(id) = self.s.note_written_type_found(span, ty, None, role, link, lookup) {
                if template_id && !ctad {
                    self.s.note_written_formed(id, ty);
                }
                self.s.link_template_id_entry(tid, id);
                self.last_tname = Some(id);
                head = Some(kiln_sema::performer::TypeHead::written(id, span.lo));
                place = Some(kiln_sema::performer::Performer::written_type(id, span.lo));
            }
        }
        if !attempts.is_empty() {
            if let Some(p) = place {
                self.s.attach_selection_attempts(p, attempts);
            } else {
                self.s.propagate_selection_attempts(attempts);
            }
        }
        (ty, head)
    }

    #[allow(clippy::too_many_lines, reason = "the qualified type-name forms in one place")]
    fn parse_qualified_type_rest_inner(
        &mut self,
        q: Qualifier,
        kw: TagKeyword,
        friend_via: Option<&mut Option<DeclId>>,
        attempts_out: &mut kiln_sema::AttemptBuf,
        tid_out: &mut Option<kiln_ast::written_refs::TemplateIdRecognitionId>,
    ) -> Option<QualType> {
        let nns_end = self.prev_end();
        let template_loc = self.eat_kw(Kw::Template);
        let template_kw = template_loc.is_some();
        let Some(name) = self.ident() else {
            self.error_here(DiagId::parse_expected_unqualified_id);
            return None;
        };
        // `typename T::template X` with no template argument list
        // ([temp.names]/6; clang's `TryAnnotateTypeOrScopeToken`, which
        // gives up on the type).
        if kw == TagKeyword::Typename
            && template_kw
            && self.tok_at(self.pos() + 1).kind != TokKind::Punct(Punct::Less)
        {
            self.s.diag_missing_template_arg_list(self.loc());
            return None;
        }
        let name_span = self.bump().span;
        let name_loc = name_span.lo;
        if self.s.is_dependent_ctx(q.ctx) || self.s.is_unentered_dependent_member_qualifier(q.ctx) {
            let targs = if self.at(Punct::Less) {
                let cap = if let Some(keyword_loc) = template_loc {
                    self.s.capture_template_id_fixed(
                        kiln_ast::written_refs::TemplateIdRecognitionBasis::ExplicitTemplateKeyword {
                            keyword_loc,
                        },
                    )
                } else {
                    self.s.capture_template_id_fixed(
                        kiln_ast::written_refs::TemplateIdRecognitionBasis::DependentMember,
                    )
                };
                let (args, langle, rangle) = self.parse_template_arg_list()?;
                *tid_out = self.record_template_id(
                    cap,
                    Some(DeclName::ident(name)),
                    name_span,
                    (langle, rangle),
                    kiln_ast::written_refs::TemplateIdContext::Type,
                    true,
                    false,
                );
                Some(self.s.ast.types.arg_list(&args))
            } else {
                None
            };
            return Some(self.s.act_dependent_name_at(q.nns, name, targs, kw, name_loc));
        }
        let mut class = if self.base_specifier {
            self.s.classify_base_class_name(name, Some(q.ctx))
        } else {
            self.s.classify_name(name, Some(q.ctx))
        };
        if !template_kw
            && !self.at(Punct::Less)
            && matches!(class, NameClass::TypeTemplate(_))
            && let Some(c) = self.s.injected_specialization_name(name, Some(q.ctx))
        {
            class = c;
        }
        // [temp.res.general]/5: a typename-specifier names a type
        // (`typename A::f<0>` with `f` a function or variable template:
        // clang `err_typename_refers_to_non_type_template`).
        if kw == TagKeyword::Typename
            && self.at(Punct::Less)
            && matches!(
                class,
                NameClass::FunctionTemplate(_) | NameClass::VarTemplate(_) | NameClass::Concept(_)
            )
        {
            self.s.error(DiagId::sema_typename_refers_to_non_type_template, name_loc);
            let _ = self.parse_template_arg_list();
            return None;
        }
        // `typename D::template B<int>` with `D` the current instantiation
        // and `B` not found in it but possibly in a dependent base: a
        // member of an unknown specialization ([temp.dep.type]/6),
        // looked up at instantiation.
        if template_kw && class == NameClass::Dependent && self.at(Punct::Less) {
            let cap = self.s.capture_template_id_fixed(
                kiln_ast::written_refs::TemplateIdRecognitionBasis::ExplicitTemplateKeyword {
                    keyword_loc: template_loc.unwrap_or(name_loc),
                },
            );
            let (args, langle, rangle) = self.parse_template_arg_list()?;
            *tid_out = self.record_template_id(
                cap,
                Some(DeclName::ident(name)),
                name_span,
                (langle, rangle),
                kiln_ast::written_refs::TemplateIdContext::Type,
                true,
                false,
            );
            let targs = Some(self.s.ast.types.arg_list(&args));
            return Some(self.s.act_dependent_name_at(q.nns, name, targs, kw, name_loc));
        }
        if self.at(Punct::Less) && (template_kw || is_template_class(class)) {
            let cap = self.s.capture_template_id_from_class(class, Some(q.ctx), template_loc);
            if let NameClass::TypeTemplate(d) = class {
                // Ambiguous template-name lookup across namespaces
                // (`W::S<int>` with an `S` in `W` and in an inline
                // namespace of `W`, WP-3856) or distinct base classes
                // (`[class.member.lookup]/6`, except injected-class-names
                // of specializations of one template, `[temp.local]/4`),
                // recovering with the first.
                let check_ambig =
                    matches!(
                        self.s.ast.decls.get(q.ctx).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) || self.s.ambiguous_injected_class_in(name, Some(q.ctx)).is_none();
                if let Some(via) = friend_via {
                    *via = if check_ambig {
                        self.s.diagnose_friend_type_name(name, Some(q.ctx), d, name_loc)
                    } else {
                        self.s.friend_type_name_via(name, Some(q.ctx), d)
                    };
                } else if check_ambig {
                    self.s.diagnose_ambiguous_name(name, Some(q.ctx), name_loc);
                }
                self.s.check_type_name_access(name, Some(q.ctx), d, name_loc);
                self.ctor_template_name(q, name, kw, template_kw, name_loc);
            }
            let (res, attempts, angles) =
                self.parse_template_id_rest_with_angles(class, name, name_loc);
            if let Some(angles) = angles {
                *tid_out = self.record_template_id(
                    cap,
                    Some(DeclName::ident(name)),
                    name_span,
                    angles,
                    kiln_ast::written_refs::TemplateIdContext::Type,
                    true,
                    false,
                );
            }
            *attempts_out = attempts;
            return match res {
                // The qualifier as written is sugar: `'O::I<int>'`.
                Ok(TemplateIdRef::Type(t)) => {
                    let mut named = match self.s.ast.types.view(t.ty()) {
                        kiln_ast::types::TypeView::Elaborated { nns: None, named, .. } => named,
                        _ => t,
                    };
                    if template_kw {
                        named = self.template_kw_name(q.nns, named);
                    }
                    Some(self.s.ast.types.elaborated(kw, Some(q.nns), named))
                }
                _ => None,
            };
        }
        // `D::B` / `typename D::B` with `B` the injected-class-name of a
        // base class template specialization ([class.qual]/2).
        if matches!(class, NameClass::TypeTemplate(_))
            && !template_kw
            && let Some(d) = self.s.inherited_injected_class(name, Some(q.ctx))
        {
            self.s.mark_type_referenced(d);
            let named = self.s.tag_type(d);
            return Some(self.s.ast.types.elaborated(kw, Some(q.nns), named));
        }
        // Found as the injected-class-names of two specializations through
        // different bases: ambiguous ([temp.local]/4, [class.member.lookup]),
        // recovering with the first.
        if matches!(class, NameClass::TypeTemplate(_))
            && !template_kw
            && !self.at(Punct::Less)
            && let Some(d) = self.s.ambiguous_injected_class_in(name, Some(q.ctx))
        {
            self.s.diagnose_ambiguous_name(name, Some(q.ctx), name_loc);
            let named = self.s.tag_type(d);
            return Some(self.s.ast.types.elaborated(kw, Some(q.nns), named));
        }
        // `typename A::X x = a;` with `X` a member class template: a
        // placeholder for a deduced class type ([dcl.type.class.deduct]/1).
        if let NameClass::TypeTemplate(d) = class
            && !template_kw
            && !self.at(Punct::Less)
            && kw == TagKeyword::Typename
            && self.s.is_ctad_template(d)
        {
            self.s.check_type_name_access(name, Some(q.ctx), d, name_loc);
            return Some(self.s.ctad_placeholder(d, Some(q.nns), (name_loc, name_loc)));
        }
        let NameClass::Type(t, d) = class else {
            // `typename D::X` for the current instantiation `D` with a
            // dependent base: looked up at instantiation ([temp.dep.type]/6).
            if let Some(t) = self.s.act_unknown_specialization_type(q, name, kw, name_loc) {
                return Some(t);
            }
            // A reachable type that is not visible ([module.reach]): the
            // missing-import error, then the type is used.
            if class == NameClass::Undeclared
                && !self.at(Punct::Less)
                && let Some(NameClass::Type(t, d)) =
                    self.s.module_hidden_type(name, Some(q.ctx), name_loc)
            {
                self.s.mark_type_referenced(d);
                let kind = self.s.ast.decls.get(d).kind();
                let named =
                    if kiln_sema::lookup::is_tag_kind(kind) { self.s.tag_type(d) } else { t };
                return Some(self.s.ast.types.elaborated(kw, Some(q.nns), named));
            }
            let text = self.s.ast.symbols().as_str(name).to_owned();
            let ctx = self.s.qualifier_desc(q.ctx);
            // clang underlines the nested-name-specifier (WP-421).
            let qual = kiln_source::Span::new(q.loc, nns_end);
            if self.at(Punct::Less) && matches!(class, NameClass::Undeclared | NameClass::Value(_))
            {
                // `std::codecvt_utf8<wchar_t> c;` with no such member, or
                // `R::f<int> z;` with `f` no template ([temp.names]/3:
                // only a template name is followed by `<`): clang's
                // `DiagnoseUnknownTypeName` "no template named 'X' in
                // 'N'", then its argument list is skipped.
                let d = self
                    .s
                    .diag(DiagId::sema_no_member_template, name_loc)
                    .arg(text)
                    .arg(ctx)
                    .range(qual);
                self.emit(d);
                let _ = self.parse_template_arg_list();
                return None;
            }
            let d = self
                .s
                .diag(DiagId::sema_typename_nested_not_found, name_loc)
                .arg(text)
                .arg(ctx)
                .range(qual);
            self.emit(d);
            return None;
        };
        if let Some(via) = friend_via {
            *via = self.s.diagnose_friend_type_name(name, Some(q.ctx), d, name_loc);
        } else if self.base_specifier {
            self.s.diagnose_base_class_ambiguity(name, Some(q.ctx), name_loc);
        } else {
            self.s.diagnose_ambiguous_name(name, Some(q.ctx), name_loc);
        }
        // [class.qual]/2: `C::C` names C's constructors, not the class,
        // where the name is not a class-name (clang's `getTypeName`
        // `err_out_of_line_qualified_id_type_names_constructor`; the type
        // is still used). GCC's `-fpermissive` accepts it (a GCC
        // permerror; clang has no such mode).
        if kw == TagKeyword::None && !self.s.permissive && self.s.names_own_class(q.ctx, name, d) {
            let text = format!("'{}'", self.s.ast.symbols().as_str(name));
            let m = self.s.diag(DiagId::sema_qualified_ctor_name_as_type, name_loc).arg(text);
            self.emit(m);
        } else if kw == TagKeyword::Typename && self.s.names_own_class(q.ctx, name, d) {
            // `typename C::C`: clang's -Winjected-class-name extension
            // warning, the type is used (WP-1903).
            let text = self.s.ast.symbols().as_str(name).to_owned();
            let m = self
                .s
                .diag(DiagId::sema_qualified_ctor_name_despite_keyword, name_loc)
                .arg(text)
                .arg(1u8)
                .arg(0u8);
            self.emit(m);
        }
        self.s.mark_type_referenced(d);
        if kw == TagKeyword::Typename {
            self.s.check_typename_type_name_access(name, Some(q.ctx), d, name_loc);
        } else {
            self.s.check_type_name_access(name, Some(q.ctx), d, name_loc);
        }
        let kind = self.s.ast.decls.get(d).kind();
        if kind == DeclKind::UnresolvedUsingTypename {
            self.s.note_unresolved_using_loc(d, name_loc);
        }
        let named = if kiln_sema::lookup::is_tag_kind(kind) { self.s.tag_type(d) } else { t };
        // The qualifier as written is sugar: `'S::P':'int *'`.
        Some(self.s.ast.types.elaborated(kw, Some(q.nns), named))
    }

    /// [class.qual]/2: `C::C<args>` in a type with `q` naming the class
    /// `C` names its constructors: clang's error "qualified reference to
    /// 'C' is a constructor name rather than a template name", and with a
    /// preceding `typename` or `template` keyword (`kw`, `template_kw`) its
    /// -Winjected-class-name extension warning naming the keyword
    /// (`template` when both). Not after a class-key, nor in a
    /// base-specifier or mem-initializer, where the name is a class-name
    /// (clang's `IsClassName`). The template is used either way (WP-1903).
    fn ctor_template_name(
        &mut self,
        q: Qualifier,
        name: Symbol,
        kw: TagKeyword,
        template_kw: bool,
        name_loc: Loc,
    ) {
        // A base-specifier's or mem-initializer's class-name names the
        // class (clang's `IsClassName`).
        if self.base_type_name
            || !matches!(kw, TagKeyword::None | TagKeyword::Typename)
            || !self.s.qualifier_names_template(q.ctx, name)
        {
            return;
        }
        let text = self.s.ast.symbols().as_str(name).to_owned();
        let d = if kw == TagKeyword::None && !template_kw {
            if self.s.permissive {
                return;
            }
            self.s
                .diag(DiagId::sema_qualified_ctor_name_as_template, name_loc)
                .arg(format!("'{text}'"))
        } else {
            self.s
                .diag(DiagId::sema_qualified_ctor_name_despite_keyword, name_loc)
                .arg(text)
                .arg(0u8)
                .arg(u8::from(template_kw))
        };
        self.emit(d);
    }

    /// The specialization `t` named as `nns::template J<...>`: its
    /// template name becomes the qualified name with the `template`
    /// keyword, which clang keeps as written and prints
    /// (`'O::template J<SA>' (aka 'template J<ns::S>')`, [temp.names]/5).
    /// Sugar only; the canonical type is unchanged.
    fn template_kw_name(&mut self, nns: kiln_ast::NnsId, t: QualType) -> QualType {
        let types = &mut self.s.ast.types;
        let kiln_ast::types::TypeView::TemplateSpecialization { name, args, underlying, alias } =
            types.view(t.ty())
        else {
            return t;
        };
        let underlying_name = match types.template_name_view(name) {
            TemplateName::Qualified { underlying, .. } => underlying,
            _ => name,
        };
        let qn = types.template_name(TemplateName::Qualified {
            nns,
            template_kw: true,
            underlying: underlying_name,
        });
        let r = types.template_specialization(qn, args, underlying, alias);
        if alias {
            types.copy_alias_converted(t.ty(), r.ty());
        }
        QualType::new(r.ty(), t.quals_bits())
    }

    /// True at a type-constraint followed by `auto` or `decltype(auto)`
    /// (a constrained placeholder, [dcl.spec.auto.general]/1).
    pub(crate) fn at_constrained_placeholder(&self) -> bool {
        self.at_constrained_placeholder_at(self.pos())
    }

    pub(crate) fn at_constrained_placeholder_at(&self, i: usize) -> bool {
        let Some((end, false, NameClass::Concept(_), _)) = self.scan_name_at(i) else {
            return false;
        };
        match self.kw_of(self.tok_at(end)) {
            Some(Kw::Auto) => true,
            Some(Kw::Decltype) => {
                Self::punct_of(self.tok_at(end + 1)) == Some(Punct::LParen)
                    && self.kw_of(self.tok_at(end + 2)) == Some(Kw::Auto)
            }
            _ => false,
        }
    }

    /// True at a type-name that [`Parser::parse_template_type_name`]
    /// parses: one with a template argument list or `template` keyword,
    /// or a dependent qualified name that is a type here (followed by a
    /// declarator, [temp.res.general]/4).
    pub(crate) fn at_template_type_name(&self, ctx: DeclaratorContext) -> bool {
        let start = self.pos();
        let Some((end, split, class, _)) = self.scan_name_at(start) else { return false };
        let templ = split
            || (start..end).any(|j| {
                let t = self.tok_at(j);
                Self::punct_of(t) == Some(Punct::Less) || self.kw_of(t) == Some(Kw::Template)
            });
        match class {
            NameClass::Type(..) => templ,
            NameClass::Dependent if end > start + 1 => {
                if split {
                    return true;
                }
                let next = self.tok_at(end);
                // `T::m x`, `T::m const x`, `T::m operator+(int)` (an
                // operator-function-id or conversion-function-id as the
                // declarator-id): no expression continues so.
                if self.ident_of(next).is_some()
                    || self
                        .kw_of(next)
                        .is_some_and(|k| k == Kw::Operator || crate::decl::is_decl_specifier_kw(k))
                {
                    return true;
                }
                match ctx {
                    DeclaratorContext::TypeName => true,
                    DeclaratorContext::Block
                    | DeclaratorContext::Condition
                    | DeclaratorContext::ForInit => false,
                    _ => matches!(
                        Self::punct_of(next),
                        Some(
                            Punct::Star
                                | Punct::Amp
                                | Punct::AmpAmp
                                | Punct::Comma
                                | Punct::RParen
                                | Punct::Ellipsis
                                | Punct::Greater
                                | Punct::GreaterGreater
                                | Punct::Equal
                        )
                    ),
                }
            }
            _ => false,
        }
    }

    /// The committed unqualified class-name of a base, mem-initializer
    /// or elaborated type ([class.derived.general], [class.base.init],
    /// [basic.lookup.elab]). A mem-initializer uses ordinary lookup for
    /// selection so a member can hide the template. Only type templates
    /// compete here. Injected names of one template denote it [temp.local]/4.
    pub(crate) fn class_template_name(
        &mut self,
        name: Symbol,
        loc: Loc,
        type_only: bool,
    ) -> NameClass {
        let class = if type_only {
            self.s.classify_base_class_name(name, None)
        } else {
            self.s.classify_name(name, None)
        };
        if matches!(class, NameClass::TypeTemplate(_))
            && self.s.ambiguous_injected_class(name).is_none()
        {
            self.s.diagnose_base_class_ambiguity(name, None, loc);
        }
        class
    }

    /// A type-name spelled with a template-id or a dependent qualifier in
    /// a decl-specifier-seq: `X<args>`, `N::X<args>::Y`, `T::type`. A
    /// dependent qualified name without `typename` is a type only where
    /// [temp.res.general]/4 (P0634) makes it one; elsewhere (block scope,
    /// a parameter of a function declared with an unqualified
    /// declarator-id at namespace or block scope) it is diagnosed and
    /// parsed as if `typename` were written.
    pub(crate) fn parse_template_type_name(
        &mut self,
        ctx: DeclaratorContext,
        friend_via: Option<&mut Option<DeclId>>,
    ) -> (Option<QualType>, Option<kiln_sema::performer::TypeHead>) {
        let start = self.name_begin();
        let Ok(q) = self.parse_nested_name_nns() else {
            return (None, None);
        };
        match q {
            None => {
                let Some(name) = self.ident() else {
                    return (None, None);
                };
                let name_span = self.bump().span;
                let name_loc = name_span.lo;
                let class = if self.base_type_name {
                    self.class_template_name(name, name_loc, self.base_specifier)
                } else {
                    self.s.classify_name(name, None)
                };
                let cap = self.s.capture_template_id_from_class(class, None, None);
                if let (Some(via), NameClass::TypeTemplate(d)) = (friend_via, class) {
                    *via = self.s.friend_type_name_via(name, None, d);
                }
                let (res, attempts, angles) =
                    self.parse_template_id_rest_with_angles(class, name, name_loc);
                let tid = angles.and_then(|angles| {
                    self.record_template_id(
                        cap,
                        Some(DeclName::ident(name)),
                        name_span,
                        angles,
                        kiln_ast::written_refs::TemplateIdContext::Type,
                        false,
                        false,
                    )
                });
                let ty = match res {
                    Ok(TemplateIdRef::Type(t)) => Some(t),
                    _ => None,
                };
                let mut head = None;
                let mut place = None;
                if self.s.records_written_refs() {
                    let tmpl = match class {
                        NameClass::TypeTemplate(d) => Some(d),
                        _ => None,
                    };
                    if let Some(id) = self.s.note_written_type_found(
                        name_span,
                        ty,
                        tmpl,
                        // Capture the base's type-only lookup before a member
                        // or local variable can hide the template on the re-walk.
                        if self.base_specifier { RefRole::Base } else { RefRole::Template },
                        RefQualifier::NONE,
                        Some((name, None)),
                    ) {
                        if angles.is_some() {
                            self.s.note_written_formed(id, ty);
                        }
                        self.s.link_template_id_entry(tid, id);
                        self.last_tname = Some(id);
                        head = Some(kiln_sema::performer::TypeHead::written(id, name_span.lo));
                        place =
                            Some(kiln_sema::performer::Performer::written_type(id, name_span.lo));
                    }
                }
                if !attempts.is_empty() {
                    if let Some(p) = place {
                        self.s.attach_selection_attempts(p, attempts);
                    } else {
                        self.s.propagate_selection_attempts(attempts);
                    }
                }
                (ty, head)
            }
            Some(q) => {
                if self.s.is_dependent_ctx(q.ctx) || self.s.is_unentered_dependent_qualifier(q.ctx)
                {
                    self.diagnose_missing_typename(q, ctx, start);
                }
                self.parse_qualified_type_rest(q, TagKeyword::None, friend_via)
            }
        }
    }

    /// Whether a dependent qualified type name in context `ctx` needs
    /// `typename` ([temp.res.general]/4, P0634: block scope, a condition,
    /// a for-init-statement, a parameter of a function declared with an
    /// unqualified declarator-id at namespace or block scope).
    /// [`Self::parse_template_type_name`] for the class name of a
    /// base-specifier or mem-initializer, where `typename` is never needed
    /// ([temp.res.general]/4 before P0634 too).
    pub(crate) fn parse_base_type_name(
        &mut self,
        is_base_specifier: bool,
    ) -> (Option<QualType>, Option<kiln_sema::performer::TypeHead>) {
        let saved = std::mem::replace(&mut self.base_type_name, true);
        let saved_spec = std::mem::replace(&mut self.base_specifier, is_base_specifier);
        let res = self.parse_template_type_name(DeclaratorContext::TypeName, None);
        self.base_specifier = saved_spec;
        self.base_type_name = saved;
        res
    }

    /// Runs `f` outside any enclosing base-specifier or mem-initializer
    /// class-name context, saving and restoring both `base_type_name` and
    /// `base_specifier`.
    pub(crate) fn without_base_type_name<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved_type = std::mem::replace(&mut self.base_type_name, false);
        let saved_spec = std::mem::replace(&mut self.base_specifier, false);
        let r = f(self);
        self.base_specifier = saved_spec;
        self.base_type_name = saved_type;
        r
    }

    pub(crate) fn typename_required(&self, ctx: DeclaratorContext) -> bool {
        match ctx {
            DeclaratorContext::Block
            | DeclaratorContext::Condition
            | DeclaratorContext::ForInit => true,
            DeclaratorContext::Prototype => self.param_typename == ParamTypename::Required,
            _ => false,
        }
    }

    /// "missing 'typename' prior to dependent type name" for the
    /// dependent qualified name `q::name` at `start` (the name follows),
    /// where `ctx` requires `typename`; it is parsed as if written.
    /// Elsewhere `typename` is implied (P0634), an extension before C++20
    /// (clang `ext_implicit_typename`).
    fn diagnose_missing_typename(&mut self, q: Qualifier, ctx: DeclaratorContext, start: Loc) {
        let required = self.typename_required(ctx);
        if !required && (self.std >= Std::Cxx20 || self.base_type_name) {
            return;
        }
        let k = usize::from(self.at_kw(Kw::Template));
        if let Some(name) = self.ident_of(self.tok_at(self.pos() + k)) {
            let text = format!("{}{}", self.s.nns_str(q.nns), self.s.ast.symbols().as_str(name));
            if !required {
                let id = if self.s.clang_compat >= 22 {
                    DiagId::parse_ext_missing_typename
                } else {
                    DiagId::parse_ext_missing_typename_19
                };
                let d = self.s.diag(id, start).arg(text);
                self.emit(d);
                return;
            }
            let d = self.s.diag(DiagId::parse_missing_typename, start).arg(text);
            self.emit(d);
            if ctx == DeclaratorContext::Prototype {
                self.param_typename = ParamTypename::Missing;
            }
        }
    }

    /// A type found in a class that is dependent but not the current
    /// instantiation (`L::U` for a local class `L` of a function template,
    /// outside `L`; [temp.dep.type]/1) is a dependent qualified name: it
    /// needs `typename` where one is required (clang classifies it as a
    /// dependent name; kiln keeps the type it found).
    pub(crate) fn check_missing_typename_in_class(
        &mut self,
        q: Qualifier,
        ctx: DeclaratorContext,
        start: Loc,
    ) {
        if self.typename_required(ctx) && self.s.is_unentered_dependent_qualifier(q.ctx) {
            self.diagnose_missing_typename(q, ctx, start);
        }
    }

    // -- requires-clauses and requires-expressions -------------------------------------

    /// The trailing requires-clause of function declarator `d`
    /// ([dcl.decl.general]/1: `declarator requires-clause`).
    pub(crate) fn parse_trailing_requires(&mut self, d: &mut Declarator) {
        if !self.at_kw(Kw::Requires) || !d.is_function_declarator() {
            return;
        }
        self.bump();
        let scope = self.s.act_on_start_trailing_requires(d);
        let lo = self.s.written_ref_len();
        d.trailing_requires = self.with_decl_order_exempt(Self::parse_requires_clause);
        if d.trailing_requires.is_some() {
            self.s.note_head_constraint_span(lo);
            d.trailing_requires_refs =
                self.s.ast.written_refs.subst_keys_on().then(|| (lo, self.s.written_ref_len()));
        }
        self.s.act_on_end_trailing_requires(scope);
    }

    /// The constraint-logical-or-expression of a requires-clause after
    /// `requires` ([temp.pre]/1, [temp.pre]/9): primary expressions
    /// joined by `&&` and `||`.
    pub(crate) fn parse_requires_clause(&mut self) -> Option<ExprId> {
        // Mangled with a constrained template (spec/ast.md §18.12.8).
        self.in_mangled_type(Self::parse_requires_clause_in)
    }

    fn parse_requires_clause_in(&mut self) -> Option<ExprId> {
        // A requires-clause's atomic constraints are manifestly
        // constant-evaluated at satisfaction time ([temp.constr.atomic],
        // [expr.const]/22): parse in a constant-evaluated context so immediate
        // calls are neither wrapped/leaked into pending candidates nor missed
        // by pattern-context tracking.
        self.s.enter_constraint();
        let res = (|| {
            let mut lhs = self.parse_constraint_and()?;
            while self.at(Punct::PipePipe) {
                let l = self.bump().span.lo;
                let rhs = self.parse_constraint_and()?;
                lhs = self.s.act_on_constraint_binary(BinaryOp::LOr, lhs, rhs, l);
            }
            self.s.act_on_requires_clause(lhs)
        })();
        self.s.exit_constraint();
        if let Some(req) = res
            && !self.s.ast.exprs.get(req).deps().contains(kiln_ast::expr::ExprDeps::ERROR)
        {
            self.note_non_gluing_rparen();
        }
        res
    }

    fn parse_constraint_and(&mut self) -> Option<ExprId> {
        let mut lhs = self.parse_constraint_primary()?;
        while self.at(Punct::AmpAmp) {
            let l = self.bump().span.lo;
            let rhs = self.parse_constraint_primary()?;
            lhs = self.s.act_on_constraint_binary(BinaryOp::LAnd, lhs, rhs, l);
        }
        Some(lhs)
    }

    /// A primary-expression of a requires-clause ([temp.pre]/9). A unary
    /// expression, a postfix operator other than a call, or a binary
    /// operator binding tighter than `&&` needs parentheses (clang's
    /// `err_unparenthesized_non_primary_expr_in_requires_clause`); it is
    /// recovered by parsing the postfix suffix and the operators above
    /// `&&`, and diagnosed at the result's expression location.
    fn parse_constraint_primary(&mut self) -> Option<ExprId> {
        let non_primary = self.at_non_primary_constraint_start();
        let e = if non_primary {
            self.parse_cast_expr()?
        } else if let Some(crate::keywords::BuiltinKw::Trait(t)) = self.builtin_kw_at(self.pos()) {
            // A builtin type trait is a primary-expression here, as in
            // clang's `ParseCastExpression(PrimaryExprOnly)`:
            // `requires __is_trivially_destructible(T)`.
            self.parse_type_trait(t)
        } else if self.at(Punct::LParen) && self.paren_body_is_constraint_spine(self.pos(), false) {
            let lparen = self.bump().span.lo;
            self.parse_constraint_paren_rest(lparen)?
        } else {
            self.parse_primary_expr()?
        };
        let postfix = self.at(Punct::Period)
            || self.at(Punct::PlusPlus)
            || self.at(Punct::MinusMinus)
            || (self.at(Punct::LSquare) && !self.peek_is(1, Punct::LSquare));
        let binary = self.cur_binop_prec().is_some_and(|p| p > prec::LAND);
        if !(non_primary || postfix || binary) {
            // A non-`bool` atom makes the clause invalid (clang's
            // `CheckConstraintExpression` from the parser).
            if !self.s.check_constraint_expression(e) {
                let loc = self.s.ast.exprs.get(e).loc();
                return Some(self.s.act_on_error_expr(&[e], loc));
            }
            return Some(e);
        }
        let e = if postfix { self.parse_postfix_suffix(e)? } else { e };
        let e = self.parse_rhs_from(e, prec::LAND + 1)?;
        let loc = self.s.ast.exprs.get(e).loc();
        let d = self.s.diag(DiagId::parse_requires_clause_needs_parens, loc);
        self.emit(d);
        Some(e)
    }

    /// Whether the current token starts an expression that is not a
    /// primary-expression (clang's `NotPrimaryExpression` in
    /// `PrimaryExprOnly` mode): a unary operator, `sizeof`, `alignof`,
    /// `noexcept`, `new`, `delete`, a named cast or `typeid`.
    fn at_non_primary_constraint_start(&self) -> bool {
        if let Some(p) = Self::punct_of(self.tok()) {
            return matches!(
                p,
                Punct::PlusPlus
                    | Punct::MinusMinus
                    | Punct::Amp
                    | Punct::Star
                    | Punct::Plus
                    | Punct::Minus
                    | Punct::Tilde
                    | Punct::Exclaim
            );
        }
        matches!(
            self.kw(),
            Some(
                Kw::Sizeof
                    | Kw::Alignof
                    | Kw::GnuAlignof
                    | Kw::DataSizeof
                    | Kw::Noexcept
                    | Kw::New
                    | Kw::Delete
                    | Kw::StaticCast
                    | Kw::ConstCast
                    | Kw::ReinterpretCast
                    | Kw::DynamicCast
                    | Kw::Typeid
            )
        )
    }

    /// `requires (params)? { requirement-seq }` at `requires`
    /// ([expr.prim.req.general]/1).
    pub(crate) fn parse_requires_expression(&mut self) -> ExprId {
        let loc = self.bump().span.lo;
        let body = self.s.act_on_requires_expr_start(loc);
        let mut params = Vec::new();
        if let Some(open) = self.eat(Punct::LParen) {
            self.s.act_on_start_requires_params();
            while !self.at(Punct::RParen) && !self.at_eof() {
                let start = self.loc();
                let specs_pos = self.pos();
                let ds = self.parse_decl_specifiers(DeclaratorContext::Prototype);
                let specs_end = self.ext_specs_end(specs_pos);
                if ds.is_empty() {
                    let e =
                        self.s.diag(DiagId::parse_expected, self.loc()).arg("parameter declarator");
                    self.emit(e);
                    self.skip_until(&[Punct::RParen], false, false);
                    break;
                }
                let mut d = Declarator::new(DeclaratorContext::Prototype, start);
                d.site = DeclSite::RequiresParam;
                // An abstract pack declarator (`requires(Ts...)`), as in a
                // function's parameter list.
                let hint = ds.base == kiln_sema::TypeSpecKind::Named
                    && ds.named.is_some_and(|t| self.s.has_unexpanded_pack(t));
                let saved = std::mem::replace(&mut self.pack_hint, hint);
                self.parse_declarator(&mut d);
                self.pack_hint = saved;
                let p = self.s.act_on_param_declarator(&ds, &d);
                let idx = u16::try_from(params.len()).unwrap_or(u16::MAX);
                let pid = self.s.act_on_requires_param(body, &p, idx);
                // A parameter's row, as a function parameter's (spec/ast.md
                // §19.1).
                if self.ext_on() {
                    self.ext_locus(Some(pid), self.prev_end());
                    self.ext_declarator(Some(pid), &d, specs_end);
                    self.ext_finish_inner(Some(pid), start);
                }
                params.push(pid);
                if self.eat(Punct::Comma).is_none() {
                    break;
                }
            }
            self.s.act_on_end_requires_params();
            self.expect_closing(Punct::RParen, Punct::LParen, open);
        }
        let mut reqs = Vec::new();
        let Some(lbrace) = self.expect(Punct::LBrace) else {
            return self.s.act_requires_expr(body, &params, &reqs, loc, self.prev_end());
        };
        while !self.at(Punct::RBrace) && !self.at_eof() {
            match self.parse_requirement() {
                Some(r) => reqs.push(r),
                None => {
                    self.skip_until(&[Punct::Semi], false, true);
                }
            }
        }
        let rbrace = self.expect_closing(Punct::RBrace, Punct::LBrace, lbrace);
        self.s.act_requires_expr(body, &params, &reqs, loc, rbrace)
    }

    /// One requirement ([expr.prim.req.general]/1) with its `;`.
    fn parse_requirement(&mut self) -> Option<Requirement> {
        let r = if self.at(Punct::LBrace) {
            // compound-requirement ([expr.prim.req.compound]).
            let open = self.bump().span.lo;
            let Some(expr) = self.parse_expression() else {
                self.skip_until(&[Punct::RBrace], false, true);
                return None;
            };
            self.expect_closing(Punct::RBrace, Punct::LBrace, open);
            let noexcept = self.eat_kw(Kw::Noexcept);
            let mut constraint = None;
            if self.eat(Punct::Arrow).is_some() {
                // [expr.prim.req.compound]/1: what follows `->` is a
                // type-constraint, never a type (the Concepts TS form
                // `{ e } -> bool;`; clang
                // `err_requires_expr_expected_type_constraint`).
                let loc = self.loc();
                let missing = DiagId::parse_requires_expr_expected_type_constraint;
                if !self.at(Punct::ColonColon) && self.ident().is_none() {
                    self.error_here(missing);
                    return None;
                }
                let (c, args, valid) = self.parse_type_constraint_or(missing, true)?;
                if valid {
                    constraint = Some(self.s.act_on_return_type_requirement(c, &args, loc));
                }
            }
            Requirement::Compound { expr, noexcept, constraint }
        } else if self.at_kw(Kw::Typename) && !self.typename_requirement_is_expression() {
            // type-requirement ([expr.prim.req.type]): `typename
            // nested-name-specifier? type-name ;`; an unqualified
            // type-name (`typename X<T>;`) is a plain type.
            // The requirement is at its `typename` (clang
            // `TypeRequirement`'s type location begins there).
            let at = self.loc();
            if self.unqualified_type_requirement() {
                self.bump();
                // clang keeps the keyword as `ElaboratedType 'typename X'`.
                let t = self.parse_type_id()?;
                let t = if self.s.is_error_type(t) {
                    t
                } else {
                    self.s.ast.types.elaborated(TagKeyword::Typename, None, t)
                };
                Requirement::Type(t, at)
            } else {
                Requirement::Type(self.parse_typename_specifier()?, at)
            }
        } else if self.at_kw(Kw::Requires) {
            // nested-requirement ([expr.prim.req.nested]).
            self.bump();
            self.s.enter_constraint();
            let e = self.parse_constraint_expr();
            self.s.exit_constraint();
            Requirement::Nested(e?)
        } else {
            Requirement::Simple(self.parse_expression()?)
        };
        self.expect_semi_after("requirement");
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::ends_type_param;
    use kiln_lex::Punct;

    /// [temp.param]/1: the tokens that end a type parameter's name.
    #[test]
    fn type_param_terminators() {
        for p in [Punct::Equal, Punct::Comma, Punct::Greater, Punct::GreaterGreater] {
            assert!(ends_type_param(Some(p)));
        }
        for p in [Punct::Star, Punct::ColonColon, Punct::Less, Punct::GreaterEqual] {
            assert!(!ends_type_param(Some(p)));
        }
        assert!(!ends_type_param(None));
    }
}
