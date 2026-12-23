//! clang's `DefaultedComparisonAnalyzer`: whether a defaulted comparison
//! is deleted, whether it is `constexpr`, and the common comparison
//! category of a defaulted `operator<=>` ([class.compare.default]/2,
//! [class.eq]/2, [class.spaceship]/1–2, [class.compare.secondary]/2), with
//! the notes explaining a deletion.

use kiln_ast::class::CmpCategory;
use kiln_ast::decl::{ConstexprKind, Defaulted, DefinitionBits, FieldData, FnSpec, TagKind};
use kiln_ast::expr::{BinaryOp, ValueCategory};
use kiln_ast::names::OverloadedOperator as OO;
use kiln_ast::types::Quals;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use super::CmpKind;
use crate::Sema;
use crate::class::special::SynthKind;
use crate::overload::ics::Ics;
use crate::overload::oper::{EqResult, OperForm, binary_of};
use crate::overload::{CandidateKind, OverloadCandidateSet, OvlOutcome, Rewrite};
use crate::scope::{Scope, ScopeKind};

/// The result of analyzing a defaulted comparison (clang
/// `DefaultedComparisonAnalyzer::Result`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CmpAnalysis {
    /// Defined as deleted.
    pub deleted: bool,
    /// Every comparison it performs calls a `constexpr` function (or a
    /// built-in operator).
    pub constexpr: bool,
    /// The common comparison category (a defaulted `<=>` with return type
    /// `auto`).
    pub category: CmpCategory,
}

impl CmpAnalysis {
    const OK: CmpAnalysis =
        CmpAnalysis { deleted: false, constexpr: true, category: CmpCategory::Strong };
    const DELETED: CmpAnalysis =
        CmpAnalysis { deleted: true, constexpr: true, category: CmpCategory::Strong };

    /// Merges `r` in; true once deleted (clang `Result::add`).
    fn add(&mut self, r: CmpAnalysis) -> bool {
        self.deleted |= r.deleted;
        self.constexpr &= r.constexpr;
        self.category = self.category.min(r.category);
        self.deleted
    }
}

/// What an analysis of a defaulted comparison is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CmpPass {
    /// Its declaration: the selected operators. Whether the result of a
    /// secondary comparison's operator is usable waits for the first use
    /// ([`Sema::settle_secondary_cmp`]).
    Declared,
    /// A comparison defined where it is declared: that result too.
    Defined,
    /// The first use of a secondary comparison already declared: the
    /// result; its rows are recorded.
    Used,
    /// The notes explaining a deletion.
    Explain,
}

/// A subobject compared (clang `DefaultedComparisonSubobject`): the
/// `{0:|member |base class }` select, its diagnostic argument and
/// location.
#[derive(Clone)]
struct Subobj {
    kind: u8,
    decl: String,
    loc: Loc,
}

/// The state of one analysis.
struct Cx {
    f: DeclId,
    k: CmpKind,
    rd: DeclId,
    from: DeclId,
    /// What it is for. The rewritten candidate's result is checked too
    /// ([`Sema::unusable_result`]) unless [`CmpPass::Declared`]; rows and
    /// attempts of the selections are recorded unless [`CmpPass::Used`].
    pass: CmpPass,
    diagnose: bool,
    /// clang's `ExplainConstexpr`: the notes for the first callee that is
    /// not `constexpr` (and no deletion notes).
    explain_constexpr: bool,
    notes: Vec<Diag>,
    floc: Loc,
    /// The name of `f` (`operator==`), unquoted.
    fname: String,
    /// Current 0-based subobject ordinal for §18.15 `DefaultedCmpMember`.
    subobj_index: u32,
    /// Buffered token-less selections (committed iff the comparison is not deleted).
    recorded: Vec<kiln_ast::written_refs::TokenLessSelection>,
    /// Selection attempts collected per subobject ordinal (WP-4790 D8).
    attempts: Vec<(u32, crate::written_keys::AttemptBuf)>,
    /// Whether a subobject comparison looked up non-member operators,
    /// which a deletion leaves without a row (WP-5437).
    looked_up: bool,
}

impl Sema<'_, '_> {
    /// Analyzes defaulted comparison `f` (kind `k`) of class `rd`, its
    /// subobject comparisons resolved as in context `from` (for access),
    /// for `pass`; the notes when it explains a deletion.
    pub(crate) fn analyze_cmp(
        &mut self,
        f: DeclId,
        k: CmpKind,
        rd: DeclId,
        from: DeclId,
        pass: CmpPass,
    ) -> (CmpAnalysis, Vec<Diag>) {
        let diagnose = pass == CmpPass::Explain;
        let first = self.ast.first(f);
        let saved = self.special.cmp.exclude.replace((first, self.ctx));
        let floc = self.ast.decls.get(f).loc();
        let fname = self.decl_name(f);
        let mut cx = Cx {
            f,
            k,
            rd,
            from,
            pass,
            diagnose,
            explain_constexpr: false,
            notes: Vec::new(),
            floc,
            fname,
            subobj_index: 0,
            recorded: Vec::new(),
            attempts: Vec::new(),
            looked_up: false,
        };
        let r = self.analyze_top(&mut cx);
        self.special.cmp.exclude = saved;
        if r.deleted && !diagnose && cx.looked_up && self.records_written_refs() {
            self.note_token_less_cmp_lookups(f);
        }
        if !r.deleted && pass != CmpPass::Used && !diagnose && self.records_written_refs() {
            for row in cx.recorded {
                let row_idx = row.index;
                if let Some(tl_id) = self.ast.written_refs.push_token_less(row) {
                    self.record_cmp_member_row(f, row_idx, tl_id);
                }
            }
        }
        for (idx, attempts) in cx.attempts {
            if pass != CmpPass::Used || r.deleted {
                self.attach_cmp_attempts(f, Some(idx), attempts);
            } else {
                // The body, built next, makes the same selections.
                self.recycle_attempt_vec(attempts);
            }
        }
        (r, cx.notes)
    }

    /// The notes explaining why defaulted comparison `f` is not
    /// `constexpr` (clang `DefaultedComparisonAnalyzer::ExplainConstexpr`):
    /// the subobject and the declaration of the first non-`constexpr`
    /// function it calls.
    pub(crate) fn explain_cmp_not_constexpr(
        &mut self,
        f: DeclId,
        k: CmpKind,
        rd: DeclId,
        from: DeclId,
    ) -> Vec<Diag> {
        let first = self.ast.first(f);
        let saved = self.special.cmp.exclude.replace((first, self.ctx));
        let floc = self.ast.decls.get(f).loc();
        let fname = self.decl_name(f);
        let mut cx = Cx {
            f,
            k,
            rd,
            from,
            pass: CmpPass::Declared,
            diagnose: false,
            explain_constexpr: true,
            notes: Vec::new(),
            floc,
            fname,
            subobj_index: 0,
            recorded: Vec::new(),
            attempts: Vec::new(),
            looked_up: false,
        };
        let _ = self.analyze_top(&mut cx);
        self.special.cmp.exclude = saved;
        for (idx, attempts) in cx.attempts {
            self.attach_cmp_attempts(f, Some(idx), attempts);
        }
        cx.notes
    }

    fn collect_cmp_subobj_attempts(
        &mut self,
        cx: &mut Cx,
        body: impl FnOnce(&mut Self, &mut Cx) -> CmpAnalysis,
    ) -> CmpAnalysis {
        let expr_mark = self.ast.exprs.len();
        let collecting = self.push_attempt_collector();
        let r = body(self, cx);
        let mut attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        if self.ast.written_refs.subst_keys_on() {
            self.drain_expr_attempts_since(expr_mark, &mut attempts);
        }
        if attempts.is_empty() {
            self.recycle_attempt_vec(attempts);
        } else {
            cx.attempts.push((cx.subobj_index, attempts));
        }
        r
    }

    fn analyze_top(&mut self, cx: &mut Cx) -> CmpAnalysis {
        let rd = cx.rd;
        let is_union = self.ast.decls.record(rd).is_some_and(|x| x.tag == TagKind::Union);
        if cx.k.is_primary() && self.defn_bits(rd).contains(DefinitionBits::HAS_VARIANT_MEMBERS) {
            if cx.diagnose {
                let d = self
                    .diag(DiagId::note_defaulted_cmp_union, cx.floc)
                    .arg(&cx.fname)
                    .arg(u8::from(is_union))
                    .arg(self.decl_arg(rd));
                cx.notes.push(d);
            }
            return CmpAnalysis::DELETED;
        }
        let params = self.param_decls(cx.f);
        let Some(&last) = params.last() else { return CmpAnalysis::DELETED };
        let pty = self.ast.decls.get(last).ty().unwrap_or(QualType::ERROR);
        let plval = self.non_reference(pty);
        let mut res = CmpAnalysis::OK;
        if cx.k.is_primary() {
            let quals = self.ast.types.effective_quals(plval);
            self.visit_subobjects(cx, &mut res, rd, quals);
        } else {
            let sub = Subobj { kind: 0, decl: self.decl_arg(rd), loc: cx.floc };
            let r = self.collect_cmp_subobj_attempts(cx, |s, cx| s.visit_expanded(cx, plval, &sub));
            let _ = res.add(r);
        }
        res
    }

    /// clang `visitSubobjects`: the direct bases in declaration order, then
    /// the non-static data members ([class.compare.default]/5);
    /// true once deleted.
    fn visit_subobjects(
        &mut self,
        cx: &mut Cx,
        res: &mut CmpAnalysis,
        record: DeclId,
        quals: Quals,
    ) -> bool {
        let bases: Vec<(QualType, Loc)> =
            self.ast.decls.bases(record, &self.ast.lists).map(|b| (b.ty, b.loc)).collect();
        for (bty, bloc) in bases {
            let t = self.ast.types.qualify(bty, quals);
            let decl = match self.ast.types.as_record(bty) {
                Some(b) => self.decl_arg(b),
                None => self.ty_arg(bty),
            };
            let sub = Subobj { kind: 2, decl, loc: bloc };
            let r = self.collect_cmp_subobj_attempts(cx, |s, cx| s.visit_subobject(cx, t, &sub));
            cx.subobj_index += 1;
            if res.add(r) {
                return true;
            }
        }
        let fields: Vec<DeclId> = self
            .ast
            .decls
            .members(record)
            .filter(|&m| self.ast.decls.get(m).kind() == kiln_ast::decl::DeclKind::Field)
            .collect();
        for fd in fields {
            let data = self.ast.decls.field(fd).copied();
            let n = self.ast.decls.get(fd);
            let fty = n.ty().unwrap_or(QualType::ERROR);
            if data.is_some_and(|x| x.bit_width.is_some()) && n.name().is_empty() {
                continue;
            }
            if let Some(anon) = self.ast.types.as_record(fty)
                && self.defn_bits(anon).contains(DefinitionBits::ANONYMOUS)
            {
                let anon = self.class_def(anon);
                if self.visit_subobjects(cx, res, anon, quals) {
                    return true;
                }
                continue;
            }
            let mut q = quals;
            if data.is_some_and(|x| x.flags & FieldData::MUTABLE != 0) {
                q = Quals::from_bits(q.bits() & !Quals::CONST.bits());
            }
            let t = self.ast.types.qualify(fty, q);
            let sub = Subobj { kind: 1, decl: self.decl_arg(fd), loc: n.loc() };
            let r = self.collect_cmp_subobj_attempts(cx, |s, cx| s.visit_subobject(cx, t, &sub));
            cx.subobj_index += 1;
            if res.add(r) {
                return true;
            }
        }
        false
    }

    /// clang `visitSubobject`: an array is expanded to its elements
    /// ([class.compare.default]/6).
    fn visit_subobject(&mut self, cx: &mut Cx, t: QualType, sub: &Subobj) -> CmpAnalysis {
        let mut t = t;
        for _ in 0..64 {
            if self.ast.types.array_size(t).is_none() {
                break;
            }
            let q = self.ast.types.effective_quals(t);
            let Some(e) = self.ast.types.element(t) else { break };
            t = self.ast.types.qualify(e, q);
        }
        self.visit_expanded(cx, t, sub)
    }

    /// clang `visitExpandedSubobject`: `xi @ xi` for an lvalue `xi` of
    /// type `t` ([class.compare.default]/2: a reference member deletes).
    fn visit_expanded(&mut self, cx: &mut Cx, t: QualType, sub: &Subobj) -> CmpAnalysis {
        if self.ast.types.is_reference(t) {
            if cx.diagnose {
                let d = self
                    .diag(DiagId::note_defaulted_cmp_ref_member, sub.loc)
                    .arg(&cx.fname)
                    .arg(self.decl_arg(cx.rd));
                cx.notes.push(d);
            }
            return CmpAnalysis::DELETED;
        }
        let xi = self.builder().opaque_value_of(t, ValueCategory::LValue, cx.floc);
        let Some(op) = self.fn_operator(cx.f) else { return CmpAnalysis::DELETED };
        self.visit_binary(cx, op, xi, sub, None)
    }

    /// clang `visitBinaryOperator`: resolves `xi op xi` (without
    /// rewritten candidates when synthesizing `<=>` from `==` and `<`,
    /// whose `<=>` candidate set is `ss`).
    #[allow(clippy::too_many_lines, reason = "each overload resolution outcome, as clang")]
    fn visit_binary(
        &mut self,
        cx: &mut Cx,
        op: OO,
        xi: ExprId,
        sub: &Subobj,
        ss: Option<&OverloadCandidateSet>,
    ) -> CmpAnalysis {
        let Some(bop) = binary_of(op) else { return CmpAnalysis::DELETED };
        let t = self.ety(xi);
        let arg_class = self.ast.types.as_record(t);
        let overloadable = arg_class.is_some() || self.ast.types.as_enum(t).is_some();
        cx.looked_up |= overloadable;
        let (mut set, out, _, reversible) = self.oper_set(
            OperForm::Binary(bop),
            op,
            &[xi, xi],
            &[None, None],
            2,
            cx.floc,
            ss.is_none(),
            overloadable,
        );
        let secondary = !cx.k.is_primary();
        let mut r = CmpAnalysis::OK;
        match out {
            OvlOutcome::Success(c) => {
                let cand = set.cand(c).clone();
                if secondary && cand.rewrite == Rewrite::None {
                    if cx.diagnose {
                        if let Some(fd) = cand.decl {
                            let d = self
                                .diag(
                                    DiagId::note_defaulted_cmp_not_rewritten_callee,
                                    self.ast.decls.get(fd).loc(),
                                )
                                .arg(&cx.fname);
                            cx.notes.push(d);
                        } else if let Some(Ics::UserDefined(u)) = set.ics_of(c).first()
                            && let Some(conv) = u.found.or(u.func)
                        {
                            let d = self
                                .diag(
                                    DiagId::note_defaulted_cmp_not_rewritten_conversion,
                                    self.ast.decls.get(conv).loc(),
                                )
                                .arg(&cx.fname);
                            cx.notes.push(d);
                        }
                    }
                    self.end_set(set);
                    return CmpAnalysis::DELETED;
                }
                // [over.match.best]: an operator ambiguous with its own
                // reversed form, which a written comparison tolerates with
                // -Wambiguous-reversed-operator, leaves no usable candidate.
                if secondary && reversible {
                    let with = self.tolerated_ambiguity(&set, c);
                    if !with.is_empty() {
                        for x in with.into_iter().chain([c]) {
                            set.cands[x as usize].ambiguous_mark = true;
                        }
                        self.note_ambiguous_cmp(cx, op, sub, &mut set);
                        self.end_set(set);
                        return CmpAnalysis::DELETED;
                    }
                }
                if let Some(ac) = arg_class
                    && cand.kind != CandidateKind::Builtin
                    && self.declaring_class(cand.found).is_some()
                {
                    let object = if sub.kind == 1 { ac } else { cx.rd };
                    let callee_name = cand.decl.map(|d| self.decl_name(d)).unwrap_or_default();
                    let fname = cx.fname.clone();
                    let (kind, decl) = (sub.kind, sub.decl.clone());
                    let loc = sub.loc;
                    // clang appends the declaring class of the callee.
                    let owner = cand
                        .decl
                        .and_then(|d| self.declaring_class(d))
                        .or_else(|| self.declaring_class(cand.found))
                        .unwrap_or(ac);
                    let ac_arg = self.decl_arg(owner);
                    if let Some(d) =
                        self.cmp_member_access(cand.found, ac, object, cx.from, |s, prot| {
                            s.diag(DiagId::note_defaulted_cmp_inaccessible, loc)
                                .arg(&fname)
                                .arg(u8::from(prot))
                                .arg(&callee_name)
                                // The template's last branch is the member
                                // one (spec/diag.md §2.2 renders it).
                                .arg(match kind {
                                    1 => 2u8,
                                    2 => 1,
                                    k => k,
                                })
                                .arg(&ac_arg)
                                .arg(&decl)
                        })
                    {
                        if cx.diagnose {
                            cx.notes.push(d);
                        }
                        self.end_set(set);
                        return CmpAnalysis::DELETED;
                    }
                }
                if cx.pass != CmpPass::Declared
                    && secondary
                    && let Some(fd) = cand.decl
                    && let Some((text, why)) =
                        self.unusable_result(cx.f, cx.k, op, fd, cand.rewrite.is_reversed())
                {
                    if cx.diagnose {
                        let id = if why.is_some() {
                            DiagId::note_requirement_would_be_invalid
                        } else {
                            DiagId::note_requirement_would_be_invalid_unknown
                        };
                        let mut d = self.diag(id, self.ast.decls.get(fd).loc()).arg(1u8).arg(text);
                        if let Some(w) = why {
                            d = d.arg(w.message());
                        }
                        cx.notes.push(d);
                    }
                    self.end_set(set);
                    return CmpAnalysis::DELETED;
                }
                let deducing =
                    op == OO::Spaceship && self.contains_deduced(self.declared_ret(cx.f));
                if let Some(fd) = cand.decl {
                    if cx.explain_constexpr
                        && self.fn_spec(fd).constexpr_kind() == ConstexprKind::None
                    {
                        if sub.kind != 0 {
                            let d = self
                                .diag(DiagId::note_defaulted_cmp_not_constexpr, sub.loc)
                                .arg(sub.kind)
                                .arg(&sub.decl);
                            cx.notes.push(d);
                        }
                        let here = self.ast.decls.get(fd).loc();
                        cx.notes
                            .push(self.diag(DiagId::note_defaulted_cmp_not_constexpr_here, here));
                        // Explained: no further notes.
                        self.end_set(set);
                        return CmpAnalysis::DELETED;
                    }
                    r.constexpr &= self.fn_spec(fd).constexpr_kind() != ConstexprKind::None;
                    if deducing {
                        let mut ret = self.fn_ret(fd);
                        if self.contains_deduced(ret) && self.ast.instantiated_from(fd).is_some() {
                            self.instantiate_function_definition(fd, cx.floc);
                            ret = self.fn_ret(fd);
                        }
                        if self.contains_deduced(ret) {
                            // clang emits these in the initial (silent)
                            // analysis only, before the deletion warning.
                            if !cx.diagnose && !cx.explain_constexpr {
                                let here = self
                                    .diag(
                                        DiagId::note_defaulted_cmp_cannot_deduce_undeduced_auto,
                                        sub.loc,
                                    )
                                    .arg(sub.kind)
                                    .arg(&sub.decl);
                                let callee = self
                                    .diag(
                                        DiagId::note_defaulted_cmp_cannot_deduce_callee,
                                        self.ast.decls.get(fd).loc(),
                                    )
                                    .arg(sub.kind)
                                    .arg(&sub.decl);
                                let d = self
                                    .diag(
                                        DiagId::sema_defaulted_cmp_cannot_deduce_undeduced_auto,
                                        cx.floc,
                                    )
                                    .arg(sub.kind)
                                    .arg(&sub.decl)
                                    .with_note(here)
                                    .with_note(callee);
                                self.emit(d);
                            }
                            self.end_set(set);
                            return CmpAnalysis::DELETED;
                        }
                        let rt = self.non_reference(ret);
                        if let Some(cat) = self.cmp_category_of(rt) {
                            r.category = cat;
                        } else {
                            if cx.diagnose {
                                let shown = self.ast.types.unqualified(rt);
                                let d = self
                                    .diag(DiagId::note_defaulted_cmp_cannot_deduce, sub.loc)
                                    .arg(self.ty_arg(shown))
                                    .arg(sub.kind)
                                    .arg(&sub.decl);
                                cx.notes.push(d);
                                let d = self
                                    .diag(
                                        DiagId::note_defaulted_cmp_cannot_deduce_callee,
                                        self.ast.decls.get(fd).loc(),
                                    )
                                    .arg(sub.kind)
                                    .arg(&sub.decl);
                                cx.notes.push(d);
                            }
                            self.end_set(set);
                            return CmpAnalysis::DELETED;
                        }
                    }
                } else if deducing {
                    let bt = self.non_reference(cand.builtin[0]);
                    let bt = self.ast.types.unqualified(bt);
                    if let Some(cat) = self.builtin_cmp_category(bt) {
                        r.category = cat;
                    }
                }
                if self.records_written_refs()
                    && !cx.diagnose
                    && !cx.explain_constexpr
                    && let Some(row) = self.make_token_less_defaulted_cmp(
                        cx.f,
                        cx.subobj_index,
                        op,
                        xi,
                        overloadable,
                        cand.decl,
                        cand.found,
                        cand.rewrite,
                        cand.adl_only,
                    )
                {
                    cx.recorded.push(row);
                }
            }
            OvlOutcome::Ambiguous => {
                self.note_ambiguous_cmp(cx, op, sub, &mut set);
                r = CmpAnalysis::DELETED;
            }
            OvlOutcome::Deleted(c) => {
                if cx.diagnose {
                    let cand = set.cand(c).clone();
                    if secondary && cand.rewrite == Rewrite::None {
                        if let Some(fd) = cand.decl {
                            let d = self
                                .diag(
                                    DiagId::note_defaulted_cmp_not_rewritten_callee,
                                    self.ast.decls.get(fd).loc(),
                                )
                                .arg(&cx.fname);
                            cx.notes.push(d);
                        }
                    } else {
                        let d = self
                            .diag(DiagId::note_defaulted_cmp_calls_deleted, sub.loc)
                            .arg(&cx.fname)
                            .arg(sub.kind)
                            .arg(&sub.decl);
                        cx.notes.push(d);
                        if let Some(fd) = cand.decl {
                            let ns = self.deleted_function_notes(fd, 0);
                            cx.notes.extend(ns);
                        }
                    }
                }
                r = CmpAnalysis::DELETED;
            }
            OvlOutcome::NoViable => {
                let declared = self.declared_ret(cx.f);
                let declared = self.non_reference(declared);
                if op == OO::Spaceship && self.cmp_category_of(declared).is_some() {
                    let a = self.visit_binary(cx, OO::EqualEqual, xi, sub, Some(&set));
                    if !r.add(a) {
                        let b = self.visit_binary(cx, OO::Less, xi, sub, Some(&set));
                        let _ = r.add(b);
                    }
                } else {
                    if cx.diagnose {
                        let d = self
                            .diag(DiagId::note_defaulted_cmp_no_viable, sub.loc)
                            .arg(&cx.fname)
                            .arg(u8::from(matches!(op, OO::EqualEqual | OO::ExclaimEqual)))
                            .arg(sub.kind)
                            .arg(&sub.decl);
                        cx.notes.push(d);
                        if let Some(s) = ss {
                            let ns = self.ovl_notes(s, false);
                            cx.notes.extend(ns);
                            let d = self
                                .diag(DiagId::note_defaulted_cmp_no_viable_synth, sub.loc)
                                .arg(u8::from(op != OO::EqualEqual));
                            cx.notes.push(d);
                        }
                        let ns = self.ovl_notes(&set, false);
                        cx.notes.extend(ns);
                    }
                    r = CmpAnalysis::DELETED;
                }
            }
        }
        self.end_set(set);
        r
    }

    /// The note that the comparison `op` implied by the one analyzed is
    /// ambiguous, with the candidates marked so.
    fn note_ambiguous_cmp(
        &mut self,
        cx: &mut Cx,
        op: OO,
        sub: &Subobj,
        set: &mut OverloadCandidateSet,
    ) {
        if !cx.diagnose {
            return;
        }
        let kk: u8 = if cx.k == CmpKind::ThreeWay && op != OO::Spaceship {
            if op == OO::EqualEqual { 1 } else { 2 }
        } else {
            0
        };
        let d = self
            .diag(DiagId::note_defaulted_cmp_ambiguous, sub.loc)
            .arg(&cx.fname)
            .arg(kk)
            .arg(sub.kind)
            .arg(&sub.decl);
        cx.notes.push(d);
        // clang notes these candidates with no operator
        // spelling and an invalid location.
        set.builtin_op = None;
        set.loc = Loc::INVALID;
        let ns = self.ovl_notes(set, true);
        cx.notes.extend(ns);
    }

    /// [class.compare.secondary]/2 for secondary comparison `f` (kind `k`,
    /// operator `op`), whose rewritten candidate is `callee`: the
    /// expression the candidate gives, with its error, when it is not
    /// usable. That is `(x <=> y) @ 0` without a usable candidate, or one
    /// that does not implicitly convert to `bool`; and an `==` that gives
    /// no `bool`, which [over.match.oper]/10 makes ill-formed (an integer
    /// is accepted with a warning, as where the comparison is written
    /// out). `None` too while the return type of `callee` cannot be
    /// deduced yet.
    ///
    /// The expression is resolved as in the body of `f`, in a SFINAE
    /// context on an opaque operand; as [over.match.oper]/9 says, without
    /// rewritten candidates for `@`.
    fn unusable_result(
        &mut self,
        f: DeclId,
        k: CmpKind,
        op: OO,
        callee: DeclId,
        reversed: bool,
    ) -> Option<(String, Option<Diag>)> {
        let bop = binary_of(op)?;
        let loc = self.ast.decls.get(f).loc();
        if !self.try_deduce_return_type(callee, loc) {
            return None;
        }
        let ret = self.fn_ret(callee);
        let at = op.spelling();
        if self.fn_operator(callee) == Some(OO::EqualEqual) {
            if self.rewritten_eq_result(ret) != EqResult::Unusable {
                return None;
            }
            let why = self
                .diag(DiagId::sema_ovl_rewrite_equalequal_not_bool, loc)
                .arg(self.ty_arg(ret))
                .arg(at);
            return Some((format!("x {at} y"), Some(why)));
        }
        let first = self.ast.first(f);
        // The usual case: `std`'s own `@` is the only candidate for a
        // comparison category and 0, and it is usable.
        if self.cmp_category_of(ret).is_some() && !self.cmp_looked_up_other(first, op) {
            return None;
        }
        let saved = self.push_synth(f, SynthKind::Comparison(k), loc);
        let saved_ex = self.special.cmp.exclude.replace((first, self.ctx));
        let saved_scopes = std::mem::replace(
            &mut self.scopes,
            crate::scope::ScopeStack::from(vec![Scope::new(ScopeKind::Function, Some(f))]),
        );
        let r = self.in_constraint_trial(loc, |s| {
            let expr_mark = s.ast.exprs.len();
            s.discarding_pending_uses(|s| {
                s.enter_unevaluated();
                let ok = s.zero_comparison_usable(bop, callee, ret, reversed, loc);
                s.exit_unevaluated();
                s.drain_and_propagate_expr_attempts_since(expr_mark);
                ok
            })
        });
        self.scopes = saved_scopes;
        self.special.cmp.exclude = saved_ex;
        self.pop_synth(saved);
        // Without a frame (the instantiation depth limit) nothing is known.
        let why = match r? {
            (_, Err(why)) => why,
            (false, Ok(())) => None,
            (true, Ok(())) => return None,
        };
        let text = if reversed { format!("0 {at} (y <=> x)") } else { format!("(x <=> y) {at} 0") };
        Some((text, why))
    }

    /// Whether unqualified lookup for defaulted comparison `f` (a first
    /// declaration) found an `operator op` other than `f`, or is not known.
    fn cmp_looked_up_other(&self, f: DeclId, op: OO) -> bool {
        self.cmp_lookups_of(f).is_none_or(|l| {
            l.iter().any(|&(d, _)| self.fn_operator(d) == Some(op) && self.ast.first(d) != f)
        })
    }

    /// Whether the result, of type `ret`, of `operator<=>` `callee` compares
    /// with 0 by `bop` (`reversed`: 0 on the left) and the comparison is a
    /// `return` operand of a function returning `bool`.
    fn zero_comparison_usable(
        &mut self,
        bop: BinaryOp,
        callee: DeclId,
        ret: QualType,
        reversed: bool,
        loc: Loc,
    ) -> bool {
        let (ty, vc) = self.call_result_of(ret, loc, Some(callee), loc);
        if ty == QualType::ERROR {
            return false;
        }
        let x = self.builder().opaque_value_of(ty, vc, loc);
        let zero =
            self.builder().int_literal(QualType::INT, 0, kiln_ast::expr::Radix::Decimal, loc);
        let (l, r) = if reversed { (zero, x) } else { (x, zero) };
        let e = self.unrewritten_binary(bop, l, r, loc);
        if self.is_err_expr(e) {
            return false;
        }
        let ret = self.act_on_return(Some(e), loc);
        self.ast.stmts.return_value(ret).is_some_and(|v| !self.is_err_expr(v))
    }

    /// The first use of secondary comparison `f`, declared as defaulted in
    /// its class: whether what its operator returns can be used
    /// ([class.compare.secondary]/2) is looked up now, not at the end of the
    /// class, where that operator's return type may be undeduced or
    /// incomplete (clang builds the body then, and GCC asks then unless the
    /// function is `constexpr`).
    /// `f` is deleted if not. Nothing to do once `f` is defined, or its
    /// exception specification was computed from its body.
    pub(crate) fn settle_secondary_cmp(&mut self, f: DeclId) {
        let first = self.ast.first(f);
        if self.fn_spec(first).exc_spec_computed()
            || self.cmp_kind(f).is_none_or(CmpKind::is_primary)
        {
            return;
        }
        let Some((d, k, _)) = self.cmp_to_define(f) else { return };
        let Some(rd) = self.cmp_class(d) else { return };
        self.special.cmp.defining.push(first);
        // Its deletedness is a lazy member fact (spec/ast.md §18.14.11).
        let me = self.begin_member_extent(first, true);
        let (r, _) = self.analyze_cmp(d, k, rd, rd, CmpPass::Used);
        self.end_member_extent(me, Some(first), crate::written_keys::MemberFact::Declaration);
        let _ = self.special.cmp.defining.pop();
        if r.deleted {
            for g in [d, first] {
                self.ast.decls.mark_function(g, FnSpec::new().with_deleted(true));
            }
        }
    }

    /// [`Sema::ovl_deleted`] of `f`, selected by overload resolution or
    /// named: a defaulted secondary comparison is settled first.
    pub(crate) fn used_deleted(&mut self, f: DeclId) -> bool {
        if self.ast.decls.function(f).is_some_and(|x| x.spec.defaulted() != Defaulted::No) {
            self.settle_secondary_cmp(f);
        }
        self.ovl_deleted(f)
    }

    /// The declared (or deduced) return type of function `f`.
    pub(crate) fn fn_ret(&self, f: DeclId) -> QualType {
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        self.sugared_proto(ty).map_or(QualType::ERROR, |p| p.ret())
    }
}
