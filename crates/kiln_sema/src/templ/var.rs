//! Variable template specializations ([temp.spec.general],
//! [temp.inst]/7; spec/sema-templates.md §4.7): naming one
//! (`get_var_spec`) declares it with the substituted type of its pattern
//! (the primary template's variable or the most specialized matching
//! partial specialization, [temp.spec.partial.match]); its initializer
//! is instantiated when the variable is referenced and may be usable in
//! constant expressions, else at the end of the translation unit
//! ([temp.point]/7), as a static data member's out-of-line definition.

use kiln_ast::DeclHead;
use kiln_ast::decl::{DeclFlags, DeclKind, SubstFailedKind, VarSpec};
use kiln_ast::ids::{ArgListId, TemplateParamListId};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::Quals;
use kiln_ast::types::{TemplateArg, TypeView};
use kiln_ast::{DeclId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator};
use crate::templ::args::ConvertedArgs;
use crate::templ::spec::SpecDeclaratorId;
use crate::templ::stack::FrameKind;
use crate::templ::subst::Substituter;

impl Sema<'_, '_> {
    /// The specialization of variable template `tmpl` for `written`
    /// (§4.7), declared: found, or created and its declaration
    /// instantiated. `Err` after a diagnostic.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn get_var_spec(
        &mut self,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<DeclId, ()> {
        let tmpl = self.ast.first(tmpl);
        let conv = self.check_template_args(tmpl, written, arg_locs, loc)?;
        self.var_spec_for_converted(tmpl, conv, written, loc)
    }

    pub(crate) fn var_spec_for_converted(
        &mut self,
        tmpl: DeclId,
        conv: ConvertedArgs,
        written: &[TemplateArg],
        loc: Loc,
    ) -> Result<DeclId, ()> {
        self.assert_specialization_args(tmpl, conv, loc);
        if self.ensure_template_constraints(tmpl, conv.sugared, 2, loc).is_err() {
            self.discard_resolved_nttp_exprs(written);
            return Err(());
        }
        if let Some(s) = self.ast.templates.find_spec(tmpl, conv.canonical) {
            if self.ast.decls.get(s).has(DeclFlags::INVALID) {
                // One an earlier unit of an evaluation session (an
                // on-demand read's instantiation) left invalid: the
                // reference reaches its record, so the diagnostics that
                // explain the error are replayed (spec/eval-session.md
                // §5.1, WP-2452).
                if self.eval_replay.is_some() {
                    self.sess_reach_at(&crate::session::Key::Init(self.ast.first(s)), loc);
                }
                // An ambiguity only a trap saw: reported by this use, the
                // first that must (as `instantiate_class_as`; WP-3283).
                if self.key_scopes.replaying_alias_root.is_none()
                    && self.take_silent_failure(s, &[SubstFailedKind::VariablePartialAmbiguity])
                    && let Some((_, info)) = self.ast.spec_info(s)
                {
                    let _ = self.match_partial_args(tmpl, info.args, tmpl, loc);
                }
                self.var_spec_depends_on_itself(s, loc);
                self.discard_resolved_nttp_exprs(written);
                return Err(());
            }
            if self.reach_part_active() && self.var_pattern_deduces_type(s) {
                self.reach_part(crate::written_keys::OnDemandPart::VarTypeDeduction, s);
            }
            if self.inst.anon_window.tracking
                && self
                    .ast
                    .decls
                    .var(s)
                    .is_some_and(|x| x.spec.placeholder() != kiln_ast::decl::VarPlaceholder::None)
            {
                self.note_anon_request(s);
            }
            self.note_reused_partial_selection(s);
            self.link_completion(s, None);
            let explicit_spec = self
                .ast
                .spec_info(s)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization);
            return Ok(if explicit_spec { self.latest_non_directive(s) } else { s });
        }
        let sugared = self.settle_inst_sugar(conv.sugared);
        let s = self.instantiate_var_spec_decl(tmpl, sugared, conv.canonical, written.len(), loc);
        if let Ok(v) = s {
            let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
            let had_placeholder = self
                .ast
                .decls
                .var(v)
                .is_some_and(|x| x.spec.placeholder() != kiln_ast::decl::VarPlaceholder::None);
            if self.contains_undeduced_auto(ty) || self.is_ctad_placeholder(ty) || had_placeholder {
                // [dcl.spec.auto.general]/11, [dcl.type.class.deduct]/1: the
                // type comes from the initializer, needed now (`auto&`, `auto*`
                // and class-template placeholders alike; WP-3912). clang's
                // `CheckVarTemplateId` also instantiates an `auto` variable
                // template whose pattern already deduced a non-dependent type
                // (e.g. `template<class T> auto ne = noexcept([]{}());`), so
                // any lambda inside it takes its mangling number here.
                self.instantiate_var_spec_init(v, loc);
            }
        }
        if s.is_err() {
            self.discard_resolved_nttp_exprs(written);
        }
        s
    }

    /// The specialization of variable template `tmpl` for `written`,
    /// created `Undeclared` with type `ty` and specifiers `vspec` if new
    /// (an explicit specialization's declaration).
    #[allow(clippy::too_many_arguments, reason = "the specialization's parts")]
    pub(crate) fn find_or_create_var_spec(
        &mut self,
        tmpl: DeclId,
        conv: ConvertedArgs,
        written: &[TemplateArg],
        loc: Loc,
        ty: QualType,
        vspec: VarSpec,
        check_constraints: bool,
    ) -> Result<DeclId, ()> {
        self.assert_specialization_args(tmpl, conv, loc);
        if check_constraints
            && self.ensure_template_constraints(tmpl, conv.sugared, 2, loc).is_err()
        {
            // [temp.expl.spec]/1 via [temp.names]/8: the template-id
            // naming the specialization is valid only if the constraints
            // are satisfied.
            self.discard_resolved_nttp_exprs(written);
            return Err(());
        }
        Ok(self.var_specialization_decl(tmpl, conv, written.len(), loc, ty, vspec))
    }

    /// Finds or declares a specialization after concrete checking, or
    /// records an explicit member specialization in a dependent class.
    pub(crate) fn var_specialization_decl(
        &mut self,
        tmpl: DeclId,
        conv: ConvertedArgs,
        written: usize,
        loc: Loc,
        ty: QualType,
        vspec: VarSpec,
    ) -> DeclId {
        if let Some(s) = self.ast.templates.find_spec(tmpl, conv.canonical) {
            return s;
        }
        let spec = self.builder().var_spec(tmpl, conv.sugared, conv.canonical, ty, vspec);
        let (print, defaulted) = self.suppress_default_args(tmpl, conv.sugared, written, loc);
        if let Some((i, _)) = self.ast.spec_info(spec) {
            self.ast.templates.update_spec(i, |s| {
                s.print_args = print;
                s.defaulted = defaulted;
            });
        }
        spec
    }

    /// The defining or initialized redeclaration of variable template
    /// pattern (or partial specialization) `orig`, else `orig`.
    fn var_pattern_defining_redecl(&self, orig: DeclId) -> DeclId {
        self.ast
            .redecls_of(orig)
            .find(|&x| self.ast.decls.var(x).is_some_and(|v| v.init.is_some()))
            .or_else(|| self.ast.redecls_of(orig).find(|&x| self.ast.is_var_definition(x)))
            .unwrap_or(orig)
    }

    /// An out-of-line definition of an instantiated member template can
    /// belong directly to a class-scope explicit specialization
    /// (`O<char>::I<int>::v`, [temp.expl.spec]/2). Its initializer is on
    /// the concrete template's redeclaration chain, not on the template
    /// in `O<T>::I<int>`. Without an initializer it is a declaration.
    fn own_member_var_template_def(&self, tmpl: DeclId) -> Option<DeclId> {
        if self.inst_template(tmpl) == tmpl {
            return None;
        }
        let pattern = self.pattern_of(tmpl)?;
        self.ast.redecls_of(pattern).find(|&r| {
            !self.ast.is_in_class_static(r)
                && !self.ast.decls.get(r).has(DeclFlags::INVALID)
                && self.ast.decls.var(r).is_some_and(|v| v.init.is_some())
        })
    }

    /// Declares the implicit specialization of `tmpl` for converted
    /// arguments `args` (canonical `canonical`, the first `written` of
    /// them written) at `poi` ([temp.inst]/7): the most specialized
    /// matching partial specialization or the primary template supplies
    /// the pattern, whose type is substituted.
    fn instantiate_var_spec_decl(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        canonical: ArgListId,
        written: usize,
        poi: Loc,
    ) -> Result<DeclId, ()> {
        let extent = self.begin_extent(tmpl);
        if extent {
            self.note_var_template_bit(tmpl);
        }
        let mut created = None;
        let result = self.instantiate_var_spec_decl_extent(
            tmpl,
            args,
            canonical,
            written,
            poi,
            extent,
            &mut created,
        );
        self.end_extent(extent, created);
        result
    }

    #[allow(clippy::too_many_arguments, reason = "extent wrapper for var spec decl")]
    fn instantiate_var_spec_decl_extent(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        canonical: ArgListId,
        written: usize,
        poi: Loc,
        extent: bool,
        created: &mut Option<DeclId>,
    ) -> Result<DeclId, ()> {
        let collecting = self.push_attempt_collector();
        let matched = self.match_partial_args(tmpl, args, tmpl, poi);
        let partial_attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        // A specialization of an instantiated member template is
        // instantiated from the member template's pattern ([temp.mem]);
        // it is listed with the instantiated one.
        let (pattern, listed) = match matched {
            // A partial specialization redeclared with its member
            // template ([`Substituter::member_partial_spec`]) is defined
            // by the original; find the redeclaration carrying the
            // initializer or definition (WP-3740).
            Ok(Some(m)) => {
                let orig = self.ast.templates.instantiated_from_map(m.partial).unwrap_or(m.partial);
                (Some(self.var_pattern_defining_redecl(orig)), Some(m.partial))
            }
            Ok(None) => {
                // The redeclaration with the initializer (one after
                // `template<> template<class U>` defines a specialized
                // member template, [temp.expl.spec]/16).
                let p = self.own_member_var_template_def(tmpl).or_else(|| {
                    self.pattern_of(self.inst_template(tmpl))
                        .map(|p| self.var_pattern_defining_redecl(p))
                });
                (p, self.pattern_of(tmpl))
            }
            Err(()) => (None, None),
        };
        let pspec = pattern.and_then(|p| self.ast.decls.var(p)).map(|x| x.spec).unwrap_or_default();
        let spec = self.builder().var_spec(tmpl, args, canonical, QualType::ERROR, pspec);
        *created = Some(spec);
        self.set_extent_entity(extent, spec);
        // The template's own declaration reads are the specialization's
        // (spec/ast.md §18.14.11, WP-5062).
        self.link_template_extent(tmpl);
        if !partial_attempts.is_empty() {
            for &a in &partial_attempts {
                self.record_spec_partial_attempt(spec, a.key());
            }
            self.recycle_attempt_vec(partial_attempts);
            self.link_completion_with_selected(
                spec,
                None,
                matched.as_ref().ok().and_then(|o| o.map(|m| m.partial)),
            );
        }
        let (print, defaulted) = self.suppress_default_args(tmpl, args, written, poi);
        let i = self.ast.spec_info(spec).map(|(i, _)| i);
        if let Some(i) = i {
            self.ast.templates.update_spec(i, |s| {
                s.print_args = print;
                s.defaulted = defaulted;
            });
        }
        let Some(pattern) = pattern.filter(|_| !self.inst.fatal) else {
            // Ambiguous (diagnosed, or trapped: spec/ast.md §4.1 kind 3),
            // or no pattern (only after a printed error: a variable
            // template only declared takes the declaration as its pattern
            // above, and is formed).
            if matched.is_err() && !self.inst.fatal {
                self.invalidate_as(spec, SubstFailedKind::VariablePartialAmbiguity);
            } else {
                self.invalidate(spec);
            }
            return Err(());
        };
        let from_args = matched.ok().flatten().map(|m| m.args);
        if let Some(i) = i {
            self.ast.templates.update_spec(i, |s| {
                s.kind = SpecKind::ImplicitInstantiation;
                s.from = pattern;
                s.from_args = from_args;
                s.point_of_instantiation = poi;
            });
        }
        let ploc = self.ast.decls.get(pattern).loc();
        self.builder().list_implicit_spec(spec, listed.unwrap_or(pattern));
        // Default-initialized from an out-of-line definition: clang
        // instantiates that definition as a redeclaration located there.
        if self.ast.decls.var(pattern).is_some_and(|x| x.init.is_none())
            && self.is_spec_of_out_of_line_def(spec)
        {
            self.builder().relocate_spec(spec, ploc);
        }
        let Some((_, args)) = self.spec_args(spec) else { return Err(()) };
        if !self.push_inst_frame(FrameKind::VarTemplateInstantiation, spec, tmpl, poi) {
            self.invalidate(spec);
            return Err(());
        }
        // A member template of an instantiated class whose declared type
        // no longer depends on anything keeps it, as clang substitutes the
        // member template's own type: `decltype([]{})` there names the
        // closure type created when the class was instantiated, not a new
        // one (spec/sema-lambda.md §9).
        let member_ty = matches!(matched, Ok(None))
            .then(|| self.pattern_of(tmpl))
            .flatten()
            .filter(|_| self.inst_template(tmpl) != tmpl)
            .and_then(|p| self.ast.decls.get(p).ty())
            .filter(|&t| {
                !self.is_instantiation_dependent_type(t)
                    && !self.contains_placeholder(t)
                    && !self.is_ctad_placeholder(t)
            });
        let ty = self.subst_var_spec_type(spec, pattern, &args, member_ty, ploc);
        self.pop_inst_frame();
        let Ok(ty) = ty else {
            self.invalidate(spec);
            return Err(());
        };
        self.ast.decls.set_ty(spec, ty);
        // A pattern defined without an initializer is default-initialized
        // when instantiated (`template<class T> const T c;` is "default
        // initialization of an object of const type" for `c<int>`).
        // A member partial specialization not declared in the class is a
        // declaration without one.
        if self.ast.decls.var(pattern).is_some_and(|x| x.init.is_some())
            || (self.ast.is_var_definition(pattern) && !self.is_undeclared_member_partial(pattern))
        {
            self.inst.member_defs.insert(spec);
        }
        Ok(spec)
    }

    /// Substitutes the declared type, alignment attributes, and written type of
    /// variable template specialization `spec` from `pattern`.
    ///
    /// clang's `BuildVariableInstantiation` substitutes the declared type in
    /// the current context at the use site (not the variable's namespace or
    /// class), so a lambda inside a `decltype(...)` declared type is parented
    /// and numbered at the use site rather than colliding across TUs at
    /// namespace scope (WP-3956). When the definition is later instantiated
    /// (`instantiate_var_spec_init`), a non-member specialization re-substitutes
    /// the pattern's declared type in its own context (matching clang's
    /// `InstantiateVariableDefinition`). Member variable templates still check
    /// access from their class.
    fn subst_var_spec_type(
        &mut self,
        spec: DeclId,
        pattern: DeclId,
        args: &crate::templ::args::MultiLevelArgs,
        member_ty: Option<QualType>,
        ploc: Loc,
    ) -> crate::templ::subst::SubstResult<QualType> {
        let pty = self.ast.decls.get(pattern).ty().unwrap_or(QualType::ERROR);
        let ctx = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(ctx);
        let use_ctx = self.ctx;
        let access_ctx = matches!(
            self.kind_of(ctx),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
        )
        .then_some(ctx);
        self.in_inst_context(use_ctx, |s| {
            if access_ctx.is_some() {
                s.access_ctx = access_ctx;
            }
            let mut sub = Substituter::new(s, args);
            sub.map_contexts(&pairs);
            // clang reports at the declared type's begin (`SubstType` of
            // its `TypeSourceInfo`; WP-1839).
            sub.type_begin = sub.sema.type_spec_locs.get(&pattern).copied();
            // At its own written occurrence (spec/sema-templates.md §5.8).
            let scope = sub.decl_written_scope(pattern, ploc);
            let ty = member_ty
                .map_or_else(|| sub.with_written_scope(scope, |sub| sub.ty(pty, ploc)), Ok);
            // [dcl.align]/1: the pattern's alignment-specifiers, with a
            // dependent operand substituted (clang `InstantiateAttrs`).
            if ty.is_ok() {
                sub.var_align_attrs(spec, pattern);
                sub.var_written_types(spec, pattern, (pty, ploc), member_ty.is_some());
            }
            ty
        })
    }

    /// Instantiates the definition and initializer of implicit variable
    /// template specialization `v` from its pattern's ([temp.inst]/7). `poi`
    /// is the point of instantiation.
    ///
    /// Matching clang's `InstantiateVariableDefinition`, for a non-member
    /// variable template specialization this re-substitutes the pattern's
    /// declared type in `v`'s own context (taking a fresh namespace/TU lambda
    /// number and updating `v`'s type so later references, linkage, and
    /// codegen see the variable's own context rather than the use site's)
    /// before instantiating the initializer.
    pub(crate) fn instantiate_var_spec_init(&mut self, v: DeclId, poi: Loc) {
        if self.inst.anon_window.tracking && self.is_anon_trackable_var(v) {
            self.note_anon_inst_entry(v);
        }
        if self.member_def_not_pending(v) {
            self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
            return;
        }
        // [temp.explicit]/12: an explicit instantiation declaration
        // suppresses the definition unless the variable may be usable in
        // constant expressions (clang `InstantiateVariableDefinition`).
        // The specialization stays pending so a later explicit instantiation
        // definition still instantiates it.
        if self.ast.governing_explicit_inst_kind(v)
            == Some(SpecKind::ExplicitInstantiationDeclaration)
            && !self.might_be_constant_var(v)
        {
            return;
        }
        self.inst.member_defs.remove(&v);
        let Some((_, info)) = self.ast.spec_info(v) else { return };
        let (tmpl, pattern) = (info.template, info.from);
        let Some((_, args)) = self.spec_args(v) else { return };
        if !self.push_inst_frame(FrameKind::VarTemplateInit, v, tmpl, poi) {
            return;
        }
        // In an evaluation session's run: a unit of its own, as more than
        // one run may need it (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin();
        let ctx = self.ast.decls.get(v).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(ctx);
        // A static data member template declared as an array of unknown
        // bound and used before its definition takes the type of that
        // definition, which can have the bound ([dcl.array]/3, WP-5674).
        let unknown_bound = |t: Option<QualType>| {
            t.is_some_and(|t| {
                matches!(self.ast.types.canonical_view(t), TypeView::IncompleteArray(_))
            })
        };
        let resubst_type = !self.is_in_record_ctx(v)
            || (unknown_bound(self.ast.decls.get(v).ty())
                && !unknown_bound(self.ast.decls.get(pattern).ty()));
        let ploc = self.ast.decls.get(pattern).loc();
        let pty = self.ast.decls.get(pattern).ty().unwrap_or(QualType::ERROR);
        let saved_mangle = (
            self.lambda_mangle.var.take(),
            self.lambda_mangle.default_arg.take(),
            std::mem::take(&mut self.lambda_mangle.template_default),
            self.lambda_mangle.signature.take(),
        );
        self.in_inst_context(ctx, |s| {
            let mut sub = Substituter::new(s, &args);
            sub.map_contexts(&pairs);
            if resubst_type {
                sub.type_begin = sub.sema.type_spec_locs.get(&pattern).copied();
                // At its own written occurrence (spec/sema-templates.md §5.8):
                // keeping the written scope avoids distance-guess `SpecMiss`
                // entries on the second substitution, while `push_spec` /
                // `push_token_less` deduplicate identical live rows.
                let scope = sub.decl_written_scope(pattern, ploc);
                let Ok(ty) = sub.with_written_scope(scope, |sub| sub.ty(pty, ploc)) else {
                    sub.sema.invalidate(v);
                    return;
                };
                sub.sema.ast.decls.set_ty(v, ty);
                sub.type_begin = None;
            }
            sub.sema.initializing = Some(v);
            // A failure was diagnosed; the variable is left uninitialized.
            let _ = sub.var_init(pattern, v);
        });
        (
            self.lambda_mangle.var,
            self.lambda_mangle.default_arg,
            self.lambda_mangle.template_default,
            self.lambda_mangle.signature,
        ) = saved_mangle;
        self.sess_window_end(crate::session::Key::Init(self.ast.first(v)), unit);
        self.pop_inst_frame();
        self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
    }

    /// [dcl.spec.auto.general]/4: implicit specialization `v`, whose
    /// type is undeduced, is instantiated from a pattern without an
    /// initializer: one whose initializer is still being parsed names it
    /// (`template<class T> auto v = v<int>;`, clang
    /// `err_auto_var_requires_init` with the specialization's
    /// unqualified name). `v` is invalid; `true` when so diagnosed.
    pub(crate) fn undeduced_var_spec_without_init(&mut self, v: DeclId) -> bool {
        let Some(ty) = self.ast.decls.get(v).ty().filter(|&t| self.contains_undeduced_auto(t))
        else {
            return false;
        };
        let Some((_, info)) = self.ast.spec_info(v) else { return false };
        if self.ast.decls.get(v).has(DeclFlags::INVALID)
            || self.ast.decls.get(info.from).has(DeclFlags::INVALID)
        {
            return false;
        }
        self.invalidate(v);
        let loc = self.ast.decls.get(v).loc();
        let msg = self
            .diag(DiagId::sema_auto_var_requires_init, loc)
            .arg(self.decl_name(v))
            .arg(self.ty_arg(ty));
        self.emit(msg);
        true
    }

    /// The defining declaration of the pattern of variable template
    /// specialization `v`, if one has been seen.
    pub(crate) fn var_pattern_def(&self, v: DeclId) -> Option<DeclId> {
        let (_, info) = self.ast.spec_info(v)?;
        if info.kind != SpecKind::ExplicitSpecialization
            && self.ast.partial_spec_info(info.from).is_none()
            && let Some(def) = self.own_member_var_template_def(info.template)
        {
            return Some(def);
        }
        self.ast.redecls_of(info.from).find(|&r| self.ast.is_var_definition(r))
    }

    /// Whether the definition of variable template specialization `v` has no
    /// initializer although a variable of `v`'s type must have one: a
    /// reference or a `const` object of non-class type ([dcl.init.general]/7).
    pub(crate) fn late_var_def_lacks_required_init(&self, v: DeclId) -> bool {
        self.var_pattern_def(v)
            .is_some_and(|d| self.ast.decls.var(d).is_some_and(|x| x.init.is_none()))
            && self.ast.decls.get(v).ty().is_some_and(|t| self.ast.requires_initializer(t))
    }

    /// Whether `p` is a partial specialization of a static data member
    /// template whose first declaration is outside the class (`template<class
    /// T> T M::m<T *>;` and no `m<T *>` in `M`). Without an initializer clang
    /// takes its specializations for declarations
    /// (`VarDecl::isThisDeclarationADefinition`: the first declaration is out
    /// of line). One declared in the class is defined like the primary
    /// template (WP-5674).
    fn is_undeclared_member_partial(&self, p: DeclId) -> bool {
        self.ast.partial_spec_info(p).is_some()
            && self.is_in_record_ctx(p)
            && !self.ast.is_in_class_static(self.ast.first(p))
    }

    /// Instantiates the initializer of a variable template specialization
    /// whose declaration was formed before the pattern's definition. Uses
    /// the definition available now ([temp.inst]/7 and [temp.explicit]/10,
    /// clang `InstantiateVariableDefinition`). As in
    /// [`Self::instantiate_var_spec_decl`], a definition without an
    /// initializer default-initializes the specialization. Returns whether
    /// the definition was instantiated (WP-5674).
    pub(crate) fn instantiate_late_var_spec(&mut self, v: DeclId, poi: Loc) -> bool {
        let Some(def) = self.var_pattern_def(v) else { return false };
        let Some((i, info)) = self.ast.spec_info(v).map(|(i, s)| (i, *s)) else { return false };
        if info.from == def || self.ast.decls.var(v).is_none_or(|x| x.init.is_some()) {
            return false;
        }
        self.ast.templates.update_spec(i, |s| s.from = def);
        if self.ast.decls.var(def).is_some_and(|x| x.init.is_some())
            || !self.is_undeclared_member_partial(def)
        {
            self.inst.member_defs.insert(v);
        }
        let pending = self.inst.member_defs.contains(&v);
        self.instantiate_var_spec_init(v, poi);
        pending && !self.inst.member_defs.contains(&v)
    }

    /// `v<int, 3>`: how the specialization of variable template `tmpl`
    /// with arguments `args` prints (its qualified name).
    pub(crate) fn spec_name(&self, tmpl: DeclId, args: ArgListId) -> String {
        let mut s = self.qualified_decl_name(tmpl);
        let names = crate::names::sema_names(self);
        kiln_ast::types::write_arg_list(&self.ast.types, &names, args, &mut s);
        s
    }

    /// How a specialization declaration of `tmpl` with arguments `args`
    /// names itself (clang `getNameForDiagnostic`): its canonical
    /// arguments, every type scoped (`std::v<std::D<int>>`, not the
    /// typedef `v<_Del>` the arguments were written with).
    pub(crate) fn spec_decl_name(&self, tmpl: DeclId, args: ArgListId) -> String {
        let mut s = self.qualified_decl_name(tmpl);
        let names = crate::names::sema_names(self);
        let canon = self.ast.types.canonical_args(args);
        kiln_ast::types::write_arg_list_scoped(&self.ast.types, &names, canon, &mut s);
        s
    }

    /// [`Sema::spec_decl_name`] of a function template specialization:
    /// clang's `FunctionDecl::getNameForDiagnostic` prints the list
    /// without the template parameter list, so every value argument
    /// carries its type (`'f<2UL>'`, `'g<(short)3>'`;
    /// `shouldIncludeTypeForArgument` with no list, spec/ast.md §9.3). A
    /// variable template specialization keeps [`Sema::spec_decl_name`]
    /// (`'v<2>'`).
    pub(crate) fn fn_spec_decl_name(&self, tmpl: DeclId, args: ArgListId) -> String {
        let mut s = self.qualified_decl_name(tmpl);
        let names = crate::names::sema_names(self).typed_args_of(tmpl);
        let canon = self.ast.types.canonical_args(args);
        kiln_ast::types::write_arg_list_scoped_of(&self.ast.types, &names, tmpl, canon, &mut s);
        s
    }

    /// [`kiln_ast::Ast::is_member_spec_declaration`] ([temp.expl.spec]/14).
    pub(crate) fn is_member_spec_declaration(&self, v: DeclId) -> bool {
        self.ast.is_member_spec_declaration(v)
    }

    /// Whether `v` is an implicit specialization of a static data member
    /// template instantiated from its out-of-line definition (`template<class
    /// T> const T S::v;`): it is listed in the class but is a definition.
    pub(crate) fn is_spec_of_out_of_line_def(&self, v: DeclId) -> bool {
        self.ast.spec_info(v).is_some_and(|(_, i)| {
            i.kind == SpecKind::ImplicitInstantiation
                && self.is_in_record_ctx(i.from)
                && !self.ast.is_in_class_static(i.from)
        })
    }

    /// `v` named with arguments `args` and no scope (clang 22's
    /// own-initializer diagnostics: `ap<T *>`, `m<int>`).
    fn unscoped_spec_name(&self, v: DeclId, args: ArgListId) -> String {
        let mut s = self.decl_name(v);
        let names = crate::names::sema_names(self);
        kiln_ast::types::write_arg_list(&self.ast.types, &names, args, &mut s);
        s
    }

    /// [dcl.spec.auto.general]/11 (clang 22): variable `v`, whose type is
    /// undeduced and which is the explicit specialization being
    /// initialized, names itself at `loc`. The diagnostic names it as one.
    /// An implicit specialization (being instantiated) is one whose type
    /// depends on itself ([`Self::var_spec_depends_on_itself`]).
    pub(crate) fn auto_expl_spec_in_own_init(&self, v: DeclId, loc: Loc) -> Option<Diag> {
        let (_, info) = self.ast.spec_info(v)?;
        if self.clang_compat < 22 {
            return None;
        }
        let id = match info.kind {
            SpecKind::ExplicitSpecialization => DiagId::sema_auto_var_expl_spec_in_own_initializer,
            SpecKind::ImplicitInstantiation => {
                DiagId::sema_auto_var_template_spec_depends_on_itself
            }
            _ => return None,
        };
        let args = self.ast.types.canonical_args(info.print_args);
        let ty = self.ast.decls.get(v).ty()?;
        let name = self.unscoped_spec_name(v, args);
        Some(self.diag(id, loc).arg(name).arg(self.ty_arg(ty)))
    }

    /// clang 19: implicit variable template specialization `v`, whose
    /// type is undeduced, is named in its own initializer's instantiation
    /// (`template<class T> auto v = v<T>;`) or after it: clang checks
    /// a placeholder variable's own initializer only while parsing it, so
    /// the name is an lvalue of the placeholder type itself (`auto`),
    /// from which `v`'s type is "deduced" as that same placeholder; its
    /// uses then fail where a real type is needed ("cannot initialize a
    /// variable of type 'int' with an lvalue of type 'auto'"). clang 22
    /// diagnoses both ([`Self::check_var_template_own_init`],
    /// [`Self::var_spec_depends_on_itself`]).
    pub(crate) fn undeduced_var_spec_use_19(&self, v: DeclId) -> bool {
        self.clang_compat < 22
            && self.ast.spec_info(v).is_some_and(|(_, i)| i.kind == SpecKind::ImplicitInstantiation)
    }

    /// The end of the translation unit: a specialization clang 19 left
    /// typed by its own placeholder ([`Self::undeduced_var_spec_use_19`])
    /// that no use rejected is an error here (clang 19 accepts it and
    /// crashes generating code), with clang 22's wording, at its point of
    /// instantiation.
    pub(crate) fn reject_self_typed_var_specs(&mut self) {
        let list = std::mem::take(&mut self.templ.self_typed_var_specs);
        if self.diags.error_count() > 0 {
            return;
        }
        for v in list {
            let Some((_, info)) = self.ast.spec_info(v).map(|(i, s)| (i, *s)) else { continue };
            let Some(ty) = self.ast.decls.get(v).ty() else { continue };
            let args = self.ast.types.canonical_args(info.print_args);
            let name = self.unscoped_spec_name(v, args);
            let msg = self
                .diag(
                    DiagId::sema_auto_var_template_spec_depends_on_itself,
                    info.point_of_instantiation,
                )
                .arg(name)
                .arg(self.ty_arg(ty));
            self.emit(msg);
        }
    }

    /// [dcl.spec.auto.general]/11 (clang 22 `CheckVarTemplateId`): the
    /// existing specialization `v`, named at `loc`, is invalid with its
    /// type undeduced (its initializer failed, or named it): "the type of
    /// variable template specialization ... depends on itself" at every
    /// such use. clang 19 is silent.
    fn var_spec_depends_on_itself(&mut self, v: DeclId, loc: Loc) {
        // A pattern already diagnosed (clang 22 rejects `v<T>` in `v`'s
        // own initializer) leaves its specializations' uses silent.
        let implicit = self.ast.spec_info(v).is_some_and(|(_, i)| {
            i.kind == SpecKind::ImplicitInstantiation
                && !self.ast.decls.get(i.from).has(DeclFlags::INVALID)
        });
        let undeduced = self.ast.decls.get(v).ty().is_some_and(|t| self.contains_undeduced_auto(t));
        if implicit
            && undeduced
            && let Some(d) = self.auto_expl_spec_in_own_init(v, loc)
        {
            self.emit(d);
        }
    }

    /// [dcl.spec.auto.general]/11 (clang 22 `CheckVarTemplateId`): the
    /// dependent template-id `tmpl<args>` at `loc` names the variable
    /// template or partial specialization whose initializer is being
    /// parsed, with its own parameters as the arguments, while its type
    /// is undeduced: an error, and the pattern is invalid. clang 19 lets
    /// it through (and fails at the use); kiln follows clang 22 there too
    /// only in wording, at instantiation.
    pub(crate) fn check_var_template_own_init(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        loc: Loc,
    ) -> Result<(), ()> {
        // The variable whose declarator or initializer is being parsed.
        let v = self.initializing.or(self.lambda_mangle.var);
        let Some(v) = v.filter(|_| self.clang_compat >= 22) else { return Ok(()) };
        let Some(ty) = self.ast.decls.get(v).ty().filter(|&t| self.contains_undeduced_auto(t))
        else {
            return Ok(());
        };
        let tmpl = self.ast.first(tmpl);
        let canon = self.ast.types.canonical_args(args);
        let (id, name) = if self
            .pattern_of(tmpl)
            .is_some_and(|p| self.ast.first(p) == self.ast.first(v))
        {
            let Some(info) = self.ast.template_info(tmpl).copied() else { return Ok(()) };
            let list = *self.ast.templates.param_list(info.params);
            let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(list.params).collect();
            let own: Vec<_> = params.into_iter().map(|p| self.template_param_arg(p)).collect();
            let own = self.ast.types.arg_list(&own);
            if self.ast.types.canonical_args(own) != canon {
                return Ok(());
            }
            (DiagId::sema_auto_var_template_in_own_initializer, self.decl_name(tmpl))
        } else if let Some((_, info)) = self.ast.partial_spec_info(v)
            && self.ast.first(info.template) == tmpl
        {
            let own = info.args;
            if self.ast.types.canonical_args(own) != canon {
                return Ok(());
            }
            (DiagId::sema_auto_var_partial_spec_in_own_initializer, self.unscoped_spec_name(v, own))
        } else {
            return Ok(());
        };
        let d = self.diag(id, loc).arg(name).arg(self.ty_arg(ty));
        self.emit(d);
        self.invalidate(v);
        Err(())
    }

    /// Whether `d`'s semantic context is a class.
    pub(crate) fn is_in_record_ctx(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).ctx().is_some_and(|c| {
            self.ast.decls.get(c).kind().payload() == kiln_ast::decl::PayloadClass::Record
        })
    }

    /// Whether `d` is a variable template specialization (clang's
    /// `VarTemplateSpecializationDecl`).
    pub(crate) fn is_var_spec(&self, d: DeclId) -> bool {
        self.kind_of(d) == DeclKind::Var && self.ast.spec_info(d).is_some()
    }

    /// Whether the declarator declares a definition ([basic.def]/2: not
    /// `extern` without an initializer).
    fn declares_definition(d: &Declarator, vspec: VarSpec) -> bool {
        d.init_style.is_some() || vspec.storage() != kiln_ast::decl::VarStorage::Extern
    }

    // -- declarations --------------------------------------------------------------------

    /// A declarator whose declarator-id is `v<args>` ([`SpecDeclaratorId`]):
    /// a partial specialization after a template head `head`
    /// ([temp.spec.partial]) or an explicit specialization after
    /// `template<>` ([temp.expl.spec]). `ty` is the declarator's type.
    /// The caller supplies the initializer.
    pub(crate) fn act_on_var_spec_declarator(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        sid: &SpecDeclaratorId,
        head: Option<TemplateParamListId>,
    ) -> Option<DeclId> {
        // [dcl.constexpr]/6: a constexpr object is const.
        let ty = if ds.constexpr.is_some() && !self.ast.types.is_reference(ty) {
            self.ast.types.qualify(ty, Quals::CONST)
        } else {
            ty
        };
        let mut vspec = self.var_spec(ds, d);
        // [dcl.constexpr]/1 (C++17, P0386): a `constexpr` static data member
        // (including an explicit or partial specialization of a static data
        // member variable template, in-class or out-of-class) is implicitly
        // `inline`. Non-member `constexpr` variable template specializations
        // are not implicitly `inline` (WP-4071).
        if vspec.is_constexpr()
            && !vspec.is_inline()
            && self.is_in_record_ctx(sid.template)
            && self.implies_inline_static()
        {
            vspec = vspec.with_inline(true).with_inline_implied(true);
        }
        let r = if let Some(head) = head {
            self.act_on_var_partial_spec(ty, vspec, d, sid, head)
        } else {
            // An instantiated class-scope specialization has no parsed
            // head of its own. Qualifier lookup may be instantiating it
            // while another declaration's explicit head is still open.
            if self.at_explicit_head() {
                self.templ.explicit_spec = None;
                if self.templ.explicit_spec_c_linkage {
                    self.templ.cur = None;
                    self.discard_resolved_nttp_exprs(&sid.args);
                    return None;
                }
            }
            // [temp.expl.spec]/2 (C++20 wording removed in C++23):
            // clang accepts a storage class as an extension.
            self.warn_explicit_spec_storage(ds, d);
            self.act_on_explicit_var_spec(ty, vspec, d, sid)
        };
        self.templ.cur = None;
        let Ok(v) = r else {
            self.discard_resolved_nttp_exprs(&sid.args);
            return None;
        };
        // The arguments as written, beside the converted ones the
        // specialization is keyed by (spec/ast.md §8.3, WP-3016, WP-3766).
        let w = self.resolved_written_arg_list(&sid.args);
        let w = self.by_address_written_list(w);
        if head.is_none() {
            let first = self.ast.first(v);
            if self.ast.templates.args_as_written(first).is_some()
                || self.ast.templates.has_spec_written_args_extra(first)
            {
                self.record_extra_spec_written_args(first, sid.loc, w);
            }
            self.ast.templates.set_args_as_written(v, w, false);
        } else {
            self.ast.templates.set_args_as_written(v, w, false);
        }
        if let Some(nns) = d.qualifier_nns {
            self.builder().set_decl_qualifier(v, nns);
        }
        if ds.invalid || d.invalid {
            self.invalidate(v);
        }
        // The declaration's attributes (`template<> [[deprecated]] int
        // v<int>`, [dcl.attr.deprecated]/4): an implicit specialization
        // instantiated from a partial specialization takes them from it
        // (`own_deprecation`).
        let mut attrs = self.non_vector_attrs(&ds.attrs);
        attrs.extend(d.attrs.iter().copied());
        self.add_pragma_attrs(v, &mut attrs);
        if !attrs.is_empty() {
            self.check_decl_attrs(v, &mut attrs);
        }
        if !attrs.is_empty() {
            let _ = self.builder().attach_attrs(v, &attrs);
        }
        // Its initializer follows (as `act_on_declarator`).
        self.lambda_mangle.var = Some(v);
        Some(v)
    }

    /// `template<params> T v<args> = init;` ([temp.spec.partial]): the
    /// checks of [`Sema::check_partial_args`], then the partial
    /// specialization is found or created.
    fn act_on_var_partial_spec(
        &mut self,
        ty: QualType,
        vspec: VarSpec,
        d: &Declarator,
        sid: &SpecDeclaratorId,
        head: TemplateParamListId,
    ) -> Result<DeclId, ()> {
        let tmpl = sid.template;
        let range = sid.range;
        // clang: a non-`extern` declaration outside a class "defines"
        // (`int v<T...>;` at namespace scope is a definition).
        let def =
            Self::declares_definition(d, vspec) && self.kind_of(self.ctx) != DeclKind::CXXRecord;
        let conv =
            self.check_partial_args(tmpl, head, &sid.args, &sid.arg_locs, true, def, range)?;
        let prev = if let Some(i) = self.find_partial_decl(tmpl, conv.canonical, head) {
            let p = self.ast.templates.partial(i).map(|p| p.partial).ok_or(())?;
            if Self::declares_definition(d, vspec)
                && let Some(prev_def) =
                    self.ast.redecls_of(p).find(|&r| self.ast.is_var_definition(r))
            {
                let msg =
                    self.diag(DiagId::sema_redefinition, sid.loc).arg(self.partial_spec_name(p));
                let msg = self.note_prev_partial_def(msg, prev_def);
                self.emit(msg);
                return Err(());
            }
            Some((p, i))
        } else {
            None
        };
        let n = *self.ast.decls.get(tmpl);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), sid.loc);
        if self.ctx != ctx {
            h.lexical = Some(self.ctx);
        }
        let p = match prev {
            Some((prev_decl, prev_i)) => self.builder().var_partial_spec_redecl(
                h,
                tmpl,
                head,
                conv.sugared,
                ty,
                vspec,
                prev_decl,
                prev_i,
            ),
            None => self.builder().var_partial_spec(h, tmpl, head, conv.sugared, ty, vspec),
        };
        self.note_spec_written_ns(p, d.qualifier, self.ctx);
        self.note_partial_arg_range(p, range);
        self.note_partial_region(p, head, sid.arg_refs);
        // [basic.link]/14: what its head names (WP-1855).
        self.module_check_head_exposure(p, head);
        if self.kind_of(self.ctx) == DeclKind::CXXRecord {
            self.set_member_access(p);
        }
        self.check_partial_more_specialized(p, range);
        self.check_partial_deducible(p, range);
        Ok(p)
    }

    /// `template<> T v<args> = init;` ([temp.expl.spec]): the
    /// specialization, checked against its previous state (clang's
    /// `CheckSpecializationInstantiationRedecl`).
    fn act_on_explicit_var_spec(
        &mut self,
        ty: QualType,
        vspec: VarSpec,
        d: &Declarator,
        sid: &SpecDeclaratorId,
    ) -> Result<DeclId, ()> {
        let tmpl = sid.template;
        let loc = sid.loc;
        if self.spec_args_invalid(&sid.args) {
            return Err(());
        }
        let primary = self.ast.first(tmpl);
        let conv = self.check_template_args(primary, &sid.args, &sid.arg_locs, loc)?;
        let spec = if conv.by_address {
            if !self.check_spec_scope(tmpl, false, loc) {
                return Err(());
            }
            self.var_specialization_decl(primary, conv, sid.args.len(), loc, ty, vspec)
        } else {
            self.find_or_create_var_spec(primary, conv, &sid.args, loc, ty, vspec, true)?
        };
        if !conv.by_address && !self.check_spec_scope(tmpl, false, loc) {
            return Err(());
        }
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
                // clang names the template here, fully qualified without
                // arguments (`N::X<short>::v`).
                let msg = self
                    .diag(DiagId::sema_spec_after_instantiation, loc)
                    .range(sid.range)
                    .arg(self.qualified_decl_name(tmpl))
                    .with_note(note);
                self.emit(msg);
                return Err(());
            }
            SpecKind::ExplicitSpecialization => {
                if self.kind_of(self.ctx) == DeclKind::CXXRecord {
                    let msg =
                        self.diag(DiagId::sema_duplicate_member, loc).arg(self.decl_name(tmpl));
                    let msg = self.note_prev(msg, self.latest_non_directive(spec), false);
                    self.emit(msg);
                    return Err(());
                }
                // [temp.expl.spec]/14: an explicit specialization of a static
                // data member template without an initializer is a declaration,
                // not a definition (WP-3892).
                let defines = Self::declares_definition(d, vspec)
                    && !(d.init_style.is_none() && self.is_in_record_ctx(spec));
                let prev_def = defines
                    .then(|| self.ast.redecls_of(spec).find(|&r| self.ast.is_var_definition(r)))
                    .flatten();
                if let Some(prev_def) = prev_def
                    && !self.module_merge_hidden_definition(prev_def)
                {
                    let msg = self
                        .diag(DiagId::sema_redefinition, loc)
                        .arg(self.spec_decl_name(tmpl, info.print_args));
                    let msg = self.note_prev(msg, prev_def, true);
                    self.emit(msg);
                    return Err(());
                }
                if defines {
                    self.inst.deferred_inits.remove(&spec);
                }
                let lexical = self.ctx;
                let v = self.builder().var_spec_redecl(spec, lexical, loc, ty, vspec);
                self.note_spec_written_ns(v, d.qualifier, lexical);
                if self.kind_of(lexical) == DeclKind::CXXRecord {
                    self.set_member_access(v);
                }
                return Ok(v);
            }
        }
        self.ast.templates.update_spec(i, |s| {
            s.kind = SpecKind::ExplicitSpecialization;
            s.from = spec;
        });
        let lexical = self.ctx;
        self.builder().declare_spec_in(spec, lexical, loc);
        self.note_spec_written_ns(spec, d.qualifier, lexical);
        if self.kind_of(lexical) == DeclKind::CXXRecord {
            self.set_member_access(spec);
        }
        Ok(spec)
    }
}

impl Sema<'_, '_> {
    /// [temp.explicit]/8, /11, [temp.spec.general]/5 for an explicit
    /// instantiation of variable template specialization `v` (clang
    /// `CheckSpecializationInstantiationRedecl`): false when it has no
    /// effect (after an explicit specialization, a warning; a repeated
    /// declaration) or is ill-formed (a second definition; a declaration
    /// after the definition).
    fn check_explicit_var_inst_redecl(
        &mut self,
        v: DeclId,
        info: kiln_ast::templates::SpecInfo,
        declaration: bool,
        name_loc: Loc,
    ) -> bool {
        let (id, note) = match (info.kind, declaration) {
            (SpecKind::ExplicitSpecialization, false) => {
                let at = self.ast.decls.get(self.latest_non_directive(v)).loc();
                let note = self.diag(DiagId::note_previous_template_specialization, at);
                (DiagId::sema_explicit_inst_after_spec_ignored, note)
            }
            (SpecKind::ExplicitInstantiationDefinition, false) => {
                let at = info.point_of_instantiation;
                (
                    DiagId::sema_explicit_inst_duplicate,
                    self.diag(DiagId::note_previous_explicit_instantiation, at),
                )
            }
            (SpecKind::ExplicitInstantiationDefinition, true) => {
                let at = info.point_of_instantiation;
                let note = self.diag(DiagId::note_explicit_instantiation_definition_here, at);
                (DiagId::sema_explicit_inst_declaration_after_definition, note)
            }
            (
                SpecKind::ExplicitSpecialization | SpecKind::ExplicitInstantiationDeclaration,
                true,
            ) => {
                return false;
            }
            _ => return true,
        };
        let mut e = self.diag(id, name_loc);
        if id != DiagId::sema_explicit_inst_declaration_after_definition {
            e = e.arg(self.var_spec_inst_name(info.template, info.print_args));
        }
        self.emit(e.with_note(note));
        false
    }

    /// [temp.explicit]/3: the type declared by an explicit instantiation
    /// of variable template specialization `v` of `tmpl` must be the
    /// specialization's type (clang `ActOnExplicitInstantiation`,
    /// `err_invalid_var_template_spec_type`). False after a diagnostic.
    /// clang does not check a static data member's type (nor does kiln).
    fn check_explicit_var_inst_type(
        &mut self,
        tmpl: DeclId,
        v: DeclId,
        (declared, type_loc): (QualType, Loc),
    ) -> bool {
        let Some(expected) = self.ast.decls.get(v).ty() else { return true };
        let types = &self.ast.types;
        if types.same_type(declared, expected)
            || types.is_dependent(expected)
            || self.is_error_type(expected)
            || self.is_error_type(declared)
        {
            return true;
        }
        let name = self.decl_name_str(self.ast.decls.get(tmpl).name());
        let at = self.ast.decls.get(self.ast.latest(tmpl)).loc();
        let note = self.diag(DiagId::note_template_declared_here, at).arg(2u32).arg(name.clone());
        let e = self
            .diag(DiagId::sema_var_template_spec_type, type_loc)
            .arg(0u32)
            .arg(name)
            .arg(self.ty_arg(declared))
            .arg(self.ty_arg(expected))
            .with_note(note);
        self.emit(e);
        false
    }

    /// A static data member's explicit instantiation after its explicit
    /// instantiation definition: [temp.spec.general]/5 (at most one
    /// definition) and [temp.explicit] (no declaration after the
    /// definition; clang `CheckSpecializationInstantiationRedecl`).
    fn diag_explicit_inst_after_definition(
        &mut self,
        d: &Declarator,
        declaration: bool,
        prev: Loc,
        name_loc: Loc,
    ) {
        let (id, note) = if declaration {
            (
                DiagId::sema_explicit_inst_declaration_after_definition,
                DiagId::note_explicit_instantiation_definition_here,
            )
        } else {
            (DiagId::sema_explicit_inst_duplicate, DiagId::note_previous_explicit_instantiation)
        };
        let note = self.diag(note, prev);
        let mut e = self.diag(id, name_loc);
        if !declaration {
            let name = d.name.map_or(String::new(), |(n, _)| crate::decl::sym_str(self, n));
            e = e.arg(name);
        }
        let e = e.with_note(note);
        self.emit(e);
    }

    /// `v<args>` for a diagnostic: variable template `tmpl` (unqualified)
    /// with the specialization's written arguments `args`.
    fn var_spec_inst_name(&self, tmpl: DeclId, args: ArgListId) -> String {
        let mut n = self.decl_name(tmpl);
        let canon = self.ast.types.canonical_args(args);
        let names = crate::names::sema_names(self);
        kiln_ast::types::write_arg_list_scoped(&self.ast.types, &names, canon, &mut n);
        n
    }

    /// The explicit instantiation definition of variable template
    /// specialization `v` at `name_loc`, once checked.
    fn explicit_var_spec_def(&mut self, v: DeclId, name_loc: Loc, anchor: Option<DeclId>) {
        self.mark_used_as(v, Some(name_loc), kiln_ast::odr_uses::OdrUseKind::DefinitionOnly);
        if self.var_pattern_def(v).is_none() {
            // Defined later: instantiated, and emitted, at the end of the
            // TU (clang `PerformPendingInstantiations`), or an error at
            // its first odr-use.
            let poi = match self.inst.undefined_var_uses.get(&v) {
                Some(&(at, true)) => at,
                _ => name_loc,
            };
            self.queue_instantiation(v, poi);
            let first = self.ast.first(v);
            self.ast.templates.add_late_explicit_inst(first);
        } else if let Some(after) = anchor {
            self.ast.templates.add_explicit_member_inst(after, v);
        }
    }

    /// `[extern] template T v<args>;` or `[extern] template T
    /// C<args>::m;` ([temp.explicit]/3): an explicit instantiation of a
    /// variable template specialization or of a static data member of a
    /// class template specialization. A definition instantiates the
    /// variable's definition (initializer) now and keeps it for emission
    /// ([temp.explicit]/12); a declaration only records the kind
    /// ([temp.explicit]/14). `declared` is the declared type and the
    /// location of its type specifier.
    #[allow(clippy::too_many_lines, reason = "the two forms, in clang's order")]
    pub(crate) fn act_on_explicit_var_inst(
        &mut self,
        d: &Declarator,
        declared: (QualType, Loc),
        attrs: &[kiln_ast::AttrId],
        declaration: bool,
        inst_loc: Loc,
        invalid: bool,
    ) {
        self.templ.cur = None;
        if invalid {
            return;
        }
        let name_loc = d.name_loc();
        let lexical = self.ctx;
        let kind = if declaration {
            SpecKind::ExplicitInstantiationDeclaration
        } else {
            SpecKind::ExplicitInstantiationDefinition
        };
        if let Some(sid) = &d.spec_id {
            if let Some(q) = d.qualifier
                && self.kind_of(q).payload() == kiln_ast::decl::PayloadClass::Record
                && let Some((n, _)) = d.name
            {
                let dname = kiln_ast::names::DeclName::ident(n);
                let res = self.lookup_in_class_dn(q, dname, crate::lookup::LookupKind::Ordinary);
                if self.diagnose_member_ambiguity(&res, dname, name_loc) {
                    return;
                }
            }
            if self.kind_of(sid.template) != DeclKind::VarTemplate {
                self.discard_resolved_nttp_exprs(&sid.args);
                let name = self.decl_name_str(self.ast.decls.get(sid.template).name());
                let mut e = self.diag(DiagId::sema_explicit_inst_not_known, name_loc).arg(name);
                let note = self.diag(
                    DiagId::note_explicit_instantiation_here,
                    self.ast.decls.get(sid.template).loc(),
                );
                e = e.with_note(note);
                self.emit(e);
                return;
            }
            let primary = self.ast.first(sid.template);
            let Ok(conv) =
                self.explicit_inst_arguments(primary, &sid.args, &sid.arg_locs, sid.loc, name_loc)
            else {
                return;
            };
            let Ok(v) = self.var_spec_for_converted(primary, conv, &sid.args, sid.loc) else {
                return;
            };
            let v = self.ast.first(v);
            let w = self.resolved_written_arg_list(&sid.args);
            let Some((i, info)) = self.ast.spec_info(v).map(|(i, s)| (i, *s)) else { return };
            self.builder().push_explicit_inst_qualifier(v, inst_loc, d.qualifier_nns);
            if self.ast.types.has_written_exprs(declared.0) {
                self.builder().push_explicit_inst_type(v, inst_loc, declared.0);
            }
            self.record_extra_spec_written_args(v, sid.loc, w);
            self.note_explicit_inst_named(v, declaration);
            self.explicit_inst_attrs(v, attrs);
            let n = self.var_spec_inst_name(sid.template, info.print_args);
            self.check_explicit_inst_scope(sid.template, n, d.qualifier.is_some(), name_loc);
            // Checked in clang's order: the redeclaration, then (whatever
            // its effect) the type; a later explicit instantiation sees
            // this one even when its type is wrong.
            let effect = self.check_explicit_var_inst_redecl(v, info, declaration, name_loc);
            let repeat_decl =
                !effect && declaration && info.kind == SpecKind::ExplicitInstantiationDeclaration;
            let after_spec = !effect && info.kind == SpecKind::ExplicitSpecialization;
            if effect {
                // The point of instantiation stays where the specialization
                // was first named (clang's `setTemplateSpecializationKind`).
                self.ast.templates.update_spec(i, |s| {
                    s.kind = kind;
                    if s.point_of_instantiation == Loc::INVALID {
                        s.point_of_instantiation = name_loc;
                    }
                });
            }
            // A definition instantiates the initializer before the type
            // is compared, so an array of unknown bound is compared with
            // the bound its initializer gives ([dcl.array]/3; clang
            // `InstantiateVariableDefinition` first; WP-907).
            if effect && !declaration {
                self.module_note_explicit_inst_def(v);
                self.instantiate_late_var_spec(v, name_loc);
                self.instantiate_var_spec_init(v, name_loc);
            }
            let anchor = (effect && !declaration).then(|| self.explicit_inst_anchor()).flatten();
            if effect || repeat_decl || after_spec {
                // [temp.explicit]/2, spec/ast.md §4.1 (WP-4738): create a
                // directive-only redeclaration in `lexical` (hidden from
                // `-fdump-ast`, listed in `members(lexical)`) so this directive
                // owns its enclosing lexical/written namespace opening without
                // clobbering any earlier `extern template` or marking a
                // definition with `VarStorage::Extern`.
                let base_spec = self
                    .ast
                    .decls
                    .var(self.latest_non_directive(v))
                    .map(|x| x.spec)
                    .unwrap_or_default();
                let vspec = if declaration {
                    base_spec.with_storage(kiln_ast::decl::VarStorage::Extern)
                } else {
                    base_spec.with_storage(kiln_ast::decl::VarStorage::None)
                };
                let redecl =
                    self.builder().var_inst_redecl(v, lexical, name_loc, declared.0, vspec);
                self.note_spec_written_ns(redecl, d.qualifier, lexical);
                self.note_explicit_inst_decl(redecl);
            }
            if !self.check_explicit_var_inst_type(sid.template, v, declared) || !effect {
                return;
            }
            if !declaration {
                self.explicit_var_spec_def(v, name_loc, anchor);
            }
            return;
        }
        // clang does not compare the declared type with the member's
        // (GCC does); kiln follows clang.
        let found = if let Some((n, _)) = d.name {
            let dname = kiln_ast::names::DeclName::ident(n);
            if d.lit_suffix.is_some() || d.op_name.is_some() {
                let dname = d.fn_decl_name(n);
                let cands = match d.qualifier {
                    None => self.current_scope_with_inline_dn(dname),
                    Some(_) => self.prev_candidates_dn(dname, d.qualifier),
                };
                cands.into_iter().next()
            } else {
                match d.qualifier {
                    Some(q)
                        if self.kind_of(q).payload() == kiln_ast::decl::PayloadClass::Record =>
                    {
                        // [temp.explicit]/3, [temp.explicit]/13, [class.member.lookup]:
                        // qualified lookup through a derived class searches base
                        // classes without access checking (using-shadows unwrapped,
                        // matching clang `LookupResult::getAsSingle<VarDecl>`).
                        let res =
                            self.lookup_in_class_dn(q, dname, crate::lookup::LookupKind::Ordinary);
                        if self.diagnose_member_ambiguity(&res, dname, name_loc) {
                            return;
                        }
                        res.decls
                            .into_iter()
                            .filter(|&c| !self.ast.decls.get(c).has(DeclFlags::INVALID))
                            .find(|&c| self.kind_of(c) == DeclKind::Var)
                    }
                    Some(_) => None,
                    None => self
                        .prev_candidates_dn(dname, None)
                        .into_iter()
                        .find(|&c| self.kind_of(c) == DeclKind::Var),
                }
            }
        } else {
            None
        };
        let Some(m) = found
            .filter(|&c| self.kind_of(c) == DeclKind::Var)
            .map(|c| self.ast.first(c))
            .filter(|&c| self.ast.instantiated_from(c).is_some())
        else {
            if let Some(c) = found
                && self.kind_of(c) == DeclKind::Var
                && d.qualifier.is_some_and(|q| {
                    self.kind_of(q).payload() == kiln_ast::decl::PayloadClass::Record
                })
            {
                self.diag_explicit_inst_not_instantiation(c, true, name_loc);
                return;
            }
            let name = d.name.map_or(String::new(), |(n, _)| self.decl_name_str(d.fn_decl_name(n)));
            let mut e = self.diag(DiagId::sema_explicit_inst_not_known, name_loc).arg(name);
            if let Some(c) = found {
                let note = self
                    .diag(DiagId::note_explicit_instantiation_here, self.ast.decls.get(c).loc());
                e = e.with_note(note);
            }
            self.emit(e);
            return;
        };
        let m = self.note_explicit_inst_named(m, declaration);
        self.builder().push_explicit_inst_qualifier(m, inst_loc, d.qualifier_nns);
        if self.ast.types.has_written_exprs(declared.0) {
            self.builder().push_explicit_inst_type(m, inst_loc, declared.0);
        }
        self.note_written_inst_target(name_loc, m);
        self.explicit_inst_attrs(m, attrs);
        let pattern = self.ast.instantiated_from(m).unwrap_or(m);
        let n = self.decl_name(m);
        self.check_explicit_inst_scope(pattern, n, true, name_loc);
        let mut repeat_decl = false;
        let mut after_spec = false;
        if let Some((i, info)) = self.ast.member_spec_info(m).map(|(i, x)| (i, *x)) {
            match info.kind {
                SpecKind::ExplicitSpecialization => {
                    if !declaration {
                        let def = self.latest_non_directive(m);
                        let note = self.diag(
                            DiagId::note_previous_template_specialization,
                            self.ast.decls.get(def).loc(),
                        );
                        let e = self
                            .diag(DiagId::sema_explicit_inst_after_spec_ignored, name_loc)
                            .arg(self.unqualified_decl_name(m))
                            .with_note(note);
                        self.emit(e);
                    }
                    after_spec = true;
                }
                SpecKind::ExplicitInstantiationDefinition => {
                    self.diag_explicit_inst_after_definition(
                        d,
                        declaration,
                        info.point_of_instantiation,
                        name_loc,
                    );
                    return;
                }
                SpecKind::ExplicitInstantiationDeclaration if declaration => {
                    repeat_decl = true;
                }
                _ => {}
            }
            if !repeat_decl && !after_spec {
                self.ast.templates.update_member_spec(i, |x| {
                    x.kind = kind;
                    x.point_of_instantiation = name_loc;
                });
                if !declaration {
                    self.module_note_explicit_inst_def(m);
                }
            }
        }
        let anchor = (!declaration && !after_spec).then(|| self.explicit_inst_anchor()).flatten();
        // [temp.explicit]/2, spec/ast.md §4.1 (WP-4738): create a directive-only
        // redeclaration in `lexical` (hidden from `-fdump-ast`, listed in
        // `members(lexical)`) for this static data member explicit instantiation
        // so it owns its enclosing lexical/written opening without setting
        // `VarStorage::Extern` on a definition directive.
        let base_spec =
            self.ast.decls.var(self.latest_non_directive(m)).map(|x| x.spec).unwrap_or_default();
        let vspec = if declaration {
            base_spec.with_storage(kiln_ast::decl::VarStorage::Extern)
        } else {
            base_spec.with_storage(kiln_ast::decl::VarStorage::None)
        };
        let redecl = self.builder().var_inst_redecl(m, lexical, name_loc, declared.0, vspec);
        self.note_spec_written_ns(redecl, d.qualifier, lexical);
        self.note_explicit_inst_decl(redecl);
        if declaration || repeat_decl || after_spec {
            return;
        }
        self.instantiate_static_member_init(m, name_loc);
        self.instantiate_static_member_def(m, name_loc);
        if self.inst.member_defs.contains(&m) {
            // Defined later, or an error at the end of the TU (clang
            // `PerformPendingInstantiations`, spec/sema-templates.md §4.4),
            // here as well as at an implicit use queued earlier.
            self.queue_explicit_instantiation(m, name_loc);
        } else if let Some(after) = anchor {
            self.ast.templates.add_explicit_member_inst(after, m);
        }
        self.mark_used_as(m, Some(name_loc), kiln_ast::odr_uses::OdrUseKind::DefinitionOnly);
    }
}
