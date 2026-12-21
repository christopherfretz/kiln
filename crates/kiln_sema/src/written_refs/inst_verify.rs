//! Verifies that covered dependent occurrences in the declared types of
//! instantiated declarations receive either a specialization row or a
//! `spec-miss` under `KILN_VERIFY_WRITTEN_REFS=1` (spec/ast.md §18.9.1,
//! WP-4755).

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{ExprDeps, ExprKind, GenericControl, OffsetofComponent, TypeidOperand};
use kiln_ast::ids::{ArgListId, NnsId, RawId, TemplateNameId, TemplateParamListId, TypeId};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::reflect::Reflectee;
use kiln_ast::templates::{Requirement, SpecInfo, SpecKind};
use kiln_ast::types::{
    ArgView, ExcSpec, ExprOperand, Nns, TemplateArg, TemplateName, TypeFlags, TypeOfOperand,
    TypeView,
};
use kiln_ast::written_refs::{PatternNode, REF_DEPENDENT, SPEC_DEAD, WrittenRefId, WrittenRefs};
use kiln_ast::{DeclId, ExprId, QualType, StmtId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;
use crate::templ::pack_empty::{PackCollector, PackHit};
use crate::templ::written::token_cmp;

const MAX_PACK_WALK_DEPTH: u32 = 256;

/// Parameter pack identity tracked by the instantiation verifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PackId {
    /// Written template parameter pack declaration.
    TemplateParm(DeclId),
    /// Already-substituted outer pack whose bound length is 0.
    SubstEmpty,
}

#[derive(Clone, Copy)]
struct PatternOcc {
    wid: WrittenRefId,
    at: Loc,
    pack_start: u32,
    pack_len: u16,
    is_expr: bool,
}

struct PackRange {
    lo: Loc,
    hi: Loc,
    packs: Vec<PackId>,
}

/// Pack-expansion membership scoped to one written pattern declaration `owner`.
#[derive(Default)]
struct OwnerPackMap {
    types: FxHashMap<TypeId, Vec<PackId>>,
    templates: FxHashMap<TemplateNameId, Vec<PackId>>,
    exprs: FxHashMap<ExprId, Vec<PackId>>,
    ranges: Vec<PackRange>,
    outer_seen_types: FxHashSet<TypeId>,
    outer_seen_exprs: FxHashSet<ExprId>,
}

impl OwnerPackMap {
    fn packs_at(&self, sm: &kiln_source::SourceManager, at: Loc, out: &mut Vec<PackId>) {
        if self.ranges.is_empty() || !at.is_valid() {
            return;
        }
        for r in &self.ranges {
            if !token_cmp(sm, at, r.lo).is_lt() && !token_cmp(sm, r.hi, at).is_lt() {
                for &p in &r.packs {
                    Sema::push_pack_id(out, p);
                }
            }
        }
    }

    fn extend_map<K: Copy + Eq + std::hash::Hash>(
        map: &mut FxHashMap<K, Vec<PackId>>,
        key: K,
        packs: &[PackId],
    ) -> bool {
        let entry = map.entry(key).or_default();
        let before = entry.len();
        for &p in packs {
            Sema::push_pack_id(entry, p);
        }
        entry.len() > before
    }
}

struct InstVerifyIndex {
    by_pattern: FxHashMap<DeclId, Vec<PatternOcc>>,
    by_lambda_proto_owner: FxHashMap<DeclId, Vec<PatternOcc>>,
    pack_pool: Vec<PackId>,
    live_spec_rows: FxHashSet<(WrittenRefId, DeclId)>,
    keyed_entries: FxHashSet<WrittenRefId>,
    miss_locs: FxHashSet<Loc>,
    miss_by_spec: FxHashMap<DeclId, Vec<Loc>>,
}

impl Sema<'_, '_> {
    /// Under `KILN_VERIFY_WRITTEN_REFS=1`, flags any covered dependent
    /// occurrence in the declared type of an instantiated declaration that
    /// received neither a specialization row nor a `spec-miss`.
    pub(super) fn report_unrowed_instantiated_dependent_type_faults(&self) {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        if self.is_c()
            || !refs.is_on()
            || !refs.has_pattern_nodes()
            || self.diags.error_count() > 0
            || refs.unrecorded().iter().any(|u| !u.keys_only())
        {
            return;
        }

        let index = self.build_inst_verify_index();
        if index.by_pattern.is_empty() && index.by_lambda_proto_owner.is_empty() {
            return;
        }

        let mut reported: FxHashSet<(WrittenRefId, DeclId)> = FxHashSet::default();
        for inst in ast.decls.ids() {
            self.check_instantiated_decl_written_refs(inst, &index, &mut reported);
        }
    }

    fn pattern_node_loc_and_packs(
        &self,
        owner: DeclId,
        node: PatternNode,
        range_lo: Loc,
        owner_packs: &OwnerPackMap,
        occ_packs: &mut Vec<PackId>,
    ) -> Option<(Loc, bool)> {
        let ast = &self.ast;
        let sm = self.diags.sm();
        occ_packs.clear();
        match node {
            PatternNode::Type(pat_ty, at) => {
                if ast.types.qflags(pat_ty).contains(TypeFlags::UNEXPANDED_PACK) {
                    self.collect_type_pack_ids(pat_ty, at, owner, occ_packs);
                }
                if let Some(tp) = owner_packs.types.get(&pat_ty.ty()) {
                    for &p in tp {
                        Self::push_pack_id(occ_packs, p);
                    }
                }
                owner_packs.packs_at(sm, at, occ_packs);
                Some((at, false))
            }
            PatternNode::Template(tn, at) => {
                if ast.types.template_name_flags(tn).contains(TypeFlags::UNEXPANDED_PACK) {
                    self.collect_template_name_pack_ids(tn, at, owner, occ_packs);
                }
                if let Some(tp) = owner_packs.templates.get(&tn) {
                    for &p in tp {
                        Self::push_pack_id(occ_packs, p);
                    }
                }
                owner_packs.packs_at(sm, at, occ_packs);
                Some((at, false))
            }
            PatternNode::Expr(e) => {
                if ast.exprs.get(e).deps().contains(ExprDeps::UNEXPANDED_PACK) {
                    self.collect_expr_pack_ids(e, owner, occ_packs);
                }
                if let Some(ep) = owner_packs.exprs.get(&e) {
                    for &p in ep {
                        Self::push_pack_id(occ_packs, p);
                    }
                }
                owner_packs.packs_at(sm, range_lo, occ_packs);
                Some((range_lo, true))
            }
            // WP-4790's place tags alias an entry already reached through
            // its own node.
            PatternNode::Decl(_)
            | PatternNode::Oper(_, _)
            | PatternNode::DeclType(_)
            | PatternNode::ExprType(_)
            | PatternNode::ExprRow(_)
            | PatternNode::Base(..)
            | PatternNode::MemInit(..) => None,
        }
    }

    fn build_inst_verify_index(&self) -> InstVerifyIndex {
        let ast = &self.ast;
        let refs = &ast.written_refs;
        let mut by_pattern: FxHashMap<DeclId, Vec<PatternOcc>> = FxHashMap::default();
        let mut by_lambda_proto_owner: FxHashMap<DeclId, Vec<PatternOcc>> = FxHashMap::default();
        let mut pack_pool: Vec<PackId> = Vec::new();
        let mut seen_entry: FxHashSet<(DeclId, WrittenRefId)> = FxHashSet::default();
        let mut owner_maps: FxHashMap<DeclId, OwnerPackMap> = FxHashMap::default();
        let mut occ_packs: Vec<PackId> = Vec::new();

        let image_ranges = refs.image_entry_ranges();
        let is_image_entry = |wid: WrittenRefId| {
            let idx = wid.index() as u32;
            image_ranges.iter().any(|&(lo, hi)| lo <= idx && idx < hi)
        };
        for (node, wid) in refs.pattern_nodes() {
            if !matches!(
                node,
                PatternNode::Type(..) | PatternNode::Template(..) | PatternNode::Expr(..)
            ) {
                continue;
            }
            // Module declaration images do not carry per-occurrence source
            // locations for repeated dependent type/template pattern positions
            // (spec/ast.md §18.9.4, §18.19 `ModuleImagePattern`).
            if matches!(node, PatternNode::Type(..) | PatternNode::Template(..))
                && is_image_entry(wid)
            {
                continue;
            }
            let r = refs.get(wid);
            if r.flags & REF_DEPENDENT == 0 {
                continue;
            }
            let Some(enclosing) = r.enclosing else { continue };
            let proto_owner = refs.prototype_param_owner(enclosing);
            let owner = proto_owner.unwrap_or(enclosing);
            let okind = ast.decls.get(owner).kind();
            if !Self::is_verified_decl_kind(okind) {
                continue;
            }
            let owner_packs = owner_maps
                .entry(owner)
                .or_insert_with(|| self.collect_owner_pack_expansions(owner));
            let Some((at, is_expr)) = self.pattern_node_loc_and_packs(
                owner,
                node,
                r.range.lo,
                owner_packs,
                &mut occ_packs,
            ) else {
                continue;
            };
            if seen_entry.insert((owner, wid)) {
                let pack_start = u32::try_from(pack_pool.len()).unwrap_or(u32::MAX);
                let pack_len = u16::try_from(occ_packs.len()).unwrap_or(u16::MAX);
                pack_pool.extend_from_slice(&occ_packs[..usize::from(pack_len)]);
                let occ = PatternOcc { wid, at, pack_start, pack_len, is_expr };
                if proto_owner.is_some()
                    && okind == DeclKind::CXXMethod
                    && self.lambda_of_call_op(owner).is_some()
                {
                    by_lambda_proto_owner.entry(owner).or_default().push(occ);
                } else {
                    by_pattern.entry(owner).or_default().push(occ);
                }
            }
        }

        let mut live_spec_rows: FxHashSet<(WrittenRefId, DeclId)> = FxHashSet::default();
        for (_, sr) in refs.specs() {
            if sr.flags & SPEC_DEAD == 0 {
                live_spec_rows.insert((sr.entry, ast.first(sr.spec)));
            }
        }
        let mut keyed_entries: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (kid, _) in refs.subst_keys() {
            for sr in refs.subst_rows(kid) {
                keyed_entries.insert(sr.entry);
            }
            if let Some(fail) = refs.subst_fail(kid)
                && let Some(entry) = fail.entry
            {
                keyed_entries.insert(entry);
            }
        }

        let mut miss_locs: FxHashSet<Loc> = FxHashSet::default();
        let mut miss_by_spec: FxHashMap<DeclId, Vec<Loc>> = FxHashMap::default();
        for &m in refs.spec_misses() {
            miss_locs.insert(m.at);
            miss_by_spec.entry(ast.first(m.spec)).or_default().push(m.at);
        }

        InstVerifyIndex {
            by_pattern,
            by_lambda_proto_owner,
            pack_pool,
            live_spec_rows,
            keyed_entries,
            miss_locs,
            miss_by_spec,
        }
    }

    const fn is_verified_decl_kind(kind: DeclKind) -> bool {
        matches!(
            kind,
            DeclKind::Field
                | DeclKind::Var
                | DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::ParmVar
                | DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConversion
        )
    }

    fn check_instantiated_decl_written_refs(
        &self,
        inst: DeclId,
        index: &InstVerifyIndex,
        reported: &mut FxHashSet<(WrittenRefId, DeclId)>,
    ) {
        let ast = &self.ast;
        let decl = ast.decls.get(inst);
        if decl.has(DeclFlags::INVALID)
            || decl.has(DeclFlags::IMPLICIT)
            || self.template_of(inst).is_some()
            || !Self::is_verified_decl_kind(decl.kind())
            || (decl.kind() == DeclKind::ParmVar && self.unowned_params.contains(&inst))
        {
            return;
        }
        let Some((pat, recorded_specs)) = self.written_pattern_and_specs_for(inst) else {
            return;
        };
        let direct_entries = index.by_pattern.get(&pat).map_or(&[][..], Vec::as_slice);
        let lambda_proto_entries = self.lambda_proto_entries_for(pat, index);
        if direct_entries.is_empty() && lambda_proto_entries.is_empty() {
            return;
        }
        if ast.decls.get(pat).has(DeclFlags::INVALID) {
            return;
        }
        let inst_ty = self.decl_type_for_verify(inst);
        // Instantiation-dependent, not just dependent: a parameter of a
        // member function template of an instantiated class keeps the
        // member template's own parameters, and a C++11/14 `noexcept(U::v)`
        // on its function pointer type or a `__void_t<typename U::X>*`
        // leaves its type non-dependent; those occurrences are substituted
        // (and rowed) only when the member template is specialized.
        if inst_ty.is_some_and(|t| self.is_instantiation_dependent_type(t)) {
            return;
        }
        let Some(ctx) = decl.ctx() else { return };
        if self.is_dependent_ctx(ctx) {
            return;
        }
        let specs = self.collect_inst_spec_owners(inst, pat, ctx, recorded_specs);
        let Some(&spec) = specs.first() else { return };
        if specs.iter().any(|&s| self.is_unverified_spec(s)) {
            return;
        }

        let pat_kind = ast.decls.get(pat).kind();
        let is_fn =
            matches!(pat_kind, DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion);
        if is_fn && ast.first(pat) != pat {
            return;
        }
        let leading_locs = is_fn.then(|| self.templ.leading_type_locs.get(&pat)).flatten();
        let lambda_ret_range = (pat_kind == DeclKind::CXXMethod
            && !lambda_proto_entries.is_empty())
        .then(|| self.lambda_trailing_ret_range(pat))
        .flatten();
        if is_fn && leading_locs.is_none() && lambda_ret_range.is_none() {
            return;
        }

        let pat_ty_decl = self.decl_type_for_verify(pat);
        let has_bit_width = ast.decls.field(pat).and_then(|f| f.bit_width).is_some();
        if !is_fn
            && !has_bit_width
            && pat_ty_decl.is_none_or(|t| !self.is_instantiation_dependent_type(t))
        {
            return;
        }

        let empty_packs = self.collect_spec_empty_packs(&specs);

        self.check_pattern_occs(
            pat,
            pat_kind,
            is_fn,
            leading_locs.map(Vec::as_slice),
            lambda_ret_range,
            &empty_packs,
            direct_entries,
            lambda_proto_entries,
            &specs,
            spec,
            index,
            reported,
        );
    }

    fn decl_type_for_verify(&self, decl: DeclId) -> Option<QualType> {
        self.ast
            .decls
            .typedef(decl)
            .map(|td| td.underlying)
            .or_else(|| self.ast.decls.written_decl_type(decl))
            .or_else(|| self.ast.decls.get(decl).ty())
    }

    #[allow(clippy::too_many_arguments, reason = "occurrence scan split from decl filter")]
    fn check_pattern_occs(
        &self,
        pat: DeclId,
        pat_kind: DeclKind,
        is_fn: bool,
        leading_locs: Option<&[Loc]>,
        lambda_ret_range: Option<(Loc, Loc)>,
        empty_packs: &FxHashSet<DeclId>,
        direct_entries: &[PatternOcc],
        lambda_proto_entries: &[PatternOcc],
        specs: &[DeclId],
        spec: DeclId,
        index: &InstVerifyIndex,
        reported: &mut FxHashSet<(WrittenRefId, DeclId)>,
    ) {
        let init_start = self.decl_uninstantiated_tail_start(pat);
        let span_opt = self.templ.decl_type_spans.get(&pat).copied();
        let begin_loc = self.ast.decls.cold.begin_loc.get(pat).copied();
        let pat_loc = self.ast.decls.get(pat).loc();
        let param_begin = begin_loc
            .or_else(|| (pat_kind == DeclKind::ParmVar && pat_loc.is_valid()).then_some(pat_loc));
        let pat_template = self.enclosing_template_decl(pat);

        // Function declarations without `leading_locs` (e.g. lambda call
        // operators entered only for `lambda_ret_range`) must not scan
        // `direct_entries`: `entry_in_declared_type` has no declared-type span
        // for them and would treat body occurrences (such as discarded
        // `if constexpr` branches) as declared-type occurrences.
        if !is_fn || leading_locs.is_some() {
            for &occ in direct_entries {
                if Self::occ_has_empty_pack(occ, index, empty_packs) {
                    continue;
                }
                let in_scope = if let Some(locs) = leading_locs {
                    !occ.is_expr && locs.contains(&occ.at)
                } else {
                    self.entry_in_declared_type(pat, occ.at, begin_loc, span_opt, init_start)
                };
                if in_scope {
                    self.check_verified_occ(
                        occ,
                        pat,
                        pat_loc,
                        pat_template,
                        specs,
                        spec,
                        index,
                        reported,
                    );
                }
            }
        }
        for &occ in lambda_proto_entries {
            if Self::occ_has_empty_pack(occ, index, empty_packs) {
                continue;
            }
            let in_scope = if let Some((arrow, ret_end)) = lambda_ret_range {
                let sm = self.diags.sm();
                !token_cmp(sm, occ.at, arrow).is_lt() && token_cmp(sm, occ.at, ret_end).is_lt()
            } else {
                !is_fn
                    && self.entry_in_declared_type(pat, occ.at, param_begin, span_opt, init_start)
            };
            if in_scope {
                self.check_verified_occ(
                    occ,
                    pat,
                    pat_loc,
                    pat_template,
                    specs,
                    spec,
                    index,
                    reported,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "shared occurrence check helper")]
    fn check_verified_occ(
        &self,
        occ: PatternOcc,
        pat: DeclId,
        pat_loc: Loc,
        pat_template: Option<DeclId>,
        specs: &[DeclId],
        spec: DeclId,
        index: &InstVerifyIndex,
        reported: &mut FxHashSet<(WrittenRefId, DeclId)>,
    ) {
        if specs.iter().any(|&s| index.live_spec_rows.contains(&(occ.wid, s)))
            || index.keyed_entries.contains(&occ.wid)
        {
            return;
        }
        let r = self.ast.written_refs.get(occ.wid);
        if index.miss_locs.contains(&r.range.lo)
            || index.miss_locs.contains(&occ.at)
            || self.miss_covers_decl(&index.miss_by_spec, specs, pat_template, self.ast.tu, pat_loc)
        {
            return;
        }
        if reported.insert((occ.wid, spec)) {
            self.emit_missing_occ_fault(occ.wid, pat);
        }
    }

    fn lambda_proto_entries_for<'a>(
        &self,
        pat: DeclId,
        index: &'a InstVerifyIndex,
    ) -> &'a [PatternOcc] {
        if index.by_lambda_proto_owner.is_empty() {
            return &[];
        }
        let decl = self.ast.decls.get(pat);
        let call_op = match decl.kind() {
            DeclKind::ParmVar => decl.ctx(),
            DeclKind::CXXMethod => Some(pat),
            _ => None,
        };
        call_op.and_then(|op| index.by_lambda_proto_owner.get(&op)).map_or(&[][..], Vec::as_slice)
    }

    /// Source range `[arrow, end)` of a lambda call operator's trailing
    /// return type, ending before any trailing `requires`-clause
    /// ([temp.constr.decl]), contract specifier (`pre`/`post`), or body
    /// (`[expr.prim.lambda.general]/1`). Those trailing clauses are not
    /// substituted when the closure is formed, so prototype parameters written
    /// inside them must not be verified as trailing-return occurrences.
    fn lambda_trailing_ret_range(&self, pat: DeclId) -> Option<(Loc, Loc)> {
        let arrow = *self.templ.trailing_arrow.get(&pat)?;
        let body = self.ast.decls.function(pat)?.body?;
        let mut end = self.ast.stmts.get(body).loc();
        if !arrow.is_valid() || !end.is_valid() {
            return None;
        }
        let sm = self.diags.sm();
        let mut clamp = |loc: Loc| {
            if loc.is_valid() && token_cmp(sm, loc, end).is_lt() {
                end = loc;
            }
        };
        if let Some(&req) = self.ast.templates.trailing_requires.get(pat) {
            clamp(self.ast.begin_loc(req));
        }
        if let Some(&contracts) = self.ast.decls.cold.contracts.get(pat) {
            for stmt in self.ast.lists.iter::<StmtId>(contracts) {
                clamp(self.ast.stmts.get(stmt).loc());
            }
        }
        token_cmp(sm, arrow, end).is_lt().then_some((arrow, end))
    }

    fn is_unverified_spec(&self, s: DeclId) -> bool {
        let ast = &self.ast;
        ast.decls.get(s).has(DeclFlags::INVALID)
            || ast.decls.subst_failed(s).is_some()
            || ast
                .spec_info(s)
                .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
    }

    fn emit_missing_occ_fault(&self, wid: WrittenRefId, pat: DeclId) {
        let sm = self.diags.sm();
        let r = self.ast.written_refs.get(wid);
        let spell = sm.spelling_loc(r.range.lo);
        let text = sm.span_text(r.range).unwrap_or("");
        let dname = self.decl_name(pat);
        let dname = if dname.is_empty() { "<unnamed>" } else { &dname };
        let msg = format!(
            "dependent {} '{text}' in instantiated declaration '{dname}' has neither specialization row nor spec-miss",
            r.role.spelling()
        );
        self.diag(DiagId::drv_verify_written_refs, spell).arg(msg).emit(self.diags);
    }

    /// Walks `verified_inst_patterns`, `instantiated_from`, and
    /// `written_tl_patterns` to the written pattern declaration for `inst`,
    /// collecting any concrete specialization owners observed along the chain.
    ///
    /// Returns `None` if `inst` is not instantiated or was created only inside
    /// a non-recording frame (`verified_inst_patterns` recorded `spec == None`
    /// and there is no `instantiated_from` link).
    fn written_pattern_and_specs_for(&self, inst: DeclId) -> Option<(DeclId, Vec<DeclId>)> {
        let mut specs = Vec::new();
        let mut non_recording_only = false;
        let step =
            |d: DeclId, specs: &mut Vec<DeclId>, non_recording_only: &mut bool| -> Option<DeclId> {
                if let Some(&(pat, spec_opt)) =
                    self.key_scopes.verified_inst_patterns.as_ref().and_then(|m| m.get(&d))
                {
                    if let Some(s) = spec_opt {
                        if !kiln_ast::templates::is_template_kind(self.kind_of(s))
                            && !specs.contains(&s)
                        {
                            specs.push(s);
                        }
                    } else if self.ast.instantiated_from(d).is_none()
                        || self.lambda_of_call_op(d).is_some()
                    {
                        *non_recording_only = true;
                    }
                    return Some(pat);
                }
                self.ast.instantiated_from(d).or_else(|| self.written_tl_patterns.get(&d).copied())
            };
        let mut cur = step(inst, &mut specs, &mut non_recording_only)?;
        if cur == inst {
            return None;
        }
        for _ in 0..32 {
            let Some(next) = step(cur, &mut specs, &mut non_recording_only) else { break };
            if next == cur {
                break;
            }
            cur = next;
        }
        if non_recording_only && specs.is_empty() {
            return None;
        }
        Some((cur, specs))
    }

    fn collect_inst_spec_owners(
        &self,
        inst: DeclId,
        pat: DeclId,
        ctx: DeclId,
        mut recorded: Vec<DeclId>,
    ) -> Vec<DeclId> {
        if let Some((primary, alt)) = self.inst_spec_owner(inst, pat, ctx) {
            if !recorded.contains(&primary) {
                recorded.push(primary);
            }
            if let Some(a) = alt
                && !recorded.contains(&a)
            {
                recorded.push(a);
            }
        }
        recorded
    }

    /// Returns `(primary_spec, optional_enclosing_spec)` for `inst` in `ctx`.
    fn inst_spec_owner(
        &self,
        inst: DeclId,
        pat: DeclId,
        ctx: DeclId,
    ) -> Option<(DeclId, Option<DeclId>)> {
        let ast = &self.ast;
        let kind = ast.decls.get(inst).kind();
        if kind == DeclKind::Var {
            let out_of_line = ast.first(pat) != pat
                || ast
                    .decls
                    .lexical_ctx(pat)
                    .is_some_and(|l| ast.decls.get(pat).ctx().is_some_and(|s| l != s));
            if out_of_line
                || ast.spec_info(inst).is_some()
                || matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::TranslationUnit | DeclKind::Namespace
                )
            {
                let enclosing_class = matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::ClassTemplateSpecialization | DeclKind::CXXRecord
                )
                .then(|| ast.first(ctx));
                return Some((ast.first(inst), enclosing_class));
            }
        }
        if matches!(kind, DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion) {
            if ast.spec_info(inst).is_some() {
                let enclosing_class = matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::ClassTemplateSpecialization | DeclKind::CXXRecord
                )
                .then(|| ast.first(ctx));
                return Some((ast.first(inst), enclosing_class));
            }
            if !(kind == DeclKind::CXXMethod && self.lambda_of_call_op(inst).is_some()) {
                return Some((ast.first(ctx), Some(ast.first(inst))));
            }
        }
        if kind == DeclKind::ParmVar {
            if !ast.decls.get(ctx).kind().is_function() {
                return None;
            }
            if let Some((_, info)) = ast.spec_info(ctx) {
                // Constrained placeholder parameters (`C<typename T::X> auto p`)
                // on a function template or generic lambda are associated
                // constraints keyed by `constraint_spec_key(info.template)`
                // (spec/ast.md §18.9.2).
                let constraint_owner = self
                    .pattern_of(info.template)
                    .map(|p| ast.first(p))
                    .filter(|&p| p != ast.first(ctx));
                return Some((ast.first(ctx), constraint_owner));
            }
            let parent = ast.decls.get(ctx).ctx()?;
            return Some((ast.first(parent), Some(ast.first(ctx))));
        }
        let mut cur = if kind == DeclKind::CXXMethod && self.lambda_of_call_op(inst).is_some() {
            inst
        } else {
            ctx
        };
        let mut first_record = None;
        let mut via_unnamed = false;
        for _ in 0..32 {
            let ck = ast.decls.get(cur).kind();
            match ck {
                DeclKind::ClassTemplateSpecialization => {
                    return Some((
                        first_record.unwrap_or_else(|| ast.first(cur)),
                        Some(ast.first(cur)),
                    ));
                }
                k if k.is_function() => {
                    // A non-generic lambda's call operator records rows under
                    // its enclosing instantiation (`LambdaSubstitution` is
                    // transparent in `written_spec_context_with`).
                    if ast.spec_info(cur).is_none()
                        && self.lambda_of_call_op(cur).is_some()
                        && let Some(closure) = ast.decls.get(cur).ctx()
                        && let Some(&owner) = ast.decls.cold.closure_owner.get(closure)
                    {
                        cur = owner;
                        continue;
                    }
                    return Some((ast.first(cur), first_record));
                }
                DeclKind::CXXRecord if ast.closure_lambda(cur).is_none() => {
                    // An unnamed member class (an anonymous union or struct,
                    // or `struct { .. } m;`) is instantiated with its
                    // enclosing class (`unnamed_member_class`), so its
                    // members' rows are keyed by that enclosing class. A
                    // closure type is unnamed too, but its members' rows
                    // belong to the enclosing instantiation, not the closure.
                    let unnamed = ast.decls.get(cur).name().is_empty();
                    match first_record {
                        None if ast.instantiated_from(cur).is_some() => {
                            first_record = Some(ast.first(cur));
                            via_unnamed = unnamed;
                        }
                        Some(r) if via_unnamed && !unnamed => {
                            return Some((r, Some(ast.first(cur))));
                        }
                        _ => {}
                    }
                    let Some(p) = ast.decls.get(cur).ctx() else { break };
                    cur = p;
                }
                _ => {
                    let Some(p) = ast.decls.get(cur).ctx() else { break };
                    cur = p;
                }
            }
        }
        first_record.map(|r| (r, None))
    }

    fn decl_uninstantiated_tail_start(&self, pat: DeclId) -> Option<Loc> {
        let expr: Option<ExprId> = match self.ast.decls.get(pat).kind() {
            DeclKind::Field => self.ast.decls.field(pat).and_then(|f| f.init),
            DeclKind::Var => {
                self.ast.decls.var(pat).filter(|v| !v.spec.is_exception_var()).and_then(|v| v.init)
            }
            DeclKind::ParmVar => self.ast.decls.param(pat).and_then(|p| p.default_arg),
            _ => None,
        };
        expr.map(|e| self.ast.begin_loc(e)).filter(|l| l.is_valid())
    }

    fn entry_in_declared_type(
        &self,
        pat: DeclId,
        at: Loc,
        begin_loc: Option<Loc>,
        span_opt: Option<crate::templ::written::DeclTypeSpan>,
        init_start: Option<Loc>,
    ) -> bool {
        let sm = self.diags.sm();
        if let Some(s) = begin_loc
            && token_cmp(sm, at, s).is_lt()
        {
            return false;
        }
        if let Some(init) = init_start
            && !token_cmp(sm, at, init).is_lt()
        {
            return false;
        }
        if let Some(&arg_end) = self.templ.partial_arg_ends.get(&pat) {
            let pat_loc = self.ast.decls.get(pat).loc();
            if pat_loc.is_valid()
                && !token_cmp(sm, at, pat_loc).is_lt()
                && token_cmp(sm, at, arg_end).is_lt()
            {
                return false;
            }
        }
        if let Some(span) = span_opt
            && let Some(s) = begin_loc
            && self.ast.decls.field(pat).and_then(|f| f.bit_width).is_none()
        {
            let in_seg1 = !token_cmp(sm, at, s).is_lt() && token_cmp(sm, at, span.spec_end).is_lt();
            let in_seg2 =
                !token_cmp(sm, at, span.begin).is_lt() && token_cmp(sm, at, span.end).is_lt();
            return in_seg1 || in_seg2;
        }
        true
    }

    fn push_pack_id(out: &mut Vec<PackId>, id: PackId) {
        if !out.contains(&id) {
            out.push(id);
        }
    }

    fn canonical_written_parm(&self, d: DeclId) -> DeclId {
        let wd = WrittenRefs::subst_written_decl(&self.ast, d);
        self.ast.first(wd)
    }

    /// Resolves a `(depth, index)` template parameter within the enclosing
    /// written template parameter lists of `ctx_decl` to its written
    /// template parameter `DeclId`.
    fn resolve_written_pack_parm(
        &self,
        ctx_decl: DeclId,
        depth: u16,
        index: u16,
    ) -> Option<DeclId> {
        let mut cur = Some(ctx_decl);
        let idx = usize::from(index);
        for _ in 0..32 {
            let d = cur?;
            if let Some((_, p)) = self.ast.partial_spec_info(d) {
                let pl = self.ast.templates.param_list(p.params);
                if pl.depth == depth
                    && let Some(parm) = self.ast.lists.at::<DeclId>(pl.params, idx)
                {
                    return Some(self.canonical_written_parm(parm));
                }
            }
            if let Some(t) = self.ast.described_template(d)
                && let Some(tinfo) = self.ast.template_info(t)
            {
                let pl = self.ast.templates.param_list(tinfo.params);
                if pl.depth == depth
                    && let Some(parm) = self.ast.lists.at::<DeclId>(pl.params, idx)
                {
                    return Some(self.canonical_written_parm(parm));
                }
            }
            if let Some(tinfo) = self.ast.template_info(d) {
                let pl = self.ast.templates.param_list(tinfo.params);
                if pl.depth == depth
                    && let Some(parm) = self.ast.lists.at::<DeclId>(pl.params, idx)
                {
                    return Some(self.canonical_written_parm(parm));
                }
            }
            cur = self.ast.decls.get(d).ctx();
        }
        None
    }

    fn resolve_pack_hits(
        &self,
        col: &PackCollector,
        ctx_decl: DeclId,
        out: &mut Vec<PackId>,
        depth: u32,
    ) {
        if depth > 8 {
            return;
        }
        for hit in &col.hits {
            match *hit {
                PackHit::TemplateParm { depth: pd, index, decl, .. } => {
                    let resolved = match decl {
                        Some(d) => Some(self.canonical_written_parm(d)),
                        None => self.resolve_written_pack_parm(ctx_decl, pd, index),
                    };
                    if let Some(parm) = resolved {
                        Self::push_pack_id(out, PackId::TemplateParm(parm));
                    }
                }
                PackHit::KeptOuter { len: 0, .. } => {
                    Self::push_pack_id(out, PackId::SubstEmpty);
                }
                PackHit::KeptOuter { .. } => {}
                PackHit::LocalPack { decl, loc } => {
                    if let Some(ty) = self.ast.decls.get(decl).ty()
                        && let TypeView::PackExpansion { pattern, .. } =
                            self.ast.types.view(ty.ty())
                    {
                        let mut sub = PackCollector::default();
                        self.collect_type_packs(pattern, loc, &mut sub, 0);
                        self.resolve_pack_hits(&sub, decl, out, depth + 1);
                    }
                }
            }
        }
    }

    fn collect_type_pack_ids(
        &self,
        ty: QualType,
        loc: Loc,
        ctx_decl: DeclId,
        out: &mut Vec<PackId>,
    ) {
        let mut col = PackCollector::default();
        self.collect_type_packs(ty, loc, &mut col, 0);
        self.resolve_pack_hits(&col, ctx_decl, out, 0);
    }

    fn collect_template_name_pack_ids(
        &self,
        tn: TemplateNameId,
        loc: Loc,
        ctx_decl: DeclId,
        out: &mut Vec<PackId>,
    ) {
        let mut col = PackCollector::default();
        self.collect_template_name_packs(tn, loc, &mut col, 0);
        self.resolve_pack_hits(&col, ctx_decl, out, 0);
    }

    fn collect_expr_pack_ids(&self, e: ExprId, ctx_decl: DeclId, out: &mut Vec<PackId>) {
        let mut col = PackCollector::default();
        self.collect_expr_packs(e, &mut col, 0);
        self.resolve_pack_hits(&col, ctx_decl, out, 0);
    }

    fn packs_has_empty(packs: &[PackId], empty_packs: &FxHashSet<DeclId>) -> bool {
        packs.iter().any(|&p| match p {
            PackId::TemplateParm(decl) => empty_packs.contains(&decl),
            PackId::SubstEmpty => true,
        })
    }

    fn occ_has_empty_pack(
        occ: PatternOcc,
        index: &InstVerifyIndex,
        empty_packs: &FxHashSet<DeclId>,
    ) -> bool {
        if occ.pack_len == 0 {
            return false;
        }
        let start = occ.pack_start as usize;
        let end = start + usize::from(occ.pack_len);
        Self::packs_has_empty(&index.pack_pool[start..end], empty_packs)
    }

    fn union_packs(base: &[PackId], extra: &[PackId]) -> Vec<PackId> {
        let mut out = base.to_vec();
        for &p in extra {
            Self::push_pack_id(&mut out, p);
        }
        out
    }

    /// Maps every type, template name, expression, and source range lying
    /// inside a `TypeView::PackExpansion`, `PackExpansionExpr`, or
    /// `CXXFoldExpr`'s pack-bearing operand within written pattern declaration
    /// `owner`'s declared type (or bit-width) to the specific written parameter
    /// packs expanded by that expansion.
    ///
    /// Scanning only written pattern declarations prevents instantiated
    /// member templates (whose parameters are renumbered) from colliding with
    /// enclosing packs or leaking another instantiation's substituted packs.
    fn collect_owner_pack_expansions(&self, owner: DeclId) -> OwnerPackMap {
        let mut map = OwnerPackMap::default();
        let kind = self.ast.decls.get(owner).kind();
        let is_fn =
            matches!(kind, DeclKind::Function | DeclKind::CXXMethod | DeclKind::CXXConversion);
        let is_lambda_op = kind == DeclKind::CXXMethod && self.lambda_of_call_op(owner).is_some();

        let primary_ty = self.decl_type_for_verify(owner);
        let alt_ty = self.ast.decls.get(owner).ty().filter(|&t| Some(t) != primary_ty);
        for ty in primary_ty.into_iter().chain(alt_ty) {
            if is_fn && !is_lambda_op {
                if let TypeView::Function(p) = self.ast.types.view(ty.ty()) {
                    self.walk_owner_type(owner, p.ret(), &[], &mut map, 0);
                } else {
                    self.walk_owner_type(owner, ty, &[], &mut map, 0);
                }
            } else {
                self.walk_owner_type(owner, ty, &[], &mut map, 0);
            }
        }
        if is_lambda_op && let Some(f) = self.ast.decls.function(owner) {
            let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(f.params).collect();
            for p in params {
                if let Some(pty) = self.decl_type_for_verify(p) {
                    self.walk_owner_type(owner, pty, &[], &mut map, 0);
                }
            }
        }
        if let Some(bw) = self.ast.decls.field(owner).and_then(|f| f.bit_width) {
            self.walk_owner_expr(owner, bw, &[], &mut map, 0);
        }
        map
    }

    #[allow(clippy::too_many_lines)]
    fn walk_owner_type(
        &self,
        owner: DeclId,
        q: QualType,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        if depth > MAX_PACK_WALK_DEPTH {
            return;
        }
        let tid = q.ty();
        if active.is_empty() {
            if !map.outer_seen_types.insert(tid) {
                return;
            }
        } else if !OwnerPackMap::extend_map(&mut map.types, tid, active) {
            return;
        }
        let t = &self.ast.types;
        let d = depth + 1;
        match t.view(tid) {
            TypeView::Invalid
            | TypeView::Builtin(_)
            | TypeView::UnresolvedUsing(_)
            | TypeView::Record(_)
            | TypeView::Enum(_)
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::Typedef { .. }
            | TypeView::Using { .. }
            | TypeView::InjectedClassName { .. }
            | TypeView::Splice { .. } => {}
            TypeView::PackExpansion { pattern, .. } => {
                let mut added = Vec::new();
                self.collect_type_pack_ids(pattern, Loc::INVALID, owner, &mut added);
                let combined = Self::union_packs(active, &added);
                self.walk_owner_type(owner, pattern, &combined, map, d);
            }
            TypeView::SubstTemplateTypeParm { replacement, .. } => {
                self.walk_owner_type(owner, replacement, active, map, d);
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Decayed { original: x, .. }
            | TypeView::UnaryTransform { base: x, .. } => {
                self.walk_owner_type(owner, x, active, map, d);
            }
            TypeView::Attributed { modified, equivalent, .. } => {
                self.walk_owner_type(owner, modified, active, map, d);
                if equivalent != modified {
                    self.walk_owner_type(owner, equivalent, active, map, d);
                }
            }
            TypeView::QualifiedArray { base, .. } => {
                self.walk_owner_type(owner, QualType::unqual(base), active, map, d);
            }
            TypeView::Elaborated { nns, named, .. } => {
                if let Some(n) = nns {
                    self.walk_owner_nns(owner, n, active, map, d);
                }
                self.walk_owner_type(owner, named, active, map, d);
            }
            TypeView::BitInt { width_expr, .. } => {
                if let Some(e) = width_expr {
                    self.walk_owner_expr(owner, e, active, map, d);
                }
            }
            TypeView::DependentBitInt { width, .. } => {
                self.walk_owner_operand(owner, width, active, map, d);
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.walk_owner_type(owner, elem, active, map, d);
                if let Some(e) = size_expr {
                    self.walk_owner_expr(owner, e, active, map, d);
                }
            }
            TypeView::ConstantArray(a) => {
                self.walk_owner_type(owner, a.elem, active, map, d);
                if let Some(size) = t.inst_bound(&a) {
                    self.walk_owner_expr(owner, size, active, map, d);
                }
            }
            TypeView::VariableArray { elem, size } => {
                self.walk_owner_type(owner, elem, active, map, d);
                self.walk_owner_expr(owner, size, active, map, d);
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.walk_owner_type(owner, elem, active, map, d);
                self.walk_owner_operand(owner, size, active, map, d);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.walk_owner_type(owner, QualType::unqual(class), active, map, d);
                self.walk_owner_type(owner, pointee, active, map, d);
            }
            TypeView::Function(p) => {
                self.walk_owner_type(owner, p.ret(), active, map, d);
                for &x in t.params(&p) {
                    self.walk_owner_type(owner, x, active, map, d);
                }
                match t.exc_spec(&p) {
                    ExcSpec::NoexceptExpr { expr, .. } => {
                        self.walk_owner_expr(owner, expr, active, map, d);
                    }
                    ExcSpec::DependentNoexcept(pr) => {
                        self.walk_owner_operand(owner, ExprOperand::Profile(pr), active, map, d);
                    }
                    ExcSpec::Dynamic(l) => {
                        for &x in t.type_list_types(l) {
                            self.walk_owner_type(owner, x, active, map, d);
                        }
                    }
                    ExcSpec::None
                    | ExcSpec::Nothrow
                    | ExcSpec::NothrowAttr
                    | ExcSpec::DynamicNone
                    | ExcSpec::BasicNoexcept
                    | ExcSpec::Deferred(_) => {}
                }
            }
            TypeView::DependentName { nns, .. } => {
                self.walk_owner_nns(owner, nns, active, map, d);
            }
            TypeView::TemplateSpecialization { name, args, .. } => {
                self.walk_owner_template_name(owner, name, active, map, d);
                self.walk_owner_arg_list(owner, args, active, map, d);
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.walk_owner_nns(owner, nns, active, map, d);
                self.walk_owner_arg_list(owner, args, active, map, d);
            }
            TypeView::PackIndexing { pattern, index, selected } => {
                self.walk_owner_type(owner, pattern, active, map, d);
                self.walk_owner_operand(owner, index, active, map, d);
                if let Some(s) = selected {
                    self.walk_owner_type(owner, s, active, map, d);
                }
            }
            TypeView::Decltype { expr, .. } => {
                self.walk_owner_expr(owner, expr, active, map, d);
            }
            TypeView::DependentDecltype(pr) => {
                self.walk_owner_operand(owner, ExprOperand::Profile(pr), active, map, d);
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.walk_owner_expr(owner, e, active, map, d),
                TypeOfOperand::Type(x) => self.walk_owner_type(owner, x, active, map, d),
                TypeOfOperand::Profile(pr) => {
                    self.walk_owner_operand(owner, ExprOperand::Profile(pr), active, map, d);
                }
            },
            TypeView::Auto { deduced, args, .. } => {
                if let Some(x) = deduced {
                    self.walk_owner_type(owner, x, active, map, d);
                }
                if let Some(l) = args {
                    self.walk_owner_arg_list(owner, l, active, map, d);
                }
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.walk_owner_template_name(owner, name, active, map, d);
                if let Some(x) = deduced {
                    self.walk_owner_type(owner, x, active, map, d);
                }
            }
        }
    }

    fn walk_owner_operand(
        &self,
        owner: DeclId,
        op: ExprOperand,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        match op {
            ExprOperand::Expr(e) => self.walk_owner_expr(owner, e, active, map, depth),
            ExprOperand::Profile(pr) => {
                if let Some(e) = self.ast.types.profile_expr(pr) {
                    self.walk_owner_expr(owner, e, active, map, depth);
                }
            }
        }
    }

    fn walk_owner_template_name(
        &self,
        owner: DeclId,
        tn: TemplateNameId,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        if depth > MAX_PACK_WALK_DEPTH {
            return;
        }
        if !active.is_empty() && !OwnerPackMap::extend_map(&mut map.templates, tn, active) {
            return;
        }
        let d = depth + 1;
        match self.ast.types.template_name_view(tn) {
            TemplateName::Qualified { nns, underlying, .. } => {
                self.walk_owner_nns(owner, nns, active, map, d);
                self.walk_owner_template_name(owner, underlying, active, map, d);
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.walk_owner_nns(owner, nns, active, map, d);
            }
            TemplateName::SubstTemplateTemplateParm { replacement, .. } => {
                self.walk_owner_template_name(owner, replacement, active, map, d);
            }
            TemplateName::Using { underlying, .. } => {
                self.walk_owner_template_name(owner, underlying, active, map, d);
            }
            TemplateName::Template(_)
            | TemplateName::TemplateTemplateParm { .. }
            | TemplateName::CanonTemplateTemplateParm { .. }
            | TemplateName::SubstTemplateTemplateParmPack { .. }
            | TemplateName::Overloaded(_)
            | TemplateName::Splice { .. }
            | TemplateName::SpliceProfile(_) => {}
        }
    }

    fn walk_owner_arg_list(
        &self,
        owner: DeclId,
        l: ArgListId,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        for &a in self.ast.types.args(l) {
            self.walk_owner_arg(owner, a, active, map, depth);
        }
    }

    fn walk_owner_arg(
        &self,
        owner: DeclId,
        a: TemplateArg,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        if depth > MAX_PACK_WALK_DEPTH {
            return;
        }
        let d = depth + 1;
        match a.view() {
            ArgView::Null | ArgView::Value { .. } => {}
            ArgView::Type(q) => self.walk_owner_type(owner, q, active, map, d),
            ArgView::Template(tn) => self.walk_owner_template_name(owner, tn, active, map, d),
            ArgView::TemplateExpansion { name, .. } => {
                self.walk_owner_template_name(owner, name, active, map, d);
            }
            ArgView::Expr { expr, .. } => self.walk_owner_expr(owner, expr, active, map, d),
            ArgView::Profile(pr) => {
                self.walk_owner_operand(owner, ExprOperand::Profile(pr), active, map, d);
            }
            ArgView::Pack(l) => self.walk_owner_arg_list(owner, l, active, map, d),
        }
    }

    fn walk_owner_nns(
        &self,
        owner: DeclId,
        n: NnsId,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        if depth > MAX_PACK_WALK_DEPTH {
            return;
        }
        let d = depth + 1;
        match self.ast.types.nns_view(n) {
            Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. } => {}
            Nns::Type { prefix, ty, .. } => {
                if let Some(p) = prefix {
                    self.walk_owner_nns(owner, p, active, map, d);
                }
                self.walk_owner_type(owner, ty, active, map, d);
            }
            Nns::Identifier { prefix, .. } => {
                if let Some(p) = prefix {
                    self.walk_owner_nns(owner, p, active, map, d);
                }
            }
            Nns::Splice(e) => self.walk_owner_expr(owner, e, active, map, d),
        }
    }

    fn walk_owner_name(
        &self,
        owner: DeclId,
        name: DeclName,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        match self.ast.names.view(name) {
            DeclNameView::Conversion(t) => self.walk_owner_type(owner, t, active, map, depth + 1),
            DeclNameView::Constructor(t) | DeclNameView::Destructor(t) => {
                self.walk_owner_type(owner, QualType::unqual(t), active, map, depth + 1);
            }
            DeclNameView::Empty
            | DeclNameView::Identifier(_)
            | DeclNameView::Operator(_)
            | DeclNameView::LiteralOperator(_)
            | DeclNameView::DeductionGuide(_) => {}
        }
    }

    fn push_expr_pack_range(&self, root: ExprId, packs: &[PackId], map: &mut OwnerPackMap) {
        let sm = self.diags.sm();
        let lo = self.ast.begin_loc(root);
        let hi = self.ast.end_loc(root);
        if lo.is_valid() && hi.is_valid() && !token_cmp(sm, hi, lo).is_lt() {
            map.ranges.push(PackRange { lo, hi, packs: packs.to_vec() });
        }
    }

    #[allow(clippy::too_many_lines)]
    fn walk_owner_expr(
        &self,
        owner: DeclId,
        e: ExprId,
        active: &[PackId],
        map: &mut OwnerPackMap,
        depth: u32,
    ) {
        if depth > MAX_PACK_WALK_DEPTH {
            return;
        }
        if active.is_empty() {
            if !map.outer_seen_exprs.insert(e) {
                return;
            }
        } else if !OwnerPackMap::extend_map(&mut map.exprs, e, active) {
            return;
        }
        let ex = &self.ast.exprs;
        let n = ex.get(e);
        let d = depth + 1;
        match n.kind() {
            ExprKind::PackExpansionExpr => {
                if let Some(pat) = ex.first_child(e, &self.ast.lists) {
                    let mut added = Vec::new();
                    self.collect_expr_pack_ids(pat, owner, &mut added);
                    let combined = Self::union_packs(active, &added);
                    if !combined.is_empty() {
                        self.push_expr_pack_range(pat, &combined, map);
                    }
                    self.walk_owner_expr(owner, pat, &combined, map, d);
                }
                return;
            }
            ExprKind::CXXFoldExpr => {
                let mut ops = Vec::new();
                ex.children_into(e, &self.ast.lists, &mut ops);
                for &op in &ops {
                    let is_pack_op =
                        ops.len() == 1 || ex.get(op).deps().contains(ExprDeps::UNEXPANDED_PACK);
                    if is_pack_op {
                        let mut added = Vec::new();
                        self.collect_expr_pack_ids(op, owner, &mut added);
                        let combined = Self::union_packs(active, &added);
                        if !combined.is_empty() {
                            self.push_expr_pack_range(op, &combined, map);
                        }
                        self.walk_owner_expr(owner, op, &combined, map, d);
                    } else {
                        self.walk_owner_expr(owner, op, active, map, d);
                    }
                }
                return;
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(args) = ArgListId::from_raw(n.b()) {
                    self.walk_owner_arg_list(owner, args, active, map, d);
                }
            }
            ExprKind::DependentScopeDeclRefExpr => {
                if let Some(q) = NnsId::from_raw(n.a()) {
                    self.walk_owner_nns(owner, q, active, map, d);
                }
                if ex.conv_written_type(e).is_none() {
                    self.walk_owner_name(
                        owner,
                        self.ast.dependent_scope_ref_name(e),
                        active,
                        map,
                        d,
                    );
                }
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                if ex.conv_written_type(e).is_none() {
                    self.walk_owner_name(owner, self.ast.dependent_member_name(e), active, map, d);
                }
            }
            ExprKind::CXXPseudoDestructorExpr => {
                self.walk_owner_type(owner, ex.pseudo_destructor(e).2, active, map, d);
            }
            ExprKind::CXXNewExpr => {
                self.walk_owner_type(owner, ex.new_extra(e).allocated_ty, active, map, d);
            }
            ExprKind::CXXTypeidExpr => {
                if let TypeidOperand::Type(t) = ex.typeid_operand(e) {
                    self.walk_owner_type(owner, t, active, map, d);
                }
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                if let Some(t) = ex.trait_type_arg(e) {
                    self.walk_owner_type(owner, t, active, map, d);
                }
            }
            ExprKind::TypeTraitExpr => {
                for t in self.ast.lists.iter::<QualType>(ex.type_trait_args(e)) {
                    self.walk_owner_type(owner, t, active, map, d);
                }
            }
            ExprKind::ArrayTypeTraitExpr => {
                self.walk_owner_type(owner, ex.array_trait_type(e), active, map, d);
                if let Some(dim) = ex.array_trait(e).dim {
                    self.walk_owner_expr(owner, dim, active, map, d);
                }
            }
            ExprKind::OffsetOfExpr => {
                if let Some((t, comps)) = ex.offsetof_pattern(e) {
                    self.walk_owner_type(owner, t, active, map, d);
                    for c in comps {
                        if let OffsetofComponent::Index { index, .. } = *c {
                            self.walk_owner_expr(owner, index, active, map, d);
                        }
                    }
                }
            }
            ExprKind::VAArgExpr => {
                self.walk_owner_type(owner, ex.va_arg(e).1, active, map, d);
            }
            ExprKind::GenericSelectionExpr => {
                let lists = &self.ast.lists;
                if let GenericControl::Type(t, _) = ex.generic_control(e, lists) {
                    self.walk_owner_type(owner, t, active, map, d);
                }
                for a in ex.generic_assocs(e, lists) {
                    if let Some(t) = a.ty {
                        self.walk_owner_type(owner, t, active, map, d);
                    }
                }
            }
            ExprKind::CXXReflectExpr => match ex.reflect_operand(e) {
                Reflectee::Type(t) => self.walk_owner_type(owner, t, active, map, d),
                Reflectee::Template(tn) => {
                    self.walk_owner_template_name(owner, tn, active, map, d);
                }
                _ => {}
            },
            ExprKind::RequiresExpr => {
                if let Some(rq) = self.ast.requires_of(e) {
                    for p in self.ast.lists.iter::<DeclId>(rq.params) {
                        if let Some(t) = self.ast.decls.get(p).ty() {
                            self.walk_owner_type(owner, t, active, map, d);
                        }
                    }
                    for r in self.ast.templates.requirements(rq) {
                        match *r {
                            Requirement::Simple(x) | Requirement::Nested(x) => {
                                self.walk_owner_expr(owner, x, active, map, d);
                            }
                            Requirement::Compound { expr, constraint, .. } => {
                                self.walk_owner_expr(owner, expr, active, map, d);
                                if let Some(c) = constraint {
                                    self.walk_owner_expr(owner, c, active, map, d);
                                }
                            }
                            Requirement::Type(t, _) => {
                                self.walk_owner_type(owner, t, active, map, d);
                            }
                        }
                    }
                }
                return;
            }
            k if k.is_cast() => {
                if let Some(t) = ex.cast_written_type(e) {
                    self.walk_owner_type(owner, t, active, map, d);
                }
            }
            ExprKind::CXXTemporaryObjectExpr
            | ExprKind::CXXUnresolvedConstructExpr
            | ExprKind::CompoundLiteralExpr
            | ExprKind::CXXScalarValueInitExpr => {
                self.walk_owner_type(owner, n.ty(), active, map, d);
            }
            _ => {}
        }
        if let Some(t) = ex.conv_written_type(e) {
            self.walk_owner_type(owner, t, active, map, d);
        }
        if let Some(&l) = self.ast.templates.expr_targs.get(e) {
            self.walk_owner_arg_list(owner, l, active, map, d);
        }
        if let Some(&q) = self.ast.templates.expr_nns.get(e) {
            self.walk_owner_nns(owner, q, active, map, d);
        }
        for k in ex.children(e, &self.ast.lists) {
            self.walk_owner_expr(owner, k, active, map, d);
        }
    }

    /// Collects the written template parameter lists of the template or
    /// partial specialization instantiated by `info` (across all of its
    /// redeclarations so forward-declared and defined patterns match).
    fn spec_written_param_lists(&self, info: &SpecInfo) -> Vec<TemplateParamListId> {
        let mut lists = Vec::new();
        let push_unique = |lists: &mut Vec<TemplateParamListId>, pl: TemplateParamListId| {
            if !lists.contains(&pl) {
                lists.push(pl);
            }
        };
        if info.from_args.is_some() {
            let written_from = WrittenRefs::subst_written_decl(&self.ast, info.from);
            for rd in self.ast.redecls_of(written_from) {
                if let Some((_, p)) = self.ast.partial_spec_info(rd) {
                    push_unique(&mut lists, p.params);
                }
            }
            if !lists.is_empty() {
                return lists;
            }
        }
        let mut written_tmpl = WrittenRefs::subst_written_decl(&self.ast, info.template);
        if let Some(tinfo) = self.ast.template_info(written_tmpl)
            && let Some(pat) = tinfo.pattern
            && let Some((wpat, _)) = self.written_pattern_and_specs_for(pat)
            && let Some(wtmpl) = self.ast.described_template(wpat)
        {
            written_tmpl = wtmpl;
        }
        if let Some(tinfo) = self.ast.template_info(written_tmpl) {
            push_unique(&mut lists, tinfo.params);
            if let Some(pat) = tinfo.pattern {
                for rd in self.ast.redecls_of(pat) {
                    if let Some(rt) = self.ast.described_template(rd)
                        && let Some(rtinfo) = self.ast.template_info(rt)
                    {
                        push_unique(&mut lists, rtinfo.params);
                    }
                }
            }
        }
        lists
    }

    fn collect_spec_empty_packs(&self, specs: &[DeclId]) -> FxHashSet<DeclId> {
        let mut empty = FxHashSet::default();
        for &spec in specs {
            let mut cur = Some(spec);
            for _ in 0..16 {
                let Some(d) = cur else { break };
                if let Some((_, info)) = self.ast.spec_info(d) {
                    let args = info.from_args.unwrap_or(info.args);
                    let arg_slice = self.ast.types.args(args);
                    let has_empty = arg_slice.iter().any(|a| {
                        matches!(a.view(), ArgView::Pack(p) if self.ast.types.args(p).is_empty())
                    });
                    if has_empty {
                        let param_lists = self.spec_written_param_lists(info);
                        for (idx, &a) in arg_slice.iter().enumerate() {
                            if matches!(
                                a.view(),
                                ArgView::Pack(p) if self.ast.types.args(p).is_empty()
                            ) {
                                for &pl in &param_lists {
                                    let list = self.ast.templates.param_list(pl).params;
                                    if let Some(parm) = self.ast.lists.at::<DeclId>(list, idx) {
                                        empty.insert(self.canonical_written_parm(parm));
                                    }
                                }
                            }
                        }
                    }
                }
                cur = self.ast.decls.get(d).ctx();
            }
        }
        empty
    }

    fn enclosing_template_decl(&self, pat: DeclId) -> Option<DeclId> {
        let mut cur = self.ast.decls.get(pat).ctx();
        for _ in 0..16 {
            let d = cur?;
            if let Some(t) = self.template_of(d) {
                return Some(self.ast.first(t));
            }
            cur = self.ast.decls.get(d).ctx();
        }
        None
    }

    fn miss_covers_decl(
        &self,
        miss_by_spec: &FxHashMap<DeclId, Vec<Loc>>,
        specs: &[DeclId],
        pat_template: Option<DeclId>,
        tu: DeclId,
        pat_loc: Loc,
    ) -> bool {
        if miss_by_spec.contains_key(&tu) {
            return true;
        }
        let ast = &self.ast;
        for candidate in specs.iter().copied().chain(pat_template) {
            let spec_loc = ast.decls.get(candidate).loc();
            if let Some(locs) = miss_by_spec.get(&candidate)
                && locs.iter().any(|&l| l == pat_loc || l == spec_loc)
            {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_ast::Ast;
    use kiln_ast::builder::DeclHead;
    use kiln_ast::decl::TagKind;
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{ExcSpec, FuncInfo, Nns, TagKeyword, TypeContext};
    use kiln_ast::written_refs::{
        PatternNode, REF_DEPENDENT, RefLookup, RefQualifier, RefRole, SpecMiss, SpecMissFrame,
        SpecRef, WrittenRef, WrittenRefId,
    };
    use kiln_ast::{ArgListId, DeclId, QualType};
    use kiln_diag::{DiagEngine, DiagId, DiagOptions, MemorySink};
    use kiln_source::symbol::Interner;
    use kiln_source::{Loc, SourceManager, Span};

    use crate::Sema;
    use crate::target::{Arch, Target};

    fn with_fixture(
        begin_after_x: bool,
        f: impl FnOnce(&mut Sema<'_, '_>, &MemorySink, DeclId, DeclId, DeclId, WrittenRefId, Loc),
    ) {
        let sm = SourceManager::new();
        let src = "template<class T> struct Pass { typename T::X (*g)(typename T::X), (*h)(typename T::X); };";
        let fid = sm.add_virtual("t.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let at_x = base.with_offset(u32::try_from(src.rfind('X').unwrap()).unwrap());
        let at_h = base.with_offset(u32::try_from(src.rfind('h').unwrap()).unwrap());
        let begin_s = if begin_after_x {
            at_x.with_offset(1)
        } else {
            base.with_offset(u32::try_from(src.find("typename").unwrap()).unwrap())
        };

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let pass_sym = interner.intern("Pass");
        let h_sym = interner.intern("h");
        let x_sym = interner.intern("X");
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);

        let tu = s.ast.tu;
        let pass_pat = s.ast.builder().record(
            DeclHead::new(tu, DeclName::ident(pass_sym), base.with_offset(25)),
            TagKind::Struct,
            None,
        );
        let t_ty = s.ast.types.template_type_parm(pass_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);
        let fn_pat_ty = s.ast.types.function(dep_x, &[dep_x], FuncInfo::default(), ExcSpec::None);
        let fnptr_pat_ty = s.ast.types.pointer_to(fn_pat_ty);
        let pat_h = s.ast.builder().field(
            DeclHead::new(pass_pat, DeclName::ident(h_sym), at_h),
            fnptr_pat_ty,
            None,
            0,
        );
        let _ = s.ast.decls.cold.begin_loc.insert(pat_h, begin_s);

        let proto_param = s.ast.builder().param(pass_pat, DeclName::EMPTY, at_x, dep_x, 0, 0);
        s.ast.written_refs.note_prototype_param(proto_param, Some(pat_h));

        let wid = s
            .ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(at_x, at_x.with_offset(1)),
                entity: None,
                found: None,
                enclosing: Some(proto_param),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .expect("written ref");
        s.ast.written_refs.note_pattern_node(PatternNode::Type(dep_x, at_x), wid);

        let spec_pass = s.ast.builder().class_spec(
            pass_pat,
            ArgListId::EMPTY,
            ArgListId::EMPTY,
            TagKind::Struct,
        );
        let fn_inst_ty = s.ast.types.function(
            QualType::INT,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let fnptr_inst_ty = s.ast.types.pointer_to(fn_inst_ty);
        let inst_h = s.ast.builder().field(
            DeclHead::new(spec_pass, DeclName::ident(h_sym), at_h),
            fnptr_inst_ty,
            None,
            0,
        );
        s.ast.templates.set_instantiated_from(inst_h, pat_h);

        f(&mut s, &sink, spec_pass, pat_h, inst_h, wid, at_x);
    }

    #[test]
    fn wp4755_verifier_flags_silent_drop_and_accepts_row_or_miss() {
        // 1. Silent drop (neither row nor miss) triggers drv_verify_written_refs.
        with_fixture(false, |s, sink, spec, _, _, _, at_x| {
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 1, "{diags:?}");
            assert_eq!(diags[0].id, Some(DiagId::drv_verify_written_refs));
            assert!(
                diags[0].message.contains("dependent type 'X' in instantiated declaration 'h'"),
                "{}",
                diags[0].message
            );

            // 2. Adding a fail-closed spec-miss clears the verifier fault.
            s.ast.written_refs.note_spec_miss(SpecMiss {
                spec,
                at: at_x,
                frame: SpecMissFrame::Instantiation,
            });
            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
        });

        // 3. A live SpecRef row for `spec` satisfies the verifier.
        with_fixture(false, |s, sink, spec, _, _, wid, _| {
            s.ast.written_refs.push_spec(SpecRef {
                entry: wid,
                spec,
                entity: Some(spec),
                found: None,
                adl: None,
                udir: None,
                naming_class: None,
                routes: None,
                flags: 0,
                how: RefLookup::Qualified,
                unkeyed: 0,
            });
            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
        });

        // 4. A dropped (SPEC_DEAD) row alone does not satisfy the verifier.
        with_fixture(false, |s, sink, spec, _, _, wid, _| {
            s.ast.written_refs.push_spec(SpecRef {
                entry: wid,
                spec,
                entity: Some(spec),
                found: None,
                adl: None,
                udir: None,
                naming_class: None,
                routes: None,
                flags: 0,
                how: RefLookup::Qualified,
                unkeyed: 0,
            });
            s.ast.written_refs.drop_specs_since(0, |d| d == spec);
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 1, "{diags:?}");
            assert_eq!(diags[0].id, Some(DiagId::drv_verify_written_refs));
        });

        // 5. An occurrence before `begin_loc` (template-head) is not flagged.
        with_fixture(true, |s, sink, _, _, _, _, _| {
            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
        });
    }

    fn push_dep_proto_ref(
        s: &mut Sema<'_, '_>,
        f_pat: DeclId,
        pat_owner: DeclId,
        dep_x: QualType,
        at_x: Loc,
    ) -> WrittenRefId {
        let p = s.ast.builder().param(f_pat, DeclName::EMPTY, at_x, dep_x, 0, 0);
        s.ast.written_refs.note_prototype_param(p, Some(pat_owner));
        let wid = s
            .ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(at_x, at_x.with_offset(1)),
                entity: None,
                found: None,
                enclosing: Some(p),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .expect("written ref");
        s.ast.written_refs.note_pattern_node(PatternNode::Type(dep_x, at_x), wid);
        wid
    }

    fn add_local_decl_pair(
        s: &mut Sema<'_, '_>,
        kind: kiln_ast::decl::DeclKind,
        (f_pat, f_spec): (DeclId, DeclId),
        name: kiln_source::symbol::Symbol,
        (begin, at_name, at_x): (Loc, Loc, Loc),
        (dep_x, pat_ty, inst_ty): (QualType, QualType, QualType),
    ) -> (DeclId, DeclId, WrittenRefId) {
        use kiln_ast::decl::{DeclKind, VarSpec};
        let (pat, inst) = match kind {
            DeclKind::Var => (
                s.ast.builder().var(
                    DeclHead::new(f_pat, DeclName::ident(name), at_name),
                    pat_ty,
                    VarSpec::new(),
                    None,
                ),
                s.ast.builder().var(
                    DeclHead::new(f_spec, DeclName::ident(name), at_name),
                    inst_ty,
                    VarSpec::new(),
                    None,
                ),
            ),
            _ => (
                s.ast.builder().typedef(
                    DeclHead::new(f_pat, DeclName::ident(name), at_name),
                    kind,
                    pat_ty,
                    None,
                ),
                s.ast.builder().typedef(
                    DeclHead::new(f_spec, DeclName::ident(name), at_name),
                    kind,
                    inst_ty,
                    None,
                ),
            ),
        };
        let _ = s.ast.decls.cold.begin_loc.insert(pat, begin);
        let wid = push_dep_proto_ref(s, f_pat, pat, dep_x, at_x);
        (pat, inst, wid)
    }

    fn push_live_spec_ref(s: &mut Sema<'_, '_>, entry: WrittenRefId, spec: DeclId) {
        s.ast.written_refs.push_spec(SpecRef {
            entry,
            spec,
            entity: Some(spec),
            found: None,
            adl: None,
            udir: None,
            naming_class: None,
            routes: None,
            flags: 0,
            how: RefLookup::Qualified,
            unkeyed: 0,
        });
    }

    #[test]
    fn wp4755_verifier_flags_local_var_typedef_and_alias_silent_drops() {
        use kiln_ast::decl::{DeclKind, FnSpec};

        let sm = SourceManager::new();
        let src = "template<class T> void f() { typename T::X (*c)(typename T::X), (*d)(typename T::X); typedef typename T::X (*td1)(typename T::X), (*td2)(typename T::X); using ta = typename T::X (*)(typename T::X); }";
        let fid = sm.add_virtual("local.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let off =
            |needle: &str| base.with_offset(u32::try_from(src.find(needle).unwrap()).unwrap());

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let (f_sym, d_sym, td2_sym, ta_sym, x_sym) = (
            interner.intern("f"),
            interner.intern("d"),
            interner.intern("td2"),
            interner.intern("ta"),
            interner.intern("X"),
        );
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);

        let tu = s.ast.tu;
        let void_fn_ty =
            s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let mk_fn = |s: &mut Sema<'_, '_>| {
            s.ast.builder().function(
                DeclHead::new(tu, DeclName::ident(f_sym), off("f()")),
                DeclKind::Function,
                void_fn_ty,
                FnSpec::new(),
                None,
            )
        };
        let (f_pat, f_spec) = (mk_fn(&mut s), mk_fn(&mut s));
        s.ast.templates.set_instantiated_from(f_spec, f_pat);

        let t_ty = s.ast.types.template_type_parm(f_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);
        let fn_pat_ty = s.ast.types.function(dep_x, &[dep_x], FuncInfo::default(), ExcSpec::None);
        let fn_inst_ty = s.ast.types.function(
            QualType::INT,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let tys = (dep_x, s.ast.types.pointer_to(fn_pat_ty), s.ast.types.pointer_to(fn_inst_ty));

        let defs = [
            (
                DeclKind::Var,
                d_sym,
                off("typename T::X (*c)"),
                off("(*d)").with_offset(2),
                off("(*d)(typename T::X)").with_offset(17),
            ),
            (
                DeclKind::Typedef,
                td2_sym,
                off("typedef typename"),
                off("(*td2)").with_offset(2),
                off("(*td2)(typename T::X)").with_offset(19),
            ),
            (
                DeclKind::TypeAlias,
                ta_sym,
                off("using ta"),
                off("ta ="),
                off("(*)(typename T::X)").with_offset(16),
            ),
        ];
        let pairs: Vec<_> = defs
            .into_iter()
            .map(|(k, sym, b, n, x)| {
                add_local_decl_pair(&mut s, k, (f_pat, f_spec), sym, (b, n, x), tys)
            })
            .collect();

        assert!(s.push_inst_frame(
            crate::templ::stack::FrameKind::FunctionSpec,
            f_spec,
            f_pat,
            off("(*d)"),
        ));
        for &(pat, inst, _) in &pairs {
            s.note_verified_inst_pattern(inst, pat);
        }
        s.pop_inst_frame();

        s.report_written_ref_faults();
        let diags = sink.take();
        assert_eq!(diags.len(), 3, "{diags:?}");
        assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
        for name in ["'d'", "'td2'", "'ta'"] {
            assert!(diags.iter().any(|d| d.message.contains(name)), "{diags:?}");
        }

        for &(_, _, entry) in &pairs {
            push_live_spec_ref(&mut s, entry, f_spec);
        }
        s.report_written_ref_faults();
        assert!(sink.take().is_empty());
    }

    fn with_catch_fixture(
        f: impl FnOnce(&mut Sema<'_, '_>, &MemorySink, DeclId, [WrittenRefId; 2]),
    ) {
        use kiln_ast::decl::{DeclKind, FnSpec, VarSpec};

        let sm = SourceManager::new();
        let src = "template<class T> void f() { try {} catch (typename T::X (*q)(typename T::X)) {} try {} catch (typename T::X (*)(typename T::X)) {} }";
        let fid = sm.add_virtual("catch.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let off =
            |needle: &str| base.with_offset(u32::try_from(src.find(needle).unwrap()).unwrap());

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let (f_sym, q_sym, x_sym) =
            (interner.intern("f"), interner.intern("q"), interner.intern("X"));
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);

        let tu = s.ast.tu;
        let void_fn_ty =
            s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let mk_fn = |s: &mut Sema<'_, '_>| {
            s.ast.builder().function(
                DeclHead::new(tu, DeclName::ident(f_sym), off("f()")),
                DeclKind::Function,
                void_fn_ty,
                FnSpec::new(),
                None,
            )
        };
        let (f_pat, f_spec) = (mk_fn(&mut s), mk_fn(&mut s));
        s.ast.templates.set_instantiated_from(f_spec, f_pat);

        let t_ty = s.ast.types.template_type_parm(f_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);
        let fn_pat_ty = s.ast.types.function(dep_x, &[dep_x], FuncInfo::default(), ExcSpec::None);
        let fn_inst_ty = s.ast.types.function(
            QualType::INT,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let (pat_ty, inst_ty) =
            (s.ast.types.pointer_to(fn_pat_ty), s.ast.types.pointer_to(fn_inst_ty));
        let exc_spec = VarSpec::new().with_exception_var(true);

        let mut make_handler = |name: DeclName, begin: Loc, at_name: Loc, at_x: Loc| {
            let pat =
                s.ast.builder().var(DeclHead::new(f_pat, name, at_name), pat_ty, exc_spec, None);
            let _ = s.ast.decls.cold.begin_loc.insert(pat, begin);
            let wid = push_dep_proto_ref(&mut s, f_pat, pat, dep_x, at_x);
            let inst =
                s.ast.builder().var(DeclHead::new(f_spec, name, at_name), inst_ty, exc_spec, None);
            (pat, inst, wid)
        };
        let named = make_handler(
            DeclName::ident(q_sym),
            off("typename T::X (*q)"),
            off("(*q)").with_offset(2),
            off("(*q)(typename T::X)").with_offset(17),
        );
        let unnamed = make_handler(
            DeclName::EMPTY,
            off("typename T::X (*)"),
            off("(*)").with_offset(2),
            off("(*)(typename T::X)").with_offset(16),
        );

        assert!(s.push_inst_frame(
            crate::templ::stack::FrameKind::FunctionSpec,
            f_spec,
            f_pat,
            off("(*q)"),
        ));
        for &(pat, inst, _) in &[named, unnamed] {
            s.note_verified_inst_pattern(inst, pat);
        }
        s.pop_inst_frame();

        f(&mut s, &sink, f_spec, [named.2, unnamed.2]);
    }

    #[test]
    fn wp4805_verifier_flags_named_and_unnamed_catch_handler_silent_drops() {
        // 1. Silent drop on both named and unnamed catch handlers triggers drv_verify_written_refs.
        with_catch_fixture(|s, sink, _, _| {
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 2, "{diags:?}");
            assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
            assert!(diags.iter().any(|d| d.message.contains("declaration 'q'")), "{diags:?}");
            assert!(
                diags.iter().any(|d| d.message.contains("declaration '<unnamed>'")),
                "{diags:?}"
            );
        });

        // 2. Live SpecRef rows satisfy the verifier for both handlers.
        with_catch_fixture(|s, sink, f_spec, wids| {
            for wid in wids {
                push_live_spec_ref(s, wid, f_spec);
            }
            s.report_written_ref_faults();
            assert!(sink.take().is_empty());
        });

        // 3. Dropped (SPEC_DEAD) rows do not satisfy the verifier.
        with_catch_fixture(|s, sink, f_spec, wids| {
            for wid in wids {
                push_live_spec_ref(s, wid, f_spec);
            }
            s.ast.written_refs.drop_specs_since(0, |d| d == f_spec);
            s.report_written_ref_faults();
            let diags = sink.take();
            assert_eq!(diags.len(), 2, "{diags:?}");
            assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
        });
    }

    #[test]
    fn wp4805_verifier_flags_member_template_param_under_outer_class_spec() {
        use kiln_ast::decl::{DeclKind, FnSpec, TagKind};

        let sm = SourceManager::new();
        let src = "template<class T> struct C { template<class U> void mt(typename T::X p, U) { (void)p; } };";
        let fid = sm.add_virtual("member_tmpl_param.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let off =
            |needle: &str| base.with_offset(u32::try_from(src.find(needle).unwrap()).unwrap());

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let (c_sym, mt_sym, p_sym, x_sym) = (
            interner.intern("C"),
            interner.intern("mt"),
            interner.intern("p"),
            interner.intern("X"),
        );
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);

        let tu = s.ast.tu;
        let empty_params = s.ast.builder().template_param_list(base, base, base, 0, &[], None);
        let void_fn_ty =
            s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);

        let c_pat = s.ast.builder().record(
            DeclHead::new(tu, DeclName::ident(c_sym), off("C {")),
            TagKind::Struct,
            None,
        );
        let c_tmpl =
            s.ast.builder().template_decl(DeclKind::ClassTemplate, c_pat, empty_params, None);
        let c_args = s.ast.types.arg_list(&[]);
        let c_spec = s.ast.builder().class_spec(c_tmpl, c_args, c_args, TagKind::Struct);
        s.ast.templates.set_instantiated_from(c_spec, c_pat);

        let mk_mt = |s: &mut Sema<'_, '_>, parent: DeclId| {
            let fn_d = s.ast.builder().function(
                DeclHead::new(parent, DeclName::ident(mt_sym), off("mt(")),
                DeclKind::CXXMethod,
                void_fn_ty,
                FnSpec::new(),
                None,
            );
            let _ =
                s.ast.builder().template_decl(DeclKind::FunctionTemplate, fn_d, empty_params, None);
            fn_d
        };
        let (mt_pat_fn, mt_inst_fn) = (mk_mt(&mut s, c_pat), mk_mt(&mut s, c_spec));
        assert!(s.ast.described_template(mt_inst_fn).is_some());

        let t_ty = s.ast.types.template_type_parm(c_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);

        let p_pat =
            s.ast.builder().param(mt_pat_fn, DeclName::ident(p_sym), off("p, U"), dep_x, 0, 0);
        let _ = s.ast.decls.cold.begin_loc.insert(p_pat, off("typename T::X p"));
        let p_wid = push_dep_proto_ref(
            &mut s,
            mt_pat_fn,
            p_pat,
            dep_x,
            off("typename T::X p").with_offset(12),
        );
        let p_inst = s.ast.builder().param(
            mt_inst_fn,
            DeclName::ident(p_sym),
            off("p, U"),
            QualType::INT,
            0,
            0,
        );
        assert!(s.push_inst_frame(
            crate::templ::stack::FrameKind::ClassInstantiation,
            c_spec,
            c_pat,
            off("C {"),
        ));
        s.note_verified_inst_pattern(p_inst, p_pat);
        s.pop_inst_frame();

        s.report_written_ref_faults();
        let diags = sink.take();
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].id, Some(DiagId::drv_verify_written_refs));
        assert!(diags[0].message.contains("'p'"), "{diags:?}");

        push_live_spec_ref(&mut s, p_wid, c_spec);
        s.report_written_ref_faults();
        assert!(sink.take().is_empty());
    }

    #[test]
    fn wp4805_verifier_flags_generic_lambda_local_and_catch_under_outer_fn_spec() {
        use kiln_ast::decl::{DeclKind, FnSpec, TagKind, VarSpec};

        let sm = SourceManager::new();
        let src = "template<class T> void f() { auto gl = [](auto u) { typename T::X v{}; try {} catch (typename T::X e) { (void)e; } (void)u; }; }";
        let fid = sm.add_virtual("generic_lambda_locals.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let off =
            |needle: &str| base.with_offset(u32::try_from(src.find(needle).unwrap()).unwrap());

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let (f_sym, op_sym, v_sym, e_sym, x_sym) = (
            interner.intern("f"),
            interner.intern("operator()"),
            interner.intern("v"),
            interner.intern("e"),
            interner.intern("X"),
        );
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);

        let tu = s.ast.tu;
        let empty_params = s.ast.builder().template_param_list(base, base, base, 0, &[], None);
        let void_fn_ty =
            s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let mk_fn = |s: &mut Sema<'_, '_>| {
            s.ast.builder().function(
                DeclHead::new(tu, DeclName::ident(f_sym), off("f()")),
                DeclKind::Function,
                void_fn_ty,
                FnSpec::new(),
                None,
            )
        };
        let (f_pat, f_spec) = (mk_fn(&mut s), mk_fn(&mut s));
        s.ast.templates.set_instantiated_from(f_spec, f_pat);

        let mk_gl = |s: &mut Sema<'_, '_>, owner: DeclId| {
            let closure = s.ast.builder().record(
                DeclHead::new(owner, DeclName::EMPTY, off("[](auto")),
                TagKind::Class,
                None,
            );
            let _ = s.ast.decls.cold.closure_owner.insert(closure, owner);
            let op = s.ast.builder().function(
                DeclHead::new(closure, DeclName::ident(op_sym), off("[](auto")),
                DeclKind::CXXMethod,
                void_fn_ty,
                FnSpec::new(),
                None,
            );
            let _ =
                s.ast.builder().template_decl(DeclKind::FunctionTemplate, op, empty_params, None);
            op
        };
        let (op_pat, op_inst) = (mk_gl(&mut s, f_pat), mk_gl(&mut s, f_spec));
        assert!(s.ast.described_template(op_inst).is_some());

        let t_ty = s.ast.types.template_type_parm(f_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);
        let exc_spec = VarSpec::new().with_exception_var(true);

        let mut mk_var = |sym, needle, begin, spec: VarSpec| {
            let pat = s.ast.builder().var(
                DeclHead::new(op_pat, DeclName::ident(sym), off(needle)),
                dep_x,
                spec,
                None,
            );
            let _ = s.ast.decls.cold.begin_loc.insert(pat, off(begin));
            let wid = push_dep_proto_ref(&mut s, op_pat, pat, dep_x, off(begin).with_offset(12));
            let inst = s.ast.builder().var(
                DeclHead::new(op_inst, DeclName::ident(sym), off(needle)),
                QualType::INT,
                spec,
                None,
            );
            (pat, inst, wid)
        };
        let (v_pat, v_inst, v_wid) = mk_var(v_sym, "v{}", "typename T::X v", VarSpec::new());
        let (e_pat, e_inst, e_wid) = mk_var(e_sym, "e) {", "typename T::X e", exc_spec);

        assert!(s.push_inst_frame(
            crate::templ::stack::FrameKind::FunctionSpec,
            f_spec,
            f_pat,
            off("f()"),
        ));
        s.note_verified_inst_pattern(v_inst, v_pat);
        s.note_verified_inst_pattern(e_inst, e_pat);
        s.pop_inst_frame();

        s.report_written_ref_faults();
        let diags = sink.take();
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
        assert!(diags.iter().any(|d| d.message.contains("'v'")), "{diags:?}");
        assert!(diags.iter().any(|d| d.message.contains("'e'")), "{diags:?}");

        push_live_spec_ref(&mut s, v_wid, f_spec);
        push_live_spec_ref(&mut s, e_wid, f_spec);
        s.report_written_ref_faults();
        assert!(sink.take().is_empty());
    }

    fn add_fn_type_catch_handler(
        s: &mut Sema<'_, '_>,
        f_pat: DeclId,
        specs: [DeclId; 2],
        name: DeclName,
        tys: [(QualType, QualType); 3],
        locs: [Loc; 5],
    ) -> (DeclId, [DeclId; 2], [WrittenRefId; 2]) {
        use kiln_ast::decl::VarSpec;

        let [(dep_x, dep_y), (fn_pat_ty, fn_inst_ty), (ptr_pat_ty, ptr_inst_ty)] = tys;
        let [begin, at_name, at_x, at_y, end] = locs;
        let exc_spec = VarSpec::new().with_exception_var(true);
        let pat =
            s.ast.builder().var(DeclHead::new(f_pat, name, at_name), ptr_pat_ty, exc_spec, None);
        s.ast.builder().set_written_decl_type(pat, fn_pat_ty);
        let _ = s.ast.decls.cold.begin_loc.insert(pat, begin);
        s.note_decl_type_span(pat, begin, begin, begin, end);
        let wid_x = s
            .ast
            .written_refs
            .push(WrittenRef {
                range: Span::new(at_x, at_x.with_offset(1)),
                entity: None,
                found: None,
                enclosing: Some(pat),
                qualifier: RefQualifier::NONE,
                role: RefRole::Type,
                flags: REF_DEPENDENT,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .expect("written ref");
        s.ast.written_refs.note_pattern_node(PatternNode::Type(dep_x, at_x), wid_x);
        let wid_y = push_dep_proto_ref(s, f_pat, pat, dep_y, at_y);

        let insts = specs.map(|spec| {
            let inst = s.ast.builder().var(
                DeclHead::new(spec, name, at_name),
                ptr_inst_ty,
                exc_spec,
                None,
            );
            s.ast.builder().set_written_decl_type(inst, fn_inst_ty);
            inst
        });
        (pat, insts, [wid_x, wid_y])
    }

    #[test]
    fn wp4805_verifier_flags_function_type_catch_handler_proto_params() {
        use kiln_ast::decl::{DeclKind, FnSpec};

        let sm = SourceManager::new();
        let src = "template<class T> void f() { try {} catch (typename T::X fn(typename T::Y)) {} try {} catch (typename T::X (typename T::Y)) {} }";
        let fid = sm.add_virtual("catch_fn_type.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let off = |n: &str| base.with_offset(u32::try_from(src.find(n).unwrap()).unwrap());

        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let outer_sym = interner.intern("f");
        let handler_sym = interner.intern("fn");
        let (x_sym, y_sym) = (interner.intern("X"), interner.intern("Y"));
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);

        let tu = s.ast.tu;
        let void_fn = s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let mk_fn = |s: &mut Sema<'_, '_>| {
            let head = DeclHead::new(tu, DeclName::ident(outer_sym), off("f()"));
            s.ast.builder().function(head, DeclKind::Function, void_fn, FnSpec::new(), None)
        };
        let (f_pat, f_spec1, f_spec2) = (mk_fn(&mut s), mk_fn(&mut s), mk_fn(&mut s));
        s.ast.templates.set_instantiated_from(f_spec1, f_pat);
        s.ast.templates.set_instantiated_from(f_spec2, f_pat);

        let t_ty = s.ast.types.template_type_parm(f_pat, 0, 0, false);
        let nns = s.ast.types.nns(Nns::Type { prefix: None, ty: t_ty.into(), template_kw: false });
        let dep_x = s.ast.types.dependent_name(TagKeyword::Typename, nns, x_sym);
        let dep_y = s.ast.types.dependent_name(TagKeyword::Typename, nns, y_sym);
        let proto_pat = s.ast.types.function(dep_x, &[dep_y], FuncInfo::default(), ExcSpec::None);
        let proto_inst = s.ast.types.function(
            QualType::INT,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let tys = [
            (dep_x, dep_y),
            (proto_pat, proto_inst),
            (s.ast.types.pointer_to(proto_pat), s.ast.types.pointer_to(proto_inst)),
        ];
        let specs = [f_spec1, f_spec2];
        let named_locs = [
            off("typename T::X fn"),
            off("fn("),
            off("X fn"),
            off("Y)) {} try"),
            off("fn(typename T::Y)) {}").with_offset(17),
        ];
        let unnamed_locs = [
            off("typename T::X ("),
            off("(typename T::Y)) {} }"),
            off("X ("),
            off("Y)) {} }"),
            off("(typename T::Y)) {} }").with_offset(15),
        ];
        let named = add_fn_type_catch_handler(
            &mut s,
            f_pat,
            specs,
            DeclName::ident(handler_sym),
            tys,
            named_locs,
        );
        let unnamed =
            add_fn_type_catch_handler(&mut s, f_pat, specs, DeclName::EMPTY, tys, unnamed_locs);
        for (i, &spec) in specs.iter().enumerate() {
            let kind = crate::templ::stack::FrameKind::FunctionSpec;
            assert!(s.push_inst_frame(kind, spec, f_pat, off("fn(")));
            for &(pat, insts, _) in &[named, unnamed] {
                s.note_verified_inst_pattern(insts[i], pat);
            }
            s.pop_inst_frame();
        }
        for &spec in &specs {
            push_live_spec_ref(&mut s, named.2[0], spec);
            push_live_spec_ref(&mut s, unnamed.2[0], spec);
        }
        push_live_spec_ref(&mut s, named.2[1], f_spec1);
        push_live_spec_ref(&mut s, unnamed.2[1], f_spec1);
        s.report_written_ref_faults();
        let diags = sink.take();
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert!(diags.iter().all(|d| d.id == Some(DiagId::drv_verify_written_refs)));
        assert!(diags.iter().all(|d| d.message.contains("'Y'")), "{diags:?}");
        assert!(diags.iter().any(|d| d.message.contains("'fn'")), "{diags:?}");
        assert!(diags.iter().any(|d| d.message.contains("'<unnamed>'")), "{diags:?}");
        push_live_spec_ref(&mut s, named.2[1], f_spec2);
        push_live_spec_ref(&mut s, unnamed.2[1], f_spec2);
        s.report_written_ref_faults();
        assert!(sink.take().is_empty());
    }

    #[test]
    fn wp4989_collect_spec_empty_packs_uses_partial_from_args() {
        use kiln_ast::decl::{DeclKind, TagKind};
        use kiln_ast::types::TemplateArg;

        let sm = SourceManager::new();
        let src = "template<class Fn> class FnRef;";
        let fid = sm.add_virtual("partial_pack.cpp", src.to_owned()).expect("file");
        let base = sm.file_span(fid).lo;
        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink);
        let target = Target::for_arch(Arch::X86_64);
        let interner = Arc::new(Interner::new());
        let name = interner.intern("FnRef");
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &diags, target);

        let tu = s.ast.tu;
        let mk_parm = |s: &mut Sema<'_, '_>, idx: u16, pack: bool| {
            s.ast.builder().template_type_parm(
                DeclHead::new(tu, DeclName::EMPTY, base),
                0,
                idx,
                pack,
                false,
            )
        };
        let prim_t = mk_parm(&mut s, 0, false);
        let prim_pack = mk_parm(&mut s, 1, true);
        let prim_params =
            s.ast.builder().template_param_list(base, base, base, 0, &[prim_t, prim_pack], None);
        let pat = s.ast.builder().record(
            DeclHead::new(tu, DeclName::ident(name), base),
            TagKind::Class,
            None,
        );
        let tmpl = s.ast.builder().template_decl(DeclKind::ClassTemplate, pat, prim_params, None);

        let part_ret = mk_parm(&mut s, 0, false);
        let part_pack_a = mk_parm(&mut s, 1, true);
        let part_pack_b = mk_parm(&mut s, 2, true);
        let part_params = s.ast.builder().template_param_list(
            base,
            base,
            base,
            0,
            &[part_ret, part_pack_a, part_pack_b],
            None,
        );
        let partial = s.ast.builder().class_partial_spec(
            DeclHead::new(tu, DeclName::ident(name), base),
            tmpl,
            part_params,
            ArgListId::EMPTY,
            TagKind::Class,
        );

        let empty_pack = TemplateArg::pack(ArgListId::EMPTY);
        let non_empty_pack =
            TemplateArg::pack(s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]));

        let set_from = |s: &mut Sema<'_, '_>, spec: DeclId, from: DeclId, args: ArgListId| {
            let (i, _) = s.ast.spec_info(spec).unwrap();
            s.ast.templates.update_spec(i, |info| {
                info.from = from;
                info.from_args = Some(args);
            });
        };

        // 1. Primary `args` has no pack (`[void()]`), partial `from_args` has empty pack at
        //    index 1 (`[void, <>]`): must record only `part_pack_a` (not `prim_pack`).
        let fn_ty = s.ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let primary_no_pack = s.ast.types.arg_list(&[TemplateArg::ty(fn_ty)]);
        let partial_empty_pack =
            s.ast.types.arg_list(&[TemplateArg::ty(QualType::VOID), empty_pack]);
        let spec_partial_empty =
            s.ast.builder().class_spec(tmpl, primary_no_pack, primary_no_pack, TagKind::Class);
        set_from(&mut s, spec_partial_empty, partial, partial_empty_pack);
        let got = s.collect_spec_empty_packs(&[spec_partial_empty]);
        assert_eq!(got.len(), 1);
        assert!(got.contains(&part_pack_a));
        assert!(!got.contains(&prim_pack));

        // 2. Partial `from_args` has empty pack at index 1 and non-empty pack at index 2
        //    (`[void, <>, <int>]`): must record `part_pack_a` and NOT `part_pack_b`.
        let partial_mixed =
            s.ast.types.arg_list(&[TemplateArg::ty(QualType::VOID), empty_pack, non_empty_pack]);
        let spec_partial_mixed =
            s.ast.builder().class_spec(tmpl, primary_no_pack, primary_no_pack, TagKind::Class);
        set_from(&mut s, spec_partial_mixed, partial, partial_mixed);
        let got = s.collect_spec_empty_packs(&[spec_partial_mixed]);
        assert_eq!(got.len(), 1);
        assert!(got.contains(&part_pack_a));
        assert!(!got.contains(&part_pack_b));

        // 3. Partial `from_args` has non-empty pack (`[void, <int>]`): must be empty.
        let partial_non_empty =
            s.ast.types.arg_list(&[TemplateArg::ty(QualType::VOID), non_empty_pack]);
        let spec_partial_non_empty =
            s.ast.builder().class_spec(tmpl, primary_no_pack, primary_no_pack, TagKind::Class);
        set_from(&mut s, spec_partial_non_empty, partial, partial_non_empty);
        assert!(s.collect_spec_empty_packs(&[spec_partial_non_empty]).is_empty());

        // 4. Primary `args` has empty pack (`[int, <>]`), partial `from_args` has no pack (`[int]`):
        //    must NOT falsely record an empty pack.
        let primary_empty_pack =
            s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT), empty_pack]);
        let partial_no_pack = s.ast.types.arg_list(&[TemplateArg::ty(QualType::INT)]);
        let spec_primary_only_empty = s.ast.builder().class_spec(
            tmpl,
            primary_empty_pack,
            primary_empty_pack,
            TagKind::Class,
        );
        set_from(&mut s, spec_primary_only_empty, partial, partial_no_pack);
        assert!(s.collect_spec_empty_packs(&[spec_primary_only_empty]).is_empty());
    }

    #[test]
    fn closure_nonrecording_and_spec_owner_guards() {
        use kiln_ast::decl::{DeclFlags, DeclKind, FnSpec};
        use kiln_ast::lambda::LambdaData;
        use kiln_ast::names::OverloadedOperator;

        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", "int x;\n".to_owned()).unwrap();
        let loc = sm.loc(file, 0);
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
        let target = Target::for_arch(Arch::AArch64);
        let ast = Ast::new(interner, TypeContext::new(target.types.clone()));
        let mut s = Sema::for_target(ast, &engine, target);
        s.ast.written_refs.set_on(true);
        s.set_verify_written_refs(true);
        let tu = s.ast.tu;

        let c_sym = s.ast.symbols().intern("C");
        let pat_c = s.ast.builder().record(
            DeclHead::new(tu, DeclName::ident(c_sym), loc),
            TagKind::Struct,
            None,
        );
        let plist = s.ast.builder().template_param_list(loc, loc, loc, 0, &[], None);
        let tmpl = s.ast.builder().template_decl(DeclKind::ClassTemplate, pat_c, plist, None);
        let spec_c =
            s.ast.builder().class_spec(tmpl, ArgListId::EMPTY, ArgListId::EMPTY, TagKind::Struct);
        if let Some((i, _)) = s.ast.spec_info(spec_c) {
            s.ast.templates.update_spec(i, |info| info.from = pat_c);
        }

        let fn_ty = s.ast.types.function(QualType::INT, &[], FuncInfo::default(), ExcSpec::None);
        let make_closure = |s: &mut Sema<'_, '_>, ctx| {
            let cls = s.ast.builder().closure_record(
                DeclHead::new(ctx, DeclName::EMPTY, loc).flags(DeclFlags::IMPLICIT),
                true,
            );
            let lid = s.ast.exprs.lambdas.push(LambdaData::new(cls, loc));
            s.ast.decls.set_closure(cls, lid);
            let op = s.ast.builder().function(
                DeclHead::new(cls, DeclName::operator(OverloadedOperator::Call), loc),
                DeclKind::CXXMethod,
                fn_ty,
                FnSpec::new().with_inline(true),
                None,
            );
            s.ast.exprs.lambdas.get_mut(lid).call_op = Some(op);
            let field = s.ast.builder().field(
                DeclHead::new(cls, DeclName::EMPTY, loc).flags(DeclFlags::IMPLICIT),
                QualType::INT,
                None,
                0,
            );
            (cls, op, field)
        };

        let (pat_cls, pat_op, pat_field) = make_closure(&mut s, pat_c);
        let (inst_cls, inst_op, inst_field) = make_closure(&mut s, spec_c);
        s.ast.templates.set_instantiated_from(inst_cls, pat_cls);
        s.ast.templates.set_instantiated_from(inst_op, pat_op);
        s.ast.templates.set_instantiated_from(inst_field, pat_field);

        // A call operator recorded in a non-recording frame (`written_spec_key() == None`)
        // must still return `None` from `written_pattern_and_specs_for`.
        s.note_verified_inst_pattern(inst_op, pat_op);
        assert_eq!(
            s.written_pattern_and_specs_for(inst_op),
            None,
            "non-recording lambda call_op must return None"
        );

        // `inst_spec_owner` walking up from a closure capture field inside
        // a class template specialization must attribute the owner to `spec_c`, NOT `inst_cls`.
        assert_eq!(
            s.inst_spec_owner(inst_field, pat_field, inst_cls),
            Some((spec_c, None)),
            "closure must not be misclassified as an unnamed member class in inst_spec_owner"
        );
    }
}
