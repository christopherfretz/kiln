//! Member templates of class template specializations ([temp.mem];
//! spec/sema-templates.md §4.6): when `A<int>` is instantiated, each
//! member template of `A`'s pattern is redeclared in it with its
//! template parameter list substituted (the outer levels replaced, its
//! own parameters one or more levels shallower), as clang's
//! `TemplateDeclInstantiator` does. Specializations of the redeclared
//! template are instantiated from the original pattern with the
//! enclosing specialization's arguments as the outer levels
//! ([`Sema::base_levels`]).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, FriendTarget};
use kiln_ast::ids::TemplateParamListId;
use kiln_ast::types::TagKeyword;
use kiln_diag::DiagId;

use crate::decl::TagUse;
use crate::declspec::DeclaratorContext;
use crate::scope::{Ns, Scope, ScopeKind};
use crate::templ::HeadBuild;
use crate::templ::subst::{DeclOrPack, LambdaRoot, SubstFail, SubstResult, Substituter};

impl Substituter<'_, '_, '_> {
    /// Redeclares member template `t` of the pattern class in the
    /// specialization being instantiated; returns the new template decl.
    /// Its constraints stay the pattern's: they are recorded in
    /// `member_constraints` with this specialization's levels.
    pub(crate) fn member_template(&mut self, t: DeclId) -> SubstResult<DeclId> {
        let Some(info) = self.sema.ast.template_info(t).copied() else { return Err(SubstFail) };
        let Some(pattern) = info.pattern else { return Err(SubstFail) };
        let r = self.with_open_member_template(|s| {
            s.open_substituted_head(info.params).map(|()| s.member_template_pattern(pattern))
        })?;
        self.sema.act_on_finish_template_decl();
        self.sema.templ.cur = None;
        let d = r?;
        if let Some(x) = self.sema.template_of(d) {
            self.locals.insert(pattern, DeclOrPack::Decl(d));
            if !self.sema.associated_constraints(t).is_empty() {
                self.sema.inst.concepts.member_constraints.insert(x, (t, self.args.clone()));
            }
            self.out_of_line_member_partials(t);
            return Ok(x);
        }
        Err(SubstFail)
    }

    /// Runs `f`, which substitutes the head and the declarator of a member
    /// or friend template (`TemplState::open_member_templates`).
    fn with_open_member_template<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.sema.templ.open_member_templates += 1;
        let r = f(self);
        self.sema.templ.open_member_templates -= 1;
        r
    }

    /// Redeclares a class-scope explicit specialization of a member
    /// class template in the instantiated enclosing class (CWG 727,
    /// clang `VisitClassTemplateSpecializationDecl`).
    pub(crate) fn member_explicit_class_spec(&mut self, m: DeclId) -> SubstResult<DeclId> {
        let Some((_, info)) = self.sema.ast.spec_info(m).map(|(i, s)| (i, *s)) else {
            return Err(SubstFail);
        };
        let Some(pattern) = self.sema.pattern_of(info.template) else { return Err(SubstFail) };
        let Some(&DeclOrPack::Decl(new_pattern)) = self.locals.get(&pattern) else {
            return Err(SubstFail);
        };
        let Some(tmpl) = self.sema.template_of(new_pattern) else { return Err(SubstFail) };
        let loc = self.sema.ast.decls.get(m).loc();
        let written = self.sema.ast.templates.args_as_written(m).unwrap_or(info.args);
        let args = self.args(written, loc)?;
        let args = self.sema.ast.types.args(args).to_vec();
        let keyword = match self.sema.ast.decls.record(m).map(|r| r.tag) {
            Some(kiln_ast::decl::TagKind::Class) => TagKeyword::Class,
            Some(kiln_ast::decl::TagKind::Union) => TagKeyword::Union,
            _ => TagKeyword::Struct,
        };
        let is_definition = self.sema.ast.definition(m) == Some(m);
        let use_ = if is_definition { TagUse::Definition } else { TagUse::Declaration };
        let spec = self
            .sema
            .act_on_explicit_class_spec(
                keyword,
                tmpl,
                None,
                &args,
                &[],
                use_,
                kiln_source::Span::empty(loc),
            )
            .map_err(|()| SubstFail)?;
        self.locals.insert(m, DeclOrPack::Decl(spec));
        let pattern = self.sema.ast.first(m);
        if let Some((i, _)) = self.sema.ast.spec_info(spec) {
            self.sema.ast.templates.update_spec(i, |s| s.from = pattern);
        }
        // Clang instantiates the definition with the enclosing class's
        // arguments as soon as it sees the defining declaration.
        if is_definition {
            self.class_body(spec, m, None);
        }
        Ok(spec)
    }

    /// Redeclares explicit specialization `m` of a member variable
    /// template declared in the pattern class (`template<> constexpr bool
    /// v<int> = true;`, [temp.expl.spec]/3, CWG 727; clang's
    /// `VisitVarTemplateSpecializationDecl`): its arguments and type
    /// substituted, it specializes the member template the pattern's was
    /// redeclared as, and its initializer is instantiated with it.
    pub(crate) fn member_explicit_var_spec(&mut self, m: DeclId) -> SubstResult<DeclId> {
        let Some((_, info)) = self.sema.ast.spec_info(m).map(|(i, s)| (i, *s)) else {
            return Err(SubstFail);
        };
        let Some(pattern) = self.sema.pattern_of(info.template) else { return Err(SubstFail) };
        let Some(&DeclOrPack::Decl(new_pattern)) = self.locals.get(&pattern) else {
            return Err(SubstFail);
        };
        let Some(new_tmpl) = self.sema.template_of(new_pattern) else { return Err(SubstFail) };
        let loc = self.sema.ast.decls.get(m).loc();
        let t = self.decl_ty(m);
        let ty = self.named_decl_ty(m, t, loc)?;
        let var_place = self.sema.decl_type_performer(m);
        let args = self.args(info.args, loc)?;
        let args = self.sema.ast.types.args(args).to_vec();
        let defer = self.defers_inline_member_init(m);
        let mut ds = self.pattern_declspec(m, ty);
        // Static as a member, not as written.
        ds.storage = None;
        if defer {
            ds.inline = None;
        }
        let mut dr = self.pattern_declarator(m, DeclaratorContext::Member)?;
        if !defer
            && let Some(x) = self.sema.ast.decls.var(m)
            && x.init.is_some()
        {
            dr.init_style = Some(x.spec.init_style());
        }
        let arg_locs = vec![loc; args.len()];
        dr.spec_id = Some(crate::templ::spec::SpecDeclaratorId {
            template: new_tmpl,
            args,
            arg_locs,
            loc,
            range: kiln_source::Span::new(loc, loc),
            arg_refs: (0, 0),
        });
        let saved_defer = if defer {
            std::mem::replace(&mut self.sema.inst.deferring_init, true)
        } else {
            self.sema.inst.deferring_init
        };
        let saved_var = self.sema.lambda_mangle.var;
        let v =
            self.sema.with_selection_place(Some(var_place), |s| s.act_on_declarator(&ds, ty, &dr));
        self.sema.inst.deferring_init = saved_defer;
        if defer {
            // No initializer follows yet, so the variable is not a lambda
            // numbering context for the members declared after it.
            self.sema.lambda_mangle.var = saved_var;
        }
        let Some(v) = v else { return Err(SubstFail) };
        if var_place.is_placed() {
            self.sema.note_decl_type_place(v, Some(var_place));
        }
        self.copy_begin_loc(m, v, ty);
        self.locals.insert(m, DeclOrPack::Decl(v));
        let pattern = self.sema.ast.first(m);
        if let Some((i, _)) = self.sema.ast.spec_info(v) {
            self.sema.ast.templates.update_spec(i, |s| s.from = pattern);
        }
        let pushed = self.sema.push_selection_place(Some(var_place));
        self.class_attrs(v, m);
        self.sema.pop_selection_place(pushed);
        if defer {
            if self.sema.kind_of(v) == DeclKind::Var {
                self.sema.inst.deferred_inits.insert(v);
            }
        } else {
            self.var_init(m, v)?;
        }
        Ok(v)
    }

    /// The template-id of the redeclaration of member function `m` of the
    /// pattern class when `m` is a class-scope explicit specialization of
    /// a member function template ([temp.expl.spec]/2, CWG 727; clang's
    /// `VisitCXXMethodDecl` substitutes its template arguments as
    /// written): the member template `m`'s template was redeclared as,
    /// and `m`'s arguments as written (spec/ast.md §8.3, WP-3142; else
    /// its converted ones) substituted, so that a non-type argument no
    /// parameter deduces (`h<8>()`, `h<sizeof(sizeof(g(T())))>()`)
    /// specializes it. `None` for any other member.
    pub(crate) fn member_explicit_fn_spec_id(
        &mut self,
        m: DeclId,
        loc: kiln_source::Loc,
    ) -> SubstResult<Option<crate::templ::spec::SpecDeclaratorId>> {
        let Some((_, info)) = self.sema.ast.spec_info(m).map(|(i, s)| (i, *s)) else {
            // A dependent class-scope specialization recorded before
            // deduction. Match its substituted type and written
            // arguments against the instantiated member templates.
            let Some(&pattern_tmpl) = self.sema.templ.dependent_member_specs.get(&m) else {
                return Ok(None);
            };
            let Some(pattern) = self.sema.pattern_of(pattern_tmpl) else { return Ok(None) };
            let Some(&DeclOrPack::Decl(new_pattern)) = self.locals.get(&pattern) else {
                return Ok(None);
            };
            let Some(new_tmpl) = self.sema.template_of(new_pattern) else { return Ok(None) };
            let args = if let Some(written) = self.sema.ast.templates.args_as_written(m) {
                let args = self.args(written, loc)?;
                self.sema.ast.types.args(args).to_vec()
            } else {
                Vec::new()
            };
            let arg_locs = vec![loc; args.len()];
            return Ok(Some(crate::templ::spec::SpecDeclaratorId {
                template: new_tmpl,
                args,
                arg_locs,
                loc,
                range: kiln_source::Span::new(loc, loc),
                arg_refs: (0, 0),
            }));
        };
        if info.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization
            || self.sema.kind_of(info.template) != DeclKind::FunctionTemplate
        {
            return Ok(None);
        }
        let Some(pattern) = self.sema.pattern_of(info.template) else { return Ok(None) };
        let Some(&DeclOrPack::Decl(new_pattern)) = self.locals.get(&pattern) else {
            return Ok(None);
        };
        let Some(new_tmpl) = self.sema.template_of(new_pattern) else { return Ok(None) };
        let written = self.sema.ast.templates.args_as_written(m).unwrap_or(info.args);
        let args = self.args(written, loc)?;
        let args = self.sema.ast.types.args(args).to_vec();
        let arg_locs = vec![loc; args.len()];
        Ok(Some(crate::templ::spec::SpecDeclaratorId {
            template: new_tmpl,
            args,
            arg_locs,
            loc,
            range: kiln_source::Span::new(loc, loc),
            arg_refs: (0, 0),
        }))
    }

    /// Redeclares partial specialization `m` of a member class or
    /// variable template of the pattern class for the member template it was redeclared as
    /// ([temp.spec.partial.member]/2, [temp.mem]; clang's
    /// `InstantiateClassTemplatePartialSpecialization`): its parameter
    /// list and arguments substituted, so matching sees the enclosing
    /// specialization's arguments (`In<T, B>` in `Outer<int>` matches
    /// `In<int, char>`). A specialization instantiated from it uses the
    /// original partial's definition, recorded as its pattern, with the
    /// enclosing arguments as the outer levels (§4.6).
    pub(crate) fn member_partial_spec(&mut self, m: DeclId) -> SubstResult<()> {
        self.with_open_member_template(|s| s.redeclare_partial_spec(m))
    }

    fn redeclare_partial_spec(&mut self, m: DeclId) -> SubstResult<()> {
        let Some((_, info)) = self.sema.ast.partial_spec_info(m) else { return Err(SubstFail) };
        let (tmpl, params, args) = (info.template, info.params, info.args);
        let n = *self.sema.ast.decls.get(m);
        let Some(pattern) = self.sema.pattern_of(tmpl) else { return Err(SubstFail) };
        let Some(&DeclOrPack::Decl(new_pattern)) = self.locals.get(&pattern) else {
            return Err(SubstFail);
        };
        let Some(new_tmpl) = self.sema.template_of(new_pattern) else { return Err(SubstFail) };
        let spec_before = self
            .sema
            .ast
            .written_refs
            .subst_keys_on()
            .then(|| self.sema.ast.written_refs.spec_len_raw());
        self.open_substituted_head(params)?;
        let r = (|| {
            let list = self.sema.templ.heads.last().and_then(|h| h.list).ok_or(SubstFail)?;
            let arg_scope = self.sema.partial_arg_scope(m, n.loc());
            let args = match arg_scope {
                Some(scope) => self.with_partial_written_scope(scope, |s| s.args(args, n.loc()))?,
                None => self.args(args, n.loc())?,
            };
            // An argument naming an enclosing template's non-type
            // parameter (`inner<C, S>` in `outer<bool C>`) is now that
            // parameter's value as an expression: converted again, as
            // clang's `InstantiateClassTemplatePartialSpecialization`
            // checks the instantiated argument list, so the partial's
            // canonical arguments hold the value (`true`) that the
            // prefilter and deduction compare against a specialization's
            // ([temp.spec.partial.member]/2, [temp.spec.partial.match]/2).
            let args = self.converted_member_partial_args(new_tmpl, args, n.loc())?;
            let ctx = self.sema.ast.decls.get(new_tmpl).ctx().unwrap_or(self.sema.ast.tu);
            let h = kiln_ast::DeclHead::new(ctx, n.name(), n.loc());
            let prev = self.sema.ast.prev(m).and_then(|pm| {
                let &DeclOrPack::Decl(pd) = self.locals.get(&pm)? else { return None };
                let (pi, _) = self.sema.ast.partial_spec_info(pd)?;
                Some((pd, pi))
            });
            let p = if let Some(v) = self.sema.ast.decls.var(m).map(|v| v.spec) {
                // A member variable template's partial specialization
                // (clang's `InstantiateVarTemplatePartialSpecialization`):
                // its type substituted too; the original stays the
                // pattern of the type and initializer of a specialization
                // instantiated from it.
                let scope = self.decl_written_scope(m, n.loc());
                let ty = self.with_written_scope(scope, |s| {
                    s.ty(n.ty().unwrap_or(kiln_ast::QualType::ERROR), n.loc())
                })?;
                match prev {
                    Some((pd, pi)) => self
                        .sema
                        .builder()
                        .var_partial_spec_redecl(h, new_tmpl, list, args, ty, v, pd, pi),
                    None => self.sema.builder().var_partial_spec(h, new_tmpl, list, args, ty, v),
                }
            } else {
                let tag = self
                    .sema
                    .ast
                    .decls
                    .record(m)
                    .map_or(kiln_ast::decl::TagKind::Struct, |r| r.tag);
                match prev {
                    Some((pd, pi)) => self
                        .sema
                        .builder()
                        .class_partial_spec_redecl(h, new_tmpl, list, args, tag, pd, pi),
                    None => self.sema.builder().class_partial_spec(h, new_tmpl, list, args, tag),
                }
            };
            self.locals.insert(m, DeclOrPack::Decl(p));
            self.sema.ast.templates.set_instantiated_from(p, m);
            // Its arguments as written, substituted as the converted ones
            // are (clang's `InstantiateClassTemplatePartialSpecialization`
            // substitutes `getTemplateArgsAsWritten`; spec/ast.md §8.3,
            // WP-3102): `In<T, f(1)>` in `Outer<int>` keeps `f(1)`.
            if let Some(w) = self.sema.ast.templates.args_as_written(m) {
                let sub = match arg_scope {
                    Some(scope) => self.with_partial_written_scope(scope, |s| s.args(w, n.loc())),
                    None => self.args(w, n.loc()),
                };
                if let Ok(w) = sub {
                    self.sema.ast.templates.set_args_as_written(p, w, false);
                }
            }
            if let Some(before) = spec_before {
                self.sema.capture_member_partial_outer_bound(p, m, before);
            }
            // Its constraints stay the original's, checked with this
            // specialization's levels outside its own (as for a member
            // template, `member_constraints`).
            let pl = *self.sema.ast.templates.param_list(params);
            let mut cs = Vec::new();
            self.sema.head_constraints(pl.params, pl.requires, &mut cs);
            if !cs.is_empty() {
                self.sema.inst.concepts.member_constraints.insert(p, (m, self.args.clone()));
            }
            // [temp.spec.partial.member]: checked again with the enclosing
            // class's arguments (clang `InstantiateClassTemplatePartial
            // Specialization` / `CheckTemplatePartialSpecialization`); a
            // dependent member partial is not checked at its definition.
            let range = kiln_source::Span::new(n.loc(), n.loc());
            self.sema.check_partial_more_specialized(p, range);
            self.sema.check_partial_deducible(p, range);
            Ok(())
        })();
        self.sema.act_on_finish_template_decl();
        self.sema.templ.cur = None;
        r
    }

    /// The substituted arguments `args` of a member partial specialization
    /// of `tmpl`, converted again when one of them became a
    /// non-dependent expression (an enclosing non-type parameter replaced
    /// by its value); any other list is returned as is, so the common
    /// case costs one pass over the arguments and no allocation.
    fn converted_member_partial_args(
        &mut self,
        tmpl: DeclId,
        args: kiln_ast::ids::ArgListId,
        loc: kiln_source::Loc,
    ) -> SubstResult<kiln_ast::ids::ArgListId> {
        use kiln_ast::types::ArgView;
        let types = &self.sema.ast.types;
        let needs = types
            .args(args)
            .iter()
            .any(|a| matches!(a.view(), ArgView::Expr { profile: None, .. }));
        if !needs {
            return Ok(args);
        }
        let written: Vec<kiln_ast::types::TemplateArg> = types.args(args).to_vec();
        match self.sema.check_template_args(tmpl, &written, &[], loc) {
            Ok(conv) => {
                self.sema.discard_resolved_nttp_exprs(&written);
                Ok(conv.sugared)
            }
            Err(()) => Err(SubstFail),
        }
    }

    /// Redeclares the partial specializations of member class or variable
    /// template `t` declared out of line (`template<class T> template<class U>
    /// struct Outer<T>::Inner<U*> {...}`, [temp.spec.partial.member]/1):
    /// they are not in the pattern class's member list, so the member
    /// walk does not reach them (clang's `VisitClassTemplateDecl`
    /// instantiates every partial specialization of the member
    /// template). Those declared in the class come with the walk.
    fn out_of_line_member_partials(&mut self, t: DeclId) {
        if !matches!(self.sema.kind_of(t), DeclKind::ClassTemplate | DeclKind::VarTemplate) {
            return;
        }
        let class = self.sema.ast.decls.get(t).ctx();
        let partials: Vec<DeclId> = self
            .sema
            .ast
            .templates
            .partials_of(t)
            .iter()
            .filter_map(|&i| self.sema.ast.templates.partial(i))
            .map(|p| p.partial)
            .filter(|&p| self.sema.ast.decls.lexical_ctx(self.sema.ast.first(p)) != class)
            .collect();
        for p in partials {
            // A partial specialization whose redeclaration fails is not
            // matched; the primary template is used, as for one that
            // fails in the member walk.
            let _ = self.member_partial_spec(p);
        }
    }

    /// Opens the head of a member template (or a generic lambda's call
    /// operator) being redeclared: template parameter list `params`
    /// substituted ([`Self::param_list`]), its parameters in scope, one
    /// more dependent level. The declaration takes the head.
    pub(crate) fn open_substituted_head(&mut self, params: TemplateParamListId) -> SubstResult<()> {
        let list = self.param_list(params)?;
        let l = *self.sema.ast.templates.param_list(list);
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l.params).collect();
        self.sema.templ.heads.push(HeadBuild {
            template_loc: l.template_loc,
            l_angle: l.l_angle,
            depth: l.depth,
            params: params.clone(),
            list: Some(list),
            taken: false,
            invented: false,
            uses: None,
            refs: (0, 0),
            region_spans: Vec::new(),
        });
        let mut s = Scope::new(ScopeKind::TemplateParams, None);
        for &p in &params {
            if let Some(n) = self.sema.ast.decls.get(p).name().as_ident() {
                s.locals.push((n, p, Ns::Ordinary));
            }
        }
        self.sema.scopes.push(s);
        self.sema.ast.templates.dependent_depth += 1;
        Ok(())
    }

    /// `template<class U> friend R f(U);` in a class template
    /// ([temp.friend]/1): its head is substituted like a member
    /// template's (to the retained depth), and the pattern redeclared as a
    /// friend, which matches (or hiddenly declares) the namespace scope
    /// template. Returns the `FriendDecl`.
    pub(crate) fn friend_function_template(
        &mut self,
        t: DeclId,
        loc: kiln_source::Loc,
    ) -> SubstResult<DeclId> {
        let Some(info) = self.sema.ast.template_info(t).copied() else { return Err(SubstFail) };
        let Some(pattern) = info.pattern else { return Err(SubstFail) };
        let list = self.with_open_member_template(|s| s.param_list(info.params))?;
        let l = *self.sema.ast.templates.param_list(list);
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l.params).collect();
        self.sema.templ.heads.push(HeadBuild {
            template_loc: l.template_loc,
            l_angle: l.l_angle,
            depth: l.depth,
            params: params.clone(),
            list: Some(list),
            taken: false,
            invented: false,
            uses: None,
            refs: (0, 0),
            region_spans: Vec::new(),
        });
        let mut s = Scope::new(ScopeKind::TemplateParams, None);
        for &p in &params {
            if let Some(n) = self.sema.ast.decls.get(p).name().as_ident() {
                s.locals.push((n, p, Ns::Ordinary));
            }
        }
        self.sema.scopes.push(s);
        self.sema.ast.templates.dependent_depth += 1;
        let ol = *self.sema.ast.templates.param_list(info.params);
        let old: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(ol.params).collect();
        let enclosing =
            self.sema.ast.decls.lexical_ctx(pattern).or_else(|| self.sema.ast.decls.lexical_ctx(t));
        let trailing = self.sema.ast.templates.trailing_requires.get(pattern).copied();
        let apart = self.sema.constraints_name_enclosing(info.params, trailing, enclosing);
        let has_constraints =
            trailing.is_some() || self.sema.param_list_has_constraints(info.params, 0);
        let pending = (!apart && has_constraints).then(|| crate::PendingFriendCmp {
            old_depth: ol.depth,
            old_params: old.clone(),
            new_params: params.clone(),
            req: ol.requires,
            pattern,
            inst_ctx: self.sema.ctx,
            args: self.args.clone(),
            pairs: self.pairs.clone(),
        });
        let saved_cmp = std::mem::take(&mut self.sema.friend_cmp_constraints);
        let saved_pending = std::mem::replace(&mut self.sema.pending_friend_cmp, pending);
        let saved_apart = std::mem::replace(&mut self.sema.friend_template_apart, apart);
        let saved = std::mem::replace(&mut self.sema.instantiating_friend_template, true);
        let r = self.with_open_member_template(|s| {
            s.function_decl(pattern, DeclaratorContext::Member, Some(loc))
        });
        self.sema.instantiating_friend_template = saved;
        self.sema.friend_cmp_constraints = saved_cmp;
        self.sema.pending_friend_cmp = saved_pending;
        self.sema.friend_template_apart = saved_apart;
        self.sema.act_on_finish_template_decl();
        self.sema.templ.cur = None;
        let fd = r?;
        if let FriendTarget::Decl(x) = self.sema.ast.decls.friend_target(fd)
            && let Some(p) = self.sema.pattern_of(x)
        {
            if self.sema.ast.instantiated_from(p).is_none() {
                self.member_link(p, pattern);
            }
            self.friend_template_redeclared_defaults(x, &old);
            // Its own template, mangled in this class's scope
            // ([temp.friend]/9; clang `isMemberLikeConstrainedFriend`).
            if apart && let Some(c) = self.sema.ast.decls.get(fd).ctx() {
                let _ = self.sema.ast.templates.member_like_friend.insert(x, c);
            }
            // Record that this instantiated friend template declaration came
            // from the class template's friend pattern `t` ([temp.friend]/1,
            // WP-3897). Never stamp `first` when `first != x`: `first` may be
            // a written namespace-scope declaration. When `t` defines the
            // friend in the class template, `Sema::inst_template` and
            // `Sema::inst_lexical_class` locate `x` along the redeclaration
            // chain to instantiate specializations from `t`'s pattern with
            // this specialization's arguments as the enclosing level.
            if self.sema.ast.templates.instantiated_from_map(x).is_none() {
                self.sema.ast.templates.set_instantiated_from(x, t);
            }
            // A friend template constrained on the enclosing class's
            // parameters ([temp.friend]/9) keeps the pattern's constraints,
            // checked with this specialization's levels outside its own,
            // as a member template's (clang `getTemplateInstantiationArgs`
            // through the friend's lexical context; WP-231).
            if !self.sema.associated_constraints(t).is_empty()
                && !self.sema.inst.concepts.member_constraints.contains_key(&x)
            {
                self.sema.inst.concepts.member_constraints.insert(x, (t, self.args.clone()));
            }
        }
        Ok(fd)
    }

    /// [temp.param]/12: a friend function template declaration with a
    /// default template argument is a definition and the only
    /// declaration of the template. The class template's friend
    /// definition `x` (its pattern's head `old`) redeclares a template
    /// declared before this instantiation: each default is reported at
    /// its parameter, with the instantiation's context (clang's
    /// `VisitFunctionDecl` checks the head against the previous
    /// declaration as a friend template that is not a definition, the
    /// body not being instantiated yet:
    /// `err_template_parameter_default_friend_template`). A redeclaration
    /// after the instantiation is not seen, as in clang (and GCC 16
    /// accepts both; WP-2363).
    fn friend_template_redeclared_defaults(&mut self, x: DeclId, old: &[DeclId]) {
        // A template's redeclarations are chained through its function
        // (`first` follows the templated declaration).
        if self.sema.ast.first(x) == x {
            return;
        }
        for &o in old {
            if self.sema.templ.default_locs.contains_key(&o) {
                let loc = self.sema.ast.decls.get(o).loc();
                let m = self.sema.diag(DiagId::sema_template_param_default_friend_template, loc);
                self.sema.emit(m);
            }
        }
    }

    /// Declares the pattern of a member template (the head is open).
    fn member_template_pattern(&mut self, p: DeclId) -> SubstResult<DeclId> {
        match self.sema.kind_of(p) {
            DeclKind::CXXRecord => self.member_class_decl(p),
            DeclKind::TypeAlias | DeclKind::Typedef => {
                let ty = std::mem::replace(&mut self.member_pattern_type, true);
                let r = self.typedef_decl(p);
                self.member_pattern_type = ty;
                r
            }
            DeclKind::Var => self.member_var_template_pattern(p),
            k if k.payload() == kiln_ast::decl::PayloadClass::Function => {
                self.function_decl(p, DeclaratorContext::Member, None)
            }
            // [temp.pre]/2: a template declares a class, a function, a
            // variable or an alias (a concept inhabits a namespace scope,
            // [temp.concept], and is no member). The templates
            // `finish_template_pattern` builds have exactly the patterns
            // above, a class template's partial specializations are
            // redeclared on their own (`member_partial_spec`), and a
            // function payload kind listed below was taken by the guard
            // arm. So no member template has a pattern of these kinds; a
            // stray one is reported by `guarded_member`, not dropped.
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::NamespaceAlias
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::Empty
            | DeclKind::FileScopeAsm
            | DeclKind::UsingDirective
            | DeclKind::Using
            | DeclKind::UsingEnum
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::Enum
            | DeclKind::EnumConstant
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Field
            | DeclKind::IndirectField
            | DeclKind::AccessSpec
            | DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide
            | DeclKind::ParmVar
            | DeclKind::ImplicitParam
            | DeclKind::Binding
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
            | DeclKind::BuiltinTemplate
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::StaticAssert
            | DeclKind::Label
            | DeclKind::ContractResultName
            | DeclKind::ConstevalBlock => Err(SubstFail),
        }
    }

    /// The pattern of a member variable template: declared without its
    /// initializer, which each specialization instantiates from the
    /// original pattern (as clang: `VarDecl v 'const int' static
    /// constexpr`).
    fn member_var_template_pattern(&mut self, p: DeclId) -> SubstResult<DeclId> {
        let loc = self.sema.ast.decls.get(p).loc();
        let t = self.decl_ty(p);
        // At its own written occurrence (§5.8).
        let scope = self.decl_written_scope(p, loc);
        let member = std::mem::replace(&mut self.member_pattern_type, true);
        let ty = self.with_written_scope(scope, |s| s.ty(t, loc));
        self.member_pattern_type = member;
        let ty = ty?;
        let var_place = self.sema.decl_type_performer(p);
        let mut ds = self.pattern_declspec(p, ty);
        ds.inline = None;
        let dr = self.pattern_declarator(p, DeclaratorContext::Member)?;
        let saved = std::mem::replace(&mut self.sema.inst.deferring_init, true);
        // No initializer follows, so the variable is not a lambda
        // numbering context for the members declared after it.
        let saved_var = self.sema.lambda_mangle.var;
        let v =
            self.sema.with_selection_place(Some(var_place), |s| s.act_on_declarator(&ds, ty, &dr));
        self.sema.lambda_mangle.var = saved_var;
        self.sema.inst.deferring_init = saved;
        if let Some(v) = v
            && var_place.is_placed()
        {
            self.sema.note_decl_type_place(v, Some(var_place));
        }
        v.ok_or(SubstFail)
    }

    /// The substituted type of a member template's non-type parameter
    /// declared with type `t`. A pack whose type is an expansion of an
    /// enclosing level's pack (`template<Ts... a>` in `O<int, char>`) is
    /// an expanded parameter pack ([temp.variadic]/5, [temp.param]/17;
    /// clang's `isExpandedParameterPack`): one element type per element
    /// of `Ts`, returned as a type-argument list; its declared type keeps
    /// the expansion with the known pack (§5.3).
    fn nttp_param_ty(
        &mut self,
        t: kiln_ast::QualType,
        pack: bool,
        loc: kiln_source::Loc,
    ) -> SubstResult<(kiln_ast::QualType, Option<kiln_ast::ids::ArgListId>)> {
        use crate::templ::pack::{Expansion, type_pattern};
        use kiln_ast::types::TemplateArg;
        let Some(pattern) = type_pattern(self.sema, t).filter(|_| pack) else {
            // [temp.param]/6, /10: `template <F f>` with `F` a function type
            // declares a pointer to function, and top-level cv-qualifiers are
            // ignored.
            let t = self.ty(t, loc)?;
            return Ok((self.sema.adjust_nttp_type(t), None));
        };
        match self.expand_type_pattern(pattern, loc, None, false, |s| s.ty(pattern, loc))? {
            Expansion::Unexpanded(p) => Ok((self.sema.ast.types.pack_expansion(p, None), None)),
            Expansion::Elements(v) => {
                let kept = self.kept_pack_pattern(|s| s.ty(pattern, loc))?;
                let ty = self.sema.ast.types.pack_expansion(kept, None);
                let v: Vec<TemplateArg> =
                    v.into_iter().map(|t| TemplateArg::ty(self.sema.adjust_nttp_type(t))).collect();
                Ok((ty, Some(self.sema.ast.types.arg_list(&v))))
            }
        }
    }

    /// Maps the parameters of `from`, the head of a member or friend
    /// template of the pattern class, to those of `to`, its head as the
    /// template was redeclared in the specialization ([temp.mem]/1,
    /// [temp.friend]/1): a later substitution with only the enclosing
    /// levels (a deferred *noexcept-specifier*) names the redeclared
    /// template's own parameters, one level shallower, as
    /// [`Self::param_list`] mapped them when the head was substituted.
    pub(crate) fn map_template_params(
        &mut self,
        from: TemplateParamListId,
        to: TemplateParamListId,
    ) {
        let lists = &self.sema.ast.lists;
        let old = lists.iter::<DeclId>(self.sema.ast.templates.param_list(from).params);
        let new = lists.iter::<DeclId>(self.sema.ast.templates.param_list(to).params);
        let pairs: Vec<(DeclId, DeclId)> = old.zip(new).collect();
        for (p, np) in pairs {
            if p != np {
                self.locals.insert(p, DeclOrPack::Decl(np));
            }
        }
    }

    /// Substitutes template parameter list `list` of a member template:
    /// new parameters at their retained depth, mapped from the old ones
    /// in [`Substituter::locals`]; defaults substituted now.
    pub(crate) fn param_list(
        &mut self,
        list: TemplateParamListId,
    ) -> SubstResult<TemplateParamListId> {
        let l = *self.sema.ast.templates.param_list(list);
        let depth = self.args.retained_depth(l.depth);
        let old: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l.params).collect();
        let mut new = Vec::with_capacity(old.len());
        for p in old {
            new.push(self.subst_template_parm(p, depth, true)?);
        }
        Ok(self.sema.builder().template_param_list(
            l.template_loc,
            l.l_angle,
            l.r_angle,
            depth,
            &new,
            l.requires,
        ))
    }

    /// Template parameter `p` of a member or friend template's head,
    /// redeclared at `depth` (its retained depth) with its type
    /// substituted, and mapped from `p` in [`Substituter::locals`]; its
    /// default argument substituted too when `defaults`.
    pub(crate) fn subst_template_parm(
        &mut self,
        p: DeclId,
        depth: u16,
        defaults: bool,
    ) -> SubstResult<DeclId> {
        let n = *self.sema.ast.decls.get(p);
        let Some(pi) = self.sema.ast.template_parm(p).copied() else { return Err(SubstFail) };
        let mut h = kiln_ast::DeclHead::new(self.sema.ctx, n.name(), n.loc());
        // An invented parameter ([dcl.fct]/22, a generic lambda's
        // `auto`) stays implicit, so it still prints as `auto`.
        if n.flags().contains(kiln_ast::decl::DeclFlags::IMPLICIT) {
            h = h.flags(kiln_ast::decl::DeclFlags::IMPLICIT);
        }
        let np = match n.kind() {
            DeclKind::TemplateTypeParm => {
                self.sema.builder().template_type_parm(h, depth, pi.index, pi.pack, pi.typename_kw)
            }
            DeclKind::NonTypeTemplateParm => {
                let t = self.decl_ty(p);
                // Its type is written in its parameter declaration (spec/sema-templates.md §5.8).
                let scope = self.sema.nttp_written_scope(p, None, n.loc());
                let member = !self.sema.kind_of(self.sema.ctx).is_function();
                let member = std::mem::replace(&mut self.member_pattern_type, member);
                let ty = self.with_written_scope(scope, |s| s.nttp_param_ty(t, pi.pack, n.loc()));
                self.member_pattern_type = member;
                let (ty, expanded) = ty?;
                let np =
                    self.sema.builder().non_type_template_parm(h, ty, depth, pi.index, pi.pack);
                self.sema.ast.templates.set_instantiated_from(np, p);
                if let Some(l) = expanded {
                    self.sema.templ.expanded_packs.insert(np, l);
                }
                np
            }
            DeclKind::TemplateTemplateParm => {
                let Some(inner) = pi.params else { return Err(SubstFail) };
                let inner = self.param_list(inner)?;
                let np = self.sema.builder().template_template_parm(
                    h,
                    inner,
                    depth,
                    pi.index,
                    pi.pack,
                    pi.typename_kw,
                );
                self.sema.builder().set_ttp_kind(np, pi.ttp_kind);
                np
            }
            _ => return Err(SubstFail),
        };
        // The constraints stay unsubstituted, as in clang: they are
        // checked with the specialization's levels through
        // `member_constraints`, and keep redeclarations that differ
        // only in them apart ([temp.over.link]/6).
        if let Some(c) = pi.constraint {
            self.sema.builder().set_parm_constraint(np, c);
        }
        self.locals.insert(p, DeclOrPack::Decl(np));
        if defaults && let Some(a) = self.sema.template_default(p) {
            // Substituted now (clang's `SubstDefaultArgument` when
            // the member template is redeclared).
            let saved = self.sema.act_on_start_template_param_default();
            // In the member template's head: its parameters are open,
            // so a closure type created here is dependent.
            let head = std::mem::replace(&mut self.sema.templ.member_head_default, true);
            if !head {
                self.sema.templ.member_head_lambdas = self.sema.lambdas.len();
            }
            self.sema.ast.templates.dependent_depth += 1;
            // Written after the parameter's name (spec/sema-templates.md
            // §5.8), from its `=` when that was recorded.
            let from = self.sema.templ.default_locs.get(&p).copied().unwrap_or(n.loc());
            let scope = crate::templ::written::WrittenScope {
                bound: from,
                ..crate::templ::written::WrittenScope::after(n.loc())
            };
            let root = self.lambda_root;
            if root.is_none() || !self.sema.kind_of(self.sema.ctx).is_function() {
                self.lambda_root = Some(LambdaRoot::Default(a));
            }
            let integral = std::mem::replace(
                &mut self.integral_default,
                n.kind() == DeclKind::NonTypeTemplateParm
                    && self.sema.ast.decls.get(np).ty().is_some_and(|t| {
                        let ty = &self.sema.ast.types;
                        ty.is_integral(t) || ty.as_enum(t).is_some()
                    }),
            );
            let a = self.with_written_scope(scope, |s| s.template_arg(a, n.loc()));
            self.integral_default = integral;
            self.lambda_root = root;
            self.sema.ast.templates.dependent_depth -= 1;
            self.sema.templ.member_head_default = head;
            self.sema.act_on_end_template_param_default(saved);
            let a = a?;
            let _ = self.sema.builder().set_template_default(np, a);
            // Record the exact `written_spec_row()` owner under which a
            // deferred member-template NTTP default was substituted so PCH
            // snapshots carry it and BMI `image_complete_spec` records it
            // live without a second structural walk (spec/ast.md §18.11.1,
            // §18.16, WP-5037).
            if self.sema.records_written_refs()
                && let kiln_ast::types::ArgView::Expr { expr, .. } = a.view()
            {
                let sub_ule = self.sema.addr_operand(expr);
                if self.sema.ast.exprs.get(sub_ule).kind()
                    == kiln_ast::expr::ExprKind::UnresolvedLookupExpr
                    && let Some((owner, None)) = self.sema.written_spec_row()
                {
                    let owner = self.sema.ast.first(owner);
                    self.sema.ast.written_refs.note_member_default_spec_owner(np, owner);
                }
            }
            // Keep the parameter's pattern origin. Written-reference
            // accounting uses it to locate the default's written region.
            self.sema.ast.templates.set_instantiated_from(np, p);
            if let Some(&dl) = self.sema.templ.default_locs.get(&p) {
                self.sema.templ.default_locs.insert(np, dl);
            }
        }
        Ok(np)
    }
}
