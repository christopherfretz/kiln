//! Counterfactual namespace-rename report by same-stream re-elaboration
//! (`rename_exact`, WP-4534, spec/driver.md "Rename report", spec/ast.md §4.3.1).
//!
//! Computes an [`NsRenameReport`] for one translation unit and one in-place
//! namespace rename by:
//! 1. Building the validated [`RenamePlan`] (token rewrite set `R`, layout
//!    merges, `DeclMap` exemptions 1–3, export paths, and wrapped prefix
//!    expectations).
//! 2. Running a second syntax-only front-end pass with `R` installed at the
//!    parser's token funnel under exact-path configuration equivalence and
//!    D1–D5 input-drift checks.
//! 3. Building the same-stream correspondence `φ` (`DeclMap::build_for_rename`)
//!    with Exemptions 1–3.
//! 4. Comparing diagnostics, declarations, written-reference / specialization /
//!    substitution / token-less rows, definition-context dependent candidate
//!    sets, and collecting per-namespace-path external-linkage `exports` in `P'`.
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::diag_names::DiagNames;
use kiln_ast::exact_map::{
    DeclMap, ReferentReadKind, RenameDeclMap, UnmappedReason, UnmappedReferent,
};
use kiln_ast::ids::DeclId;
use kiln_ast::linkage::Linkage;
use kiln_ast::ns_lookup::{
    NsCounterfactual, NsDeclChange, NsDeclChangeKind, NsDependentCandidateChange, NsLookupChange,
    NsLookupOutcome, NsMergeConflict, NsMergeConflictKind, NsRenameDiag, NsRenameExport,
    NsRenameReport, NsTokenLessChange, NsTokenLessOutcome, NsViewError, RenamePlan, rename_plan,
};
use kiln_ast::types::{PrintOptions, TypeNames, print_type};
use kiln_ast::written_refs::{
    REF_BUILTIN, REF_DEPENDENT, REF_MEMBER, REF_REVERSED, REF_REWRITTEN, REF_UNRESOLVED, RefRole,
    SPEC_BUILTIN, SpecRef, SubstRef, TokenLessSelection, WrittenRef, WrittenRefId,
};
use kiln_source::{Loc, SourceManager};

use crate::exact_path::{
    ExactPathConfig, ExactPathError, check_base_overlay_unedited, check_rename_config_and_drift,
};
use crate::front_end::{
    FrontEnd, FrontEndError, FrontEndOptions, entry_args, run_front_end_with_fixed_clock,
};

/// Outcome flags compared on [`WrittenRef`] rows (design doc §2.2(e)).
const WRITTEN_OUTCOME_FLAGS: u8 =
    REF_MEMBER | REF_BUILTIN | REF_REWRITTEN | REF_REVERSED | REF_UNRESOLVED;

/// Outcome flags compared on [`SpecRef`] and [`SubstRef`] rows.
const SPEC_OUTCOME_FLAGS: u8 =
    REF_MEMBER | SPEC_BUILTIN | REF_REWRITTEN | REF_REVERSED | REF_UNRESOLVED;

/// Outcome flags compared on [`TokenLessSelection`] rows.
const TOKEN_LESS_OUTCOME_FLAGS: u8 = REF_REWRITTEN | REF_REVERSED;

/// Why [`rename_exact`] refused to run or failed before producing a report.
#[derive(Debug)]
#[non_exhaustive]
pub enum RenameExactError {
    /// The rename layout or token rewrite set violated a closed refusal rule
    /// of spec/ast.md §4.3.1.
    View(NsViewError),
    /// Exact-path configuration equivalence, PCH, or D1–D5 input-drift check
    /// refused the second elaboration.
    ExactPath(ExactPathError),
    /// The underlying syntax-only front-end invocation failed.
    FrontEnd(FrontEndError),
}

impl fmt::Display for RenameExactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::View(e) => write!(f, "rename layout/rewrite refused: {e:?}"),
            Self::ExactPath(e) => write!(f, "rename exact-path check failed: {e}"),
            Self::FrontEnd(e) => write!(f, "rename front-end re-run failed: {e}"),
        }
    }
}

impl std::error::Error for RenameExactError {}

type RenameCacheKey = (u128, Vec<(Vec<String>, Vec<String>)>);

#[derive(Default)]
struct CacheInner {
    entries: HashMap<RenameCacheKey, Arc<NsRenameReport>>,
    hits: u64,
    misses: u64,
}

/// Thread-safe cache of [`NsRenameReport`]s keyed by `(unit_digest, canonical_rename)`.
///
/// Ensures at most one extra syntax-only front-end pass runs per `(unit, rename)`
/// pair (spec/driver.md "Rename report", WP-4534 §5).
#[derive(Default, Clone)]
pub struct RenameReportCache {
    inner: Arc<Mutex<CacheInner>>,
}

impl fmt::Debug for RenameReportCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("RenameReportCache")
            .field("entries", &guard.entries.len())
            .field("hits", &guard.hits)
            .field("misses", &guard.misses)
            .finish()
    }
}

impl RenameReportCache {
    /// Creates an empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of cached hits served without re-elaborating `P'`.
    pub fn hits(&self) -> u64 {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).hits
    }

    /// Number of cache misses that executed a re-elaboration pass.
    pub fn misses(&self) -> u64 {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).misses
    }

    /// Returns the cached [`NsRenameReport`] for `(p_config, cf)`, computing
    /// and storing it via [`rename_exact`] on a miss.
    ///
    /// # Errors
    /// Propagates any [`RenameExactError`] without caching errors.
    #[allow(clippy::too_many_arguments, reason = "mirrors rename_exact")]
    pub fn get_or_compute(
        &self,
        old_ast: &Ast,
        old_sm: &SourceManager,
        old_config: &ExactPathConfig,
        argv0: &str,
        command_line: &[String],
        options: FrontEndOptions,
        cf: &NsCounterfactual<'_>,
    ) -> Result<Arc<NsRenameReport>, RenameExactError> {
        let key = (old_config.unit_digest(), canonical_rename_key(old_ast, cf));
        {
            let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(hit) = guard.entries.get(&key).cloned() {
                guard.hits += 1;
                return Ok(hit);
            }
        }
        let report =
            Arc::new(rename_exact(old_ast, old_sm, old_config, argv0, command_line, options, cf)?);
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.misses += 1;
        Ok(Arc::clone(guard.entries.entry(key).or_insert(report)))
    }
}

fn canonical_rename_key(ast: &Ast, cf: &NsCounterfactual<'_>) -> Vec<(Vec<String>, Vec<String>)> {
    let mut pairs: Vec<(Vec<String>, Vec<String>)> = cf
        .rename_ns
        .iter()
        .map(|&(root, new_path)| {
            let old = namespace_path_strings(ast, ast.first(root));
            let new =
                new_path.iter().map(|&s| ast.symbols().as_str(s).to_owned()).collect::<Vec<_>>();
            (old, new)
        })
        .collect();
    pairs.sort();
    pairs
}

/// Computes the complete [`NsRenameReport`] for an in-place namespace rename
/// `cf` on one translation unit by elaborating `P'` over the same preprocessed
/// token stream with `cf`'s token rewrite set (WP-4534, spec/driver.md
/// "Rename report").
///
/// Runs one syntax-only front-end pass (no codegen) under exact-path
/// configuration equivalence and D1–D5 input-drift checks. When `cf` produces an
/// empty rewrite set (no-op / empty rename), returns cleanly without running a
/// second front-end pass.
///
/// # Errors
/// Returns [`RenameExactError`] if `P` lacks required AST/lookup tables, if
/// `cf` violates a closed refusal rule of `rename_rewrites`, if PCH flags are
/// active, if configuration equivalence or D1–D5 input-drift checks fail, or
/// if the front end fails to launch.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    reason = "mirrors run_exact_path: options own the caller's overlay and environment"
)]
pub fn rename_exact(
    old_ast: &Ast,
    old_sm: &SourceManager,
    old_config: &ExactPathConfig,
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    cf: &NsCounterfactual<'_>,
) -> Result<NsRenameReport, RenameExactError> {
    if !old_ast.decl_extents.is_on() {
        return Err(RenameExactError::ExactPath(ExactPathError::DeclExtentsDisabled));
    }
    if !old_ast.written_refs.is_on() {
        return Err(RenameExactError::View(NsViewError::Unanswerable(old_ast.tu)));
    }
    if !old_config.has_lookup_log() {
        return Err(RenameExactError::ExactPath(ExactPathError::LookupLogDisabled));
    }

    let mut options = options;
    let base = options.base_work_dir().map_err(RenameExactError::FrontEnd)?;
    let prepared;
    let expanded_cl = if options.response_files {
        prepared = crate::rsp::expand_driver_args(argv0, command_line, &base)
            .map_err(|e| RenameExactError::FrontEnd(FrontEndError::ResponseFile(e)))?;
        options.response_files = prepared.expanded;
        &prepared.words
    } else {
        command_line
    };

    let args = entry_args(argv0, expanded_cl, &options.environment, &base, options.response_files);
    if args.pch.xclang_include.is_some() {
        return Err(RenameExactError::ExactPath(ExactPathError::PchRefused {
            flag: "-Xclang -include-pch".to_owned(),
        }));
    }
    if args.pch.include.is_some() {
        return Err(RenameExactError::ExactPath(ExactPathError::PchRefused {
            flag: "-include-pch".to_owned(),
        }));
    }
    if args.pch.emit {
        return Err(RenameExactError::ExactPath(ExactPathError::PchRefused {
            flag: "-emit-pch".to_owned(),
        }));
    }

    check_base_overlay_unedited(old_config, options.overlay.as_deref())
        .map_err(RenameExactError::ExactPath)?;

    let plan = rename_plan(old_ast, old_sm, cf).map_err(RenameExactError::View)?;
    if plan.rewrites.is_empty() {
        return Ok(NsRenameReport { merges: plan.merges, ..NsRenameReport::default() });
    }

    let mut next_options = options;
    next_options.written_refs = true;
    next_options.decl_extents = true;
    next_options.record_lookups = true;

    let raw = run_front_end_with_fixed_clock(
        argv0,
        expanded_cl,
        next_options,
        &base,
        Some(old_config.fixed_date_time()),
        Some(Arc::new(plan.rewrites.clone())),
        |fe_new| -> Result<NsRenameReport, RenameExactError> {
            check_rename_config_and_drift(old_ast, old_sm, old_config, fe_new)
                .map_err(RenameExactError::ExactPath)?;
            let rename_map = DeclMap::build_for_rename(
                old_ast,
                old_sm,
                fe_new.ast,
                fe_new.sm,
                old_config.answers(),
                fe_new.answers,
                &plan.map_spec,
            );
            Ok(compare_elaborations(old_ast, old_config, fe_new, &plan, &rename_map))
        },
    )
    .map_err(RenameExactError::FrontEnd)?;

    if let Some(inner) = raw.value {
        inner
    } else {
        let detail = raw
            .first_error
            .map_or_else(|| "front end stopped before producing P'".to_owned(), |e| e.message);
        Err(RenameExactError::ExactPath(ExactPathError::ConfigMismatch { detail }))
    }
}

fn compare_elaborations(
    old_ast: &Ast,
    old_config: &ExactPathConfig,
    fe_new: &FrontEnd<'_, '_>,
    plan: &RenamePlan,
    rename_map: &RenameDeclMap,
) -> NsRenameReport {
    let new_ast = fe_new.ast;
    let map = &rename_map.map;
    let mut report = NsRenameReport { merges: plan.merges.clone(), ..NsRenameReport::default() };

    collect_new_diagnostics(old_ast, old_config, fe_new, &mut report);
    collect_compatible_merges(old_ast, rename_map, &mut report);
    collect_decl_changes(old_ast, rename_map, &mut report);
    compare_written_refs(old_ast, new_ast, map, plan, &rename_map.compatible_merges, &mut report);
    compare_spec_refs(old_ast, new_ast, map, &mut report);
    compare_subst_refs(old_ast, new_ast, map, &mut report);
    compare_token_less(old_ast, new_ast, map, &mut report);
    collect_exports(old_ast, new_ast, map, plan, &mut report);

    report
}

fn collect_new_diagnostics(
    old_ast: &Ast,
    old_config: &ExactPathConfig,
    fe_new: &FrontEnd<'_, '_>,
    report: &mut NsRenameReport,
) {
    let mut remaining_old = old_config.p_error_diags().clone();
    let mut new_diags = Vec::new();
    for diag in fe_new.error_diag_details {
        let key = (diag.id, diag.message.clone());
        if let Some(count) = remaining_old.get_mut(&key)
            && *count > 0
        {
            *count -= 1;
            continue;
        }
        new_diags.push(diag.clone());
    }
    if new_diags.is_empty() {
        return;
    }
    report.ill_formed = true;

    let mut decls_by_loc: HashMap<Loc, Vec<DeclId>> = HashMap::new();
    for d in old_ast.decls.ids() {
        let loc = old_ast.decls.get(d).loc();
        if loc.is_valid() && old_ast.decls.get(d).kind() != DeclKind::Namespace {
            decls_by_loc.entry(loc).or_default().push(d);
        }
    }

    for diag in &new_diags {
        let err_decl = find_decl_at_loc(old_ast, &decls_by_loc, diag.loc);
        let note_decl = diag
            .notes
            .iter()
            .find_map(|(_, _, nloc)| find_decl_at_loc(old_ast, &decls_by_loc, *nloc))
            .filter(|&nd| Some(nd) != err_decl);
        if note_decl.is_some() || is_redecl_conflict_diag(diag) {
            let (first, second) = match (note_decl, err_decl) {
                (Some(n), Some(e)) => (Some(n), Some(e)),
                (None, Some(e)) => (Some(e), None),
                (Some(n), None) => (Some(n), None),
                (None, None) => (None, None),
            };
            report.collisions.push(NsMergeConflict {
                kind: NsMergeConflictKind::Conflict,
                first,
                second,
                loc: diag.loc,
                diag_id: diag.id,
                detail: diag.message.clone(),
            });
        }
    }
    report.diagnostics = new_diags;
}

fn find_decl_at_loc(
    ast: &Ast,
    decls_by_loc: &HashMap<Loc, Vec<DeclId>>,
    loc: Loc,
) -> Option<DeclId> {
    let list = decls_by_loc.get(&loc)?;
    list.iter()
        .copied()
        .find(|&d| ast.described_template(d).is_none())
        .or_else(|| list.first().copied())
        .map(|d| ast.first(d))
}

fn is_redecl_conflict_diag(diag: &NsRenameDiag) -> bool {
    let msg = diag.message.as_str();
    msg.contains("redefinition")
        || msg.contains("redeclaration")
        || msg.contains("conflicting")
        || msg.contains("different kind of symbol")
        || msg.contains("differ in")
        || msg.contains("previously declared")
        || msg.contains("cannot be redeclared")
        || msg.contains("deleted definition")
        || msg.contains("constinit")
        || msg.contains("inline declaration")
        || msg.contains("alignment")
}

fn collect_compatible_merges(
    old_ast: &Ast,
    rename_map: &RenameDeclMap,
    report: &mut NsRenameReport,
) {
    for merge in &rename_map.compatible_merges {
        let Some(&first) = merge.old_entities.first() else {
            continue;
        };
        for &second in &merge.old_entities[1..] {
            let mut detail = String::new();
            let names = DiagNames::new(old_ast, None, 22);
            names.write_decl_name(first, true, &mut detail);
            detail.push_str(" merged compatibly with ");
            names.write_decl_name(second, true, &mut detail);
            report.collisions.push(NsMergeConflict {
                kind: NsMergeConflictKind::CompatibleRedeclaration,
                first: Some(first),
                second: Some(second),
                loc: old_ast.decls.get(second).loc(),
                diag_id: None,
                detail,
            });
        }
    }
}

fn collect_decl_changes(old_ast: &Ast, rename_map: &RenameDeclMap, report: &mut NsRenameReport) {
    let mut consequences = Vec::new();
    for (&decl, &reason) in rename_map.map.unmapped() {
        if reason == UnmappedReason::Synthesized {
            continue;
        }
        let loc = old_ast.decls.get(decl).loc();
        if rename_map.entity_violations.contains(&decl) {
            report.changed_declarations.push(NsDeclChange {
                decl,
                loc,
                kind: NsDeclChangeKind::EntityChanged,
                reason,
            });
            continue;
        }
        match reason {
            UnmappedReason::SignatureChanged => {
                report.changed_declarations.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::SignatureChanged,
                    reason,
                });
            }
            UnmappedReason::OwnerUnmapped => {
                report.changed_declarations.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::OwnerChanged,
                    reason,
                });
            }
            UnmappedReason::ReferentUnmapped {
                read:
                    ReferentReadKind::ConstantValue
                    | ReferentReadKind::Layout
                    | ReferentReadKind::AccessOrSatisfaction,
                ..
            } => {
                report.changed_declarations.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::AnswerChanged,
                    reason,
                });
            }
            UnmappedReason::ReferentUnmapped {
                referent: UnmappedReferent::Unattributed,
                read: ReferentReadKind::Signature,
            } => {
                report.changed_declarations.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::CertifierUndecided,
                    reason,
                });
            }
            UnmappedReason::ReferentUnmapped {
                referent: UnmappedReferent::Decl(_),
                read: ReferentReadKind::Signature,
            } => {
                consequences.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::ReferentChanged,
                    reason,
                });
            }
            _ => {
                report.changed_declarations.push(NsDeclChange {
                    decl,
                    loc,
                    kind: NsDeclChangeKind::Unmapped,
                    reason,
                });
            }
        }
    }
    if report.changed_declarations.is_empty() && !consequences.is_empty() {
        report.changed_declarations.extend(consequences);
    } else {
        report.consequence_declarations = consequences;
    }
}

fn same_mapped_opt_decl(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    old_d: Option<DeclId>,
    new_d: Option<DeclId>,
) -> bool {
    match (old_d, new_d) {
        (None, None) => true,
        (Some(od), Some(nd)) => same_mapped_decl(old_ast, new_ast, map, od, nd),
        _ => false,
    }
}

fn same_mapped_decl(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    old_d: DeclId,
    new_d: DeclId,
) -> bool {
    let old_first = old_ast.first(old_d);
    let new_first = new_ast.first(new_d);
    if let Some(mapped) = map.get(old_d).or_else(|| map.get(old_first)) {
        return new_ast.first(mapped) == new_first;
    }
    for r in old_ast.redecls_of(old_first) {
        if let Some(mapped) = map.get(r) {
            return new_ast.first(mapped) == new_first;
        }
    }
    let on = old_ast.decls.get(old_first);
    let nn = new_ast.decls.get(new_first);
    if on.kind() != nn.kind() {
        return false;
    }
    if matches!(
        on.kind(),
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    ) {
        return old_ast
            .template_parm(old_first)
            .zip(new_ast.template_parm(new_first))
            .is_some_and(|(a, b)| a.depth == b.depth && a.index == b.index && a.pack == b.pack);
    }
    false
}

fn decl_label(ast: &Ast, d: Option<DeclId>, flags: u8, builtin_bit: u8) -> String {
    if let Some(id) = d {
        let mut s = String::new();
        DiagNames::new(ast, None, 22).write_decl_name(id, true, &mut s);
        s
    } else if flags & builtin_bit != 0 {
        "<builtin>".to_owned()
    } else if flags & REF_UNRESOLVED != 0 {
        "<unresolved>".to_owned()
    } else {
        "<none>".to_owned()
    }
}

fn written_outcome(ast: &Ast, map: Option<&DeclMap>, row: &WrittenRef) -> NsLookupOutcome {
    let flags = row.flags & WRITTEN_OUTCOME_FLAGS;
    let entity = row.entity.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    let found = row.found.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    NsLookupOutcome { entity, found, flags, label: decl_label(ast, row.entity, flags, REF_BUILTIN) }
}

fn consume_wrapped_prefix_rows(
    new_ast: &Ast,
    map: &DeclMap,
    plan: &RenamePlan,
    new_groups: &mut BTreeMap<(Loc, u8), Vec<(WrittenRefId, &WrittenRef)>>,
    report: &mut NsRenameReport,
) {
    let mut wrapped_locs: Vec<Loc> = plan.wrapped_prefix_paths.keys().copied().collect();
    wrapped_locs.sort();
    for loc in wrapped_locs {
        let expected_prefixes = &plan.wrapped_prefix_paths[&loc];
        let key = (loc, RefRole::Nns as u8);
        let bucket = new_groups.entry(key).or_default();
        let consume = expected_prefixes.len().min(bucket.len());
        let consumed: Vec<(WrittenRefId, &WrittenRef)> = bucket.drain(..consume).collect();
        for (i, want_path) in expected_prefixes.iter().enumerate() {
            match consumed.get(i) {
                Some((_, new_row)) => {
                    let resolved_ok = (new_row.flags & REF_UNRESOLVED == 0)
                        && new_row.entity.is_some_and(|e| {
                            let d = new_ast.first(new_ast.strip_shadow(e));
                            new_ast.decls.get(d).kind() == DeclKind::Namespace
                                && namespace_path_strings(new_ast, d) == *want_path
                        });
                    if !resolved_ok {
                        report.changed_lookups.push(NsLookupChange {
                            row: None,
                            spec: None,
                            loc,
                            role: RefRole::Nns,
                            before: NsLookupOutcome {
                                entity: None,
                                found: None,
                                flags: 0,
                                label: want_path.join("::"),
                            },
                            after: written_outcome(new_ast, Some(map), new_row),
                        });
                    }
                }
                None => {
                    report.changed_lookups.push(NsLookupChange {
                        row: None,
                        spec: None,
                        loc,
                        role: RefRole::Nns,
                        before: NsLookupOutcome {
                            entity: None,
                            found: None,
                            flags: 0,
                            label: want_path.join("::"),
                        },
                        after: NsLookupOutcome {
                            entity: None,
                            found: None,
                            flags: REF_UNRESOLVED,
                            label: "<missing wrapper prefix>".to_owned(),
                        },
                    });
                }
            }
        }
    }
}

fn compare_written_refs(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    plan: &RenamePlan,
    compatible_merges: &[kiln_ast::exact_map::CompatibleMerge],
    report: &mut NsRenameReport,
) {
    let old_refs = &old_ast.written_refs;
    let new_refs = &new_ast.written_refs;

    // Build `(decl_loc, new_target_first)` for declarations that became
    // Exemption-3 compatible redeclarations in `P'`. Sema emits a new
    // `RefRole::Redecl` or `RefRole::Elaborated` row at their name location
    // pointing to the merged entity; those rows are already accounted for in
    // `report.collisions` as `CompatibleRedeclaration`.
    let mut compat_redecl_rows: HashSet<(Loc, DeclId)> = HashSet::new();
    for merge in compatible_merges {
        let mut new_targets = vec![new_ast.first(merge.new_first)];
        if let Some(pat) = new_ast.template_info(merge.new_first).and_then(|t| t.pattern) {
            new_targets.push(new_ast.first(pat));
        }
        for &od in &merge.old_entities {
            let mut old_locs = vec![old_ast.decls.get(od).loc()];
            if let Some(pat) = old_ast.template_info(od).and_then(|t| t.pattern) {
                old_locs.push(old_ast.decls.get(pat).loc());
            }
            for loc in old_locs {
                if loc.is_valid() {
                    for &nt in &new_targets {
                        compat_redecl_rows.insert((loc, nt));
                    }
                }
            }
        }
    }

    let mut old_groups: BTreeMap<(Loc, u8), Vec<(WrittenRefId, &WrittenRef)>> = BTreeMap::new();
    for (id, row) in old_refs.iter() {
        old_groups.entry((row.range.lo, row.role as u8)).or_default().push((id, row));
    }

    let mut new_groups: BTreeMap<(Loc, u8), Vec<(WrittenRefId, &WrittenRef)>> = BTreeMap::new();
    for (id, row) in new_refs.iter() {
        new_groups.entry((row.range.lo, row.role as u8)).or_default().push((id, row));
    }

    consume_wrapped_prefix_rows(new_ast, map, plan, &mut new_groups, report);

    let mut all_keys: BTreeSet<(Loc, u8)> = BTreeSet::new();
    all_keys.extend(old_groups.keys().copied());
    all_keys.extend(new_groups.keys().copied());

    for key in all_keys {
        let old_list = old_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let new_list = new_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let n = old_list.len().max(new_list.len());
        for i in 0..n {
            match (old_list.get(i), new_list.get(i)) {
                (Some(&(old_id, old_row)), Some(&(new_id, new_row))) => {
                    compare_written_ref_pair(
                        old_ast, new_ast, map, old_id, old_row, new_id, new_row, report,
                    );
                }
                (Some(&(old_id, old_row)), None) => {
                    report.changed_lookups.push(NsLookupChange {
                        row: Some(old_id),
                        spec: None,
                        loc: old_row.range.lo,
                        role: old_row.role,
                        before: written_outcome(old_ast, None, old_row),
                        after: NsLookupOutcome {
                            entity: None,
                            found: None,
                            flags: REF_UNRESOLVED,
                            label: "<missing>".to_owned(),
                        },
                    });
                }
                (None, Some(&(_, new_row))) => {
                    let is_compat_redecl_row =
                        matches!(new_row.role, RefRole::Redecl | RefRole::Elaborated)
                            && new_row.entity.is_some_and(|e| {
                                let target = new_ast.first(new_ast.strip_shadow(e));
                                compat_redecl_rows.contains(&(new_row.range.lo, target))
                            });
                    if !is_compat_redecl_row {
                        report.changed_lookups.push(NsLookupChange {
                            row: None,
                            spec: None,
                            loc: new_row.range.lo,
                            role: new_row.role,
                            before: NsLookupOutcome {
                                entity: None,
                                found: None,
                                flags: REF_UNRESOLVED,
                                label: "<absent>".to_owned(),
                            },
                            after: written_outcome(new_ast, Some(map), new_row),
                        });
                    }
                }
                (None, None) => {}
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compare_written_ref_pair(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    old_id: WrittenRefId,
    old_row: &WrittenRef,
    new_id: WrittenRefId,
    new_row: &WrittenRef,
    report: &mut NsRenameReport,
) {
    if (old_row.flags & REF_DEPENDENT != 0) && (new_row.flags & REF_DEPENDENT != 0) {
        compare_dependent_found_set(old_ast, new_ast, map, old_id, old_row, new_id, report);
    }

    let old_flags = old_row.flags & WRITTEN_OUTCOME_FLAGS;
    let new_flags = new_row.flags & WRITTEN_OUTCOME_FLAGS;
    let old_eff_found = old_row.found.or(old_row.entity);
    let new_eff_found = new_row.found.or(new_row.entity);
    let entity_eq = same_mapped_opt_decl(old_ast, new_ast, map, old_row.entity, new_row.entity);
    let found_eq = same_mapped_opt_decl(old_ast, new_ast, map, old_eff_found, new_eff_found);

    if old_flags != new_flags || !entity_eq || !found_eq {
        report.changed_lookups.push(NsLookupChange {
            row: Some(old_id),
            spec: None,
            loc: old_row.range.lo,
            role: old_row.role,
            before: written_outcome(old_ast, None, old_row),
            after: written_outcome(new_ast, Some(map), new_row),
        });
    }
}

fn compare_dependent_found_set(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    old_id: WrittenRefId,
    old_row: &WrittenRef,
    new_id: WrittenRefId,
    report: &mut NsRenameReport,
) {
    let old_set = old_ast.written_refs.found_at_definition(old_id);
    let new_set = new_ast.written_refs.found_at_definition(new_id);
    let old_decls: &[kiln_ast::written_refs::FoundDecl] = old_set.map_or(&[], |s| s.decls);
    let new_decls: &[kiln_ast::written_refs::FoundDecl] = new_set.map_or(&[], |s| s.decls);
    if old_decls.is_empty() && new_decls.is_empty() {
        return;
    }

    let mut mapped_old: BTreeSet<DeclId> = BTreeSet::new();
    let mut unmapped_old = false;
    for fd in old_decls {
        let first = old_ast.first(fd.decl);
        if let Some(m) = map.get(fd.decl).or_else(|| map.get(first)) {
            mapped_old.insert(new_ast.first(m));
        } else {
            unmapped_old = true;
        }
    }
    let new_canon: BTreeSet<DeclId> = new_decls.iter().map(|fd| new_ast.first(fd.decl)).collect();
    if unmapped_old || mapped_old != new_canon {
        report.dependent_candidate_changes.push(NsDependentCandidateChange {
            row: old_id,
            loc: old_row.range.lo,
            role: old_row.role,
            enclosing: old_row.enclosing,
            before_count: old_decls.len(),
            after_count: new_decls.len(),
        });
    }
}

fn spec_outcome(ast: &Ast, map: Option<&DeclMap>, r: &SpecRef) -> NsLookupOutcome {
    let flags = r.flags & SPEC_OUTCOME_FLAGS;
    let entity = r.entity.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    let found = r.found.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    NsLookupOutcome { entity, found, flags, label: decl_label(ast, r.entity, flags, SPEC_BUILTIN) }
}

fn compare_spec_refs(old_ast: &Ast, new_ast: &Ast, map: &DeclMap, report: &mut NsRenameReport) {
    type Key = (Loc, u8, u32);
    let mut old_groups: BTreeMap<Key, Vec<&SpecRef>> = BTreeMap::new();
    for (_, sr) in old_ast.written_refs.specs() {
        let entry = old_ast.written_refs.get(sr.entry);
        let mapped_spec = map
            .get(sr.spec)
            .or_else(|| map.get(old_ast.first(sr.spec)))
            .map_or(0, |d| new_ast.first(d).index());
        old_groups.entry((entry.range.lo, entry.role as u8, mapped_spec)).or_default().push(sr);
    }

    let mut new_groups: BTreeMap<Key, Vec<&SpecRef>> = BTreeMap::new();
    for (_, sr) in new_ast.written_refs.specs() {
        let entry = new_ast.written_refs.get(sr.entry);
        let spec_first = new_ast.first(sr.spec).index();
        new_groups.entry((entry.range.lo, entry.role as u8, spec_first)).or_default().push(sr);
    }

    let mut keys: BTreeSet<Key> = BTreeSet::new();
    keys.extend(old_groups.keys().copied());
    keys.extend(new_groups.keys().copied());

    for key in keys {
        let old_list = old_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let new_list = new_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let n = old_list.len().max(new_list.len());
        for i in 0..n {
            match (old_list.get(i), new_list.get(i)) {
                (Some(old_r), Some(new_r)) => {
                    let old_f = old_r.flags & SPEC_OUTCOME_FLAGS;
                    let new_f = new_r.flags & SPEC_OUTCOME_FLAGS;
                    let eq_e =
                        same_mapped_opt_decl(old_ast, new_ast, map, old_r.entity, new_r.entity);
                    let eq_f = same_mapped_opt_decl(
                        old_ast,
                        new_ast,
                        map,
                        old_r.found.or(old_r.entity),
                        new_r.found.or(new_r.entity),
                    );
                    if old_f != new_f || !eq_e || !eq_f {
                        let entry = old_ast.written_refs.get(old_r.entry);
                        report.changed_lookups.push(NsLookupChange {
                            row: Some(old_r.entry),
                            spec: Some(old_r.spec),
                            loc: entry.range.lo,
                            role: entry.role,
                            before: spec_outcome(old_ast, None, old_r),
                            after: spec_outcome(new_ast, Some(map), new_r),
                        });
                    }
                }
                (Some(old_r), None) => {
                    let entry = old_ast.written_refs.get(old_r.entry);
                    report.changed_lookups.push(NsLookupChange {
                        row: Some(old_r.entry),
                        spec: Some(old_r.spec),
                        loc: entry.range.lo,
                        role: entry.role,
                        before: spec_outcome(old_ast, None, old_r),
                        after: NsLookupOutcome {
                            entity: None,
                            found: None,
                            flags: REF_UNRESOLVED,
                            label: "<missing spec row>".to_owned(),
                        },
                    });
                }
                (None, Some(new_r)) => {
                    let entry = new_ast.written_refs.get(new_r.entry);
                    report.changed_lookups.push(NsLookupChange {
                        row: None,
                        spec: map.pre_image(new_r.spec),
                        loc: entry.range.lo,
                        role: entry.role,
                        before: NsLookupOutcome {
                            entity: None,
                            found: None,
                            flags: REF_UNRESOLVED,
                            label: "<absent spec row>".to_owned(),
                        },
                        after: spec_outcome(new_ast, Some(map), new_r),
                    });
                }
                (None, None) => {}
            }
        }
    }
}

fn subst_outcome(ast: &Ast, map: Option<&DeclMap>, r: &SubstRef) -> NsLookupOutcome {
    let flags = r.flags & SPEC_OUTCOME_FLAGS;
    let entity = r.entity.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    let found = r.found.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    NsLookupOutcome { entity, found, flags, label: decl_label(ast, r.entity, flags, SPEC_BUILTIN) }
}

fn compare_subst_refs(old_ast: &Ast, new_ast: &Ast, map: &DeclMap, report: &mut NsRenameReport) {
    type Key = (Loc, u8, u8);
    let mut old_groups: BTreeMap<Key, Vec<&SubstRef>> = BTreeMap::new();
    for (k_id, key) in old_ast.written_refs.subst_keys() {
        let kind = key.kind as u8;
        for sr in old_ast.written_refs.subst_rows(k_id) {
            let entry = old_ast.written_refs.get(sr.entry);
            old_groups.entry((entry.range.lo, entry.role as u8, kind)).or_default().push(sr);
        }
    }
    let mut new_groups: BTreeMap<Key, Vec<&SubstRef>> = BTreeMap::new();
    for (k_id, key) in new_ast.written_refs.subst_keys() {
        let kind = key.kind as u8;
        for sr in new_ast.written_refs.subst_rows(k_id) {
            let entry = new_ast.written_refs.get(sr.entry);
            new_groups.entry((entry.range.lo, entry.role as u8, kind)).or_default().push(sr);
        }
    }
    if old_groups.is_empty() && new_groups.is_empty() {
        return;
    }

    let mut all_keys: BTreeSet<Key> = BTreeSet::new();
    all_keys.extend(old_groups.keys().copied());
    all_keys.extend(new_groups.keys().copied());
    for key in all_keys {
        let old_list = old_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let new_list = new_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let n = old_list.len().max(new_list.len());
        for i in 0..n {
            if let (Some(old_r), Some(new_r)) = (old_list.get(i), new_list.get(i)) {
                let old_f = old_r.flags & SPEC_OUTCOME_FLAGS;
                let new_f = new_r.flags & SPEC_OUTCOME_FLAGS;
                let eq_e = same_mapped_opt_decl(old_ast, new_ast, map, old_r.entity, new_r.entity);
                let eq_f = same_mapped_opt_decl(
                    old_ast,
                    new_ast,
                    map,
                    old_r.found.or(old_r.entity),
                    new_r.found.or(new_r.entity),
                );
                if old_f != new_f || !eq_e || !eq_f {
                    let entry = old_ast.written_refs.get(old_r.entry);
                    report.changed_lookups.push(NsLookupChange {
                        row: Some(old_r.entry),
                        spec: None,
                        loc: entry.range.lo,
                        role: entry.role,
                        before: subst_outcome(old_ast, None, old_r),
                        after: subst_outcome(new_ast, Some(map), new_r),
                    });
                }
            }
        }
    }
}

fn token_less_outcome(
    ast: &Ast,
    map: Option<&DeclMap>,
    sel: &TokenLessSelection,
) -> NsTokenLessOutcome {
    let flags = sel.flags & TOKEN_LESS_OUTCOME_FLAGS;
    let entity = sel.entity.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    let found = sel.found.map(|d| match map {
        Some(m) => m.pre_image(d).unwrap_or(d),
        None => ast.first(d),
    });
    let label = if let Some(d) = sel.entity {
        let mut s = String::new();
        DiagNames::new(ast, None, 22).write_decl_name(d, true, &mut s);
        s
    } else {
        "<builtin>".to_owned()
    };
    NsTokenLessOutcome { entity, found, flags, label }
}

fn compare_token_less(old_ast: &Ast, new_ast: &Ast, map: &DeclMap, report: &mut NsRenameReport) {
    type Key = (Loc, u8, u32, u32, u32);
    let mut old_groups: BTreeMap<Key, Vec<&TokenLessSelection>> = BTreeMap::new();
    for sel in old_ast.written_refs.token_less_selections() {
        let holder_new = sel
            .holder
            .and_then(|h| map.get(h).or_else(|| map.get(old_ast.first(h))))
            .map_or(0, |d| new_ast.first(d).index());
        let spec_new = sel
            .spec
            .and_then(|s| map.get(s).or_else(|| map.get(old_ast.first(s))))
            .map_or(0, |d| new_ast.first(d).index());
        old_groups
            .entry((sel.loc, sel.role as u8, sel.index, holder_new, spec_new))
            .or_default()
            .push(sel);
    }

    let mut new_groups: BTreeMap<Key, Vec<&TokenLessSelection>> = BTreeMap::new();
    for sel in new_ast.written_refs.token_less_selections() {
        let holder_new = sel.holder.map_or(0, |h| new_ast.first(h).index());
        let spec_new = sel.spec.map_or(0, |s| new_ast.first(s).index());
        new_groups
            .entry((sel.loc, sel.role as u8, sel.index, holder_new, spec_new))
            .or_default()
            .push(sel);
    }

    let mut keys: BTreeSet<Key> = BTreeSet::new();
    keys.extend(old_groups.keys().copied());
    keys.extend(new_groups.keys().copied());

    for key in keys {
        let old_list = old_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let new_list = new_groups.get(&key).map_or(&[][..], Vec::as_slice);
        let n = old_list.len().max(new_list.len());
        for i in 0..n {
            match (old_list.get(i), new_list.get(i)) {
                (Some(old_s), Some(new_s)) => {
                    let old_f = old_s.flags & TOKEN_LESS_OUTCOME_FLAGS;
                    let new_f = new_s.flags & TOKEN_LESS_OUTCOME_FLAGS;
                    let eq_e =
                        same_mapped_opt_decl(old_ast, new_ast, map, old_s.entity, new_s.entity);
                    let eq_f = same_mapped_opt_decl(
                        old_ast,
                        new_ast,
                        map,
                        old_s.found.or(old_s.entity),
                        new_s.found.or(new_s.entity),
                    );
                    if old_f != new_f || !eq_e || !eq_f {
                        report.changed_token_less_lookups.push(NsTokenLessChange {
                            loc: old_s.loc,
                            role: old_s.role,
                            index: old_s.index,
                            holder: old_s.holder,
                            spec: old_s.spec,
                            before: token_less_outcome(old_ast, None, old_s),
                            after: token_less_outcome(new_ast, Some(map), new_s),
                        });
                    }
                }
                (Some(old_s), None) => {
                    report.changed_token_less_lookups.push(NsTokenLessChange {
                        loc: old_s.loc,
                        role: old_s.role,
                        index: old_s.index,
                        holder: old_s.holder,
                        spec: old_s.spec,
                        before: token_less_outcome(old_ast, None, old_s),
                        after: NsTokenLessOutcome {
                            entity: None,
                            found: None,
                            flags: 0,
                            label: "<missing>".to_owned(),
                        },
                    });
                }
                (None, Some(new_s)) => {
                    report.changed_token_less_lookups.push(NsTokenLessChange {
                        loc: new_s.loc,
                        role: new_s.role,
                        index: new_s.index,
                        holder: new_s.holder.and_then(|h| map.pre_image(h)),
                        spec: new_s.spec.and_then(|s| map.pre_image(s)),
                        before: NsTokenLessOutcome {
                            entity: None,
                            found: None,
                            flags: 0,
                            label: "<absent>".to_owned(),
                        },
                        after: token_less_outcome(new_ast, Some(map), new_s),
                    });
                }
                (None, None) => {}
            }
        }
    }
}

fn collect_exports(
    old_ast: &Ast,
    new_ast: &Ast,
    map: &DeclMap,
    plan: &RenamePlan,
    report: &mut NsRenameReport,
) {
    if plan.export_paths.is_empty() {
        return;
    }
    let wanted: HashSet<&[String]> = plan.export_paths.iter().map(Vec::as_slice).collect();
    let mut anon = AnonIds::default();
    let mut seen_entities: HashSet<DeclId> = HashSet::new();

    let mut new_to_old_entities: HashMap<DeclId, BTreeSet<DeclId>> = HashMap::new();
    for (&old_decl, &new_decl) in map.forward() {
        new_to_old_entities
            .entry(new_ast.first(new_decl))
            .or_default()
            .insert(old_ast.first(old_decl));
    }

    for ns_decl in new_ast.decls.ids() {
        if new_ast.decls.get(ns_decl).kind() != DeclKind::Namespace
            || new_ast.first(ns_decl) != ns_decl
        {
            continue;
        }
        let ns_path = namespace_path_strings(new_ast, ns_decl);
        if !wanted.contains(ns_path.as_slice()) {
            continue;
        }
        let mut stack: Vec<DeclId> = new_ast.redecls_of(ns_decl).collect();
        while let Some(ctx) = stack.pop() {
            for member in new_ast.members(ctx) {
                let md = new_ast.decls.get(member);
                match md.kind() {
                    DeclKind::LinkageSpec | DeclKind::Export => {
                        stack.push(member);
                        continue;
                    }
                    DeclKind::Namespace
                    | DeclKind::NamespaceAlias
                    | DeclKind::Using
                    | DeclKind::UsingDirective
                    | DeclKind::UsingShadow
                    | DeclKind::ConstructorUsingShadow
                    | DeclKind::UsingEnum
                    | DeclKind::Friend
                    | DeclKind::StaticAssert
                    | DeclKind::Empty
                    | DeclKind::AccessSpec => continue,
                    _ => {}
                }
                if md.has(DeclFlags::IMPLICIT) || md.has(DeclFlags::INVALID) {
                    continue;
                }
                if new_ast.described_template(member).is_some() {
                    continue;
                }
                let first = new_ast.first(member);
                if !seen_entities.insert(first) {
                    continue;
                }
                if new_ast.linkage(first) != Linkage::External {
                    continue;
                }
                let export = build_export(
                    new_ast,
                    &mut anon,
                    &ns_path,
                    first,
                    new_to_old_entities.get(&first),
                );
                report.exports.push(export);
            }
        }
    }
    report.exports.sort_by(|a, b| {
        (&a.namespace_path, &a.name, a.kind as u8, &a.mangled_name, &a.signature).cmp(&(
            &b.namespace_path,
            &b.name,
            b.kind as u8,
            &b.mangled_name,
            &b.signature,
        ))
    });
}

fn build_export(
    new_ast: &Ast,
    anon: &mut AnonIds,
    ns_path: &[String],
    first: DeclId,
    old_set: Option<&BTreeSet<DeclId>>,
) -> NsRenameExport {
    let decl = new_ast.decls.get(first);
    let kind = decl.kind();
    let mut name = String::new();
    DiagNames::new(new_ast, None, 22).write_decl_name(first, false, &mut name);
    let language_linkage = new_ast.language_linkage(first);

    let is_definition = match kind {
        DeclKind::Var | DeclKind::VarTemplateSpecialization => {
            new_ast.redecls_of(first).any(|r| new_ast.is_var_definition(r))
        }
        DeclKind::FunctionTemplate | DeclKind::ClassTemplate | DeclKind::VarTemplate => new_ast
            .redecls_of(first)
            .filter_map(|r| new_ast.template_info(r).and_then(|t| t.pattern))
            .any(|p| {
                if new_ast.decls.get(p).kind() == DeclKind::Var {
                    new_ast.is_var_definition(p)
                } else {
                    new_ast.definition(p).is_some()
                }
            }),
        _ => new_ast.definition(first).is_some(),
    };

    let mangled_name = match kind {
        DeclKind::Function | DeclKind::Var | DeclKind::VarTemplateSpecialization => {
            Some(mangle_decl(new_ast, anon, first))
        }
        _ => None,
    };

    let signature = export_signature(new_ast, first, kind);
    let p_decls = old_set.map_or_else(Vec::new, |s| s.iter().copied().collect());

    NsRenameExport {
        namespace_path: ns_path.to_vec(),
        name,
        kind,
        language_linkage,
        is_definition,
        mangled_name,
        signature,
        p_decls,
    }
}

fn export_signature(ast: &Ast, first: DeclId, kind: DeclKind) -> Option<String> {
    let names = DiagNames::new(ast, None, 22);
    let opts = PrintOptions::default();
    match kind {
        DeclKind::Function => {
            let ty = ast.decls.get(first).ty()?;
            Some(print_type(&ast.types, &names, ty, opts))
        }
        DeclKind::FunctionTemplate => {
            let ti = ast.template_info(first)?;
            let pat = ti.pattern?;
            let ty = ast.decls.get(pat).ty()?;
            let param_count = ast.lists.get(ast.templates.param_list(ti.params).params).len();
            Some(format!("template<{param_count}> {}", print_type(&ast.types, &names, ty, opts)))
        }
        _ => None,
    }
}

fn namespace_path_strings(ast: &Ast, mut ns: DeclId) -> Vec<String> {
    let mut parts = Vec::new();
    for _ in 0..256 {
        let primary = ast.first(ns);
        if primary == ast.tu {
            break;
        }
        let d = ast.decls.get(primary);
        if d.kind() == DeclKind::Namespace {
            if let Some(sym) = d.name().as_ident() {
                parts.push(ast.symbols().as_str(sym).to_owned());
            } else {
                parts.push("<anonymous>".to_owned());
            }
        }
        let Some(parent) = d.ctx() else {
            break;
        };
        ns = parent;
    }
    parts.reverse();
    parts
}
