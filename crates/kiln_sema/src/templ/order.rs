//! Partial specialization matching and partial ordering
//! ([temp.spec.partial.match], [temp.spec.partial.order];
//! spec/sema-templates.md §7). Partial ordering of function templates
//! ([temp.func.order]) is WP-071; with function parameter packs, WP-131.

use crate::bmi_image::PartialChoice;
use kiln_ast::DeclId;
use kiln_ast::ExprId;
use kiln_ast::QualType;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::{ArgListId, ListId};
use kiln_ast::ids::{RawId, TemplateNameId};
use kiln_ast::templates::Requirement;
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, NoexceptValue, Quals, TemplateArg, TemplateName, TypeFlags,
    TypeOfOperand, TypeView,
};
use kiln_ast::written_refs::{FailReason, RootSlot};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;
use crate::templ::args::LevelMode;
use crate::templ::deduce::{DeducedArgs, DeferredNttpType, TdfFlags, Tdk};
use crate::templ::stack::FrameKind;
use crate::templ::subst::Substituter;
use crate::written_keys::LostAttempt;

/// A partial specialization that matched, with its deduced arguments.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PartialMatch {
    /// The partial specialization (its first declaration).
    pub partial: DeclId,
    /// Its row in the partial table.
    pub index: u32,
    /// The arguments deduced for its parameters.
    pub args: ArgListId,
}

impl Sema<'_, '_> {
    /// The partial specialization of class template `tmpl` that
    /// specialization `spec` is instantiated from
    /// ([temp.spec.partial.match]/1): `Ok(None)` for the primary
    /// template, `Err` after the ambiguity diagnostic
    /// ([temp.spec.partial.match]/1.3). `poi` is the point of
    /// instantiation.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub(crate) fn match_partial_specs(
        &mut self,
        tmpl: DeclId,
        spec: DeclId,
        poi: Loc,
    ) -> Result<Option<PartialMatch>, ()> {
        let Some((_, info)) = self.ast.spec_info(spec) else { return Ok(None) };
        let args = info.args;
        self.match_partial_args(tmpl, args, spec, poi)
    }

    /// [`Self::match_partial_specs`] for the specialization of `tmpl`
    /// with converted arguments `args`; `who` names it in the ambiguity
    /// diagnostic (the class specialization, else the template).
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub(crate) fn match_partial_args(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        who: DeclId,
        poi: Loc,
    ) -> Result<Option<PartialMatch>, ()> {
        // A declaration image keeps the producer's selection and deduced
        // arguments because bodies and constraints are still being loaded.
        match self.image_partial_choice(who) {
            Some(PartialChoice::Primary) => return Ok(None),
            Some(PartialChoice::Partial(partial, args)) => {
                let (index, p) = self.ast.partial_spec_info(partial).ok_or(())?;
                return Ok(Some(PartialMatch { partial: p.partial, index, args }));
            }
            None => {}
        }
        let tmpl = self.ast.first(tmpl);
        let candidates: Vec<u32> = self.ast.templates.partials_of(tmpl).to_vec();
        if candidates.is_empty() {
            return Ok(None);
        }
        let canonical = self.ast.types.canonical_args(args);
        let as_: Vec<TemplateArg> = self.ast.types.args(canonical).to_vec();
        let mut matched: Vec<PartialMatch> = Vec::new();
        for i in candidates {
            let Some(p) = self.ast.templates.partial(i).copied() else { continue };
            // The prefilter (§7.1): the argument shapes reject most
            // partial specializations without deduction.
            let shapes = self.ast.templates.partial_shapes(&p);
            if shapes.len() != as_.len()
                || !shapes.iter().zip(&as_).all(|(s, &a)| s.admits(&self.ast.types, a))
            {
                continue;
            }
            // [temp.spec.partial.match]/2, [temp.deduct.general]/8: the
            // access checks of matching are part of the substitution, made
            // from the partial specialization (a member of a class sees
            // its private names; a friend of the class naming the
            // specialization gives nothing).
            let saved = self.access_ctx.replace(p.partial);
            let deduced = self.deduce_partial(p.partial, i, &as_, canonical, who, poi);
            self.access_ctx = saved;
            if let Some(args) = deduced {
                matched.push(PartialMatch { partial: p.partial, index: i, args });
            }
            if self.inst.fatal {
                return Err(());
            }
        }
        match matched.len() {
            0 => Ok(None),
            1 => Ok(Some(matched[0])),
            _ => {
                // Partial ordering records into no key scope (spec/ast.md
                // §18.14.3): it pushes no instantiation frame of its own.
                self.key_scope_suspend();
                let r = self.most_specialized_partial(who, args, &matched, poi);
                self.key_scope_resume();
                r.map(Some)
            }
        }
    }

    /// Deduces the arguments of partial specialization `partial` (row
    /// `index`) from specialization arguments `as_` (canonical list
    /// `canonical`) in a SFINAE context ([temp.spec.partial.match]/2,
    /// [temp.deduct.type]): `None` when it does not match.
    #[allow(clippy::too_many_lines, reason = "one partial deduction and its evidence scope")]
    fn deduce_partial(
        &mut self,
        partial: DeclId,
        index: u32,
        as_: &[TemplateArg],
        canonical: ArgListId,
        who: DeclId,
        poi: Loc,
    ) -> Option<ArgListId> {
        let p = *self.ast.templates.partial(index)?;
        let tmpl = p.template;
        let list = *self.ast.templates.param_list(p.params);
        let n = self.ast.lists.len(list.params);
        let ps: Vec<TemplateArg> = self.ast.types.args(p.canonical).to_vec();
        let caller = self.deduction_caller_mark();
        if !self.push_inst_frame(FrameKind::PartialSpecDeduction, partial, tmpl, poi) {
            return None;
        }
        if let Some(f) = self.inst.stack.frames.last_mut() {
            f.sfinae = Some(true);
        }
        self.push_sfinae_state();
        let written_attempt = self.begin_written_partial_attempt();
        let written_lookup = self.begin_written_substitution_attempt(partial, caller);
        let mut d = DeducedArgs::new(list.depth, n);
        d.params = Some(list.params);
        // [temp.deduct.type]/20 (second sentence), [temp.spec.partial.match]/2:
        // `template<short s> X<A<s>>` does not match `X<A<1>>` of
        // `template<int> A` (GCC; clang 19 and 22 match; §6.2).
        d.nttp_types = true;
        d.deferred_nttp_types = Some(Vec::new());
        let mut ok = self.deduce_args(&ps, as_, true, &mut d, poi) == Tdk::Success;
        ok &= d.nttp_mismatch.is_none();
        if ok && p.has_pack {
            self.empty_undeduced_packs(list.params, &mut d);
        }
        ok &= d.first_undeduced().is_none();
        let params: Vec<DeclId> =
            if ok { self.ast.lists.iter::<DeclId>(list.params).collect() } else { Vec::new() };
        if ok {
            // [temp.deduct.type]/17, /20, [temp.arg.nontype]/1: a deduced
            // value must have its parameter's type, an integral one
            // converted without narrowing (clang
            // `ConvertDeducedTemplateArgument`): `256` of an `int`
            // primary parameter does not bind `unsigned char C`, nor
            // `nullptr` of an `auto` one `int N` or `auto *P`.
            // Non-instantiation-dependent parameters are checked here;
            // instantiation-dependent ones are substituted inside the
            // match's key scope below so their written-reference rows are
            // recorded under the `PartialMatch` key (WP-4210).
            ok = params.iter().zip(&d.args).all(|(&pd, &a)| {
                self.kind_of(pd) != DeclKind::NonTypeTemplateParm
                    || self.ast.decls.get(pd).ty().is_none_or(|t| {
                        self.is_instantiation_dependent_type(t) || self.value_fits_param_type(t, a)
                    })
            });
        }
        // The match's key scope (spec/ast.md §18.14.3), opened once the
        // deduced arguments are set and closed exactly once below, after
        // the frame is gone. A match commits successful evidence and a
        // rejected substitution can commit the evidence it reached.
        let mut key = None;
        let mut template_argument_mismatch = false;
        let lambdas = self.ast.exprs.lambdas.len();
        let r = if ok {
            let deduced = self.ast.types.arg_list(&d.args);
            self.set_frame_args(deduced);
            key = self.key_scope_open_with_region(
                kiln_ast::written_refs::SubstKind::PartialMatch,
                self.ast.first(partial),
                partial,
                canonical,
                0,
                Some(deduced),
            );
            // [temp.arg.template]/3: a deduced template template argument
            // must match its parameter; checked inside the `PartialMatch`
            // key scope so dependent parameter types of template template
            // parameters record keyed rows rather than template-level rows
            // (WP-4255).
            let ttp_ok = self
                .check_deduced_template_template_args(partial, list.depth, &params, &d.args, poi);
            template_argument_mismatch = !ttp_ok;
            let mut nttp_roots = Vec::new();
            let roots = key.filter(|&k| self.key_scope_records(k)).map(|_| &mut nttp_roots);
            let nttp_ok =
                ttp_ok && self.check_deduced_partial_nttp_types(partial, &params, &d, poi, roots);
            let matched = nttp_ok
                && self.partial_args_match(&p, list.depth, deduced, canonical, false, poi, key);
            if let Some(k) = key {
                if !nttp_ok && self.key_scope_records(k) {
                    let (written, _) = self.partial_written_args(&p);
                    self.key_scope_set_root(k, &vec![RootSlot::NOT_REACHED; written.len()]);
                    if !ttp_ok {
                        self.skip_partial_nttp_roots(&mut nttp_roots, &params);
                    }
                }
                self.key_scope_append_root(k, &nttp_roots);
            }
            matched.then_some(deduced)
        } else {
            None
        };
        let sfinae = self.pop_sfinae_state();
        self.pop_inst_frame();
        // The constraints have their own Satisfaction evidence, even if
        // they fail after the partial deduction has matched the arguments.
        let lookup = self.end_written_substitution_attempt(written_lookup);
        let r = r.filter(|_| sfinae.errors == 0);
        let matched_args = r.is_some();
        let r = match r {
            Some(deduced) => self.partial_constraints_ok(partial, &p, list, deduced, who, poi, key),
            None => None,
        };
        let keys_before = self.ast.written_refs.subst_key_len();
        let stable =
            key.is_some_and(|k| r.is_some() || self.key_scope_stable(k, lambdas, Some(canonical)));
        let lost_attempt = key.map(|k| self.key_scope_lost_attempt(k, stable, Some(canonical)));
        let key = key.and_then(|k| {
            let failure = r.is_none().then(|| {
                let reason = if matched_args {
                    FailReason::CONSTRAINT
                } else if template_argument_mismatch {
                    // Compatibility modes diagnose different internal steps
                    // of checking a template template argument.
                    FailReason::MISMATCH
                } else {
                    sfinae
                        .first
                        .as_ref()
                        .and_then(kiln_diag::Diag::id)
                        .map_or(FailReason::MISMATCH, FailReason::diagnostic)
                };
                let reached = lookup.as_ref().map_or(&[][..], |a| a.occurrences.as_slice());
                (reason, reached)
            });
            self.close_partial_match_key(k, failure, stable)
        });
        if self.ast.written_refs.subst_keys_on() {
            if let Some(ak) = key.or_else(|| {
                self.ast.written_refs.subst_key_of(
                    kiln_ast::written_refs::SubstKind::PartialMatch,
                    self.ast.first(partial),
                    canonical,
                    0,
                )
            }) {
                self.record_spec_partial_attempt(who, ak);
            } else if r.is_some() {
                self.note_extent_miss(
                    None,
                    kiln_ast::written_refs::ExtentChargeEvent::UncommittedScope,
                );
            }
        }
        self.end_written_partial_attempt(written_attempt, r.is_some());
        if r.is_none() {
            let was_repeat = key.is_some_and(|k| k.index() < keys_before);
            let template = self.ast.first(partial);
            let kind = kiln_ast::written_refs::SubstKind::PartialMatch;
            // An earlier attempt's key accounts for one lost here, but not
            // for the name that withheld this one's.
            let lost_attempt = lost_attempt.filter(|&l| {
                key.is_none()
                    && (l == LostAttempt::Withheld
                        || self
                            .ast
                            .written_refs
                            .subst_key_of(kind, template, canonical, 0)
                            .is_none())
            });
            self.record_discarded_partial(lookup, key, caller, was_repeat);
            if let Some(l) = lost_attempt {
                self.charge_lost_attempt(l, kind, template, caller, poi);
            }
        }
        r
    }

    /// The tail of [`Self::deduce_partial`]: `Some(deduced)` when the
    /// associated constraints of partial specialization `partial` (row
    /// `p`, parameter list `list`) are satisfied with its deduced
    /// arguments ([temp.spec.partial.match]/2).
    #[allow(clippy::too_many_arguments, reason = "tail of deduce_partial")]
    fn partial_constraints_ok(
        &mut self,
        partial: DeclId,
        p: &kiln_ast::templates::PartialSpecInfo,
        list: kiln_ast::templates::TemplateParamList,
        deduced: ArgListId,
        who: DeclId,
        poi: Loc,
        key: Option<crate::written_keys::KeyScopeId>,
    ) -> Option<ArgListId> {
        let tmpl = p.template;
        // [temp.spec.partial.match]/2: the partial specialization's
        // associated constraints must be satisfied (§8.3).
        // A partial specialization of a member template redeclared in a
        // class template specialization keeps the original's constraints,
        // checked with that specialization's levels outside its own
        // ([temp.spec.partial.member]/2).
        let member = self.inst.concepts.member_constraints.get(&partial).cloned();
        let head = match member {
            Some((m, _)) => self
                .ast
                .partial_spec_info(m)
                .map_or(list, |(_, i)| *self.ast.templates.param_list(i.params)),
            None => list,
        };
        let mut constraints = Vec::new();
        self.head_constraints(head.params, head.requires, &mut constraints);
        if !constraints.is_empty() {
            if let Some(k) = key {
                let canon_deduced = self.ast.types.canonical_args(deduced);
                self.key_scope_delegate_to(
                    k,
                    kiln_ast::written_refs::SubstKind::Satisfaction,
                    self.ast.first(partial),
                    canon_deduced,
                    0,
                );
            }
            let mut levels = match member {
                Some((_, outer)) => outer,
                None => Self::outer_levels(tmpl, list.depth),
            };
            levels.push(deduced, p.partial, LevelMode::Substitute);
            let spec = matches!(
                self.kind_of(who),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            )
            .then_some((p.partial, who));
            let saved = std::mem::replace(&mut self.inst.concepts.partial_access, spec);
            // Suspend any enclosing key scope (e.g. an outer `PartialSpecDeduction`
            // frame still on the stack) so `check_constraints` does not attach
            // this partial's constraints as a delegation of the outer match.
            self.key_scope_suspend();
            let sp = Self::sat_spelling_of(
                deduced,
                0,
                false,
                kiln_ast::written_refs::SpellingRest::Deduced,
            );
            let sat = self.with_sat_spelling(sp, |s| {
                s.check_constraints(partial, &constraints, &levels, deduced, poi)
            });
            self.key_scope_resume();
            self.inst.concepts.partial_access = saved;
            if !self.sat_ok(sat) {
                return None;
            }
        }
        Some(deduced)
    }

    /// [temp.spec.partial.match]/2, [temp.deduct.type]/17, /20, CWG 1558
    /// (WP-4210): substitutes each instantiation-dependent non-type template
    /// parameter type of partial specialization `partial` with its prior
    /// deduced arguments (including empty and pack-expansion NTTP packs),
    /// and checks both the type of a template-id deduction and whether the
    /// deduced value binds the substituted type. Runs inside the
    /// `PartialMatch` key scope so
    /// resolved dependent names in the head (e.g. `void_t<typename T::X> *`)
    /// record keyed written-reference rows through the ordinary substitution
    /// path. Records the substituted type before parameter adjustment, or
    /// `Failed` when its substitution trapped an error (WP-5603).
    #[allow(clippy::too_many_lines, reason = "one parameter's checks in order")]
    fn check_deduced_partial_nttp_types(
        &mut self,
        partial: DeclId,
        params: &[DeclId],
        deduced: &DeducedArgs,
        poi: Loc,
        mut roots: Option<&mut Vec<RootSlot>>,
    ) -> bool {
        use crate::templ::pack::{Expansion, type_pattern};

        let deferred = deduced.deferred_nttp_types.as_deref().unwrap_or_default();
        let depth = deduced.depth;
        let args = &deduced.args;
        for (j, (&pd, &a)) in params.iter().zip(args).enumerate() {
            if self.kind_of(pd) != DeclKind::NonTypeTemplateParm {
                continue;
            }
            if let Some(roots) = &mut roots {
                roots.push(RootSlot::NOT_REACHED);
            }
            let reject = |s: &Self, roots: Option<&mut Vec<RootSlot>>, failed_type| {
                if let Some(roots) = roots {
                    if failed_type {
                        *roots.last_mut().expect("slot for the current NTTP") = RootSlot::FAILED;
                    }
                    s.skip_partial_nttp_roots(roots, &params[j + 1..]);
                }
                false
            };
            let Some(pty) = self.ast.decls.get(pd).ty() else { continue };
            if !self.is_instantiation_dependent_type(pty) {
                continue;
            }
            // A bare `auto` or constrained `C<...> auto` placeholder has no
            // non-constraint dependent part to substitute here (its
            // type-constraint is checked in `partial_constraints_ok`).
            if matches!(
                self.ast.types.view(self.ast.types.desugar_top(pty).ty()),
                TypeView::Auto { .. }
            ) {
                if !self.value_fits_param_type(pty, a) {
                    return reject(self, roots, false);
                }
                continue;
            }
            let mut checks = deferred.iter().filter(|c| usize::from(c.param) == j);
            let prior = &args[..j];
            let scope = self.nttp_written_scope(pd, params.get(j + 1).copied(), poi);
            if self.is_pack_decl(pd)
                && let Some(pattern) = type_pattern(self, pty)
            {
                let args = self.prior_levels(partial, depth, prior);
                let expanded = self.in_template_context(partial, |s| {
                    s.access_ctx = Some(partial);
                    let mut sub = Substituter::new(s, &args);
                    sub.final_subst = true;
                    sub.with_written_scope(scope, |sub| {
                        sub.expand_type_pattern(pattern, poi, None, false, |sub| {
                            let trapped = sub.sema.sfinae_errors();
                            let ty = sub.ty(pattern, poi)?;
                            Ok((ty, sub.sema.sfinae_errors() > trapped))
                        })
                    })
                });
                match expanded {
                    Ok(Expansion::Elements(elems)) => {
                        if let Some(roots) = &mut roots
                            && !elems.is_empty()
                        {
                            roots.pop();
                            roots.extend(elems.iter().map(|&(ty, failed)| {
                                if failed { RootSlot::FAILED } else { RootSlot::ty(ty) }
                            }));
                        }
                        let elem_tys: Vec<QualType> = elems.iter().map(|&(ty, _)| ty).collect();
                        if !self.check_partial_nttp_pack(&elem_tys, a, checks) {
                            return reject(self, roots, false);
                        }
                    }
                    Ok(Expansion::Unexpanded(_)) => {
                        if !self.value_fits_param_type(pty, a) {
                            return reject(self, roots, false);
                        }
                    }
                    Err(_) => return reject(self, roots, true),
                }
                continue;
            }
            if self.ast.types.qflags(pty).contains(TypeFlags::UNEXPANDED_PACK) {
                if !self.value_fits_param_type(pty, a) {
                    return reject(self, roots, false);
                }
                continue;
            }
            let args = self.prior_levels(partial, depth, prior);
            let trapped = self.sfinae_errors();
            let subst_ty = self.in_template_context(partial, |s| {
                s.access_ctx = Some(partial);
                let mut sub = Substituter::new(s, &args);
                sub.final_subst = true;
                sub.with_written_scope(scope, |sub| sub.ty(pty, poi))
            });
            let Ok(subst_ty) = subst_ty else { return reject(self, roots, true) };
            if let Some(roots) = &mut roots {
                let slot = if self.sfinae_errors() > trapped {
                    RootSlot::FAILED
                } else {
                    RootSlot::ty(subst_ty)
                };
                *roots.last_mut().expect("slot for the current NTTP") = slot;
            }
            let subst_ty = self.adjust_nttp_type(subst_ty);
            if !checks.all(|c| self.substituted_nttp_type_matches(subst_ty, c.ty))
                || !self.value_fits_param_type(subst_ty, a)
            {
                return reject(self, roots, false);
            }
        }
        true
    }

    fn skip_partial_nttp_roots(&self, roots: &mut Vec<RootSlot>, params: &[DeclId]) {
        let skipped =
            params.iter().filter(|&&p| self.kind_of(p) == DeclKind::NonTypeTemplateParm).count();
        roots.resize(roots.len() + skipped, RootSlot::NOT_REACHED);
    }

    /// Each value and each template-id deduction must fit its own
    /// substituted pack element type.
    fn check_partial_nttp_pack<'a>(
        &mut self,
        types: &[QualType],
        arg: TemplateArg,
        checks: impl Iterator<Item = &'a DeferredNttpType>,
    ) -> bool {
        let values = match arg.view() {
            ArgView::Pack(list) => self.ast.types.args(list).to_vec(),
            _ => vec![arg],
        };
        if types.len() != values.len() {
            return false;
        }
        for check in checks {
            let Some(&ty) = check.element.and_then(|i| types.get(i as usize)) else {
                return false;
            };
            let ty = self.adjust_nttp_type(ty);
            if !self.substituted_nttp_type_matches(ty, check.ty) {
                return false;
            }
        }
        types.iter().zip(values).all(|(&ty, value)| {
            let ty = self.adjust_nttp_type(ty);
            self.value_fits_param_type(ty, value)
        })
    }

    /// Whether deduced value `a` binds a non-type template parameter of type
    /// `pty` in a partial specialization being matched ([temp.deduct.type]/20,
    /// [temp.arg.nontype]/1; clang `ConvertDeducedTemplateArgument` with
    /// `CTAK_Deduced`): a parameter typed by a placeholder deduces it from
    /// the value's type (`auto *P` binds `&x`, not `0` or `nullptr`); an
    /// integral one takes an integral or unscoped enumeration value it
    /// represents (no narrowing: `1u`, `'c'`, `e1` bind `int N`, `256` not
    /// `unsigned char C`); any other one only a value of its own type
    /// (`int *P` does not bind `nullptr`, `double D` not `1.0f`, `E V` not
    /// `1`). A deduced pack fits when each element does (`template<char...
    /// Cs>` against `300L`).
    fn value_fits_param_type(&mut self, pty: QualType, a: TemplateArg) -> bool {
        let (ty, value) = match a.view() {
            ArgView::Value { ty, value } => (ty, value),
            ArgView::Pack(l) => {
                let es: Vec<TemplateArg> = self.ast.types.args(l).to_vec();
                let pty = match self.ast.types.canonical_view(pty) {
                    TypeView::PackExpansion { pattern, .. } => pattern,
                    _ => pty,
                };
                return es.into_iter().all(|e| self.value_fits_param_type(pty, e));
            }
            _ => return true,
        };
        if ty == QualType::ERROR || pty == QualType::ERROR {
            return true;
        }
        let aty = self.ast.types.canonical(crate::conv::strip_cv(self, ty));
        if self.nttp_type_has_placeholder(pty) {
            return self.nttp_placeholder_matches(pty, aty);
        }
        let t = &self.ast.types;
        let canon = t.canonical(crate::conv::strip_cv(self, pty));
        if self.is_dependent_type(canon) || aty == canon {
            return true;
        }
        if !t.is_integral(canon) || t.as_enum(canon).is_some() {
            return false;
        }
        if !t.is_integral(aty) && !crate::conv::rank::is_unscoped_enum(self, aty) {
            return false;
        }
        self.const_int(value).is_none_or(|v| self.int_fits(canon, v))
    }

    /// Whether non-type template parameter type `q` contains a placeholder
    /// ([`Sema::contains_deduced`], walking pointers, references, member
    /// pointers, arrays, and function return types).
    pub(crate) fn nttp_type_has_placeholder(&self, q: QualType) -> bool {
        self.contains_deduced(q)
    }

    /// Whether the type `pt` of a non-type template parameter, which
    /// contains a placeholder, deduces from argument type `at`
    /// ([temp.deduct.type]/20 with the placeholder as an invented type
    /// parameter, [dcl.type.auto.deduct]/4): `auto` matches any type, `auto
    /// *` a pointer, `auto (*)(int)` a matching function pointer, `auto Q::*`
    /// a pointer to member of `Q` (`deduce_match`). A synthesized `auto`
    /// ([temp.func.order]/3) is a unique type, so only a bare placeholder
    /// matches it.
    pub(crate) fn nttp_placeholder_matches(&mut self, pt: QualType, at: QualType) -> bool {
        let pt = crate::conv::strip_cv(self, pt);
        if self.contains_undeduced_auto(pt) {
            let Some(deduced) = self.deduce_match_exact_exc(pt, at) else { return false };
            // A bare `C auto` parameter has its immediately-declared constraint
            // attached by `attach_nttp_type_constraint` and checked by
            // `partial_constraints_ok`; any other constrained placeholder
            // (`C auto (*)(int)`, `C auto *`, `C auto &`, `C decltype(auto)`)
            // checks its type-constraint against the deduced placeholder here
            // ([dcl.type.auto.deduct]/4).
            let bare_auto = matches!(
                self.ast.types.view(self.ast.types.desugar_top(pt).ty()),
                TypeView::Auto { keyword: kiln_ast::types::AutoKeyword::Auto, .. }
            );
            if !bare_auto && !self.placeholder_constraint_satisfied(pt, deduced) {
                return false;
            }
            return true;
        }
        let t = &self.ast.types;
        if let TypeView::MemberPointer { pointee, class } = t.canonical_view(pt) {
            let TypeView::MemberPointer { pointee: ap, class: ac } = t.canonical_view(at) else {
                return false;
            };
            let same_class =
                t.canonical(QualType::unqual(class)) == t.canonical(QualType::unqual(ac));
            return same_class && self.nttp_placeholder_matches(pointee, ap);
        }
        if let Some((_, tmpl)) = self.undeduced_ctad(t.canonical(pt)) {
            return self.ctad_placeholder_matches(tmpl, at);
        }
        let t = &self.ast.types;
        t.same_unqualified(t.canonical(pt), t.canonical(at))
    }

    /// Whether a non-type parameter typed by the deduced class template
    /// placeholder for `tmpl` (`template <fs F>`, [temp.param]/6,
    /// [dcl.type.class.deduct]/2) binds a value of type `at`: class
    /// template argument deduction from that value picks its copy
    /// deduction candidate ([over.match.class.deduct]/1.3), so any
    /// specialization of `tmpl` (`fs<3>`, or a synthesized `fs<N>` or the
    /// same placeholder in partial ordering) matches (clang
    /// `ConvertDeducedTemplateArgument` → `CheckTemplateArgument`). A
    /// placeholder for an alias template is not checked here.
    fn ctad_placeholder_matches(&self, tmpl: DeclId, at: QualType) -> bool {
        if self.kind_of(tmpl) != DeclKind::ClassTemplate {
            return true;
        }
        let want = self.ast.first(tmpl);
        let t = &self.ast.types;
        let named = match t.canonical_view(at) {
            TypeView::TemplateSpecialization { name, .. }
            | TypeView::DeducedTemplateSpecialization { name, .. } => t.template_decl(name),
            _ => t.as_record(at).and_then(|d| self.ast.spec_info(d)).map(|(_, s)| s.template),
        };
        named.is_some_and(|d| self.ast.first(d) == want)
    }

    /// Whether the arguments of partial specialization `p`, with
    /// `deduced` substituted, are the specialization's arguments
    /// `canonical` ([temp.spec.partial.match]/2: non-deduced contexts
    /// must match too). With `ordering`, `deduced` and `canonical` name
    /// another partial specialization's synthesized parameters
    /// ([temp.deduct.partial]/12) and are compared without conversion,
    /// and no key scope records (spec/ast.md §18.14.3). `key` is the
    /// match's key scope: when it records, the substituted written
    /// arguments begin its root, one slot per written argument
    /// (§18.14.10).
    #[allow(clippy::too_many_arguments, reason = "the match's state")]
    fn partial_args_match(
        &mut self,
        p: &kiln_ast::templates::PartialSpecInfo,
        depth: u16,
        deduced: ArgListId,
        canonical: ArgListId,
        ordering: bool,
        loc: Loc,
        key: Option<crate::written_keys::KeyScopeId>,
    ) -> bool {
        if ordering {
            self.key_scope_suspend();
            let r = self.partial_args_match_in(p, depth, deduced, canonical, true, loc, None);
            self.key_scope_resume();
            return r;
        }
        self.partial_args_match_in(p, depth, deduced, canonical, false, loc, key)
    }

    /// The arguments partial specialization `p` was written with, a
    /// converted pack (`X<T, Ts...>` of a variadic primary) element by
    /// element (its elements are substituted, then converted again), and
    /// whether there was one.
    fn partial_written_args(
        &self,
        p: &kiln_ast::templates::PartialSpecInfo,
    ) -> (Vec<TemplateArg>, bool) {
        let mut written: Vec<TemplateArg> = Vec::new();
        let mut packed = false;
        for &a in self.ast.types.args(p.args) {
            match a.view() {
                ArgView::Pack(l) => {
                    packed = true;
                    written.extend_from_slice(self.ast.types.args(l));
                }
                _ => written.push(a),
            }
        }
        (written, packed)
    }

    /// [`Self::partial_args_match`] without the suspension.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "substitution, roots and matching use the same argument list"
    )]
    fn partial_args_match_in(
        &mut self,
        p: &kiln_ast::templates::PartialSpecInfo,
        depth: u16,
        deduced: ArgListId,
        canonical: ArgListId,
        ordering: bool,
        loc: Loc,
        key: Option<crate::written_keys::KeyScopeId>,
    ) -> bool {
        // The root's slot bounds in `out` and whether the slot's
        // substitution trapped an error, only when the key records.
        let key = key.filter(|&k| self.key_scope_records(k));
        let mut bounds: Vec<(usize, usize, bool)> = Vec::new();
        let (written, packed) = self.partial_written_args(p);
        let deduced_elems: Vec<TemplateArg> = self.ast.types.args(deduced).to_vec();
        let mut args = Self::outer_levels(p.template, depth);
        args.push(deduced, p.partial, LevelMode::Substitute);
        let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
        let mut out = Vec::with_capacity(written.len());
        let mut has_expr = packed;
        let mut expanded = false;
        let mut failed = false;
        let scope = (!ordering).then(|| self.partial_arg_scope(p.partial, loc)).flatten();
        let mut subst = |s: &mut Substituter<'_, '_, '_>| {
            for &a in &written {
                let before = out.len();
                let trapped = s.sema.sfinae_errors();
                if let Some(i) = s.sema.bare_nttp_index(a, depth) {
                    out.push(deduced_elems.get(usize::from(i)).copied().unwrap_or(a));
                    if key.is_some() {
                        bounds.push((before, out.len(), false));
                    }
                    continue;
                }
                match s.expand_arg(a, loc) {
                    Ok(Some(v)) => {
                        // An expanded pack: compare after conversion.
                        has_expr = true;
                        expanded = true;
                        out.extend(v);
                        if key.is_some() {
                            bounds.push((before, out.len(), s.sema.sfinae_errors() > trapped));
                        }
                        continue;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
                let Ok(x) = s.template_arg(a, loc) else {
                    failed = true;
                    break;
                };
                has_expr |= matches!(x.view(), ArgView::Expr { .. } | ArgView::Pack(_));
                out.push(x);
                if key.is_some() {
                    bounds.push((before, out.len(), s.sema.sfinae_errors() > trapped));
                }
            }
        };
        let mut sub = Substituter::new(self, &args);
        if let Some(scope) = scope {
            sub.with_partial_written_scope(scope, subst);
        } else {
            subst(&mut sub);
        }
        self.ast.templates.dependent_depth = saved;
        // The root (spec/ast.md §18.14.10): one slot per written argument
        // (a written pack group element by element), each the substituted
        // argument as written, before any conversion below; a pack
        // expansion's elements in order; a bare non-type parameter's
        // deduced value. A slot whose substitution trapped an error reads
        // `Failed` whatever it returned: a node over an error, or a
        // complete one (an access check, a narrowing). After a slot that
        // returned a result the later slots are substituted (WP-5603).
        if let Some(k) = key {
            let mut slots: Vec<RootSlot> = bounds
                .iter()
                .map(|&(lo, hi, trapped)| {
                    if trapped {
                        RootSlot::FAILED
                    } else {
                        RootSlot::args(self.ast.types.arg_list(&out[lo..hi]))
                    }
                })
                .collect();
            if failed {
                slots.push(RootSlot::FAILED);
                slots.resize(written.len(), RootSlot::NOT_REACHED);
            }
            self.key_scope_set_root(k, &slots);
        }
        if failed {
            return false;
        }
        let types = &self.ast.types;
        let want = types.args(canonical);
        if out.len() == want.len()
            && out.iter().zip(want).all(|(&x, &y)| types.canonical_arg(x) == y)
        {
            return true;
        }
        // A converted pack of either side compares element-wise.
        let flat = |l: &[TemplateArg]| -> Vec<TemplateArg> {
            let mut v = Vec::with_capacity(l.len());
            for &x in l {
                match x.view() {
                    ArgView::Pack(p) => {
                        v.extend(types.args(p).iter().map(|&e| types.canonical_arg(e)));
                    }
                    _ => v.push(types.canonical_arg(x)),
                }
            }
            v
        };
        if flat(&out) == flat(want) {
            return true;
        }
        if ordering
            && out.len() == want.len()
            && out.iter().zip(want).all(|(&x, &y)| self.same_arg_with_deduced_defaults(x, y))
        {
            return true;
        }
        // In partial ordering both sides name `a`'s synthesized
        // parameters: nothing to convert, except the elements of an
        // expanded pack, which come back as expressions (`P<0, D...>`
        // deducing `D` = `<1, E...>` from `P<0, 1, E...>`; libstdc++'s
        // `_Parse_int<'0', 'x', D...>` against `<'0', D...>`, WP-811).
        if !has_expr || (ordering && !expanded) {
            return false;
        }
        // A substituted expression argument (`N + 1`) is converted to
        // its value before comparing.
        match self.check_template_args(p.template, &out, &[], loc) {
            Ok(conv) => {
                self.discard_resolved_nttp_exprs(&out);
                conv.canonical == canonical
            }
            Err(()) => false,
        }
    }

    /// Whether substituted argument `x` of partial ordering
    /// ([`Self::partial_at_least_as_specialized`]) is the synthesized
    /// argument `y` once a template template parameter deduced from a
    /// longer template-id of a synthesized one takes that template-id's
    /// extra arguments as its defaults ([temp.deduct.partial]/12 with
    /// [temp.arg.template]/3; clang's `DeducedTemplateName`, CWG2398 /
    /// P3310R5, as `deduce_ttp_id_args` deduces it): `Cont<V>` of
    /// `template <template <class> class Cont, class V> R<Cont<V>>`
    /// deduced from `Cont'<V', A'>` substitutes to `Cont'<V'>`, which is
    /// `Cont'<V', A'>`, so `R<Cont<V, A>>` of `template <class, class>
    /// class Cont` is more specialized (WP-1212, Boost.Container's
    /// `container_rebind`).
    fn same_arg_with_deduced_defaults(&self, x: TemplateArg, y: TemplateArg) -> bool {
        let t = &self.ast.types;
        let (x, y) = (t.canonical_arg(x), t.canonical_arg(y));
        if x == y {
            return true;
        }
        match (x.view(), y.view()) {
            (ArgView::Type(qx), ArgView::Type(qy)) => self.same_type_with_deduced_defaults(qx, qy),
            _ => false,
        }
    }

    /// [`Self::same_arg_with_deduced_defaults`] for canonical types,
    /// through pointers, references, arrays and template arguments
    /// (`Cont<V> *` against `Cont'<V', A'> *`).
    fn same_type_with_deduced_defaults(&self, x: QualType, y: QualType) -> bool {
        let t = &self.ast.types;
        let (x, y) = (t.canonical(x), t.canonical(y));
        if x == y {
            return true;
        }
        if x.quals() != y.quals() {
            return false;
        }
        let same = |a: QualType, b: QualType| self.same_type_with_deduced_defaults(a, b);
        match (t.canonical_view(x), t.canonical_view(y)) {
            (TypeView::Pointer(a), TypeView::Pointer(b))
            | (TypeView::LValueRef(a), TypeView::LValueRef(b))
            | (TypeView::RValueRef(a), TypeView::RValueRef(b))
            | (TypeView::IncompleteArray(a), TypeView::IncompleteArray(b)) => same(a, b),
            (TypeView::ConstantArray(a), TypeView::ConstantArray(b)) => {
                a.size == b.size && same(a.elem, b.elem)
            }
            (
                TypeView::MemberPointer { pointee: a, class: ca },
                TypeView::MemberPointer { pointee: b, class: cb },
            ) => {
                let (ca, cb) = (QualType::unqual(ca), QualType::unqual(cb));
                same(ca, cb) && same(a, b)
            }
            (
                TypeView::TemplateSpecialization { name: nx, args: ax, .. },
                TypeView::TemplateSpecialization { name: ny, args: ay, .. },
            ) => {
                let ny = t.canonical_template_name(ny);
                if t.canonical_template_name(nx) != ny {
                    return false;
                }
                let (ax, ay) = (t.args(ax), t.args(ay));
                // Only a synthesized template template parameter has
                // deduced defaults; any other template-id compares its
                // arguments one to one.
                let ttp = matches!(
                    t.template_name_view(ny),
                    TemplateName::CanonTemplateTemplateParm { .. }
                );
                (ax.len() == ay.len() || (ttp && ax.len() < ay.len()))
                    && !ay[ax.len()..].iter().any(|&a| self.is_pack_arg(a))
                    && ax.iter().zip(ay).all(|(&a, &b)| self.same_arg_with_deduced_defaults(a, b))
            }
            _ => false,
        }
    }

    /// The most specialized of the matching partial specializations
    /// `matched` ([temp.spec.partial.match]/1.3,
    /// [temp.spec.partial.order]), else the ambiguity diagnostic.
    fn most_specialized_partial(
        &mut self,
        who: DeclId,
        args: ArgListId,
        matched: &[PartialMatch],
        poi: Loc,
    ) -> Result<PartialMatch, ()> {
        let mut best = matched[0];
        for &m in &matched[1..] {
            if self.partial_more_specialized(m.index, best.index, poi) {
                best = m;
            }
        }
        let unique = matched.iter().all(|m| {
            m.index == best.index || self.partial_more_specialized(best.index, m.index, poi)
        });
        if unique {
            return Ok(best);
        }
        let name = if self.kind_of(who) == DeclKind::CXXRecord {
            self.ty_str(self.tag_type(who))
        } else {
            self.spec_name(who, args)
        };
        let mut d = self.diag(DiagId::sema_partial_spec_ambiguous, poi).arg(name);
        for m in matched {
            let note = self
                .diag(DiagId::note_partial_spec_match, self.ast.decls.get(m.partial).loc())
                .arg(self.partial_spec_bindings(m.partial, m.args));
            d = d.with_note(note);
        }
        self.emit(d);
        Err(())
    }

    /// A pack parameter of `params` deduced from no elements is empty
    /// ([temp.deduct.type]/9).
    fn empty_undeduced_packs(&mut self, params: ListId, d: &mut DeducedArgs) {
        for i in 0..self.ast.lists.len(params) {
            let pack = self
                .ast
                .lists
                .at::<DeclId>(params, i)
                .and_then(|x| self.ast.template_parm(x))
                .is_some_and(|x| x.pack);
            if pack && matches!(d.args.get(i).map(TemplateArg::view), Some(ArgView::Null)) {
                let l = self.ast.types.arg_list(&[]);
                d.args[i] = TemplateArg::pack(l);
            }
        }
    }

    /// Whether partial specialization row `a` is more specialized than
    /// row `b` ([temp.spec.partial.order]/1, [temp.func.order]/5).
    fn partial_more_specialized(&mut self, a: u32, b: u32, loc: Loc) -> bool {
        if !self.partial_at_least_as_specialized(a, b, loc) {
            return false;
        }
        if !self.partial_at_least_as_specialized(b, a, loc) {
            return true;
        }
        // CWG1432 (open; clang's speculative fix in `getMoreSpecialized`,
        // the class analogue of CWG1395): when both deductions succeed and
        // exactly one side's trailing primary pack ends in an expansion,
        // the side with the shorter pack and no expansion wins, so
        // `C<T>` beats `C<T, U...>`. kiln's list deduction already fails
        // an expansion against a non-pack parameter and a longer argument
        // list ([temp.deduct.type]/9), so this is a backstop that keeps
        // the two orders in step with clang if that deduction relaxes.
        if let Some(r) = self.cwg1432_tie_break(a, b) {
            return r;
        }
        // [temp.spec.partial.order]/1, [temp.func.order]/6: equally
        // specialized, the more constrained, provided /6.2.2 makes the
        // constraints comparable: equivalent template-parameter-lists and
        // the same arguments (clang `getMoreSpecialized`), so
        // `template<class T, class U> requires C<T> X<T*, U*>` and
        // `template<class T, class U> requires D<T> X<U*, T*>` stay
        // ambiguous.
        let (Some(pa), Some(pb)) =
            (self.ast.templates.partial(a).copied(), self.ast.templates.partial(b).copied())
        else {
            return false;
        };
        let (ka, ca) = self.partial_constraints(pa.partial);
        if ca.is_empty() {
            return false;
        }
        let (la, lb) =
            (*self.ast.templates.param_list(pa.params), *self.ast.templates.param_list(pb.params));
        if !self.same_template_heads(la.params, lb.params) {
            return false;
        }
        let (xa, xb) = (
            self.ast.types.args(pa.canonical).to_vec(),
            self.ast.types.args(pb.canonical).to_vec(),
        );
        if self.flat_canonical(&xa) != self.flat_canonical(&xb) {
            return false;
        }
        let (kb, cb) = self.partial_constraints(pb.partial);
        self.more_constrained(ka, &ca, kb, &cb)
    }

    /// The CWG1432 tie-break between equally specialized partial
    /// specializations `a` and `b` (see `partial_more_specialized`):
    /// `Some(true)` when `a` wins, `Some(false)` when `b` does, `None` when
    /// the rule does not apply.
    fn cwg1432_tie_break(&self, a: u32, b: u32) -> Option<bool> {
        let t = &self.ast.templates;
        let (pa, pb) = (t.partial(a)?, t.partial(b)?);
        let (sa, ea) = self.trailing_pack_shape(pa.canonical)?;
        let (sb, eb) = self.trailing_pack_shape(pb.canonical)?;
        if sa == sb || ea == eb {
            return None;
        }
        // The side whose pack is longer and ends in an expansion loses.
        if sa > sb && ea {
            return Some(false);
        }
        if sb > sa && eb {
            return Some(true);
        }
        None
    }

    /// The size of the trailing argument pack of canonical argument list
    /// `l` (the primary's trailing parameter pack), and whether its last
    /// element is a pack expansion.
    fn trailing_pack_shape(&self, l: ArgListId) -> Option<(usize, bool)> {
        let args = self.ast.types.args(l);
        let ArgView::Pack(p) = args.last()?.view() else { return None };
        let es = self.ast.types.args(p);
        Some((es.len(), es.last().is_some_and(|&e| self.is_pack_expansion_arg(e))))
    }

    /// Whether partial specialization row `a` is at least as specialized
    /// as row `b`: `b`'s parameters deduce from `a`'s arguments, with
    /// `a`'s parameters as unique synthesized types
    /// ([temp.spec.partial.order]/1.2, [temp.deduct.partial]). Cached.
    fn partial_at_least_as_specialized(&mut self, a: u32, b: u32, loc: Loc) -> bool {
        if let Some(&r) = self.templ.partial_order.get(&(a, b)) {
            return r;
        }
        let (Some(pa), Some(pb)) =
            (self.ast.templates.partial(a).copied(), self.ast.templates.partial(b).copied())
        else {
            return false;
        };
        let lb = *self.ast.templates.param_list(pb.params);
        let ps: Vec<TemplateArg> = self.ast.types.args(pb.canonical).to_vec();
        let as_: Vec<TemplateArg> = self.ast.types.args(pa.canonical).to_vec();
        self.push_sfinae_state();
        let mut d = DeducedArgs::new(lb.depth, self.ast.lists.len(lb.params));
        d.params = Some(lb.params);
        // [temp.deduct.type]/9: a pack expansion of `a`'s (a synthesized
        // pack) is deduced as a whole by a pack expansion of `b`'s, as
        // clang does (`template <class... P> C<0, T<P...>>` against
        // `template <int R, class... P> C<R, T<P...>>`).
        d.expansions = true;
        let ok = self.deduce_args(&ps, &as_, true, &mut d, loc) == Tdk::Success;
        if ok && pb.has_pack {
            // [temp.deduct.partial]: `C<A, B...>` deduces from `C<A'>`
            // with `B` empty, as in matching.
            self.empty_undeduced_packs(lb.params, &mut d);
        }
        let mut ok = ok && d.first_undeduced().is_none();
        // [temp.deduct.type]/20: a non-type parameter of `b`'s deduced
        // from a synthesized argument of another type fails, so `b` typed
        // `int E` does not deduce from `a`'s synthesized `auto E`.
        if ok && self.deduced_nttp_type_mismatch(&pb, lb, &d.args, loc) {
            ok = false;
        }
        if ok {
            // [temp.deduct.partial]/12 via [temp.deduct.type]/1 (clang
            // `FinishTemplateArgumentDeduction` with `IsPartialOrdering`):
            // `b`'s arguments with the deduced values substituted must be
            // `a`'s, its non-deduced contexts included, so
            // `X<T, when<f(T)>>` is not deduced from `X<M, when<c>>`
            // (Boost.Hana's `when<condition>` dispatch; WP-787).
            let deduced = self.ast.types.arg_list(&d.args);
            ok = self.partial_args_match(&pb, lb.depth, deduced, pa.canonical, true, loc, None);
        }
        let failed = self.pop_sfinae_state().errors > 0;
        let r = ok && !failed;
        let _ = self.templ.partial_order.insert((a, b), r);
        r
    }

    /// Whether partial specialization `p` is not more specialized than
    /// its primary template ([temp.spec.partial.general]/9.2, DR1495;
    /// clang `isMoreSpecializedThanPrimary` / `getMoreSpecialized`), so
    /// it is diagnosed. With the primary's own parameters as unique
    /// synthesized arguments ([temp.spec.partial.order]/1):
    /// - `p` is at least as specialized as the primary when the primary's
    ///   parameters deduce from `p`'s arguments; a pack expansion of `p`'s
    ///   only deduces a pack (`template<class... Ts> S<Ts..., int>` against
    ///   `template<class T, class... Us> S` is not);
    /// - the primary is at least as specialized as `p` when `p`'s
    ///   parameters deduce from the primary's arguments and substituting
    ///   them gives those arguments back ([temp.deduct.partial]/12);
    /// - equally specialized, `p` must be more constrained
    ///   ([temp.func.order]/6), which constraints decide only when the two
    ///   template-parameter-lists are equivalent and `p`'s arguments are the
    ///   primary's own ([temp.func.order]/6.2.2; clang
    ///   `TemplateParameterListsAreEqual` + `TemplateArgumentListAreEqual`).
    ///
    /// A non-type parameter typed by a placeholder or by another parameter
    /// (`template<auto V>`, `template<class T, T V>`), on either side, has
    /// its type deduced from the synthesized argument's type
    /// ([temp.deduct.type]/20; `deduce_nttp_type`,
    /// [`Self::deduced_nttp_type_mismatch`]): a synthesized `auto` is a
    /// unique type that only a placeholder or a type parameter matches, so
    /// `template<int N> A<N>` of `template<auto N> A` is more specialized
    /// and `template<class T, T N> A<N>` is not (WP-1105).
    ///
    /// Not checked (false): a partial specialization of a member template
    /// of a templated class, which clang checks per instantiation of the
    /// enclosing class (`Substituter::member_partial_spec` calls this
    /// again on the redeclared one).
    pub(crate) fn not_more_specialized_than_primary(&mut self, p: DeclId, loc: Loc) -> bool {
        let Some((_, info)) = self.ast.partial_spec_info(p) else { return false };
        let info = *info;
        let lp = *self.ast.templates.param_list(info.params);
        if lp.depth > 0 {
            return false;
        }
        let head = self.head_template(info.template);
        let Some(ti) = self.ast.template_info(head).copied() else { return false };
        let lt = *self.ast.templates.param_list(ti.params);
        if lt.depth != lp.depth {
            return false;
        }
        let primary: Vec<DeclId> = self.ast.lists.iter::<DeclId>(lt.params).collect();
        if primary.iter().any(|&x| self.ast.template_parm(x).is_none()) {
            return false;
        }
        let ps: Vec<TemplateArg> = self.ast.types.args(info.canonical).to_vec();
        let as_: Vec<TemplateArg> = primary
            .iter()
            .map(|&x| {
                let a = self.template_param_arg(x);
                self.ast.types.canonical_arg(a)
            })
            .collect();
        // `p` at least as specialized as the primary. Clang 19 converted
        // `p`'s arguments to the primary's parameter types first, so a
        // parameter typed by another one (`template<class T, T N>`) took
        // `template<bool B> V<int, B>` (`DeducedArgs::converted_values`).
        let converted = self.clang_compat < 22;
        let check = |s: &mut Self, d: &DeducedArgs| {
            !converted || s.converted_values_fit(head, lt, &primary, &ps, &d.args, loc)
        };
        if !self.args_deduce(&as_, &ps, lt, converted, loc, check) {
            return true;
        }
        // The primary at least as specialized as `p`.
        let finish = |s: &mut Self, d: &DeducedArgs| {
            if s.deduced_nttp_type_mismatch(&info, lp, &d.args, loc) {
                return false;
            }
            let deduced = s.ast.types.arg_list(&d.args);
            let injected = s.ast.types.arg_list(&as_);
            s.partial_args_match(&info, lp.depth, deduced, injected, true, loc, None)
        };
        if !self.args_deduce(&ps, &as_, lp, false, loc, finish) {
            return false;
        }
        // Equally specialized: [temp.func.order]/6.
        if self.std < kiln_lex::Std::Cxx20 || !self.same_template_heads(lp.params, lt.params) {
            return true;
        }
        let flat = self.flat_canonical(&ps);
        if flat != self.flat_canonical(&as_) {
            return true;
        }
        let (kp, cp) = self.partial_constraints(p);
        if cp.is_empty() {
            return true;
        }
        let (kt, ct) = self.primary_constraints(head);
        !self.more_constrained(kp, &cp, kt, &ct)
    }

    /// The associated constraints of primary template `head` and their
    /// normal-form key (the original member template for a redeclared
    /// one).
    fn primary_constraints(&mut self, head: DeclId) -> (DeclId, Vec<ExprId>) {
        let kt = self.inst.concepts.member_constraints.get(&head).map_or(head, |&(t, _)| t);
        (kt, self.associated_constraints(head))
    }

    /// The "similar constraint" notes after partial specialization `p` was
    /// found not more specialized than its primary template (clang
    /// `checkMoreSpecializedThanPrimary` calls
    /// `MaybeEmitAmbiguousAtomicConstraintsDiagnostic`).
    pub(crate) fn primary_constraint_notes(&mut self, p: DeclId) -> Vec<kiln_diag::Diag> {
        let Some((_, info)) = self.ast.partial_spec_info(p) else { return Vec::new() };
        let head = self.head_template(info.template);
        let (kp, cp) = self.partial_constraints(p);
        let (kt, ct) = self.primary_constraints(head);
        self.similar_atom_notes(kp, &cp, kt, &ct)
    }

    /// Deduces the parameters of list `l` (all of them, an undeduced pack
    /// empty) from `as_` with `ps` as the parameterized arguments, in
    /// partial ordering mode (a pack expansion of `as_` is deduced as a
    /// whole, [temp.deduct.type]/9); then `finish` checks the result. Any
    /// error is a failure (SFINAE).
    fn args_deduce(
        &mut self,
        ps: &[TemplateArg],
        as_: &[TemplateArg],
        l: kiln_ast::templates::TemplateParamList,
        converted_values: bool,
        loc: Loc,
        finish: impl FnOnce(&mut Self, &DeducedArgs) -> bool,
    ) -> bool {
        self.push_sfinae_state();
        let mut d = DeducedArgs::new(l.depth, self.ast.lists.len(l.params));
        d.params = Some(l.params);
        d.expansions = true;
        d.converted_values = converted_values;
        let mut ok = self.deduce_args(ps, as_, true, &mut d, loc) == Tdk::Success;
        if ok {
            self.empty_undeduced_packs(l.params, &mut d);
            ok = d.first_undeduced().is_none() && finish(self, &d);
        }
        let failed = self.pop_sfinae_state().errors > 0;
        ok && !failed
    }

    /// [`Self::deduced_nttp_type_mismatch`] for a non-type parameter pack
    /// of type `pt` deduced as `a`. Clang 22 checks only a placeholder
    /// type against the elements' (`template<auto *... P>` does not deduce
    /// from a synthesized `auto... V`); clang 19 also failed a fixed type
    /// against a synthesized placeholder-typed element, so `template<int...
    /// I> S<I...>` of `template<auto... V> S` is more specialized only
    /// under `-fclang-compat=19`.
    fn pack_nttp_type_mismatch(&mut self, pt: QualType, a: TemplateArg) -> bool {
        let pt = match self.ast.types.canonical_view(pt) {
            TypeView::PackExpansion { pattern, .. } => pattern,
            _ => pt,
        };
        let es: Vec<TemplateArg> = match a.view() {
            ArgView::Pack(l) => self.ast.types.args(l).to_vec(),
            _ => vec![a],
        };
        let placeholder = self.nttp_type_has_placeholder(pt);
        if !placeholder && (self.clang_compat >= 22 || self.ast.types.is_dependent(pt)) {
            return false;
        }
        for e in es {
            // An expansion `V...` has the type of its pattern `V`.
            let e = self.arg_expansion_pattern(e).unwrap_or(e);
            let Some(at) = self.nttp_arg_type(e) else { continue };
            let at = self.ast.types.canonical(crate::conv::strip_cv(self, at));
            let bad = if placeholder {
                !self.nttp_placeholder_matches(pt, at)
            } else {
                self.nttp_type_has_placeholder(at)
            };
            if bad {
                return true;
            }
        }
        false
    }

    /// Whether non-type template argument `a` is a value or names a
    /// non-type template parameter (as a synthesized argument does).
    fn names_nttp(&self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Expr { expr, .. } => self.nttp_decl_of_expr(expr).is_some(),
            ArgView::Profile(pr) => {
                self.ast.types.profile_expr(pr).is_some_and(|x| self.nttp_decl_of_expr(x).is_some())
            }
            _ => true,
        }
    }

    /// The type of non-type template argument `a` (`None` for another
    /// kind, or an erroneous one). An expression naming a non-type template
    /// parameter (e.g. a synthesized argument in partial ordering) keeps the
    /// parameter's declared type (so reference NTTPs like `auto &P` and
    /// `auto (&P)(int)` retain their reference type, which `DeclRefExpr`
    /// stripped).
    fn nttp_arg_type(&self, a: TemplateArg) -> Option<QualType> {
        let expr_ty = |expr: ExprId| {
            if let Some(d) = self.nttp_decl_of_expr(expr)
                && let Some(t) = self.ast.decls.get(d).ty()
            {
                return match self.ast.types.canonical_view(t) {
                    TypeView::PackExpansion { pattern, .. } => pattern,
                    _ => t,
                };
            }
            self.ast.exprs.get(expr).ty()
        };
        let at = match a.view() {
            ArgView::Expr { expr, .. } => expr_ty(expr),
            ArgView::Profile(pr) => expr_ty(self.ast.types.profile_expr(pr)?),
            ArgView::Value { ty, .. } => ty,
            _ => return None,
        };
        (at != QualType::ERROR).then_some(at)
    }

    /// Under `-fclang-compat=19`: whether each argument in `ps` (a partial
    /// specialization's) for a primary parameter typed by another one
    /// (`T N`, primary `head` with list `l` and parameters `params`)
    /// converts to that type with the primary's parameters `deduced` from
    /// `ps` substituted, as clang 19 converted it when it checked the
    /// partial specialization's arguments: the same type, an integral or
    /// unscoped enumeration value to a non-enumeration integral type, or a
    /// qualification conversion of a pointer.
    fn converted_values_fit(
        &mut self,
        head: DeclId,
        l: kiln_ast::templates::TemplateParamList,
        params: &[DeclId],
        ps: &[TemplateArg],
        deduced: &[TemplateArg],
        loc: Loc,
    ) -> bool {
        let mut levels: Option<crate::templ::args::MultiLevelArgs> = None;
        for (&x, &a) in params.iter().zip(ps) {
            if self.kind_of(x) != DeclKind::NonTypeTemplateParm || self.is_pack_decl(x) {
                continue;
            }
            let Some(pt) = self.ast.decls.get(x).ty() else { continue };
            if !self.ast.types.is_dependent(pt) || self.nttp_type_has_placeholder(pt) {
                continue;
            }
            let Some(at) = self.nttp_arg_type(a) else { continue };
            let args = levels.get_or_insert_with(|| {
                let mut m = Self::outer_levels(head, l.depth);
                let list = self.ast.types.arg_list(deduced);
                m.push(list, head, LevelMode::Substitute);
                m
            });
            let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
            let r = Substituter::new(self, args).ty(pt, loc);
            self.ast.templates.dependent_depth = saved;
            let Ok(pt) = r else { return false };
            let t = &self.ast.types;
            let (pt, at) = (
                t.canonical(crate::conv::strip_cv(self, pt)),
                t.canonical(crate::conv::strip_cv(self, at)),
            );
            let t = &self.ast.types;
            let fits = t.same_unqualified(pt, at)
                || (t.is_integral(pt)
                    && t.as_enum(pt).is_none()
                    && (t.is_integral(at) || crate::conv::rank::is_unscoped_enum(self, at)))
                || match (t.pointee(pt), t.pointee(at)) {
                    (Some(pp), Some(ap)) if t.is_pointer(pt) && t.is_pointer(at) => {
                        t.same_unqualified(pp, ap) && pp.quals().contains(ap.quals())
                    }
                    _ => false,
                };
            if !fits {
                return false;
            }
        }
        true
    }

    /// The canonical elements of argument list `l`, packs flattened.
    fn flat_canonical(&self, l: &[TemplateArg]) -> Vec<TemplateArg> {
        let t = &self.ast.types;
        let mut v = Vec::with_capacity(l.len());
        for &x in l {
            match x.view() {
                ArgView::Pack(p) => v.extend(t.args(p).iter().map(|&e| t.canonical_arg(e))),
                _ => v.push(t.canonical_arg(x)),
            }
        }
        v
    }

    /// Whether template parameter lists `a` and `b` have the same length
    /// and pairwise equivalent parameters ignoring constraints
    /// ([temp.func.order]/6.2.2, [temp.over.link]/6).
    fn same_template_heads(&self, a: ListId, b: ListId) -> bool {
        let pa: Vec<DeclId> = self.ast.lists.iter::<DeclId>(a).collect();
        let pb: Vec<DeclId> = self.ast.lists.iter::<DeclId>(b).collect();
        pa.len() == pb.len()
            && pa.iter().zip(&pb).all(|(&x, &y)| self.template_params_equivalent(x, y))
    }

    /// The associated constraints of partial specialization `p`, with the
    /// declaration they belong to (the normal-form key): a partial
    /// specialization redeclared in a class template specialization keeps
    /// the original's ([temp.spec.partial.member]/2, `member_constraints`).
    fn partial_constraints(&self, p: DeclId) -> (DeclId, Vec<ExprId>) {
        let src = self.inst.concepts.member_constraints.get(&p).map_or(p, |&(m, _)| m);
        let mut c = Vec::new();
        if let Some((_, i)) = self.ast.partial_spec_info(src) {
            let l = *self.ast.templates.param_list(i.params);
            self.head_constraints(l.params, l.requires, &mut c);
        }
        (src, c)
    }

    /// [`Self::not_more_specialized_than_primary`]: a non-type parameter
    /// of list `l` (partial specialization `p`'s) deduced from a
    /// synthesized argument of another type fails deduction
    /// ([temp.deduct.type]/20, clang
    /// `err_deduced_non_type_template_arg_type_mismatch`), so the primary
    /// is not at least as specialized: `signed char C` from `long N`, `int
    /// N` or `auto *P` from the unique type of a synthesized `auto V`. A
    /// parameter typed by a placeholder deduces it from the argument's
    /// type (`auto` matches any, `auto *` a pointer: `deduce_match`); one
    /// typed by another parameter of `l` must be the argument's type once
    /// the deduced arguments are substituted (`T` deduced by
    /// `deduce_nttp_type` from that same type matches).
    fn deduced_nttp_type_mismatch(
        &mut self,
        p: &kiln_ast::templates::PartialSpecInfo,
        l: kiln_ast::templates::TemplateParamList,
        deduced: &[TemplateArg],
        loc: Loc,
    ) -> bool {
        let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(l.params).collect();
        let mut levels: Option<crate::templ::args::MultiLevelArgs> = None;
        for (&x, &a) in params.iter().zip(deduced) {
            if self.kind_of(x) != DeclKind::NonTypeTemplateParm {
                continue;
            }
            let Some(pt) = self.ast.decls.get(x).ty() else { continue };
            if self.is_pack_decl(x) {
                if self.pack_nttp_type_mismatch(pt, a) {
                    return true;
                }
                continue;
            }
            let Some(at) = self.nttp_arg_type(a) else { continue };
            let at = self.ast.types.canonical(crate::conv::strip_cv(self, at));
            if self.nttp_type_has_placeholder(pt) {
                if !self.nttp_placeholder_matches(pt, at) {
                    return true;
                }
                continue;
            }
            // An argument expression other than a (synthesized) parameter
            // has the parameter's type once converted
            // (`template<bool c> X<M, when<c>>` deduces from `X<T,
            // when<f<T>::value && g<T>::value>>`; WP-1236).
            if !self.names_nttp(a) {
                continue;
            }
            let pt = if self.ast.types.is_dependent(pt) {
                let args = levels.get_or_insert_with(|| {
                    let mut m = Self::outer_levels(p.template, l.depth);
                    let list = self.ast.types.arg_list(deduced);
                    m.push(list, p.partial, LevelMode::Substitute);
                    m
                });
                let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
                let r = Substituter::new(self, args).ty(pt, loc);
                self.ast.templates.dependent_depth = saved;
                match r {
                    Ok(q) => q,
                    Err(_) => return true,
                }
            } else {
                pt
            };
            let t = &self.ast.types;
            if !t.same_unqualified(t.canonical(pt), at) {
                return true;
            }
        }
        false
    }

    /// Whether function template `a` is more specialized than `b` in the
    /// context of a call with `nargs` arguments ([temp.func.order]/3-5,
    /// [temp.deduct.partial]): `a` is at least as specialized as `b` and
    /// not the reverse. The reference-binding tie-breaker
    /// ([temp.deduct.partial]/9) is not applied.
    pub fn more_specialized(&mut self, a: DeclId, b: DeclId, nargs: usize) -> bool {
        let side = |n| Side::Call { nargs: n, object: ObjectParam::None, reverse: false };
        self.more_specialized_in(a, side(nargs), b, side(nargs))
    }

    /// [`Self::more_specialized`] for two conversion function templates
    /// ([temp.deduct.partial]/3.2: their return types are compared).
    pub fn more_specialized_conversion(&mut self, a: DeclId, b: DeclId) -> bool {
        let side = Side::Conversion { object: None };
        self.more_specialized_in(a, side, b, side)
    }

    /// [`Self::more_specialized_conversion`] for an implicit object
    /// conversion function template against an explicit object one, with
    /// the object parameter each gets ([`ObjectParam::Ref`] for the
    /// implicit object one, [`ObjectParam::None`] for the other): their
    /// return types are compared, and /6.2.2 compares the object
    /// parameters too.
    pub(crate) fn more_specialized_conversion_objects(
        &mut self,
        a: DeclId,
        oa: ObjectParam,
        b: DeclId,
        ob: ObjectParam,
    ) -> bool {
        let side = |o| Side::Conversion { object: Some(o) };
        self.more_specialized_in(a, side(oa), b, side(ob))
    }

    /// [`Self::more_specialized`] for two member call candidates of which
    /// at least one has an explicit object parameter, or two operator
    /// candidates: each with its object parameter `o*` (inserted or
    /// skipped), its count of compared declared parameters `n*` (after a
    /// skipped one), and the parameters of `b` reversed when exactly one
    /// candidate is a reversed rewritten candidate (`reversed`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn more_specialized_objects(
        &mut self,
        a: DeclId,
        oa: ObjectParam,
        na: usize,
        b: DeclId,
        ob: ObjectParam,
        nb: usize,
        reversed: bool,
    ) -> bool {
        let sa = Side::Call { nargs: na, object: oa, reverse: false };
        let sb = Side::Call { nargs: nb, object: ob, reverse: reversed };
        self.more_specialized_in(a, sa, b, sb)
    }

    /// [`Self::more_specialized`] for two operator candidates, each
    /// with its own count of explicit call arguments (the object operand
    /// of a member is not one): [temp.func.order]/3 inserts an object
    /// parameter for a member compared with a non-member, and reverses
    /// the parameters of `b` when exactly one candidate is a reversed
    /// rewritten candidate (`reversed`, clang `getMoreSpecializedTemplate`).
    pub fn more_specialized_operator(
        &mut self,
        a: DeclId,
        nargs_a: usize,
        b: DeclId,
        nargs_b: usize,
        reversed: bool,
    ) -> bool {
        let member = |s: &Self, t: DeclId| {
            s.templated_function(t)
                .is_some_and(|f| s.kind_of(f) == DeclKind::CXXMethod && !s.has_explicit_object(f))
        };
        let (ma, mb) = (member(self, a), member(self, b));
        let class = |x: bool| if x { ObjectParam::Class } else { ObjectParam::None };
        let (oa, ob) = (class(ma && !mb), class(mb && !ma));
        self.more_specialized_objects(a, oa, nargs_a, b, ob, nargs_b, reversed)
    }

    fn more_specialized_in(&mut self, a: DeclId, sa: Side, b: DeclId, sb: Side) -> bool {
        let (a, b) = (self.ast.first(a), self.ast.first(b));
        if a == b {
            return false;
        }
        let (Some(pa), Some(pb)) = (self.ordering_types(a, sa), self.ordering_types(b, sb)) else {
            return false;
        };
        if !self.fn_at_least_as_specialized(a, &pa, b, &pb) {
            return false;
        }
        if !self.fn_at_least_as_specialized(b, &pb, a, &pa) {
            return true;
        }
        // [temp.deduct.partial]/9-10: deduction succeeded both ways; a
        // reference parameter is more specialized when it is an lvalue
        // reference against an rvalue one, or else more cv-qualified.
        let (mut a_wins, mut b_wins) = (false, false);
        for (x, y) in pa.iter().zip(&pb) {
            if let (Some((xl, xq)), Some((yl, yq))) = (x.refq, y.refq) {
                if xl != yl {
                    *(if xl { &mut a_wins } else { &mut b_wins }) = true;
                } else if xq != yq && xq.contains(yq) {
                    a_wins = true;
                } else if xq != yq && yq.contains(xq) {
                    b_wins = true;
                }
            }
        }
        if a_wins != b_wins {
            return a_wins;
        }
        // [temp.deduct.partial]/11 (CWG1395): equally specialized, a
        // template without a trailing function parameter pack beats one
        // whose trailing pack has no corresponding parameter (clang
        // `getMoreSpecializedTemplate` compares the parameter counts).
        if matches!(sa, Side::Call { .. }) && matches!(sb, Side::Call { .. }) {
            let shape = |s: &Self, t: DeclId| {
                let f = s.templated_function(t)?;
                let ps = s.proto_param_types(f).0;
                let variadic =
                    ps.last().is_some_and(|&q| crate::templ::pack::type_pattern(s, q).is_some());
                Some((ps.len(), variadic))
            };
            if let (Some((na, va)), Some((nb, vb))) = (shape(self, a), shape(self, b))
                && va != vb
            {
                if va && na > nb {
                    return false;
                }
                if vb && nb > na {
                    return true;
                }
            }
        }
        // [temp.func.order]/6: equally specialized, the more constrained,
        // provided /6.1-6.2.2 make the constraints comparable.
        self.constraints_comparable(a, sa, b, sb) && self.template_more_constrained(a, b)
    }

    /// [temp.func.order]/6.1-6.2.2 (clang `getMoreSpecializedTemplate`):
    /// constraints decide between equally specialized `a` and `b` only
    /// when their template-parameter-lists and function parameter lists
    /// have the same length, the corresponding template parameters are
    /// equivalent ignoring constraints ([temp.over.link]/6), the
    /// positionally corresponding function parameters have the same type
    /// ignoring top-level cv ([dcl.fct]/5), and, for conversion
    /// functions, the conversion types are the same.
    ///
    /// The parameters are compared in declaration order even when one
    /// side is a reversed rewritten candidate: clang ("Match GCC on not
    /// implementing [temp.func.order]p6.2.1") and GCC do not apply
    /// /6.2.1, so `template<class D> bool operator<(const sys_time<D>&,
    /// const leap_second&)` and a constrained `operator<=>(const
    /// leap_second&, const sys_time<D>&)` used reversed are not
    /// comparable by constraints and the non-rewritten `operator<` wins
    /// by [over.match.best.general]/2.8 (WP-1111).
    fn constraints_comparable(&mut self, a: DeclId, sa: Side, b: DeclId, sb: Side) -> bool {
        let unreversed = |s: Side| match s {
            Side::Call { nargs, object, .. } => Side::Call { nargs, object, reverse: false },
            c @ Side::Conversion { .. } => c,
        };
        let (sa, sb) = (unreversed(sa), unreversed(sb));
        let heads = |s: &Self, t: DeclId| {
            let i = s.ast.template_info(t)?;
            let l = *s.ast.templates.param_list(i.params);
            Some(s.ast.lists.iter::<DeclId>(l.params).collect::<Vec<DeclId>>())
        };
        let (Some(ha), Some(hb)) = (heads(self, a), heads(self, b)) else { return false };
        if ha.len() != hb.len()
            || !ha.iter().zip(&hb).all(|(&x, &y)| self.template_params_equivalent(x, y))
        {
            return false;
        }
        let (Some(pa), Some(pb)) =
            (self.declared_param_types(a, sa), self.declared_param_types(b, sb))
        else {
            return false;
        };
        pa.len() == pb.len()
            && pa.iter().zip(&pb).all(|(&x, &y)| self.ast.types.same_unqualified(x, y))
    }

    /// The function parameter types of `ft` compared by
    /// [`Self::constraints_comparable`]: all declared parameters, after
    /// an inserted object parameter and reversed as `side` says
    /// ([temp.func.order]/3; that caller never reverses), or the
    /// conversion type.
    fn declared_param_types(&mut self, ft: DeclId, side: Side) -> Option<Vec<QualType>> {
        let f = self.templated_function(ft)?;
        match side {
            Side::Call { object, reverse, .. } => {
                let mut v = self.proto_param_types(f).0;
                if let Some(o) = self.declared_object_param(f, object) {
                    v.insert(0, o);
                }
                if reverse {
                    v.reverse();
                }
                Some(v)
            }
            Side::Conversion { object: None } => Some(vec![self.conversion_result_type(f)]),
            Side::Conversion { object: Some(object) } => {
                let mut v = self.proto_param_types(f).0;
                if let Some(o) = self.declared_object_param(f, object) {
                    v.insert(0, o);
                }
                v.push(self.conversion_result_type(f));
                Some(v)
            }
        }
    }

    /// The parameter type [`Self::declared_param_types`] inserts for
    /// member `f`'s object parameter: the class type, or X(M), a
    /// reference to the class with `f`'s cv-qualifiers
    /// ([temp.func.order]/3).
    fn declared_object_param(&mut self, f: DeclId, object: ObjectParam) -> Option<QualType> {
        let class = |s: &Self| s.ast.decls.get(f).ctx().map(|c| s.class_type(c));
        match object {
            ObjectParam::None | ObjectParam::Skip => None,
            ObjectParam::Class | ObjectParam::StaticClass => class(self),
            ObjectParam::Ref(rvalue) => {
                let cv = self.method_object_quals(f).0;
                let c = class(self)?;
                let t = &mut self.ast.types;
                let q = t.qualify(c, cv);
                Some(if rvalue { t.rvalue_ref_to(q) } else { t.lvalue_ref_to(q) })
            }
        }
    }

    /// [temp.over.link]/6 equivalence of template parameters `x` and `y`
    /// ignoring type-constraints (clang `TPL_TemplateParamsEquivalent`):
    /// same kind and packness, same non-type parameter type, and
    /// equivalent template template parameter heads.
    fn template_params_equivalent(&self, x: DeclId, y: DeclId) -> bool {
        let (kx, ky) = (self.kind_of(x), self.kind_of(y));
        if kx != ky || self.ttp_kind(x) != self.ttp_kind(y) {
            return false;
        }
        let (ix, iy) = (self.ast.template_parm(x).copied(), self.ast.template_parm(y).copied());
        let (Some(ix), Some(iy)) = (ix, iy) else { return ix.is_none() && iy.is_none() };
        if ix.pack != iy.pack {
            return false;
        }
        match kx {
            DeclKind::NonTypeTemplateParm => {
                match (self.ast.decls.get(x).ty(), self.ast.decls.get(y).ty()) {
                    (Some(tx), Some(ty)) => self.same_type_ignoring_constraint(tx, ty),
                    _ => false,
                }
            }
            DeclKind::TemplateTemplateParm => match (ix.params, iy.params) {
                (Some(a), Some(b)) => {
                    let (la, lb) =
                        (*self.ast.templates.param_list(a), *self.ast.templates.param_list(b));
                    let pa: Vec<DeclId> = self.ast.lists.iter::<DeclId>(la.params).collect();
                    let pb: Vec<DeclId> = self.ast.lists.iter::<DeclId>(lb.params).collect();
                    pa.len() == pb.len()
                        && pa.iter().zip(&pb).all(|(&p, &q)| self.template_params_equivalent(p, q))
                }
                (a, b) => a.is_none() && b.is_none(),
            },
            _ => true,
        }
    }

    /// Whether non-type template parameter types `x` and `y` are the same
    /// ignoring the type-constraint of a top-level placeholder
    /// ([temp.over.link]/6.2, clang `getUnconstrainedType`): `Int auto`
    /// and `SmallInt auto` are both `auto`.
    fn same_type_ignoring_constraint(&self, x: QualType, y: QualType) -> bool {
        let t = &self.ast.types;
        let (cx, cy) = (t.canonical(x), t.canonical(y));
        match (t.view(cx.ty()), t.view(cy.ty())) {
            (
                TypeView::Auto { keyword: kx, deduced: None, pack: px, .. },
                TypeView::Auto { keyword: ky, deduced: None, pack: py, .. },
            ) => kx == ky && px == py && cx.quals_bits() == cy.quals_bits(),
            _ => t.same_type(x, y),
        }
    }

    /// The parameter types of function template `ft`'s templated
    /// function that partial ordering compares (`side`), adjusted
    /// ([temp.deduct.partial]/5-7): references and top-level cv dropped.
    fn ordering_types(&mut self, ft: DeclId, side: Side) -> Option<Vec<OrderingType>> {
        let f = self.templated_function(ft)?;
        let mut x_m = None;
        let ptys = match side {
            Side::Call { nargs, object, .. } => {
                let mut v = self.proto_param_types(f).0;
                if object == ObjectParam::Skip && !v.is_empty() {
                    v.remove(0);
                }
                v.truncate(nargs);
                match object {
                    // The class of the member stands for its object
                    // parameter (cv and reference are dropped below).
                    ObjectParam::Class => {
                        let c = self.ast.decls.get(f).ctx()?;
                        v.insert(0, self.class_type(c));
                    }
                    // X(M): the class, a reference for /9, with no
                    // reference type built.
                    ObjectParam::Ref(rvalue) => {
                        let c = self.ast.decls.get(f).ctx()?;
                        let cv = self.method_object_quals(f).0;
                        let class = self.class_type(c);
                        let ty = self.ast.types.canonical(class);
                        x_m = Some(OrderingType { ty, pack: false, refq: Some((!rvalue, cv)) });
                    }
                    ObjectParam::None | ObjectParam::Skip | ObjectParam::StaticClass => {}
                }
                v
            }
            Side::Conversion { .. } => vec![self.conversion_result_type(f)],
        };
        let t = &mut self.ast.types;
        let mut v: Vec<OrderingType> = x_m
            .into_iter()
            .chain(ptys.into_iter().map(|p| {
                let p = t.canonical(p);
                // A function parameter pack is compared through its
                // pattern ([temp.deduct.partial]/8).
                let (p, pack) = match t.view(p.ty()) {
                    TypeView::PackExpansion { pattern, .. } => (t.canonical(pattern), true),
                    _ => (p, false),
                };
                let (p, refq) = match t.canonical_view(p) {
                    TypeView::LValueRef(x) => (t.canonical(x), Some((true, t.effective_quals(x)))),
                    TypeView::RValueRef(x) => (t.canonical(x), Some((false, t.effective_quals(x)))),
                    _ => (p, None),
                };
                let u = t.unqualified(p);
                OrderingType { ty: t.canonical(u), pack, refq }
            }))
            .collect();
        if matches!(side, Side::Call { reverse: true, .. }) {
            v.reverse();
        }
        Some(v)
    }

    /// Whether template `a` with ordering types `pa` is at least as
    /// specialized as function template `b` with ordering types `pb`:
    /// `b`'s parameters deduce from `pa`, whose template parameters
    /// stand for unique synthesized types ([temp.func.order]/3-4,
    /// [temp.deduct.partial]/2-10).
    ///
    /// With function parameter packs ([temp.deduct.partial]/8,
    /// [temp.deduct.type]/10, clang's list deduction with
    /// `PartialOrdering`): a trailing pack of `b` deduces from each
    /// remaining type of `pa`; a pack of `pa` matched by a parameter of
    /// `b` that is not a pack fails; a pack of `b` that is not trailing
    /// is a non-deduced context; a trailing pack of `pa` left over
    /// matches nothing and succeeds. A type of `pa` that the trailing pack
    /// of `b` does not match may take no part ([`Self::pair_not_used`]), if
    /// neither template has more than one function parameter pack.
    fn fn_at_least_as_specialized(
        &mut self,
        a: DeclId,
        pa: &[OrderingType],
        b: DeclId,
        pb: &[OrderingType],
    ) -> bool {
        let depth = self.template_param_depth(b);
        let n = self.template_params(b).len();
        self.push_sfinae_state();
        let mut d = DeducedArgs::new(depth, n);
        // [temp.deduct.type]/9: a pack expansion in `pa` (`L<I...>`, of
        // the other template's own pack) is deduced as a whole by one in
        // `pb`, as for class template partial specializations; the two
        // packs need not share an index.
        d.expansions = true;
        d.ordering = true;
        // [temp.deduct.type]/20: `template<int E> f(V<E>)` does not deduce
        // from a synthesized `auto E` (its unique type is not `int`).
        d.nttp_types = true;
        d.params =
            self.ast.template_info(b).map(|i| self.ast.templates.param_list(i.params).params);
        // With several packs in a row, the types left for the trailing one
        // include those of another pack.
        let one_pack = [pa, pb].iter().all(|x| x.iter().filter(|x| x.pack).count() <= 1);
        let mut ok = true;
        let mut ai = 0;
        for (pi, p) in pb.iter().enumerate() {
            if !p.pack {
                let Some(x) = pa.get(ai) else {
                    ok = false;
                    break;
                };
                if x.pack || self.deduce(p.ty, x.ty, TdfFlags::NONE, &mut d) != Tdk::Success {
                    ok = false;
                    break;
                }
                ai += 1;
                continue;
            }
            if pi + 1 != pb.len() {
                continue;
            }
            let rest: Vec<OrderingType> = pa[ai.min(pa.len())..].to_vec();
            ai = pa.len();
            let r =
                self.deduce_pack_elements_from(None, None, rest.len(), &mut d, |s, k, d| {
                    match s.deduce(p.ty, rest[k].ty, TdfFlags::NONE, d) {
                        Tdk::Success => Tdk::Success,
                        _ if one_pack && s.pair_not_used(a, rest[k], b, p.ty) => Tdk::Success,
                        r => r,
                    }
                });
            if r != Tdk::Success {
                ok = false;
                break;
            }
        }
        if ok && ai < pa.len() && !(ai + 1 == pa.len() && pa[ai].pack) {
            ok = false;
        }
        // A pack named only by an expansion that matched nothing has the
        // empty deduction ([temp.deduct.type]/9): `J` of
        // `f(L<int, J...>)` from `f(L<int>)` (mp11 `mp_for_each_impl`).
        let params = self.template_params(b);
        for &i in &d.empty_expanded {
            let at = usize::from(i);
            let pack =
                params.get(at).and_then(|&p| self.ast.template_parm(p)).is_some_and(|x| x.pack);
            if pack && matches!(d.args.get(at).map(TemplateArg::view), Some(ArgView::Null)) {
                d.args[at] = TemplateArg::pack(self.ast.types.arg_list(&[]));
            }
        }
        if d.nttp_mismatch.is_some() || d.nttp_narrowed.is_some() {
            ok = false;
        }
        if ok && d.first_undeduced().is_some() && !self.undeduced_params_unused(b, &d, pb) {
            ok = false;
        }
        if ok && !d.deferred_dep_noexcept.is_empty() {
            ok = self.ordering_dep_noexcept_match(b, &d);
        }
        let failed = self.pop_sfinae_state().errors > 0;
        ok && !failed
    }

    /// For type `x` of template `a` that does not match the pattern `p` of
    /// the trailing function parameter pack of `b`: whether the two take no
    /// part in the ordering. No text says so since CWG2235 took the sentence
    /// out of [temp.deduct.partial]/4, but GCC still orders this way, and
    /// clang does if only cv-qualifiers differ. They take none when
    /// neither names a template parameter in a deduced context and `p`
    /// does not match `x` either (`const typename Box<P>::type *...` and
    /// `typename Box<T>::type *`). A type of `a` that is no pack never
    /// matches a pack of `b` ([temp.deduct.type]/10).
    fn pair_not_used(&mut self, a: DeclId, x: OrderingType, b: DeclId, p: QualType) -> bool {
        let nothing = |s: &mut Self, t: DeclId, q: QualType, pack: bool| {
            let d = DeducedArgs::new(s.template_param_depth(t), s.template_params(t).len());
            !s.has_deducible_params(q, &d, pack) && !s.has_deducible_pack_expansion(q, &d)
        };
        if !nothing(self, b, p, true) || !nothing(self, a, x.ty, x.pack) {
            return false;
        }
        let mut d = DeducedArgs::new(self.template_param_depth(a), self.template_params(a).len());
        d.ordering = true;
        d.pack_cur = Some(Vec::new());
        !x.pack || self.deduce(x.ty, p, TdfFlags::NONE, &mut d) != Tdk::Success
    }

    /// Under `-fclang-compat=22`, verifies non-deduced dependent
    /// `noexcept(expr)` specifications recorded during partial ordering once
    /// all template parameters of `b` are deduced: substitutes `d.args` into
    /// each `expr` and compares the resulting canonical exception
    /// specification against `A`'s.
    fn ordering_dep_noexcept_match(&mut self, b: DeclId, d: &DeducedArgs) -> bool {
        let deduced = self.ast.types.arg_list(&d.args);
        let mut args = Self::outer_levels(b, d.depth);
        args.push(deduced, b, LevelMode::Substitute);
        let loc = self.ast.decls.get(b).loc();
        self.key_scope_suspend();
        let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
        let matched = self.in_template_context(b, |s| {
            for &(pr, aexc) in &d.deferred_dep_noexcept {
                let Some(e) = s.ast.types.profile_expr(pr) else {
                    return false;
                };
                let Ok(se) = Substituter::new(s, &args).constant_operand(e) else {
                    return false;
                };
                let pexc = s.act_on_noexcept_spec(se, loc, loc);
                if s.ast.types.canonical_exc(pexc) != s.ast.types.canonical_exc(aexc) {
                    return false;
                }
            }
            true
        });
        self.ast.templates.dependent_depth = saved;
        self.key_scope_resume();
        matched
    }
}

impl Sema<'_, '_> {
    /// [temp.deduct.partial]/12: a template parameter of `b` left without
    /// a value fails the deduction when the types `pb` compared name it,
    /// a non-deduced context included, whatever its kind (type, non-type,
    /// template, or a pack): clang `isAtLeastAsSpecializedAs` with
    /// `MarkUsedTemplateParameters(OnlyDeduced = false)` over the compared
    /// parameter types. A parameter named only outside them (the return
    /// type of a call ordering) may stay without a value (WP-726, WP-779).
    fn undeduced_params_unused(&mut self, b: DeclId, d: &DeducedArgs, pb: &[OrderingType]) -> bool {
        let n = self.template_params(b).len();
        let mut used = vec![false; n];
        let depth = u32::from(d.depth);
        for x in pb {
            self.mark_used_type(x.ty, depth, &mut used, 0);
        }
        used.iter()
            .enumerate()
            .all(|(i, &u)| !u || d.args.get(i).is_some_and(|a| !matches!(a.view(), ArgView::Null)))
    }

    /// Marks in `used` the template parameters of depth `depth` canonical
    /// type `q` names anywhere (clang `MarkUsedTemplateParameters` without
    /// `OnlyDeduced`): sugar is looked through, so an alias template that
    /// drops its parameter names nothing, and a non-dependent `decltype`
    /// is its type.
    pub(crate) fn mark_used_type(&self, q: QualType, depth: u32, used: &mut [bool], lvl: u32) {
        let t = &self.ast.types;
        if lvl > 256
            || !t.is_dependent(q) && !t.flags(q.ty()).intersects(TypeFlags::INSTANTIATION_DEPENDENT)
        {
            return;
        }
        let lvl = lvl + 1;
        let expr_op = |o: ExprOperand| match o {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => t.profile_expr(p),
        };
        match t.canonical_view(q) {
            TypeView::CanonTemplateTypeParm { depth: dd, index, .. } => {
                Self::mark_at(used, depth, dd, index);
            }
            TypeView::TemplateTypeParm(p) => self.mark_parm(p, depth, used),
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::Vector { elem: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. }
            | TypeView::UnaryTransform { base: x, .. }
            | TypeView::ConstantArray(kiln_ast::types::ConstArray { elem: x, .. }) => {
                self.mark_used_type(x, depth, used, lvl);
            }
            TypeView::QualifiedArray { base, .. } => {
                self.mark_used_type(QualType::unqual(base), depth, used, lvl);
            }
            TypeView::VariableArray { elem, size } => {
                self.mark_used_type(elem, depth, used, lvl);
                self.mark_used_expr(size, depth, used, lvl);
            }
            // A substituted pack index is sugar for its element
            // (WP-3582).
            TypeView::PackIndexing { selected: Some(s), .. } => {
                self.mark_used_type(s, depth, used, lvl);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size }
            | TypeView::PackIndexing { pattern: elem, index: size, .. } => {
                self.mark_used_type(elem, depth, used, lvl);
                if let Some(e) = expr_op(size) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            TypeView::DependentBitInt { width, .. } => {
                if let Some(e) = expr_op(width) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            TypeView::DependentDecltype(width) => {
                if let Some(e) = t.profile_expr(width) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            TypeView::Decltype { expr, .. } => self.mark_used_expr(expr, depth, used, lvl),
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.mark_used_expr(e, depth, used, lvl),
                TypeOfOperand::Type(x) => self.mark_used_type(x, depth, used, lvl),
                TypeOfOperand::Profile(p) => {
                    if let Some(e) = t.profile_expr(p) {
                        self.mark_used_expr(e, depth, used, lvl);
                    }
                }
            },
            TypeView::Splice { operand, .. } => {
                if let Some(e) = expr_op(operand) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            TypeView::MemberPointer { pointee, class } => {
                self.mark_used_type(QualType::unqual(class), depth, used, lvl);
                self.mark_used_type(pointee, depth, used, lvl);
            }
            TypeView::Function(p) => self.mark_used_fn_type(&p, depth, used, lvl),
            TypeView::InjectedClassName { injected, .. } => {
                self.mark_used_type(injected, depth, used, lvl);
            }
            TypeView::DependentName { nns, .. } => self.mark_used_nns(nns, depth, used, lvl),
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.mark_used_nns(nns, depth, used, lvl);
                self.mark_used_args(args, depth, used, lvl);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.mark_used_name(name, depth, used, lvl);
                self.mark_used_args(args, depth, used, lvl);
            }
            _ => {}
        }
    }

    /// [`Self::mark_used_type`] for a function prototype, including its
    /// exception specification ([temp.deduct.partial]/12, clang
    /// `MarkUsedTemplateParameters` on `FunctionProtoType`): template
    /// parameters named in `noexcept(...)` or a dynamic exception
    /// specification cannot remain undeduced during partial ordering.
    fn mark_used_fn_type(
        &self,
        p: &kiln_ast::types::FuncProto,
        depth: u32,
        used: &mut [bool],
        lvl: u32,
    ) {
        let t = &self.ast.types;
        self.mark_used_type(p.ret(), depth, used, lvl);
        for &x in t.params(p) {
            self.mark_used_type(x, depth, used, lvl);
        }
        match t.exc_spec(p) {
            ExcSpec::DependentNoexcept(pr)
            | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(pr), .. } => {
                if let Some(e) = t.profile_expr(pr) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            ExcSpec::NoexceptExpr { expr, .. } => self.mark_used_expr(expr, depth, used, lvl),
            ExcSpec::Dynamic(l) => {
                for &x in t.type_list_types(l) {
                    self.mark_used_type(x, depth, used, lvl);
                }
            }
            _ => {}
        }
    }

    fn mark_at(used: &mut [bool], depth: u32, at: u32, index: u32) {
        if at == depth
            && let Some(u) = used.get_mut(index as usize)
        {
            *u = true;
        }
    }

    fn mark_parm(&self, p: DeclId, depth: u32, used: &mut [bool]) {
        if let Some(i) = self.ast.template_parm(p) {
            Self::mark_at(used, depth, u32::from(i.depth), u32::from(i.index));
        }
    }

    fn mark_used_args(&self, args: ArgListId, depth: u32, used: &mut [bool], lvl: u32) {
        for &a in self.ast.types.args(args) {
            self.mark_used_arg(a, depth, used, lvl);
        }
    }

    pub(crate) fn mark_used_arg(&self, a: TemplateArg, depth: u32, used: &mut [bool], lvl: u32) {
        match a.view() {
            ArgView::Type(x) => self.mark_used_type(x, depth, used, lvl),
            ArgView::Expr { expr, .. } => self.mark_used_expr(expr, depth, used, lvl),
            ArgView::Profile(p) => {
                if let Some(e) = self.ast.types.profile_expr(p) {
                    self.mark_used_expr(e, depth, used, lvl);
                }
            }
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.mark_used_name(n, depth, used, lvl);
            }
            ArgView::Pack(l) => self.mark_used_args(l, depth, used, lvl),
            _ => {}
        }
    }

    fn mark_used_name(&self, n: TemplateNameId, depth: u32, used: &mut [bool], lvl: u32) {
        match self.ast.types.template_name_view(n) {
            TemplateName::TemplateTemplateParm { depth: dd, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth: dd, index, .. } => {
                Self::mark_at(used, depth, dd, index);
            }
            TemplateName::Qualified { nns, underlying, .. } => {
                self.mark_used_nns(nns, depth, used, lvl + 1);
                self.mark_used_name(underlying, depth, used, lvl + 1);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.mark_used_nns(nns, depth, used, lvl + 1);
            }
            _ => {}
        }
    }

    pub(crate) fn mark_used_nns(
        &self,
        n: kiln_ast::NnsId,
        depth: u32,
        used: &mut [bool],
        lvl: u32,
    ) {
        let t = &self.ast.types;
        if lvl > 256 || !t.nns_flags(n).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return;
        }
        let (prefix, ty) = match t.nns_view(n) {
            Nns::Type { prefix, ty, .. } => (prefix, Some(ty)),
            Nns::Identifier { prefix, .. } => (prefix, None),
            _ => (None, None),
        };
        if let Some(p) = prefix {
            self.mark_used_nns(p, depth, used, lvl + 1);
        }
        if let Some(ty) = ty {
            self.mark_used_type(ty, depth, used, lvl + 1);
        }
    }

    /// [`Self::mark_used_type`] for an expression: a non-type or template
    /// template parameter it names, and every type it holds.
    pub(crate) fn mark_used_expr(&self, e: ExprId, depth: u32, used: &mut [bool], lvl: u32) {
        let n = self.ast.exprs.get(e);
        if lvl > 256 || !n.deps().intersects(ExprDeps::TYPE_VALUE_INST) {
            return;
        }
        let lvl = lvl + 1;
        match n.kind() {
            ExprKind::DeclRefExpr => self.mark_parm(self.ast.exprs.decl(e), depth, used),
            ExprKind::SizeOfPackExpr => {
                if let Some(d) = DeclId::from_raw(n.a()) {
                    self.mark_parm(d, depth, used);
                }
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(d) = DeclId::from_raw(n.a()) {
                    self.mark_parm(d, depth, used);
                }
                if let Some(l) = ArgListId::from_raw(n.b()) {
                    self.mark_used_args(l, depth, used, lvl);
                }
            }
            ExprKind::UnresolvedLookupExpr | ExprKind::DependentScopeDeclRefExpr => {
                if n.kind() == ExprKind::DependentScopeDeclRefExpr {
                    if let Some(q) = kiln_ast::NnsId::from_raw(n.a()) {
                        self.mark_used_nns(q, depth, used, lvl);
                    }
                } else if let Some(d) = self.var_ttp_ref(e) {
                    self.mark_parm(d, depth, used);
                }
                if let Some(&l) = self.ast.templates.expr_targs.get(e) {
                    self.mark_used_args(l, depth, used, lvl);
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = self.ast.exprs.trait_type_arg(e) {
                    self.mark_used_type(t, depth, used, lvl);
                }
            }
            k if k.is_cast() => {
                if let Some(t) = self.ast.exprs.cast_written_type(e) {
                    self.mark_used_type(t, depth, used, lvl);
                }
            }
            ExprKind::RequiresExpr => {
                let Some(rq) = self.ast.requires_of(e) else { return };
                for p in self.ast.lists.iter::<DeclId>(rq.params) {
                    if let Some(t) = self.ast.decls.get(p).ty() {
                        self.mark_used_type(t, depth, used, lvl);
                    }
                }
                for r in self.ast.templates.requirements(rq) {
                    match *r {
                        Requirement::Simple(x)
                        | Requirement::Nested(x)
                        | Requirement::Compound { expr: x, .. } => {
                            self.mark_used_expr(x, depth, used, lvl);
                        }
                        Requirement::Type(t, _) => self.mark_used_type(t, depth, used, lvl),
                    }
                }
                return;
            }
            _ => {}
        }
        if let Some(t) = self.ast.exprs.conv_written_type(e) {
            self.mark_used_type(t, depth, used, lvl);
        }
        for k in self.ast.exprs.children(e, &self.ast.lists) {
            self.mark_used_expr(k, depth, used, lvl);
        }
        // A type the node keeps as its own (`T()`, `T{}`).
        self.mark_used_type(n.ty(), depth, used, lvl);
    }
}

/// One parameter type compared by partial ordering of function
/// templates: adjusted per [temp.deduct.partial]/5-7, and for a function
/// parameter pack, its pattern.
#[derive(Clone, Copy, Debug)]
struct OrderingType {
    ty: QualType,
    pack: bool,
    /// A reference parameter: lvalue reference, and the referred-to
    /// type's cv-qualifiers ([temp.deduct.partial]/9).
    refq: Option<(bool, Quals)>,
}

/// One side of a partial ordering of function templates
/// ([temp.deduct.partial]/3).
#[derive(Clone, Copy, Debug)]
enum Side {
    /// A call: the first `nargs` parameter types (after a skipped
    /// explicit object parameter), after an inserted object parameter
    /// (`object`), reversed for a reversed rewritten candidate
    /// (`reverse`).
    Call { nargs: usize, object: ObjectParam, reverse: bool },
    /// A conversion: the conversion type; with `Some(object)` (an
    /// implicit object conversion function template against an explicit
    /// object one), [temp.func.order]/6.2.2 also compares the object
    /// parameters.
    Conversion { object: Option<ObjectParam> },
}

/// What partial ordering does with the object parameter of a member
/// function template compared with a template of another kind
/// ([temp.func.order]/3, CWG2834; spec/sema-templates.md §6.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ObjectParam {
    /// Nothing: the declared parameters as they are (an explicit object
    /// parameter included).
    None,
    /// An implicit object member against a non-member operator: the
    /// class type stands for its object parameter.
    Class,
    /// An implicit object member against an explicit object one: the
    /// inserted parameter X(M), a reference to the class with the
    /// member's cv-qualifiers, an rvalue reference (`true`) for a `&&`
    /// member or for one without a ref-qualifier against an rvalue
    /// reference explicit object parameter.
    Ref(bool),
    /// An explicit object member against a static one: its object
    /// parameter is not compared by deduction; /6.2.2 counts it.
    Skip,
    /// A static member against an explicit object one: no parameter is
    /// inserted for deduction; /6.2.2 compares the class type with the
    /// other's object parameter.
    StaticClass,
}
