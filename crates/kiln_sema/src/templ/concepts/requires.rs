//! Requires-expressions (spec/sema-templates.md §8.5, [expr.prim.req]):
//! the requirements are substituted in order, each in a SFINAE context,
//! and checking stops at the first that fails
//! ([expr.prim.req.general]/5). The result is a non-dependent
//! `RequiresExpr` whose satisfaction (and the notes explaining a
//! failure) is recorded.

use kiln_ast::decl::ParamData;
use kiln_ast::expr::{BinaryOp, ExprDeps, ExprKind, ValueCategory};
use kiln_ast::ids::{ArgListId, RawId};
use kiln_ast::templates::{Requirement, RequiresData};
use kiln_ast::types::{ArgView, TemplateArg, TypeFlags};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_oven::{EvalContext, EvalFailure, EvalKind};
use kiln_source::Loc;

use super::DeferredRequires;
use super::{SatRecord, Satisfaction};
use crate::Sema;
use crate::overload::address::PendingUsesGuard;
use crate::templ::args::{ArgLookup, LevelMode};
use crate::templ::pack::{Expansion, PackName, PackState};
use crate::templ::pack_empty::{PackCollector, PackHit};
use crate::templ::stack::FrameKind;
use crate::templ::subst::{DeclOrPack, SubstFail, SubstResult, Substituter};

/// How many of the parameters a requirement names a substitution keeps
/// ([`Substituter::kept_names`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    None,
    Some,
    All,
}

/// A substituted operand of a nested requirement's constraint
/// (`Substituter::nested_constraint`).
#[derive(Clone, Copy)]
struct Spine {
    x: ExprId,
    /// The part of `x` its value depends on: the operands before it are
    /// evaluated already.
    decider: ExprId,
    /// The value of `x`, if evaluated.
    truth: Option<bool>,
}

impl Spine {
    fn new(x: ExprId) -> Self {
        Self { x, decider: x, truth: None }
    }
}

impl Substituter<'_, '_, '_> {
    /// Runs `f` in a SFINAE context (§5.7): `None` when the frame could
    /// not be pushed, else `f`'s result and the first error captured.
    fn sfinae<R>(
        &mut self,
        entity: DeclId,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        self.sfinae_as(FrameKind::ConstraintSubstitution, entity, loc, f)
    }

    /// [`Self::sfinae`] under a frame of `kind`.
    fn sfinae_as<R>(
        &mut self,
        kind: FrameKind,
        entity: DeclId,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<(R, Result<(), Option<Diag>>)> {
        if !self.sema.push_inst_frame(kind, entity, entity, loc) {
            return None;
        }
        if let Some(fr) = self.sema.inst.stack.frames.last_mut() {
            fr.sfinae = Some(true);
        }
        self.sema.push_sfinae_state();
        let saved_failed_nns = self.failed_nns.take();
        let saved_expr_nns = self.subst_expr_nns.take();
        let r = f(self);
        self.failed_nns = saved_failed_nns;
        self.subst_expr_nns = saved_expr_nns;
        let st = self.sema.pop_sfinae_state();
        self.sema.pop_inst_frame();
        let failed = if st.errors > 0 { Err(st.first) } else { Ok(()) };
        Some((r, failed))
    }

    /// Substitutes the parameters `params` of a requires-expression with
    /// body `body`, recording a failure in `recs`: the new parameters and
    /// whether every one substituted.
    fn requires_params(
        &mut self,
        body: DeclId,
        params: &[DeclId],
        recs: &mut Vec<SatRecord>,
    ) -> (Vec<DeclId>, bool) {
        let mut new_params = Vec::with_capacity(params.len());
        let mut ok = true;
        for &p in params {
            let n = *self.sema.ast.decls.get(p);
            let ty = n.ty().unwrap_or(QualType::ERROR);
            // The function-scope depth stays (`ParamData::scope_depth`).
            let depth =
                self.sema.ast.decls.param(p).map_or(0, |x| x.flags & ParamData::SCOPE_DEPTH_MASK);
            let pack = self
                .sema
                .ast
                .decls
                .param(p)
                .is_some_and(|x| x.flags & ParamData::PACK != 0)
                .then(|| crate::templ::pack::type_pattern(self.sema, ty))
                .flatten();
            if let Some(pat) = pack {
                // A parameter pack ([temp.variadic]/5): one parameter per
                // element, or still a pack when its expansion names a
                // retained level (§7.2, `requires(T... t, U... u)` in a
                // member template with only `T` known).
                let r = self.sfinae(body, n.loc(), |s| {
                    s.with_leading_anchor(n.loc(), |s| {
                        s.expand_type_pattern(pat, n.loc(), None, false, |s| {
                            s.element_ty(pat, n.loc())
                        })
                        .ok()
                    })
                });
                match r {
                    Some((Some(Expansion::Elements(v)), Ok(()))) => {
                        let mut decls = Vec::with_capacity(v.len());
                        for t in v {
                            let idx = u16::try_from(new_params.len()).unwrap_or(u16::MAX);
                            let np =
                                self.sema.builder().param(body, n.name(), n.loc(), t, idx, depth);
                            decls.push(np);
                            new_params.push(np);
                        }
                        let l = self.sema.ast.lists.push(&decls);
                        self.locals.insert(p, DeclOrPack::Pack(l));
                        continue;
                    }
                    Some((Some(Expansion::Unexpanded(x)), Ok(()))) => {
                        let t = self.sema.ast.types.pack_expansion(x, None);
                        let idx = u16::try_from(new_params.len()).unwrap_or(u16::MAX);
                        let np = self.sema.builder().param(
                            body,
                            n.name(),
                            n.loc(),
                            t,
                            idx,
                            ParamData::PACK | depth,
                        );
                        self.locals.insert(p, DeclOrPack::Decl(np));
                        new_params.push(np);
                        continue;
                    }
                    Some((_, st)) => {
                        let first = st.err().flatten();
                        recs.push(invalid_record(
                            self.sema,
                            first.as_ref(),
                            n.loc(),
                            String::new(),
                        ));
                        ok = false;
                        break;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            let r = self.sfinae(body, n.loc(), |s| {
                s.with_leading_anchor(n.loc(), |s| s.ty(ty, n.loc()).ok())
            });
            match r {
                Some((Some(t), Ok(()))) => {
                    let idx = u16::try_from(new_params.len()).unwrap_or(u16::MAX);
                    let np = self.sema.builder().param(body, n.name(), n.loc(), t, idx, depth);
                    self.locals.insert(p, DeclOrPack::Decl(np));
                    new_params.push(np);
                }
                Some((_, st)) => {
                    let first = st.err().flatten();
                    recs.push(invalid_record(self.sema, first.as_ref(), n.loc(), String::new()));
                    ok = false;
                    break;
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        (new_params, ok)
    }

    /// Whether `r` is a nested requirement that names a kept parameter, and
    /// whether it is left as it is without a substitution (`behind`: a
    /// requirement before it was left dependent).
    ///
    /// One that names a known and a kept parameter is not substituted in part:
    /// which of its operands `&&` and `||` skip is known only with the final
    /// arguments (WP-5771). In a function's own signature it is, as clang
    /// does: the mangled name and an explicit specialization show the result.
    /// One that does not substitute there, or that names kept ones alone,
    /// waits only if it does not substitute. In a member alias template of the
    /// class being instantiated it is substituted operand by operand
    /// ([`Self::nested_constraint`]), and waits if a known operand can still
    /// be skipped (WP-6495).
    fn requirement_waits(&mut self, r: Requirement, behind: bool) -> (Kept, bool) {
        let Requirement::Nested(x) = r else { return (Kept::None, false) };
        let names = self.kept_names(x);
        let part = self.in_signature || self.in_member_alias;
        (names, names == Kept::Some && !behind && !part)
    }

    /// Where requirement `r` begins.
    fn requirement_loc(&self, r: Requirement) -> Loc {
        match r {
            Requirement::Simple(x) | Requirement::Nested(x) => self.sema.begin_loc(x),
            Requirement::Compound { expr, .. } => self.sema.begin_loc(expr),
            Requirement::Type(_, loc) => loc,
        }
    }

    /// Checking a function's constraints from the function, the source-location
    /// builtins of the requirements are in `body` ([`Sema::srcloc_ctx`]).
    /// The place before, for [`Self::leave_requirements`].
    fn enter_requires_body(&mut self, body: DeclId) -> Option<(DeclId, Option<DeclId>)> {
        let srcloc = self.sema.srcloc.satisfying;
        if let Some((f, _)) = srcloc
            && f == self.sema.ctx
        {
            self.sema.srcloc.satisfying = Some((f, Some(body)));
        }
        srcloc
    }

    /// Ends the walk of a requires-expression's requirements.
    fn leave_requirements(
        &mut self,
        uses: PendingUsesGuard,
        srcloc: Option<(DeclId, Option<DeclId>)>,
        at: Loc,
        rbrace: Loc,
    ) {
        self.sema.exit_unevaluated();
        self.sema.restore_pending_uses_discarding(uses);
        self.sema.srcloc.satisfying = srcloc;
        self.finish_leading_expr(at, rbrace);
    }

    /// Whether the type of parameter `p` still names a retained level.
    fn has_kept_type(&self, p: DeclId) -> bool {
        let ast = &self.sema.ast;
        let dep = TypeFlags::DEPENDENT_INSTANTIATION;
        ast.decls.get(p).ty().is_some_and(|t| ast.types.qflags(t).intersects(dep))
    }

    /// Whether `e`, with requirements `items`, is what
    /// [`Self::nested_constraint`] left of a requires-expression in a member
    /// alias template and the alias is named with dependent arguments: its
    /// requirements name no parameter any more, but it is not decided before
    /// the alias's arguments are known, so that its name shows them.
    fn is_rest_of_alias(&self, e: ExprId, rq: &RequiresData, items: &[Requirement]) -> bool {
        self.sema.ast.exprs.get(e).deps().contains(ExprDeps::VALUE)
            && !items.is_empty()
            && items.iter().all(|r| matches!(*r, Requirement::Nested(x) if !self.needs_rebuild(x)))
            && !self.sema.requires_access_pending(rq.body)
            && self.sema.levels_dependent(self.args)
    }

    /// Substitutes into requires-expression `e` and evaluates it.
    pub(crate) fn requires_expr(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        if let Some(d) = self.sema.inst.concepts.deferred_requires.get(&e).cloned() {
            return self.deferred_requires_expr(&d, loc);
        }
        let Some(rq) = self.sema.ast.requires_of(e).copied() else { return Err(SubstFail) };
        let items: Vec<Requirement> = self.sema.ast.templates.requirements(&rq).to_vec();
        let rest = self.is_rest_of_alias(e, &rq, &items);
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(rq.params).collect();
        let at = self.sema.ast.exprs.get(e).loc();
        let rbrace = self.sema.ast.exprs.cold.end_loc.get(e).copied().unwrap_or(at);
        let mut recs = Vec::new();
        // The requirements are unevaluated operands
        // ([expr.prim.req.general]/2), as in `act_on_requires_expr_start`.
        let saved_uses = self.sema.take_pending_uses();
        self.sema.enter_unevaluated();
        let srcloc = self.enter_requires_body(rq.body);
        let (new_params, mut ok) = self.requires_params(rq.body, &params, &mut recs);
        // A requirement left dependent (it names a retained level, §7.2)
        // is not checked: the requires-expression stays dependent with
        // the substituted requirements (clang's `TransformRequiresExpr`).
        let mut dependent = false;
        let mut new_reqs = Vec::with_capacity(items.len());
        // Whether a requirement stands behind the place that failed.
        let mut left = !ok && !items.is_empty();
        // Where the failed requirement begins.
        let mut from = None;
        if ok && rest {
            dependent = true;
            new_reqs.extend_from_slice(&items);
        } else if ok {
            let n = items.len();
            for (i, &r) in items.iter().enumerate() {
                let was = dependent;
                let (names, wait) = self.requirement_waits(r, was);
                let kept = names != Kept::None;
                let substituted = (!wait)
                    .then(|| self.requirement(rq.body, r, names, at, &mut recs, &mut dependent));
                if kept
                    && !matches!(substituted, Some(Some(_)))
                    && let Some(packs) = self.reach_packs(e)
                {
                    self.leave_requirements(saved_uses, srcloc, at, rbrace);
                    packs?;
                    // In a function's own signature the copy stands for its
                    // pattern.
                    let args = (!self.in_signature).then(|| self.deferred_args(e));
                    return Ok(self.defer_requires(e, &rq, args, at, rbrace));
                }
                let substituted = substituted.unwrap_or_else(|| {
                    self.requirement(rq.body, r, names, at, &mut recs, &mut dependent)
                });
                if let Some(r) = substituted {
                    new_reqs.push(r);
                } else {
                    ok = false;
                    left = i + 1 < n;
                    from = Some(self.requirement_loc(r));
                    break;
                }
                // The first requirement left dependent decides nothing
                // yet: the ones after it are substituted only once it is
                // known ([expr.prim.req.general]/5), with the final
                // arguments (`typename U::type; typename S<T>::type;` in a
                // generic lambda of `f<int>`: `S<int>` is not formed when
                // `U::type` fails).
                if !was && dependent && i + 1 < n && self.can_defer_requires(e) {
                    self.leave_requirements(saved_uses, srcloc, at, rbrace);
                    return Ok(self.defer_requires(e, &rq, None, at, rbrace));
                }
            }
        }
        // The pattern's requirements that passed an access check only
        // speculatively are checked again here, as substitution failures
        // with no note (clang `TransformRequiresExpr`: the body's
        // `PerformDependentDiagnostics` under a SFINAE trap, then
        // `setSatisfied(false)`; spec/sema-templates.md §4.8). Still
        // speculative (a partial substitution): left dependent.
        let mut pending = false;
        if ok && !dependent && self.sema.requires_access_pending(rq.body) {
            match self.sfinae(rq.body, at, |s| s.sema.replay_requires_access(rq.body)) {
                Some((Some(true), Ok(()))) => {}
                Some((None, Ok(()))) => pending = true,
                _ => ok = false,
            }
        }
        self.leave_requirements(saved_uses, srcloc, at, rbrace);
        if ok && (dependent || pending) {
            let x = self.sema.builder().requires_expr(
                rq.body,
                &new_params,
                &new_reqs,
                QualType::BOOL,
                at,
                rbrace,
            );
            if pending || rest || self.in_member_alias {
                self.sema.ast.exprs.mark_value_dependent(x);
            }
            return Ok(x);
        }
        if !ok {
            // The requirements behind the failed one are left out.
            self.sema.note_skipped_requirements(e, from, left);
        }
        // An unsatisfied requirement settles the value even when a local
        // parameter's type still names a retained level
        // (`requires(T... t, decltype(u)... v)` in a generic lambda): the
        // result keeps no such parameter, which would make it dependent
        // and re-substituted to `true` with no requirement left.
        let kept: &[DeclId] = if !ok && new_params.iter().any(|&p| self.has_kept_type(p)) {
            &[]
        } else {
            &new_params
        };
        let x = self.sema.builder().requires_expr(rq.body, kept, &[], QualType::BOOL, at, rbrace);
        let _ = self.sema.ast.exprs.set_satisfied(x, ok);
        self.sema.stamp_requires_holder(x);
        self.sema.record_requires_answer(ok);
        if !ok {
            let id = self.sema.inst.concepts.push(Satisfaction { ok, records: recs });
            self.sema.inst.concepts.expr_sat.insert(x, id);
        }
        let _ = loc;
        Ok(x)
    }

    /// Whether requires-expression `e`, substituted partially (some level
    /// retained), may be left as its pattern for the final substitution
    /// ([`DeferredRequires`]; a requirement stayed dependent, so some
    /// level is still to come). Under an expansion substituted element by
    /// element (a generic lambda in a fold or a pack-expanded
    /// initializer), each element defers by itself with its index
    /// ([`DeferredRequires::pack`]); not while it names a pack of a
    /// partially substituted expansion that is kept unexpanded (§7.2).
    fn can_defer_requires(&self, e: ExprId) -> bool {
        self.pack_index.is_some()
            || !self.sema.ast.exprs.get(e).deps().contains(ExprDeps::UNEXPANDED_PACK)
    }

    /// Meets the packs that `e` names as substituting it would, when it is
    /// skipped or left as its pattern before any of it is: the probe
    /// of an expansion finds its length, and an element that also names a
    /// pack of a retained level fails, so that the expansion is rebuilt
    /// (§7.2). `None` when a pack is in a place the walk does not see (a
    /// lambda): `e` is then substituted as it is.
    fn reach_packs(&mut self, e: ExprId) -> Option<SubstResult<()>> {
        if !self.sema.ast.exprs.get(e).deps().contains(ExprDeps::UNEXPANDED_PACK) {
            return Some(Ok(()));
        }
        let mut col = PackCollector::default();
        self.sema.collect_expr_packs(e, &mut col, 0);
        if col.unknown {
            return None;
        }
        let mut retained = false;
        for hit in col.hits {
            let (n, name, loc) = match hit {
                PackHit::TemplateParm { depth, index, decl, loc } => {
                    let ArgLookup::Arg(a) = self.lookup(depth, index) else {
                        retained = true;
                        continue;
                    };
                    let ArgView::Pack(l) = a.view() else { return None };
                    (self.sema.ast.types.args(l).len(), self.parm_pack_name(decl), loc)
                }
                PackHit::LocalPack { decl, loc } => {
                    self.maybe_seed_enclosing_locals(decl);
                    let Some(&DeclOrPack::Pack(l)) = self.locals.get(&decl) else {
                        retained = true;
                        continue;
                    };
                    let name = PackName { name: self.sema.decl_name(decl), ..PackName::default() };
                    (self.sema.ast.lists.len(l), name, loc)
                }
                PackHit::KeptOuter { len, name, loc } => (len as usize, name, loc),
            };
            let met = if self.pack.keep {
                self.sweep_kept(n, |_| name, loc)
            } else {
                self.pack_reached(u32::try_from(n).unwrap_or(u32::MAX), |_| name, loc).map(|_| ())
            };
            if met.is_err() {
                return Some(met);
            }
        }
        if retained && self.pack_index.is_some() {
            self.pack.partial = true;
            return Some(Err(SubstFail));
        }
        // Without an element the copy keeps the packs that stay.
        if retained && self.pack.sweep {
            return None;
        }
        Some(Ok(()))
    }

    /// A copy of pattern `e` (requirements `rq`), value-dependent, recorded
    /// with this substitution's levels, locals and context pairs. `args`:
    /// what the parameters `e` names become, for the profile and the name of
    /// the copy ([`Self::deferred_args`]).
    fn defer_requires(
        &mut self,
        e: ExprId,
        rq: &RequiresData,
        args: Option<ArgListId>,
        at: Loc,
        rbrace: Loc,
    ) -> ExprId {
        let items: Vec<Requirement> = self.sema.ast.templates.requirements(rq).to_vec();
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(rq.params).collect();
        let x =
            self.sema.builder().requires_expr(rq.body, &params, &items, QualType::BOOL, at, rbrace);
        self.sema.ast.exprs.mark_value_dependent(x);
        if self.pack_index.is_some() || self.pack.sweep {
            // The packs its requirements name are this element's
            // ([`DeferredRequires::pack`]): the expansion is complete. The
            // length sweep has met them ([`Self::reach_packs`]).
            self.sema.ast.exprs.clear_unexpanded_pack(x);
        }
        if let Some(args) = args {
            if self.sema.ast.types.arg_list_flags(args).intersects(TypeFlags::UNEXPANDED_PACK) {
                self.sema.ast.exprs.mark_unexpanded_pack(x);
            }
            let _ = self.sema.ast.templates.expr_targs.insert(x, args);
        }
        self.seed_all_enclosing_locals();
        let mut locals: Vec<(DeclId, DeclOrPack)> =
            self.locals.iter().map(|(&k, &v)| (k, v)).collect();
        locals.sort_unstable_by_key(|&(k, _)| k.raw());
        let d = DeferredRequires {
            pattern: e,
            levels: self.args.clone(),
            locals,
            pairs: self.pairs.clone(),
            pack: self.pack_index.map(|i| (i, self.pack.expanding.as_ref().map_or(0, |e| e.0))),
        };
        self.sema.inst.concepts.deferred_requires.insert(x, d);
        x
    }

    /// What the template parameters requires-expression `e` names become, in
    /// the order of their depths and indices: the copy of `e` left as its
    /// pattern keeps them as its `expr_targs`, so that the copies of `Al<X, V>`
    /// and `Al<int, V>` are two expressions, and that a walk sees the
    /// parameters and packs of the template around the copy. A parameter that
    /// stays is a type parameter at its new depth, whatever its kind.
    fn deferred_args(&mut self, e: ExprId) -> ArgListId {
        let mut params = self.sema.names_in_expr(e).params;
        params.sort_unstable();
        let mut out = Vec::with_capacity(params.len());
        for (depth, index) in params {
            match self.lookup(depth, index) {
                ArgLookup::Arg(a) => {
                    if let ArgView::Pack(l) = a.view()
                        && let Some(i) = self.pack_index
                        && let Some(&a) = self.sema.ast.types.args(l).get(i as usize)
                    {
                        out.push(a);
                    }
                    out.push(a);
                }
                ArgLookup::Retain(d) => {
                    let (d, i) = (u32::from(d), u32::from(index));
                    let t = self.sema.ast.types.canon_template_type_parm(d, i, false);
                    out.push(TemplateArg::ty(t.into()));
                }
                ArgLookup::Missing => {}
            }
        }
        self.sema.ast.types.arg_list(&out)
    }

    /// The final substitution of a requires-expression left as its pattern
    /// by a partial one ([`DeferredRequires`]): the pattern with the saved
    /// levels (their arguments substituted when dependent), their retained
    /// levels and the deeper ones this substitution's, the saved locals mapped on through this
    /// substitution's. A retained level this substitution does not have
    /// stays, and the expression is left as its pattern again.
    fn deferred_requires_expr(&mut self, d: &DeferredRequires, loc: Loc) -> SubstResult<ExprId> {
        let pairs: Vec<(DeclId, DeclId)> = d.pairs.iter().chain(&self.pairs).copied().collect();
        // The levels deeper than the saved ones (a generic lambda's own,
        // one level shallower once the enclosing levels are substituted)
        // follow them.
        let mut levels = d.levels.clone();
        let mut now = self.args.levels.iter();
        for l in &mut levels.levels {
            if l.mode == LevelMode::Retain {
                if let Some(&n) = now.next() {
                    *l = n;
                }
            } else {
                // The arguments of a template named with a dependent
                // argument (`D<X, V>` for a default argument of `D`).
                l.args = self.args(l.args, loc)?;
            }
        }
        levels.levels.extend(now.copied());
        let mut locals = self.locals.clone();
        for &(k, v) in &d.locals {
            let v = match v {
                DeclOrPack::Decl(m) => self.locals.get(&m).copied().unwrap_or(v),
                DeclOrPack::Pack(l) => {
                    let elems: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l).collect();
                    let mapped: Vec<DeclId> = elems
                        .iter()
                        .map(|m| match self.locals.get(m) {
                            Some(&DeclOrPack::Decl(f)) => f,
                            _ => *m,
                        })
                        .collect();
                    if mapped == elems {
                        v
                    } else {
                        DeclOrPack::Pack(self.sema.ast.lists.push(&mapped))
                    }
                }
            };
            locals.insert(k, v);
        }
        let entity = self.entity;
        let final_subst = self.final_subst;
        let lambda_bodies = self.lambda_bodies;
        let enclosing_fns = self.enclosing_fns.clone();
        let enclosing_locals_seeded = self.enclosing_locals_seeded;
        let pack_index = self.pack_index;
        let pack =
            if d.pack.is_none() { std::mem::take(&mut self.pack) } else { PackState::default() };
        let mut s = Substituter::new(&mut *self.sema, &levels);
        s.locals = locals;
        s.pairs.clone_from(&pairs);
        s.entity = entity;
        s.final_subst = final_subst;
        s.lambda_bodies = lambda_bodies;
        s.enclosing_fns = enclosing_fns;
        s.enclosing_locals_seeded = enclosing_locals_seeded;
        if d.pack.is_some() {
            s.set_deferred_pack(d.pack);
            return s.requires_expr(d.pattern, loc);
        }
        // The expansion around it, if any, goes on in the pattern.
        s.pack_index = pack_index;
        s.pack = pack;
        let r = s.requires_expr(d.pattern, loc);
        let pack = std::mem::take(&mut s.pack);
        self.pack = pack;
        r
    }

    /// Checks nested requirement `e` of `body` with all substituted locals
    /// (including lazily seeded enclosing function locals).
    fn sat_nested_with_locals(&mut self, body: DeclId, e: ExprId) -> bool {
        self.seed_all_enclosing_locals();
        let ls = self.locals.iter().map(|(&k, &v)| (k, v)).collect();
        self.sema.sat_nested_requirement(body, e, self.args, ls)
    }

    /// The element of the enclosing expansion a deferred
    /// requires-expression was left at ([`DeferredRequires::pack`]).
    fn set_deferred_pack(&mut self, pack: Option<(u32, u32)>) {
        if let Some((i, len)) = pack {
            self.pack_index = Some(i);
            self.pack.expanding = (len > 0).then(|| (len, PackName::outer()));
        }
    }

    /// Checks type requirement `typename t;` at `loc`
    /// ([expr.prim.req.type]), as [`Self::requirement`] does.
    fn type_requirement(
        &mut self,
        body: DeclId,
        t: QualType,
        loc: Loc,
        recs: &mut Vec<SatRecord>,
        dependent: &mut bool,
    ) -> Option<Requirement> {
        let kind = FrameKind::RequirementInstantiation;
        // The type is written after the requirement's `typename`: the
        // same type in two requirements takes its own occurrence
        // (spec/sema-templates.md §5.8, spec/ast.md §18.9.4).
        let scope = crate::templ::written::WrittenScope::after(loc);
        let sub = |s: &mut Self| s.with_written_expr_scope(scope, |s| s.ty(t, loc).ok());
        match self.sfinae_as(kind, body, loc, sub) {
            Some((Some(x), Ok(()))) => {
                *dependent |= self.sema.ast.types.qflags(x).intersects(
                    TypeFlags::DEPENDENT_INSTANTIATION.union(TypeFlags::UNEXPANDED_PACK),
                );
                Some(Requirement::Type(x, loc))
            }
            Some((_, st)) => {
                let first = st.err().flatten();
                let text = self.sema.type_requirement_text(t);
                recs.push(invalid_record(self.sema, first.as_ref(), loc, text));
                None
            }
            None => None,
        }
    }

    /// Checks requirement `r` ([expr.prim.req.simple] to
    /// [expr.prim.req.nested]); a failure appends its note and gives
    /// `None`. A requirement whose substitution is still dependent sets
    /// `dependent` and is returned unchecked. `kept`: which of
    /// the parameters a nested requirement names stay ([`Self::kept_names`]).
    fn requirement(
        &mut self,
        body: DeclId,
        r: Requirement,
        kept: Kept,
        at: Loc,
        recs: &mut Vec<SatRecord>,
        dependent: &mut bool,
    ) -> Option<Requirement> {
        // With every level substituted by concrete arguments, a result
        // that is only instantiation-dependent names a local of a context
        // that stays a template (an init-capture of a generic lambda,
        // P2036): it is checked now, as clang checks the call operator's
        // specialization.
        let deps = if self.sema.levels_dependent(self.args) {
            ExprDeps::TYPE_VALUE_INST.with(ExprDeps::UNEXPANDED_PACK)
        } else {
            ExprDeps::TYPE.with(ExprDeps::VALUE).with(ExprDeps::UNEXPANDED_PACK)
        };
        let dep_expr = |s: &Self, x: ExprId| s.sema.ast.exprs.get(x).deps().intersects(deps);
        match r {
            Requirement::Simple(e) => {
                let x = self.req_expr(body, e, recs)?;
                *dependent |= dep_expr(self, x);
                Some(Requirement::Simple(x))
            }
            Requirement::Type(t, loc) => self.type_requirement(body, t, loc, recs, dependent),
            Requirement::Compound { expr, noexcept, constraint } => {
                let x = self.req_expr(body, expr, recs)?;
                if dep_expr(self, x) {
                    *dependent = true;
                    let c = match constraint {
                        Some(c) => Some(self.req_subst(body, c, at)?),
                        None => None,
                    };
                    return Some(Requirement::Compound { expr: x, noexcept, constraint: c });
                }
                // Whether `x` can throw reads exception specifications: under a
                // namespace-declaration or satisfaction holder, prove `x`
                // through the closed exception-specification walk (WP-5099);
                // under other holders, charge as an unproven operand (WP-5018).
                if let Some(at) = noexcept {
                    self.sema.resolve_operand_exc_specs(x, at);
                    self.sema.note_requires_noexcept_operand(x);
                }
                if let Some(at) = noexcept
                    && self.sema.can_throw(x)
                {
                    recs.push(SatRecord {
                        id: DiagId::note_requirement_may_throw,
                        loc: at,
                        select: true,
                        args: vec![self.sema.expr_text(expr)],
                        nested: None,
                    });
                    return None;
                }
                if let Some(c) = constraint
                    && !self.return_type_requirement(body, c, x, recs)
                {
                    return None;
                }
                Some(Requirement::Compound { expr: x, noexcept, constraint })
            }
            Requirement::Nested(e) => {
                let loc = self.sema.begin_loc(e);
                let by_operand = kept == Kept::Some && self.in_member_alias && !self.in_signature;
                let spine = if by_operand {
                    Some(self.nested_constraint(body, e, loc)?)
                } else if kept != Kept::None {
                    Some(Spine::new(self.req_subst_constraint(body, e, loc)?))
                } else {
                    self.nested_constraint(body, e, loc)
                };
                let Some(Spine { x, decider, truth }) = spine else {
                    // A substitution failure in a nested requirement's
                    // constraint makes it unsatisfied, unless its atoms
                    // checked one by one are satisfied (an argument no
                    // atom's parameter mapping names failed).
                    // The atoms name the substituted local parameters.
                    if !self.sema.levels_dependent(self.args)
                        && self.sat_nested_with_locals(body, e)
                    {
                        let t = self.sema.builder().bool_literal(QualType::BOOL, true, loc);
                        return Some(Requirement::Nested(t));
                    }
                    recs.push(SatRecord {
                        id: DiagId::note_atomic_constraint_false,
                        loc,
                        select: true,
                        args: vec![self.sema.expr_text(e)],
                        nested: None,
                    });
                    return None;
                };
                if self.sema.has_errors_in(x) {
                    return None;
                }
                // What is left of an alias's requirement whose other operand
                // is skipped decides with the alias's own arguments.
                if by_operand || self.sema.expr_is_value_dependent(x) || dep_expr(self, x) {
                    *dependent = true;
                    return Some(Requirement::Nested(x));
                }
                // No operand is evaluated twice: a second value could differ.
                match truth.map_or_else(|| self.decider_truth(decider, loc), |t| Ok(Some(t))) {
                    Ok(Some(true)) => Some(Requirement::Nested(x)),
                    Ok(_) => {
                        let r = self.sema.false_atom_records(x);
                        recs.extend(r);
                        None
                    }
                    Err(f) => {
                        self.sema.emit_non_constant_constraint(loc, f);
                        None
                    }
                }
            }
        }
    }

    /// Substitutes the constraint-expression `e` of a nested requirement
    /// operand by operand along its normalization spine
    /// ([temp.constr.normal]/1), left to right: the right operand of a `&&`
    /// whose left operand is not satisfied, or of a `||` whose left operand
    /// is, is not substituted ([temp.constr.op]/2, /3), and the left operand
    /// stands for the whole. A left operand that is not of type `bool` or not
    /// a constant expression decides nothing: the caller sees the whole
    /// expression and reports it. `None` when an operand does not substitute.
    /// `loc`: where `e` begins.
    ///
    /// In a member alias template that is rebuilt a left operand can name a
    /// kept parameter: it decides nothing yet, so a right one that names a
    /// known parameter and may be skipped later is substituted only when that
    /// instantiates nothing ([`Self::substitutes_plainly`]); there is no
    /// result otherwise.
    fn nested_constraint(&mut self, body: DeclId, e: ExprId, loc: Loc) -> Option<Spine> {
        let n = *self.sema.ast.exprs.get(e);
        match n.kind() {
            // The recursion is as deep as the operands are nested.
            ExprKind::ParenExpr => {
                self.check_stack(|_| n.loc()).ok()?;
                let o = self.sema.ast.exprs.operand(e);
                let o = self.nested_constraint(body, o, loc)?;
                let end = self.sema.ast.exprs.end_loc(e).unwrap_or(n.loc());
                let x = self.sema.act_on_paren(o.x, n.loc(), end);
                Some(Spine { x, ..o })
            }
            ExprKind::BinaryOperator
                if matches!(self.sema.ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                self.check_stack(|_| n.loc()).ok()?;
                let op = self.sema.ast.exprs.binary_op(e);
                let [l, r] = self.sema.ast.exprs.operands(e);
                let l = self.nested_constraint(body, l, loc)?;
                let truth = self.spine_truth(&l, loc);
                let open = self.in_member_alias && self.sema.expr_is_value_dependent(l.decider);
                if open && self.kept_names(r) != Kept::All {
                    if !self.substitutes_plainly(r) {
                        return None;
                    }
                    // Nothing in it is evaluated: the left operand may skip
                    // it. The alias's own argument decides.
                    let r = self.req_subst_constraint(body, r, loc)?;
                    return self.join_operands(body, op, l.x, r, n.loc(), loc).map(Spine::new);
                }
                if truth == Some(op == BinaryOp::LOr) {
                    // The skipped operand can name the pack of the expansion
                    // around it: its length counts all the same (substituted
                    // after all when the walk does not see its packs).
                    let packs =
                        if self.sema.ast.exprs.get(r).deps().contains(ExprDeps::UNEXPANDED_PACK) {
                            self.sfinae(body, loc, |s| s.reach_packs(r))
                        } else {
                            Some((Some(Ok(())), Ok(())))
                        };
                    match packs {
                        Some((Some(Ok(())), Ok(()))) => {
                            self.sema.note_undecided_operand(r);
                            return Some(Spine { truth, ..l });
                        }
                        Some((None, Ok(()))) => {}
                        _ => return None,
                    }
                }
                let r = self.nested_constraint(body, r, loc)?;
                let x = self.join_operands(body, op, l.x, r.x, n.loc(), loc)?;
                Some(match truth {
                    None => Spine::new(x),
                    Some(t) if t == (op == BinaryOp::LOr) => Spine { x, truth, ..l },
                    // The left operand is evaluated: the right one decides.
                    Some(_) => Spine { x, ..r },
                })
            }
            _ => self.req_subst_constraint(body, e, loc).map(Spine::new),
        }
    }

    /// `l op r` of two substituted operands of a constraint; `None` when it
    /// is an error.
    fn join_operands(
        &mut self,
        body: DeclId,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        at: Loc,
        loc: Loc,
    ) -> Option<ExprId> {
        let x = self.sfinae(body, loc, |s| {
            let x = s.sema.act_on_constraint_binary(op, l, r, at);
            (!s.sema.is_err_expr(x)).then_some(x)
        });
        match x {
            Some((x, Ok(()))) => x,
            _ => None,
        }
    }

    /// Whether the substituted operand `s` of a nested requirement's
    /// constraint is satisfied; `None` when it is an error, which the check of
    /// the whole constraint reports. A value found already is not evaluated
    /// again: a second one could differ.
    fn spine_truth(&mut self, s: &Spine, loc: Loc) -> Option<bool> {
        if s.truth.is_some() {
            return s.truth;
        }
        if self.sema.expr_is_value_dependent(s.decider) {
            return None;
        }
        let ty = self.sema.ast.exprs.get(s.decider).ty();
        if self.sema.ast.types.canonical(ty).without_quals() != QualType::BOOL {
            return None;
        }
        let c = crate::conv::contextually_convert_to_bool(self.sema, s.decider).ok()?;
        let v = self.sema.eval_const(c, EvalContext::new(EvalKind::Constraint, loc)).ok()?;
        self.sema.const_truth(v)
    }

    /// The value of a nested requirement whose operand `decider` decides it.
    fn decider_truth(&mut self, decider: ExprId, loc: Loc) -> Result<Option<bool>, EvalFailure> {
        let c = crate::conv::contextually_convert_to_bool(self.sema, decider).unwrap_or(decider);
        let v = self.sema.eval_const(c, EvalContext::new(EvalKind::Constraint, loc))?;
        Ok(self.sema.const_truth(v))
    }

    /// Which of the template parameters and locals `e` names this substitution
    /// keeps: parameters of a generic lambda, a member template or a template
    /// that names the pattern with a dependent argument, and locals whose type
    /// or value depends on one. It asks about the names in `e`, not about the
    /// template being rebuilt: `requires C<T>` in a generic lambda of a
    /// function template is decided once `T` is known.
    fn kept_names(&mut self, e: ExprId) -> Kept {
        if !self.needs_rebuild(e) {
            return Kept::None;
        }
        let names = self.sema.names_in_expr(e);
        let dep = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::INSTANTIATION_DEPENDENT;
        let (mut kept, mut known) = (false, false);
        for &(depth, index) in &names.params {
            let stays = match self.lookup(depth, index) {
                ArgLookup::Arg(a) => self.sema.ast.types.arg_flags(a).intersects(dep),
                ArgLookup::Retain(_) => true,
                ArgLookup::Missing => false,
            };
            (kept, known) = (kept || stays, known || !stays);
        }
        if !names.locals.is_empty() {
            self.seed_all_enclosing_locals();
        }
        for d in &names.locals {
            let to: Vec<DeclId> = match self.locals.get(d) {
                Some(&DeclOrPack::Decl(m)) => vec![m],
                Some(&DeclOrPack::Pack(l)) => self.sema.ast.lists.iter(l).collect(),
                None => continue,
            };
            for m in to {
                let stays = self.sema.local_depends(m);
                (kept, known) = (kept || stays, known || !stays);
            }
        }
        match (kept, known) {
            (false, _) => Kept::None,
            (true, false) => Kept::All,
            (true, true) => Kept::Some,
        }
    }

    /// Substitutes `e` in a SFINAE context.
    fn req_subst(&mut self, body: DeclId, e: ExprId, loc: Loc) -> Option<ExprId> {
        match self.sfinae(body, loc, |s| s.expr(e).ok()) {
            Some((Some(x), Ok(()))) => Some(x),
            _ => None,
        }
    }

    /// Substitutes a nested-requirement constraint-expression `e` along its
    /// normalization spine ([temp.constr.normal]/1) in a SFINAE context.
    fn req_subst_constraint(&mut self, body: DeclId, e: ExprId, loc: Loc) -> Option<ExprId> {
        match self.sfinae(body, loc, |s| s.constraint_expr(e).ok()) {
            Some((Some(x), Ok(()))) => Some(x),
            _ => None,
        }
    }

    /// Substitutes the expression of a simple or compound requirement;
    /// `None` (with the "would be invalid" note) when it fails.
    fn req_expr(&mut self, body: DeclId, e: ExprId, recs: &mut Vec<SatRecord>) -> Option<ExprId> {
        let loc = self.sema.begin_loc(e);
        // An expression of overloaded-function type with no target
        // (`&X::operator()` naming a template) is invalid
        // ([over.over]/1; clang's `CheckPlaceholderExpr` on the
        // requirement). So is a bound member function that is not
        // called (`t.*pmf`, `t.f`, [expr.mptr.oper]/6, [expr.ref]/7.3.2):
        // the requirement is not satisfied, a substitution failure, not
        // the error at the end of a full-expression.
        let checked = |s: &mut Self| {
            let x = s.expr(e).ok()?;
            let dependent = s.sema.ast.exprs.get(x).deps().intersects(ExprDeps::TYPE_VALUE_INST);
            if dependent {
                return Some(x);
            }
            if s.sema.ast.exprs.get(x).ty() == QualType::BOUND_MEMBER {
                s.sema.diagnose_bound_member(x);
                return None;
            }
            let x = s.sema.resolve_single_overload_candidate(x);
            let skip_unparen_std_tid = s.sema.ovl.template_id_refs.contains_key(&x)
                && s.sema.is_non_addressable_std_fn_ref(x);
            if !skip_unparen_std_tid && s.sema.check_builtin_fn_use(x) {
                return None;
            }
            (!s.sema.check_overload_use(x)).then_some(x)
        };
        match self.sfinae_as(FrameKind::RequirementInstantiation, body, loc, checked) {
            Some((Some(x), Ok(()))) => Some(x),
            Some((_, st)) => {
                let first = st.err().flatten();
                if let Some(d) = first
                    .as_ref()
                    // kiln-gap: check
                    .filter(|d| d.id() == Some(DiagId::sema_unimplemented_template_feature))
                {
                    // Not substitutable yet: a hard error, never assumed
                    // to hold.
                    self.sema.emit(d.clone());
                    return None;
                }
                let text = self.sema.expr_text_as_written(e);
                recs.push(invalid_record(self.sema, first.as_ref(), loc, text));
                None
            }
            None => None,
        }
    }

    /// `{ x } -> C<args>` ([expr.prim.req.compound]/1.3): `C<decltype((x)),
    /// args>` must be satisfied. `c` is the pattern's
    /// immediately-declared constraint.
    fn return_type_requirement(
        &mut self,
        body: DeclId,
        c: ExprId,
        x: ExprId,
        recs: &mut Vec<SatRecord>,
    ) -> bool {
        let n = *self.sema.ast.exprs.get(c);
        let (Some(concept), Some(l)) = (DeclId::from_raw(n.a()), ArgListId::from_raw(n.b())) else {
            return true;
        };
        let loc = n.loc();
        // Failure to substitute the type-constraint is a failure of this
        // requirement ([expr.prim.req.general]/5). An enclosing deduction
        // trap must still be able to use the resulting Boolean value.
        let resolved = self.sfinae_as(FrameKind::RequirementInstantiation, body, loc, |s| {
            s.subst_return_type_constraint(concept, l, x, loc).ok()
        });
        let (e, args) = match resolved {
            Some((Some(formed), Ok(()))) => formed,
            Some((_, captured)) => {
                let first = captured.err().flatten();
                let text = self.sema.expr_text(c);
                recs.push(invalid_record(self.sema, first.as_ref(), loc, text));
                return false;
            }
            None => return false,
        };
        let e = self.sema.finish_concept_id(concept, e, args, loc);
        if self.sema.ast.exprs.satisfied(e) != Some(false) {
            return true;
        }
        let nested = self.sema.inst.concepts.expr_sat.get(&e).copied();
        recs.push(SatRecord {
            id: DiagId::note_requirement_type_constraint,
            loc,
            select: true,
            args: vec![self.sema.expr_text(e)],
            nested,
        });
        false
    }

    /// Forms the concept-id with the operand's `decltype((E))` as its
    /// invented first argument, then substitutes the written arguments.
    fn subst_return_type_constraint(
        &mut self,
        concept: DeclId,
        l: ArgListId,
        x: ExprId,
        loc: Loc,
    ) -> SubstResult<(ExprId, Option<ArgListId>)> {
        let written: Vec<TemplateArg> = self.sema.ast.types.args(l).to_vec();
        let xn = *self.sema.ast.exprs.get(x);
        let ty = match xn.value_category() {
            ValueCategory::LValue => self.sema.ast.types.lvalue_ref_to(xn.ty()),
            ValueCategory::XValue => self.sema.ast.types.rvalue_ref_to(xn.ty()),
            ValueCategory::PRValue => xn.ty(),
        };
        let mut args = Vec::with_capacity(written.len());
        args.push(TemplateArg::ty(ty));
        // A pack expansion among them (`-> C<P...>`) expands to its
        // elements (§7.2).
        for &a in written.iter().skip(1) {
            match self.expand_arg(a, loc)? {
                Some(xs) => args.extend(xs),
                None => args.push(self.template_arg(a, loc)?),
            }
        }
        let list = self.sema.ast.types.arg_list(&args);
        self.sema.form_concept_id(concept, list, &[], loc).map_err(|()| SubstFail)
    }
}

/// The "'X' would be invalid: msg" note for a failed substitution.
fn invalid_record(s: &Sema<'_, '_>, first: Option<&Diag>, loc: Loc, text: String) -> SatRecord {
    let _ = s;
    // clang's `*_unknown_substitution_error` when no diagnostic was
    // captured (a hard error inside the substitution).
    let Some(first) = first else {
        return SatRecord {
            id: DiagId::note_requirement_would_be_invalid_unknown,
            loc,
            select: true,
            args: vec![text],
            nested: None,
        };
    };
    SatRecord {
        id: DiagId::note_requirement_would_be_invalid,
        loc: first.loc(),
        select: true,
        args: vec![text, first.message()],
        nested: None,
    }
}

impl Sema<'_, '_> {
    /// A type requirement's type as clang prints it (`typename T::type`).
    pub(crate) fn type_requirement_text(&self, t: QualType) -> String {
        let s = self.ty_str(t);
        if s.contains("::") && !s.starts_with("typename ") { format!("typename {s}") } else { s }
    }
}
