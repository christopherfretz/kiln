//! Calls of overloaded names ([over.match.call]; spec/sema-overload.md
//! §2.1–§2.2): an `UnresolvedLookupExpr` callee is resolved against the
//! call's arguments, and the winner becomes a `DeclRefExpr` that the
//! direct call path then converts the arguments for.

use std::ops::ControlFlow;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprKind, ValueCategory};
use kiln_ast::names::DeclName;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId, SubjectRole};
use kiln_source::Loc;

use super::{
    ArgInfo, CandidateKind, Ics, IcsOptions, OverloadCandidateSet, OvlOutcome, SetKind, UleFound,
};
use crate::Sema;
use crate::init::InitList;

#[derive(Clone, Copy)]
pub(crate) enum UnresolvedCall {
    Resolved(ExprId, bool),
    Dependent(ExprId),
}

/// Where [`Sema::resolve_unresolved_call_inner`] leaves what its
/// argument-dependent and its ordinary lookup found.
type Looked<'a> = (&'a mut Option<super::adl::AdlFacts>, &'a mut Option<Vec<(DeclId, DeclId)>>);

impl UnresolvedCall {
    fn resolved(self) -> Option<ExprId> {
        match self {
            Self::Resolved(expr, _) => Some(expr),
            Self::Dependent(_) => None,
        }
    }
}

impl Sema<'_, '_> {
    /// An `UnresolvedLookupExpr` for the overload set `decls` (found as
    /// `found`, parallel) named `name`: `adl` for an unqualified callee
    /// whose lookup does not suppress argument-dependent lookup.
    #[allow(clippy::too_many_arguments, reason = "the lookup result's parts")]
    pub(crate) fn build_overload_ref(
        &mut self,
        name: DeclName,
        decls: &[DeclId],
        found: &[DeclId],
        naming: Option<DeclId>,
        adl: bool,
        nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) -> ExprId {
        // [temp.dep.expr]/3: a set with a function of dependent type (a
        // static member `key(const node<K>*)` of a class template beside
        // `key(const nb*)`, libstdc++ `_Rb_tree::_S_key`) is type-dependent,
        // and the call is resolved at instantiation (clang's
        // `OverloadExpr` of decls in a dependent context; WP-366). So is
        // a set with a member of a dependent class, templates included
        // (clang's `computeDependence(OverloadExpr)`: a decl whose context
        // is dependent): the SFINAE-selected static member templates
        // `to_char_type<C = CharType>(std::uint8_t)` of a class template
        // are resolved per instantiation (WP-668).
        let dependent = self.overload_set_is_dependent(decls)
            || nns.is_some_and(|q| self.nns_traverses_dependent_base_inherited(q, name));
        let e = self.builder().unresolved_lookup_in(name, decls, adl, nns, None, dependent, loc);
        // [basic.link]/14: the id-expression names every function in the
        // set (WP-1819).
        self.module_note_overload_set(decls, loc);
        if naming.is_some() || found.iter().zip(decls).any(|(f, d)| f != d) {
            self.ovl.ule_found.insert(e, UleFound { found: found.to_vec(), naming });
            // Kept on the node too, for the life of the `Ast` (spec/ast.md
            // §8.8): `ule_found` is consumed by the call resolving it.
            self.ast.note_unresolved_found(e, found);
        }
        e
    }

    /// Whether an overload set naming `decls` is type-dependent
    /// ([`Self::build_overload_ref`]; clang's
    /// `computeDependence(OverloadExpr)`), with or without explicit
    /// template arguments: `F::ov<long>` naming the static member
    /// templates of class template `F` is resolved per instantiation
    /// (WP-833).
    pub(crate) fn overload_set_is_dependent(&self, decls: &[DeclId]) -> bool {
        decls.iter().any(|&d| {
            let n = self.ast.decls.get(d);
            (self.kind_of(d) != DeclKind::FunctionTemplate
                && n.ty().is_some_and(|t| self.ast.types.is_dependent(t)))
                || n.ctx().is_some_and(|c| self.ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX))
        })
    }

    /// "use of undeclared identifier 'f'" for the callee `name` at `loc`
    /// that no lookup found; clang 22 adds the range of its (first) token.
    pub(crate) fn diagnose_undeclared_call_name(&mut self, name: DeclName, loc: Loc) {
        let mut msg = self.diag(Self::undeclared_use_id(name), loc).arg(self.decl_name_str(name));
        if self.clang_compat >= 22 {
            let end = self.token_end(loc).unwrap_or(loc);
            msg = msg.range(kiln_source::Span::new(loc, end));
        }
        self.emit(msg);
    }

    /// clang `DiagnoseTwoPhaseLookup`: the unqualified callee `name` of
    /// a dependent call found nothing at instantiation, neither where the
    /// template was defined nor by argument-dependent lookup
    /// ([temp.dep.candidate]/1), but a lookup from the instantiated
    /// context finds a function declared later in an enclosing namespace
    /// that the call could use: that is an error, and the call is
    /// resolved against it (clang's recovery). The callee, or `None` when
    /// there is no such function (the caller reports the name as
    /// undeclared).
    fn two_phase_call(
        &mut self,
        ule: ExprId,
        name: DeclName,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> Option<ExprId> {
        let decls = self.two_phase_decls(name)?;
        let loc = self.ast.exprs.get(ule).loc();
        let targs = self.ast.templates.expr_targs.get(ule).copied();
        let retry = self.builder().unresolved_lookup(name, &decls, false, None, targs, loc);
        let tl = self.token_less_rollback_mark();
        let (r, stash) = self.capturing(|s| {
            s.resolve_unresolved_call(retry, args, braced).and_then(UnresolvedCall::resolved)
        });
        let Some(f) = r.filter(|_| !stash.has_error()).and_then(|e| {
            let k = self.ast.exprs.get(e).kind();
            (k == ExprKind::DeclRefExpr).then(|| self.ast.exprs.decl(e))
        }) else {
            self.rollback_token_less(tl);
            return None;
        };
        let msg = self
            .diag(DiagId::sema_not_found_by_two_phase_lookup, loc)
            .arg(self.decl_name_str(name))
            .with_note(self.two_phase_note(name, f, args));
        self.emit(msg);
        self.release(stash, vec![]);
        r
    }

    /// [`Self::two_phase_call`] for operator `name` with operands `args`
    /// at `loc` (clang `DiagnoseTwoPhaseOperatorLookup`, which does not
    /// recover): whether it was diagnosed.
    pub(crate) fn two_phase_operator(&mut self, name: DeclName, args: &[ExprId], loc: Loc) -> bool {
        let Some(mut decls) = self.two_phase_decls(name) else { return false };
        // A sole candidate resolves without an arity check (the call
        // makes it): keep the operators that take this many operands.
        let mut ps = Vec::new();
        decls.retain(|&d| {
            let f = self.templated_function(d).unwrap_or(d);
            ps.clear();
            let variadic = self.fn_param_types(f, &mut ps);
            self.fn_min_args(f) <= args.len() && (variadic || args.len() <= ps.len())
        });
        if decls.is_empty() {
            return false;
        }
        // Only a viable best function is diagnosed (clang's
        // `BestViableFunction` succeeding): a non-member `operator
        // co_await(F)` declared after the template does not make an
        // awaiter of another type ill-formed ([expr.await]/3.3 falls back
        // to the operand, WP-1738). The one-candidate path of
        // `resolve_unresolved_call` would not check the conversions.
        let mut set = self.begin_set(SetKind::Normal, loc);
        let mark = self.push_call_args(&mut set, args, &[]);
        for &d in &decls {
            if self.kind_of(d) == DeclKind::FunctionTemplate {
                self.add_template_candidate(
                    &mut set,
                    d,
                    d,
                    None,
                    CandidateKind::Function,
                    IcsOptions::NONE,
                    loc,
                );
            } else {
                self.add_candidate(&mut set, d, d, CandidateKind::Function, IcsOptions::NONE);
            }
        }
        let tl = self.token_less_rollback_mark();
        let (out, stash) =
            self.discarding_pending_uses(|s| s.capturing(|s| s.resolve_set(&mut set)));
        self.rollback_token_less(tl);
        self.ovl.lists.truncate(mark);
        let f = match out {
            OvlOutcome::Success(b) if !stash.has_error() => Some(set.cand(b).func()),
            _ => None,
        };
        self.end_set(set);
        let Some(f) = f else {
            return false;
        };
        let msg = self
            .diag(DiagId::sema_not_found_by_two_phase_lookup, loc)
            .arg(self.decl_name_str(name))
            .with_note(self.two_phase_note(name, f, args));
        self.emit(msg);
        true
    }

    /// The functions named `name` that an ordinary lookup from the
    /// current (instantiated) context finds in an enclosing namespace
    /// (clang `DiagnoseTwoPhaseLookup`'s walk: a class scope that
    /// declares the name stops it, quietly). Only in an instantiation.
    pub(crate) fn two_phase_decls(&self, name: DeclName) -> Option<Vec<DeclId>> {
        if self.inst.stack.is_empty() {
            return None;
        }
        let mut cur = Some(self.ctx);
        while let Some(dc) = cur {
            let kind = self.kind_of(dc);
            if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit | DeclKind::CXXRecord)
            {
                let found = self.lookup_qualified_dn(dc, name, crate::lookup::LookupKind::Ordinary);
                if !found.is_empty() {
                    let fns: Vec<DeclId> = found
                        .decls
                        .iter()
                        .copied()
                        .filter(|&d| {
                            matches!(
                                self.kind_of(d),
                                DeclKind::Function | DeclKind::FunctionTemplate
                            )
                        })
                        .collect();
                    return (kind != DeclKind::CXXRecord && !fns.is_empty()).then_some(fns);
                }
            }
            cur = self.ast.decls.get(dc).ctx();
        }
        None
    }

    /// clang `note_not_found_by_two_phase_lookup` at function `f`: the
    /// namespaces argument-dependent lookup searched for `args`, other
    /// than `std` and names with `__` in them, are suggested.
    pub(crate) fn two_phase_note(&self, name: DeclName, f: DeclId, args: &[ExprId]) -> Diag {
        let mut assoc = super::adl::AssocSet::default();
        for &a in args {
            self.assoc_arg(a, &mut assoc);
        }
        let suggested: Vec<DeclId> = assoc
            .namespaces
            .iter()
            .copied()
            .filter(|&ns| {
                let q = self.qualified_decl_name(ns);
                self.kind_of(ns) != DeclKind::Namespace
                    || (q != "std" && !q.starts_with("std::") && !q.contains("__"))
            })
            .collect();
        let at = self.ast.decls.get(f).loc();
        let d =
            self.diag(DiagId::note_not_found_by_two_phase_lookup, at).arg(self.decl_name_str(name));
        match suggested.as_slice() {
            [] => d.arg(0u8).arg(String::new()),
            [ns] => d.arg(2u8).arg(self.qualifier_desc(*ns)),
            _ => d.arg(1u8).arg(String::new()),
        }
    }

    /// Resolves the non-dependent call of the overloaded name `callee` (an
    /// `UnresolvedLookupExpr`, possibly parenthesized and under one `&`) with
    /// `args` (`braced` the braced-init-list ones): the `DeclRefExpr` naming
    /// the best viable function and whether only argument-dependent lookup
    /// found it (clang's `IsADLCandidate`, the call's `adl` flag; §2.2).
    /// ADL can also find a template whose explicit argument makes the
    /// call dependent. Returns `None` after diagnosing.
    pub(crate) fn resolve_unresolved_call(
        &mut self,
        callee: ExprId,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> Option<UnresolvedCall> {
        let ule = self.addr_operand(callee);
        let addr = ule != self.ignore_parens(callee);
        self.resolve_unresolved_call_for(callee, ule, addr, args, braced)
    }

    /// Resolves `(&f)(args)` inside a member function where `x` is an
    /// implicit member overload set (`self.ovl.members`): only static and
    /// explicit-object members are callable through `&` ([over.call.func]).
    pub(crate) fn resolve_implicit_member_addr_call(
        &mut self,
        callee: ExprId,
        x: ExprId,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> Option<ExprId> {
        let m = self.ovl.members.remove(&x)?;
        let loc = self.ast.exprs.get(x).loc();
        let ule =
            self.build_overload_ref(m.name, &m.decls, &m.found, Some(m.naming), false, m.nns, loc);
        self.retarget_written_ref(x, ule);
        self.keep_template_id_end(x, ule);
        self.resolve_unresolved_call_for(callee, ule, true, args, braced)
            .and_then(UnresolvedCall::resolved)
    }

    fn resolve_unresolved_call_for(
        &mut self,
        callee: ExprId,
        named: ExprId,
        addr: bool,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> Option<UnresolvedCall> {
        // The callee's written name, when recorded (spec/ast.md §18.7.4):
        // its argument-dependent lookup is described once resolved.
        let name = self.ast.unresolved_name(named);
        let wref = self.pending_written_ref(named);
        // In an instantiation, the rebuilt name's per-specialization entry
        // (stage 4, §18.9.4), or its key scope's row alone (§18.14.3).
        let wspec = wref.is_none() && self.pending_written_spec(named);
        // A protocol call sema makes has a token-less row (§18.13.11).
        let protocol = self.ovl.protocol_call == Some(named) && self.records_written_refs();
        let mut facts = None;
        let mut ordinary = None;
        let explain = wref.is_some() || wspec || protocol;
        // The entry whose lookups a repeat of a key scope adds to.
        let repeat = wspec.then(|| self.ast.written_refs.pending_entry(named)).flatten();
        let parked = self.ovl.single_specs.len();
        // Building the winner's reference can instantiate its constexpr
        // definition, whose own resolutions would overwrite the row this
        // call's resolution made before it is described (WP-3959).
        if wspec {
            self.ast.written_refs.watch_spec_last(named);
            // The call's argument count, for a repeat of its key scope's
            // substitution (WP-4997).
            self.key_scope_note_call_args(named, args.len());
        }
        let collecting = self.push_attempt_collector();
        let r = self.resolve_unresolved_call_inner(
            callee,
            named,
            addr,
            args,
            braced,
            (&mut facts, &mut ordinary),
            explain,
        );
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if let Some(UnresolvedCall::Dependent(dep)) = r {
            if wspec {
                self.ast.written_refs.unwatch_spec_last(named);
            }
            self.retarget_written_ref(named, dep);
            if let Some(end) = self.ast.exprs.end_loc(named) {
                self.set_template_id_end(dep, end);
            }
            self.written_spec_call_dependent(dep);
            if let Some(w) = wref {
                self.written_call_dependent(w);
            }
            self.propagate_selection_attempts(attempts);
            return Some(UnresolvedCall::Dependent(dep));
        }
        if let Some(w) = wref {
            let head = self.ast.exprs.get(named).loc();
            let perf = crate::performer::Performer::written_expr(w, head);
            if r.is_none() {
                self.written_call_failed(w);
            }
            self.note_written_call_lookup(w, named, name, facts.as_ref());
            self.note_written_call_ordinary(w, ordinary.as_deref());
            self.attach_selection_attempts(perf, attempts);
            if let Some(UnresolvedCall::Resolved(built_callee, _)) = r {
                self.note_expr_row_place(built_callee, Some(perf));
            }
        } else if wspec {
            if let Some(w) = self.written_current_instantiation_call(named) {
                self.note_written_call_ordinary(w, ordinary.as_deref());
            }
            if let (Some(w), Some(f)) = (repeat, facts.as_ref()) {
                self.note_skip_repeat_lookup(w, f);
            }
            let grew = self.ovl.single_specs.len() > parked;
            match self.ovl.single_specs.last_mut() {
                // The one candidate's row waits for its arguments
                // (`act_on_call`, §18.9.4).
                Some(s) if grew && s.set == named => {
                    s.facts = facts;
                    self.stash_expr_attempts(named, attempts);
                }
                _ => {
                    self.stash_expr_attempts(named, attempts);
                    self.note_written_spec_call(named, name, facts.as_ref());
                }
            }
            self.ast.written_refs.unwatch_spec_last(named);
        } else {
            if let Some(f) = facts.filter(|_| protocol) {
                let at = self.ast.exprs.get(named).loc();
                let is_braced = |i: usize| braced.get(i).is_some_and(Option::is_some);
                let args: Vec<ExprId> =
                    (0..args.len()).filter(|&i| !is_braced(i)).map(|i| args[i]).collect();
                let found = vec![(name, f.found)];
                self.keep_call_lookup(
                    name,
                    at,
                    &args,
                    (f.assoc, f.decls, f.flags),
                    found,
                    Vec::new(),
                );
            }
            self.propagate_selection_attempts(attempts);
        }
        r
    }

    /// [`Sema::resolve_unresolved_call`]; with `explain`, `(facts, ordinary)`
    /// receive what argument-dependent lookup saw, and the candidates of the
    /// name's own lookup unless that searched a class.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "lookup, ADL, the one-candidate path and the candidate set meet here"
    )]
    fn resolve_unresolved_call_inner(
        &mut self,
        callee: ExprId,
        ule: ExprId,
        addr: bool,
        args: &[ExprId],
        braced: &[Option<InitList>],
        (facts, ordinary): Looked<'_>,
        explain: bool,
    ) -> Option<UnresolvedCall> {
        let n = *self.ast.exprs.get(ule);
        let name = self.ast.unresolved_name(ule);
        let decls = self.ast.unresolved_decls(ule);
        // C has no argument-dependent lookup; neither does `(&f)(...)`
        // ([over.call.func], [basic.lookup.argdep]).
        let adl = !addr && n.aux() != 0 && !self.is_c();
        let extra = self.ovl.ule_found.remove(&ule);
        let naming = extra.as_ref().and_then(|x| x.naming);
        let mut cands: Vec<(DeclId, DeclId)> = decls
            .iter()
            .enumerate()
            .map(|(i, &d)| {
                let f = extra
                    .as_ref()
                    .and_then(|x| x.found.get(i).copied())
                    .filter(|&f| f != d)
                    .or_else(|| self.ast.unresolved_shadow(ule, i))
                    .unwrap_or(d);
                (d, f)
            })
            .collect();
        if explain && naming.is_none() {
            *ordinary = Some(cands.clone());
        }
        if adl {
            let at = self.begin_loc(callee);
            *facts = self.adl_lookup_explained(name, args, at, &mut cands, explain);
            // The set the callee refers to includes what
            // argument-dependent lookup adds ([basic.link]/14, WP-1819).
            if self.ast.modules.active && cands.len() > decls.len() {
                let added: Vec<DeclId> = cands[decls.len()..].iter().map(|&(d, _)| d).collect();
                self.module_note_overload_set(&added, n.loc());
            }
        }
        // The functions only argument-dependent lookup found (it skips
        // those ordinary lookup found, by canonical declaration): a
        // winner among them is clang's `IsADLCandidate` (§2.2).
        let adl_found: Vec<DeclId> = cands[decls.len()..].iter().map(|&(d, _)| d).collect();
        let last = cands.last().copied();
        cands.retain(|&(d, _)| !self.is_invalid_candidate(d));
        // Only invalid functions (already diagnosed) were found: clang's
        // `resolveKind` keeps the last one, and the call is resolved
        // against it (a redeclaration of an invalid function is invalid,
        // WP-288).
        let only_invalid = cands.is_empty() && last.is_some();
        cands.extend(last.filter(|_| only_invalid));
        let at = self.begin_loc(callee);
        if cands.is_empty()
            && adl
            && let Some(f) =
                self.module_hidden_lookup(name, None, crate::lookup::LookupKind::Ordinary)
        {
            // A reachable but not visible function: clang's missing-import
            // error, and the call goes on with it ([module.reach]).
            self.module_diagnose_hidden(&f, name, n.loc());
            cands.extend(f.decls.iter().copied().zip(f.found.iter().copied()));
        }
        // A dependent call whose name a dependent base of an enclosing
        // class declares, which the definition's unqualified lookup did not
        // search ([temp.dep.general]/3): clang's `DiagnoseEmptyLookup`
        // "explicit qualification required to use member 'z' from
        // dependent base class" (spec/sema-templates.md §3.1.1, WP-1084).
        if cands.is_empty()
            && adl
            && !self.inst.stack.is_empty()
            && self.diagnose_member_found_in_class(name, n.loc(), false).is_some()
        {
            return None;
        }
        if cands.is_empty()
            && adl
            && let Some(r) = self.two_phase_call(ule, name, args, braced)
        {
            return Some(UnresolvedCall::Resolved(r, false));
        }
        if cands.is_empty() {
            self.diagnose_undeclared_call_name(name, n.loc());
            return None;
        }
        // `f<args>(…)`: only the templates are candidates
        // ([over.match.call.general]/1 via [temp.arg.explicit]).
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        if let Some(list) = explicit {
            if adl
                && !adl_found.is_empty()
                && let Some(list) = self.by_address_fn_args(&adl_found, list, n.loc())
            {
                // Keep the ordinary found set. ADL is run again at
                // instantiation for the now-dependent call.
                let nns = self.ast.templates.expr_nns.get(ule).copied();
                let dep = self.builder().unresolved_lookup_in(
                    name,
                    &decls,
                    true,
                    nns,
                    Some(list),
                    false,
                    n.loc(),
                );
                if let Some(extra) = extra {
                    self.ast.note_unresolved_found(dep, &extra.found);
                    self.ovl.ule_found.insert(dep, extra);
                } else {
                    let found: Vec<_> = decls
                        .iter()
                        .enumerate()
                        .map(|(i, &d)| self.ast.unresolved_shadow(ule, i).unwrap_or(d))
                        .collect();
                    self.ast.note_unresolved_found(dep, &found);
                }
                if let Some(begin) = self.ast.templates.expr_begin.get(ule).copied() {
                    let _ = self.ast.templates.expr_begin.insert(dep, begin);
                }
                return Some(UnresolvedCall::Dependent(dep));
            }
            cands.retain(|&(d, _)| self.kind_of(d) == DeclKind::FunctionTemplate);
            if cands.is_empty() {
                self.diagnose_args_for_non_template(name, &decls, n.loc());
                if decls.len() == 1
                    && self.ast.written_refs.subst_keys_on()
                    && self.in_failed_attempt_scope()
                {
                    let f = extra
                        .as_ref()
                        .and_then(|x| x.found.first().copied())
                        .or_else(|| self.ast.unresolved_shadow(ule, 0))
                        .unwrap_or(decls[0]);
                    self.note_last_found(ule, f);
                }
                return None;
            }
        }
        // `(&f)(...)` / `(&S::f)(...)`: taking the address of a non-static
        // implicit-object member function forms a pointer to member, not a
        // callable function pointer ([expr.unary.op]/3, [over.call.func]):
        // exclude implicit-object members from overload resolution.
        if addr {
            cands.retain(|&(d, _)| !self.is_implicit_object_member(self.templated_or_self(d)));
        }
        let templates = cands.iter().any(|&(d, _)| self.kind_of(d) == DeclKind::FunctionTemplate);
        let plain =
            cands.iter().filter(|&&(d, _)| self.kind_of(d) != DeclKind::FunctionTemplate).count();
        let nns = self.ast.templates.expr_nns.get(ule).copied();
        if !addr && plain == 1 && !templates && !only_invalid {
            let (d, f) = cands[0];
            // A sole candidate of an unqualified (ADL) call goes through
            // overload resolution (clang `BuildOverloadedCallExpr`) whenever
            // the one-candidate shortcut would diagnose or side-effect before
            // viability is known: constrained ([over.match.viable]/3),
            // arity-non-viable ([over.match.viable]/2: avoids premature
            // deduced-return-type, deleted, deprecation, or body-instantiation
            // diagnostics before "no matching function"), undeduced return
            // type (argument conversion failures must diagnose "no matching
            // function", not "cannot be used before it is defined"), or
            // deleted (non-viable calls diagnose "no matching function", not
            // "call to deleted function"). Viable non-deleted, non-undeduced
            // single candidates keep the direct path so converting-ctor
            // attempts attach to the argument conversion rather than the
            // callee.
            let adl_needs_ovl = adl
                && (self.ast.templates.trailing_requires.get(d).is_some()
                    || !self.single_candidate_arity_viable(d, args.len())
                    || self.fn_has_undeduced_return(d)
                    || self.is_deleted_fn(d));
            // An invalid candidate (e.g. a duplicate definition of a valid
            // function, kept by `is_invalid_candidate`) still goes through
            // overload resolution rather than the one-candidate shortcut,
            // because `build_decl_ref_extra` turns an invalid function into a
            // silent recovery expr and would swallow deleted-function or
            // argument-conversion diagnostics.
            let single_invalid = self.ast.decls.get(d).has(DeclFlags::INVALID);
            if !adl_needs_ovl && !single_invalid {
                // One candidate: the direct path's conversions and
                // diagnostics are clang's for a one-candidate set.
                // In an instantiation, the entry's row names `d` only once the
                // call's arguments convert to its parameters: a candidate that
                // is not viable leaves the name unresolved, as a set of two
                // does (spec/ast.md §18.9.4).
                let parked_spec = self.ast.written_refs.take_spec_outcome(ule);
                let parked_subst = self.ast.written_refs.take_subst_pending(ule);
                let e = self.finish_overload_ref(d, f, naming, n.loc(), nns, ule, true);
                if let Some(entry) = parked_spec.map(|p| p.0).or_else(|| parked_subst.map(|p| p.0))
                {
                    self.ovl.single_specs.push(super::SingleWrittenSpec {
                        callee: e,
                        set: ule,
                        entry,
                        target: parked_spec.map(|p| p.1),
                        subst: parked_subst.map(|p| p.1),
                        func: d,
                        found: f,
                        naming,
                        name,
                        facts: None,
                    });
                }
                if !adl
                    && decls.len() == 1
                    && self.ast.decls.get(d).has(DeclFlags::INVALID)
                    && !self.invalid_by_param(d)
                {
                    // A name clang resolves without an overload set (a
                    // `DeclRefExpr` built directly) whose function became
                    // invalid when its definition was instantiated by that
                    // reference: the call is erroneous, undiagnosed.
                    return Some(UnresolvedCall::Resolved(self.recover_err(&[e], n.loc()), false));
                }
                self.ovl.adl_single = adl.then_some(e);
                return Some(UnresolvedCall::Resolved(e, adl_found.contains(&d)));
            }
        }
        if !addr
            && let ControlFlow::Break(r) =
                self.implicit_object_call(ule, &cands, naming, args, braced)
        {
            return r;
        }
        let mut set = self.begin_set(SetKind::Normal, at);
        self.defer_templates(&mut set);
        let base = self.push_call_args(&mut set, args, braced);
        for &(d, f) in &cands {
            if self.kind_of(d) == DeclKind::FunctionTemplate {
                if set.two_phase && explicit.is_none() {
                    set.deferred.push(super::defer::Deferred::Template {
                        ft: d,
                        found: f,
                        kind: CandidateKind::Function,
                        first_opts: IcsOptions::NONE,
                        loc: at,
                        poi: Some(n.loc()),
                        adl_only: adl_found.contains(&d),
                    });
                    continue;
                }
                // clang's `TemplateDeductionInfo` takes the candidate set's
                // location, the callee's begin with its nested-name-specifier
                // (`Fn->getExprLoc()`); the specialization is referenced at
                // the name.
                self.templ.deduce_poi = Some(n.loc());
                self.add_template_candidate(
                    &mut set,
                    d,
                    f,
                    explicit,
                    CandidateKind::Function,
                    IcsOptions::NONE,
                    at,
                );
                self.templ.deduce_poi = None;
            } else {
                self.add_candidate(&mut set, d, f, CandidateKind::Function, IcsOptions::NONE);
            }
            if adl_found.contains(&d)
                && let Some(c) = set.cands.last_mut()
            {
                c.adl_only = true;
            }
        }
        let out = self.resolve_set(&mut set);
        self.ovl.lists.truncate(base);
        let r = self.finish_overloaded_call(&set, out, name, at, n.loc(), naming, nns, ule, addr);
        self.end_set(set);
        self.discard_explicit_nttp_resolutions(explicit);
        if explicit.is_some() && decls.is_empty() && self.ovl.binding_get != Some(ule) {
            self.diagnose_adl_only_template_id(n.loc());
        }
        r.map(|(e, adl)| UnresolvedCall::Resolved(e, adl))
    }

    /// Whether function `f` can accept `nargs` arguments ([over.match.viable]/2).
    fn single_candidate_arity_viable(&self, f: DeclId, nargs: usize) -> bool {
        let Some(ty) = self.ast.decls.get(f).ty() else { return true };
        let Some(p) = self.ast.types.proto(ty) else { return true };
        let variadic = p.info().variadic();
        let nparams = self.ast.types.params(p).len();
        let min = self.fn_min_args(f);
        nargs >= min && (variadic || nargs <= nparams)
    }

    /// Whether function `d` still has an undeduced placeholder return type.
    fn fn_has_undeduced_return(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).ty().is_some_and(|fty| {
            self.ast.types.proto(fty).is_some_and(|p| self.contains_undeduced_auto(p.ret()))
        })
    }

    /// The call of the overloaded name `ule` (its candidates `cands`,
    /// `naming` the recorded naming class) with `args` when its object
    /// argument is the implicit `*this`, or when every candidate needs one
    /// and there is none (`Break` with the callee, `None` after
    /// diagnosing); `Continue` for a call without an object argument.
    fn implicit_object_call(
        &mut self,
        ule: ExprId,
        cands: &[(DeclId, DeclId)],
        naming: Option<DeclId>,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> ControlFlow<Option<UnresolvedCall>> {
        let (name, loc) = (self.ast.unresolved_name(ule), self.ast.exprs.get(ule).loc());
        // `f<args>(…)` / `C::f<args>(…)` naming member function templates
        // where `this` may be used: the object argument is the implicit
        // `*this` ([class.mfct.non.static]/2, [over.match.funcs]/4), as
        // for the non-template name (`implicit_member_overload`), so the
        // implicit object parameters rank the candidates
        // (spec/sema-overload.md §2.3).
        let explicit = self.ast.templates.expr_targs.get(ule).copied();
        let nns = self.ast.templates.expr_nns.get(ule).copied();
        if explicit.is_some()
            && let Some(e) =
                self.implicit_member_template_id(name, cands, naming, nns, explicit, loc)
        {
            self.keep_template_id_end(ule, e);
            let Some(x) = self.member_overload(e) else {
                // `this` is type-dependent: resolved at instantiation.
                return ControlFlow::Break(Some(UnresolvedCall::Dependent(e)));
            };
            self.retarget_written_ref(ule, x);
            // The access ends at the template-id's `>`, as the member it
            // resolves to does.
            self.keep_template_id_end(ule, x);
            return ControlFlow::Break(
                self.resolve_member_call(e, args, braced)
                    .map(|r| UnresolvedCall::Resolved(r, false)),
            );
        }
        if self.lacks_implicit_object(cands) {
            // [expr.prim.id.general]/3, [over.match.call.general]/2.2:
            // every candidate needs an object and no `this` may be used
            // (a static member function, an unrelated class) — clang's
            // `IMA_Error_StaticContext` / `IMA_Error_Unrelated`, diagnosed
            // before overload resolution, also in an unevaluated operand.
            self.error(DiagId::sema_member_call_without_object, loc);
            return ControlFlow::Break(None);
        }
        ControlFlow::Continue(())
    }

    /// A call `f<args>(…)` whose `f` ordinary lookup did not find (only
    /// argument-dependent lookup found its templates, [temp.names]/3) is
    /// a C++20 feature: before C++20 clang's `ext_adl_only_template_id`
    /// at the name, after the call's own diagnostics (`ActOnCallExpr`);
    /// from C++20 its `-Wpre-c++20-compat` counterpart
    /// (`warn_cxx17_compat_adl_only_template_id`, off by default).
    pub(crate) fn diagnose_adl_only_template_id(&mut self, loc: Loc) {
        let id = if self.std < kiln_lex::Std::Cxx20 {
            DiagId::sema_ext_adl_only_template_id
        } else {
            DiagId::sema_cxx17_compat_adl_only_template_id
        };
        let w = self.diag(id, loc).per_instantiation();
        self.emit(w);
    }

    /// Adds function template `ft` (found as `found`) to `set`: its
    /// specialization deduced from the set's arguments (§6.1,
    /// spec/sema-overload.md §2.3), else a non-viable candidate that
    /// keeps the deduction failure for its note (§10.4).
    #[allow(clippy::too_many_arguments, reason = "add_candidate's parts and the template's")]
    pub(crate) fn add_template_candidate_body(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        explicit: Option<kiln_ast::ids::ArgListId>,
        kind: CandidateKind,
        first_opts: IcsOptions,
        loc: Loc,
    ) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("add_template_candidate");
        // A non-member operator template's first parameter takes the
        // object operand ([over.match.oper]/2), as does an explicit
        // object parameter ([over.match.funcs.general]/4).
        let pattern = self.templated_function(ft).unwrap_or(ft);
        let oper_fn = set.oper && kind == CandidateKind::Function;
        let lead = (oper_fn || self.has_explicit_object(pattern)) && set.object.is_some();
        // The deduction's failure before it substitutes anything (an
        // invalid template, too few arguments): the same failure, without
        // the argument lists (WP-657).
        #[cfg(feature = "op-stats")]
        let frame = crate::templ::deduce_stats::cand_begin();
        if let Some(tdk) = self.deduce_call_prefail(ft, set.args.len() + usize::from(lead)) {
            #[cfg(feature = "op-stats")]
            crate::templ::deduce_stats::prefiltered(tdk);
            match tdk {
                // No candidate (as `add_template_candidate_with`).
                crate::templ::deduce::Tdk::Invalid => {}
                // The failure is formed only if the arity check of
                // `add_candidate` leaves the candidate viable.
                crate::templ::deduce::Tdk::TooFewArguments => self.add_arity_failed_candidate(
                    set,
                    ft,
                    found,
                    kind,
                    first_opts,
                    pattern,
                    |s| s.deduce_head_failure(s.ast.first(ft), tdk, loc),
                ),
                _ => {
                    let fail = self.deduce_head_failure(self.ast.first(ft), tdk, loc);
                    self.add_template_candidate_with(
                        set,
                        ft,
                        found,
                        kind,
                        first_opts,
                        pattern,
                        lead,
                        Err(fail),
                    );
                }
            }
            #[cfg(feature = "op-stats")]
            crate::templ::deduce_stats::cand_end(&frame, tdk);
            return;
        }
        // Each argument's conversion options, as `add_candidate` gives
        // them, for the non-dependent parameters deduction checks. The
        // buffers are reused across candidates (a deduction may resolve
        // calls of its own, so one pair per nesting level).
        let (mut args, mut opts) = self.cand_scratch.args.pop().unwrap_or_default();
        args.clear();
        opts.clear();
        if lead && let Some(o) = set.object {
            args.push(o);
            opts.push(if oper_fn {
                first_opts.with(IcsOptions::CANDIDATE_ARG)
            } else {
                IcsOptions::NONE
            });
        }
        args.extend_from_slice(&set.args);
        for i in 0..set.args.len() {
            let o = if i == 0 && !oper_fn { first_opts } else { IcsOptions::NONE };
            opts.push(o.with(IcsOptions::CANDIDATE_ARG));
        }
        let mark = self.ovl.nondep_ics.len();
        let r = self
            .with_enable_if_loc(Loc::INVALID, |s| s.deduce_call(ft, explicit, &args, &opts, loc));
        self.cand_scratch.args.push((args, opts));
        #[cfg(feature = "op-stats")]
        let tdk = r.as_ref().map_or_else(|f| f.tdk, |_| crate::templ::deduce::Tdk::Success);
        self.add_template_candidate_with(set, ft, found, kind, first_opts, pattern, lead, r);
        self.ovl.nondep_ics.truncate(mark);
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::cand_end(&frame, tdk);
    }

    /// [`Self::add_template_candidate`] with the deduction's result `r`.
    #[allow(clippy::too_many_arguments, reason = "add_template_candidate's state")]
    fn add_template_candidate_with(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        kind: CandidateKind,
        first_opts: IcsOptions,
        pattern: DeclId,
        lead: bool,
        r: Result<DeclId, Box<crate::templ::deduce_call::DeductionFailure>>,
    ) {
        match r {
            Ok(spec) => {
                let nondep = self.templ.explicit_nondep;
                self.add_candidate(set, spec, found, kind, first_opts);
                if let Some(c) = set.cands.last_mut() {
                    c.template = Some(ft);
                    c.explicit_nondep = nondep;
                }
            }
            Err(fail) => {
                use crate::templ::deduce::Tdk;
                if fail.tdk == Tdk::Invalid {
                    // An invalid template is no candidate at all: the
                    // call finds no match and the template is not noted
                    // (clang `TemplateDeductionResult::Invalid`).
                    return;
                }
                if let Some((i, x)) = fail.bad {
                    // A non-dependent parameter's bad conversion, found
                    // before the specialization was formed: reported as
                    // the template's bad conversion (clang
                    // `ovl_fail_bad_conversion`), in `add_candidate`'s
                    // sequence slots.
                    self.ovl.stats.candidates += 1;
                    let mut c = self.new_candidate(pattern, found, kind);
                    let (slot, arg) = if lead {
                        (
                            i,
                            i.checked_sub(1)
                                .map_or(u16::MAX, |a| u16::try_from(a).unwrap_or(u16::MAX)),
                        )
                    } else {
                        (
                            i + usize::from(set.object.is_some()),
                            u16::try_from(i).unwrap_or(u16::MAX),
                        )
                    };
                    let start = u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
                    set.ics.extend(std::iter::repeat_n(Ics::Ellipsis, slot));
                    set.ics.push(x);
                    c.ics = start..u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
                    c.template = Some(ft);
                    c.viable = false;
                    c.failure = super::CandidateFailure::BadConversion { arg };
                    set.cands.push(c);
                    return;
                }
                if matches!(fail.tdk, Tdk::TooManyArguments | Tdk::TooFewArguments) {
                    self.add_arity_failed_candidate(
                        set,
                        ft,
                        found,
                        kind,
                        first_opts,
                        pattern,
                        |_| fail,
                    );
                    return;
                }
                self.ovl.stats.candidates += 1;
                let mut c = self.new_candidate(pattern, found, kind);
                let start = u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
                c.ics = start..start;
                c.template = Some(ft);
                c.viable = false;
                c.failure = super::CandidateFailure::BadDeduction;
                c.deduction = Some(fail);
                set.cands.push(c);
            }
        }
    }

    /// The candidate of a template whose deduction failed on the call's
    /// arity: the pattern as a candidate, so that its own arity check
    /// gives the note; the deduction's failure (`fail`) only when that
    /// check passes.
    #[allow(clippy::too_many_arguments, reason = "add_template_candidate's state")]
    fn add_arity_failed_candidate(
        &mut self,
        set: &mut OverloadCandidateSet,
        ft: DeclId,
        found: DeclId,
        kind: CandidateKind,
        first_opts: IcsOptions,
        pattern: DeclId,
        fail: impl FnOnce(&Self) -> Box<crate::templ::deduce_call::DeductionFailure>,
    ) {
        self.add_candidate(set, pattern, found, kind, first_opts);
        if let Some(c) = set.cands.last_mut() {
            c.template = Some(ft);
            if c.viable {
                c.viable = false;
                c.failure = super::CandidateFailure::BadDeduction;
                c.deduction = Some(fail(self));
            }
        }
    }

    /// Adds the call arguments `args` (`braced` the braced-init-list ones)
    /// to `set`; returns the mark to truncate `ovl.lists` back to.
    pub(crate) fn push_call_args(
        &mut self,
        set: &mut OverloadCandidateSet,
        args: &[ExprId],
        braced: &[Option<InitList>],
    ) -> usize {
        let base = self.ovl.lists.len();
        for (i, &a) in args.iter().enumerate() {
            match braced.get(i).and_then(Option::as_ref) {
                Some(l) => {
                    let idx = u32::try_from(self.ovl.lists.len()).unwrap_or(u32::MAX);
                    self.ovl.lists.push(l.clone());
                    set.args.push(ArgInfo {
                        list: Some(idx),
                        ..ArgInfo::of_type(QualType::VOID, ValueCategory::PRValue)
                    });
                }
                None => set.args.push(self.arg_info(a)),
            }
        }
        base
    }

    #[allow(clippy::too_many_arguments, reason = "the call's parts")]
    fn finish_overloaded_call(
        &mut self,
        set: &OverloadCandidateSet,
        out: OvlOutcome,
        name: DeclName,
        at: Loc,
        loc: Loc,
        naming: Option<DeclId>,
        nns: Option<kiln_ast::NnsId>,
        ule: ExprId,
        addr: bool,
    ) -> Option<(ExprId, bool)> {
        let b = self.call_winner(set, out, name, at, loc, false)?;
        let c = set.cand(b);
        let (d, f, adl_only) = (c.func(), c.found, c.adl_only);
        let saved = std::mem::replace(&mut self.address_operand, addr);
        let r = self.finish_overload_ref(d, f, naming, loc, nns, ule, false);
        self.address_operand = saved;
        Some((r, adl_only))
    }

    /// The best viable candidate of the call set `set` of the function
    /// named `name` (`member`: a member function call), or `None` after
    /// diagnosing the failure at `at` (§9.1; `loc` the name, for the
    /// unimplemented-feature reports).
    pub(crate) fn call_winner(
        &mut self,
        set: &OverloadCandidateSet,
        out: OvlOutcome,
        name: DeclName,
        at: Loc,
        loc: Loc,
        member: bool,
    ) -> Option<u32> {
        let text = self.decl_name_str(name);
        if !matches!(out, OvlOutcome::Success(_)) {
            let ty = self.recovery_type(set, out);
            self.note_call_recovery(ty);
        }
        let (id, ambiguous) = match out {
            OvlOutcome::Success(b) => return Some(b),
            OvlOutcome::Deleted(b) => {
                let d = set.cand(b).func();
                // A dependent call resolving to the rejected declaration
                // remains erroneous without repeating its deletion error.
                if !self.inst.stack.is_empty() && self.is_recovered_deleted_redeclaration(d) {
                    return None;
                }
                // clang names the lookup name (`ULE->getName()`), not the
                // selected specialization: 'show', not 'show<int>'.
                let (id, shown) = if member {
                    (DiagId::sema_ovl_deleted_member_call, text)
                } else {
                    (DiagId::sema_call_deleted_function, format!("'{text}'"))
                };
                let msg = self.diag(id, at).arg(shown).arg(self.delete_message_suffix(d));
                // The written name of the callee (spec/diag.md §10.6).
                let role = if member { SubjectRole::Member } else { SubjectRole::Callee };
                let msg = self.about_name(msg, role, loc, Some(d), name);
                let msg = self.with_ovl_notes(msg, set, false);
                self.emit(msg);
                return None;
            }
            OvlOutcome::NoViable if member => {
                (DiagId::sema_ovl_no_viable_member_function_in_call, false)
            }
            OvlOutcome::NoViable => (DiagId::sema_ovl_no_viable_function_in_call, false),
            OvlOutcome::Ambiguous if member => (DiagId::sema_ovl_ambiguous_member_call, true),
            OvlOutcome::Ambiguous => (DiagId::sema_ovl_ambiguous_call, true),
        };
        // clang `<< Fn->getSourceRange()`: the callee's name.
        let range = kiln_source::Span::new(at, self.token_end(loc).unwrap_or(loc));
        let msg = self.diag(id, at).arg(text).range(range);
        let role = if member { SubjectRole::Member } else { SubjectRole::Callee };
        let msg = self.about_name(msg, role, loc, None, name);
        let msg = self.with_ovl_notes(msg, set, ambiguous);
        self.emit(msg);
        None
    }

    /// Whether declaration `d` is invalid as a lookup / overload candidate:
    /// clang `LookupResult::resolveKind` drops declarations whose canonical
    /// declaration is invalid (unless none are valid), whereas an invalid
    /// redefinition of an already-valid function (whose `ast.first(d)` is
    /// valid, e.g. a duplicate body or `= delete`) stays in the overload set
    /// and appears in candidate notes.
    pub(crate) fn is_invalid_candidate(&self, d: DeclId) -> bool {
        let n = self.ast.decls.get(d);
        if !n.has(DeclFlags::INVALID) {
            return false;
        }
        !n.kind().is_function() || self.ast.decls.get(self.ast.first(d)).has(DeclFlags::INVALID)
    }

    /// The type of clang's `RecoveryExpr` for the failed call of `set`
    /// (`chooseRecoveryType`): the return type of the best candidate,
    /// else the one return type of the viable candidates, else of all
    /// candidates; `None` when they differ (a type-dependent recovery).
    fn recovery_type(&self, set: &OverloadCandidateSet, out: OvlOutcome) -> Option<QualType> {
        let ret = |c: &super::Candidate| -> Option<QualType> {
            let d = c.decl?;
            if self.is_invalid_candidate(d) {
                return None;
            }
            let t = self.ast.decls.get(d).ty()?;
            self.ast
                .types
                .proto_of(self.ast.types.canonical(t).ty())
                .map(kiln_ast::types::FuncProto::ret)
        };
        // `None`: no candidate seen; `Some(None)`: they differ.
        let pick = |cands: &mut dyn Iterator<Item = &super::Candidate>| {
            let mut r: Option<Option<QualType>> = None;
            for t in cands.filter_map(&ret) {
                let t = self.ast.types.canonical(t);
                r = match r {
                    None => Some(Some(t)),
                    Some(Some(u)) if u == t => Some(Some(t)),
                    Some(_) => Some(None),
                };
            }
            r
        };
        let best = match out {
            OvlOutcome::Deleted(b) => ret(set.cand(b)).map(|t| Some(self.ast.types.canonical(t))),
            _ => None,
        };
        let r = best
            .or_else(|| pick(&mut set.cands.iter().filter(|c| c.viable)))
            .or_else(|| pick(&mut set.cands.iter()))
            .flatten()?;
        (!self.is_dependent_type(r) && self.contained_placeholder(r).is_none()).then_some(r)
    }

    /// The `DeclRefExpr` naming the selected function `d` (found as
    /// `found`) at `loc`, with the access check of a class member found by
    /// lookup in `naming`. `single`: the only candidate, whose use as a
    /// deleted function the call diagnoses.
    #[allow(clippy::too_many_arguments, reason = "the reference's parts")]
    pub(crate) fn finish_overload_ref(
        &mut self,
        d: DeclId,
        found: DeclId,
        naming: Option<DeclId>,
        loc: Loc,
        nns: Option<kiln_ast::NnsId>,
        ule: ExprId,
        single: bool,
    ) -> ExprId {
        self.resolve_written_ref(ule, d, Some(found), naming);
        let explicit_targs = self.ast.templates.expr_targs.get(ule).copied();
        if explicit_targs.is_some() {
            self.commit_explicit_nttp_resolutions(explicit_targs, d);
        }
        let instance = self.is_class_member_ref(d);
        if let Some(naming) = naming {
            // [class.access.base]/5: the object is `*this` for an
            // implicit member access; `&C::f` has none ([class.protected]:
            // forming a pointer to member).
            let object = if instance && !(self.address_operand && nns.is_some()) {
                self.implicit_object_class(d)
            } else {
                None
            };
            self.check_member_access(found, naming, object, loc);
        }
        let shadow = (found != d).then_some(found);
        if instance {
            // A non-static member without an object: `&C::f`, or "call to
            // non-static member function without an object argument".
            let e = self.implicit_member_ref_targs(d, loc, shadow, nns, explicit_targs);
            // The explicit template arguments written on the name
            // (`pick<X>()` through an implicit `this`, or `&C::mt<X>` as a
            // pointer to member) stay on the reference, so an instantiation
            // names the specialization again with them ([temp.arg.explicit]/1).
            if let Some(targs) = explicit_targs {
                match self.ast.exprs.get(e).kind() {
                    ExprKind::MemberExpr => self.keep_member_template_args(e, targs),
                    ExprKind::DeclRefExpr => self.note_folded_template_args(targs, loc),
                    _ => self.discard_resolved_nttp_exprs_in_list(targs),
                }
            }
            self.keep_template_id_end(ule, e);
            return e;
        }
        // The only candidate's constraints first ([expr.prim.id.general]/4,
        // clang `DiagnoseUseOfDecl` before `BuildDeclRefExpr`): a function
        // whose constraints are not satisfied is never needed, so its
        // deferred *noexcept-specifier* is not instantiated
        // ([temp.inst]/14).
        if single && self.diagnose_unsatisfied_use(d, loc) {
            if let Some(targs) = explicit_targs {
                self.discard_resolved_nttp_exprs_in_list(targs);
            }
            return self.recover_err(&[], loc);
        }
        // clang `FixOverloadedFunctionReference`: the explicit template
        // arguments written on the name (`ok<int>(0)`) stay on the
        // reference, so a printed requirement shows them.
        let targs = explicit_targs.map(|l| self.resolved_written_arg_list_id(l));
        let e = if targs.is_some() && self.kind_of(d).is_function() {
            let extra = kiln_ast::expr::DeclRefExtra {
                qualifier: nns,
                template_args: targs,
                found_decl: shadow,
            };
            self.build_decl_ref_extra(d, loc, Some(extra))
        } else {
            self.build_decl_ref_qualified(d, loc, shadow, nns)
        };
        if let Some(&b) = self.ast.templates.expr_begin.get(ule)
            && b != loc
            && self.ast.exprs.get(e).kind() == ExprKind::DeclRefExpr
        {
            let _ = self.ast.templates.expr_begin.insert(e, b);
        }
        self.keep_template_id_end(ule, e);
        if single {
            self.note_function_name_use(d, e, loc, nns.is_none());
            if nns.is_none() {
                self.act_on_deleted_callee(e, false, false);
            }
        }
        e
    }

    /// The last token of the name `ule` (a template-id's `>`, an
    /// operator name's last token), kept on the reference `e` resolved
    /// from it (clang's `getEndLoc` of the reference), and the
    /// qualifier's begin of a name through an implicit `this` or of a
    /// qualified overload set (spec/ast.md §21).
    pub(crate) fn keep_template_id_end(&mut self, ule: ExprId, e: ExprId) {
        let kind = self.ast.exprs.get(e).kind();
        if !matches!(
            kind,
            ExprKind::DeclRefExpr | ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr
        ) {
            return;
        }
        if let Some(end) = self.ast.exprs.end_loc(ule) {
            self.set_template_id_end(e, end);
        }
        if let Some(ty) = self.ast.exprs.conv_written_type(ule) {
            self.note_conv_written_type(e, ty);
        }
        // Also a `DeclRefExpr`: `&B::f` of an overloaded member, or a
        // static member template's specialization `B::s<0>` named through
        // an implicit `this`, begins at `B` (clang's qualified
        // `DeclRefExpr`).
        if matches!(
            self.ast.exprs.get(ule).kind(),
            ExprKind::MemberExpr | ExprKind::UnresolvedLookupExpr
        ) && let Some(&b) = self.ast.templates.expr_begin.get(ule)
            && self.ast.templates.expr_begin.get(e).is_none()
        {
            let _ = self.ast.templates.expr_begin.insert(e, b);
        }
    }
}
