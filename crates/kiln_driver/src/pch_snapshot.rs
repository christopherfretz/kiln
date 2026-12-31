//! The whole-front-end PCH snapshot (WP-1383, WP-1392; spec/pch.md,
//! spec/snap.md "Whole-compiler restore order"). On by
//! default since WP-1404: every PCH build writes it and every consumer
//! restores it, replaying the header on any refusal;
//! `-fno-kiln-pch-snapshot` turns it off on either side.
//!
//! - **Producer** (the default, `-fkiln-pch-snapshot[=write|check]`): a
//!   single pass that stands in for the header pass where it may
//!   ([`single_pass_blocker`], [`stands_in`]); otherwise, after the
//!   ordinary PCH job (record, diagnostics and exit status
//!   unchanged), a second front-end pass compiles an *empty* main file
//!   with the producer's `-include`s and then the header as `-include`s,
//!   parses to the end of that main file without the
//!   end-of-translation-unit work (`kiln_parse::parse_prefix`), closes it (`end_main_file`), and
//!   writes every root (source manager, interner, diagnostics engine,
//!   preprocessor, `Sema` with its AST and Oven) as one section
//!   (`bmi::SECTION_SNAPSHOT`) beside the record's others. Its
//!   diagnostics are discarded (the first pass printed them). A prefix
//!   with errors gets no PCH; one whose state is not at rest gets no
//!   section, a `-v` note naming the field and one
//!   `-Wpch-snapshot-unused` warning (WP-1404).
//! - **Consumer** (the default, `-fkiln-pch-snapshot[=load]`): when the section is there,
//!   its header ([`MAGIC`], [`FORMAT_VERSION`]) and schema hash are this
//!   build's, its configuration fingerprint matches ([`identity`]) and
//!   the files it read are unchanged ([`find`]), the compile job restores
//!   the roots in order instead of replaying the header
//!   (`syntax_cmd`/`codegen_cmd` with a [`Restore`]); any mismatch or
//!   decode error replays, with a `-v` note naming the first difference.
//!   `=check` also replays and compares ([`check_difference`]).
//! - `KILN_SNAP_TIMING=1` prints the producer's encode time and the
//!   consumer's per-root load split on standard error.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kiln_diag::DiagEngine;
use kiln_lex::Interner;
use kiln_pp::Preprocessor;
use kiln_pp::bmi;
use kiln_sema::Sema;
use kiln_snap::{Reader, Writer};
use kiln_source::SourceManager;

use crate::args::{Args, PchSnapshotUse, PchValidate, SnapshotRoots};
use crate::{SharedWriter, pch};

/// The schema hash of every root the section holds: a snapshot is read
/// only by the build that wrote it. A constant (WP-1401): each root's
/// [`kiln_snap::SchemaHash`], folded at compile time from its fields'
/// constants, so a load walks nothing.
pub(crate) const SCHEMA_HASH: u64 = kiln_snap::SchemaHash::new("snapshot", "roots")
    .field::<SourceManager>("source manager")
    .field::<Arc<Interner>>("interner")
    .root_field("diagnostics engine", DiagEngine::SNAP_SCHEMA_HASH)
    .root_field("preprocessor", Preprocessor::SNAP_SCHEMA_HASH)
    .root_field("sema", Sema::SNAP_SCHEMA_HASH)
    .field::<kiln_pp::PpRecord>("preprocessing record")
    // The head's lookup log (WP-3275: hashed so a change of its shape is
    // a format change).
    .field::<kiln_pp::LookupLog>("lookup log")
    .finish();

/// The descriptor walk of the same roots ([`SCHEMA_HASH`]'s readable
/// form): the descriptors and the constants their types declare, for
/// the cross-check of the two (`schema_constants_cover_every_type`).
#[cfg(test)]
pub(crate) fn schema() -> kiln_snap::Schema {
    use kiln_snap::Snap as _;
    let mut s = kiln_snap::Schema::new();
    SourceManager::schema(&mut s);
    Arc::<Interner>::schema(&mut s);
    DiagEngine::snap_schema(&mut s);
    Preprocessor::snap_schema(&mut s);
    Sema::snap_schema(&mut s);
    kiln_pp::PpRecord::schema(&mut s);
    kiln_pp::LookupLog::schema(&mut s);
    s
}

/// The process's phase marks for `KILN_SNAP_TIMING` (WP-1401): each
/// [`phase`] call while the timer is on adds the time since the previous
/// mark under its name; [`phase_report`] prints the line.
static PHASES: Mutex<Vec<(&'static str, Instant)>> = Mutex::new(Vec::new());

/// Marks the start of the process for the phase timer (`main`, before
/// anything else runs). A no-op unless `KILN_SNAP_TIMING` is set.
pub fn process_started() {
    if timing() {
        phase("start");
    }
}

/// Ends the phase `name` of the process (`KILN_SNAP_TIMING`).
pub(crate) fn phase(name: &'static str) {
    if timing() {
        PHASES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((name, Instant::now()));
    }
}

/// Prints the process's phases (`snapshot-timing: process ...`), each the
/// time since the previous mark, then the total since the first. Called
/// once, just before the process exits.
pub fn phase_report() {
    if !timing() {
        return;
    }
    phase("exit");
    let marks =
        std::mem::take(&mut *PHASES.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    let Some(&(_, first)) = marks.first() else { return };
    let mut line = String::from("snapshot-timing: process");
    for w in marks.windows(2) {
        let _ = write!(line, " {} {:.2} ms,", w[1].0, ms(w[1].1 - w[0].1));
    }
    let last = marks.last().map_or(first, |m| m.1);
    let _ = write!(line, " total {:.2} ms", ms(last - first));
    eprintln!("{line}");
}

/// The section's magic: its first 8 bytes.
pub(crate) const MAGIC: [u8; 8] = *b"KILNSNAP";
/// The section's format version (bytes 8..12, little-endian): the layout
/// of the head ([`head`]) and, since WP-1397, the schema: a change of
/// [`SCHEMA_HASH`] bumps it, and `crates/kiln_driver/pch-snapshot-format.txt`
/// records every (version, schema hash) pair (spec/pch.md "Format
/// versioning"; the `format_record` test). It is independent of kiln's
/// version. Version 2 (WP-1403) added the lookup log to the head;
/// version 3 (WP-1411) is a new diagnostic id (`DiagId`'s schema hash);
/// version 4 (WP-1417) two more ids and two new `Sema` options;
/// version 5 (WP-1422) a new note id; version 6 (WP-1419) a new
/// driver warning id; version 7 (WP-1433) a new AST cold map
/// (`offsetof_layout`); version 8 (WP-1426) the SME diagnostic ids and
/// attribute kinds and the 32-bit `FuncInfo`; version 174 (WP-3275,
/// WP-3276) the lookup log's dropped search directories and module
/// probes, in the head, whose lookup log the schema hash now covers;
/// version 175 (WP-3279) the per-use immediate values of defaults;
/// version 176 (WP-3281) the subst-failed marks of silent failures;
/// version 177 (WP-3272, WP-3274) the guide-scope and undefined-qualifier
/// diagnostics; version 178 (WP-3280) the function-name self-check's
/// diagnostic;
/// version 179 (WP-3290) the uses of references odr-used when built
/// (`Sema::ref_odr_at_build`);
/// version 180 (WP-3400) the using-shadows of unresolved lookups'
/// found lists; version 181 (WP-3406) the transient member-qualifier
/// fields of the template state (not written, named by the schema);
/// version 182 (WP-3401) the shadow each using-shadow's lookup found
/// (`ColdDeclData::shadow_named`).
/// version 183 (WP-3520) the parked written references of one-candidate
/// calls (`OverloadScratch::single_specs`, not written, named by the
/// schema).
/// version 184 (WP-3540) the written-reference table's substitution keys
/// and the key scopes (transient).
/// version 185 (WP-3582) the substituted index of a pack-index
/// expression's selected element (`TemplateTables::pack_index_written`).
/// version 186 (WP-3541) the substitution keys' roots (the root spans
/// and slots of the written-reference section) and the key scopes'
/// suspension depths (transient).
/// version 187 (WP-3583, WP-3589) a variable's placeholder kind
/// (`VarSpec` bits 14-15) and a compound literal's written type
/// (`ColdExprData::compound_literal_written`).
/// version 188 (WP-3640) the declared type as written of a deduced
/// placeholder declaration (`ColdDeclData::written_decl_type`).
/// version 189 (WP-3695) the lookup-context (naming) class on per-
/// specialization and keyed written-reference rows (`SpecRef::naming_class`,
/// `SubstRef::naming_class`).
/// version 190 (WP-3697) the declaration generation counter
/// (`DeclArena::decl_gen`) and per-specialization failure generations
/// (`TemplState::fn_spec_failed_gen`, `TemplState::class_partial_ambig_gen`).
/// version 191 (WP-3688) `RefRole::Label` for written label uses in the
/// written-reference table.
/// version 192 (WP-3690) `ColdDeclData::decl_qualifier` for written
/// nested-name-specifiers on declarations.
/// version 193 (WP-3721) `TemplateTables::explicit_inst_qualifiers` for
/// ordered written qualifiers of every explicit instantiation.
/// version 194 (WP-3702) `StmtArena::end_locs` for statement written extents.
/// version 197 (WP-3728) `PpRecord::skipped_inclusions` for inclusion
/// directives in skipped conditional groups.
/// version 198 (WP-3740) dropped `TemplState::partial_def_loc` and
/// `TemplState::partial_def_head` now that each partial specialization
/// redeclaration has its own `DeclId` and `PartialSpecInfo`.
/// version 199 (WP-3742) `ColdExprData::fp_env`, the per-expression
/// dynamic floating-point environment non-manifest folds decline on.
/// version 200 (WP-3729) `PpRecord::scope` (`PpRecordScope::Full`/`Structure`)
/// and `IncOutcome::SkippedGuard { def: Option<DefIx> }`.
/// version 201 (WP-3758) `TargetTypes::bit_int_max_align_bits` for `_BitInt`
/// target alignment in the Oven without `opaque_size_align`.
/// version 202 (WP-3716) `ColdExprData::string_token_locs` for source-order
/// token locations of concatenated `StringLiteral`s.
/// version 203 (WP-3706) `WrittenRefsSection::token_less` for token-less
/// selections (spec/ast.md §18.15).
/// version 204 (WP-3766) `TemplateTables::spec_written_args` for
/// per-declaration written template arguments of explicit specializations and
/// explicit instantiations.
/// version 205 (WP-3720) `Stage3::str_spaces` and `Stage3::str_space_bits` for
/// per-token white-space-before flags on `Stringize` made tokens.
/// version 206 (WP-3772) `MemoVal::fold_flags` and `Ast::eval_rejected` for
/// checked silent fold reliance propagation across memo hits and compat-19
/// pre-evaluated constants.
/// version 207 (WP-3784) `TypeView::BitInt::width_expr`,
/// `TypeView::Vector::size_expr`, `TemplateTables::explicit_inst_types`, and
/// `ColdExprData::dtor_written_type`.
/// version 208 (WP-3782) `WrittenRefsSection::friend_head_refs` and
/// `HeadBuild::refs` for friend class template head written-reference ranges.
/// version 209 (WP-3803) three ICE contextual-conversion diagnostic IDs
/// (`sema_ice_{incomplete_type,explicit_conversion,ambiguous_conversion}`).
/// version 210 (WP-3826) `Sema::nttp_resolve` transient NTTP overload-resolution
/// scratch field in `Sema::SNAPSHOT_FIELDS`.
/// version 211 (WP-3828) `Stage3::dir_reads` (replacing `Stage3::cond_reads`)
/// and `Stage3::has_inc_reads` so computed `#include`/`#include_next`/`#import`/
/// `#embed` rows share the per-directive reads table with conditionals.
/// version 212 (WP-3831) two parse diagnostic IDs
/// (`parse_attributes_on_namespace_alias`, `parse_nested_namespaces_with_attributes`).
/// version 213 (WP-3850) `DeclExtents::ns_heads`, each namespace opening's
/// header (`namespace`/`inline` keywords, attribute and not-spelled flags).
/// version 214 (WP-3856) diagnostic IDs for kind conflicts and nested
/// namespace heads.
/// version 215 (WP-3849) `WrittenRefsSection::search_pool`, `search_rows` and
/// `spec_search_rows` for operator name searches.
/// version 216 (WP-3862, WP-3863, WP-3865) `FileEntry` identify-only tag (`IDENTIFIED`),
/// `Preprocessor::import_entered`, and `SkippedInclusion::resolution` (`SkippedIncResolution`)
/// for identify-only `#embed`/skipped-probe `FileId`s, `#import` isolation, and opt-in
/// skipped-group inclusion resolution in `PpRecord`.
/// version 217 (WP-3885) `AdlSet` bringer slices and written-reference lookup
/// route sets (`route_sets`, `route_names`, `route_items`, `spec_ord_routes`).
/// version 218 (WP-3893, WP-3894) `StackEvent::push` (O(1) `push_of`),
/// `PpRecord::line_directives` (`LineDirective`), `Stage3::has_non_cond_reads`
/// (`ReadOwner::{Cond, Inc, Line}`), and `Stage3::stack_reads_pool` /
/// `Stage3::stack_read_ranges` (shared-prefix `ReadOwner::Stack` reads plus
/// `reads_incomplete`).
/// version 219 (WP-3875) `NamespaceHead::rbrace` in `DeclExtents::ns_heads`,
/// `DeclExtents::imported_ranges` for BMI-image file-range verdicts,
/// `FileRangeError::{Imported, StaleFile}`, and `SourceManager::partial_bases`.
/// version 220 (WP-3900) the diagnostic ID `drv_verify_decl_order`.
/// version 221 (WP-3903) diagnostic ID `cg_member_pointer_no_layout`.
/// version 222 (WP-3943) diagnostic ID `sema_template_c_linkage`.
/// version 223 (WP-3866) diagnostic ID `drv_verify_written_refs`;
/// `RefLead::expr`, a mapped range's expression location; `Sema::lex_opts`
/// (configuration) and `Sema::recent_toks` (scratch).
/// version 224 (WP-3906) `PpRecord::shadow`, the shadow-preprocessing
/// tables (not carried).
/// version 225 (WP-3961) `RouteKind::Ordinary::udir` is an `Option<UdirPath>`
/// and `WrittenRefsSection` carries `udir_chains` / `udir_chain_items`.
/// version 226 (WP-3938) the diagnostic ID `sema_concept_self_reference`.
/// version 227 (WP-3918) `WrittenRefsSection::marks_on`, `marks`, `spec_marks` and
/// `inst_decls` (lookup-time marks), and the `Sema::lmarks` scratch field.
/// version 228 (WP-3957) `TokenLessSelection::holder`, the defaulted
/// comparisons' definition-context ordinary routes (`CompareState::ord_routes`)
/// and `Sema::written_tl_patterns`, the pattern declarations of instantiated
/// locals and closures (token-less holders).
/// version 229 (WP-3919) `WrittenRefsSection::spec_misses`, the
/// per-specialization rows no recording site could place, and
/// `TemplState::conv_written_ret`.
/// version 230 (batch 7) the combined schema of versions 227–229.
/// version 231 (batch 8, WP-3958, WP-3986a, WP-3963, WP-3970, WP-3971)
/// diagnostic ID `sema_extern_c_compat` (`Group::ExternCCompat`) and removal
/// of `HeadBuild::c_linkage`; `DefSource::ForcedInclude`, `Provenance` on
/// `Definition`/`Undef`/`Inclusion` and `Stage3::{cond_prov, undef_prov,
/// skipped_macro_prov, push_prov, once_prov}`, and `PpRecord::skipped_macros`
/// (`SkippedMacro`).
/// version 232 (WP-4003) friend bindings and deferred using-declaration candidates.
/// version 233 (WP-3860) `TemplState::dependent_subst_frame`.
/// version 234 (WP-4004) first using-directive paths of written entries and
/// definition-time candidates in `WrittenRefsSection`.
/// version 235 (WP-3861) `TemplState::dependent_member_specs`.
/// version 236 (WP-3933) `WrittenRef::extra_flags` (`REF_WOULD_BE_DEPENDENT`) for
/// definition-resolved template-pattern expression and mem-initializer entries.
/// version 237 (WP-4142) qualified routes and interned namespace steps in
/// `WrittenRefsSection`.
/// version 238 (WP-4189) `Sema::written_memos` (alias-RHS, satisfaction, and
/// atom written-lookup memos).
/// version 239 (WP-4111 + WP-4162 on top of 238) `Sema::optimize_off`, `ModSema::Frame::saved_optimize_off`,
/// `Ast::dependent_libraries`, `#pragma clang optimize` / `#pragma comment` /
/// `#pragma unused` diagnostics, and `DiagId::sema_used_but_marked_unused`.
/// version 240 (WP-4193 on top of 239) the location of each recorded partial
/// specialization's closing template-argument angle in `WrittenRefsSection`.
/// version 241 (WP-4215 + WP-4218 on top of 240) `WrittenRefsSection::declared`
/// links written declarations, and `LookupLog::list_origins` (`SearchDirOrigin`
/// per search-list entry).
/// version 242 (WP-4245 + WP-3994 on top of 241) substitution-key completeness accounts (`SubstKey::unaccounted`,
/// parse-time region spans, member-partial `outer_bound` records, explicit
/// delegation records, and per-key account metadata in `WrittenRefsSection`,
/// plus `HeadBuild::region_spans`), and `Sema::ambient` (`Ambient` struct
/// encapsulating the ambient state fields, including `optimize_off`) with the
/// `sema_fields!` four-way state census (`entity`, `ambient`, `order`, `diag`).
/// version 243 (WP-4263 Stage 1 on top of 242) `TemplateTables::anon_window_tags`
/// (`ColdMap<DeclId, ListId>`).
/// version 244 (WP-4308 on top of 243) the `sema_duplicate_attribute`
/// diagnostic id (GNU `error` / `warning` attributes kept as `ErrorAttr`).
/// version 245 (WP-4290 on top of 244) `QualStep::AnonRecord` route steps
/// (transparent anonymous-union and anonymous-struct members).
/// version 246 (WP-4305 + WP-4306 on top of 245) the `availability` attribute
/// (`AttrKind::AVAILABILITY` and its argument list) and its diagnostic IDs.
/// version 248 (batch49 on top of 247): the class-C subject diagnostic ids
/// (WP-4307: `sema_attribute_ivar_only`, `sema_attribute_nsobject_typedef_only`,
/// `sema_attribute_independent_class_typedef_only`); typedef alignment for
/// reflection values and the `TypeContext::reflection_arg_keys` map of
/// witness-free template arguments (WP-4171).
/// version 249 (batch50 on top of 248): new pragma diagnostic IDs
/// (WP-4072: `parse_numeric_udl`, `parse_pragma_max_tokens_*`); the
/// `-Wnon-c-typedef-for-linkage` diagnostic IDs (WP-4096); the transient
/// `Sema::pending_friend_cmp` (WP-4386); ordered leading return type
/// locations and the written signature source of a specialized member
/// function template (WP-4231); the header-unit input conflict diagnostic
/// and captured source spellings for header-unit file ranges (WP-4194);
/// `InstState::anon_window` (`AnonWindowGraph`: order-independent request
/// graph for unnamed local class linkage-name suppression, WP-4263).
/// version 250 (batch51 on top of 249): diagnostics for pre-C++20
/// pointer-to-member calls and casts that drop qualifiers through unrelated
/// levels (WP-4112); diagnostic IDs for a use of an unparsed template
/// default (WP-4059).
/// version 251 (WP-4401 + WP-4402 on top of 250): `TypeAttrKind::Aligned`
/// (reflection-carried aligned-typedef layout on spliced types and injected
/// fields) and `MetaState::info_values` (transient scratch for encoded
/// `info` vector results).
/// Version 252 (WP-4480) carries the unkeyed marks of specialization rows.
/// Version 253 (WP-4501) adds `PpRecord::image_by_file`, rebuilt on
/// restore from the declaration image records.
/// Version 254 (WP-4489) adds the transient `PpRecord::read_count`.
/// Version 255 (WP-4467) adds function attribute index diagnostics.
/// Version 256 (WP-4246) requires non-type parameter type slots in partial match roots.
/// Version 257 (WP-4488) adds the Clang configuration diagnostics.
/// Version 258 (WP-4537) adds `RouteKind::Member` to written references.
/// Version 259 (WP-4533) adds the post-name namespace attribute diagnostic.
/// Version 260 (WP-4560) records whether a friend binding awaits instantiation.
/// Version 261 (WP-4546) adds the transient deduced argument type checks.
/// Version 262 (WP-4562) adds the transient deduced array-bound checks.
/// Version 263 (WP-4670) carries failed substitution evidence.
/// Version 264 (WP-4658) carries complete dependent alias withholding decisions.
/// Version 265 (WP-4702) carries function-prototype parameter text-owner links in written references.
/// Version 266 (WP-4721) carries typed destructor-companion links in written references.
/// Version 267 (WP-4704) adds `ColdExprData::conv_written_type`.
/// Version 268 (WP-4720) carries `SubstKind::NttpType` substitution keys.
/// Version 269 (WP-4734) carries `ExprDeps::LOCAL` (bit 5, value 32) for
/// non-dependent template-local references instead of `ExprDeps::INSTANTIATION`.
/// Version 270 (WP-4742) adds function template `Deduction` `RegionPart` variants (`ReturnType`, `ParamType`, `Noexcept`, `Explicit`).
/// Version 271 (WP-4477) adds `TemplState::decl_type_spans`.
/// Version 272 (WP-4773) adds `TemplateTables::dependent_using_owner`.
/// Version 273 (WP-4788) adds `SpecMiss::frame` (`SpecMissFrame`).
/// Version 274 (WP-4760) adds `DeclExtent::order_exempt` for parser-recorded
/// declaration-order exemptions.
/// Version 275 (WP-4786) carries dependent range-for ordinary routes/udirs/pattern origins
/// and unit-level `known_divergences` in written references.
/// Version 276 (WP-4833) adds `VarData::local_index` (`Ast::local_index`).
/// Version 277 (WP-3930) adds `DeclExtent::locus` for exact declaration-order loci.
/// Version 278 (WP-4869) adds `TemplateTables::dependent_member_found`.
/// Version 279 (WP-4920) adds `DiagId::sema_using_decl_empty_pack`.
/// Version 280 (WP-4929) adds `Sema::std_non_addr_warned` and the non-addressable
/// `std` function diagnostic ids.
/// Version 281 (WP-4832) removes `OverloadState::template_id_queued` (replaced by the
/// transient `SpecialState::pending_tid_uses`).
/// Version 282 (WP-4927) adds `ImmState::pattern_const_eval_calls`.
/// Version 283 (WP-4854) adds `Sema::member_depr_init`.
/// Version 284 (WP-4883) adds `DiagId::parse_templated_using_directive_declaration`.
/// Version 285 (WP-4907) adds `DiagId::sema_explicit_inst_storage_class` and
/// `DiagId::sema_friend_function_spec_def`.
/// Version 286 (WP-4858) adds `DiagId::sema_explicit_inst_not_instantiation`.
/// Version 287 (WP-4901) adds `OverloadScratch::ambiguous_member_template`.
/// Version 288 (WP-4931) adds `DiagId::parse_using_namespace_in_class`.
/// Version 289 (WP-4859) adds `DiagId::sema_template_in_declaration_name` and
/// `DiagId::sema_new_returns_null`.
/// Version 290 (WP-4913) adds `ConceptState::new_auto_locs` for constrained
/// placeholder `new`-expression keyword locations across PCH restore.
/// Version 291 (WP-4828) adds the skipped scratch counter `Sema::emitted_failures`.
/// Version 292 (WP-4899) marks transient `ManglingState::journal` as `#[snap(skip)]`.
/// Version 293 (WP-4790) carries selection-place to `Deduction`/`PartialMatch`
/// key links (`subst_place_attempts`, including `SpecEntry { spec, entry }`),
/// `PLACE_INCOMPLETE` flags (`subst_place_incomplete`: `Unswept*`,
/// `UnrecordedSelection`, `ConstEval`, `DeductionGuide`), pattern-place nodes
/// and `pattern_heads`, `Templates::nns_component_locs`, and
/// `TokenLessRole::{DeclInit, LambdaCapture, DecltypeScope, ReturnInit,
/// TypeQuery, ThrowInit, NewInit}` in written references.
/// Version 294 (WP-4967) adds `PpRecord::fates` (not carried: `#[snap(skip)]`,
/// named by the schema).
/// Version 295 (WP-4966) adds `PpRecord::dir_bytes` (the directive bytes
/// and where each `_Pragma` that ran is written or taken in) and
/// `PpRecord::counter_at` (where each `__COUNTER__` expanded is), and the
/// skipped `PpRecord::written`; WP-4975 makes `MacroDef`'s flags and
/// `PpRecord::flags` atomics and shares definitions as `Arc`s.
/// Version 296 (WP-4986) carries `SubstKind::BaseClause` keys and
/// `RegionPart::BaseClause` spans for dependent class base-clauses.
/// Version 297 (WP-4976) adds `SourceManager::volatile_locs` (sorted file
/// locations where a `_Pragma` ran or a `__COUNTER__` expanded) so
/// `SourceManager::editable_range` and `editable_file_range` refuse spans
/// taking them in across PCH snapshot restores too.
/// Version 298 (WP-4996) carries `SubstKind::{VarInit, ConstexprBody}` keys and
/// `RegionPart::{VarInit, ConstexprBody}` spans.
/// Version 299 (WP-4987) carries `subst_inst_caller_events` (the attempt
/// events each instantiation gave its caller, by entity and reach) in
/// written references.
/// Version 300 (WP-5018) adds `TemplState::fn_spec_eval_miss`, the function
/// template specializations whose substituted signature evaluated an
/// operand no written-reference key row records.
/// Version 301 (WP-5035) adds `TemplState::nttp_default_parse`, a transient
/// flag skipped in snapshots that changes only the schema hash.
/// Version 302 (WP-4999) turns `subst_inst_caller_events` into a per-entity
/// set with `CallerEvent::Inst` links to nested or reused instantiations.
/// Version 303 (WP-5037) carries `member_default_spec_owners` (the exact
/// `written_spec_row()` owner of each deferred member-template NTTP default)
/// in written references.
/// Version 304 (WP-5026) renames `TemplState::fn_spec_eval_miss` to
/// `TemplState::extent_miss` for general entity-extent summary carry.
/// Version 305 (WP-5034) adds `PpRecord::arg_pos`, an argument-position
/// index skipped in snapshots that changes only the schema hash.
/// Version 306 (WP-5043) carries `PpRecord::fates` (the fate logs: runs,
/// puncts, `__VA_OPT__` outcomes, directive lines) and
/// `PpRecord::restored_why`: a carried `Full` record is complete.
/// Version 307 (WP-5033) adds `TemplState::exc_spec_miss`, the functions
/// whose computed exception specification read an unproved part.
/// Version 308 (WP-5002) adds the Sema scratch field `delayed_diag_seq`,
/// not written in snapshots, which changes only the schema hash.
/// Version 309 (WP-5001) carries the passed `Deduction` step identities
/// (`subst_deduction_passed`) in written references.
/// Version 310 (WP-5071) adds the `sema_using_dependent_value_is_type`
/// diagnostic id, which changes only the schema hash.
/// Version 311 (WP-5087) carries the made-by links of template-keyed rows
/// (`subst_spec_made_by`, `subst_token_less_made_by`) in written
/// references; `PlaceIncomplete::ParentOmitted` (tag 9) is a known reason.
/// Version 312 (WP-5068) adds `TemplState::sat_memo_miss`, the cached
/// satisfaction checks whose computation charged a holder.
/// Version 313 (WP-5075) adds `TemplState::body_miss`, the `constexpr`
/// functions whose parsed body read an unproved part.
/// Version 314 (WP-5062) adds `Sema::nns_shadowed_typedef`, the typedef or
/// alias a nested-name-specifier component found through a using-declaration.
/// Version 315 (WP-5114) adds the transient `Sema::mangled_types` and
/// `Sema::unmangled_region`, and the dependent-call record of written
/// references (`REF_DEPENDENT_CALL`, `REF_CALL_HELD` in `extra_flags`).
/// Version 317 (WP-5118) carries the substitution keys' spelling records
/// (`subst_key_spelling`) in written references.
/// Version 318 (WP-5127) adds `OverloadCandidateSet::dm_discarded`, the
/// debug check that no candidate of a discarded trial is viable at
/// selection (spec/ast.md §18.14.14).
/// Version 319 (WP-5121) adds `TemplState::late`, the graph of late-charge
/// waits: its vertices, each pending extent bit's vertex, and each waiting
/// key's edges.
/// Version 320 (WP-5142) adds `TemplState::selection_miss`, the selection
/// bits of class templates and selection marks of their specializations
/// (rule S).
/// Version 321 (WP-5133) adds the odr-use options (`Args::odr_uses`,
/// `Args::dump_odr_uses`), excluded from the identity.
/// Version 322 (WP-5134) adds `Sema::pattern_friend_class_firsts`, the
/// friend class templates of templated classes that are the first
/// declaration of their entity, which key a later class template,
/// `TemplState::pattern_friend_fn_defs`, the friend functions of templated
/// classes declared as definitions, which never key their entity, and the
/// arena's cold maps `ColdDeclData::pattern_friend_key` and
/// `pattern_friend_keyed`, the side relation between a friend that declared
/// an entity first and the declaration it keys.
/// Version 323 (WP-5141) writes the odr-use records of `Ast::odr_uses`
/// (spec/ast.md §29.6.11), the links from an instantiation to its pattern
/// included, and the `odr-use records` identity component.
/// Version 324 (WP-4972) adds `FateLog::pragma_ops`, carrying `_Pragma`
/// string-literal operands in the snapshot-carried fate logs.
/// Version 325 (WP-5182) packs local and ambient conditional provenance into
/// `Stage3::cond_prov` (`Vec<CondProv>`, 1 byte per conditional row) and adds
/// the transient `#[snap(skip)]` `Stage3::scope_state` for
/// `PpRecord::cond_local_provenance` / `cond_ambient_provenance`.
/// Version 326 (WP-5183) adds `SkippedInclusion::guarded_by_has_include` to
/// `PpRecord` for locally proven positive `__has_include` /
/// `__has_include_next` guards on skipped `#include` / `#include_next`
/// directives (spec/pp.md "Preprocessing record").
/// Version 327 (WP-5013) adds `TokenLessRole::SelectedCtor` (tag 36) for
/// selected-constructor rows at direct-init/mem-init/default-init places.
/// Version 328 (WP-4977) adds the `sema_immediate_fn_used_before_defined`
/// diagnostic id, which changes only the schema hash.
/// Version 329 (WP-5197) widens `TypeContext::alias_converted` values from
/// `ArgListId` to `AliasConvertedArgs { args, written }` and records full
/// canonical converted argument tuples for dependent alias template
/// specialization sites as well as non-dependent ones (validated on restore).
/// Version 330 (WP-5196) adds `Lookup::skipped_probe` in the head's
/// `LookupLog` so PCH snapshot restore re-checks skipped-group probes
/// (`stat`-only) even in producer-searched directories and on the same
/// search list.
/// Version 331 (WP-5249) gives written-reference entries an ADL reach
/// in the keys-enabled pattern metadata.
/// Version 332 (WP-5243) carries keys-only written template-id recognition
/// records (`template_ids` and `template_id_decls`) in `WrittenRefsSection`
/// (`spec/ast.md` §18.18).
/// Version 333 (WP-5217) adds prior prefix main files (`prefix_main_files`)
/// and per-inclusion resolved system origin (`Inclusion::resolved_system`) to
/// `PpRecord` in both `Full` and `Structure` scopes (validated on restore).
/// Version 334 (WP-5271) adds `#[snap(skip)]` `PpRecord::skipped_lookup`
/// (schema hash only; not serialized, wire format unchanged).
/// Version 335 (WP-5165) carries the quiet-window count of written
/// references (`suspended_instantiations`), module-image entry ranges,
/// parsed template argument-list spans (`arg_lists`), and the
/// selection-coverage region parts, and adds `Args::dump_selection_coverage`,
/// excluded from the identity (`spec/ast.md` §18.19).
/// Version 336 (WP-5232) adds function-template deduction-input provenance
/// (`subst_deduction_inputs`, `subst_deduction_input_params`,
/// `subst_deduction_input_operands`) to `WrittenRefsSection`.
/// Version 337 (WP-5268) describes the transient using-declaration ID
/// on `Diag`. The ID is skipped by the snapshot encoder.
/// Version 338 (WP-5094) adds `TemplState::atom_memo_miss` and
/// `TemplState::atom_memo_late` for atomic-constraint memo taint and late
/// waits carried alongside `ConceptState::atom_cache`.
/// Version 344 (WP-5084) stores indirect-call proof in the Oven memo's
/// `proof_flags` byte and carries lambda body evidence in `body_miss`.
/// Provisional versions 341 and 342 can lack misses from required
/// evaluations inside constexpr bodies and must replay the prefix.
/// Version 345 (WP-5301) adds the transient condition reach cache on
/// the preprocessing record. Its contents are skipped by the encoder.
/// Version 346 (WP-5417) carries the candidate routes through
/// using-directives of written and token-less calls and operators.
/// Version 347 (WP-5437) adds the skipped scratch counter
/// `Sema::trait_oper_lookups`. Version 348 (WP-5437) adds the skipped
/// scratch fields `Sema::trait_oper_sites` and `Sema::trait_oper_watch`.
/// Version 349 (WP-5437) adds the skipped scratch field
/// `Sema::trait_oper_places`. Version 350 (WP-5447) adds the skipped
/// fields `Diag::about`, `PendingInst::origin`, the instantiation
/// stack's drain-origin fields, `Sema::trailing_subject`,
/// `Sema::written_dtor_name` and the immediate invocations' unwritten
/// callee set (what a diagnostic is about; a restored one has none).
/// Version 351 (WP-5450) carries the formed-type record of class and
/// alias template-id rows (`WrittenRefsSection::formed_rows`,
/// `formed_classes`, `formed_reasons`).
/// Version 362 (WP-5764) carries the definition-only routes of
/// member-access qualifier components (`WrittenRefsSection::def_only`) and
/// their site form in the transient walk provenance.
/// Version 363 (WP-5596) carries the overlay of the lexical lists
/// (`Ast::lexical_lists`).
/// Version 369 (WP-5603) reads `failed` for every failed root slot of a
/// failed partial match, also before an argument slot, and carries the
/// `->` row of a failed member access. Earlier snapshots hold the old roots.
/// Version 370 (WP-5749) has two new diagnostic ids (`DiagId`'s schema
/// hash).
/// Version 376 (WP-5579) carries the written qualifiers of
/// pseudo-destructors (`WrittenRefsSection::pseudo_dtors`).
/// Version 377 (WP-5619) carries the diagnostic ID `drv_verify_held_vars`,
/// the counting probes of an expansion statement
/// (`ExpansionData::count`, `count_form`) and the loops of a body made to
/// iterate a range argument (`eval_loops`).
/// Version 390 (WP-5745) carries what each substitution key skipped and what
/// its certificate leaves out (`WrittenRefsSection::subst_key_skips`,
/// `subst_skipped_names`, `subst_key_exempt`).
/// Version 391 (WP-5928) adds the `sema_friend_spec_requires_clause`
/// diagnostic id.
/// Version 392 (WP-5763) carries the candidates each resolved call and
/// operator had (`AdlSet::found`, `WrittenRefsSection::candidate_rows` and
/// its token-less twin).
/// Version 393 (WP-5674) adds the skipped fields `InstState::arg_uses_left`
/// and `InstState::dependent_cast`; the bytes are those of version 392.
/// Version 394 (WP-5906) is a new diagnostic id
/// (`sema_enum_alignment_changed`) and the uses of opaque enumerations
/// behind it (`Sema::opaque_enum_uses`, not written, named by the schema).
/// Version 395 (WP-5944) adds the diagnostic ids
/// `sema_member_not_yet_instantiated` and
/// `note_non_instantiated_member_here`, which change only the schema hash.
/// Version 396 (WP-5691) records the class heads that out-of-class member
/// declarations repeat (`RegionPart::Enclosing*`, `HeadBuild::repeats_class`)
/// and the constraints of abbreviated function templates
/// (`RegionPart::AbbreviatedConstraint`).
/// Version 397 (WP-6214) carries the completed constraint checks that were
/// found to select nothing without a token and have no key: they were
/// trivial, or an imported image left their key out
/// (`subst_judged_checks`), in written references.
/// Version 398 (WP-5816) adds the `sema_deduced_incomplete_pack`
/// diagnostic id and `DeducedArgs::empty_packs`, which is not encoded.
/// Version 399 (WP-5689) carries which `Type` entries name the tag of an
/// elaborated-type-specifier (`WrittenRefsSection::elaborated_tags`).
/// Version 400 (WP-6249) carries the failed requirements that a key's
/// skipped places stand behind (`WrittenRefsSection::subst_skip_stops`).
/// Version 401 (WP-5560) carries the marks of the entries that name a
/// `^^` operand (`WrittenRefsSection::reflect_operands`).
/// Version 402 (WP-5770) carries what instantiations find in the object's
/// class for the first name of a member-access qualifier
/// (`WrittenRefsSection::object_sites`) and the written form of that name
/// in the transient walk provenance.
/// Version 403 (WP-6254) carries where the counted misses of a substitution
/// key stand, behind its skipped places (`SkipReason::is_miss`).
/// Version 404 (WP-5599) replaces the skipped counter `Sema::unevaluated`
/// (and what `Sema::immediate` counted of constant evaluation) by the
/// skipped stack `Sema::eval_ctxs`, at its base when a snapshot is taken.
/// Version 405 (WP-6279) has three new diagnostic ids (`DiagId`'s schema
/// hash).
/// Version 409 (WP-5941) carries where a module unit's private module fragment
/// begins (`UnitInfo::private_from`).
/// Version 410 (WP-6441) carries whether a stored braced-init-list was
/// formed again from the braces a pattern kept (`InitList::kept`), and adds
/// a diagnostic id.
/// Version 411 (WP-5584) renames the Oven memo key's `func` to `func_ctx`:
/// bit 29 of it marks the entries of a client's checked folds, which report
/// what a `__builtin_constant_p` conditional relied on.
/// Version 412 (WP-5787) carries the declarations that lost a written
/// attribute and what the unit's pragmas and file-scope `asm` texts can do
/// (`AttrArena::dropped`, `AttrArena::unit_effects`).
/// Version 413 (WP-6865) carries the places left unsearched by
/// argument-dependent lookup (`AdlSet::unsearched`).
/// Version 414 (WP-5787) adds the attribute and unit effects of version 412
/// to the layout of version 413.
/// Version 415 (WP-6895) carries whether a pragma that names a symbol
/// changed no declaration (`AttrArena::silent_pragma`).
/// Version 416 (WP-6909) gives the Oven's type table the classes that a
/// recording notes. They are not stored: no byte of a snapshot changes, but
/// the schema hash has every field.
/// Version 417 (WP-6958) adds `DiagId::lex_reserved_macro_suffix`, changing
/// the diagnostic table's schema hash.
/// Version 418 (WP-6967) carries the first requests for constexpr checks
/// held while a class argument is incomplete. The pattern cache is rebuilt.
/// Version 419 (WP-6973) keeps the link between deferred completeness
/// checks and the definitions made for a default argument or initializer.
pub(crate) const FORMAT_VERSION: u32 = 419;
/// The length of the magic and the format version.
pub(crate) const HEADER_LEN: usize = 12;

/// The fields of [`Args`] the fingerprint leaves out, reset to their
/// defaults before the rest is compared (spec/pch.md, the
/// identity table, gives the argument for each): they cannot change the
/// front end's state at the end of the prefix, or they are compared by
/// their effect in a component of their own ([`identity`]).
#[allow(clippy::too_many_lines, reason = "one line per field of Args")]
fn excluded(args: &Args) -> Args {
    let d = Args::default();
    Args {
        // By effect: the feature queries, and every parsed field below.
        argv: d.argv,
        // Inputs, outputs, the action and its reports.
        inputs: d.inputs,
        output: d.output,
        input_files: d.input_files,
        action: d.action,
        compile: d.compile,
        precompile: d.precompile,
        phase_args: d.phase_args,
        module_output: d.module_output,
        // By effect: the mode (in `options`), the language, the Clang level
        // of a versioned name (the predefined macros) and the GCC
        // installation (the search path) are compared.
        argv0: d.argv0,
        launcher: d.launcher,
        gcc_ignored_options: d.gcc_ignored_options,
        gcc_ignored_words: d.gcc_ignored_words,
        program: d.program,
        version: d.version,
        verbose: d.verbose,
        help: d.help,
        print_resource_dir: d.print_resource_dir,
        probe: d.probe,
        print_commands: d.print_commands,
        errors: d.errors,
        // Dumps and reports of the main file's compile.
        dump_ast: d.dump_ast,
        dump_ast_filter: d.dump_ast_filter,
        dump_record_layouts: d.dump_record_layouts,
        dump_vtable_layouts: d.dump_vtable_layouts,
        dump_cfg: d.dump_cfg,
        dump_used_but_undefined: d.dump_used_but_undefined,
        dump_written_refs: d.dump_written_refs,
        dump_written_ref_census: d.dump_written_ref_census,
        dump_written_ref_spellings: d.dump_written_ref_spellings,
        dump_key_entities: d.dump_key_entities,
        dump_deduction_inputs: d.dump_deduction_inputs,
        dump_selection_coverage: d.dump_selection_coverage,
        // The written-reference table is carried when the producer
        // recorded it and read when the consumer does (spec/ast.md
        // §18.10.1): either side may differ.
        written_refs: d.written_refs,
        written_ref_keys: d.written_ref_keys,
        written_ref_marks: d.written_ref_marks,
        // The use graph of the discarded-only marks is the consumer's own
        // (spec/ast.md §18.14.14): a prefix carries none of it yet.
        discard_check: d.discard_check,
        // A prefix records no static-initialization facts; the consumer
        // records its own (spec/ast.md §25.5).
        static_init_facts: d.static_init_facts,
        // Not carried; a consumer recording them marks the prefix unrecorded.
        fn_names: d.fn_names,
        dump_fn_names: d.dump_fn_names,
        odr_uses: d.odr_uses,
        dump_odr_uses: d.dump_odr_uses,
        odr_uses_off: d.odr_uses_off,
        dump_decl_extents: d.dump_decl_extents,
        dump_expr_extents: d.dump_expr_extents,
        dump_stmt_extents: d.dump_stmt_extents,
        dump_friend_forms: d.dump_friend_forms,
        dump_friend_bindings: d.dump_friend_bindings,
        // The preprocessing record likewise: carried when the producer
        // recorded it, read when the consumer records (spec/pp.md
        // "Preprocessing record", stage 4).
        pp_record: d.pp_record,
        pp_record_scope: d.pp_record_scope,
        pp_record_resolve_skipped: d.pp_record_resolve_skipped,
        dump_pp_record: d.dump_pp_record,
        dump_pp_record_source_order: d.dump_pp_record_source_order,
        dump_pp_record_fates: d.dump_pp_record_fates,
        // Shadow preprocessing is the consumer's own: a restored prefix
        // is `SHADOW_INCOMPLETE` (spec/pp.md "Shadow preprocessing").
        pp_shadow_volatile: d.pp_shadow_volatile,
        pp_shadow_havoc: d.pp_shadow_havoc,
        pp_shadow_params: d.pp_shadow_params,
        // The builtin-macro literal table is the consumer's own: a
        // snapshot carries none (spec/ast.md §22.4).
        builtin_literals: d.builtin_literals,
        cfg_stats: d.cfg_stats,
        memory_report: d.memory_report,
        time_trace: d.time_trace,
        bmi_image_census: d.bmi_image_census,
        bmi_image_census_all: d.bmi_image_census_all,
        verify_subst_failed: d.verify_subst_failed,
        verify: d.verify,
        no_crash_diagnostics: d.no_crash_diagnostics,
        crash_diagnostics_dir: d.crash_diagnostics_dir,
        crash_for_testing: d.crash_for_testing,
        // In C++ a component of its own, compared by name.
        omit_completion_places: d.omit_completion_places,
        // A library entry's (which refuses `-include-pch`).
        env: d.env,
        no_side_outputs: d.no_side_outputs,
        // The namespace layout is never carried (WP-5457): the consumer
        // records or declines its own.
        no_ns_layout: d.no_ns_layout,
        // Dependency output, the PCH options themselves, and the
        // `-include`s (the PCH's own are matched by the record; the
        // consumer's later ones are entered after the restore).
        deps: d.deps,
        pch: d.pch,
        includes: d.includes,
        // After the front end: debug information, the back end, the
        // pass pipeline, the assembler and the linker.
        debug: d.debug,
        backend: d.backend,
        hod: d.hod,
        disable_llvm_passes: d.disable_llvm_passes,
        asm: d.asm,
        link: d.link,
        quiet_unused_arguments: d.quiet_unused_arguments,
        no_unused: d.no_unused,
        modules_prune_interval: d.modules_prune_interval,
        modules_prune_after: d.modules_prune_after,
        // How diagnostics are shown, and the warning policy (compared by
        // effect).
        diag_args: d.diag_args,
        // Compared in components of their own, by effect where the
        // effect is computed.
        std: d.std,
        ansi: d.ansi,
        target: d.target,
        macros: d.macros,
        macro_prefix_map: d.macro_prefix_map,
        source_path_style: d.source_path_style,
        reproducible_time: d.reproducible_time,
        dirs: d.dirs,
        sysroot: d.sysroot,
        isysroot: d.isysroot,
        // WP-1403: these only drop directories from the search list
        // (and the `<meta>` hint after a lookup that failed, which a
        // prefix with a snapshot has not had); `-stdlib=` also reaches
        // sema and stays in `options`.
        nostdinc: d.nostdinc,
        nostdincxx: d.nostdincxx,
        nostdlibinc: d.nostdlibinc,
        nobuiltininc: d.nobuiltininc,
        // WP-1403: compared by the prefix's `#embed` / `__has_embed`
        // lookups, which are repeated with the consumer's list.
        embed_dirs: d.embed_dirs,
        resource_dir: d.resource_dir,
        gcc_toolchain: d.gcc_toolchain,
        gcc_install_dir: d.gcc_install_dir,
        llvm_dir: d.llvm_dir,
        // WP-1404: `-O0` is what no `-O` gives, to every reader of the
        // field (the predefines, the sanitizers, code generation), so a
        // PCH built without it matches a consumer with it. Other levels
        // stay as spelled (their predefines are a component too).
        opt_flag: args.opt_flag.clone().filter(|f| f != "-O0"),
        // WP-1557: the `.mason.meta` unit is written after the front end.
        // WP-1619: so is `-fmason-metadata-system-unit`.
        codegen: crate::codegen_flags::CodegenFlags {
            mason_meta: None,
            mason_system_unit: false,
            ..args.codegen.clone()
        },
        ..args.clone()
    }
}

/// The fingerprint of a compile (spec/pch.md): named
/// components, compared in order, the first difference refusing the
/// snapshot. Each is derived from the parsed configuration (the
/// toolchain resolved, the predefines built, the warning policy built),
/// so options that reach the same state agree whatever their spelling;
/// every option not left out by [`excluded`] is in the last component.
pub(crate) fn identity(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &kiln_diag::DiagOptions,
) -> Vec<(String, String)> {
    identity_and_list(args, tc, std, diag_opts).0
}

/// The name of the identity component of the search list, compared by
/// the prefix's lookups when its text differs (WP-1403).
pub(crate) const SEARCH_PATH: &str = "include search path";
/// The name of the identity component of the working directory, left
/// out when the prefix does not depend on it (WP-1403).
pub(crate) const WORKING_DIRECTORY: &str = "working directory";

/// The producer's policy for the closure numbers already stored in the AST.
const CLOSURE_NUMBERING: &str = "Itanium closure numbering";
const CLOSURE_NUMBERING_POLICY: &str = "7";

/// The producer recorded member-pointer class type patterns (WP-4282).
const WRITTEN_TYPE_PATTERNS: &str = "written type patterns";
const WRITTEN_TYPE_PATTERNS_POLICY: &str = "member-pointer class types";

/// The producer's policy for the USED bits already stored in the AST.
const USED_MARKING: &str = "declaration use marking";
const USED_MARKING_POLICY: &str = "2";

/// The producer's policy for the Satisfaction coverage stored in the AST.
const SATISFACTION_KEYS: &str = "written-reference satisfaction keys";
const SATISFACTION_KEY_POLICY: &str = "15";

/// The producer keys written defaults and preserves incomplete child delegations.
const DEFAULT_ARGUMENT_KEY_ORIGINS: &str = "default argument key origins";
const DEFAULT_ARGUMENT_KEY_ORIGINS_POLICY: &str = "4";

/// The producer keys settled dependent aliases and marks their unkeyed bindings.
const DEPENDENT_ALIAS_MARKS: &str = "dependent alias coverage marks";
const DEPENDENT_ALIAS_MARKS_POLICY: &str = "2";

/// Whether partial matching checks the substituted types of deduced NTTPs.
const PARTIAL_NTTP_TYPES: &str = "partial specialization parameter types";
const PARTIAL_NTTP_TYPES_POLICY: &str = "1";

/// The producer's classification of already-instantiated constrained friends.
const MEMBER_LIKE_FRIENDS: &str = "member-like constrained friends";
const MEMBER_LIKE_FRIEND_POLICY: &str = "2";

/// The producer validated objectless member function uses in decltype operands.
const DECLTYPE_MEMBER_VALIDATION: &str = "decltype member validation";
const DECLTYPE_MEMBER_POLICY: &str = "1";

/// The producer kept macro-expansion locations of defaulted declarator ends.
const DEFAULTED_MEMBER_LOCATIONS: &str = "defaulted member macro locations";
const DEFAULTED_MEMBER_LOCATIONS_POLICY: &str = "1";

/// The producer's policy for designated initializers in stored type profiles.
const DESIGNATED_INIT_PROFILES: &str = "designated initializer profiles";
const DESIGNATED_INIT_PROFILES_POLICY: &str = "1";

/// The producer keeps `T{y}` as a marked cast over a prvalue `y` of the
/// class (`ExprFlags::ELIDED_LIST`); an older one stored `y` alone.
const ELIDED_LIST_CASTS: &str = "elided list casts";
const ELIDED_LIST_CASTS_POLICY: &str = "1";

/// The producer cleared the temporary parameter-index flag after normalization.
const ATTRIBUTE_PARAMETER_INDICES: &str = "attribute parameter indices";
const ATTRIBUTE_PARAMETER_INDEX_POLICY: &str = "1";

/// The token of a macro invocation whose position the stored values of
/// source-location builtins have: its last one.
const SOURCE_LOCATION_POSITIONS: &str = "source-location positions";
const SOURCE_LOCATION_POSITIONS_POLICY: &str = "1";

/// The producer's classification of dependent type member lookup in written patterns.
const DEPENDENT_LOOKUP: &str = "written-reference dependent lookup";
const DEPENDENT_LOOKUP_POLICY: &str = "type member";

/// The producer's policy for lookup evidence from rejected substitutions.
const REJECTED_SUBSTITUTIONS: &str = "written-reference rejected substitutions";
const REJECTED_SUBSTITUTION_POLICY: &str = "2";

/// The producer's policy for names that have no entry in the
/// written-reference table: `1` (WP-5613) the miss counted in the keys of
/// the attempts that meet a name without a row. The names of
/// reflect-expressions have rows since WP-5560 (`FORMAT_VERSION` 401).
const WRITTEN_MISSES: &str = "written-reference misses";
const WRITTEN_MISSES_POLICY: &str = "1";

/// The producer's policy for evidence from failed substitution attempts:
/// `4` (WP-4981) links and `PLACE_INCOMPLETE` flags for keys of every kind,
/// including `PlaceIncomplete::ClassDefinition`, not only `Deduction` and
/// `PartialMatch` (the snapshot schema is unchanged); `5` (WP-5087) the
/// made-by links of template-keyed rows, a keyless run's template-keyed
/// rows marked `unkeyed`, and `PlaceIncomplete::ParentOmitted`.
const ATTEMPT_EVIDENCE: &str = "written-reference attempt evidence";
const ATTEMPT_EVIDENCE_POLICY: &str = "6";

/// The producer always recorded origins of instantiated member-template defaults.
const MEMBER_TEMPLATE_DEFAULT_ORIGINS: &str = "member template default origins";
const MEMBER_TEMPLATE_DEFAULT_ORIGINS_POLICY: &str = "1";

/// The producer kept partial specialization argument ranges in all modes.
const PARTIAL_ARGUMENT_RANGES: &str = "partial specialization argument ranges";
const PARTIAL_ARGUMENT_RANGES_POLICY: &str = "1";

/// The producer carried enclosing-class bindings on concrete member alias keys.
const MEMBER_ALIAS_KEYS: &str = "written-reference member alias keys";
const MEMBER_ALIAS_KEY_POLICY: &str = "4";

/// The producer located block-scope directives in their lexical namespace.
const BLOCK_DIRECTIVE_LOOKUP: &str = "block using-directive lookup";
const BLOCK_DIRECTIVE_LOOKUP_POLICY: &str = "1";

/// The producer compared the subobjects of a template's defaulted comparison
/// with the operators unqualified lookup finds at its `= default` (WP-5557).
const DEFAULTED_CMP_LOOKUP: &str = "defaulted comparison lookup";
const DEFAULTED_CMP_LOOKUP_POLICY: &str = "1";

/// The producer linked a friend, and a qualified definition, to the earlier
/// block-scope declaration of its entity (WP-5751).
const REDECLARATION_CHAINS: &str = "redeclaration chains";
const REDECLARATION_CHAIN_POLICY: &str = "1";

/// The producer's evaluator read the layout of an array, an atomic type or an
/// enumeration from the completed class or enumeration, and `alignof(T[])`
/// from the element (WP-5906). Stored constants and class layouts hold the
/// answers, in C as well. Policy 2: an array of an enumeration
/// aligned later keeps its size in `offsetof` (WP-6345).
const DERIVED_LAYOUTS: &str = "array and atomic type layouts";
const DERIVED_LAYOUTS_POLICY: &str = "2";

/// The producer derived the stored properties of a class (its definition
/// bits, layout and key function) without the member functions of other
/// classes that it befriends (WP-5993; the snapshot schema is unchanged).
const BEFRIENDED_MEMBERS: &str = "befriended member functions";
const BEFRIENDED_MEMBERS_POLICY: &str = "1";

/// The producer kept the qualifier of a destructor name (`x.N::B::~B()`) and
/// looked a member access's qualifier up in the object's class at the
/// instantiation (WP-5792). The layout is that of a producer that did not.
const MEMBER_QUALIFIER_LOOKUP: &str = "member qualifier lookup";
const MEMBER_QUALIFIER_LOOKUP_POLICY: &str = "1";

/// The producer bound the result object of a prvalue once where an operand
/// passes it on: `Y{Y{}}` destroys one object (WP-5995). The bodies, default
/// arguments and default member initializers of an older snapshot destroy it
/// twice; the snapshot schema is unchanged.
const RESULT_OBJECT_BINDING: &str = "temporary result object binding";
const RESULT_OBJECT_BINDING_POLICY: &str = "1";

/// Whether the producer recorded odr-use records (spec/ast.md §29.6.11):
/// their version, or "off". A consumer that records refuses a snapshot
/// without them; one that does not accepts either.
const ODR_USE_RECORDS: &str = "odr-use records";
const ODR_USE_RECORDS_VERSION: &str = "1";

/// The producer recorded written destructor type names and `dtor_written_type`
/// when written references are enabled (WP-4668).
const DESTRUCTOR_WRITTEN_TYPES: &str = "destructor written types";
const DESTRUCTOR_WRITTEN_TYPES_POLICY: &str = "1";

/// The producer keys non-type template parameter type substitutions (WP-4720).
const NTTP_TYPE_KEYS: &str = "written-reference nttp-type keys";
const NTTP_TYPE_KEYS_POLICY: &str = "1";

/// The producer retained all winning origins in qualified route sets (WP-5214).
const QUALIFIED_ROUTE_ORIGINS: &str = "written-reference qualified route origins";
const QUALIFIED_ROUTE_ORIGINS_POLICY: &str = "1";

/// The producer accounted for enum representation reads in stored keys (WP-5111).
const ENUM_FACT_EVIDENCE: &str = "written-reference enum fact evidence";
const ENUM_FACT_EVIDENCE_POLICY: &str = "2";

/// The producer marked dependent names in skipped template operands (WP-5244).
const FOLDED_OPERAND_COVERAGE: &str = "written-reference folded operand coverage";
const FOLDED_OPERAND_COVERAGE_POLICY: &str = "1";

/// The producer decided the initialization and destruction of static and
/// thread variables at their declarations (WP-5584).
const STATIC_INIT_VERDICTS: &str = "static initialization verdicts";
const STATIC_INIT_VERDICTS_POLICY: &str = "1";

/// The producer's policy for the uses in default arguments and default
/// member initializers: which definitions are pending or instantiated, which
/// uses are held back with an initializer, and which members defaulted in a
/// class template are constexpr (WP-5852).
const DEFAULT_INIT_USES: &str = "default initializer uses";
const DEFAULT_INIT_USES_POLICY: &str = "2";

/// The producer compared a key's spellings with template parameters by
/// identity, not by name, to set `order_dependent` (WP-5693).
const SPELLING_COMPARISON: &str = "written-reference spelling comparison";
const SPELLING_COMPARISON_POLICY: &str = "1";

/// The producer recorded each used variable template specialization that
/// must be instantiated, a definition without an initializer included, so a
/// consumer takes one without a record for a declaration (WP-5674).
const VARIABLE_TEMPLATE_DEFINITIONS: &str = "variable template definitions";
const VARIABLE_TEMPLATE_DEFINITIONS_POLICY: &str = "1";

/// The build of kiln that wrote the snapshot ([`other_build`]).
const KILN_BUILD: &str = "kiln build";

/// The text of [`KILN_BUILD`] for the build of identity `build`.
fn kiln_build(build: &str) -> String {
    format!("kiln {} {build}", bmi::KILN_VERSION)
}

/// Why a kiln of identity `build` does not use the snapshot whose identity
/// is `id`, when another build wrote it (spec/driver.md "Build identity"):
/// [`bmi::same_build`] decides, so a kiln without an identity uses none,
/// its own included.
fn other_build(id: &[(String, String)], build: Option<&str>) -> Option<String> {
    let theirs = component(id, KILN_BUILD).unwrap_or_default();
    let (version, writer) =
        theirs.strip_prefix("kiln ").and_then(|t| t.split_once(' ')).unwrap_or_default();
    if bmi::same_build(writer, build.unwrap_or_default()) && version == bmi::KILN_VERSION {
        return None;
    }
    let Some(build) = build else { return Some("this kiln has no build identity".to_owned()) };
    let ours = kiln_build(build);
    Some(format!("{KILN_BUILD} differs: '{theirs}' (producer) vs '{ours}' (here)"))
}

/// The producer charged the account of a key with a bare missing place
/// (WP-5838), and gave a completion that no type names a place, which it
/// neither charges nor leaves bare (`2`, WP-5819), and charged a key for a
/// class it completes and does not name (`3`, WP-6366).
const UNPLACED_CHARGES: &str = "written-reference unplaced key charges";
const UNPLACED_CHARGE_POLICY: &str = "3";

/// The producer ran with `-fkiln-omit-completion-places-for-testing`
/// (WP-5819), whose keys lack places. Only such a producer has the
/// component, and only a consumer with the option reads its snapshot.
const COMPLETION_PLACES: &str = "written-reference completion places";
const COMPLETION_PLACES_OMITTED: &str = "omitted for testing";

/// The last components of [`identity_and_list`]'s C++ part: what the
/// producer recorded for routes, facts, operands, spellings, member
/// qualifiers and the places of a key.
fn add_evidence_policies(args: &Args, add: &mut dyn FnMut(&str, String)) {
    add(QUALIFIED_ROUTE_ORIGINS, QUALIFIED_ROUTE_ORIGINS_POLICY.to_owned());
    add(ENUM_FACT_EVIDENCE, ENUM_FACT_EVIDENCE_POLICY.to_owned());
    add(FOLDED_OPERAND_COVERAGE, FOLDED_OPERAND_COVERAGE_POLICY.to_owned());
    add(SPELLING_COMPARISON, SPELLING_COMPARISON_POLICY.to_owned());
    add(UNPLACED_CHARGES, UNPLACED_CHARGE_POLICY.to_owned());
    add(VARIABLE_TEMPLATE_DEFINITIONS, VARIABLE_TEMPLATE_DEFINITIONS_POLICY.to_owned());
    add(MEMBER_QUALIFIER_LOOKUP, MEMBER_QUALIFIER_LOOKUP_POLICY.to_owned());
    if args.omit_completion_places {
        add(COMPLETION_PLACES, COMPLETION_PLACES_OMITTED.to_owned());
    }
}

/// [`identity`] and the search list it describes.
fn identity_and_list(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &kiln_diag::DiagOptions,
) -> (Vec<(String, String)>, kiln_pp::SearchList) {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, text: String| out.push((name.to_owned(), text));
    // WP-4050 and WP-4107 change stored numbers without changing the AST schema.
    // Two builds without a commit in their identity can share the same version.
    add(CLOSURE_NUMBERING, CLOSURE_NUMBERING_POLICY.to_owned());
    add(WRITTEN_TYPE_PATTERNS, WRITTEN_TYPE_PATTERNS_POLICY.to_owned());
    add(USED_MARKING, USED_MARKING_POLICY.to_owned());
    add(SATISFACTION_KEYS, SATISFACTION_KEY_POLICY.to_owned());
    add(PARTIAL_NTTP_TYPES, PARTIAL_NTTP_TYPES_POLICY.to_owned());
    if args.predef.clang_compat.major() >= 22 {
        add(MEMBER_LIKE_FRIENDS, MEMBER_LIKE_FRIEND_POLICY.to_owned());
    }
    add(DECLTYPE_MEMBER_VALIDATION, DECLTYPE_MEMBER_POLICY.to_owned());
    add(DEFAULTED_MEMBER_LOCATIONS, DEFAULTED_MEMBER_LOCATIONS_POLICY.to_owned());
    add(DESIGNATED_INIT_PROFILES, DESIGNATED_INIT_PROFILES_POLICY.to_owned());
    add(ELIDED_LIST_CASTS, ELIDED_LIST_CASTS_POLICY.to_owned());
    add(ATTRIBUTE_PARAMETER_INDICES, ATTRIBUTE_PARAMETER_INDEX_POLICY.to_owned());
    add(DERIVED_LAYOUTS, DERIVED_LAYOUTS_POLICY.to_owned());
    add(SOURCE_LOCATION_POSITIONS, SOURCE_LOCATION_POSITIONS_POLICY.to_owned());
    add(DEPENDENT_LOOKUP, DEPENDENT_LOOKUP_POLICY.to_owned());
    add(REJECTED_SUBSTITUTIONS, REJECTED_SUBSTITUTION_POLICY.to_owned());
    add(WRITTEN_MISSES, WRITTEN_MISSES_POLICY.to_owned());
    add(
        ODR_USE_RECORDS,
        if args.records_odr_uses() { ODR_USE_RECORDS_VERSION } else { "off" }.to_owned(),
    );
    add(KILN_BUILD, kiln_build(crate::version::build_field()));
    // The job's working directory (spec/driver.md "Working directory").
    add(WORKING_DIRECTORY, args.work_dir.current().unwrap_or_default().display().to_string());
    add("language", format!("{std:?}"));
    if std.cplusplus {
        add(ATTEMPT_EVIDENCE, ATTEMPT_EVIDENCE_POLICY.to_owned());
        add(MEMBER_TEMPLATE_DEFAULT_ORIGINS, MEMBER_TEMPLATE_DEFAULT_ORIGINS_POLICY.to_owned());
        add(DEFAULT_ARGUMENT_KEY_ORIGINS, DEFAULT_ARGUMENT_KEY_ORIGINS_POLICY.to_owned());
        add(PARTIAL_ARGUMENT_RANGES, PARTIAL_ARGUMENT_RANGES_POLICY.to_owned());
        add(MEMBER_ALIAS_KEYS, MEMBER_ALIAS_KEY_POLICY.to_owned());
        add(DEPENDENT_ALIAS_MARKS, DEPENDENT_ALIAS_MARKS_POLICY.to_owned());
        add(BLOCK_DIRECTIVE_LOOKUP, BLOCK_DIRECTIVE_LOOKUP_POLICY.to_owned());
        add(DEFAULTED_CMP_LOOKUP, DEFAULTED_CMP_LOOKUP_POLICY.to_owned());
        add(REDECLARATION_CHAINS, REDECLARATION_CHAIN_POLICY.to_owned());
        add(BEFRIENDED_MEMBERS, BEFRIENDED_MEMBERS_POLICY.to_owned());
        add(RESULT_OBJECT_BINDING, RESULT_OBJECT_BINDING_POLICY.to_owned());
        add(DESTRUCTOR_WRITTEN_TYPES, DESTRUCTOR_WRITTEN_TYPES_POLICY.to_owned());
        add(NTTP_TYPE_KEYS, NTTP_TYPE_KEYS_POLICY.to_owned());
        add_evidence_policies(args, &mut add);
        add(STATIC_INIT_VERDICTS, STATIC_INIT_VERDICTS_POLICY.to_owned());
        add(DEFAULT_INIT_USES, DEFAULT_INIT_USES_POLICY.to_owned());
    }
    let (features, _) = crate::features::resolve(args, &tc.target);
    add("target", format!("{}\n{features:?}", tc.target.triple));
    let rest = excluded(args);
    // The search list and the feature queries from the options as given
    // (`argv`, the directories).
    let full = probe_job(args, tc, std, diag_opts);
    let list = full.search_list();
    // The `--embed-dir` list is part of it (the `#embed` lookups are
    // repeated with it), so equal text is still the fast path.
    let mut search = list.identity_text();
    for d in &args.embed_dirs {
        let _ = writeln!(search, "--embed-dir={d}");
    }
    add(SEARCH_PATH, search);
    let macros: String = args
        .macros
        .iter()
        .map(|m| match m {
            kiln_pp::CmdMacro::Define(d) => format!("-D{d}\n"),
            kiln_pp::CmdMacro::Undef(u) => format!("-U{u}\n"),
        })
        .collect();
    add("-D/-U list", macros);
    // The predefines without the `-D`/`-U`s (the component above), the
    // `-include`s and the PCH's lines.
    let predefines = {
        let sm = SourceManager::new();
        let e = crate::make_engine(&sm, diag_opts, SharedWriter::new(std::io::sink()), None);
        probe_job(&rest, tc, std, diag_opts)
            .predefines(&e)
            .unwrap_or_else(|| "<unreadable>".to_owned())
    };
    add("predefined macros", predefines);
    let fq = full.clang_features().map(|f| format!("{:?} {:?}", f.flags(), f.compat()));
    add("feature queries", fq.unwrap_or_default());
    add("warning policy", diag_opts.policy_fingerprint());
    let mut maps = String::new();
    for (old, new) in &args.macro_prefix_map {
        let _ = writeln!(maps, "{old}={new}");
    }
    add("prefix maps", maps);
    let mut source_path_style = format!("{:?}", args.source_path_style);
    if args.source_path_style == kiln_source::SourcePathStyle::Gcc {
        // GCC source-location constants can differ even when the realized
        // search paths coincide. Keep this check independent of list order
        // so another unused directory can still pass lookup validation.
        let mut paths: Vec<_> = list
            .dirs()
            .iter()
            .enumerate()
            .filter_map(|(i, dir)| Some((i < list.angled_start(), dir.requested_path()?)))
            .collect();
        paths.sort_unstable();
        for (quoted, path) in paths {
            let group = if quoted { "quoted" } else { "angled" };
            let _ = write!(source_path_style, "\n{group}: {path:?}");
        }
    }
    add("source path style", source_path_style);
    let epoch = crate::time::reproducible_epoch(args.reproducible_time, &args.env);
    add("reproducible time", format!("{epoch:?}"));
    add("options", format!("{rest:#?}"));
    (out, list)
}

/// A job of `args` with no input, for what [`identity`] computes.
fn probe_job<'j>(
    args: &'j Args,
    tc: &'j crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &'j kiln_diag::DiagOptions,
) -> crate::pp_cmd::Job<'j> {
    crate::pp_cmd::Job {
        args,
        toolchain: tc,
        std,
        path: "-",
        stdin_text: None,
        diag_opts,
        stderr: SharedWriter::new(std::io::sink()),
        asm: false,
    }
}

/// The first difference of the producer's identity `old` and this
/// compile's `new`: the component and, for a component of more than one
/// line, the first differing line ("why was my PCH not used").
pub(crate) fn first_difference(
    old: &[(String, String)],
    new: &[(String, String)],
) -> Option<String> {
    let clip = |s: &str| -> String {
        if s.chars().count() > 160 {
            format!("{}...", s.chars().take(160).collect::<String>())
        } else {
            s.to_owned()
        }
    };
    for i in 0..old.len().max(new.len()) {
        let (Some((on, ot)), Some((nn, nt))) = (old.get(i), new.get(i)) else {
            return Some("the identity has another number of components".to_owned());
        };
        if on != nn {
            return Some(format!(
                "the identity's components differ: '{on}' (producer) vs '{nn}' (here)"
            ));
        }
        if ot == nt {
            continue;
        }
        // The plural names ("predefined macros", "options") end in `s`.
        let verb = if on.ends_with('s') { "differ" } else { "differs" };
        let (a, b): (Vec<&str>, Vec<&str>) = (ot.lines().collect(), nt.lines().collect());
        // A list (each line ending in a newline) says where it differs.
        let list = ot.ends_with('\n') || nt.ends_with('\n');
        if !list && a.len() <= 1 && b.len() <= 1 {
            return Some(format!(
                "{on} {verb}: '{}' (producer) vs '{}' (here)",
                clip(a.first().unwrap_or(&"")),
                clip(b.first().unwrap_or(&""))
            ));
        }
        let at = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        return Some(format!(
            "{on} {verb} at line {}: '{}' (producer) vs '{}' (here)",
            at + 1,
            clip(a.get(at).unwrap_or(&"<end>")),
            clip(b.get(at).unwrap_or(&"<end>"))
        ));
    }
    None
}

/// The section's head: the magic and format version, then, in a stream
/// of their own (so the roots' sharing table starts with the roots), the
/// schema hash and the identity.
fn head(id: &[(String, String)], lookups: &kiln_pp::LookupLog) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    let mut w = Writer::new();
    w.put(&SCHEMA_HASH);
    w.put(&id.to_vec());
    w.put(lookups);
    out.extend_from_slice(&w.into_bytes());
    out
}

/// Whether `KILN_SNAP_TIMING` asks for the timing lines.
pub(crate) fn timing() -> bool {
    std::env::var_os("KILN_SNAP_TIMING").is_some_and(|v| !v.is_empty() && v != "0")
}

/// What the producer's snapshot pass wrote at the end of the prefix: the
/// roots' stream and the prefix's header lookups (WP-1403).
#[derive(Debug)]
pub(crate) struct Roots {
    pub bytes: Vec<u8>,
    pub lookups: kiln_pp::LookupLog,
}

/// The producer's section: [`head`] with the producer's identity and
/// lookup log, and the roots (the stream `syntax_cmd` wrote at the end
/// of the prefix).
pub(crate) fn section(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &kiln_diag::DiagOptions,
    roots: &Roots,
) -> Vec<u8> {
    let mut out = head(&identity(args, tc, std, diag_opts), &roots.lookups);
    if timing() {
        eprintln!(
            "snapshot-timing: producer lookup log: {} lookups, {} directories, {} bytes",
            roots.lookups.lookups.len(),
            roots.lookups.dirs.len(),
            {
                let mut w = Writer::new();
                w.put(&roots.lookups);
                w.into_bytes().len()
            }
        );
    }
    out.extend_from_slice(&roots.bytes);
    out
}

/// `image` (the record's section block, if any) with the snapshot
/// section added.
pub(crate) fn add_section(image: Option<Vec<u8>>, snapshot: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut sections = match image {
        Some(b) => bmi::read_sections(&b).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    sections.push(bmi::Section { tag: bmi::SECTION_SNAPSHOT, bytes: snapshot });
    Ok(bmi::write_sections(&sections))
}

/// `-v`: a note about the snapshot of `pch` (producer or consumer).
/// `KILN_SNAP_TIMING` also prints it as `snapshot-timing: note: <what>`,
/// so the differential can tell why a consumer replayed without `-v`'s
/// banner (WP-1395, spec/harness.md "PCH differential").
pub(crate) fn note(args: &Args, stderr: &SharedWriter, pch: &str, what: &str) {
    if timing() {
        eprintln!("snapshot-timing: note: {what}");
    }
    if args.verbose {
        let mut err = stderr.clone();
        let _ = std::io::Write::write_fmt(
            &mut err,
            format_args!("note: precompiled header '{pch}': snapshot {what}\n"),
        );
    }
}

/// The section's header: the offset of its stream, or why it is not a
/// section this kiln reads (checked before anything is decoded).
fn check_header(bytes: &[u8]) -> Result<usize, String> {
    let Some(header) = bytes.get(..HEADER_LEN) else {
        return Err("its section is truncated (no header)".to_owned());
    };
    if header[..8] != MAGIC {
        return Err("its section is not a kiln snapshot (bad magic)".to_owned());
    }
    let mut v = [0u8; 4];
    v.copy_from_slice(&header[8..]);
    let v = u32::from_le_bytes(v);
    if v != FORMAT_VERSION {
        return Err(format!("its section has format version {v}, expected {FORMAT_VERSION}"));
    }
    Ok(HEADER_LEN)
}

/// Why the recorded file `f` is not the one the producer read, if it is
/// not: its size, then (with `mtime`) its modification time decides; a
/// file with another time is hashed and accepted when its text is the
/// same (clang's check, with the content check as the fallback rather
/// than an error).
fn file_changed(f: &pch::FileEntry, validate: PchValidate) -> Option<&'static str> {
    let Ok(meta) = std::fs::metadata(&f.abs) else { return Some("is gone") };
    if meta.len() != f.size {
        return Some("changed size");
    }
    if validate == PchValidate::Mtime && f.mtime != 0 && pch::mtime_ns(&meta) == f.mtime {
        return None;
    }
    match std::fs::read(&f.abs) {
        Ok(b) if b.len() as u64 == f.size && bmi::checksum(&b) == f.hash => None,
        Ok(_) => Some("changed"),
        Err(_) => Some("cannot be read"),
    }
}

/// After the diagnostics engine `engine` is restored from `pch`'s
/// snapshot (WP-1394, spec/pch.md "Consumer"): the header's own
/// diagnostics are not shown again, nor counted; `-v` says how many
/// there were, and `KILN_SNAP_TIMING` prints the count for the
/// differential (`scripts/pch-snapshot-diff/consumer-only.awk`).
pub(crate) fn prefix_reported(
    args: &Args,
    stderr: &SharedWriter,
    pch: &str,
    engine: &DiagEngine<'_>,
) {
    let n = engine.prefix_reported();
    if timing() {
        eprintln!("snapshot-timing: the header reported {n} diagnostic(s) when it was built");
    }
    if n > 0 {
        let what = format!(
            "restored; the {n} warning(s) and error(s) its header reported when it was built are not shown again"
        );
        note(args, stderr, pch, &what);
    }
}

/// After a restored compile (WP-1396, spec/pch.md "Consumer"): a file of the prefix (one of the first `restored`
/// buffers) whose text the compile read and that no longer holds the
/// text the snapshot was built from ends the compile with a fatal error.
/// An edit that keeps a file's size and modification time passes
/// `mtime` validation; the restored state was built from the old text,
/// so the compile cannot go on. The buffer is unavailable (no line or
/// column of it was printed). True when it reported one.
pub(crate) fn changed_files(
    sm: &SourceManager,
    restored: usize,
    pch: &str,
    engine: &DiagEngine<'_>,
) -> bool {
    if timing() {
        let (n, bytes) = sm.lazy_reads(restored);
        eprintln!("snapshot-timing: prefix files read after the restore: {n} ({bytes} bytes)");
    }
    let changed = sm
        .lazy_fallbacks()
        .into_iter()
        .find(|&(f, how)| f.index() < restored && how == kiln_source::LazyOutcome::Unavailable);
    let Some((f, _)) = changed else { return false };
    kiln_diag::Diag::new(kiln_diag::DiagId::drv_pch_file_modified, kiln_source::Span::INVALID)
        .arg(sm.file_name(f))
        .arg(pch)
        .arg("content changed")
        .emit(engine);
    true
}

/// Why a consumer does not use a PCH's snapshot (it replays the header).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    /// The `-v` note's reason.
    pub why: String,
    /// A configuration reason (another kiln build, an identity component,
    /// a lookup or a recorded file that changed): the compile warns
    /// (`-Wpch-snapshot-unused`, spec/pch.md). The other
    /// refusals are by design or a section that cannot be read: `-v` only.
    pub configuration: bool,
}

impl Refusal {
    /// A refusal noted under `-v` only.
    pub(crate) fn quiet(why: impl Into<String>) -> Refusal {
        Refusal { why: why.into(), configuration: false }
    }

    /// A configuration refusal (warned of).
    pub(crate) fn configuration(why: impl Into<String>) -> Refusal {
        Refusal { why: why.into(), configuration: true }
    }
}

/// `components` without those named in `skip`.
fn without<'c>(components: &'c [(String, String)], skip: &[&str]) -> Vec<&'c (String, String)> {
    components.iter().filter(|(n, _)| !skip.contains(&n.as_str())).collect()
}

/// C++ producer policies in diagnostic order, with their refusal messages.
const CXX_POLICIES: &[(&str, &str, &str)] = &[
    (ATTEMPT_EVIDENCE, ATTEMPT_EVIDENCE_POLICY, "written-reference attempt evidence differs"),
    (
        MEMBER_TEMPLATE_DEFAULT_ORIGINS,
        MEMBER_TEMPLATE_DEFAULT_ORIGINS_POLICY,
        "member template default origins differ",
    ),
    (
        PARTIAL_ARGUMENT_RANGES,
        PARTIAL_ARGUMENT_RANGES_POLICY,
        "partial specialization argument ranges differ",
    ),
    (
        DEFAULT_ARGUMENT_KEY_ORIGINS,
        DEFAULT_ARGUMENT_KEY_ORIGINS_POLICY,
        "default argument key origins differ",
    ),
    (MEMBER_ALIAS_KEYS, MEMBER_ALIAS_KEY_POLICY, "written-reference member alias keys differ"),
    (DEPENDENT_ALIAS_MARKS, DEPENDENT_ALIAS_MARKS_POLICY, "dependent alias coverage marks differ"),
    (BLOCK_DIRECTIVE_LOOKUP, BLOCK_DIRECTIVE_LOOKUP_POLICY, "block using-directive lookup differs"),
    (DEFAULTED_CMP_LOOKUP, DEFAULTED_CMP_LOOKUP_POLICY, "defaulted comparison lookup differs"),
    (REDECLARATION_CHAINS, REDECLARATION_CHAIN_POLICY, "redeclaration chains differ"),
    (BEFRIENDED_MEMBERS, BEFRIENDED_MEMBERS_POLICY, "befriended member functions differ"),
    (MEMBER_QUALIFIER_LOOKUP, MEMBER_QUALIFIER_LOOKUP_POLICY, "member qualifier lookup differs"),
    (
        RESULT_OBJECT_BINDING,
        RESULT_OBJECT_BINDING_POLICY,
        "temporary result object binding differs",
    ),
    (DESTRUCTOR_WRITTEN_TYPES, DESTRUCTOR_WRITTEN_TYPES_POLICY, "destructor written types differ"),
    (NTTP_TYPE_KEYS, NTTP_TYPE_KEYS_POLICY, "written-reference nttp-type keys differ"),
    (
        QUALIFIED_ROUTE_ORIGINS,
        QUALIFIED_ROUTE_ORIGINS_POLICY,
        "written-reference qualified route origins differ",
    ),
    (ENUM_FACT_EVIDENCE, ENUM_FACT_EVIDENCE_POLICY, "written-reference enum fact evidence differs"),
    (
        FOLDED_OPERAND_COVERAGE,
        FOLDED_OPERAND_COVERAGE_POLICY,
        "written-reference folded operand coverage differs",
    ),
    (STATIC_INIT_VERDICTS, STATIC_INIT_VERDICTS_POLICY, "static initialization verdicts differ"),
    (DEFAULT_INIT_USES, DEFAULT_INIT_USES_POLICY, "default initializer uses differ"),
    (
        SPELLING_COMPARISON,
        SPELLING_COMPARISON_POLICY,
        "written-reference spelling comparison differs",
    ),
    (UNPLACED_CHARGES, UNPLACED_CHARGE_POLICY, "written-reference unplaced key charges differ"),
    (
        VARIABLE_TEMPLATE_DEFINITIONS,
        VARIABLE_TEMPLATE_DEFINITIONS_POLICY,
        "variable template definitions differ",
    ),
];

/// The first C++-only producer policy that differs. A snapshot from
/// another language still diagnoses the language difference.
fn cxx_policy_difference(
    id: &[(String, String)],
    std: crate::toolchain::LangStd,
) -> Option<&'static str> {
    if std.cplusplus
        && component(id, "language").is_some_and(|producer| producer == format!("{std:?}"))
    {
        for &(name, policy, why) in CXX_POLICIES {
            if component(id, name) != Some(policy) {
                return Some(why);
            }
        }
    }
    None
}

/// The text of the component `name` of `components`.
fn component<'c>(components: &'c [(String, String)], name: &str) -> Option<&'c str> {
    components.iter().find(|(n, _)| n == name).map(|(_, t)| t.as_str())
}

/// The consumer's snapshot of `pch` (whose record is `rec`), or why
/// there is none usable (the compile then replays).
#[allow(clippy::too_many_arguments)]
pub(crate) fn find(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &kiln_diag::DiagOptions,
    pch: &str,
    rec: &pch::Record,
    includes: Vec<String>,
) -> Result<PchSnapshotUse, Refusal> {
    let started = Instant::now();
    let no_section = || Refusal::quiet("the PCH has no snapshot section");
    // The block's sections where they are in the record's image (no copy
    // of a section that may be tens of MB), or in the file when the
    // record left the image there (WP-1401).
    let (sections, img_len) = match (&rec.image, &rec.image_at) {
        (Some(img), _) => (bmi::section_ranges(img).map_err(|e| e.to_string()), img.len()),
        (None, Some(at)) => (at.sections(pch), at.len),
        (None, None) => return Err(no_section()),
    };
    let sections = sections.map_err(|e| Refusal::quiet(format!("{e} in its section block")))?;
    let Some((_, range)) = sections.into_iter().find(|s| s.0 == bmi::SECTION_SNAPSHOT) else {
        return Err(no_section());
    };
    // The section's start: all of it in memory, or from the file what the
    // header and the identity take (the whole section if they take more).
    let head;
    let section: &[u8] = match (&rec.image, &rec.image_at) {
        (Some(img), _) => &img[range.clone()],
        (None, Some(at)) => {
            head = at
                .read(pch, range.start, range.len().min(1 << 16))
                .map_err(|e| Refusal::quiet(e.to_string()))?;
            &head
        }
        (None, None) => return Err(no_section()),
    };
    let sections_done = started.elapsed();
    let head = match snapshot_head(args, tc, std, diag_opts, section, started, rec) {
        // A decoding error in a part of the section: read all of it.
        Err((_, true)) if section.len() < range.len() => {
            let whole = rec.image_at.as_ref().map_or_else(
                || Ok(Vec::new()),
                |at| {
                    at.read(pch, range.start, range.len())
                        .map_err(|e| Refusal::quiet(e.to_string()))
                },
            )?;
            snapshot_head(args, tc, std, diag_opts, &whole, started, rec).map_err(|e| e.0)?
        }
        r => r.map_err(|e| e.0)?,
    };
    let Head { start, hashed, lookups, list, same_cwd, same_list } = head;
    let checked = started.elapsed();
    // Every file the producer read must still be the one it read: the
    // restored source manager re-reads them lazily.
    if let Some((f, why)) =
        rec.files.iter().find_map(|f| file_changed(f, args.pch.validate).map(|w| (f, w)))
    {
        return Err(Refusal::configuration(format!("'{}' {why}", f.spelled)));
    }
    let validated = started.elapsed();
    // WP-1403: another search list (or working directory) gives the same
    // prefix when every lookup the prefix performed finds what it found.
    // WP-2620: with the same list, the lookups of absolute names are
    // still repeated (their misses are not the search list's).
    // WP-5196: skipped-group probes are also re-checked (`stat`-only) even
    // on the same list and in producer-searched directories, because unopened
    // skipped targets are not in `rec.files` and misses may now resolve.
    let known: std::collections::HashSet<&str> =
        rec.files.iter().map(|f| f.spelled.as_str()).collect();
    let mut fs = kiln_pp::RealFs::in_dir(args.work_dir.clone());
    let repeated = if same_list {
        lookups.check_same_list(&list, &args.embed_dirs, &mut fs, &|p| known.contains(p))
    } else {
        lookups.check(
            &list,
            &args.embed_dirs,
            &mut fs,
            &|p| known.contains(p),
            kiln_pp::Trust::ProducerMisses { same_cwd },
        )
    };
    if let Err(why) = repeated {
        return Err(Refusal::configuration(format!("{SEARCH_PATH}: {why}")));
    }
    if timing() {
        let looked = started.elapsed();
        eprintln!(
            "snapshot-timing: find sections {:.2} ms, schema hash {:.2} ms, identity {:.2} ms, file check {:.2} ms ({} files), lookups {} ({} lookups), section {} bytes",
            ms(sections_done),
            ms(hashed.saturating_sub(sections_done)),
            ms(checked.saturating_sub(hashed)),
            ms(validated.saturating_sub(checked)),
            rec.files.len(),
            if same_list && !lookups.has_skipped_probes() {
                "not repeated (the same search list)".to_owned()
            } else if same_list {
                format!("skipped probes repeated {:.2} ms", ms(looked.saturating_sub(validated)))
            } else {
                format!("repeated {:.2} ms", ms(looked.saturating_sub(validated)))
            },
            lookups.lookups.len(),
            range.len()
        );
    }
    let block_sum = match (&rec.image, &rec.image_at) {
        (Some(img), _) => img.get(img_len.saturating_sub(8)..).and_then(|t| t.try_into().ok()),
        (None, Some(at)) => Some(at.block_sum),
        (None, None) => None,
    };
    let roots = match file_roots(pch, img_len, block_sum, range.clone(), start) {
        Some(r) => r,
        None => SnapshotRoots::Memory {
            bytes: Arc::new(match (&rec.image, &rec.image_at) {
                (Some(img), _) => img[range.start + start..range.end].to_vec(),
                (None, Some(at)) => at
                    .read(pch, range.start + start, range.len() - start)
                    .map_err(|e| Refusal::quiet(e.to_string()))?,
                (None, None) => return Err(no_section()),
            }),
            start: 0,
        },
    };
    Ok(PchSnapshotUse { pch: pch.to_owned(), roots, includes })
}

/// What [`snapshot_head`] read and decided.
struct Head {
    /// Where the roots start in the section.
    start: usize,
    /// When the schema hash was read.
    hashed: Duration,
    /// The prefix's lookups (WP-1403).
    lookups: kiln_pp::LookupLog,
    /// This compile's search list.
    list: kiln_pp::SearchList,
    /// The working directory is the producer's.
    same_cwd: bool,
    /// The search list and the working directory are the producer's: the
    /// lookups need not be repeated.
    same_list: bool,
}

/// The snapshot section's header, schema hash, identity and lookup log,
/// checked against this build and command line (the search list is
/// compared by the lookups afterwards, WP-1403). An error says why, and
/// whether it is one of decoding (which a part of the section may give
/// where the whole would not).
fn snapshot_head(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    diag_opts: &kiln_diag::DiagOptions,
    section: &[u8],
    started: Instant,
    rec: &pch::Record,
) -> Result<Head, (Refusal, bool)> {
    let decode = |e: kiln_snap::SnapError| (Refusal::quiet(e.to_string()), true);
    let at = check_header(section).map_err(|why| {
        // Another format version is another kiln build; the rest cannot
        // be read.
        let configuration = why.contains("format version");
        (Refusal { why, configuration }, false)
    })?;
    let mut r = Reader::new(&section[at..]);
    let hash: u64 = r.get().map_err(decode)?;
    let hashed = started.elapsed();
    if hash != SCHEMA_HASH {
        return Err((Refusal::configuration("written by another build (schema hash)"), false));
    }
    let id: Vec<(String, String)> = r.get().map_err(decode)?;
    if component(&id, CLOSURE_NUMBERING) != Some(CLOSURE_NUMBERING_POLICY) {
        return Err((Refusal::configuration("Itanium closure numbering differs"), false));
    }
    if component(&id, WRITTEN_TYPE_PATTERNS) != Some(WRITTEN_TYPE_PATTERNS_POLICY) {
        return Err((Refusal::configuration("written type patterns differ"), false));
    }
    if component(&id, USED_MARKING) != Some(USED_MARKING_POLICY) {
        return Err((Refusal::configuration("declaration use marking differs"), false));
    }
    if component(&id, SATISFACTION_KEYS) != Some(SATISFACTION_KEY_POLICY) {
        return Err((Refusal::configuration("written-reference satisfaction keys differ"), false));
    }
    if component(&id, PARTIAL_NTTP_TYPES) != Some(PARTIAL_NTTP_TYPES_POLICY) {
        return Err((
            Refusal::configuration("partial specialization parameter types differ"),
            false,
        ));
    }
    if args.predef.clang_compat.major() >= 22
        && component(&id, MEMBER_LIKE_FRIENDS) != Some(MEMBER_LIKE_FRIEND_POLICY)
    {
        return Err((Refusal::configuration("member-like constrained friends differ"), false));
    }
    if component(&id, DECLTYPE_MEMBER_VALIDATION) != Some(DECLTYPE_MEMBER_POLICY) {
        return Err((Refusal::configuration("decltype member validation differs"), false));
    }
    if component(&id, DEFAULTED_MEMBER_LOCATIONS) != Some(DEFAULTED_MEMBER_LOCATIONS_POLICY) {
        return Err((Refusal::configuration("defaulted member macro locations differ"), false));
    }
    if component(&id, DESIGNATED_INIT_PROFILES) != Some(DESIGNATED_INIT_PROFILES_POLICY) {
        return Err((Refusal::configuration("designated initializer profiles differ"), false));
    }
    if component(&id, ELIDED_LIST_CASTS) != Some(ELIDED_LIST_CASTS_POLICY) {
        return Err((Refusal::configuration("elided list casts differ"), false));
    }
    if component(&id, ATTRIBUTE_PARAMETER_INDICES) != Some(ATTRIBUTE_PARAMETER_INDEX_POLICY) {
        return Err((Refusal::configuration("attribute parameter indices differ"), false));
    }
    if component(&id, DERIVED_LAYOUTS) != Some(DERIVED_LAYOUTS_POLICY) {
        return Err((Refusal::configuration("array and atomic type layouts differ"), false));
    }
    if component(&id, SOURCE_LOCATION_POSITIONS) != Some(SOURCE_LOCATION_POSITIONS_POLICY) {
        return Err((Refusal::configuration("source-location positions differ"), false));
    }
    if component(&id, DEPENDENT_LOOKUP) != Some(DEPENDENT_LOOKUP_POLICY) {
        return Err((Refusal::configuration("written-reference dependent lookup differs"), false));
    }
    if component(&id, REJECTED_SUBSTITUTIONS) != Some(REJECTED_SUBSTITUTION_POLICY) {
        return Err((
            Refusal::configuration("written-reference rejected substitutions differ"),
            false,
        ));
    }
    if component(&id, WRITTEN_MISSES) != Some(WRITTEN_MISSES_POLICY) {
        return Err((Refusal::configuration("written-reference misses differ"), false));
    }
    if let Some(why) = cxx_policy_difference(&id, std) {
        return Err((Refusal::configuration(why), false));
    }
    let omitted = component(&id, COMPLETION_PLACES);
    if omitted
        != (std.cplusplus && args.omit_completion_places).then_some(COMPLETION_PLACES_OMITTED)
    {
        return Err((Refusal::configuration("written-reference completion places differ"), false));
    }
    if args.records_odr_uses() && component(&id, ODR_USE_RECORDS) != Some(ODR_USE_RECORDS_VERSION) {
        return Err((Refusal::configuration("odr-use records differ"), false));
    }
    let lookups: kiln_pp::LookupLog = r.get().map_err(decode)?;
    // WP-1396: a damaged log is a section that cannot be read (`-v`
    // only, as a decoding error), not a configuration refusal.
    lookups.validate().map_err(|why| (Refusal::quiet(why), false))?;
    let (mine, list) = identity_and_list(args, tc, std, diag_opts);
    // WP-1403: the search list is compared by the prefix's lookups, and
    // the working directory only when the prefix names a file relatively
    // (spec/pch.md "Lookup-tolerant search path").
    let anywhere = lookups.absolute() && rec.files.iter().all(|f| f.spelled.starts_with('/'));
    // The odr-use records were compared above, one way only, and the
    // build here.
    if let Some(why) = other_build(&id, crate::version::build_id()) {
        return Err((Refusal::configuration(why), false));
    }
    let skip: &[&str] = if anywhere {
        &[SEARCH_PATH, KILN_BUILD, WORKING_DIRECTORY, ODR_USE_RECORDS]
    } else {
        &[SEARCH_PATH, KILN_BUILD, ODR_USE_RECORDS]
    };
    let (theirs, ours) = (without(&id, skip), without(&mine, skip));
    let owned = |v: Vec<&(String, String)>| v.into_iter().cloned().collect::<Vec<_>>();
    if let Some(why) = first_difference(&owned(theirs), &owned(ours)) {
        return Err((Refusal::configuration(why), false));
    }
    let same_cwd = component(&id, WORKING_DIRECTORY) == component(&mine, WORKING_DIRECTORY);
    let same_list = component(&id, SEARCH_PATH) == component(&mine, SEARCH_PATH) && same_cwd;
    Ok(Head { start: at + r.offset(), hashed, lookups, list, same_cwd, same_list })
}

/// The roots of the snapshot section at `section` in the block of
/// `img_len` bytes whose checksum is `sum` (its last section, ending the
/// PCH file `pch`) from `start`, as a range of the file, or `None` when
/// the file is not laid out so (the roots are then kept in memory).
fn file_roots(
    pch: &str,
    img_len: usize,
    sum: Option<[u8; 8]>,
    section: std::ops::Range<usize>,
    start: usize,
) -> Option<SnapshotRoots> {
    // The block ends with the snapshot section (the highest tag) and the
    // block's 8-byte checksum.
    let end = img_len.checked_sub(8)?;
    if section.end != end {
        return None;
    }
    let at = section.start;
    let meta = std::fs::metadata(pch).ok()?;
    let size = meta.len();
    let img_at = size.checked_sub(img_len as u64)?;
    let sum = sum?;
    Some(SnapshotRoots::File {
        path: std::path::PathBuf::from(pch),
        block: img_at,
        sum: u64::from_le_bytes(sum),
        offset: img_at + (at + start) as u64,
        len: (section.len() - start) as u64,
        size,
        modified: meta.modified().ok(),
    })
}

/// The process's peak RSS (`VmHWM` of `/proc/self/status`), where the
/// system has one, for `KILN_SNAP_TIMING`.
fn peak_rss() -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    Some(line["VmHWM:".len()..].trim().to_owned())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The per-root load timer of a restore (`KILN_SNAP_TIMING`).
#[derive(Debug)]
pub(crate) struct Timer {
    last: Instant,
    started: Instant,
    parts: Vec<(&'static str, Duration)>,
}

impl Timer {
    pub(crate) fn new() -> Timer {
        let now = Instant::now();
        let _ = kiln_ast::types::take_rebuild_time();
        if timing() {
            kiln_ast::ast::set_field_timing(true);
            let _ = kiln_ast::ast::take_field_times();
        }
        Timer { last: now, started: now, parts: Vec::new() }
    }

    /// Ends the part `name` (the time since the previous mark).
    pub(crate) fn mark(&mut self, name: &'static str) {
        let now = Instant::now();
        self.parts.push((name, now - self.last));
        self.last = now;
    }

    /// Prints the split, with the hash-consing rebuild inside the AST.
    pub(crate) fn report(&self) {
        if !timing() {
            return;
        }
        let rebuild = kiln_ast::types::take_rebuild_time();
        let mut line = String::from("snapshot-timing: restore");
        for (n, d) in &self.parts {
            let _ = write!(line, " {n} {:.2} ms,", ms(*d));
        }
        let _ = write!(
            line,
            " (intern-table rebuild inside ast {:.2} ms) total {:.2} ms",
            ms(rebuild),
            ms(self.last.saturating_duration_since(self.started))
        );
        if let Some(hwm) = peak_rss() {
            let _ = write!(line, ", peak RSS so far {hwm}");
        }
        eprintln!("{line}");
        kiln_ast::ast::set_field_timing(false);
        let mut fields = kiln_ast::ast::take_field_times();
        fields.sort_by_key(|f| std::cmp::Reverse(f.1));
        let mut line = String::from("snapshot-timing: fields");
        for (n, d, bytes) in fields.iter().filter(|f| f.1 >= Duration::from_micros(100)) {
            let _ = write!(
                line,
                " {} {:.2} ms ({}.{} MB),",
                n.trim_start_matches("Ast."),
                ms(*d),
                bytes / 1_000_000,
                bytes / 100_000 % 10
            );
        }
        eprintln!("{}", line.trim_end_matches(','));
    }
}

/// A consumer job's restore in progress: the roots' reader, positioned
/// after the source manager, interner and diagnostics engine, and what
/// the job still needs.
#[derive(Debug)]
pub(crate) struct Restore<'r> {
    pub reader: Reader<'r>,
    /// The `-include`s after the PCH.
    pub includes: &'r [String],
    /// Files in the restored source manager before the consumer loads any.
    prefix_files: u32,
    /// The PCH (for the notes of the restore).
    pch: &'r str,
    /// Why the restore failed (the job then replays), set by the job.
    pub failed: Option<String>,
    pub timer: Timer,
    /// A streamed section block's checksum (compared once every root is
    /// decoded).
    verify: Option<BlockCheck>,
}

/// Opens a snapshot: the source manager and the interner, restored
/// first (before anything interns or loads a file), and the reader
/// positioned at the diagnostics engine.
pub(crate) fn open(
    s: &PchSnapshotUse,
) -> Result<(SourceManager, Arc<Interner>, Restore<'_>), String> {
    let mut timer = Timer::new();
    let (mut reader, verify) = match &s.roots {
        SnapshotRoots::Memory { bytes, start } => (Reader::new(&bytes[*start..]), None),
        SnapshotRoots::File { path, block, sum, offset, len, size, modified } => {
            let (r, check) = stream_roots(path, *block, *sum, *offset, *len, *size, *modified)?;
            (r, Some(check))
        }
    };
    let sm: SourceManager = reader.get().map_err(|e| e.to_string())?;
    let prefix_files = u32::try_from(sm.file_count()).unwrap_or(u32::MAX);
    timer.mark("SourceManager");
    let interner: Arc<Interner> = reader.get().map_err(|e| e.to_string())?;
    timer.mark("Interner");
    Ok((
        sm,
        interner,
        Restore {
            reader,
            includes: &s.includes,
            prefix_files,
            pch: &s.pch,
            failed: None,
            timer,
            verify,
        },
    ))
}

/// A streamed section block's checksum as it is read, and the checksum
/// the block must have.
#[derive(Debug)]
struct BlockCheck {
    sum: Rc<RefCell<bmi::BlockChecksum>>,
    want: u64,
}

impl BlockCheck {
    /// Whether the bytes read so far are the checked block.
    fn matches(&self) -> bool {
        self.sum.borrow().finish() == self.want
    }
}

/// A reader of the `len` bytes of roots at `offset` in `path` (the file
/// still `size` bytes long and last modified at `modified`), which end the
/// section block at `block` whose checksum is `want`. The whole block
/// goes through the checksum: what comes before the roots (the other
/// sections and the snapshot's head) is read past here, the roots as they
/// are decoded. The caller compares the [`BlockCheck`] once every byte is
/// read, before anything restored is used (`restore_front`).
#[allow(clippy::too_many_arguments)]
fn stream_roots(
    path: &std::path::Path,
    block: u64,
    want: u64,
    offset: u64,
    len: u64,
    size: u64,
    modified: Option<std::time::SystemTime>,
) -> Result<(Reader<'static>, BlockCheck), String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if meta.len() != size || meta.modified().ok() != modified {
        return Err("the PCH file changed".to_owned());
    }
    std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(block)).map_err(|e| e.to_string())?;
    let n = usize::try_from(len).map_err(|_| "the snapshot is too large".to_owned())?;
    let skip = offset.checked_sub(block).ok_or("the snapshot is outside its block")?;
    let sum = Rc::new(RefCell::new(bmi::BlockChecksum::new()));
    let mut src = Checked { inner: std::io::Read::take(f, skip + len), sum: Rc::clone(&sum) };
    let skipped = std::io::copy(&mut std::io::Read::take(&mut src, skip), &mut std::io::sink())
        .map_err(|e| e.to_string())?;
    if skipped != skip {
        return Err("the PCH file changed".to_owned());
    }
    // Offsets in errors count from the roots, as a memory reader's.
    Ok((Reader::streaming(src, n, 0), BlockCheck { sum, want }))
}

/// A source that adds every byte read to a [`bmi::BlockChecksum`].
struct Checked<R> {
    inner: R,
    sum: Rc<RefCell<bmi::BlockChecksum>>,
}

impl<R: std::io::Read> std::io::Read for Checked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.sum.borrow_mut().update(&buf[..n]);
        Ok(n)
    }
}

/// The consumer's own `<built-in>` buffer reduced to its `-include`s
/// after the PCH (as [`kiln_pp::build_predefines`] writes them).
pub(crate) fn includes_buffer(includes: &[String]) -> String {
    let mut out = String::from("# 1 \"<built-in>\" 3\n# 1 \"<command line>\" 1\n");
    for f in includes {
        out.push_str("#include \"");
        for c in f.chars() {
            if matches!(c, '\\' | '"') {
                out.push('\\');
            }
            out.push(c);
        }
        out.push_str("\"\n");
    }
    out.push_str("# 1 \"<built-in>\" 2\n");
    out
}

impl crate::pp_cmd::Job<'_> {
    /// The front end of a consumer job rebuilt from a snapshot, in the
    /// restore order (spec/snap.md "Whole-compiler restore order"): the
    /// preprocessor configured from the consumer's command line, the
    /// snapshot applied, the main file entered (and the `-include`s after
    /// the PCH), then a fresh `Sema` with the AST, the Oven and its own
    /// fields restored. The source manager, interner and diagnostics
    /// engine are already restored. `None` with `restore.failed` set when
    /// the snapshot cannot be applied (nothing is reported then), or
    /// after reporting an error of the consumer's own inputs.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    pub(crate) fn restore_front<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Arc<Interner>,
        inputs: crate::pp_cmd::PpInputs,
        restore: &mut Restore<'_>,
        target: &kiln_sema::target::Target,
        parse_options: impl FnOnce() -> kiln_parse::ParseOptions,
    ) -> Option<(
        Sema<'d, 'a>,
        Preprocessor<'a, 'd>,
        Option<crate::pp_cmd::SharedDeps>,
        kiln_parse::ParseOptions,
    )> {
        let Some((mut pp, deps, main)) =
            self.configure_preprocessor(sm, engine, interner, inputs, true)
        else {
            restore.failed = Some("the preprocessor could not be configured".to_owned());
            return None;
        };
        let crate::pp_cmd::MainInput::File(main) = main else {
            restore.failed = Some("the main input is a module file".to_owned());
            return None;
        };
        if let Err(e) = pp.snap_restore(&mut restore.reader) {
            restore.failed = Some(format!("Preprocessor: {e}"));
            return None;
        }
        restore.timer.mark("Preprocessor");
        let popts = parse_options();
        let mut sema = kiln_parse::new_sema(
            Arc::clone(interner),
            engine,
            target.clone(),
            &popts,
            self.args.constexpr.limits(),
        );
        let timer = &mut restore.timer;
        let restored = sema.snap_restore_split(&mut restore.reader, &mut |part| {
            timer.mark(match part {
                "ast" => "Ast",
                "oven" => "Oven",
                _ => "Sema",
            });
        });
        if let Err(e) = restored {
            restore.failed = Some(format!("Sema: {e}"));
            return None;
        }
        // The preprocessing record, after every root (spec/pp.md
        // "Preprocessing record", stage 4): read before the main file is
        // entered, which goes on recording into it.
        let carry = match pp.snap_restore_record(&mut restore.reader) {
            Ok(c) => c,
            Err(e) => {
                restore.failed = Some(format!("PpRecord: {e}"));
                return None;
            }
        };
        restore.timer.mark("PpRecord");
        let entered = pp.enter_next_main_file(main).and_then(|()| {
            if restore.includes.is_empty() {
                Ok(())
            } else {
                pp.enter_builtin_includes(includes_buffer(restore.includes))
            }
        });
        if let Err(e) = entered {
            restore.failed = Some(format!("Preprocessor: {e}"));
            return None;
        }
        sema.ast.written_refs.set_prefix_files(restore.prefix_files);
        if self.args.fn_names || crate::env::fn_names_verify(&self.args.env) {
            sema.ast.fn_names.set_unrecorded_prefix();
        }
        if restore.reader.remaining() != 0 {
            restore.failed = Some(format!("{} trailing bytes", restore.reader.remaining()));
            return None;
        }
        // Every byte of a streamed block has been read: it must be the
        // block whose checksum was checked (spec/snap.md "Streaming
        // reads"), or nothing restored is used.
        if restore.verify.as_ref().is_some_and(|c| !c.matches()) {
            restore.failed = Some("the section block read does not match its checksum".to_owned());
            return None;
        }
        match carry {
            kiln_pp::RecordCarry::NotCarried => {
                let what = "restored without its preprocessing record (the header was built \
                            without -fkiln-pp-record): the record of this compile is incomplete";
                note(self.args, &self.stderr, restore.pch, what);
            }
            kiln_pp::RecordCarry::NarrowerScope => {
                let what = "restored without a full preprocessing record (the header was built \
                            with -fkiln-pp-record=structure): the record of this compile is \
                            incomplete";
                note(self.args, &self.stderr, restore.pch, what);
            }
            kiln_pp::RecordCarry::Restored | kiln_pp::RecordCarry::Off => {}
        }
        Some((sema, pp, deps, popts))
    }
}

/// What the producer's snapshot pass made (WP-1393): the section, or why
/// there is none, and, when the pass stood in for the header pass, the
/// header pass's result (spec/snap.md "The producer's single pass").
#[derive(Debug)]
pub(crate) struct Produced {
    pub section: Result<Vec<u8>, String>,
    pub result: Option<crate::pp_cmd::JobResult>,
}

/// What a single pass gives the producer: the header pass's result, or
/// why the header pass is still needed (`KILN_SNAP_TIMING`).
pub(crate) type StandIn = Result<crate::pp_cmd::JobResult, String>;

/// A single pass's gate (WP-1393): the header, and the producer's
/// diagnostics output, counted instead of shown.
#[derive(Debug)]
pub(crate) struct Single<'h> {
    header: &'h str,
    written: Arc<std::sync::atomic::AtomicUsize>,
}

impl Single<'_> {
    /// Nothing was written to the pass's diagnostics output.
    pub(crate) fn quiet(&self) -> bool {
        self.written.load(std::sync::atomic::Ordering::Relaxed) == 0
    }

    /// The bytes written to the pass's diagnostics output.
    pub(crate) fn written(&self) -> usize {
        self.written.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// A writer that counts the bytes written to it.
struct Counted(Arc<std::sync::atomic::AtomicUsize>);

impl std::io::Write for Counted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.fetch_add(buf.len(), std::sync::atomic::Ordering::Relaxed);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Why the producer may not try a single pass (WP-1393), or `None` when
/// it may: `KILN_PCH_SNAPSHOT_PASSES=2` is set, or the producer's command
/// line asks for something the header pass writes besides its
/// diagnostics and dependencies (`-v`, `-verify`, a time trace, a
/// report, a dump or a module file, `-MG`), or the
/// header is C (`std.c`): C's main-file-only diagnostics (an internal
/// declaration used in an extern inline function is quiet in a main file,
/// `kiln_sema` `c_decl.rs`) are not among those [`stands_in`] rules out,
/// so a C header takes two passes.
pub(crate) fn single_pass_blocker(
    args: &Args,
    std: crate::toolchain::LangStd,
) -> Option<&'static str> {
    let blockers = [
        (std.c.is_some(), "a C header"),
        (
            args.env.var_os("KILN_PCH_SNAPSHOT_PASSES").is_some_and(|v| v == "2"),
            "KILN_PCH_SNAPSHOT_PASSES=2",
        ),
        // The continuation starts a new ledger of attempts, so only the
        // header pass checks the header's own (WP-6033).
        (crate::env::verify_written_refs(&args.env), "KILN_VERIFY_WRITTEN_REFS=1"),
        (args.verbose, "-v"),
        (args.verify.is_some(), "-verify"),
        (crate::time_trace::settings(args).ok().flatten().is_some(), "a time trace"),
        (args.memory_report, "-fkiln-memory-report"),
        (args.bmi_image_census || args.bmi_image_census_all, "-fkiln-bmi-image-census"),
        (args.constexpr.report.is_some(), "-fconstexpr-report"),
        (args.constexpr.profiling(), "constexpr profiling"),
        (args.deps.missing_generated, "-MG"),
    ];
    blockers.iter().find(|b| b.0).map(|b| b.1).or_else(|| dump_option(args))
}

/// The first option of `args` whose text a `-fsyntax-only` job writes to
/// the output.
pub(crate) fn dump_option(args: &Args) -> Option<&'static str> {
    let dumps = [
        (args.dump_ast.is_some(), "-fdump-ast"),
        (args.dump_record_layouts, "-fdump-record-layouts"),
        (args.dump_vtable_layouts, "-fdump-vtable-layouts"),
        (args.dump_cfg, "-fkiln-dump-cfg"),
        (args.dump_used_but_undefined, "-fkiln-dump-used-but-undefined"),
        (args.dump_written_refs, "-fkiln-dump-written-refs"),
        (args.dump_written_ref_census, "-fkiln-dump-written-ref-census"),
        (args.dump_deduction_inputs, "-fkiln-dump-deduction-inputs"),
        (args.dump_selection_coverage, "-fkiln-dump-selection-coverage"),
        (args.dump_decl_extents, "-fkiln-dump-decl-extents"),
        (args.dump_fn_names, "-fkiln-dump-fn-names"),
        (args.dump_odr_uses, "-fkiln-dump-odr-uses"),
        (args.dump_expr_extents, "-fkiln-dump-expr-extents"),
        (args.dump_stmt_extents, "-fkiln-dump-stmt-extents"),
        (args.dump_friend_forms, "-fkiln-dump-friend-forms"),
        (args.dump_friend_bindings, "-fkiln-dump-friend-bindings"),
        (args.dump_pp_record, "-fkiln-dump-pp-record"),
        (args.cfg_stats, "-fkiln-cfg-stats"),
    ];
    dumps.iter().find(|d| d.0).map(|d| d.1)
}

/// The header pass's result, from a single pass that ended without an
/// error or any output (WP-1393), or `None` when the header pass could
/// still differ from it. The two passes read the same files in the same
/// order and differ only in the header's place: the main file of one, the
/// last `-include` of an empty main file in the other. So they report the
/// same diagnostics except those only a main file gets (spec/snap.md
/// "The producer's single pass"), which are ruled out here:
///
/// - `#include_next`, `#pragma system_header` and module or import lines
///   in the header (warned of, or different, in a main file), and
///   `#pragma ... diagnostic` in it (which could turn on the next item
///   for the header alone);
/// - unused internal declarations of the main file (`-Wunused-variable`
///   and its kin, clang `isMainFileLoc`): the warnings are off, or the
///   header holds directives and comments only;
/// - `__INCLUDE_LEVEL__` and `__BASE_FILE__` in any file read (they
///   expand differently);
/// - a header found as a system header, or not listed under its own
///   name.
///
/// The dependency list is then the header pass's: the header moved to the
/// front, where the main file is listed (`<stdin>` is never listed).
pub(crate) fn stands_in(
    single: &Single<'_>,
    sm: &SourceManager,
    engine: &DiagEngine<'_>,
    deps: Option<crate::pp_cmd::SharedDeps>,
) -> Result<crate::pp_cmd::JobResult, String> {
    let deps = deps.ok_or("the pass has no dependency list")?;
    let header = std::path::Path::new(single.header);
    let Some(file) = sm.loaded_file(header) else {
        return Err(format!("the header '{}' is not a loaded file", single.header));
    };
    let text = sm.text(file);
    if let Some(line) = header_main_differs(text) {
        return Err(format!(
            "line {line} of the header is read differently in a main file (include_next, system_header, diagnostic pragma, module line, __INCLUDE_LEVEL__ or __BASE_FILE__)"
        ));
    }
    let unused = [
        kiln_diag::DiagId::sema_unused_variable,
        kiln_diag::DiagId::sema_unused_const_variable,
        kiln_diag::DiagId::sema_unneeded_internal_decl,
        kiln_diag::DiagId::sema_unused_variable_template,
    ];
    if unused.iter().any(|&id| engine.is_enabled(id)) && !directives_only(text) {
        return Err(
            "an unused-declaration warning is on and the header declares something".to_owned()
        );
    }
    {
        let list = deps.borrow();
        for name in list.files() {
            let Some(f) = sm.loaded_file(std::path::Path::new(name)) else {
                return Err(format!("dependency '{name}' is not a loaded file"));
            };
            let t = sm.text(f);
            if t.contains("__INCLUDE_LEVEL__") || t.contains("__BASE_FILE__") {
                return Err(format!("dependency '{name}' uses __INCLUDE_LEVEL__ or __BASE_FILE__"));
            }
        }
    }
    if !deps.borrow_mut().move_to_front(single.header) {
        return Err(format!(
            "the header '{}' is not listed under its own name in the dependencies",
            single.header
        ));
    }
    Ok(crate::pp_cmd::JobResult { dep_list: Some(deps), ..Default::default() })
}

/// The first line (1-based) of the header's text that a main file treats
/// differently from an included file (see [`stands_in`]). The directive
/// and module-line rules skip comments (a line of a block comment that
/// starts with `import` is not a module line), unless the text has a raw
/// string literal, whose contents the scan cannot tell from code; the
/// `__INCLUDE_LEVEL__` / `__BASE_FILE__` rule counts any occurrence.
fn header_main_differs(text: &str) -> Option<usize> {
    let skip_comments = !text.contains("R\"");
    let mut in_comment = false;
    for (i, raw) in text.lines().enumerate() {
        let code = if skip_comments { code_of(raw, &mut in_comment) } else { raw.to_owned() };
        let l = code.trim_start();
        let directive = l.starts_with('#')
            && ["include_next", "system_header", "diagnostic"].iter().any(|w| l.contains(w));
        let module = ["module", "import", "export"].iter().any(|w| l.starts_with(w));
        if directive || module || raw.contains("__INCLUDE_LEVEL__") || raw.contains("__BASE_FILE__")
        {
            return Some(i + 1);
        }
    }
    None
}

/// The line `line` with its comments replaced by a space (`in_comment`:
/// inside a block comment at its start; updated for the next line).
/// String and character literals are kept whole, so a `/*` in one does
/// not start a comment.
fn code_of(line: &str, in_comment: &mut bool) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    let mut quote: Option<u8> = None;
    let mut from = 0;
    while at < bytes.len() {
        if *in_comment {
            if bytes[at] == b'*' && bytes.get(at + 1) == Some(&b'/') {
                *in_comment = false;
                out.push(' ');
                at += 2;
                from = at;
            } else {
                at += 1;
            }
            continue;
        }
        match (quote, bytes[at]) {
            (Some(_), b'\\') => at += 2,
            (Some(q), c) if c == q => {
                quote = None;
                at += 1;
            }
            (None, c @ (b'"' | b'\'')) => {
                quote = Some(c);
                at += 1;
            }
            (None, b'/') if bytes.get(at + 1) == Some(&b'*') => {
                out.push_str(&line[from..at]);
                *in_comment = true;
                at += 2;
            }
            (None, b'/') if bytes.get(at + 1) == Some(&b'/') => {
                out.push_str(&line[from..at]);
                return out;
            }
            // Inside a literal, or code.
            _ => at += 1,
        }
    }
    if !*in_comment {
        out.push_str(&line[from.min(line.len())..]);
    }
    out
}

/// Whether `text` holds only preprocessing directives, comments and
/// blank lines (so it declares nothing itself). Conservative.
fn directives_only(text: &str) -> bool {
    let mut in_comment = false;
    let mut continued = false;
    for l in text.lines() {
        let mut l = l.trim();
        if continued {
            continued = l.ends_with('\\');
            continue;
        }
        if in_comment {
            let Some(end) = l.find("*/") else { continue };
            l = l[end + 2..].trim();
            in_comment = false;
        }
        if l.is_empty() || l.starts_with("//") {
            continue;
        }
        if l.starts_with('#') {
            continued = l.ends_with('\\');
            if l.contains("/*") && !l.contains("*/") {
                in_comment = true;
            }
            continue;
        }
        if let Some(rest) = l.strip_prefix("/*") {
            match rest.find("*/") {
                Some(end) if rest[end + 2..].trim().is_empty() => continue,
                Some(_) => return false,
                None => {
                    in_comment = true;
                    continue;
                }
            }
        }
        return false;
    }
    true
}

/// The producer's section for `header` (WP-1383): a pass
/// over an empty main file with the producer's `-include`s, then the
/// header, parsed to the end of the last one (`kiln_parse::parse_prefix`)
/// and written root by root. Its diagnostics are not shown: the header
/// pass shows them.
///
/// With `single` (WP-1393, [`single_pass_blocker`]), the pass runs
/// before the header pass and goes on to the end of the translation
/// unit; when [`stands_in`] holds, [`Produced::result`] is the header
/// pass's result and the producer skips that pass.
pub(crate) fn produce(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    header: &str,
    diag_opts: &kiln_diag::DiagOptions,
    single: bool,
) -> Produced {
    let mut a = args.clone();
    a.action = crate::args::Action::SyntaxOnly;
    a.includes.push(header.to_owned());
    a.deps.only = None;
    a.deps.side = single.then_some(crate::args::DepHeaders::All);
    a.deps.cdb_fragment = None;
    a.output = None;
    a.verbose = false;
    a.pch.header_main = false;
    a.pch.producing = false;
    a.pch.record_lookups = true;
    // The record is carried when the header was built recording
    // (spec/pp.md "Preprocessing record", stage 4); its dump is the
    // header pass's output, not the snapshot pass's.
    a.pp_record = a.pp_record || a.dump_pp_record;
    a.dump_pp_record = false;
    // The consumer does not carry the header pass's divergence.
    a.pp_shadow_volatile.clear();
    a.pp_shadow_havoc = None;
    a.pp_shadow_params = false;
    let written = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let gate = Single { header, written: Arc::clone(&written) };
    let stderr = if single {
        SharedWriter::new(Counted(written))
    } else {
        SharedWriter::new(std::io::sink())
    };
    let job = crate::pp_cmd::Job {
        args: &a,
        toolchain: tc,
        std,
        path: "-",
        stdin_text: Some(String::new()),
        diag_opts,
        stderr,
        asm: false,
    };
    let (roots, result) = crate::syntax_cmd::SyntaxJob(job).snapshot(single.then_some(&gate));
    if single && timing() {
        match &result {
            Ok(_) => {
                eprintln!("snapshot-timing: producer single pass: stands in for the header pass");
            }
            Err(why) => {
                eprintln!("snapshot-timing: producer single pass: header pass needed ({why})");
            }
        }
    }
    let result = result.ok();
    Produced { section: roots.map(|r| section(args, tc, std, diag_opts, &r)), result }
}

/// A standard error that keeps what is written (`=check`'s runs).
#[derive(Clone, Default)]
pub(super) struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Capture {
    pub(super) fn text(&self) -> String {
        let b = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&b).into_owned()
    }
}

/// `-fkiln-pch-snapshot=check` (spec/pch.md): the replay
/// arguments of a compile whose snapshot was found, which the job runs
/// with after [`check_difference`]; `None` for any other compile.
pub(crate) fn check_replay(args: &Args) -> Option<Args> {
    if args.pch.snapshot != crate::args::PchSnapshot::Check || args.pch.snapshot_use.is_none() {
        return None;
    }
    let mut a = args.clone();
    a.pch.snapshot_use = None;
    Some(a)
}

/// `=check`: the input compiled to its `-fdump-ast=locs` twice, once
/// with the snapshot restored and once replaying the header, and the
/// first difference: a snapshot that cannot be restored, then the
/// diagnostics (replay's may first repeat the header's own warnings,
/// which a restored compile does not show, as clang's PCH does not),
/// then the dump.
pub(crate) fn check_difference(
    args: &Args,
    tc: &crate::toolchain::Toolchain,
    std: crate::toolchain::LangStd,
    path: &str,
    stdin_text: Option<&str>,
    diag_opts: &kiln_diag::DiagOptions,
) -> Option<String> {
    let Some(snap) = &args.pch.snapshot_use else { return None };
    let mut a = args.clone();
    a.action = crate::args::Action::SyntaxOnly;
    a.dump_ast = Some("locs".to_owned());
    a.dump_ast_filter = None;
    a.verify = None;
    a.verbose = false;
    a.deps = crate::args::DepArgs::default();
    a.output = None;
    a.time_trace = crate::args::TimeTraceArgs::default();
    a.memory_report = false;
    let job = |a, cap: &Capture| crate::pp_cmd::Job {
        args: a,
        toolchain: tc,
        std,
        path,
        stdin_text: stdin_text.map(str::to_owned),
        diag_opts,
        stderr: SharedWriter::new(cap.clone()),
        asm: false,
    };
    let mut replay = a.clone();
    replay.pch.snapshot_use = None;
    let lcap = Capture::default();
    let restored = match crate::syntax_cmd::SyntaxJob(job(&a, &lcap)).run_restored(snap) {
        Ok(r) => r,
        Err(why) => return Some(format!("the snapshot cannot be restored ({why})")),
    };
    let rcap = Capture::default();
    let replayed = crate::syntax_cmd::SyntaxJob(job(&replay, &rcap)).run();
    if let Some(d) = diags_differ(&lcap.text(), &rcap.text()) {
        return Some(d);
    }
    first_line_difference(&restored.output, &replayed.output)
        .map(|d| format!("the AST dump differs at {d}"))
}

/// The first difference of the restored compile's diagnostics `load`
/// and the replay's `replay`, the `N warnings generated.` lines left
/// out: replay's must be the restored ones, preceded only by lines with
/// no error (the header's own warnings).
fn diags_differ(load: &str, replay: &str) -> Option<String> {
    let body = |t: &str| -> String {
        t.lines().filter(|l| !is_summary(l)).fold(String::new(), |mut s, l| {
            s.push_str(l);
            s.push('\n');
            s
        })
    };
    let (l, r) = (body(load), body(replay));
    if let Some(head) = r.strip_suffix(l.as_str())
        && !head.lines().any(|x| x.contains("error: "))
    {
        return None;
    }
    first_line_difference(&l, &r).map(|d| format!("the diagnostics differ at {d}"))
}

/// A `N warnings generated.` / `N warnings and M errors generated.` line.
fn is_summary(line: &str) -> bool {
    line.strip_suffix(" generated.").is_some_and(|s| {
        s.split(' ').all(|w| {
            w.chars().all(|c| c.is_ascii_digit())
                || matches!(w, "warning" | "warnings" | "error" | "errors" | "and")
        })
    })
}

/// `line N: '<snapshot>' (snapshot) vs '<replay>' (replay)` for the first
/// line where `a` and `b` differ.
fn first_line_difference(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let at = x.iter().zip(&y).position(|(p, q)| p != q).unwrap_or(x.len().min(y.len()));
    Some(format!(
        "line {}: '{}' (snapshot) vs '{}' (replay)",
        at + 1,
        x.get(at).unwrap_or(&"<end>"),
        y.get(at).unwrap_or(&"<end>")
    ))
}

/// Reports `=check`'s difference `what` for the PCH of `args`.
pub(crate) fn report_mismatch(
    args: &Args,
    diag_opts: &kiln_diag::DiagOptions,
    stderr: &SharedWriter,
    what: &str,
) {
    let pch = args.pch.snapshot_use.as_ref().map_or("", |s| s.pch.as_str());
    let sm = SourceManager::new();
    let opts = crate::codegen_cmd::driver_diag_options(diag_opts);
    let e = crate::make_engine(&sm, &opts, stderr.clone(), Some(&args.program));
    kiln_diag::Diag::new(kiln_diag::DiagId::drv_pch_snapshot_mismatch, kiln_source::Span::INVALID)
        .arg(pch)
        .arg(what)
        .emit(&e);
    e.flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WP-1401: the compile-time [`SCHEMA_HASH`] keeps the runtime walk's
    /// property that any change of a snapshot type changes the hash. The
    /// walk is the oracle: every type it reaches (each field, element and
    /// variant type, by `type_name`, with its encoding attributes) must
    /// declare a constant, and two types whose descriptors differ must
    /// declare different constants. A hand impl that forgot its constant,
    /// or whose constant ignores a field, a type parameter or an
    /// attribute the descriptor names, fails here; a constant that misses
    /// a change no descriptor shows is caught by the derive's mutation
    /// tests (`kiln_snap/tests/snap.rs`). And every type the roots reach
    /// must be folded into their constant: a field that closes a cycle of
    /// types folds only its type's own items ([`kiln_snap::Schema::unfolded`]).
    #[test]
    fn schema_constants_cover_every_type() {
        let s = schema();
        let all = s.hashes();
        assert!(all.len() > 100, "the walk reached only {} types", all.len());
        // The constant names a type without its module (two copies of a
        // type in two modules encode alike), and a map's hasher does not
        // change its encoding: descriptors are compared without either.
        let no_paths = |d: &str| {
            let mut out = String::with_capacity(d.len());
            let mut ident = String::new();
            let mut chars = d.chars().peekable();
            while let Some(c) = chars.next() {
                if c.is_alphanumeric() || c == '_' {
                    ident.push(c);
                } else if c == ':' && chars.peek() == Some(&':') && !ident.is_empty() {
                    chars.next();
                    ident.clear();
                } else {
                    out.push_str(&ident);
                    ident.clear();
                    out.push(c);
                }
            }
            out + &ident
        };
        let no_hasher = |d: &str| {
            let mut d = d.replace(", std::hash::random::RandomState", "");
            while let Some(at) = d.find(", core::hash::BuildHasherDefault<") {
                let mut depth = 0;
                let end = d[at..]
                    .char_indices()
                    .find_map(|(i, c)| {
                        match c {
                            '<' => depth += 1,
                            '>' if depth == 1 => return Some(at + i + 1),
                            '>' => depth -= 1,
                            _ => {}
                        }
                        None
                    })
                    .unwrap_or(d.len());
                d.replace_range(at..end, "");
            }
            no_paths(&d)
        };
        let mut by_hash: std::collections::HashMap<u64, String> = std::collections::HashMap::new();
        for (desc, hash) in all {
            let hash = hash.unwrap_or_else(|| panic!("no schema constant for {desc}"));
            let desc = no_hasher(desc);
            if let Some(other) = by_hash.get(&hash) {
                assert_eq!(*other, desc, "two descriptors share the schema constant {hash:#x}");
            }
            by_hash.insert(hash, desc);
        }
        // Every type a root reaches is folded into the root's constant
        // (only a `#[snap(cycle)]` field can leave one out).
        assert_eq!(s.unfolded(), [], "types the schema constant does not fold");
    }

    /// WP-1393: a streamed block is checked as it is read: the bytes the
    /// roots reader hands out, and those before them, must be the block
    /// whose checksum was checked; a file changed in place (same size and
    /// modification time) is seen once the roots are read.
    #[test]
    fn a_streamed_block_is_checked_as_it_is_read() {
        let path = std::env::temp_dir().join(format!("kiln-wp1393-stream-{}", std::process::id()));
        let block: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 253) as u8).collect();
        let mut file = b"head".to_vec();
        file.extend_from_slice(&block);
        file.extend_from_slice(b"checksum");
        std::fs::write(&path, &file).unwrap();
        let meta = std::fs::metadata(&path).unwrap();
        let (size, modified) = (meta.len(), meta.modified().ok());
        let want = bmi::block_checksum(&block);
        let read = |want: u64| {
            let (mut r, check) =
                stream_roots(&path, 4, want, 4 + 1000, 4000, size, modified).unwrap();
            let roots = r.bytes(4000).unwrap().to_vec();
            assert_eq!(r.remaining(), 0);
            (roots == block[1000..], check.matches())
        };
        assert_eq!(read(want), (true, true));
        assert_eq!(read(want ^ 1), (true, false));
        // A byte changed in place before the roots (only the checksum sees
        // it), then one inside them.
        for (at, roots_same) in [(500, true), (3000, false)] {
            let mut changed = file.clone();
            changed[4 + at] ^= 1;
            std::fs::write(&path, &changed).unwrap();
            let f = std::fs::File::options().write(true).open(&path).unwrap();
            f.set_modified(modified.unwrap()).unwrap();
            drop(f);
            assert_eq!(read(want), (roots_same, false), "byte {at}");
        }
        std::fs::write(&path, b"short").unwrap();
        assert!(stream_roots(&path, 4, want, 1004, 4000, size, modified).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_header_of_directives_and_comments_declares_nothing() {
        assert!(directives_only("#include <vector>\n// c\n/* a\n b */\n#define X \\\n  1\n\n"));
        assert!(directives_only("/* one line */\n#pragma once\n"));
        assert!(!directives_only("#include <vector>\nstatic int x;\n"));
        assert!(!directives_only("/* c */ int x;\n"));
        assert!(!directives_only("#define M(x) x\nM(int y;)\n"));
    }

    #[test]
    fn lines_a_main_file_treats_differently_are_seen() {
        assert_eq!(header_main_differs("#include <vector>\n#pragma once\nint x;\n"), None);
        assert_eq!(header_main_differs("#include_next <map>\n"), Some(1));
        assert_eq!(header_main_differs("#  pragma GCC system_header\n"), Some(1));
        assert_eq!(
            header_main_differs("int a;\n#pragma clang diagnostic warning \"-Wunused\"\n"),
            Some(2)
        );
        assert_eq!(header_main_differs("#if __INCLUDE_LEVEL__ == 0\n#endif\n"), Some(1));
        assert_eq!(header_main_differs("const char *f = __BASE_FILE__;\n"), Some(1));
        assert_eq!(header_main_differs("export module m;\n"), Some(1));
        assert_eq!(header_main_differs("import std;\n"), Some(1));
        // WP-1403: comments do not count; a directive after one does; a
        // `/*` in a string does not open one.
        assert_eq!(header_main_differs("/* license\nimport this\nexport that */\nint x;\n"), None);
        assert_eq!(header_main_differs("// import x\n#define A 1 // module\n"), None);
        assert_eq!(header_main_differs("/* a */ #include_next <x.h>\n"), Some(1));
        assert_eq!(header_main_differs("const char *s = \"/*\";\nimport m;\n"), Some(2));
        assert_eq!(header_main_differs("/* __BASE_FILE__ */\n"), Some(1));
        // A raw string: comments are not skipped.
        assert_eq!(header_main_differs("auto s = R\"(/*)\";\n/*\nimport m;\n*/\n"), Some(3));
    }

    /// The identity of `kiln++ <argv>` for a C++ input.
    fn id(argv: &[&str]) -> Vec<(String, String)> {
        id_as(argv, crate::args::Lang::Cxx)
    }

    /// The identity of `kiln++ <argv>` for an input of language `lang`.
    fn id_as(argv: &[&str], lang: crate::args::Lang) -> Vec<(String, String)> {
        let argv: Vec<String> = argv.iter().map(|&a| a.to_owned()).collect();
        let a = Args::parse_as("kiln++", &argv);
        let mut d = kiln_diag::DiagOptions::from_args(&a.diag_args);
        d.clang_compat = a.predef.clang_compat.major();
        let sm = SourceManager::new();
        let e = crate::make_engine(&sm, &d, SharedWriter::new(std::io::sink()), None);
        let tc = crate::toolchain_of(&a, &e);
        let std = crate::input_std(&a, lang)
            .unwrap_or_else(|_| crate::toolchain::LangStd::default_for(true));
        identity(&a, &tc, std, &d)
    }

    /// WP-5749: a snapshot is used by the build that wrote it only. A
    /// kiln without an identity uses none, one it wrote itself included.
    #[test]
    fn a_kiln_uses_the_snapshot_of_its_own_build_only() {
        let of = |build: &str| vec![(KILN_BUILD.to_owned(), build.to_owned())];
        let mine = kiln_build("abc");
        assert_eq!(other_build(&of(&mine), Some("abc")), None);
        let older = "kiln 0.0.1 abc".to_owned();
        for theirs in [kiln_build("abd"), kiln_build(""), older, String::new()] {
            let want = format!("kiln build differs: '{theirs}' (producer) vs '{mine}' (here)");
            assert_eq!(other_build(&of(&theirs), Some("abc")), Some(want));
        }
        assert!(other_build(&[], Some("abc")).is_some());
        for theirs in [kiln_build(""), mine] {
            let why = other_build(&of(&theirs), None);
            assert_eq!(why.as_deref(), Some("this kiln has no build identity"));
        }
    }

    /// The first difference between the identities of two command lines.
    fn diff(producer: &[&str], here: &[&str]) -> Option<String> {
        first_difference(&id(producer), &id(here))
    }

    fn named(producer: &[&str], here: &[&str], what: &str) {
        let d = diff(producer, here);
        assert!(
            d.as_deref().is_some_and(|d| d.starts_with(what)),
            "{producer:?} vs {here:?}: expected '{what}', got {d:?}"
        );
    }

    const BASE: &[&str] = &["-std=c++20", "-c", "t.cpp"];

    #[test]
    fn qualified_route_origins_policy_refuses_old_evidence() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        current.retain(|(name, _)| name != QUALIFIED_ROUTE_ORIGINS);
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("written-reference qualified route origins differ"),
        );
    }

    #[test]
    fn enum_fact_evidence_policy_refuses_old_snapshot() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        let (_, value) = current.iter_mut().find(|(name, _)| name == ENUM_FACT_EVIDENCE).unwrap();
        *value = "1".into();
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("written-reference enum fact evidence differs"),
        );
        current.retain(|(name, _)| name != ENUM_FACT_EVIDENCE);
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("written-reference enum fact evidence differs"),
        );
    }

    #[test]
    fn folded_operand_policy_refuses_old_evidence() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        current.retain(|(name, _)| name != FOLDED_OPERAND_COVERAGE);
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("written-reference folded operand coverage differs"),
        );
    }

    /// WP-5584: a snapshot of a compiler that decided static
    /// initialization at the end of the unit has no verdicts to restore.
    #[test]
    fn static_init_verdicts_policy_refuses_old_snapshot() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        current.retain(|(name, _)| name != STATIC_INIT_VERDICTS);
        assert_eq!(
            cxx_policy_difference(&current, std),
            Some("static initialization verdicts differ"),
        );
    }

    #[test]
    fn default_init_uses_policy_refuses_old_snapshot() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        let (_, value) = current.iter_mut().find(|(name, _)| name == DEFAULT_INIT_USES).unwrap();
        *value = "0".into();
        assert_eq!(cxx_policy_difference(&current, std), Some("default initializer uses differ"));
        current.retain(|(name, _)| name != DEFAULT_INIT_USES);
        assert_eq!(cxx_policy_difference(&current, std), Some("default initializer uses differ"));
    }

    #[test]
    fn unplaced_charge_policy_refuses_old_accounts() {
        let std = crate::toolchain::LangStd::parse("c++20").unwrap();
        let mut current = id(BASE);
        assert_eq!(cxx_policy_difference(&current, std), None);
        let differ = Some("written-reference unplaced key charges differ");
        // WP-5838's value: the places of WP-5819 are missing.
        let charges = current.iter_mut().find(|(name, _)| name == UNPLACED_CHARGES).unwrap();
        "1".clone_into(&mut charges.1);
        assert_eq!(cxx_policy_difference(&current, std), differ);
        current.retain(|(name, _)| name != UNPLACED_CHARGES);
        assert_eq!(cxx_policy_difference(&current, std), differ);
    }

    fn with<'a>(extra: &[&'a str]) -> Vec<&'a str> {
        [BASE, extra].concat()
    }

    /// WP-1392: each component refuses, named (spec/pch.md
    /// "Identity").
    #[test]
    fn each_component_is_named() {
        named(BASE, &["-std=c++23", "-c", "t.cpp"], "language differs");
        named(
            &with(&["--target=aarch64-linux-gnu"]),
            &with(&["--target=x86_64-linux-gnu"]),
            "target differs",
        );
        named(BASE, &with(&["-I/nonexistent-wp1392", "-I/"]), "include search path differs");
        named(BASE, &with(&["-DA=1"]), "-D/-U list differs");
        named(
            &with(&["-DA=1"]),
            &with(&["-DA=2"]),
            "-D/-U list differs at line 1: '-DA=1' (producer) vs '-DA=2' (here)",
        );
        named(&with(&["-DA", "-UA"]), &with(&["-UA", "-DA"]), "-D/-U list differs at line 1");
        named(BASE, &with(&["-O2"]), "predefined macros differ");
        named(BASE, &with(&["-fno-rtti"]), "predefined macros differ");
        named(BASE, &with(&["-fexperimental-library"]), "feature queries differ");
        named(BASE, &with(&["-Wshadow"]), "warning policy differs");
        named(BASE, &with(&["-Werror"]), "warning policy differs");
        named(BASE, &with(&["-fmacro-prefix-map=/a=/b"]), "prefix maps differ");
        named(BASE, &with(&["-fkiln-source-path-style=gcc"]), "source path style differs");
        named(BASE, &with(&["-fkiln-reproducible-time"]), "reproducible time differs");
        named(BASE, &with(&["-fconstexpr-steps=1000"]), "options differ at line");
        named(BASE, &with(&["-fpermissive"]), "options differ at line");
    }

    /// The language component tells C from C++ and one C standard from
    /// another (WP-1394: C headers get snapshots).
    #[test]
    fn c_language_is_named() {
        use crate::args::Lang;
        let c = |argv: &[&str]| id_as(argv, Lang::C);
        let first = |a: Vec<(String, String)>, b: Vec<(String, String)>| {
            first_difference(&a, &b).unwrap_or_default()
        };
        assert!(
            first(c(&["-std=c17", "t.c"]), id(&["-std=c++17", "t.cpp"]))
                .starts_with("language differs")
        );
        assert!(
            first(c(&["-std=c11", "t.c"]), c(&["-std=c17", "t.c"])).starts_with("language differs")
        );
        assert!(
            first(c(&["-std=c17", "t.c"]), c(&["-std=gnu17", "t.c"]))
                .starts_with("language differs")
        );
        assert_eq!(first_difference(&c(&["-std=c17", "t.c"]), &c(&["-std=c17", "u.c"])), None);
    }

    /// Options that cannot change the prefix's state do not refuse, and
    /// neither does an order that cannot matter.
    #[test]
    fn irrelevant_options_match() {
        let same = |p: &[&str], h: &[&str]| assert_eq!(diff(p, h), None, "{p:?} vs {h:?}");
        same(BASE, &["-std=c++20", "-fsyntax-only", "u.cpp"]);
        same(BASE, &["-std=c++20", "-S", "-emit-llvm", "t.cpp", "-o", "x.ll"]);
        same(
            BASE,
            &[
                "-std=c++20",
                "-c",
                "t.cpp",
                "-g",
                "-v",
                "-MD",
                "-MF",
                "t.d",
                "-fdump-ast=locs",
                "-ferror-limit=3",
                "-fcolor-diagnostics",
                "-include",
                "extra.h",
                "-fkiln-pch-snapshot=load",
                "-fkiln-pch-validate=content",
                "-Qunused-arguments",
                "-verify=v1",
                "-verify-ignore-unexpected",
            ],
        );
        same(BASE, &with(&["-verify"]));
        same(BASE, &with(&["-fkiln-discard-marks=off"]));
        same(
            &with(&["-fkiln-written-ref-keys", "-fkiln-discard-marks=on"]),
            &with(&["-fkiln-written-ref-keys", "-fkiln-discard-marks=off"]),
        );
        same(
            &["-std=c++20", "-Wshadow", "-Wunused-variable", "t.cpp"],
            &["-std=c++20", "-Wunused-variable", "-Wshadow", "t.cpp"],
        );
        // The same standard, spelled two ways.
        same(&["-std=c++2c", "t.cpp"], &["-std=c++26", "t.cpp"]);
        // WP-1404: `-O0` is the default level (a PCH built without it,
        // used with `-O0 -c`); another level still differs.
        same(&["-std=c++20", "t.cpp"], &["-std=c++20", "-O0", "-c", "t.cpp"]);
        same(&["-std=c++20", "-O0", "t.cpp"], &["-std=c++20", "t.cpp"]);
        assert_ne!(diff(&["-std=c++20", "t.cpp"], &["-std=c++20", "-O2", "t.cpp"]), None);
        // WP-1557: the `.mason.meta` unit is written after the front end.
        same(BASE, &with(&["-fmason-metadata"]));
        same(&with(&["-fmason-metadata=all"]), BASE);
        same(BASE, &with(&["-fmason-metadata", "-fmason-metadata-system-unit"]));
        same(&with(&["-fmason-metadata-system-unit"]), BASE);
        named(
            &["-std=c++20", "-Wall", "-Wno-unused-variable", "t.cpp"],
            &["-std=c++20", "-Wno-unused-variable", "-Wall", "t.cpp"],
            "warning policy differs",
        );
    }

    /// The `-v` wording of a one-line component.
    #[test]
    fn one_line_wording() {
        let old = vec![("target".to_owned(), "a".to_owned())];
        let new = vec![("target".to_owned(), "b".to_owned())];
        assert_eq!(
            first_difference(&old, &new).as_deref(),
            Some("target differs: 'a' (producer) vs 'b' (here)")
        );
        assert_eq!(first_difference(&old, &old), None);
        assert!(first_difference(&old, &[]).is_some());
    }

    /// The section header is checked before anything is decoded.
    #[test]
    fn section_header() {
        let mut ok = MAGIC.to_vec();
        ok.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        assert_eq!(check_header(&ok), Ok(HEADER_LEN));
        assert!(check_header(&ok[..7]).unwrap_err().contains("truncated"));
        let mut foreign = ok.clone();
        foreign[..8].copy_from_slice(b"KILNBMI\0");
        assert!(check_header(&foreign).unwrap_err().contains("bad magic"));
        // Version 363 did not carry the declarations that lost an attribute
        // (WP-5787): it is not read as one where none did.
        for version in [0, 363, FORMAT_VERSION - 1] {
            let old = [&MAGIC[..], &version.to_le_bytes()].concat();
            let want =
                format!("its section has format version {version}, expected {FORMAT_VERSION}");
            assert_eq!(check_header(&old).unwrap_err(), want);
        }
    }

    /// The checked-in format record (spec/pch.md "Format versioning").
    const RECORD: &str = include_str!("../pch-snapshot-format.txt");
    const RECORD_PATH: &str = "crates/kiln_driver/pch-snapshot-format.txt";

    /// Whether the record `text` ends with (`version`, `hash`), or what
    /// to do so it does: a schema hash that changed under the same
    /// version needs a version bump and a line; a bumped version, a line.
    /// The lines must be well formed, with versions increasing and no
    /// hash given two versions.
    fn check_format_record(text: &str, version: u32, hash: u64) -> Result<(), String> {
        let mut lines = Vec::new();
        for (n, l) in text.lines().enumerate() {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let parsed = l.split_once(' ').filter(|(_, h)| h.len() == 16).and_then(|(v, h)| {
                Some((v.parse::<u32>().ok()?, u64::from_str_radix(h, 16).ok()?))
            });
            let Some((v, h)) = parsed else {
                return Err(format!(
                    "{RECORD_PATH}:{}: not `<version> <16 hex digits>`: {l}",
                    n + 1
                ));
            };
            if lines.last().is_some_and(|&(pv, _)| pv >= v) {
                return Err(format!("{RECORD_PATH}:{}: versions must increase", n + 1));
            }
            if lines.iter().any(|&(_, ph)| ph == h) {
                return Err(format!(
                    "{RECORD_PATH}:{}: hash {h:016x} already has a version",
                    n + 1
                ));
            }
            lines.push((v, h));
        }
        let line = format!("{version} {hash:016x}");
        let Some(&(v, h)) = lines.last() else {
            return Err(format!("{RECORD_PATH} has no line: append `{line}`"));
        };
        if (v, h) == (version, hash) {
            return Ok(());
        }
        if v == version {
            return Err(format!(
                "the snapshot schema hash changed ({h:016x} -> {hash:016x}) without a format \
                 version bump: set FORMAT_VERSION in crates/kiln_driver/src/pch_snapshot.rs to {} \
                 and append `{} {hash:016x}` to {RECORD_PATH} (spec/pch.md \"Format versioning\")",
                version + 1,
                version + 1
            ));
        }
        if v < version {
            return Err(format!(
                "FORMAT_VERSION is {version} but {RECORD_PATH} ends at {v}: append `{line}` to it \
                 (spec/pch.md \"Format versioning\")"
            ));
        }
        Err(format!(
            "{RECORD_PATH} ends at version {v}, after this build's FORMAT_VERSION {version}: \
             a record line is never removed; set FORMAT_VERSION to {} and append its line",
            v + 1
        ))
    }

    /// WP-1397: the record ends with this build's (`FORMAT_VERSION`,
    /// `SCHEMA_HASH`). `SCHEMA_HASH` is folded from names only (spec/snap.md
    /// "Schema hash"), so the line is the same on every host.
    #[test]
    fn format_record() {
        if let Err(what) = check_format_record(RECORD, FORMAT_VERSION, SCHEMA_HASH) {
            panic!("{what}");
        }
    }

    /// The record check's messages.
    #[test]
    fn format_record_messages() {
        let rec = "# c\n1 00000000000000aa\n2 00000000000000bb\n";
        assert_eq!(check_format_record(rec, 2, 0xbb), Ok(()));
        let e = check_format_record(rec, 2, 0xcc).unwrap_err();
        assert!(e.starts_with("the snapshot schema hash changed (00000000000000bb -> 00000000000000cc) without a format version bump: set FORMAT_VERSION in crates/kiln_driver/src/pch_snapshot.rs to 3 and append `3 00000000000000cc`"), "{e}");
        let e = check_format_record(rec, 3, 0xcc).unwrap_err();
        assert!(e.starts_with("FORMAT_VERSION is 3 but crates/kiln_driver/pch-snapshot-format.txt ends at 2: append `3 00000000000000cc`"), "{e}");
        assert!(check_format_record(rec, 1, 0xaa).unwrap_err().contains("never removed"));
        assert!(check_format_record("", 1, 1).unwrap_err().contains("has no line"));
        assert!(check_format_record("2 aa\n", 2, 0xaa).unwrap_err().contains("16 hex digits"));
        let e = check_format_record("2 00000000000000aa\n1 00000000000000bb\n", 1, 0xbb);
        assert!(e.unwrap_err().contains("versions must increase"));
        let e = check_format_record("1 00000000000000aa\n2 00000000000000aa\n", 2, 0xaa);
        assert!(e.unwrap_err().contains("already has a version"));
    }
}

#[cfg(test)]
mod changed_file_tests {
    use kiln_diag::{DiagEngine, DiagOptions, SharedBuffer, TextSink};
    use kiln_source::hash::content_hash;
    use kiln_source::{LazyFile, SourceManager};

    use super::changed_files;

    /// A restored prefix buffer whose file changed after the consumer's
    /// file check (same size) ends the compile with clang's fatal error
    /// once its text is read; a buffer not read yet, or past the restored
    /// prefix, is not reported ([cpp.include]; spec/pch.md
    /// "Consumer"). WP-1396.
    #[test]
    fn a_prefix_file_changed_after_the_check_is_fatal() {
        let d = std::env::temp_dir().join(format!("kiln-wp1396-changed-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let path = d.join("p.h");
        let (old, new) = ("int f(int a);\n", "int f(int b);\n");
        std::fs::write(&path, new).unwrap();
        let sm = SourceManager::new();
        let len = u32::try_from(old.len()).unwrap();
        let LazyFile::Added(f) =
            sm.add_lazy_file("p.h", &path, len, content_hash(old.as_bytes()), None)
        else {
            panic!("the lazy buffer was not added")
        };
        let opts = DiagOptions::default();
        let out = SharedBuffer::new();
        let engine = DiagEngine::new(&sm, &opts, TextSink::new(out.clone(), &opts));
        assert!(!changed_files(&sm, f.index() + 1, "p.pch", &engine), "not read yet");
        let _ = sm.text(f);
        assert!(!changed_files(&sm, f.index(), "p.pch", &engine), "past the restored prefix");
        assert_eq!(out.contents(), "");
        assert!(changed_files(&sm, f.index() + 1, "p.pch", &engine));
        let text = out.contents();
        assert!(
            text.contains(
                "fatal error: file 'p.h' has been modified since the precompiled header 'p.pch' was built: content changed"
            ),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4742 ([temp.deduct]/7-8, [temp.deduct.call], [except.spec]/13,
    /// [cpp.include]): restoring a real `.pch` snapshot and continuing into a
    /// consumer TU preserves `WrittenRefs::subst_region(ast, id)` coordinates
    /// for both producer-side and consumer-side `SubstKind::Deduction` keys.
    #[test]
    #[allow(clippy::too_many_lines, reason = "builds, restores, and checks real PCH snapshot")]
    fn deduction_region_coordinates_survive_real_pch_restore() {
        use kiln_ast::written_refs::{KeySkips, RegionPart, SubstKind};

        use super::{Capture, open};
        use crate::SharedWriter;

        let d =
            std::env::temp_dir().join(format!("kiln-wp4742-pch-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let h_path = d.join("h.h");
        let pch_path = d.join("h.pch");
        let use_path = d.join("use.cpp");
        std::fs::write(
            &h_path,
            "\
struct X {};
struct Good { using ok = int; static constexpr bool req_ok = false; };
template<class T> typename T::lead_bad lead_fn(T) noexcept(sizeof(typename T::lead_noex) > 0);
inline long lead_fn(...) { return 0; }
template<class T> auto trail_fn(T, typename T::ok) -> typename T::trail_bad;
inline long trail_fn(...) { return 0; }
template<class T> int param_fn(T, typename T::param_bad * = 0);
inline long param_fn(...) { return 0; }
template<class T, class U = typename T::def_bad> int def_fn(T);
inline long def_fn(...) { return 0; }
template<class T, class = typename T::ok> int req_fn(T) requires (T::req_ok);
inline long req_fn(...) { return 0; }
struct Mem {
  template<class T> typename T::mem_bad mem_fn(T) noexcept(sizeof(typename T::mem_noex) > 0);
  static long mem_fn(...) { return 0; }
};
inline long trigger_producer() { return lead_fn(X{}) + param_fn(X{}); }
",
        )
        .unwrap();
        std::fs::write(
            &use_path,
            "\
long trigger_consumer() {
  Mem m;
  return lead_fn(X{}) + trail_fn(Good{}, 0) + param_fn(X{}) + def_fn(X{}) + req_fn(Good{}) + m.mem_fn(X{});
}
",
        )
        .unwrap();

        let h_s = h_path.to_str().unwrap().to_owned();
        let pch_s = pch_path.to_str().unwrap().to_owned();
        let use_s = use_path.to_str().unwrap().to_owned();
        let prod_err = Capture::default();
        let prod_rc = crate::run_as(
            "kiln++",
            &[
                "-std=c++20".into(),
                "-fkiln-written-ref-keys".into(),
                "-x".into(),
                "c++-header".into(),
                h_s,
                "-o".into(),
                pch_s.clone(),
            ],
            crate::Io {
                stdout: Box::new(Capture::default()),
                stderr: SharedWriter::new(prod_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(prod_rc, 0, "{}", prod_err.text());

        let args = crate::args::Args::parse_as(
            "kiln++",
            &[
                "-std=c++20".into(),
                "-fkiln-written-ref-keys".into(),
                "-fsyntax-only".into(),
                "-include-pch".into(),
                pch_s,
                use_s.clone(),
            ],
        );
        let drv_sm = SourceManager::new();
        let diag_opts = crate::diag_options(&args);
        let err_cap = Capture::default();
        let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        let tc = crate::toolchain_of(&args, &drv);
        let std = crate::input_std(&args, crate::args::Lang::Cxx).unwrap();
        let in_refs: Vec<&crate::args::Input> = args.inputs.iter().collect();
        let args = crate::pch::consumer(
            &args,
            &tc,
            &in_refs,
            &diag_opts,
            &SharedWriter::new(err_cap.clone()),
        )
        .expect("pch consumer")
        .expect("pch args");
        let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");

        let (sm, interner, mut restore) = open(snap).expect("open snapshot");
        let mut engine =
            crate::make_engine(&sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        engine.snap_restore(&mut restore.reader).expect("restore diag engine");
        let job = crate::pp_cmd::Job {
            args: &args,
            toolchain: &tc,
            std,
            path: &use_s,
            stdin_text: None,
            diag_opts: &diag_opts,
            stderr: SharedWriter::new(err_cap.clone()),
            asm: false,
        };
        let sjob = crate::syntax_cmd::SyntaxJob(job);
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let target = sjob.target(&engine).expect("target");
        let (sema, pp, _deps, popts) = sjob
            .0
            .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                sjob.parse_options()
            })
            .expect("restore_front");
        let (tu, _pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "{}", err_cap.text());

        let ast = &tu.ast;
        let refs = &ast.written_refs;
        let mut got = std::collections::BTreeMap::new();
        for (id, k) in refs.subst_keys().filter(|(_, k)| k.kind == SubstKind::Deduction) {
            let tname = ast
                .decls
                .get(k.template)
                .name()
                .as_ident()
                .map(|s| ast.symbols().as_str(s).to_owned())
                .unwrap_or_default();
            // What is skipped is the plain `T t`, which does not count, and
            // nothing else is missing (WP-5745): the requires-clause of
            // `req_fn` has a key of its own.
            let skips = refs.subst_skips(ast, id);
            let count = |f: &dyn Fn(&KeySkips) -> u32| skips.as_ref().map_or(0, f);
            let skipped = count(&|s| s.skipped.unwrap());
            let plain = count(&|s| s.parameter_only);
            assert_eq!(skipped, 0, "{tname}");
            assert_eq!(plain, u32::from(!matches!(&*tname, "param_fn" | "trail_fn")), "{tname}");
            assert_eq!(k.unaccounted(), Some(0), "{tname}");
            assert_eq!(refs.subst_lookup_account(id), Some(0), "{tname}");
            let region: Vec<_> = refs
                .subst_region(ast, id)
                .map(|(e, p, i)| {
                    (e, p, i, sm.span_text(refs.get(e).range).unwrap_or("?").to_owned())
                })
                .collect();
            let fail = refs.subst_fail(id).and_then(|f| f.entry).map(|e| {
                region.iter().find(|&&(re, _, _, _)| re == e).map_or_else(
                    || panic!("{tname}: fail entry missing from subst_region"),
                    |(_, p, i, s)| (*p, *i, s.clone()),
                )
            });
            let reg_sig: Vec<_> = region.iter().map(|(_, p, i, s)| (*p, *i, s.clone())).collect();
            got.insert(tname, (reg_sig, fail));
        }
        assert_eq!(got.len(), 6, "{got:?}");
        assert_eq!(
            got["lead_fn"],
            (
                vec![
                    (RegionPart::ReturnType, 0, "lead_bad".to_owned()),
                    (RegionPart::Noexcept, 0, "lead_noex".to_owned()),
                ],
                Some((RegionPart::ReturnType, 0, "lead_bad".to_owned())),
            )
        );
        assert_eq!(
            got["trail_fn"],
            (
                vec![
                    (RegionPart::ParamType, 1, "ok".to_owned()),
                    (RegionPart::ReturnType, 0, "trail_bad".to_owned()),
                ],
                Some((RegionPart::ReturnType, 0, "trail_bad".to_owned())),
            )
        );
        assert_eq!(
            got["param_fn"],
            (
                vec![(RegionPart::ParamType, 1, "param_bad".to_owned())],
                Some((RegionPart::ParamType, 1, "param_bad".to_owned())),
            )
        );
        assert_eq!(
            got["def_fn"],
            (
                vec![(RegionPart::DefaultArg, 1, "def_bad".to_owned())],
                Some((RegionPart::DefaultArg, 1, "def_bad".to_owned())),
            )
        );
        assert_eq!(
            got["req_fn"].0,
            vec![
                (RegionPart::DefaultArg, 1, "ok".to_owned()),
                (RegionPart::Constraint, 0, "req_ok".to_owned()),
            ]
        );
        assert_eq!(
            got["mem_fn"],
            (
                vec![
                    (RegionPart::ReturnType, 0, "mem_bad".to_owned()),
                    (RegionPart::Noexcept, 0, "mem_noex".to_owned()),
                ],
                Some((RegionPart::ReturnType, 0, "mem_bad".to_owned())),
            )
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4966 (spec/pp.md "Written ranges" W2, [cpp.predefined],
    /// [cpp.pragma.op]): a `__COUNTER__` expanded and a `_Pragma` that ran
    /// in a real `.pch` prefix refuse the written ranges taking them in
    /// after the consumer restores the record, as the same compile with
    /// `-include` does; so do those of the consumer's own file.
    #[test]
    #[allow(clippy::too_many_lines, reason = "builds, restores, and checks a real PCH snapshot")]
    fn written_range_volatile_events_survive_real_pch_restore() {
        use kiln_pp::{NoWritten, PpRecord};
        use kiln_source::Span;

        use super::{Capture, open};
        use crate::SharedWriter;

        let d =
            std::env::temp_dir().join(format!("kiln-wp4966-pch-restore-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let header = "\
#define NEXT __COUNTER__
#define X 1
#define PU _Pragma(\"push_macro(\\\"X\\\")\")
int a, b;
int c = (NEXT + 0);
int e[] = {a, __COUNTER__, b};
int f[] = {a PU , b};
int g = a + b;
";
        let source = "int h = (NEXT + 0);\nint i[] = {a PU , b};\nint j = a + b;\n";
        let (h_path, pch_path, use_path) = (d.join("h.h"), d.join("h.pch"), d.join("use.cpp"));
        std::fs::write(&h_path, header).unwrap();
        std::fs::write(&use_path, source).unwrap();
        let h_s = h_path.to_str().unwrap().to_owned();
        let pch_s = pch_path.to_str().unwrap().to_owned();
        let use_s = use_path.to_str().unwrap().to_owned();

        // `(file, needle, nth)`: the bytes queried; the refusal both
        // compiles give, `None` for the controls.
        let cases: [(&str, &str, Option<NoWritten>); 6] = [
            ("h.h", "(NEXT + 0)", Some(NoWritten::Made)),
            ("h.h", "a, __COUNTER__, b", Some(NoWritten::Made)),
            ("h.h", "a PU , b", Some(NoWritten::Directive)),
            ("use.cpp", "(NEXT + 0)", Some(NoWritten::Made)),
            ("use.cpp", "a PU , b", Some(NoWritten::Directive)),
            ("use.cpp", "a + b", None),
        ];
        // A header's bytes are located in the range of its inclusion: the
        // range a recorded expansion's name in the file is in.
        let query = |sm: &SourceManager, rec: &PpRecord| {
            cases.map(|(name, needle, _)| {
                let text = if name == "h.h" { header } else { source };
                let lo = u32::try_from(text.find(needle).unwrap()).unwrap();
                let hi = lo + u32::try_from(needle.len()).unwrap();
                let f = sm.file_ids().find(|&f| sm.file_name(f).ends_with(name)).unwrap();
                let in_f = |l: &kiln_source::Loc| sm.offset_of(*l).is_some_and(|(g, _)| g == f);
                let anchor = rec.exps().iter().map(|x| x.name).find(in_f).unwrap();
                let at = |o| sm.loc_in_range_of(anchor, o).unwrap();
                let span = Span::new(at(lo), at(hi));
                // The file by its name: the two compiles number files apart.
                let written = rec
                    .written_range(sm, span)
                    .map(|w| (sm.file_name(w.file).ends_with(name), w.lo, w.hi, w.place));
                let editable = sm
                    .editable_file_range(span)
                    .map(|(ef, elo, ehi)| (sm.file_name(ef).ends_with(name), elo, ehi));
                (written, editable)
            })
        };

        // The same compile without the PCH.
        let fo = crate::front_end::FrontEndOptions {
            pp_record: true,
            pch_probe: false,
            ..Default::default()
        };
        let cl: Vec<String> =
            ["-std=c++20", "-fsyntax-only", "-include", &h_s, &use_s].map(String::from).into();
        let live = crate::front_end::run_front_end("kiln++", &cl, fo, |fe| {
            query(fe.sm, fe.pp.record().expect("recording is on"))
        })
        .unwrap();
        assert_eq!(live.errors, 0);
        let live = live.value.unwrap();
        for ((_, needle, want), (got_w, got_e)) in cases.iter().zip(&live) {
            if let Some(w) = want {
                assert_eq!(got_w, &Err(*w), "live written_range {needle}");
                assert_eq!(got_e, &None, "live editable_file_range {needle}");
            } else {
                assert!(got_w.is_ok(), "live written_range {needle}: {got_w:?}");
                assert!(got_e.is_some(), "live editable_file_range {needle}: {got_e:?}");
            }
        }

        let prod_err = Capture::default();
        let prod_rc = crate::run_as(
            "kiln++",
            &["-std=c++20", "-fkiln-pp-record", "-x", "c++-header", &h_s, "-o", &pch_s]
                .map(String::from),
            crate::Io {
                stdout: Box::new(Capture::default()),
                stderr: SharedWriter::new(prod_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(prod_rc, 0, "{}", prod_err.text());

        let args = crate::args::Args::parse_as(
            "kiln++",
            &["-std=c++20", "-fkiln-pp-record", "-fsyntax-only", "-include-pch", &pch_s, &use_s]
                .map(String::from),
        );
        let drv_sm = SourceManager::new();
        let diag_opts = crate::diag_options(&args);
        let err_cap = Capture::default();
        let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        let tc = crate::toolchain_of(&args, &drv);
        let std = crate::input_std(&args, crate::args::Lang::Cxx).unwrap();
        let in_refs: Vec<&crate::args::Input> = args.inputs.iter().collect();
        let args = crate::pch::consumer(
            &args,
            &tc,
            &in_refs,
            &diag_opts,
            &SharedWriter::new(err_cap.clone()),
        )
        .expect("pch consumer")
        .expect("pch args");
        let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");
        let (sm, interner, mut restore) = open(snap).expect("open snapshot");
        let mut engine =
            crate::make_engine(&sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        engine.snap_restore(&mut restore.reader).expect("restore diag engine");
        let job = crate::pp_cmd::Job {
            args: &args,
            toolchain: &tc,
            std,
            path: &use_s,
            stdin_text: None,
            diag_opts: &diag_opts,
            stderr: SharedWriter::new(err_cap.clone()),
            asm: false,
        };
        let sjob = crate::syntax_cmd::SyntaxJob(job);
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let target = sjob.target(&engine).expect("target");
        let (sema, pp, _deps, popts) = sjob
            .0
            .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                sjob.parse_options()
            })
            .expect("restore_front");
        let (_tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "{}", err_cap.text());
        let rec = pp.record().expect("recording is on");
        // A carried `Full` record is complete (WP-5043: the prefix's fate
        // logs are carried too).
        assert_eq!(rec.gaps(), kiln_pp::RecordFlags::empty());
        let restored = query(&sm, rec);
        assert_eq!(restored, live);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// spec/pp.md "Written ranges" (WP-5023): `PpRecord::body_tokens` on
    /// macros defined in a real `.pch` prefix agrees byte-for-byte with an
    /// equivalent `-include` compile.
    fn query_body_tokens(
        sm: &SourceManager,
        interner: &kiln_lex::Interner,
        rec: &kiln_pp::PpRecord,
        cases: &[(&str, u32, u32, &str)],
    ) -> Vec<(bool, u32, u32, u32, u32)> {
        use kiln_pp::{DefIx, Place};
        cases
            .iter()
            .map(|&(name, first, last, want)| {
                let def = rec
                    .defs()
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, d)| interner.as_str(d.def.name()) == name)
                    .map_or_else(|| panic!("missing macro {name}"), |(i, _)| DefIx::from_index(i));
                let w = rec.body_tokens(sm, def, first, last).expect("body_tokens");
                assert_eq!(w.place, Place::Body { def, toks: (first, last) });
                assert_eq!(&sm.text(w.file)[w.lo as usize..w.hi as usize], want);
                (sm.file_name(w.file).ends_with("h.h"), w.lo, w.hi, first, last)
            })
            .collect()
    }

    #[test]
    fn body_tokens_survives_real_pch_restore() {
        use super::Capture;
        use crate::SharedWriter;

        let d = std::env::temp_dir()
            .join(format!("kiln-wp5023-pch-body-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let header = concat!(
            "#define H_OBJ lib::val\n",
            "#define H_CONT(x) lib::\\\n",
            "  X86::x\n",
            "#define H_PASTE(e) lib::FEATURE_##e\n",
            "#define H_STR(x) #x\n",
        );
        let source = "namespace lib { constexpr int val = 1; constexpr int FEATURE_AVX = 3; namespace X86 { constexpr int FEATURE_AVX = 2; } }\nint a = H_OBJ;\nint b = H_CONT(FEATURE_AVX);\nint c = H_PASTE(AVX);\nconst char *s = H_STR(ok);\n";
        let (h_path, pch_path, use_path) = (d.join("h.h"), d.join("h.pch"), d.join("use.cpp"));
        std::fs::write(&h_path, header).unwrap();
        std::fs::write(&use_path, source).unwrap();
        let (h_s, pch_s, use_s) = (
            h_path.to_str().unwrap().to_owned(),
            pch_path.to_str().unwrap().to_owned(),
            use_path.to_str().unwrap().to_owned(),
        );
        let cases = [
            ("H_OBJ", 0u32, 2u32, "lib::val"),
            ("H_CONT", 0, 4, "lib::\\\n  X86::x"),
            ("H_PASTE", 0, 2, "lib::FEATURE_"),
            ("H_PASTE", 0, 4, "lib::FEATURE_##e"),
            ("H_STR", 0, 1, "#x"),
        ];

        let fo = crate::front_end::FrontEndOptions {
            pp_record: true,
            pch_probe: false,
            ..Default::default()
        };
        let cl: Vec<String> =
            ["-std=c++20", "-fsyntax-only", "-include", &h_s, &use_s].map(String::from).into();
        let live = crate::front_end::run_front_end("kiln++", &cl, fo, |fe| {
            query_body_tokens(fe.sm, fe.interner, fe.pp.record().expect("recording is on"), &cases)
        })
        .unwrap();
        assert_eq!(live.errors, 0);
        let live = live.value.unwrap();

        let prod_err = Capture::default();
        let prod_rc = crate::run_as(
            "kiln++",
            &["-std=c++20", "-fkiln-pp-record", "-x", "c++-header", &h_s, "-o", &pch_s]
                .map(String::from),
            crate::Io {
                stdout: Box::new(Capture::default()),
                stderr: SharedWriter::new(prod_err.clone()),
                stdin: Box::new(std::io::empty()),
            },
        );
        assert_eq!(prod_rc, 0, "{}", prod_err.text());

        let restored = with_restored_pch(&pch_s, &use_s, &[], |sm, interner, _, record| {
            query_body_tokens(sm, interner, record, &cases)
        });
        assert_eq!(restored, live);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn split_namespace_prefix_refuses_after_native_pch_restore() {
        use kiln_ast::decl::DeclKind;
        use kiln_ast::ns_lookup::{NamespaceLookupAt, NsViewError, SplitSegment, SplitSide};

        use super::Capture;

        let d = std::env::temp_dir().join(format!("kiln-wp5219-pch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (header, pch, source) = (d.join("prefix.h"), d.join("prefix.pch"), d.join("use.cpp"));
        std::fs::write(&header, "namespace legacy { inline namespace v1 { namespace sys {} } }\n")
            .unwrap();
        std::fs::write(&source, "using namespace legacy;\nnamespace legacy { namespace sys {} }\n")
            .unwrap();
        let (header, pch, source) =
            (header.to_str().unwrap(), pch.to_str().unwrap(), source.to_str().unwrap());
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let flags =
                [compat, "-fkiln-decl-extents", "-fkiln-written-refs", "-fkiln-pch-snapshot"];
            let prod_err = Capture::default();
            let prod_rc = crate::run_as(
                "kiln++",
                &[
                    &["-std=c++20", "-fkiln-pp-record"][..],
                    &flags,
                    &["-x", "c++-header", header, "-o", pch],
                ]
                .concat()
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>(),
                crate::Io {
                    stdout: Box::new(Capture::default()),
                    stderr: crate::SharedWriter::new(prod_err.clone()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(prod_rc, 0, "{}", prod_err.text());
            with_restored_pch(pch, source, &flags, |sm, _, ast, _| {
                let roots: Vec<_> = ast.namespace_defs().filter(|d| d.parent == ast.tu).collect();
                let [first, late] = roots.as_slice() else { panic!("{roots:?}") };
                assert!(sm.is_snapshot_prefix_loc(first.namespace_kw));
                assert!(!sm.is_snapshot_prefix_loc(late.namespace_kw));
                let directive = ast
                    .decls
                    .ids()
                    .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                    .unwrap();
                let site = ast.decl_extent(directive).unwrap().name.lo;
                let moved = SplitSegment {
                    opening: late.decl,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                };
                let names = ast.symbols();
                let result = NamespaceLookupAt::lookup_split_namespace_at(
                    ast,
                    sm,
                    &[moved],
                    names.intern("acme"),
                    &[],
                    (site, directive),
                    (&[names.intern("legacy")], false),
                );
                assert!(matches!(result, Err(NsViewError::Unanswerable(_))), "{result:?}");
            });
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Produces `pch` from `header` with the producer's namespace layout
    /// recorded or declined (`Args::no_ns_layout`, which has no command
    /// line spelling), and returns the snapshot's bytes.
    fn produce_pch_layout(header: &str, pch: &str, flags: &[&str], ns_layout: bool) -> Vec<u8> {
        use super::Capture;
        use crate::SharedWriter;

        let words = [
            &["-std=c++20", "-fkiln-pp-record"][..],
            flags,
            &["-x", "c++-header", header, "-o", pch],
        ]
        .concat()
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
        let mut args = crate::args::Args::parse_as("kiln++", &words);
        args.no_ns_layout = !ns_layout;
        let drv_sm = SourceManager::new();
        let diag_opts = crate::diag_options(&args);
        let err = Capture::default();
        let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err.clone()), None);
        let tc = crate::toolchain_of(&args, &drv);
        let inputs: Vec<&crate::args::Input> = args.inputs.iter().collect();
        let mut io = crate::Io {
            stdout: Box::new(Capture::default()),
            stderr: SharedWriter::new(err.clone()),
            stdin: Box::new(std::io::empty()),
        };
        let errors = crate::pch::produce(&args, &tc, &inputs, inputs.len(), &diag_opts, &mut io);
        assert_eq!(errors, 0, "{}", err.text());
        std::fs::read(pch).unwrap()
    }

    /// WP-5457: the layout is never carried by a snapshot and the decline
    /// is the consumer's own. A snapshot is the same bytes whether its
    /// producer recorded the layout or declined it; a consumer that
    /// declines refuses every view with `LayoutNotRecorded` whatever the
    /// producer did; a consumer that keeps the option answers as it did
    /// before the option existed (a consumer never begins a layout, so its
    /// views have no layout evidence) whatever the producer did.
    #[test]
    fn the_layout_option_is_the_consumers_own_across_a_pch() {
        use kiln_ast::ns_lookup::{
            NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, resolve_ns_path,
        };

        let d = std::env::temp_dir().join(format!("kiln-wp5457-pch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (header, pch, source) = (d.join("prefix.h"), d.join("prefix.pch"), d.join("use.cpp"));
        std::fs::write(
            &header,
            "#define LIB_NS lib\nnamespace LIB_NS { inline namespace v1 { int f(); } }\n",
        )
        .unwrap();
        std::fs::write(&source, "namespace app { using namespace lib; int g() { return f(); } }\n")
            .unwrap();
        let (header, pch, source) =
            (header.to_str().unwrap(), pch.to_str().unwrap(), source.to_str().unwrap());
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let flags =
                [compat, "-fkiln-decl-extents", "-fkiln-written-refs", "-fkiln-pch-snapshot"];
            let declined_bytes = produce_pch_layout(header, pch, &flags, false);
            let recorded_bytes = produce_pch_layout(header, pch, &flags, true);
            assert!(declined_bytes == recorded_bytes, "the producer's layout reached the snapshot");
            // Each consumer, over the same snapshot (the bytes are equal, so
            // the producer's choice cannot reach it).
            let answers = |ns_layout| {
                with_restored_pch_layout(pch, source, &flags, ns_layout, |sm, _, ast, _| {
                    let cf = NsCounterfactual::NONE;
                    let lib = ast.symbols().get("lib").unwrap();
                    let mac = ast.symbols().intern("LIB_NS");
                    let app = ast
                        .namespace_defs()
                        .find(|n| !sm.is_snapshot_prefix_loc(n.namespace_kw))
                        .unwrap()
                        .namespace_kw;
                    (
                        ast.written_refs.ns_layout_declined(),
                        ast.macro_state_at_checked(mac, app),
                        NamespaceLookupAt::new(ast, sm, &cf).err(),
                        resolve_ns_path(ast, &cf, NsRef::Real(ast.tu), &[lib]).map(|r| r.is_some()),
                    )
                })
            };
            let (declined, state, view, path) = answers(false);
            assert!(declined);
            assert_eq!(state, Err(NsViewError::LayoutNotRecorded));
            assert_eq!(view, Some(NsViewError::LayoutNotRecorded));
            assert_eq!(path, Err(NsViewError::LayoutNotRecorded));
            // Pinned (WP-5457): the default consumer has no layout today.
            let (declined, state, view, path) = answers(true);
            assert!(!declined);
            assert_eq!(state, Ok(None));
            assert_eq!(view, None);
            assert_eq!(path, Ok(true));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn instantiation_verdict_observes_only_suffix_owners_after_native_pch_restore() {
        use kiln_ast::written_refs::{InstantiationStatus, InstantiationUnknown, RefRole};

        use super::Capture;

        let d = std::env::temp_dir().join(format!("kiln-wp5265-pch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (header, pch, source) = (d.join("pattern.h"), d.join("pattern.pch"), d.join("use.cpp"));
        std::fs::write(
            &header,
            "template<class T> bool f(T x) { return x == x; }\ntemplate<class T> bool split(T);\ntemplate<class T> struct C;\n",
        )
        .unwrap();
        std::fs::write(
            &source,
            "template<class T> bool split(T x) { return x != x; }\n\
            template<class T> T unused(T x) { return x - x; }\n\
            template<class T> T used(T x) { return x + x; }\n\
            template<class T> struct C { T m(T x) { return x % x; } };\n\
            template<class T> T suppressed(T x) { return x * x; }\n\
            extern template int suppressed<int>(int);\n\
            template<class T> T branch(T x) { if constexpr (sizeof(T) > 10) return x / x; else return x; }\n\
            int result = used(42); bool prefix_use = f(42); int taken = branch(1);\n",
        )
        .unwrap();
        let (header, pch, source) =
            (header.to_str().unwrap(), pch.to_str().unwrap(), source.to_str().unwrap());
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let flags = [compat, "-fkiln-written-ref-keys", "-fkiln-pch-snapshot"];
            let err = Capture::default();
            let rc = crate::run_as(
                "kiln++",
                &[
                    &["-std=c++20", "-fkiln-pp-record"][..],
                    &flags,
                    &["-x", "c++-header", header, "-o", pch],
                ]
                .concat()
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>(),
                crate::Io {
                    stdout: Box::new(Capture::default()),
                    stderr: crate::SharedWriter::new(err.clone()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(rc, 0, "{}", err.text());
            with_restored_pch(pch, source, &flags, |sm, _, ast, _| {
                let refs = &ast.written_refs;
                let index = refs.selection_coverage_index(ast, sm);
                let artifact = InstantiationStatus::Unknown(InstantiationUnknown::Artifact);
                for (op, status) in [
                    ("==", artifact),
                    ("!=", artifact),
                    ("%", artifact),
                    ("*", InstantiationStatus::Unknown(InstantiationUnknown::ExternDeclaration)),
                    ("/", InstantiationStatus::Instantiated { resolved: false, discarded: true }),
                    ("-", InstantiationStatus::NeverInstantiated),
                    ("+", InstantiationStatus::Instantiated { resolved: true, discarded: false }),
                ] {
                    let (site, row) = refs
                        .iter()
                        .find(|(_, row)| {
                            row.role == RefRole::Operator && sm.span_text(row.range) == Some(op)
                        })
                        .unwrap();
                    assert_eq!(sm.is_snapshot_prefix_loc(row.range.lo), op == "==");
                    let result = refs.instantiation_verdict(ast, &index, site);
                    assert!(result.pattern.is_some());
                    assert_eq!(result.status, status, "{compat} {op}");
                }
                assert!(refs.instantiation_verdict_faults(ast, &index).is_empty());
            });
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    fn with_restored_pch<R>(
        pch_s: &str,
        use_s: &str,
        flags: &[&str],
        inspect: impl FnOnce(
            &SourceManager,
            &kiln_lex::Interner,
            &kiln_ast::Ast,
            &kiln_pp::PpRecord,
        ) -> R,
    ) -> R {
        with_restored_pch_layout(pch_s, use_s, flags, true, inspect)
    }

    /// WP-5787: whether a variable is plain (spec/ast.md §25.8) is computed
    /// by the unit that asks: the same answers with the header restored
    /// from a snapshot, which holds none, as with it included as text. The
    /// producer's option makes no difference.
    #[test]
    fn static_plain_survives_real_pch_restore() {
        use super::Capture;
        use crate::SharedWriter;
        use crate::front_end::{FrontEndOptions, run_front_end};

        const FACTS: &str = "-fkiln-static-init-facts";
        fn words(ast: &kiln_ast::Ast) -> Vec<String> {
            let word = |d| {
                let fact = ast.static_init_fact(d)?;
                if ast.decls.var(d)?.init.is_none()
                    && (!ast.is_var_definition(d)
                        || ast
                            .redecls_of(d)
                            .any(|r| ast.decls.var(r).is_some_and(|v| v.init.is_some())))
                {
                    return None;
                }
                let name = ast.symbols().as_str(ast.decls.get(d).name().as_ident()?).to_owned();
                Some(format!("{name} {} {}", fact.init.name(), fact.plain.name()))
            };
            ast.decls.ids().filter_map(word).collect()
        }

        let d = std::env::temp_dir().join(format!("kiln-wp5787-pch-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let pch = d.join("carried.pch").to_str().unwrap().to_owned();
        let programs = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/static_init_plain");
        let mut pairs = vec![["h", "cpp"].map(|ext| format!("{programs}/carried.{ext}"))];
        // A pragma of the header counts for the unit.
        for (i, pragma) in ["#pragma weak nowhere", "#pragma nosuch"].into_iter().enumerate() {
            let pair = ["h", "cpp"].map(|e| d.join(format!("p{i}.{e}")).to_str().unwrap().into());
            std::fs::write(&pair[0], format!("extern int x;\n{pragma}\n")).unwrap();
            std::fs::write(&pair[1], "int *to_x = &x;\n").unwrap();
            pairs.push(pair);
        }
        for (compat, [header, source]) in ["-fclang-compat=19", "-fclang-compat=22"]
            .into_iter()
            .flat_map(|c| pairs.iter().map(move |p| (c, p.clone())))
        {
            let cl = ["-std=c++20", "-fsyntax-only", "-w", compat, FACTS, "-include"];
            let cl: Vec<String> =
                cl.iter().chain(&[&*header, &source]).map(|&a| a.into()).collect();
            let text = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| words(fe.ast));
            let text = text.unwrap().value.unwrap();
            let carried = header.ends_with("carried.h");
            let only = &["to_x constant other"][..];
            let all = &[
                "m constant yes",
                "n dynamic overflow",
                "v early-static non_finite",
                "to_later constant other",
                "to_lost constant other",
                "to_lost_template constant other",
                "to_kept constant yes",
            ][..];
            for want in if carried { all } else { only } {
                assert!(text.iter().any(|w| w == want), "{want}: {text:?}");
            }
            for producer in [&[][..], &[FACTS]] {
                let cl = ["-std=c++20", "-fkiln-pp-record", "-w", compat, "-fkiln-pch-snapshot"];
                let cl = [&cl[..], producer, &["-x", "c++-header", &header, "-o", &pch]].concat();
                let err = Capture::default();
                let rc = crate::run_as(
                    "kiln++",
                    &cl.into_iter().map(String::from).collect::<Vec<_>>(),
                    crate::Io {
                        stdout: Box::new(Capture::default()),
                        stderr: SharedWriter::new(err.clone()),
                        stdin: Box::new(std::io::empty()),
                    },
                );
                assert_eq!(rc, 0, "{}", err.text());
                let flags = ["-w", compat, "-fkiln-pch-snapshot", FACTS];
                let restored = with_restored_pch(&pch, &source, &flags, |_, _, ast, _| words(ast));
                assert_eq!(restored, text, "{compat} {producer:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Produces the declaration image `pcm` of the module interface
    /// `interface` (`--precompile -fkiln-bmi-image`, with written references
    /// and declaration extents, so a producer that keeps the option begins
    /// its namespace layout) with the producer's layout recorded or declined
    /// (`Args::no_ns_layout`, which has no command line spelling), and
    /// returns the image's bytes.
    fn produce_image_layout(interface: &str, pcm: &str, ns_layout: bool) -> Vec<u8> {
        use super::Capture;
        use crate::SharedWriter;

        let words = [
            "-std=c++20",
            "-fkiln-written-refs",
            "-fkiln-decl-extents",
            "-fkiln-bmi-image",
            "--precompile",
            interface,
            "-o",
            pcm,
        ]
        .map(String::from);
        let mut args = crate::args::Args::parse_as("kiln++", &words);
        args.no_ns_layout = !ns_layout;
        let drv_sm = SourceManager::new();
        let diag_opts = crate::diag_options(&args);
        let err = Capture::default();
        let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err.clone()), None);
        let tc = crate::toolchain_of(&args, &drv);
        let inputs: Vec<&crate::args::Input> = args.inputs.iter().collect();
        drop(drv);
        let mut io = crate::Io {
            stdout: Box::new(Capture::default()),
            stderr: SharedWriter::new(err.clone()),
            stdin: Box::new(std::io::empty()),
        };
        let rc = crate::run_jobs(&args, &tc, inputs, &diag_opts, &mut io);
        assert_eq!(rc, 0, "{}", err.text());
        std::fs::read(pcm).unwrap()
    }

    /// WP-5457: a declaration image never carries the layout and the
    /// decline is the importer's own. The image is the same bytes whether
    /// its producer recorded the layout or declined it. An importer that
    /// declines refuses every view with `LayoutNotRecorded`, whatever the
    /// producer did; one that keeps the option answers as an importer did
    /// before the option existed (the import abandons its layout, so its
    /// views have no layout evidence), whatever the producer did.
    #[test]
    fn the_layout_option_is_the_importers_own_across_an_image() {
        use kiln_ast::ns_lookup::{
            NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, resolve_ns_path,
        };

        use crate::front_end::{FrontEndOptions, run_front_end};

        let d = std::env::temp_dir().join(format!("kiln-wp5457-image-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (interface, pcm, source) = (d.join("m.cppm"), d.join("m.pcm"), d.join("u.cpp"));
        std::fs::write(
            &interface,
            "export module m;\n#define M_NS m\nexport namespace M_NS { int h(); }\n",
        )
        .unwrap();
        std::fs::write(
            &source,
            "import m;\n#define A_NS a\nnamespace A_NS { int g(); }\nint u = a::g() + m::h();\n",
        )
        .unwrap();
        let (interface, pcm, source) =
            (interface.to_str().unwrap(), pcm.to_str().unwrap(), source.to_str().unwrap());
        let module = format!("-fmodule-file=m={pcm}");
        // Each importer, over the image on disk.
        let answers = |ns_layout| {
            let opts = FrontEndOptions {
                written_refs: true,
                decl_extents: true,
                ns_layout,
                ..FrontEndOptions::default()
            };
            let words = ["-std=c++20", "-fsyntax-only", "-fkiln-bmi-image", &module, source]
                .map(String::from);
            let report = run_front_end("kiln++", &words, opts, |fe| {
                let ast = fe.ast;
                let cf = NsCounterfactual::NONE;
                let a = ast.symbols().get("a").unwrap();
                let mac = ast.symbols().intern("A_NS");
                let at = fe.sm.loc(fe.main_file.unwrap(), 0);
                (
                    ast.written_refs.ns_layout_declined(),
                    ast.macro_state_at_checked(mac, at),
                    NamespaceLookupAt::new(ast, fe.sm, &cf).err(),
                    resolve_ns_path(ast, &cf, NsRef::Real(ast.tu), &[a]).map(|r| r.is_some()),
                )
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
            report.value.expect("no translation unit")
        };
        let mut images = Vec::new();
        for producer_layout in [true, false] {
            images.push(produce_image_layout(interface, pcm, producer_layout));
            let (declined, state, view, path) = answers(false);
            assert!(declined, "producer layout {producer_layout}");
            assert_eq!(state, Err(NsViewError::LayoutNotRecorded));
            assert_eq!(view, Some(NsViewError::LayoutNotRecorded));
            assert_eq!(path, Err(NsViewError::LayoutNotRecorded));
            // Pinned (WP-5457): the default importer abandons its layout
            // today; its views build and answer without layout evidence.
            let (declined, state, view, path) = answers(true);
            assert!(!declined, "producer layout {producer_layout}");
            assert_eq!(state, Ok(None));
            assert_eq!(view, None);
            assert_eq!(path, Ok(true));
        }
        assert!(images[0] == images[1], "the producer's layout reached the image");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// [`with_restored_pch`] with the consumer's namespace layout recorded
    /// or declined (`Args::no_ns_layout`, WP-5457).
    fn with_restored_pch_layout<R>(
        pch_s: &str,
        use_s: &str,
        flags: &[&str],
        ns_layout: bool,
        inspect: impl FnOnce(
            &SourceManager,
            &kiln_lex::Interner,
            &kiln_ast::Ast,
            &kiln_pp::PpRecord,
        ) -> R,
    ) -> R {
        use super::{Capture, open};
        use crate::SharedWriter;

        let mut args = crate::args::Args::parse_as(
            "kiln++",
            &[
                &["-std=c++20", "-fkiln-pp-record"][..],
                flags,
                &["-fsyntax-only", "-include-pch", pch_s, use_s],
            ]
            .concat()
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>(),
        );
        args.no_ns_layout = !ns_layout;
        let drv_sm = SourceManager::new();
        let diag_opts = crate::diag_options(&args);
        let err_cap = Capture::default();
        let drv = crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        let tc = crate::toolchain_of(&args, &drv);
        let std = crate::input_std(&args, crate::args::Lang::Cxx).unwrap();
        let in_refs: Vec<&crate::args::Input> = args.inputs.iter().collect();
        let args = crate::pch::consumer(
            &args,
            &tc,
            &in_refs,
            &diag_opts,
            &SharedWriter::new(err_cap.clone()),
        )
        .expect("pch consumer")
        .expect("pch args");
        let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");
        let (sm, interner, mut restore) = open(snap).expect("open snapshot");
        let mut engine =
            crate::make_engine(&sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
        engine.snap_restore(&mut restore.reader).expect("restore diag engine");
        let sjob = crate::syntax_cmd::SyntaxJob(crate::pp_cmd::Job {
            args: &args,
            toolchain: &tc,
            std,
            path: use_s,
            stdin_text: None,
            diag_opts: &diag_opts,
            stderr: SharedWriter::new(err_cap.clone()),
            asm: false,
        });
        let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
        let target = sjob.target(&engine).expect("target");
        let (sema, pp, _deps, popts) = sjob
            .0
            .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                sjob.parse_options()
            })
            .expect("restore_front");
        let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "{}", err_cap.text());
        inspect(&sm, &interner, &tu.ast, pp.record().expect("recording"))
    }

    /// WP-5218: a diagnostic note referencing a declaration restored from a
    /// real `.pch` snapshot resolves to the PCH header's real `FileId`,
    /// physical path, and exact 0-based byte offset (even after `#line` inside
    /// the PCH header), at both `-fclang-compat=19` and `-fclang-compat=22`;
    /// when a lazy PCH buffer's source text is unavailable, `Physical::NoLocation`
    /// is returned instead of a bogus offset.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "builds and restores real PCH snapshots at compat 19 and 22"
    )]
    fn pch_restored_decl_note_resolves_physical_location() {
        use kiln_diag::{Level, MemorySink, Physical, diag_records, physical_loc};

        use super::{Capture, open};
        use crate::SharedWriter;

        for compat in [19u32, 22] {
            let d = std::env::temp_dir()
                .join(format!("kiln-wp5218-pch-phys-c{compat}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            let h_path = d.join("pch_hdr.h");
            let pch_path = d.join("pch_hdr.pch");
            let use_path = d.join("use.cpp");
            let h_src = "\
#line 500 \"virtual_pch.h\"
void pch_takes_int(int x);
";
            let use_src = "\
void caller() {
    pch_takes_int(\"bad\");
}
";
            std::fs::write(&h_path, h_src).unwrap();
            std::fs::write(&use_path, use_src).unwrap();

            let h_s = h_path.to_str().unwrap().to_owned();
            let pch_s = pch_path.to_str().unwrap().to_owned();
            let use_s = use_path.to_str().unwrap().to_owned();
            let compat_flag = format!("-fclang-compat={compat}");

            let prod_err = Capture::default();
            let prod_rc = crate::run_as(
                "kiln++",
                &[
                    "-std=c++20".into(),
                    compat_flag.clone(),
                    "-x".into(),
                    "c++-header".into(),
                    h_s.clone(),
                    "-o".into(),
                    pch_s.clone(),
                ],
                crate::Io {
                    stdout: Box::new(Capture::default()),
                    stderr: SharedWriter::new(prod_err.clone()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(prod_rc, 0, "c{compat}: {}", prod_err.text());

            let args = crate::args::Args::parse_as(
                "kiln++",
                &[
                    "-std=c++20".into(),
                    compat_flag,
                    "-fsyntax-only".into(),
                    "-include-pch".into(),
                    pch_s,
                    use_s.clone(),
                ],
            );
            let drv_sm = SourceManager::new();
            let diag_opts = crate::diag_options(&args);
            let err_cap = Capture::default();
            let drv =
                crate::make_engine(&drv_sm, &diag_opts, SharedWriter::new(err_cap.clone()), None);
            let tc = crate::toolchain_of(&args, &drv);
            let std = crate::input_std(&args, crate::args::Lang::Cxx).unwrap();
            let in_refs: Vec<&crate::args::Input> = args.inputs.iter().collect();
            let args = crate::pch::consumer(
                &args,
                &tc,
                &in_refs,
                &diag_opts,
                &SharedWriter::new(err_cap.clone()),
            )
            .expect("pch consumer")
            .expect("pch args");
            let snap = args.pch.snapshot_use.as_ref().expect("snapshot must match consumer flags");

            let (sm, interner, mut restore) = open(snap).expect("open snapshot");
            let mem = MemorySink::new();
            let mut engine = DiagEngine::new(&sm, &diag_opts, mem.clone());
            engine.snap_restore(&mut restore.reader).expect("restore diag engine");
            let sjob = crate::syntax_cmd::SyntaxJob(crate::pp_cmd::Job {
                args: &args,
                toolchain: &tc,
                std,
                path: &use_s,
                stdin_text: None,
                diag_opts: &diag_opts,
                stderr: SharedWriter::new(err_cap.clone()),
                asm: false,
            });
            let inputs = sjob.0.pp_inputs(&sm, &engine).expect("pp inputs");
            let target = sjob.target(&engine).expect("target");
            let (sema, pp, _deps, popts) = sjob
                .0
                .restore_front(&sm, &engine, &interner, inputs, &mut restore, &target, || {
                    sjob.parse_options()
                })
                .expect("restore_front");
            let _ = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);

            let raw = mem.take();
            let recs = diag_records(&sm, &diag_opts, &raw);
            let err = recs
                .iter()
                .find(|r| r.level == Level::Error)
                .unwrap_or_else(|| panic!("c{compat}: expected call error: {recs:#?}"));
            let use_fid = sm
                .file_ids()
                .find(|&f| sm.file_name(f).ends_with("use.cpp"))
                .expect("use.cpp FileId");
            let hdr_fid = sm
                .file_ids()
                .find(|&f| sm.file_name(f).ends_with("pch_hdr.h"))
                .expect("pch_hdr.h FileId");

            let err_loc = err.physical.loc().expect("known error loc");
            assert_eq!(err_loc.file, use_fid, "c{compat}");
            assert_eq!(
                err_loc.offset,
                u32::try_from(use_src.find("pch_takes_int(\"bad\")").unwrap()).unwrap(),
                "c{compat}"
            );

            let note = err
                .notes
                .iter()
                .find(|n| n.message.contains("candidate function not viable"))
                .unwrap_or_else(|| panic!("c{compat}: missing candidate note: {:#?}", err.notes));
            assert_eq!(note.location.as_ref().unwrap().presumed_file, "virtual_pch.h");
            assert_eq!(note.location.as_ref().unwrap().line, 500);
            let note_loc = note.physical.loc().expect("known PCH note loc");
            assert_eq!(note_loc.file, hdr_fid, "c{compat}");
            assert!(note_loc.path.ends_with("pch_hdr.h"), "c{compat}: {}", note_loc.path);
            assert_eq!(
                note_loc.offset,
                u32::try_from(h_src.find("pch_takes_int(int x)").unwrap()).unwrap(),
                "c{compat}"
            );

            // Also confirm unavailable lazy PCH buffer resolves to Physical::NoLocation.
            let stale_path = d.join("stale_pch.h");
            let (old, new) = ("int f(int a);\n", "int f(int b);\n");
            std::fs::write(&stale_path, new).unwrap();
            let sm_stale = SourceManager::new();
            let LazyFile::Added(stale_fid) = sm_stale.add_lazy_file(
                "stale_pch.h",
                &stale_path,
                u32::try_from(old.len()).unwrap(),
                content_hash(old.as_bytes()),
                None,
            ) else {
                panic!("expected Added");
            };
            assert_eq!(physical_loc(&sm_stale, sm_stale.loc(stale_fid, 4)), Physical::NoLocation);

            let _ = std::fs::remove_dir_all(&d);
        }
    }
}

#[cfg(test)]
#[path = "pch_record_carry_tests.rs"]
mod record_carry_tests;
