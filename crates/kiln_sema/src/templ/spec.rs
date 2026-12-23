//! Class template partial and explicit specializations and explicit
//! instantiations ([temp.spec.partial], [temp.expl.spec],
//! [temp.explicit]; spec/sema-templates.md §4.4-§4.5, WP-070b).
//!
//! The parser announces `template<>` ([`Sema::act_explicit_spec_start`])
//! and `[extern] template` ([`Sema::act_explicit_inst_start`]); the class
//! template-id after the class-key then goes through
//! [`Sema::act_on_class_template_id_tag`], which also handles a partial
//! specialization (a template head is open) and a plain elaborated
//! reference (`struct X<int>`).

use kiln_ast::decl::{DeclFlags, DeclKind, SubstFailedKind, TagKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::ArgListId;
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, TagKeyword, TemplateArg, TypeFlags};
use kiln_ast::{DeclHead, DeclId, QualType};
use kiln_diag::DiagId;
use kiln_diag::FixIt;
use kiln_source::fx::FxHashSet;
use kiln_source::{Loc, Span};

use super::SpecHeadTarget;
use crate::Sema;
use crate::decl::TagUse;
use crate::declspec::{DeclSpec, Declarator};
use crate::templ::args::ConvertedArgs;
use crate::templ::deduce::{DeducedArgs, Tdk};

/// A declarator-id `v<args>` naming variable template `template` after a
/// template head or `template<>` (see
/// [`Sema::act_on_specialization_declarator_id`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecDeclaratorId {
    /// The variable template (its first declaration).
    pub template: DeclId,
    /// The arguments as written.
    pub args: Vec<TemplateArg>,
    /// Where each argument was written.
    pub arg_locs: Vec<Loc>,
    /// Where the template name was written.
    pub loc: Loc,
    /// The template-id, name to `>`.
    pub range: Span,
    /// Parse-time entry-id span `[lo, hi)` of the template arguments
    /// (`(0, 0)` when `-fkiln-written-ref-keys` is off; WP-4245).
    pub arg_refs: (u32, u32),
}

/// What a class template-id after a class-key declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TagForm {
    /// `template<params> class X<args>`.
    Partial,
    /// `template<> class X<args>` (or the same without `template<>`,
    /// diagnosed).
    ExplicitSpec,
    /// `[extern] template class X<args>;`.
    ExplicitInst {
        /// `extern template`.
        declaration: bool,
        /// Location of the `extern` (or `template`) keyword.
        inst_loc: Loc,
    },
    /// `class X<args>` naming a specialization.
    Reference,
}

impl Sema<'_, '_> {
    /// `template<>` was parsed: the class template-id declared next is an
    /// explicit specialization ([temp.expl.spec]/1). Paired with
    /// [`Sema::act_explicit_spec_end`].
    pub fn act_explicit_spec_start(&mut self, loc: Loc) {
        self.templ.explicit_spec_c_linkage = self.check_explicit_spec_c_linkage(loc);
        self.templ.explicit_spec = Some(loc);
        self.templ.explicit_depth = self.inst.stack.len();
    }

    /// The declaration after `template<>` ended.
    pub fn act_explicit_spec_end(&mut self) {
        self.templ.explicit_spec = None;
        self.templ.explicit_spec_c_linkage = false;
        self.templ.spec_headers.clear();
        self.templ.spec_own_header = None;
    }

    /// The `template` keywords of the leading `template<>` headers of the
    /// declaration whose [`Sema::act_explicit_spec_start`] or
    /// [`Sema::act_member_template_spec_start`] was just called, in
    /// source order. At namespace scope they are matched to the classes
    /// of the declaration's qualifier ([temp.expl.spec]/17; clang's
    /// `MatchTemplateParametersToScopeSpecifier`) and any left over are
    /// extraneous ([`Sema::check_extra_spec_headers`]).
    pub fn act_explicit_spec_headers(&mut self, heads: &[Loc]) {
        self.templ.spec_headers.clear();
        if matches!(
            self.kind_of(self.ctx),
            DeclKind::Namespace | DeclKind::TranslationUnit | DeclKind::LinkageSpec
        ) {
            self.templ.spec_headers.extend_from_slice(heads);
            self.templ.explicit_depth = self.inst.stack.len();
        }
    }

    /// `template<>` followed by a non-empty template head was parsed
    /// (`template<> template<class U> struct A<int>::B {...}`,
    /// [temp.expl.spec]/16): the template declared next specializes a
    /// member template of an implicitly instantiated class. Paired with
    /// [`Sema::act_member_template_spec_end`].
    pub fn act_member_template_spec_start(&mut self, loc: Loc) {
        self.templ.member_spec = Some(loc);
    }

    /// The declaration after `template<> template<...>` ended.
    pub fn act_member_template_spec_end(&mut self) {
        self.templ.member_spec = None;
        self.templ.spec_headers.clear();
    }

    /// `t` redeclares, after `template<> template<...>`, a member
    /// template of an implicitly instantiated class
    /// ([temp.expl.spec]/16): the member template is specialized, so its
    /// specializations are instantiated from this declaration's
    /// definition with its own arguments only (clang's
    /// `setMemberSpecialization`; `getTemplateInstantiationPattern`
    /// stops there).
    pub(crate) fn specialize_member_template(&mut self, t: DeclId) {
        let first = self.ast.first(t);
        if let Some(origin) = self
            .ast
            .templates
            .instantiated_from_map(first)
            .filter(|&x| kiln_ast::templates::is_template_kind(self.kind_of(x)))
        {
            if let (Some(generated), Some(written)) =
                (self.templated_function(first), self.templated_function(origin))
                && generated != written
            {
                self.templ.specialized_signature_sources.entry(generated).or_insert(written);
            }
            self.ast.templates.clear_instantiated_from(first);
        }
    }

    /// `[extern] template` without `<` was parsed: the class template-id
    /// declared next is explicitly instantiated ([temp.explicit]/2).
    /// Paired with [`Sema::act_explicit_inst_end`].
    pub fn act_explicit_inst_start(&mut self, extern_loc: Option<Loc>, loc: Loc) {
        self.templ.explicit_inst = Some((extern_loc, loc));
        self.templ.explicit_inst_named = None;
        self.templ.explicit_depth = self.inst.stack.len();
    }

    /// The specialization or member named by the explicit instantiation
    /// just parsed, for its declaration-extent row (spec/ast.md §19.1).
    /// A rejected instantiation can still name a specialization.
    pub fn take_explicit_inst_named(&mut self) -> Option<DeclId> {
        self.templ.explicit_inst_named.take()
    }

    /// The specialization just named by a written explicit instantiation.
    pub fn explicit_inst_named(&self) -> Option<DeclId> {
        self.templ.explicit_inst_named
    }

    /// The explicit instantiation being parsed names `d`; its first
    /// declaration, the row's key, is returned.
    pub(crate) fn note_explicit_inst_named(&mut self, d: DeclId, declaration: bool) -> DeclId {
        let first = self.ast.first(d);
        if declaration {
            self.ast.written_refs.note_instantiation_extern(first);
        }
        self.templ.explicit_inst_named = Some(first);
        first
    }

    /// Records the exact written declaration `d` (including a redeclaration
    /// created for a subsequent explicit instantiation) as the target of
    /// the directive being parsed (WP-4738).
    pub(crate) fn note_explicit_inst_decl(&mut self, d: DeclId) {
        self.templ.explicit_inst_named = Some(d);
    }

    /// Adopts prototype `ParmVar`s of an explicit-instantiation declarator `d`
    /// onto `owner` (the directive's written declaration, or the lexically
    /// enclosing context when the directive matched nothing) so none stays
    /// unowned or attached to a non-enclosing qualifier scope (spec/ast.md
    /// §18.3, WP-5011).
    pub fn adopt_explicit_inst_params(&mut self, d: &Declarator, owner: DeclId) {
        for c in &d.chunks {
            if let crate::declspec::Chunk::Function { params, .. } = c {
                for p in params {
                    if let Some(pd) = p.decl
                        && self.unowned_params.remove(&pd)
                    {
                        self.ast.decls.set_param_owner(pd, owner);
                    }
                }
            }
        }
        for &pd in &d.scope_params {
            if self.unowned_params.remove(&pd) {
                self.ast.decls.set_param_owner(pd, owner);
            }
        }
    }

    /// [temp.explicit]/3: an explicit instantiation of a function or
    /// variable has no definition. The parser met declarator `d` of one
    /// (`function`: a function declarator) followed by `at`, which is not
    /// its `;` (a body, an initializer, or a `,`; clang's
    /// `ParseDeclarationAfterDeclaratorAndAttributes` and
    /// `ParseFunctionDefinition`). For a template-id declarator-id,
    /// "explicit template instantiation cannot have a definition" at the
    /// name, recovering as an explicit specialization (`template<>`);
    /// otherwise "function/variable cannot be defined in an explicit
    /// instantiation" at `at`, recovering as a plain declaration (the
    /// `template` is ignored).
    pub fn act_explicit_inst_with_definition(&mut self, d: &Declarator, at: Loc, function: bool) {
        let Some((_, template_loc)) = self.templ.explicit_inst else { return };
        if !self.at_explicit_head() {
            return;
        }
        self.templ.explicit_inst = None;
        let template_range = Span::new(template_loc, template_loc.with_offset(8));
        if d.spec_id.is_some() {
            let e = self
                .diag(DiagId::parse_explicit_instantiation_with_definition, d.name_loc())
                .range(template_range)
                .fixit(FixIt::insert(template_loc.with_offset(8), "<>"));
            self.emit(e);
            self.templ.explicit_spec = Some(template_loc);
        } else {
            let e = self
                .diag(DiagId::parse_template_defn_explicit_instantiation, at)
                .arg(if function { 0u8 } else { 2u8 })
                .range(template_range)
                .fixit(FixIt::remove(template_range));
            self.emit(e);
        }
    }

    /// [temp.explicit]/3: an explicit instantiation of a class names a
    /// specialization (`template class X<int>;`), it does not define a
    /// class. A class-specifier with a body and a plain name after
    /// `[extern] template` (`template class x {};`): "class cannot be
    /// defined in an explicit instantiation" at `at` (its `{` or `:`),
    /// recovering as the class definition without the `template`
    /// (clang's `ParseClassSpecifier`).
    pub fn act_explicit_inst_class_definition(&mut self, at: Loc) {
        let Some((_, template_loc)) = self.templ.explicit_inst else { return };
        if !self.at_explicit_head() {
            return;
        }
        self.templ.explicit_inst = None;
        let template_range = Span::new(template_loc, template_loc.with_offset(8));
        let e = self
            .diag(DiagId::parse_template_defn_explicit_instantiation, at)
            .arg(1u8)
            .range(template_range)
            .fixit(FixIt::remove(template_range));
        self.emit(e);
    }

    /// The explicit instantiation ended.
    pub fn act_explicit_inst_end(&mut self) {
        self.templ.explicit_inst = None;
        self.templ.explicit_inst_named = None;
        self.templ.typo_corrected = None;
    }

    /// `class-key X<args>` with `X` naming class template `tmpl`
    /// ([dcl.type.elab], [class.pre]/1): a partial specialization after
    /// a template head ([temp.spec.partial]), an explicit specialization
    /// after `template<>` ([temp.expl.spec]), an explicit instantiation
    /// after `[extern] template` ([temp.explicit]), else a reference to
    /// the specialization. Returns the declared record (`None` for a
    /// dependent reference) and the elaborated type. `Err` after a
    /// diagnostic (a definition's body is then skipped).
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    #[allow(clippy::too_many_arguments, reason = "parsed class template-id tag parts")]
    pub fn act_on_class_template_id_tag(
        &mut self,
        keyword: TagKeyword,
        tmpl: DeclId,
        args: &[TemplateArg],
        qual: Option<crate::using::Qualifier>,
        template_kw: Option<Span>,
        use_: TagUse,
        name_loc: Loc,
        (l_angle, r_angle): (Loc, Loc),
        kw_loc: Loc,
        arg_refs: (u32, u32),
    ) -> Result<(Option<DeclId>, QualType), ()> {
        let qualifier = qual.map(|q| q.ctx);
        let qual_nns = qual.map(|q| q.nns);
        let range = Span::new(name_loc, r_angle.with_offset(1));
        let tmpl = self.ast.first(tmpl);
        let corrected = self.templ.typo_corrected.take() == Some(tmpl);
        let locs = std::mem::take(&mut self.templ.arg_locs);
        let declares = matches!(use_, TagUse::Definition | TagUse::Declaration);
        let is_explicit_inst =
            declares && self.templ.explicit_inst.is_some() && use_ != TagUse::Definition;
        if declares
            && !is_explicit_inst
            && let Some(q) = qual
            && let Some(ident) = self.ast.decls.get(tmpl).name().as_ident()
        {
            // Clang `ActOnClassTemplateSpecialization` passes the template's
            // own DeclContext (not the qualifier's) to
            // `diagnoseQualifiedDeclaration`, so an inline-namespace member
            // specialized via its enclosing namespace only gets DR482 inside
            // that inline namespace, and `-Wtemplate-in-declaration-name` is
            // suppressed whenever DR482 or class-scope qualification fires.
            let dc = self.ast.redecl_context(self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu));
            self.check_qualified_member_tag(dc, ident, name_loc);
            let s = self.ast.symbols().as_str(ident).to_owned();
            self.diagnose_qualified_tag(dc, &s, name_loc, Some(q.nns), template_kw, true);
        }
        let form = if !declares {
            TagForm::Reference
        } else if let Some((ext, template_loc)) = self.templ.explicit_inst.take() {
            if use_ == TagUse::Definition {
                // [temp.explicit]/3: clang's
                // `err_explicit_instantiation_with_definition`, recovering
                // as an explicit specialization.
                let at = template_loc.with_offset(8);
                let d = self
                    .diag(DiagId::parse_explicit_instantiation_with_definition, name_loc)
                    .range(Span::new(template_loc, at))
                    .fixit(FixIt::insert(at, "<>"));
                self.emit(d);
                TagForm::ExplicitSpec
            } else {
                TagForm::ExplicitInst {
                    declaration: ext.is_some(),
                    inst_loc: ext.unwrap_or(template_loc),
                }
            }
        } else if self.has_explicit_spec_head() {
            self.templ.explicit_spec = None;
            if self.templ.explicit_spec_c_linkage {
                self.templ.spec_headers.clear();
                return Err(());
            }
            if self.spec_of_member_of_unspecialized(name_loc) {
                return Err(());
            }
            let _ = self.check_extra_spec_headers(
                qualifier,
                &[],
                Some(SpecHeadTarget::TemplateId(range)),
            );
            TagForm::ExplicitSpec
        } else if self.take_template_head(qualifier).is_some() {
            if self.check_template_c_linkage(Loc::INVALID) {
                self.templ.cur = None;
                return Err(());
            }
            TagForm::Partial
        } else if self.templ.head_mismatch {
            return Err(());
        } else {
            // [temp.expl.spec]/1: `template<>` is required.
            let d = self
                .diag(DiagId::sema_template_spec_needs_header, name_loc)
                .range(range)
                .fixit(FixIt::insert(kw_loc, "template<> "));
            self.emit(d);
            TagForm::ExplicitSpec
        };
        // [expr.prim.id.qual]/3: a declarative nested-name-specifier cannot
        // begin with a decltype-specifier; explicit instantiations and
        // elaborated-type-specifier references/friends are not declarative.
        if matches!(form, TagForm::Partial | TagForm::ExplicitSpec)
            && qual_nns.is_some_and(|n| self.nns_starts_with_decltype(n))
        {
            self.error(DiagId::sema_decltype_in_declarator, name_loc);
        }
        if matches!(form, TagForm::Partial | TagForm::ExplicitSpec)
            && let (Some(q), Some(name)) = (qualifier, self.ast.decls.get(tmpl).name().as_ident())
            && self.diagnose_ambiguous_namespace_redecl(
                q,
                name,
                Some(DeclKind::ClassTemplate),
                name_loc,
            )
        {
            self.templ.cur = None;
            if use_ == TagUse::Definition {
                // Keep the injected class name for member parsing while
                // leaving both primary templates' lookups untouched.
                let h = DeclHead::new(q, DeclName::ident(name), name_loc);
                let mut h = h.flags(DeclFlags::INVALID); // ledger: born invalid
                h.lexical = Some(self.ctx);
                let recovery = self.builder().record(h, Self::tag_kind_of(keyword), None);
                self.builder().unregister_name(recovery);
                self.note_born_invalid(recovery);
                return Ok((Some(recovery), QualType::ERROR));
            }
            return Err(());
        }
        let name = self.template_name_for(tmpl);
        // [dcl.type.elab]/3: a specialization's class-key agrees with the
        // primary's (clang `ActOnClassTemplateSpecialization`), and so does
        // an explicit instantiation's (clang `ActOnExplicitInstantiation`;
        // WP-2547).
        if matches!(form, TagForm::Partial | TagForm::ExplicitSpec | TagForm::ExplicitInst { .. })
            && let Some(pat) = self.pattern_of(tmpl)
            && !self.tag_matches(pat, keyword)
        {
            self.diag_wrong_tag(self.decl_name(tmpl), kw_loc, pat);
        }
        match form {
            TagForm::Partial => {
                let r = self.act_on_partial_spec(
                    keyword, tmpl, qualifier, args, &locs, use_, range, arg_refs,
                );
                self.templ.cur = None;
                let p = r?;
                if let Some(nns) = qual_nns {
                    self.builder().set_decl_qualifier(p, nns);
                }
                // Its value arguments profiled as any dependent
                // template-id's are (WP-3270).
                let list = self.ast.types.arg_list(args);
                let list = self.profile_value_args(list);
                let t = self.ast.types.template_specialization(name, list, None, false);
                Ok((Some(p), self.ast.types.elaborated(keyword, None, t)))
            }
            TagForm::ExplicitSpec => {
                let spec = self.act_on_explicit_class_spec(
                    keyword, tmpl, qualifier, args, &locs, use_, range,
                )?;
                if let Some(nns) = qual_nns {
                    self.builder().set_decl_qualifier(spec, nns);
                }
                Ok((Some(spec), self.spec_tag_type(keyword, name, args, spec)))
            }
            TagForm::ExplicitInst { declaration, inst_loc } => {
                let n = self.decl_name(tmpl);
                // A typo-corrected name was not found by lookup: clang's
                // C++11 rule for an unqualified name applies whatever the
                // standard (WP-2547).
                self.check_explicit_inst_scope_as(
                    tmpl,
                    n,
                    (qualifier.is_some(), corrected),
                    name_loc,
                );
                let spec = self.act_on_explicit_class_inst(
                    keyword,
                    tmpl,
                    qualifier,
                    args,
                    &locs,
                    declaration,
                    Some((inst_loc, qual_nns)),
                    name_loc,
                )?;
                Ok((Some(spec), self.spec_tag_type(keyword, name, args, spec)))
            }
            TagForm::Reference => {
                // [temp.friend]/9: `template<class U> friend struct
                // Y<U*>;` would declare a partial specialization.
                if use_ == TagUse::Friend && self.take_template_head(qualifier).is_some() {
                    let d = self
                        .diag(DiagId::sema_partial_spec_friend, kw_loc)
                        .range(Span::new(l_angle, r_angle.with_offset(1)));
                    self.emit(d);
                    return Err(());
                }
                let injected = self.injected_template_args(name, args);
                let args = injected.as_deref().unwrap_or(args);
                let list = self.ast.types.arg_list(args);
                let dependent = self.template_id_dependent(name, list);
                // A dependent `friend struct X<T>;` ([class.friend]/3,
                // [temp.friend]) stays a dependent type in the pattern's
                // `FriendDecl`; each instantiation of the class befriends
                // the substituted specialization (§4.8).
                // Formed as the same template-id written as a
                // simple-type-specifier is (`act_template_id`), so
                // `friend class It<T, true>;` befriends the type a member's
                // `It<T, true>` names ([temp.type]/1, WP-3270).
                if dependent {
                    let t = self.dependent_tag_template_id(name, tmpl, args, &locs, name_loc)?;
                    if self.is_instantiation_dependent_type(t) {
                        self.note_written_loc(
                            crate::templ::written::WrittenKey::Type(t.without_quals()),
                            name_loc,
                        );
                    }
                    return Ok((None, self.ast.types.elaborated(keyword, None, t)));
                }
                let tmpl = self.ast.first(tmpl);
                let conv = self.check_template_args(tmpl, args, &locs, name_loc)?;
                if conv.by_address {
                    let t = self.by_address_class_type(name, tmpl, args, conv, name_loc);
                    self.note_written_loc(
                        crate::templ::written::WrittenKey::Type(t.without_quals()),
                        name_loc,
                    );
                    return Ok((None, self.ast.types.elaborated(keyword, None, t)));
                }
                let spec = self.class_spec_for_converted(tmpl, conv, args, name_loc)?;
                self.diagnose_template_id_use(spec, name_loc);
                let resolved_list = self.resolved_written_arg_list(args);
                if !self.tag_matches(spec, keyword) {
                    // clang `ActOnTagTemplateIdType`, naming the
                    // specialization type.
                    let rec = self.tag_type(spec);
                    let t = self.ast.types.template_specialization(
                        name,
                        resolved_list,
                        Some(rec),
                        false,
                    );
                    self.diag_wrong_tag(self.ty_str(t), kw_loc, spec);
                }
                let rec = self.tag_type(spec);
                let t =
                    self.ast.types.template_specialization(name, resolved_list, Some(rec), false);
                if self.is_instantiation_dependent_type(t) {
                    self.note_written_loc(
                        crate::templ::written::WrittenKey::Type(t.without_quals()),
                        name_loc,
                    );
                }
                Ok((Some(spec), self.ast.types.elaborated(keyword, None, t)))
            }
        }
    }

    /// The dependent `class-key X<args>` (a reference, not a declaration
    /// of a specialization) for class template `tmpl`: its arguments
    /// checked and converted as the simple-type-specifier's are
    /// ([temp.arg.general]; clang `CheckTemplateArgumentList`, WP-3322),
    /// and the same canonical type formed (WP-3270, WP-3321). `Err` after
    /// a diagnostic.
    fn dependent_tag_template_id(
        &mut self,
        name: kiln_ast::ids::TemplateNameId,
        tmpl: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        name_loc: Loc,
    ) -> Result<QualType, ()> {
        let injected = self.injected_template_args(name, args);
        let args = injected.as_deref().unwrap_or(args);
        let conv = self.check_dependent_template_args_at(tmpl, args, locs, name_loc)?;
        let t = self.dependent_class_spec_type(name, tmpl, args, conv.as_deref(), name_loc);
        self.note_written_loc(crate::templ::written::WrittenKey::Type(t.without_quals()), name_loc);
        Ok(t)
    }

    /// `kw X<args>` sugaring specialization `spec`'s record type.
    fn spec_tag_type(
        &mut self,
        keyword: TagKeyword,
        name: kiln_ast::ids::TemplateNameId,
        args: &[TemplateArg],
        spec: DeclId,
    ) -> QualType {
        let list = self.ast.types.arg_list(args);
        let rec = self.tag_type(spec);
        let t = self.ast.types.template_specialization(name, list, Some(rec), false);
        self.ast.types.elaborated(keyword, None, t)
    }

    /// Whether a (partial or explicit) specialization of `tmpl` may be
    /// declared in the current context ([temp.expl.spec]/3,
    /// [temp.spec.partial.general]/4: a scope in which the primary
    /// template may be defined); diagnoses otherwise. Diagnosed at
    /// namespace scope, the specialization is still declared (true, as
    /// clang's `CheckTemplateSpecializationScope` recovers; WP-1178); in
    /// a class other than the member template's own it is not (false).
    pub(crate) fn check_spec_scope(&mut self, tmpl: DeclId, partial: bool, loc: Loc) -> bool {
        let tctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        let tctx = self.ast.redecl_context(tctx);
        let cur = self.ast.redecl_context(self.ctx);
        if self.kind_of(tctx) == DeclKind::CXXRecord
            || self.kind_of(tctx) == DeclKind::ClassTemplateSpecialization
        {
            return self.check_member_spec_scope(tmpl, partial, loc);
        }
        if self.kind_of(tctx) != DeclKind::Namespace
            && self.kind_of(tctx) != DeclKind::TranslationUnit
        {
            return true;
        }
        let file = matches!(self.kind_of(cur), DeclKind::Namespace | DeclKind::TranslationUnit);
        let class_specialization = !partial
            && self.kind_of(cur) == DeclKind::CXXRecord
            && self.kind_of(tmpl) == DeclKind::ClassTemplate;
        if !(file || class_specialization) || (file && self.encloses(cur, tctx)) {
            return true;
        }
        let var = self.kind_of(tmpl) == DeclKind::VarTemplate;
        let func = self.kind_of(tmpl) == DeclKind::FunctionTemplate;
        let note =
            self.diag(DiagId::note_explicit_spec_template_declared, self.ast.decls.get(tmpl).loc());
        if self.kind_of(tctx) == DeclKind::TranslationUnit {
            // A template of the global namespace: clang's
            // `err_template_spec_redecl_global_scope`.
            let sel = if func { 4u32 } else { u32::from(var) * 2 + u32::from(partial) };
            let d = self
                .diag(DiagId::sema_spec_redecl_global_scope, loc)
                .arg(sel)
                .arg(self.decl_name(tmpl))
                .with_note(note);
            self.emit(d);
            return file;
        }
        if func {
            let id = DiagId::sema_function_spec_not_in_enclosing_ns;
            let d = self
                .diag(id, loc)
                .arg(self.decl_name(tmpl))
                .arg(self.decl_name(tctx))
                .with_note(note);
            self.emit(d);
            return true;
        }
        let id = match (partial, var) {
            (true, false) => DiagId::sema_partial_spec_redecl_scope,
            (false, false) => DiagId::sema_class_spec_not_in_enclosing_ns,
            (true, true) => DiagId::sema_var_partial_spec_redecl_scope,
            (false, true) => DiagId::sema_var_spec_not_in_enclosing_ns,
        };
        let d =
            self.diag(id, loc).arg(self.decl_name(tmpl)).arg(self.decl_name(tctx)).with_note(note);
        self.emit(d);
        file
    }

    /// Clang warns at the written storage specifier. Substitution
    /// reconstructs storage from the pattern's effective storage, which
    /// can be inherited, and supplies no written declarator-id.
    pub(crate) fn warn_explicit_spec_storage(&self, ds: &DeclSpec, d: &Declarator) {
        if d.id_span.is_valid()
            && ds.friend.is_none()
            && let Some((storage, at)) = ds.storage
        {
            let len = u32::try_from(storage.spelling().len()).unwrap_or(0);
            let warning = self
                .diag(DiagId::sema_explicit_spec_storage_class, at)
                .range(Span::new(at, at.with_offset(len)));
            self.emit(warning);
        }
    }

    /// [temp.expl.spec]/3, [temp.spec.partial.general]/4 for a member of
    /// a class (clang's `CheckTemplateSpecializationScope` when the
    /// specialized entity's context is a class): a specialization of
    /// member template `tmpl` (`template<> template<> struct
    /// N::A<int>::C<int>`), or the member specialization of member `tmpl`
    /// of a class template (`template<> struct N::A<int>::I`; `tmpl` is
    /// the pattern's member, which the note names) must be
    /// declared in that class or in a namespace enclosing it. Diagnosed
    /// at `loc` against the class; at namespace scope the specialization
    /// is still declared (true, clang's recovery), in another class it is
    /// not (false). The entity kind selects clang's
    /// `err_template_spec_redecl_out_of_scope` wording.
    pub(crate) fn check_member_spec_scope(
        &mut self,
        tmpl: DeclId,
        partial: bool,
        loc: Loc,
    ) -> bool {
        if !self.inst.stack.is_empty() {
            return true;
        }
        let tctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        let tctx = self.ast.redecl_context(tctx);
        let cur = self.ast.redecl_context(self.ctx);
        let file = matches!(self.kind_of(cur), DeclKind::Namespace | DeclKind::TranslationUnit);
        let ok = if file {
            self.encloses(cur, tctx)
        } else {
            self.ast.first(cur) == self.ast.first(tctx)
        };
        if ok {
            return true;
        }
        let kind = match self.kind_of(tmpl) {
            DeclKind::ClassTemplate => u32::from(partial),
            DeclKind::VarTemplate => 2 + u32::from(partial),
            DeclKind::FunctionTemplate => 4,
            DeclKind::Enum => 8,
            k if k.is_function() => 5,
            DeclKind::Var => 6,
            _ => 7,
        };
        let note =
            self.diag(DiagId::note_explicit_spec_template_declared, self.ast.decls.get(tmpl).loc());
        let d = self
            .diag(DiagId::sema_spec_redecl_out_of_class_scope, loc)
            .arg(kind)
            .arg(self.decl_name(tmpl))
            .arg(self.name_for_diagnostic(tctx))
            .with_note(note);
        self.emit(d);
        file
    }

    /// [expr.prim.id.qual]/3 (WP-1448): an explicit instantiation whose
    /// name is qualified (its nested-name-specifier is declarative) must
    /// inhabit a scope that contains the entity instantiated, i.e. a
    /// namespace enclosing the innermost namespace of `pattern` (the
    /// template, or the member of the class template). `name` is the
    /// entity as clang prints it. An unqualified name is checked only
    /// before C++23: C++11-C++20 [temp.explicit]/5 required the
    /// template's own namespace (or, for an inline one, a namespace of
    /// its enclosing namespace set); P1787 dropped that sentence and the
    /// working draft has no replacement, so from C++23 an unqualified
    /// explicit instantiation found by lookup is valid (clang and GCC
    /// still reject it; docs/status/deviations.md). Diagnosed, the
    /// instantiation still takes effect, as clang's
    /// `CheckExplicitInstantiationScope` recovers. A class or block
    /// scope is rejected by the parser. In C++98 the same rule applies
    /// (WP-1692): C++03 [temp.explicit]/5 asked for the template's own
    /// namespace, and DR 275 relaxed it to the C++11 rule. GCC 16.1
    /// rejects the cases outside an enclosing namespace in C++98 too, but
    /// accepts an unqualified name found in an enclosing namespace through
    /// a using-declaration or using-directive (a pedantic error only from
    /// C++11, g++.dg/cpp0x/explicit-inst1.C); clang 22 gives its
    /// off-by-default `-Wc++11-compat` warnings
    /// (`warn_explicit_instantiation_*_0x`) for all of them. kiln follows
    /// the text in both cases (docs/status/deviations.md).
    pub(crate) fn check_explicit_inst_scope(
        &mut self,
        pattern: DeclId,
        name: String,
        qualified: bool,
        loc: Loc,
    ) {
        self.check_explicit_inst_scope_as(pattern, name, (qualified, false), loc);
    }

    /// [`Sema::check_explicit_inst_scope`]; `corrected`: the unqualified
    /// name was a typo correction ([`Sema::correct_class_template_typo`]),
    /// which lookup did not find, so the C++11-C++20 rule for an
    /// unqualified name applies in every standard (clang's recovery).
    fn check_explicit_inst_scope_as(
        &mut self,
        pattern: DeclId,
        name: String,
        (qualified, corrected): (bool, bool),
        loc: Loc,
    ) {
        if self.inst.stack.len() != self.templ.explicit_depth {
            return;
        }
        let cur = self.ast.redecl_context(self.ctx);
        if !matches!(self.kind_of(cur), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return;
        }
        let mut orig = self.ast.decls.get(pattern).ctx().unwrap_or(self.ast.tu);
        for _ in 0..10_000 {
            if matches!(self.kind_of(orig), DeclKind::Namespace | DeclKind::TranslationUnit) {
                break;
            }
            orig = self.ast.decls.get(orig).ctx().unwrap_or(self.ast.tu);
        }
        let ok = if qualified {
            self.encloses(cur, orig)
        } else {
            self.std >= kiln_lex::Std::Cxx23 && !corrected
                || self.in_enclosing_namespace_set(cur, orig)
        };
        if ok {
            return;
        }
        let note =
            self.diag(DiagId::note_explicit_instantiation_here, self.ast.decls.get(pattern).loc());
        let d = if self.kind_of(orig) == DeclKind::TranslationUnit {
            self.diag(DiagId::sema_explicit_inst_must_be_global, loc).arg(name)
        } else if qualified {
            self.diag(DiagId::sema_explicit_inst_out_of_scope, loc)
                .arg(name)
                .arg(self.decl_name(orig))
        } else {
            self.diag(DiagId::sema_explicit_inst_unqualified_wrong_namespace, loc)
                .arg(self.qualified_decl_name(pattern))
                .arg(self.decl_name(orig))
        };
        self.emit(d.with_note(note));
    }

    /// Whether namespace `cur` is `ns` or, while `ns` is inline, one of
    /// the namespaces enclosing it ([namespace.def.general]/7).
    fn in_enclosing_namespace_set(&self, cur: DeclId, mut ns: DeclId) -> bool {
        let cur = self.ast.first(cur);
        for _ in 0..10_000 {
            if self.ast.first(ns) == cur {
                return true;
            }
            let inline = self
                .ast
                .decls
                .namespace(self.ast.first(ns))
                .is_some_and(kiln_ast::decl::NamespaceData::is_inline);
            match self.ast.decls.get(ns).ctx() {
                Some(p) if inline => ns = self.ast.redecl_context(p),
                _ => return false,
            }
        }
        false
    }

    // -- partial specializations ---------------------------------------------------------

    /// `template<params> class X<args>` ([temp.spec.partial]): checks the
    /// arguments ([temp.spec.partial.general]/8-9) and finds or creates
    /// the partial specialization. The head is in `templ.cur`.
    #[allow(clippy::too_many_arguments, reason = "parsed partial specialization parts")]
    fn act_on_partial_spec(
        &mut self,
        keyword: TagKeyword,
        tmpl: DeclId,
        qualifier: Option<DeclId>,
        args: &[TemplateArg],
        locs: &[Loc],
        use_: TagUse,
        range: Span,
        arg_refs: (u32, u32),
    ) -> Result<DeclId, ()> {
        let name_loc = range.lo;
        let Some(head) = self.templ.cur else { return Err(()) };
        // [temp.spec.partial.general]/9.5 (clang checks class templates
        // only): no default template arguments.
        let params: Vec<DeclId> = {
            let l = *self.ast.templates.param_list(head);
            self.ast.lists.iter::<DeclId>(l.params).collect()
        };
        for p in params {
            if let Some(at) = self.templ.default_locs.get(&p).copied() {
                self.error(DiagId::sema_default_arg_in_partial_spec, at);
            }
        }
        let conv = self.check_partial_args(
            tmpl,
            head,
            args,
            locs,
            false,
            use_ == TagUse::Definition,
            range,
        )?;
        let prev = if let Some(i) = self.find_partial_decl(tmpl, conv.canonical, head) {
            let p = self.ast.templates.partial(i).map(|p| p.partial).ok_or(())?;
            if use_ == TagUse::Definition
                && let Some(def) = self.ast.definition(p)
            {
                // The same partial specialization defined in a global
                // module fragment the current unit does not see: merged,
                // its body skipped silently (spec/modules.md §6).
                if self.module_merge_hidden_definition(def) {
                    return Err(());
                }
                let d = self
                    .diag(DiagId::sema_redefinition, name_loc)
                    .range(range)
                    .arg(self.partial_spec_name(p));
                let d = self.note_prev_partial_def(d, def);
                self.emit(d);
                return Err(());
            }
            Some((p, i))
        } else {
            None
        };
        let n = *self.ast.decls.get(tmpl);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), name_loc);
        if self.ctx != ctx {
            h.lexical = Some(self.ctx);
        }
        let tag = Self::tag_kind_of(keyword);
        let p = match prev {
            Some((prev_decl, prev_i)) => self.builder().class_partial_spec_redecl(
                h,
                tmpl,
                head,
                conv.sugared,
                tag,
                prev_decl,
                prev_i,
            ),
            None => self.builder().class_partial_spec(h, tmpl, head, conv.sugared, tag),
        };
        self.note_spec_written_ns(p, qualifier, self.ctx);
        // The arguments as written (`f(1)`, not its value), beside the
        // converted ones matching and ordering use (spec/ast.md §8.3,
        // WP-3016, WP-3740).
        let w = self.resolved_written_arg_list(args);
        self.ast.templates.set_args_as_written(p, w, false);
        self.note_partial_arg_range(p, range);
        self.note_partial_region(p, head, arg_refs);
        // [basic.link]/14: what its head names (WP-1855).
        self.module_check_head_exposure(p, head);
        if self.kind_of(self.ctx) == DeclKind::CXXRecord {
            self.set_member_access(p);
        }
        self.check_partial_more_specialized(p, range);
        self.check_partial_deducible(p, range);
        Ok(p)
    }

    /// The checks every partial specialization `tmpl<args>` with head
    /// `head` passes ([temp.spec.partial.general]/8-9,
    /// [temp.spec.partial.general]/4): not fully specialized, not the
    /// primary template's own arguments, in an enclosing scope. `var`: a
    /// variable template's; `def`: a definition. The converted
    /// arguments, `Err` after a diagnostic.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn check_partial_args(
        &mut self,
        tmpl: DeclId,
        head: kiln_ast::ids::TemplateParamListId,
        args: &[TemplateArg],
        locs: &[Loc],
        var: bool,
        def: bool,
        range: Span,
    ) -> Result<ConvertedArgs, ()> {
        let name_loc = range.lo;
        if self.spec_args_invalid(args) {
            return Err(());
        }
        let conv = self.check_template_args(tmpl, args, locs, name_loc)?;
        let types = &self.ast.types;
        // A member template of a templated class has a dependent name
        // (`Outer<T>::Inner`), so its non-dependent arguments are left to
        // the deducibility check (clang's `Name.isDependent()` in
        // `ActOnClassTemplateSpecialization`).
        let dependent_name = self.ast.templates.param_list(head).depth > 0;
        if !dependent_name
            && !types.arg_list_flags(conv.canonical).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
        {
            let d = self
                .diag(DiagId::sema_partial_spec_fully_specialized, name_loc)
                .arg(self.decl_name(tmpl));
            self.emit(d);
            return Err(());
        }
        // A constrained partial specialization may repeat the primary's
        // arguments ([temp.spec.partial.general]/9.3: it is more
        // specialized by its constraints).
        let constrained = {
            let mut c = Vec::new();
            let hl = *self.ast.templates.param_list(head);
            self.head_constraints(hl.params, hl.requires, &mut c);
            !c.is_empty()
        };
        // [temp.spec.partial.general]/9.3: the arguments are not the
        // primary template's own parameters in order. They are the head
        // declaration's: a friend first declaration inside a class
        // template has deeper parameters, which no argument names.
        let params = self.template_params(self.head_template(tmpl));
        let conv_args: Vec<TemplateArg> = self.ast.types.args(conv.sugared).to_vec();
        if !constrained
            && params.len() == conv_args.len()
            && params.iter().zip(&conv_args).all(|(&p, &a)| {
                // A parameter pack's argument is converted to a pack
                // of one expansion (`G<Ts...>`), not of one element
                // (`E<M>` for `template <int... N> struct E`).
                let a = match a.view() {
                    ArgView::Pack(l) => match self.ast.types.args(l) {
                        &[e] if self.is_pack_arg(e) => e,
                        _ => return false,
                    },
                    _ => a,
                };
                self.arg_names_param(p, a) && self.same_nttp_type(p, a)
            })
        {
            let d = self
                .diag(DiagId::sema_partial_spec_args_match_primary, name_loc)
                .range(range)
                .arg(u32::from(var))
                .arg(u32::from(def));
            self.emit(d);
            if def
                && !var
                && let Some(prev) = self.pattern_of(tmpl).and_then(|p| self.ast.definition(p))
            {
                let d = self.diag(DiagId::sema_redefinition, name_loc).arg(self.decl_name(tmpl));
                let d = self.note_prev(d, prev, true);
                self.emit(d);
            }
            return Err(());
        }
        if !self.check_spec_scope(tmpl, true, name_loc) {
            return Err(());
        }
        Ok(conv)
    }

    /// Whether a written argument of an explicit or partial
    /// specialization's template-id holds an error (`A<decltype(f())>`
    /// with `f` undeclared): the argument was diagnosed, and the whole
    /// declaration is invalid and dropped, so neither it nor a later
    /// declaration with an equally invalid argument list is reported again
    /// (clang's `CheckTemplateArgumentList` failing in
    /// `ActOnClassTemplateSpecialization` / `ActOnVarTemplateSpecialization`;
    /// WP-1612).
    pub(crate) fn spec_args_invalid(&self, args: &[TemplateArg]) -> bool {
        args.iter().any(|&a| self.ast.types.arg_flags(a).contains(TypeFlags::CONTAINS_ERROR))
    }

    /// Whether argument `a` that names non-type parameter `p` of the
    /// primary template is a parameter of the same type: `template<auto K>
    /// class C; template<class T, T *K> class C<K>` specializes `K`
    /// ([temp.over.link]/6: equivalent non-type template parameters have
    /// equivalent types; clang profiles the parameter's type). True for
    /// any other argument.
    fn same_nttp_type(&self, p: DeclId, a: TemplateArg) -> bool {
        let ArgView::Expr { expr, .. } = a.view() else { return true };
        let mut e = expr;
        if self.ast.exprs.get(e).kind() == ExprKind::PackExpansionExpr {
            e = self.ast.exprs.operand(e);
        }
        if self.ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return true;
        }
        let d = self.ast.exprs.decl(e);
        let ty = |x: DeclId| {
            let t = self.ast.decls.get(x).ty().unwrap_or(QualType::ERROR);
            self.ast.types.canonical(t)
        };
        ty(d) == ty(p)
    }

    /// [temp.spec.partial.general]/9.2 (DR1495; clang's
    /// `checkMoreSpecializedThanPrimary`): partial specialization `p` is
    /// more specialized than its primary template, else
    /// `-Winvalid-partial-specialization` (an error by default) at its
    /// name, with the primary's location noted.
    pub(crate) fn check_partial_more_specialized(&mut self, p: DeclId, range: Span) {
        let loc = range.lo;
        let Some((_, info)) = self.ast.partial_spec_info(p) else { return };
        let tmpl = info.template;
        if !self.not_more_specialized_than_primary(p, loc) {
            return;
        }
        let var = self.kind_of(p) == DeclKind::Var;
        let note = self.diag(DiagId::note_template_decl_here, self.ast.decls.get(tmpl).loc());
        let mut d = self
            .diag(DiagId::sema_partial_spec_not_more_specialized, loc)
            .range(range)
            .arg(u32::from(var))
            .with_note(note);
        for n in self.primary_constraint_notes(p) {
            d = d.with_note(n);
        }
        self.emit(d);
    }

    /// [temp.spec.partial.general]/8 (clang's
    /// `checkTemplatePartialSpecialization`): every parameter of partial
    /// specialization `p` is deducible from its arguments, else it can
    /// never match (`-Wunusable-partial-specialization`). Clang checks a
    /// member template's partial specialization at its definition and
    /// again in each instantiation of the enclosing class, so the
    /// diagnostic is `per_instantiation` (spec/diag.md §7.4).
    pub(crate) fn check_partial_deducible(&mut self, p: DeclId, range: Span) {
        let loc = range.lo;
        let Some((_, info)) = self.ast.partial_spec_info(p) else { return };
        let info = *info;
        let list = *self.ast.templates.param_list(info.params);
        let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(list.params).collect();
        let args: Vec<TemplateArg> = self.ast.types.args(info.canonical).to_vec();
        // Deducing the arguments from themselves leaves exactly the
        // parameters of no deduced context undeduced. A pack expansion
        // of `A` is deduced as a whole (`Ts *...` from `Ts *...`), and one
        // that is not last makes the whole list non-deduced
        // ([temp.deduct.type]/9: `F<T..., int>` deduces no `T`); a function
        // parameter pack that is not last is skipped, the rest still
        // deduced ([temp.deduct.type]/5.7: `X<void(Ts..., T)>` deduces `T`).
        let mut d = DeducedArgs::new(list.depth, params.len());
        d.expansions = true;
        d.self_deduce = true;
        self.push_sfinae_state();
        let r = self.deduce_args(&args, &args, true, &mut d, loc);
        let failed = self.pop_sfinae_state().errors > 0;
        if r != Tdk::Success || failed {
            return;
        }
        let missing: Vec<DeclId> = params
            .iter()
            .zip(&d.args)
            .filter(|(_, a)| matches!(a.view(), ArgView::Null))
            .map(|(&p, _)| p)
            .collect();
        if missing.is_empty() {
            return;
        }
        let var = self.kind_of(p) == DeclKind::Var;
        let mut msg = self
            .diag(DiagId::sema_partial_spec_not_deducible, loc)
            .per_instantiation()
            .range(range)
            .arg(u32::from(var))
            .arg(u32::from(missing.len() > 1));
        for &m in &missing {
            let note = self
                .diag(DiagId::note_non_deducible_parameter, self.ast.decls.get(m).loc())
                .arg(self.decl_name(m));
            msg = msg.with_note(note);
        }
        self.emit(msg);
    }

    /// `X<T *>`: how partial specialization `p` prints as a diagnostic
    /// argument (its unqualified name and its arguments as written, as
    /// clang's `getNameForDiagnostic` without the `q` modifier).
    pub(crate) fn partial_spec_name(&self, p: DeclId) -> String {
        let mut s = self.unqualified_decl_name(p);
        if let Some((_, info)) = self.ast.partial_spec_info(p) {
            let names = crate::names::sema_names(self);
            kiln_ast::types::write_arg_list(&self.ast.types, &names, info.args, &mut s);
        }
        s
    }

    /// `[with T = int, N = 3]`: the deduced arguments `args` of partial
    /// specialization `p` by parameter name.
    pub(crate) fn partial_spec_bindings(&self, p: DeclId, args: ArgListId) -> String {
        let Some((_, info)) = self.ast.partial_spec_info(p) else { return String::new() };
        let list = *self.ast.templates.param_list(info.params);
        let mut s = String::from("[with ");
        let elems = self.ast.types.args(args);
        for (i, (p, &a)) in self.ast.lists.iter::<DeclId>(list.params).zip(elems).enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push_str(&self.decl_name(p));
            s.push_str(" = ");
            s.push_str(&self.binding_arg_str(a));
        }
        s.push(']');
        s
    }

    /// The deduction frame's description: `class template partial
    /// specialization 'X<T *>' [with T = int]`.
    pub(crate) fn partial_spec_desc(&self, p: DeclId, args: Option<ArgListId>) -> String {
        let what = if self.kind_of(p) == DeclKind::Var { "variable" } else { "class" };
        let mut s =
            format!("{what} template partial specialization '{}'", self.partial_spec_name(p));
        if let Some(a) = args {
            s.push(' ');
            s.push_str(&self.partial_spec_bindings(p, a));
        }
        s
    }

    // -- explicit specializations ----------------------------------------------------------

    /// `template<> class X<args>` ([temp.expl.spec]): the specialization,
    /// checked against its previous state (clang's
    /// `CheckSpecializationInstantiationRedecl`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn act_on_explicit_class_spec(
        &mut self,
        keyword: TagKeyword,
        tmpl: DeclId,
        qualifier: Option<DeclId>,
        args: &[TemplateArg],
        locs: &[Loc],
        use_: TagUse,
        range: Span,
    ) -> Result<DeclId, ()> {
        let name_loc = range.lo;
        let (spec, w) = self.explicit_class_spec_arguments(tmpl, args, locs, name_loc)?;
        let (i, info) = self.ast.spec_info(spec).map(|(i, s)| (i, *s)).ok_or(())?;
        match info.kind {
            SpecKind::Undeclared => {}
            SpecKind::ImplicitInstantiation
            | SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => {
                // [temp.expl.spec]/7: declared before the first use that
                // would cause an implicit instantiation.
                let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
                let note = self
                    .diag(DiagId::note_instantiation_required_here, info.point_of_instantiation)
                    .arg(explicit);
                // Clang prints the template-id alone while instantiating
                // a class-scope specialization with its enclosing class.
                let name = if self.kind_of(self.ctx) == DeclKind::CXXRecord
                    && self.inst_template(info.template) != info.template
                {
                    let mut name = self.unqualified_decl_name(tmpl);
                    let names = crate::names::sema_names(self);
                    let args = self.ast.types.canonical_args(info.args);
                    kiln_ast::types::write_arg_list_scoped(
                        &self.ast.types,
                        &names,
                        args,
                        &mut name,
                    );
                    name
                } else {
                    self.decl_ty_str(self.tag_type(spec))
                };
                let d = self
                    .diag(DiagId::sema_spec_after_instantiation, name_loc)
                    .range(range)
                    .arg(name)
                    .with_note(note);
                self.emit(d);
                return Err(());
            }
            SpecKind::ExplicitSpecialization => {
                if use_ == TagUse::Definition
                    && let Some(def) = self.ast.definition(spec)
                {
                    // [basic.def.odr]/15: the same explicit specialization
                    // defined in a global module fragment the current
                    // unit does not see is merged, not redefined; the
                    // body is skipped silently (spec/modules.md §6).
                    if self.module_merge_hidden_definition(def) {
                        return Err(());
                    }
                    let t = self.tag_type(spec);
                    let d = self
                        .diag(DiagId::sema_redefinition, name_loc)
                        .range(range)
                        .arg(self.ty_str(t));
                    let d = self.note_prev(d, def, true);
                    self.emit(d);
                    return Err(());
                }
                // Record every declaration's written arguments before
                // clang 19 possibly overwrites `args_as_written` at the
                // definition (spec/ast.md §8.3, WP-3766).
                self.record_extra_spec_written_args(spec, name_loc, w);
                // clang 19 `ActOnClassTemplateSpecialization` resets the
                // written arguments at the definition; clang 22 keeps the
                // first declaration's.
                if use_ == TagUse::Definition && self.clang_compat < 22 {
                    self.ast.templates.set_args_as_written(spec, w, true);
                }
                let tag = self.spec_redecl_tag(spec, keyword);
                self.take_spec_class_key(spec, keyword);
                let lexical = self.ctx;
                let d = self.builder().class_spec_redecl(spec, lexical, name_loc, tag);
                self.note_spec_written_ns(d, qualifier, lexical);
                self.ast.templates.set_args_as_written(d, w, true);
                if self.kind_of(lexical) == DeclKind::CXXRecord {
                    self.set_member_access(d);
                }
                return Ok(d);
            }
        }
        // Drop any `deprecated`/`unavailable` inherited from the primary
        // template while `spec` was `SpecKind::Undeclared` (clang
        // `CheckTemplateIdType`): an explicit specialization carries only its
        // own class-head attributes.
        self.drop_inherited_avail_attrs(spec);
        self.ast.templates.update_spec(i, |s| {
            s.kind = SpecKind::ExplicitSpecialization;
            s.from = spec;
        });
        // WP-3697: a class template specialization previously marked with
        // kind-4 `ClassPartialAmbiguity` is resolved once an explicit
        // specialization declares/defines it.
        if self.ast.decls.get(spec).has(DeclFlags::INVALID)
            && (self.templ.class_partial_ambig_gen.contains_key(&spec)
                || self.silent_kind(spec, &[SubstFailedKind::ClassPartialAmbiguity]))
        {
            self.clear_class_partial_ambiguity(spec);
        }
        // clang `setTemplateArgsAsWritten`: the type printer prints these
        // (`std::coroutine_handle<void>`, not `<>`).
        if self.ast.templates.args_as_written(spec).is_some()
            || self.ast.templates.has_spec_written_args_extra(spec)
        {
            self.record_extra_spec_written_args(spec, name_loc, w);
        }
        self.ast.templates.set_args_as_written(spec, w, true);
        self.take_spec_class_key(spec, keyword);
        let lexical = self.ctx;
        self.builder().declare_spec_in(spec, lexical, name_loc);
        self.note_spec_written_ns(spec, qualifier, lexical);
        if self.kind_of(lexical) == DeclKind::CXXRecord {
            self.set_member_access(spec);
        }
        Ok(spec)
    }

    /// Checks the arguments and keeps the written list for the declaration.
    /// A dependent member specialization enters the enclosing pattern with
    /// its substitution still pending.
    fn explicit_class_spec_arguments(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        loc: Loc,
    ) -> Result<(DeclId, ArgListId), ()> {
        if self.spec_args_invalid(args) {
            return Err(());
        }
        let primary = self.ast.first(tmpl);
        let conv = self.check_template_args(primary, args, locs, loc)?;
        if conv.by_address {
            if !self.check_spec_scope(tmpl, false, loc) {
                self.discard_resolved_nttp_exprs(args);
                return Err(());
            }
            let spec = self.class_specialization_decl(primary, conv, args.len(), loc);
            let written = self.resolved_written_arg_list(args);
            return Ok((spec, self.by_address_written_list(written)));
        }
        let spec = self.class_spec_for_converted(primary, conv, args, loc)?;
        let written = self.resolved_written_arg_list(args);
        if !self.check_spec_scope(tmpl, false, loc) {
            return Err(());
        }
        Ok((spec, written))
    }

    /// The class-key for a redeclaration of explicit specialization `spec`
    /// written with `keyword`: keeps `spec`'s tag across a diagnosed
    /// union/class mismatch, otherwise takes `keyword`'s tag.
    fn spec_redecl_tag(&self, spec: DeclId, keyword: TagKeyword) -> TagKind {
        let tag = Self::tag_kind_of(keyword);
        match self.ast.decls.record(spec) {
            Some(r) if (r.tag == TagKind::Union) != (tag == TagKind::Union) => r.tag,
            _ => tag,
        }
    }

    /// An explicit or partial specialization not yet defined takes the
    /// class-key of the class-head declaring it, not the primary
    /// template's (spec/sema-class.md §2.1, WP-611): the key of its
    /// definition sets its default member and base access
    /// ([class.access.base]/2, [class.access]/3). A union/class mismatch
    /// is not a re-keying (keys stay as they were).
    fn take_spec_class_key(&mut self, spec: DeclId, keyword: TagKeyword) {
        let tag = Self::tag_kind_of(keyword);
        if self.ast.definition(spec).is_none()
            && let Some(r) = self.ast.decls.record(spec)
            && r.tag != tag
            && (r.tag == TagKind::Union) == (tag == TagKind::Union)
        {
            self.ast.decls.set_definition_tag(spec, tag);
        }
    }

    /// Appends `(loc, w)` to the overflow `spec_written_args` list for
    /// `spec`, seeding the first declaration's `(spec.loc, args_as_written)`
    /// on the transition from one declaration to two (spec/ast.md §8.3,
    /// WP-3766).
    pub(crate) fn record_extra_spec_written_args(&mut self, spec: DeclId, loc: Loc, w: ArgListId) {
        let first = self.ast.first(spec);
        if !self.ast.templates.has_spec_written_args_extra(first)
            && let Some(prev_w) = self.ast.templates.args_as_written(first)
        {
            let prev_loc = self.ast.decls.get(first).loc();
            self.ast.templates.push_spec_written_args(first, prev_loc, prev_w);
        }
        self.ast.templates.push_spec_written_args(first, loc, w);
    }

    // -- explicit instantiations -----------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn add_explicit_class_inst_redecl(
        &mut self,
        spec: DeclId,
        keyword: TagKeyword,
        qualifier: Option<DeclId>,
        lexical: DeclId,
        name_loc: Loc,
        record_written_inst: bool,
        dump_kind: Option<bool>,
    ) -> DeclId {
        let tag = self.spec_redecl_tag(spec, keyword);
        let redecl =
            self.builder().class_inst_redecl(spec, lexical, name_loc, tag, false, dump_kind);
        self.note_spec_written_ns(redecl, qualifier, lexical);
        if record_written_inst {
            self.note_explicit_inst_decl(redecl);
        }
        redecl
    }

    fn diagnose_explicit_class_inst_conflict(
        &mut self,
        spec: DeclId,
        prev_kind: SpecKind,
        poi: Loc,
        declaration: bool,
        name_loc: Loc,
    ) -> Result<bool, ()> {
        let t = self.tag_type(spec);
        match (prev_kind, declaration) {
            (SpecKind::ExplicitSpecialization, false) => {
                // [temp.explicit]/8 (clang: no effect, a warning).
                let note = self.diag(
                    DiagId::note_previous_template_specialization,
                    self.ast.decls.get(spec).loc(),
                );
                let d = self
                    .diag(DiagId::sema_explicit_inst_after_spec_ignored, name_loc)
                    .arg(self.ty_str(t))
                    .with_note(note);
                self.emit(d);
                Ok(true)
            }
            (SpecKind::ExplicitInstantiationDefinition, false) => {
                // [temp.spec.general]/5: at most once.
                let note = self.diag(DiagId::note_previous_explicit_instantiation, poi);
                let d = self
                    .diag(DiagId::sema_explicit_inst_duplicate, name_loc)
                    .arg(self.ty_str(t))
                    .with_note(note);
                self.emit(d);
                Err(())
            }
            (SpecKind::ExplicitInstantiationDefinition, true) => {
                // [temp.explicit]/11.
                let note = self.diag(DiagId::note_explicit_instantiation_definition_here, poi);
                let d = self
                    .diag(DiagId::sema_explicit_inst_declaration_after_definition, name_loc)
                    .with_note(note);
                self.emit(d);
                Err(())
            }
            _ => Ok(false),
        }
    }

    /// Checks the target arguments of a class or variable explicit
    /// instantiation. The directive must name a concrete specialization.
    pub(super) fn explicit_inst_arguments(
        &mut self,
        tmpl: DeclId,
        args: &[TemplateArg],
        locs: &[Loc],
        arg_loc: Loc,
        name_loc: Loc,
    ) -> Result<ConvertedArgs, ()> {
        let conv = self.check_template_args(tmpl, args, locs, arg_loc)?;
        if conv.by_address {
            self.discard_resolved_nttp_exprs(args);
            let d =
                self.diag(DiagId::sema_explicit_inst_not_known, name_loc).arg(self.decl_name(tmpl));
            self.emit(d);
            return Err(());
        }
        Ok(conv)
    }

    /// `[extern] template class X<args>;` ([temp.explicit]): the
    /// specialization's definition is instantiated, and (an explicit
    /// instantiation definition, [temp.explicit]/10) the definitions of
    /// its members.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn act_on_explicit_class_inst(
        &mut self,
        keyword: TagKeyword,
        tmpl: DeclId,
        qualifier: Option<DeclId>,
        args: &[TemplateArg],
        locs: &[Loc],
        declaration: bool,
        qual_record: Option<(Loc, Option<kiln_ast::NnsId>)>,
        name_loc: Loc,
    ) -> Result<DeclId, ()> {
        let primary = self.ast.first(tmpl);
        let conv = self.explicit_inst_arguments(primary, args, locs, name_loc, name_loc)?;
        let spec = self.class_spec_for_converted(primary, conv, args, name_loc)?;
        if declaration {
            self.ast.written_refs.note_instantiation_extern(spec);
        }
        let written_list = self.resolved_written_arg_list(args);
        if let Some((inst_loc, qual_nns)) = qual_record {
            let first = self.note_explicit_inst_named(spec, declaration);
            self.builder().push_explicit_inst_qualifier(first, inst_loc, qual_nns);
        }
        let (i, info) = self.ast.spec_info(spec).map(|(i, s)| (i, *s)).ok_or(())?;
        let first_explicit =
            matches!(info.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation);
        if qual_record.is_some()
            && (!first_explicit
                || self.ast.templates.args_as_written(spec).is_some()
                || self.ast.templates.has_spec_written_args_extra(spec))
        {
            self.record_extra_spec_written_args(spec, name_loc, written_list);
        }
        let lexical = self.ctx;
        let has_qual = qual_record.is_some();
        match (info.kind, declaration) {
            (
                SpecKind::ExplicitSpecialization | SpecKind::ExplicitInstantiationDeclaration,
                true,
            ) => {
                if info.kind == SpecKind::ExplicitInstantiationDeclaration {
                    self.note_var_def_extern_decl(spec);
                }
                let dump_kind = (info.kind == SpecKind::ExplicitSpecialization).then_some(true);
                return Ok(self.add_explicit_class_inst_redecl(
                    spec, keyword, qualifier, lexical, name_loc, has_qual, dump_kind,
                ));
            }
            _ => {
                if self.diagnose_explicit_class_inst_conflict(
                    spec,
                    info.kind,
                    info.point_of_instantiation,
                    declaration,
                    name_loc,
                )? {
                    if declaration && info.kind != SpecKind::ExplicitSpecialization {
                        self.note_var_def_extern_decl(spec);
                    }
                    return Ok(self.add_explicit_class_inst_redecl(
                        spec,
                        keyword,
                        qualifier,
                        lexical,
                        name_loc,
                        has_qual,
                        Some(false),
                    ));
                }
            }
        }
        if first_explicit {
            self.builder().relocate_spec(spec, name_loc);
            // clang `ActOnExplicitInstantiation`: the first explicit
            // instantiation's written arguments.
            self.ast.templates.set_args_as_written(spec, written_list, false);
        }
        if !declaration {
            self.inst.in_explicit_inst_def += 1;
        }
        let ok = self.ast.definition(spec).is_some() || self.instantiate_explicit(spec, name_loc);
        if !declaration {
            self.inst.in_explicit_inst_def -= 1;
        }
        if !ok {
            return Err(());
        }
        let kind = if declaration {
            SpecKind::ExplicitInstantiationDeclaration
        } else {
            SpecKind::ExplicitInstantiationDefinition
        };
        self.ast.templates.update_spec(i, |s| {
            s.kind = kind;
            if s.point_of_instantiation == Loc::INVALID {
                s.point_of_instantiation = name_loc;
            }
        });
        if !declaration {
            self.module_note_explicit_inst_def(spec);
        } else {
            self.note_var_def_extern_decl(spec);
        }
        let written_decl = if first_explicit {
            self.builder().declare_spec_in(spec, lexical, name_loc);
            self.note_spec_written_ns(spec, qualifier, lexical);
            spec
        } else {
            if !declaration && let Some(after) = self.explicit_inst_anchor() {
                // After an explicit instantiation declaration, clang hands
                // the members to codegen here, not at the declaration.
                self.ast.templates.add_moved_class_inst(after, spec);
            }
            // [temp.explicit]/2, spec/ast.md §4.1 (WP-4738): create a
            // redeclaration in `lexical` so this explicit instantiation
            // definition owns its enclosing namespace opening while the
            // earlier `extern template` keeps its own opening.
            self.add_explicit_class_inst_redecl(
                spec,
                keyword,
                qualifier,
                lexical,
                name_loc,
                qual_record.is_some(),
                None,
            )
        };
        if !declaration {
            self.inst.in_explicit_inst_def += 1;
        }
        self.instantiate_members_of(spec, name_loc, declaration, 0);
        if !declaration {
            self.note_var_def_explicit(spec);
            self.inst.in_explicit_inst_def -= 1;
        }
        // The vtable of an explicit instantiation definition is emitted
        // with it, so its virtual members are odr-used: an implicit
        // virtual destructor is defined here (clang
        // `ActOnExplicitInstantiation` -> `MarkVTableUsed(..., true)`;
        // LLVM's `template class cl::opt<std::string>`).
        if !declaration {
            self.mark_vtable_used(spec, name_loc);
        }
        Ok(written_decl)
    }

    /// `template<> struct C<args>::I` / `template<> enum class
    /// C<args>::E` for member `p` of an implicit class template
    /// specialization ([temp.expl.spec]/7; clang
    /// `CheckMemberSpecialization`): false, after "explicit
    /// specialization of 'I' after instantiation", when the member was
    /// already defined from its pattern or explicitly instantiated, or
    /// when it is declared in a class other than its own
    /// ([temp.expl.spec]/3, [`Sema::check_member_spec_scope`]; in a
    /// class, the qualifier is diagnosed first). Declared outside a
    /// namespace enclosing the class, it is diagnosed and still
    /// specialized (true, clang's recovery).
    pub(crate) fn check_member_tag_spec(&mut self, p: DeclId, name_loc: Loc) -> bool {
        let first = self.ast.first(p);
        let Some(info) = self.ast.member_spec_info(first).map(|(_, x)| *x) else { return true };
        if self.inst.stack.is_empty() && self.kind_of(self.ctx) == DeclKind::CXXRecord {
            // In a class (clang's `diagnoseQualifiedDeclaration` with
            // `IsMemberSpecialization`): the qualifier is diagnosed, then
            // the scope below.
            let n = self.decl_name(first);
            self.emit(self.diag(DiagId::sema_member_qualification, name_loc).arg(n));
        }
        let after_inst = match info.kind {
            SpecKind::ImplicitInstantiation => self.ast.definition(first).is_some(),
            SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => true,
            SpecKind::Undeclared | SpecKind::ExplicitSpecialization => false,
        };
        if !after_inst {
            // Then its scope (WP-1178).
            return self.check_member_spec_scope(info.instantiated_from, false, name_loc);
        }
        let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
        // An unscoped member enumeration was defined with its class: the
        // class's point of instantiation.
        let at = if info.point_of_instantiation == Loc::INVALID {
            self.enclosing_poi(first)
        } else {
            info.point_of_instantiation
        };
        let note = self.diag(DiagId::note_instantiation_required_here, at).arg(explicit);
        let e = self
            .diag(DiagId::sema_spec_after_instantiation, name_loc)
            .arg(self.decl_name_str(self.ast.decls.get(first).name()))
            .with_note(note);
        self.emit(e);
        false
    }

    /// The key under which codegen defines what an explicit instantiation
    /// definition written now instantiates (`TemplateTables::
    /// explicit_member_insts`, spec/codegen.md "Explicit instantiation
    /// definitions"): the last declaration of the current lexical
    /// context, so "right after it".
    ///
    /// A namespace, linkage specification or export block as the key
    /// means "right after the block" (codegen's walk asks for it after
    /// the block's members). So in such a block that has no member yet
    /// the key is the declaration before the block in its own context
    /// (recursively, while the block is that context's first member),
    /// which is the same point of the walk; only the translation unit's
    /// start is keyed by the context itself. Keying the empty block by
    /// itself read as both "at its start" and "after it", and codegen
    /// built the definitions twice into one function (WP-1425).
    pub(crate) fn explicit_inst_anchor(&self) -> Option<DeclId> {
        let decls = &self.ast.decls;
        let list = decls.member_list(self.ctx)?;
        if let Some(last) = list.last {
            return Some(last);
        }
        let mut k = self.ctx;
        for _ in 0..1024 {
            let block = matches!(
                decls.get(k).kind(),
                DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export
            );
            let Some(parent) = decls.lexical_ctx(k).filter(|_| block) else { return Some(k) };
            let mut prev = None;
            let mut found = false;
            for m in decls.members(parent) {
                if m == k {
                    found = true;
                    break;
                }
                prev = Some(m);
            }
            if !found {
                return Some(k);
            }
            if let Some(p) = prev {
                return Some(p);
            }
            k = parent;
        }
        Some(k)
    }

    /// The point of instantiation of the innermost instantiated class
    /// enclosing member `m` of a class template specialization.
    fn enclosing_poi(&self, m: DeclId) -> Loc {
        let mut c = self.ast.decls.get(m).ctx();
        while let Some(x) = c.filter(|&x| self.kind_of(x) == DeclKind::CXXRecord) {
            let poi = match (self.ast.spec_info(x), self.ast.member_spec_info(x)) {
                (Some((_, s)), _) => s.point_of_instantiation,
                (None, Some((_, s))) => s.point_of_instantiation,
                (None, None) => Loc::INVALID,
            };
            if poi != Loc::INVALID {
                return poi;
            }
            c = self.ast.decls.get(x).ctx();
        }
        Loc::INVALID
    }

    /// `[extern] template struct C<args>::I;`, the qualified class `p`
    /// declared after an explicit instantiation's `template`: when `p` is
    /// a member class of a class template specialization
    /// ([temp.explicit]/3), it is explicitly instantiated and its written
    /// declaration (a redeclaration in the current lexical context when
    /// accepted) is returned.
    pub(crate) fn act_on_explicit_member_class_inst(
        &mut self,
        p: DeclId,
        keyword: TagKeyword,
        qual_nns: Option<kiln_ast::NnsId>,
        name_loc: Loc,
    ) -> Option<DeclId> {
        let m = self.ast.first(p);
        let (_, info) = self.ast.member_spec_info(m)?;
        // A member class of a class-scope explicit specialization that was
        // defined out-of-line at namespace scope (`struct O<char>::I<int>::OutN
        // { ... };`) is a non-templated type in clang, not an instantiation
        // ([temp.explicit]/3).
        let written_direct = info.kind != SpecKind::ExplicitSpecialization
            && self.ast.has_written_out_of_class_member_def(m)
            && self
                .ast
                .decls
                .get(m)
                .ctx()
                .is_some_and(|c| self.ast.class_scope_specialization_pattern(c).is_some());
        if !self.at_explicit_head() || written_direct {
            return None;
        }
        let (ext, template_loc) = self.templ.explicit_inst.take()?;
        let pattern = self.ast.instantiated_from(m).unwrap_or(m);
        let n = self.decl_name(m);
        self.check_explicit_inst_scope(pattern, n, true, name_loc);
        let written = self
            .explicit_member_class_inst(m, keyword, ext, template_loc, qual_nns, name_loc)
            .unwrap_or(m);
        if written == m {
            self.note_explicit_inst_named(m, ext.is_some());
        } else {
            if ext.is_some() {
                self.ast.written_refs.note_instantiation_extern(m);
            }
            self.note_explicit_inst_decl(written);
        }
        Some(written)
    }

    /// `[extern] template struct C<args>::I;` for member class `m` of a
    /// class template specialization ([temp.explicit]/3, /10): its
    /// definition is instantiated and, for a definition, the definitions
    /// of its members, handed to codegen here (clang
    /// `ActOnExplicitInstantiation` for a member class). Returns the
    /// written redeclaration created in the enclosing lexical context
    /// (WP-4738), or `None` when ignored or rejected.
    fn explicit_member_class_inst(
        &mut self,
        m: DeclId,
        keyword: TagKeyword,
        ext: Option<Loc>,
        template_loc: Loc,
        qual_nns: Option<kiln_ast::NnsId>,
        name_loc: Loc,
    ) -> Option<DeclId> {
        let declaration = ext.is_some();
        let inst_loc = ext.unwrap_or(template_loc);
        let (i, info) = self.ast.member_spec_info(m).map(|(i, x)| (i, *x))?;
        self.builder().push_explicit_inst_qualifier(m, inst_loc, qual_nns);
        let lexical = self.ctx;
        if info.kind == SpecKind::ExplicitSpecialization {
            // [temp.explicit]/8 (WP-4738): a no-effect explicit instantiation
            // of an explicitly specialized member class still creates a
            // directive-only redeclaration in its enclosing opening so its
            // written-ref / lexical_ctx / written_ns point to this opening
            // (checked before `has_written_out_of_class_member_def`, which is
            // true once the explicit specialization is defined).
            let tag = self.spec_redecl_tag(m, keyword);
            let redecl = self.builder().class_inst_redecl(m, lexical, name_loc, tag, true, None);
            self.note_spec_written_ns(redecl, None, lexical);
            return Some(redecl);
        }
        if self.ast.has_written_out_of_class_member_def(m) {
            return None;
        }
        match (info.kind, declaration) {
            // A repeated declaration is harmless and still keeps its own
            // lexical opening (WP-4738).
            (SpecKind::ExplicitInstantiationDeclaration, true) => {
                let tag = self.spec_redecl_tag(m, keyword);
                let redecl =
                    self.builder().class_inst_redecl(m, lexical, name_loc, tag, true, None);
                self.note_spec_written_ns(redecl, None, lexical);
                return Some(redecl);
            }
            (SpecKind::ExplicitInstantiationDefinition, false) => {
                // [temp.spec.general]/5: at most once.
                let note = self.diag(
                    DiagId::note_previous_explicit_instantiation,
                    info.point_of_instantiation,
                );
                let t = self.tag_type(m);
                let d = self
                    .diag(DiagId::sema_explicit_inst_duplicate, name_loc)
                    .arg(self.ty_str(t))
                    .with_note(note);
                self.emit(d);
                return None;
            }
            (SpecKind::ExplicitInstantiationDefinition, true) => {
                // [temp.explicit]/11.
                let note = self.diag(
                    DiagId::note_explicit_instantiation_definition_here,
                    info.point_of_instantiation,
                );
                let d = self
                    .diag(DiagId::sema_explicit_inst_declaration_after_definition, name_loc)
                    .with_note(note);
                self.emit(d);
                return None;
            }
            _ => {}
        }
        let fresh = self.ast.definition(m).is_none();
        if !declaration {
            self.inst.in_explicit_inst_def += 1;
        }
        let ok = self.instantiate_class(m, name_loc, false);
        if !declaration {
            self.inst.in_explicit_inst_def -= 1;
        }
        if !ok {
            if self.ast.definition(m).is_none()
                && !self.ast.decls.get(m).has(DeclFlags::INVALID)
                && let Some(pattern) = self.ast.instantiated_from(m)
                && self.ast.definition(pattern).is_none()
                && let Some(class) = self.ast.decls.get(m).ctx()
            {
                let name = self.decl_name(m);
                let note = self
                    .diag(DiagId::note_forward_declaration, self.ast.decls.get(pattern).loc())
                    .arg(format!("'{name}'"));
                let d = self
                    .diag(DiagId::sema_explicit_inst_undefined_member, template_loc)
                    .arg(0u8)
                    .arg(name)
                    .arg(self.decl_ty_str(self.tag_type(class)))
                    .with_note(note);
                self.emit(d);
            }
            return None;
        }
        // Clang's direct member-class path sets the class's instantiation
        // kind only when it supplies the class definition. A later
        // explicit instantiation still applies to the members.
        if fresh {
            self.ast.templates.update_member_spec(i, |x| {
                x.kind = if declaration {
                    SpecKind::ExplicitInstantiationDeclaration
                } else {
                    SpecKind::ExplicitInstantiationDefinition
                };
                x.point_of_instantiation = name_loc;
            });
        }
        let anchor = (!declaration).then(|| self.explicit_inst_anchor()).flatten();
        let tag = self.spec_redecl_tag(m, keyword);
        let redecl = self.builder().class_inst_redecl(m, lexical, name_loc, tag, true, None);
        self.note_spec_written_ns(redecl, None, lexical);
        if !declaration {
            if fresh {
                self.module_note_explicit_inst_def(m);
            }
            if let Some(after) = anchor {
                self.ast.templates.add_explicit_member_inst(after, m);
            }
        }
        if !declaration {
            self.inst.in_explicit_inst_def += 1;
        }
        self.instantiate_members_of(m, name_loc, declaration, 0);
        if !declaration {
            self.note_var_def_explicit(m);
            self.inst.in_explicit_inst_def -= 1;
        } else {
            self.note_var_def_extern_decl(m);
        }
        if !declaration {
            self.mark_vtable_used(m, name_loc);
        }
        Some(redecl)
    }

    /// Instantiates the definition of `spec` for an explicit
    /// instantiation, diagnosing an undefined template
    /// ([temp.explicit]/5).
    fn instantiate_explicit(&mut self, spec: DeclId, loc: Loc) -> bool {
        if self.instantiate_class_as(spec, loc, false, false) {
            return true;
        }
        if self.inst.undefined_diagnosed.get() == Some(spec) {
            return false;
        }
        let Some((_, info)) = self.ast.spec_info(spec) else { return false };
        let tmpl = info.template;
        let from = info.from;
        let at = if self.ast.partial_spec_info(from).is_some() {
            self.ast.decls.get(from).loc()
        } else {
            self.ast.decls.get(tmpl).loc()
        };
        let t = self.tag_type(spec);
        let note = self.diag(DiagId::note_template_decl_here, at);
        let d = self
            .diag(DiagId::sema_explicit_inst_undefined_template, loc)
            .arg(self.ty_str(t))
            .with_note(note);
        self.emit(d);
        self.inst.undefined_diagnosed.set(Some(spec));
        false
    }

    /// Diagnoses a member `m` that was already explicitly instantiated as a
    /// definition (`prev`) when an enclosing class explicit instantiation
    /// (`loc`, `declaration`: `extern template` vs `template`) reaches it
    /// ([temp.spec.general]/5, [temp.explicit]/11; WP-3954).
    fn diag_member_explicit_inst_conflict(
        &mut self,
        m: DeclId,
        declaration: bool,
        prev: Loc,
        loc: Loc,
    ) {
        if declaration {
            let note = self.diag(DiagId::note_explicit_instantiation_definition_here, prev);
            let d = self
                .diag(DiagId::sema_explicit_inst_declaration_after_definition, loc)
                .allow_duplicate()
                .with_note(note);
            self.emit(d);
        } else {
            let note = self.diag(DiagId::note_previous_explicit_instantiation, prev);
            let d = self
                .diag(DiagId::sema_explicit_inst_duplicate, loc)
                .arg(self.unqualified_decl_name(m))
                .allow_duplicate()
                .with_note(note);
            self.emit(d);
        }
    }

    /// Whether instantiated member function `m`'s pattern currently has a
    /// definition (body, `= default` in-class or out-of-line, or `= delete`):
    /// [temp.explicit]/10 only instantiates defined members (WP-3954).
    fn member_function_has_pattern_def(&self, m: DeclId) -> bool {
        let Some(pattern) = self.ast.instantiated_from(m) else { return false };
        if self.ast.definition(pattern).is_some() {
            return true;
        }
        self.ast.redecls_of(pattern).any(|d| {
            self.ast.decls.function(d).is_some_and(|x| {
                x.spec.defaulted() != kiln_ast::decl::Defaulted::No || x.spec.is_deleted()
            })
        })
    }

    /// Whether instantiated static data member `m`'s pattern currently has a
    /// definition (`inline` or C++17+ `constexpr` in-class definition, or
    /// out-of-line definition): [temp.explicit]/10 (WP-3954). A non-inline
    /// `static const` member with an in-class initializer is only a
    /// declaration ([class.static.data]/3), not a definition.
    fn static_member_has_pattern_def(&self, m: DeclId) -> bool {
        let Some(pattern) = self.ast.instantiated_from(m) else { return false };
        if self.ast.decls.var(pattern).is_some_and(|x| {
            x.spec.is_inline() || (self.std >= kiln_lex::Std::Cxx17 && x.spec.is_constexpr())
        }) {
            return true;
        }
        self.ast.redecls_of(pattern).any(|x| {
            self.kind_of(x) == DeclKind::Var
                && !self.ast.is_in_class_static(x)
                && !self.ast.decls.get(x).has(DeclFlags::INVALID)
        })
    }

    /// Applies an enclosing class's explicit instantiation (`declaration`:
    /// `extern template` vs `template`) to non-template member `m` (function
    /// or static data member): diagnoses conflicts with a prior explicit
    /// instantiation definition, updates `member_spec_info` (`kind` and POI)
    /// when `declaration` or `has_def`, and returns whether the caller should
    /// proceed to instantiate `m`'s definition (`!declaration` and no
    /// conflict; WP-3954).
    fn apply_enclosing_explicit_inst(
        &mut self,
        m: DeclId,
        first: DeclId,
        declaration: bool,
        has_def: bool,
        loc: Loc,
    ) -> bool {
        let Some((i, info)) = self.ast.member_spec_info(first).map(|(i, x)| (i, *x)) else {
            return !declaration;
        };
        if info.kind == SpecKind::ExplicitInstantiationDefinition {
            self.diag_member_explicit_inst_conflict(
                m,
                declaration,
                info.point_of_instantiation,
                loc,
            );
            return false;
        }
        if declaration {
            if matches!(info.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation) {
                self.ast.templates.update_member_spec(i, |x| {
                    x.kind = SpecKind::ExplicitInstantiationDeclaration;
                    if x.point_of_instantiation == Loc::INVALID {
                        x.point_of_instantiation = loc;
                    }
                });
            }
            return false;
        }
        if has_def {
            self.ast.templates.update_member_spec(i, |x| {
                x.kind = SpecKind::ExplicitInstantiationDefinition;
                if x.point_of_instantiation == Loc::INVALID {
                    x.point_of_instantiation = loc;
                }
            });
            self.module_note_explicit_inst_def(first);
        }
        true
    }

    /// Instantiates the definitions of the members of `class` (an
    /// explicitly instantiated specialization or a member class of one,
    /// [temp.explicit]/10): member functions, static data members and,
    /// recursively, member classes. Member templates are not. For an
    /// explicit instantiation `declaration` ([temp.explicit]/12) only
    /// the member classes are instantiated, recursively, taking that
    /// kind (clang `InstantiateClassMembers` with
    /// `TSK_ExplicitInstantiationDeclaration`); their member functions
    /// and static data members keep their definitions uninstantiated,
    /// while updating their specialization kinds and diagnosing any
    /// conflict with a prior explicit instantiation definition (WP-3954).
    fn instantiate_members_of(&mut self, class: DeclId, loc: Loc, declaration: bool, depth: u32) {
        let Some(def) = self.ast.definition(class) else { return };
        if depth > 64 {
            return;
        }
        let members: Vec<DeclId> = self.ast.decls.members(def).collect();
        let mut member_classes = FxHashSet::default();
        for m in members {
            if self.inst.fatal {
                return;
            }
            let n = *self.ast.decls.get(m);
            // A member that is still dependent (the partial specialization
            // of a member class template, [temp.spec.partial.member]) is
            // a template: not instantiated (WP-812). A friend declaration
            // is not a member ([class.friend]/6, [temp.explicit]/10, /12).
            if n.flags().contains(DeclFlags::IMPLICIT)
                || n.flags().contains(DeclFlags::DEPENDENT_CTX)
                || n.misc().friend() != kiln_ast::decl::FriendKind::None
                || self.ast.instantiated_from(m).is_none()
                || self.ast.excluded_from_explicit_instantiation(m)
            {
                continue;
            }
            let first = self.ast.first(m);
            // An explicitly specialized member is not instantiated from
            // the pattern ([temp.explicit]/10, clang
            // `InstantiateClassMembers` skips `TSK_ExplicitSpecialization`).
            // Class-scope explicit specializations of member class templates
            // (`DeclKind::CXXRecord`) ARE traversed for their own non-template
            // members; member variable template specializations are skipped in
            // all compat modes, and member function template specializations
            // are skipped at clang-compat >= 22 (clang 19 still instantiated
            // them with the enclosing class).
            if self
                .ast
                .member_spec_info(first)
                .is_some_and(|(_, x)| x.kind == SpecKind::ExplicitSpecialization)
                || self.ast.has_written_out_of_class_member_def(first)
                || (n.kind() != DeclKind::CXXRecord
                    && self
                        .ast
                        .spec_info(first)
                        .is_some_and(|(_, x)| x.kind == SpecKind::ExplicitSpecialization)
                    && (self.clang_compat >= 22 || n.kind() == DeclKind::Var))
            {
                continue;
            }
            match n.kind() {
                DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion => {
                    // [temp.explicit]/10: only a member whose constraints
                    // are satisfied by the template arguments is
                    // instantiated; an unsatisfied one is skipped silently,
                    // and one whose check is ill-formed is skipped after
                    // that diagnostic (clang `InstantiateClassMembers`:
                    // `CheckFunctionConstraints(..) || !IsSatisfied`, with
                    // no usage location: a note names the member's).
                    if !declaration
                        && self.ast.templates.trailing_requires.get(m).is_some()
                        && self
                            .check_function_constraints(m, n.loc())
                            .is_some_and(|s| !self.sat_ok(s))
                    {
                        continue;
                    }
                    let has_def = !declaration && self.member_function_has_pattern_def(m);
                    if self.apply_enclosing_explicit_inst(m, first, declaration, has_def, loc) {
                        self.instantiate_function_definition(m, loc);
                    }
                }
                DeclKind::Var => {
                    let has_def = !declaration && self.static_member_has_pattern_def(m);
                    if self.apply_enclosing_explicit_inst(m, first, declaration, has_def, loc) {
                        // In-class initializer, else the out-of-line
                        // definition (clang `InstantiateVariableDefinition`).
                        self.instantiate_static_member_init(m, loc);
                        self.instantiate_static_member_def(m, loc);
                    }
                }
                // The lexical list includes forward declarations and later
                // definitions. Instantiate each member class entity once per
                // enclosing instantiation ([temp.explicit]/9, WP-4034).
                DeclKind::CXXRecord if member_classes.insert(first) => {
                    self.instantiate_member_class_of(m, first, loc, declaration, depth);
                }
                _ => {}
            }
        }
    }

    /// Member class arm of [`Self::instantiate_members_of`].
    fn instantiate_member_class_of(
        &mut self,
        m: DeclId,
        first: DeclId,
        loc: Loc,
        declaration: bool,
        depth: u32,
    ) {
        if let Some((_, info)) = self.ast.member_spec_info(first).map(|(i, x)| (i, *x))
            && info.kind == SpecKind::ExplicitInstantiationDefinition
        {
            self.diag_member_explicit_inst_conflict(
                m,
                declaration,
                info.point_of_instantiation,
                loc,
            );
            return;
        }
        // A member class the explicit instantiation defines is itself
        // explicitly instantiated (clang `InstantiateClassMembers` sets its
        // kind; one already defined stays implicit: its vtable is not
        // required). A definition upgrades a member class an earlier
        // declaration instantiated, requiring its vtable.
        let fresh = self.ast.definition(m).is_none();
        if !self.instantiate_class(m, loc, false) {
            return;
        }
        let kind = if declaration {
            SpecKind::ExplicitInstantiationDeclaration
        } else {
            SpecKind::ExplicitInstantiationDefinition
        };
        let mut defined = false;
        if let Some((i, _)) = self.ast.member_spec_info(first) {
            self.ast.templates.update_member_spec(i, |x| {
                let upgrade = !declaration && x.kind == SpecKind::ExplicitInstantiationDeclaration;
                if upgrade
                    || fresh
                        && matches!(x.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation)
                {
                    x.kind = kind;
                    if x.point_of_instantiation == Loc::INVALID {
                        x.point_of_instantiation = loc;
                    }
                    defined = !declaration;
                }
            });
        }
        if defined {
            self.module_note_explicit_inst_def(first);
        }
        self.instantiate_members_of(m, loc, declaration, depth + 1);
        if defined {
            self.mark_vtable_used(m, loc);
        }
    }
}
