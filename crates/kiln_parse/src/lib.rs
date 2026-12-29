//! Recursive-descent C++26 parser driving semantic analysis.
//!
//! See `docs/ARCHITECTURE.md` and `spec/parse.md` for the contract
//! this crate implements. The parser owns the grammar and the token
//! stream; [`kiln_sema::Sema`] owns scopes, lookup and the typed AST
//! (clang's Parser/Sema split).
#![forbid(unsafe_code)]

mod asm;
mod attr;
mod attr_availability;
mod attr_pragma;
mod class;
pub mod clause_extent;
mod consteval_block;
mod contracts;
mod decl;
mod designator;
mod expr;
mod expr_extents;
mod extents;
pub mod fixed_names;
mod fp_pragma;
pub mod keywords;
mod lambda;
mod loop_hint;
mod modules;
mod new_delete;
mod parser;
mod pragma;
mod reflect;
mod stmt;
mod stmt_extents;
mod templ;
mod tentative;
pub mod token_table;
pub mod tokens;
mod written_refs;

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::mem::MemReport;
use kiln_ast::types::{TypeContext, TypeOptions};
use kiln_diag::DiagEngine;
use kiln_lex::Std;
use kiln_lex::literal::{EncodingParams, LiteralOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_sema::{Budget, Oven, ProfileLevel, Sema};
use kiln_source::activity::{self, Phase};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

pub use designator::{
    DesignatorError, DesignatorOptions, DesignatorSession, with_designator_session,
};
pub use expr_extents::ExprExtents;
pub use kiln_ast::assoc::{
    AssocIncompleteReason, AssocIncompleteReasons, AssocSet, associated_entities,
    associated_entities_with_bringers,
};
pub use kiln_ast::odr_uses::{
    OdrUnknown, OdrUse, OdrUseKind, OdrUseKinds, OdrUseState, OdrWitness,
};
pub use kiln_ast::side_effects::has_side_effects;
pub use kiln_ast::visibility::{Visibility, VisibilityOptions, visibility};
pub use kiln_sema::session::{
    CancelToken, CharUnit, Entity, Entry, EntryError, EnumValue, EvalSession, Field, FieldKind,
    FloatKind, InfoKind, InfoValue, IntValue, KeptMemory, MemberPointerValue, OpenError, PathStep,
    PointerBase, PointerValue, RecordValue, RunBudget, RunError, RunReport, RunValue,
    UNCAUGHT_SCALARS, ValueError, ValueTree,
};
pub use kiln_sema::{HostCalls, HostError, HostOut};
pub use parser::{PExpr, Parser};
#[doc(hidden)]
pub use pragma::wrap_differential_parse_pragmas;
pub use stmt_extents::StmtExtents;
pub use tentative::TypeIdContext;
pub use token_table::{TokenRow, TokenTable};
pub use tokens::{Event, LoopHintInfo, TokenSource};

/// Options for [`parse_file`], [`parse_tu`] and [`parse_preprocessed`].
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct ParseOptions {
    /// The language standard (in C mode, the C++ standard sharing C's
    /// lexical rules; see [`Self::c`]).
    pub std: Std,
    /// The C standard when the input is C; `None` is C++
    /// ([`kiln_sema::Sema::c`]; spec/driver.md "Language mode").
    pub c: Option<kiln_lex::CStd>,
    /// Keep every token of the translation unit instead of a sliding
    /// window (the pre-WP-055 whole-file buffer; for measurements only).
    pub keep_tokens: bool,
    /// C++ exceptions are enabled (`-f[no-]exceptions`): `throw` is
    /// an error otherwise ([except], clang's `err_exceptions_disabled`).
    pub exceptions: bool,
    /// Run-time type information is enabled (`-f[no-]rtti`): `typeid`
    /// is an error otherwise (clang's `err_no_typeid_with_fno_rtti`).
    pub rtti: bool,
    /// `-f[no-]access-control` ([`kiln_sema::Sema::access_control`]).
    pub access_control: bool,
    /// A GNU dialect (`-std=gnu++NN`, [`kiln_sema::Sema::gnu`]).
    pub gnu: bool,
    /// GNU89 inline semantics in C ([`kiln_sema::Sema::gnu89_inline`]).
    pub gnu89_inline: bool,
    /// `-ftemplate-depth=` / `-ftemplate-backtrace-limit=`.
    pub inst_limits: kiln_sema::templ::stack::InstLimits,
    /// `-fkiln-instantiation-report[=all|json]`.
    pub inst_report: kiln_sema::templ::report::ReportFormat,
    /// `-freflection` (P2996 spike): `^^`, type splices and the kiln
    /// reflection intrinsics ([`kiln_sema::Sema::reflection`]).
    pub reflection: bool,
    /// `-fcoro-aligned-allocation` ([`kiln_sema::Sema::coro_aligned_allocation`]).
    pub coro_aligned_allocation: bool,
    /// `-flax-vector-conversions=` ([`kiln_sema::Sema::lax_vector_conversions`]).
    pub lax_vector_conversions: kiln_sema::LaxVectorConversions,
    /// `-fclang-compat=<major>`: the clang release whose spellings kiln
    /// reproduces where they differ (spec/pp.md "clang compatibility
    /// level"; [`kiln_sema::Sema::clang_compat`]).
    pub clang_compat: u32,
    /// [`kiln_sema::Sema::cf_protection_branch`].
    pub cf_protection_branch: bool,
    /// GCC's implicit library builtins (`-stdlib=libstdc++`;
    /// [`kiln_sema::Sema::gnu_lib_builtins`]).
    pub gnu_lib_builtins: bool,
    /// `-fno-builtin` / `-ffreestanding` ([`kiln_sema::Sema::no_builtin`]).
    pub no_builtin: bool,
    /// The `-fno-builtin-<name>` names ([`kiln_sema::Sema::no_builtin_fns`]).
    pub no_builtin_fns: Vec<String>,
    /// `-ffreestanding` ([`kiln_sema::Sema::freestanding`]).
    pub freestanding: bool,
    /// `-f[no-]sized-deallocation` ([`kiln_sema::Sema::sized_deallocation`]).
    pub sized_deallocation: bool,
    /// Aligned allocation ([`kiln_sema::Sema::aligned_allocation`]).
    pub aligned_allocation: bool,
    /// `-f[no-]short-enums` ([`kiln_sema::Sema::short_enums`]).
    pub short_enums: bool,
    /// `-f[no-]char8_t` ([`kiln_sema::Sema::char8`]; `None`: by `std`).
    pub char8: Option<bool>,
    /// The command line's FP semantics ([`kiln_sema::Sema::fp`]).
    pub fp: kiln_ast::fp::FpOptions,
    /// `-ffp-eval-method=` was given
    /// ([`kiln_sema::Sema::fp_eval_on_command_line`]).
    pub fp_eval_on_command_line: bool,
    /// `-fcomplex-arithmetic=promoted` is in effect
    /// ([`kiln_sema::Sema::complex_promoted`]).
    pub complex_promoted: bool,
    /// The `AArch64` `sve` target feature (`-march=armv8-a+sve`;
    /// [`kiln_sema::Sema::sve`]).
    pub sve: bool,
    /// `-msve-vector-bits=N` ([`kiln_sema::Sema::sve_vector_bits`]).
    pub sve_vector_bits: Option<u32>,
    /// The target's platform of clang's `availability` attribute and its
    /// version ([`kiln_ast::Ast::availability_target`]).
    pub availability_target: Option<(&'static str, kiln_ast::availability::Version)>,
    /// The `AArch64` CPU names ([`kiln_sema::Sema::aarch64_cpu_valid`]).
    pub aarch64_cpu_valid: fn(&str, bool) -> bool,
    /// The `AArch64` module features ([`kiln_sema::Sema::target_features`]).
    pub target_features: Vec<String>,
    /// The x86-64 module features ([`kiln_sema::Sema::x86_features`]).
    pub x86_features: Vec<String>,
    /// The `target("...")` parser ([`kiln_sema::Sema::target_attr_features`]).
    pub target_attr_features: fn(&str, &[String], bool) -> Vec<String>,
    /// `-fkiln-dump-cfg` ([`kiln_sema::Sema::cfg_dump`]).
    pub cfg_dump: bool,
    /// Record the written-reference table (`-fkiln-dump-written-refs`;
    /// spec/ast.md §18): off by default.
    pub written_refs: bool,
    /// Record the substitution keys of the written-reference table
    /// (`-fkiln-written-ref-keys`; spec/ast.md §18.14): off by default,
    /// effective only with `written_refs`.
    pub written_ref_keys: bool,
    /// Record the lookup-time marks of the written-reference table
    /// (`-fkiln-written-ref-marks`; spec/ast.md §18.17): off by default,
    /// effective only with `written_refs`.
    pub written_ref_marks: bool,
    /// The choice made by a completion that no type names keeps no place
    /// of its own (`Sema::completing_at`; the hidden
    /// `-fkiln-omit-completion-places-for-testing`, spec/driver.md): off
    /// by default.
    pub omit_completion_places: bool,
    /// What the use graph of the discarded-only marks does
    /// (spec/ast.md §18.14.14): marks by default; the hidden driver
    /// switches turn it off or run a pass of the two-pass check.
    pub discard_check: kiln_sema::DiscardCheck,
    /// Record the static-initialization facts (`-fkiln-static-init-facts`;
    /// spec/ast.md §25): off by default.
    pub static_init_facts: bool,
    /// Record the function-name span table (`-fkiln-fn-names`,
    /// `-fkiln-dump-fn-names`; spec/ast.md §24): off by default.
    pub fn_names: bool,
    /// Self-check every function-name record (`KILN_FN_NAMES_VERIFY`,
    /// spec/ast.md §24.7); implies [`Self::fn_names`].
    pub fn_names_verify: bool,
    /// Record the per-entity odr-use records (`-fkiln-odr-uses`,
    /// `-fkiln-dump-odr-uses`; spec/ast.md §29.6): off by default.
    pub odr_uses: bool,
    /// Record, for each instantiation queued for the end of the unit, the
    /// chain of frames that requested it, so a diagnostic in the
    /// end-of-unit drain reports its frames out to the outermost use
    /// (spec/diag.md §10.6, WP-5447): off by default.
    pub drain_inst_chains: bool,
    /// Record the declaration-extent table (`-fkiln-decl-extents`,
    /// `-fkiln-dump-decl-extents`; spec/ast.md §19): off by default.
    pub decl_extents: bool,
    /// Record the namespace layout, the source evidence of the namespace
    /// views ([`kiln_ast::ns_lookup`], spec/ast.md §4.3.1), when
    /// [`Self::written_refs`] and [`Self::decl_extents`] are both on: on
    /// by default. Off declines it (WP-5457): nothing of the layout is
    /// started or recorded (no directive sites, no macro history), the
    /// other tables are recorded as before, and the unit is marked
    /// declined (`WrittenRefs::ns_layout_declined`), so every namespace
    /// view refuses with `NsViewError::LayoutNotRecorded`. No
    /// command-line flag.
    pub ns_layout: bool,
    /// Check the declaration-order contract at the end of the unit
    /// (`KILN_DECL_ORDER_VERIFY`, spec/ast.md §4.6); implies
    /// [`Self::decl_extents`].
    pub decl_order_verify: bool,
    /// Check the lexical lists at the end of the unit
    /// (`KILN_VERIFY_LEXICAL_LISTS`, spec/ast.md §6.1).
    pub verify_lexical_lists: bool,
    /// The class the overlay of the lexical lists leaves out
    /// (`KILN_FAULT_LEXICAL_LISTS`; a test hook).
    pub fault_lexical_lists: Option<String>,
    /// Check the held-variable contract at the end of a unit without
    /// errors (`KILN_VERIFY_HELD_VARS`, spec/ast.md §5.1).
    pub verify_held_vars: bool,
    /// Record the clause-extent table (`-fkiln-clause-extents`; spec/ast.md
    /// §27, WP-3703): off by default.
    pub clause_extents: bool,
    /// Record the token table ([`ParsedTu::token_table`], spec/parse.md
    /// §2.6): every token the preprocessor delivers. Off by default; no
    /// command-line flag (`FrontEndOptions::token_table` sets it).
    pub token_table: bool,
    /// In-place namespace token rewrites applied at the token-source push
    /// funnel ([`kiln_ast::ns_lookup::rename_rewrites`], spec/parse.md §2.7).
    /// Off (`None`) by default with zero overhead when unset.
    pub ns_token_rewrites: Option<Arc<kiln_ast::ns_lookup::NsTokenRewrites>>,
    /// `-fkiln-cfg-stats` ([`kiln_sema::Sema::cfg_stats`]).
    pub cfg_stats: bool,
    /// `-fkiln-cfg-max-elems=` ([`kiln_sema::Sema::cfg_max_elems`]).
    pub cfg_max_elems: usize,
    /// `-fpermissive` ([`kiln_sema::Sema::permissive`]).
    pub permissive: bool,
    /// GCC's `-f[no-]range-for-ext-temps`: whether the temporaries of a
    /// for-range-initializer persist until the end of the loop (P2718R0,
    /// [stmt.ranged]/1 and [class.temporary]/7); `None`: from C++23.
    pub range_for_ext_temps: Option<bool>,
    /// `-fcontract-evaluation-semantic=` ([`kiln_ast::Ast::contract_semantic`];
    /// spec/contracts.md §6).
    pub contract_semantic: kiln_ast::stmt::ContractSemantic,
    /// `-fcontracts-client-check=`, `-fcontracts-definition-check=`
    /// ([`kiln_sema::Sema::contract_checks`]).
    pub contract_checks: kiln_ast::stmt::ContractChecks,
    /// `-f[no-]contracts` ([`kiln_sema::Sema::contracts`]; `None`: by
    /// `std`).
    pub contracts: Option<bool>,
    /// No deduction pre-filters ([`kiln_sema::Sema::full_deduction`]; a
    /// test hook).
    #[doc(hidden)]
    pub full_deduction: bool,
    /// No redeclaration index ([`kiln_sema::Sema::full_redecl_scan`]; a
    /// test hook).
    #[doc(hidden)]
    pub full_redecl_scan: bool,
    /// Disable home-boundary checks in selection-attempt routing
    /// ([`kiln_sema::Sema::set_fault_no_boundary`]; a test hook).
    #[doc(hidden)]
    pub fault_no_boundary: bool,
    /// Skip the typedef/alias probe in `act_on_nns_component_use` in debug
    /// builds ([`kiln_sema::Sema::set_fault_skip_nns_probe`]; a test hook).
    #[doc(hidden)]
    pub fault_skip_nns_probe: bool,
    /// Record the main unit's constant results for a kind-2 module file
    /// ([`ParsedTu::carried`], spec/modules.md §11.11).
    pub record_carried: bool,
    /// Record the main unit's declaration image for a kind-2 module file
    /// ([`ParsedTu::image`], spec/modules.md §11.11 "Part 2a").
    pub record_image: bool,
    /// Count why the declaration image cannot carry each top-level
    /// declaration ([`ParsedTu::image_census`], spec/modules.md §11.11
    /// "Fallback census").
    pub image_census: bool,
    /// `-fkiln-verify-subst-failed`: at the end of the unit, check the
    /// silent-failure marks (`Sema::verify_subst_failed`, spec/ast.md
    /// §4.1) and report each violation as an error.
    pub verify_subst_failed: bool,
    /// At the end of the unit, check every written-reference range
    /// against the range contract (spec/ast.md §18.2.1, WP-3866;
    /// `KILN_VERIFY_WRITTEN_REFS=1`, `-fkiln-dump-written-refs`) and
    /// report each fault as an error. Effective only with `written_refs`.
    pub verify_written_refs: bool,
    /// At the end of the unit, check the odr-use records against every
    /// definition of the unit (V1 of `KILN_VERIFY_ODR_USES`, spec/ast.md
    /// §29.6.10; `-fkiln-dump-odr-uses`) and report each fault as an
    /// error. Implies [`Self::odr_uses`].
    pub verify_odr_uses: bool,
    /// The unit is a prefix ([`kiln_sema::Sema::tu_prefix`]): a header
    /// being precompiled, or the PCH producer's snapshot pass.
    pub prefix: bool,
    /// The main file is a header unit being built (spec/modules.md
    /// §11.6; [`kiln_sema::Sema::act_on_main_header_unit`]).
    pub header_unit: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        ParseOptions {
            std: Std::Cxx26,
            c: None,
            keep_tokens: false,
            record_carried: false,
            header_unit: false,
            record_image: false,
            image_census: false,
            verify_subst_failed: false,
            verify_written_refs: false,
            verify_odr_uses: false,
            prefix: false,
            exceptions: true,
            rtti: true,
            access_control: true,
            gnu: false,
            gnu89_inline: false,
            inst_limits: kiln_sema::templ::stack::InstLimits::default(),
            inst_report: kiln_sema::templ::report::ReportFormat::Off,
            reflection: false,
            coro_aligned_allocation: false,
            lax_vector_conversions: kiln_sema::LaxVectorConversions::All,
            clang_compat: 22,
            cf_protection_branch: false,
            gnu_lib_builtins: false,
            no_builtin: false,
            no_builtin_fns: Vec::new(),
            freestanding: false,
            sized_deallocation: true,
            aligned_allocation: true,
            short_enums: false,
            char8: None,
            fp: kiln_ast::fp::FpOptions::default(),
            fp_eval_on_command_line: false,
            complex_promoted: false,
            sve: false,
            sve_vector_bits: None,
            availability_target: None,
            aarch64_cpu_valid: |_, _| true,
            target_features: Vec::new(),
            x86_features: Vec::new(),
            target_attr_features: |_, _, _| Vec::new(),
            cfg_dump: false,
            written_refs: false,
            written_ref_keys: false,
            written_ref_marks: false,
            omit_completion_places: false,
            discard_check: kiln_sema::DiscardCheck::Marks,
            static_init_facts: false,
            fn_names: false,
            fn_names_verify: false,
            odr_uses: false,
            drain_inst_chains: false,
            decl_order_verify: false,
            verify_lexical_lists: false,
            fault_lexical_lists: None,
            verify_held_vars: false,
            decl_extents: false,
            ns_layout: true,
            clause_extents: false,
            token_table: false,
            ns_token_rewrites: None,
            cfg_stats: false,
            cfg_max_elems: kiln_sema::cfg::DEFAULT_MAX_ELEMS,
            permissive: false,
            range_for_ext_temps: None,
            contract_semantic: kiln_ast::stmt::ContractSemantic::Enforce,
            contract_checks: kiln_ast::stmt::ContractChecks::default(),
            contracts: None,
            full_deduction: false,
            full_redecl_scan: false,
            fault_no_boundary: false,
            fault_skip_nns_probe: false,
        }
    }
}

/// The literal-encoding parameters of `target`.
/// [`Sema::clang_constexpr_builtin`] from the preprocessor's
/// `__has_builtin` / `__has_constexpr_builtin` tables (WP-945).
fn clang_constexpr_builtin(name: &str, q: kiln_sema::BuiltinQuery) -> Option<bool> {
    use kiln_pp::FeatureQueries;
    let triple = if q.x86_64 { "x86_64-unknown-linux-gnu" } else { "aarch64-unknown-linux-gnu" };
    let gnu = [kiln_pp::FeatureFlag::GnuMode];
    let flags: &[kiln_pp::FeatureFlag] = if q.gnu { &gnu } else { &[] };
    let compat = if q.clang_compat < 22 {
        kiln_pp::ClangCompat::Clang19
    } else {
        kiln_pp::ClangCompat::Clang22
    };
    let f = kiln_pp::ClangFeatures::new(triple, q.std, flags)?.with_compat(compat);
    (f.has_builtin(name) != 0).then(|| f.has_constexpr_builtin(name))
}

fn encoding_params(target: &Target) -> EncodingParams {
    EncodingParams {
        char_signed: target.types.char_signed,
        wchar_bits: 32,
        wchar_signed: target.types.wchar_signed,
    }
}

/// Constant-evaluation settings of a translation unit: the driver's
/// `-fconstexpr-steps=`, `-fconstexpr-depth=`, `-fconstexpr-memory=`,
/// `-fconstexpr-backtrace-limit=`, `-fconstexpr-stats` and
/// `-fconstexpr-profile` (`spec/oven.md` "Integration", "Profile
/// counters").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConstexprLimits {
    /// The budget of each top-level evaluation.
    pub budget: Budget,
    /// Call frames a failure's backtrace shows (0: all).
    pub backtrace_limit: usize,
    /// What the Oven's profile records.
    pub profile: ProfileLevel,
    /// The evaluator's cost split is armed (`-fconstexpr-profile-split`).
    pub split: bool,
}

impl Default for ConstexprLimits {
    /// clang's defaults (steps 1048576, depth 512, backtrace 10) and
    /// kiln's 256 MiB memory budget.
    fn default() -> Self {
        ConstexprLimits {
            budget: Budget::default(),
            backtrace_limit: 10,
            profile: ProfileLevel::Off,
            split: false,
        }
    }
}

/// A parsed translation unit: its AST and the Oven that evaluated its
/// constant expressions (whose [`Oven::stats`] feed
/// `-fconstexpr-report=`).
#[derive(Debug)]
pub struct ParsedTu {
    /// The AST.
    pub ast: Ast,
    /// The TU's constant evaluator.
    pub oven: Oven,
    /// The template instantiation report (spec/sema-templates.md
    /// §11.3), empty unless [`ParseOptions::inst_report`] asked for it.
    pub inst_report: String,
    /// The path and the text of the discarded-only marks' trial log
    /// (spec/ast.md §18.14.14), which the driver writes; `None` unless
    /// [`ParseOptions::discard_check`] asked for it and keys are recorded.
    pub discard_log: Option<(std::path::PathBuf, String)>,
    /// The `-fkiln-dump-cfg` dumps and `-fkiln-cfg-stats` lines, empty
    /// unless [`ParseOptions::cfg_dump`] or [`ParseOptions::cfg_stats`]
    /// asked for them.
    pub cfg_dump: String,
    /// Sema's memory rows at the end of the translation unit
    /// ([`kiln_sema::Sema::memory`]; sema itself is gone).
    pub sema_memory: MemReport,
    /// The main unit's carried constant results, when
    /// [`ParseOptions::record_carried`] (spec/modules.md §11.11).
    pub carried: Option<kiln_sema::CarriedConstants>,
    /// Constant evaluations answered from a kind-2 module file's carried
    /// results instead of being run.
    pub carried_hits: u64,
    /// The main unit's declaration image, when
    /// [`ParseOptions::record_image`] (spec/modules.md §11.11 "Part 2a").
    pub image: Option<kiln_sema::ModuleImage>,
    /// The fallback census, when [`ParseOptions::image_census`] and the
    /// main unit is a module unit.
    pub image_census: Option<kiln_sema::ImageCensus>,
    /// The tokens the preprocessor delivered to the parser, the end of
    /// file not counted ([`TokenSource::token_count`]): the same number
    /// on every run of the same input. After a fatal error the stream
    /// ends at the parser's next read: this counts the tokens delivered
    /// before the fatal diagnostic and the one the preprocessor returned
    /// with it (a fatal `#include` is followed by the next token after
    /// the directive), none after. For
    /// [`continue_preprocessed`], the tokens after the prefix.
    pub tokens: u64,
    /// The token table, when [`ParseOptions::token_table`] (spec/parse.md
    /// §2.6): the delivered tokens (those [`Self::tokens`] counts), each
    /// token the parser split as its pieces. For
    /// [`continue_preprocessed`], the tokens after the prefix.
    pub token_table: Option<TokenTable>,
    /// Declaration-entry/exit ambient-state log recorded when §19 declaration
    /// extents are enabled (default empty otherwise; WP-3994, Rule A-sample).
    pub ambient_log: kiln_sema::AmbientLog,
    /// Rule A-pattern debug counter: `Sema::ambient()` reads while an
    /// instantiation frame was active (counted, not asserted, in r5).
    pub ambient_in_inst_reads: u64,
    /// Rule C-sema semantic coordinate reads logged when §19 declaration
    /// extents are enabled (empty otherwise; WP-3994).
    pub pos_reads: Vec<kiln_sema::PosRead>,
    /// Per-declaration semantic answer log recorded while checking
    /// declarations when §19 declaration extents are enabled
    /// (spec/ast.md §4.3.3, WP-3994 r7).
    pub answers: kiln_ast::exact_map::AnswerLog,
    /// `ORDERED` pragmas (`#pragma weak`, `#pragma redefine_extname`) recorded
    /// in TU order when §19 declaration extents are enabled (empty otherwise;
    /// WP-3994).
    pub ordered_pragmas: Vec<kiln_sema::OrderedPragmaEvent>,
    /// Verifier-only shadow-comparison mismatches on `Skip` repeats of
    /// committed failed identities (empty unless `verify_written_refs` and
    /// `written_ref_keys` are both on; WP-4670 PR 5).
    pub shadow_failed_repeat_mismatches: Vec<kiln_sema::ShadowFailedRepeat>,
    /// What a fatal error stopped (spec/parse.md §2.8, WP-5444): `None`
    /// when no fatal error was emitted, so the parser read the input to
    /// its end and the end-of-unit instantiations ran to completion. When
    /// it is `Some`, the per-site tables are not the unit's: a consumer
    /// must not read them as its answers (spec/parse.md §2.9).
    pub stop: Option<UnitStop>,
}

/// What a fatal error stopped in a parsed unit ([`ParsedTu::stop`],
/// spec/parse.md §2.8, WP-5444). The fatal error itself, and where it
/// was reported, is the engine's [`kiln_diag::DiagEngine::fatal_stop`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitStop {
    /// The fatal error came before the end of the parse: the parser
    /// stopped reading tokens there (the rest of the input was never
    /// preprocessed or parsed). `false`: the whole input was parsed and
    /// the fatal error came in the end-of-unit work.
    pub in_parse: bool,
    /// Instantiation stopped before the end-of-unit instantiations
    /// ([temp.point]/7) finished, in the parse or during them: what
    /// instantiation records is incomplete for every site of the unit.
    /// `false` only for a fatal error after them (spec/parse.md §2.8).
    pub instantiation_cut: bool,
}

impl ParsedTu {
    /// The memory report of the translation unit
    /// (`-fkiln-memory-report`, spec/driver.md): every row of
    /// [`Ast::memory`] (the arenas, the type context as `types.*`, the
    /// `journal.*` rows, `instantiation.retained`), then
    /// [`ParsedTu::sema_memory`], then [`Oven::memory`], each in its
    /// producer's order. The rows are the producers' own.
    #[must_use]
    pub fn memory(&self) -> MemReport {
        let mut r = self.ast.memory();
        r.rows.extend(self.sema_memory.rows.iter().cloned());
        r.rows.extend(self.oven.memory().rows);
        if let Some(t) = &self.token_table {
            let bytes = t.heap_bytes();
            r.rows.push(kiln_ast::mem::MemRow::new("token_table", t.len() as u64, bytes, bytes));
        }
        r
    }
}

/// Parses and analyses the translation unit whose main file is `file`,
/// reporting to `diags`, and returns its AST: [`parse_tu`] with the
/// default [`ConstexprLimits`].
///
/// `interner` must outlive `diags` (the preprocessor and the AST share
/// it).
#[must_use]
pub fn parse_file<'sm>(
    sm: &'sm SourceManager,
    interner: &'sm Arc<Interner>,
    file: FileId,
    diags: &DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
) -> Ast {
    parse_tu(sm, interner, file, diags, target, opts, ConstexprLimits::default()).ast
}

/// [`parse_file`] with explicit constant-evaluation limits, also returning
/// the TU's Oven. The file is preprocessed with [`PpOptions::new`] (no
/// predefined macros, no include paths): a driver builds its own
/// [`Preprocessor`] and calls [`parse_preprocessed`].
#[must_use]
pub fn parse_tu<'sm>(
    sm: &'sm SourceManager,
    interner: &'sm Arc<Interner>,
    file: FileId,
    diags: &DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
) -> ParsedTu {
    let mut ppo = PpOptions::new(opts.std);
    ppo.char8 = opts.char8;
    ppo.reflection = opts.reflection;
    ppo.parser_pragmas = true;
    // Module units parse from C++20 on (spec/modules.md §2); no module
    // sources are configured, so an import is "module not found".
    if opts.std >= Std::Cxx20 {
        ppo.modules = Some(kiln_pp::ModuleOptions::default());
    }
    let mut pp = Preprocessor::new(sm, diags, interner, ppo);
    pp.enter_main_file(file);
    parse_preprocessed(pp, Arc::clone(interner), diags, target, opts, limits).0
}

/// Sets `s`'s language and option state from `opts`.
fn configure(s: &mut Sema<'_, '_>, opts: &ParseOptions) {
    s.set_verify_subst_failed(opts.verify_subst_failed);
    s.exceptions = opts.exceptions;
    s.rtti = opts.rtti;
    s.access_control = opts.access_control;
    s.reflection = opts.reflection;
    s.coro_aligned_allocation = opts.coro_aligned_allocation;
    s.lax_vector_conversions = opts.lax_vector_conversions;
    s.gnu = opts.gnu;
    s.gnu89_inline = opts.gnu89_inline;
    s.c = opts.c;
    s.clang_compat = opts.clang_compat;
    s.declare_fp8_typedefs();
    s.cf_protection_branch = opts.cf_protection_branch;
    s.ast.types.dtst_first_spelling = opts.clang_compat < 22;
    s.gnu_lib_builtins = opts.gnu_lib_builtins;
    s.no_builtin = opts.no_builtin;
    s.no_builtin_fns.clone_from(&opts.no_builtin_fns);
    s.freestanding = opts.freestanding;
    s.contracts = opts.contracts;
    s.sized_deallocation = opts.sized_deallocation;
    s.aligned_allocation = opts.aligned_allocation;
    s.short_enums = opts.short_enums;
    s.char8 = opts.char8;
    s.lib_builtin_name = kiln_pp::is_library_builtin;
    s.clang_constexpr_builtin = clang_constexpr_builtin;
    s.fp = opts.fp;
    s.sync_round_scope();
    s.fp_eval_on_command_line = opts.fp_eval_on_command_line;
    s.complex_promoted = opts.complex_promoted;
    s.sve = opts.sve;
    s.sve_vector_bits = opts.sve_vector_bits;
    s.ast.availability_target = opts.availability_target;
    s.aarch64_cpu_valid = opts.aarch64_cpu_valid;
    s.target_features.clone_from(&opts.target_features);
    s.x86_features.clone_from(&opts.x86_features);
    s.target_attr_features = opts.target_attr_features;
    s.cfg_dump = opts.cfg_dump;
    s.ast.written_refs.set_on(opts.written_refs);
    s.ast.written_refs.set_keys_on(opts.written_ref_keys);
    s.set_verify_written_refs(opts.verify_written_refs);
    s.set_verify_written_substitutions(opts.verify_written_refs && opts.written_ref_keys);
    s.set_fault_no_boundary(opts.fault_no_boundary);
    s.set_fault_skip_nns_probe(opts.fault_skip_nns_probe);
    s.set_written_ref_marks(opts.written_ref_marks);
    s.set_omit_completion_places(opts.omit_completion_places);
    s.set_discard_check(opts.discard_check.clone());
    s.ast.static_init_facts = opts.static_init_facts;
    if opts.odr_uses || opts.verify_odr_uses {
        s.ast.odr_uses.enable();
    }
    s.set_drain_inst_chains(opts.drain_inst_chains);
    s.ast.fn_names.set_on(opts.fn_names);
    s.ast.fn_names.set_verify(opts.fn_names_verify);
    s.ast.decl_extents.set_on(opts.decl_extents || opts.decl_order_verify);
    s.collect_lexical_text(opts.verify_lexical_lists);
    s.set_fault_lexical_lists(opts.fault_lexical_lists.as_deref());
    s.ast.clause_extents.set_on(opts.clause_extents);
    s.cfg_stats = opts.cfg_stats;
    s.cfg_max_elems = opts.cfg_max_elems;
    s.permissive = opts.permissive;
    s.ast.contract_semantic = opts.contract_semantic;
    s.contract_checks = opts.contract_checks;
    s.ast.lang_c = opts.c.is_some();
    s.ast.freestanding = opts.freestanding;
    s.full_deduction = opts.full_deduction;
    s.full_redecl_scan = opts.full_redecl_scan;
    s.tu_prefix = opts.prefix;
    s.range_lifetime_extension = opts.range_for_ext_temps.unwrap_or(opts.std >= Std::Cxx23);
    s.inst.limits = opts.inst_limits;
    s.inst.report.format = opts.inst_report;
}

/// The literal options of a translation unit under `opts` for `target`.
fn literal_options(opts: &ParseOptions, target: &Target) -> LiteralOptions {
    LiteralOptions {
        char8: opts.char8,
        clang19_escapes: opts.clang_compat < 22,
        c: opts.c,
        ..LiteralOptions::new(opts.std, encoding_params(target))
    }
}

/// A new [`Sema`] over an empty AST, configured from `opts` and `limits`:
/// the start of every translation unit, and the object a snapshot is
/// restored into ([`Sema::snap_restore`], spec/parse.md "Snapshots").
#[must_use]
pub fn new_sema<'a, 'sm>(
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
) -> Sema<'a, 'sm> {
    // Before C++17 the exception specification is not part of the
    // function type ([except.spec], pre-P0012): canonical function types
    // drop it, so type identity, mangling and `typeid` ignore `noexcept`
    // (spec/types.md §5.4).
    let type_opts = TypeOptions { noexcept_in_type: opts.std >= Std::Cxx17 };
    let ast = Ast::new(interner, TypeContext::with_options(target.types.clone(), type_opts));
    let mut s = Sema::for_target(ast, diags, target);
    s.set_constexpr_limits(limits.budget, limits.backtrace_limit);
    if limits.profile != ProfileLevel::Off {
        s.set_constexpr_profile(limits.profile);
    }
    if limits.split {
        s.set_constexpr_profile_split();
    }
    configure(&mut s, opts);
    s
}

/// Parses and analyses the translation unit `pp` produces (its main file
/// entered), reporting to `diags` and evaluating constant expressions
/// under `limits`. `interner` must be the preprocessor's. Returns the
/// parsed TU and the preprocessor (for its macro table and dependency
/// callbacks).
///
/// # Panics
///
/// If `interner` is not `pp`'s interner.
#[must_use]
pub fn parse_preprocessed<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
) -> (ParsedTu, Preprocessor<'sm, 'a>) {
    parse_preprocessed_with_host(pp, interner, diags, target, opts, limits, None)
}

/// [`parse_preprocessed`] with host-call handler `host` registered for
/// the translation unit (spec/host-calls.md §3): `__builtin_kiln_host_call`
/// is declared and calls `host`, which [`ParsedTu::oven`] then holds
/// (`Oven::take_host_calls`). The preprocessor's `__has_builtin` answer
/// is the caller's (`ClangFeatures::with_kiln_host_calls`).
///
/// # Panics
///
/// If `interner` is not `pp`'s interner.
#[must_use]
pub fn parse_preprocessed_with_host<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
    host: Option<Box<dyn HostCalls + Send>>,
) -> (ParsedTu, Preprocessor<'sm, 'a>) {
    let (p, main) = parse_to_end(pp, interner, diags, target, opts, limits, host);
    kiln_snap::timing::timed_part("finish unit", || finish_tu(p, &main, opts, None))
}

/// Like [`parse_preprocessed_with_host`]. With `retain_sema`, the finished
/// semantic state is available for private queries. No snapshot is
/// encoded during parsing.
#[must_use]
#[allow(clippy::too_many_arguments, reason = "the parse configuration and state retention")]
pub fn parse_preprocessed_with_state<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
    host: Option<Box<dyn HostCalls + Send>>,
    retain_sema: bool,
) -> (ParsedTu, Preprocessor<'sm, 'a>, Option<kiln_sema::FinishedSema<'a, 'sm>>) {
    let (p, main) = parse_to_end(pp, interner, diags, target, opts, limits, host);
    let mut state = None;
    let (tu, pp) = kiln_snap::timing::timed_part("finish unit", || {
        finish_tu(p, &main, opts, retain_sema.then_some(&mut state))
    });
    (tu, pp, state)
}

/// [`parse_preprocessed_with_host`] returning the finished [`Sema`] (the
/// end-of-translation-unit work done) instead of a [`ParsedTu`]: the
/// state an evaluation session keeps ([`EvalSession::open`],
/// spec/eval-session.md §2).
///
/// # Panics
///
/// If `interner` is not `pp`'s interner.
#[must_use]
pub fn parse_preprocessed_retained<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
    host: Option<Box<dyn HostCalls + Send>>,
) -> (Sema<'a, 'sm>, Preprocessor<'sm, 'a>) {
    let (p, _) = parse_to_end(pp, interner, diags, target, opts, limits, host);
    let (s, src) = kiln_snap::timing::timed_part("finish unit", || p.finish());
    (s, src.into_preprocessor())
}

/// The parse of [`parse_preprocessed_with_host`] up to the parser's last
/// events, with the main file's name.
fn parse_to_end<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
    host: Option<Box<dyn HostCalls + Send>>,
) -> (Parser<'a, 'sm>, String) {
    assert!(
        std::ptr::eq(Arc::as_ptr(&interner), std::ptr::from_ref(pp.interner())),
        "the AST and the preprocessor share an interner"
    );
    let lit_opts = literal_options(opts, &target);
    let mut s = new_sema(interner, diags, target, opts, limits);
    if !s.is_c() {
        s.ast.written_refs.begin_instantiation_record();
    }
    if host.is_some() {
        let _ = s.set_host_calls(host);
    }
    if opts.record_image {
        s.record_module_image();
    }
    if opts.record_carried {
        s.record_carried_constants();
    }
    let mut pp = pp;
    if !opts.ns_layout {
        // Declined (WP-5457): nothing of the layout is recorded.
        s.ast.written_refs.decline_ns_layout();
    } else if s.ast.written_refs.is_on() && s.ast.decl_extents.is_on() {
        s.ast.written_refs.begin_ns_layout();
        pp.record_directive_sites();
    }
    if let Some(c) = pp.take_main_carried() {
        s.ast.written_refs.note_instantiation_artifact();
        s.install_carried_constants(&c.path, &c.bytes, Loc::INVALID);
    }
    let main_id = pp.main_file();
    let main = main_id.map(|f| diags.sm().file_name(f).to_owned()).unwrap_or_default();
    let mut src = TokenSource::new(pp, diags);
    src.keep_all(opts.keep_tokens);
    src.record_tokens(opts.token_table);
    if let Some(rewrites) = &opts.ns_token_rewrites {
        src.set_ns_token_rewrites(rewrites);
    }
    let mut p = Parser::new(s, src, lit_opts);
    if opts.header_unit {
        p.main_header_unit();
    }
    // The ICE breadcrumb (spec/driver.md "Internal compiler errors").
    let phase = activity::enter(Phase::Parse, Loc::INVALID);
    p.warn_if_empty_c_translation_unit();
    p.parse_translation_unit();
    drop(phase);
    (p, main)
}

/// The end of [`parse_preprocessed`] and [`continue_preprocessed`]: the
/// parser's last events, then the parts of a [`ParsedTu`].
fn finish_tu<'a, 'sm>(
    p: Parser<'a, 'sm>,
    main: &str,
    opts: &ParseOptions,
    keep_state: Option<&mut Option<kiln_sema::FinishedSema<'a, 'sm>>>,
) -> (ParsedTu, Preprocessor<'sm, 'a>) {
    let unit_stop = p.unit_stop;
    let (mut s, mut src, ambient_log, ordered_pragmas) = p.finish_with_exact_logs();
    let ambient_in_inst_reads = s.ambient_in_inst_reads();
    let pos_reads = s.take_pos_reads();
    let answers = s.take_answers();
    // The directive index of the lookup-time marks (spec/ast.md §18.17.3).
    s.ast.build_ref_directives();
    // The silent-failure marks are final now (spec/ast.md §4.1).
    s.flush_subst_failed();
    // No instantiation follows: the discarded-only marks are decided
    // (spec/ast.md §18.14.14), before the verifier reads them.
    s.finalize_discard_marks();
    // Selection coverage answers `UnitErrors` (spec/ast.md §18.19).
    if s.has_errors() {
        s.ast.written_refs.note_unit_errors();
    }
    finish_instantiation_verdict(&mut s, opts);
    report_self_checks(&mut s, &mut src, opts);
    // A fatal error after the end-of-unit work (a self-check above)
    // stopped nothing that was left (WP-5444).
    let stop = unit_stop.or_else(|| {
        s.diags.has_fatal().then_some(UnitStop { in_parse: false, instantiation_cut: false })
    });
    let name = main.rsplit('/').next().unwrap_or(main);
    let inst_report = s.instantiation_report(name);
    let discard_log = s.take_discard_log();
    let cfg_dump = std::mem::take(&mut s.cfg_out);
    let sema_memory = s.memory();
    let carried = s.take_carried_section();
    let image = s.take_module_image();
    let image_census = if opts.image_census { s.image_census() } else { None };
    let carried_hits = s.carried_hits();
    let shadow_failed_repeat_mismatches = s.take_shadow_failed_repeat_mismatches();
    let (mut ast, oven) = if let Some(out) = keep_state {
        let (ast, oven, state) = s.into_parts_with_state();
        *out = state;
        (ast, oven)
    } else {
        s.into_parts()
    };
    if let Some(sites) = src.preprocessor().take_directive_sites() {
        let macros = src.preprocessor().take_macro_history();
        let lex_opts = *src.preprocessor().lex_options();
        let interner = src.preprocessor().interner();
        ast.finish_ns_layout(src.source_manager(), interner, lex_opts, sites, macros);
    }
    // Copy data member descriptions from the Oven onto the finished AST so
    // post-parse AST queries (`Ast::linkage`, `Ast::is_tu_local`) and mangling
    // can inspect `Reflectee::DataMemberSpec` without needing codegen first.
    if oven.dms_count() > 0 {
        let dms = (1..=oven.dms_count())
            .filter_map(|i| u32::try_from(i).ok().and_then(kiln_ast::ids::DmsId::try_new))
            .filter_map(|id| oven.dms(id))
            .map(|d| kiln_ast::reflect::DmsDesc {
                ty: d.ty,
                name: d.name,
                alignment: d.alignment,
                bit_width: d.bit_width,
                nua: d.nua,
                annotations: oven.dms_annots(d.annots).to_vec(),
            })
            .collect();
        ast.reflections.set_dms(dms);
    }
    let tokens = src.token_count();
    // The splits are known only now (spec/parse.md §2.6).
    let token_table = src.take_token_rows().map(|rows| {
        TokenTable::build(
            rows,
            src.take_pragma_identifiers(),
            &ast.split_greaters,
            src.source_manager(),
        )
    });
    let tu = ParsedTu {
        ast,
        oven,
        inst_report,
        discard_log,
        cfg_dump,
        sema_memory,
        carried,
        carried_hits,
        image,
        image_census,
        tokens,
        token_table,
        ambient_log,
        ambient_in_inst_reads,
        pos_reads,
        answers,
        ordered_pragmas,
        shadow_failed_repeat_mismatches,
        stop,
    };
    (tu, src.into_preprocessor())
}

/// The self-checks `opts` asks for at the end of a unit: an error per fault.
fn report_self_checks(s: &mut Sema<'_, '_>, src: &mut TokenSource<'_, '_>, opts: &ParseOptions) {
    if opts.verify_subst_failed {
        s.report_subst_failed_violations();
    }
    if opts.verify_written_refs {
        s.report_written_ref_faults();
        s.report_duplicate_written_key_headers(src.preprocessor().main_file());
    }
    if opts.decl_order_verify {
        s.report_decl_order_violations(src.source_manager());
    }
    if opts.verify_lexical_lists {
        s.report_lexical_list_faults(src.source_manager());
    }
    if opts.verify_held_vars && !s.has_errors() {
        s.report_held_var_faults();
    }
    if opts.verify_odr_uses {
        s.report_odr_use_faults();
    }
}

/// Captures front-end provenance before Sema decides whether it can seal.
fn finish_instantiation_verdict(s: &mut Sema<'_, '_>, opts: &ParseOptions) {
    if opts.prefix
        || opts.header_unit
        || opts.record_image
        || opts.record_carried
        || s.ast.modules.active
        || s.ast.modules.units.len() > 1
    {
        s.ast.written_refs.note_instantiation_artifact();
    }
    if opts.ns_token_rewrites.is_some() {
        s.ast.written_refs.note_instantiation_gap();
    }
    s.finish_instantiation_verdict();
}

/// A prefix parsed to its end by [`parse_prefix`]: the semantic state to
/// snapshot or continue, the preprocessor, and whether the state is at
/// rest for a snapshot.
pub struct ParsedPrefix<'a, 'sm> {
    /// The semantic state at the end of the prefix, before any
    /// end-of-translation-unit work.
    pub sema: Sema<'a, 'sm>,
    /// The preprocessor, at the end of the prefix's main file.
    pub pp: Preprocessor<'sm, 'a>,
    /// `Ok` when the parser and [`Sema::snapshot_ready`] are at rest;
    /// otherwise the first thing that is not (a prefix ending inside a
    /// namespace, a linkage specification or a class; an option a
    /// snapshot does not carry).
    pub ready: Result<(), String>,
}

impl std::fmt::Debug for ParsedPrefix<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParsedPrefix").field("ready", &self.ready).finish_non_exhaustive()
    }
}

/// Entry point (a) of a snapshot (spec/parse.md "Snapshots"): parses the
/// translation unit `pp` produces as a *prefix*, to the end of its main
/// file, without the end-of-translation-unit work (pending
/// instantiations, the end-of-TU checks), and hands back the parts.
/// `opts` must not record a module image or carried constants:
/// [`ParsedPrefix::ready`] refuses those.
///
/// # Panics
///
/// If `interner` is not `pp`'s interner.
#[must_use]
pub fn parse_prefix<'a, 'sm>(
    pp: Preprocessor<'sm, 'a>,
    interner: Arc<Interner>,
    diags: &'a DiagEngine<'sm>,
    target: Target,
    opts: &ParseOptions,
    limits: ConstexprLimits,
) -> ParsedPrefix<'a, 'sm> {
    assert!(
        std::ptr::eq(Arc::as_ptr(&interner), std::ptr::from_ref(pp.interner())),
        "the AST and the preprocessor share an interner"
    );
    let refused = if opts.record_image {
        Some("a module image is being recorded")
    } else if opts.record_carried {
        Some("carried constants are being recorded")
    } else if opts.ns_token_rewrites.is_some() {
        Some("namespace token rewrites are active")
    } else {
        None
    };
    let lit_opts = literal_options(opts, &target);
    let mut s = new_sema(interner, diags, target, opts, limits);
    // The keys a module-tracking parse would record (spec/modules.md §6),
    // for a consumer that imports a module (WP-1395).
    s.record_prefix_keys();
    let mut src = TokenSource::new(pp, diags);
    src.keep_all(opts.keep_tokens);
    let mut p = Parser::new(s, src, lit_opts);
    let phase = activity::enter(Phase::Parse, Loc::INVALID);
    p.parse_top_level_declarations();
    p.end_prefix();
    p.s.end_prefix_keys();
    // A snapshot carries the marks, not the ledger (spec/ast.md §4.1).
    p.s.flush_subst_failed();
    if opts.verify_lexical_lists {
        p.s.report_lexical_list_faults(diags.sm());
    }
    drop(phase);
    let ready = match refused {
        Some(why) => Err(why.to_owned()),
        None => p.s.snapshot_ready().and_then(|()| p.snapshot_ready()),
    };
    let (sema, src) = p.finish();
    ParsedPrefix { sema, pp: src.into_preprocessor(), ready }
}

/// Entry point (b) of a snapshot (spec/parse.md "Snapshots"): continues
/// `sema` (the end of a prefix from [`parse_prefix`], or a snapshot of
/// one restored into [`new_sema`]) with the translation unit `pp`
/// produces (its main file entered), to the end, end-of-TU work
/// included. `opts` and `target` must be the prefix's.
///
/// # Panics
///
/// If `sema`'s interner is not `pp`'s.
#[must_use]
pub fn continue_preprocessed<'a, 'sm>(
    sema: Sema<'a, 'sm>,
    pp: Preprocessor<'sm, 'a>,
    target: &Target,
    opts: &ParseOptions,
) -> (ParsedTu, Preprocessor<'sm, 'a>) {
    assert!(
        std::ptr::eq(std::ptr::from_ref(sema.ast.symbols()), std::ptr::from_ref(pp.interner())),
        "the AST and the preprocessor share an interner"
    );
    let diags = sema.diags;
    let lit_opts = literal_options(opts, target);
    let main_id = pp.main_file();
    let main = main_id.map(|f| diags.sm().file_name(f).to_owned()).unwrap_or_default();
    let mut src = TokenSource::new(pp, diags);
    src.keep_all(opts.keep_tokens);
    src.record_tokens(opts.token_table);
    if let Some(rewrites) = &opts.ns_token_rewrites {
        src.set_ns_token_rewrites(rewrites);
    }
    let mut p = Parser::new(sema, src, lit_opts);
    // A restored snapshot's unit is its consumer's, not the producer's.
    p.s.tu_prefix = opts.prefix;
    // The consumer records from its own options; a restored table
    // continues the prefix's (spec/ast.md §18.10.1).
    p.s.ast.written_refs.set_on(opts.written_refs);
    p.s.ast.written_refs.set_keys_on(opts.written_ref_keys);
    // The namespace layout is never carried: a consumer that declines it
    // drops one an in-process prefix began and marks the unit declined
    // (WP-5457).
    if !opts.ns_layout {
        p.s.ast.written_refs.decline_ns_layout();
    }
    if !p.s.is_c() {
        p.s.ast.begin_instantiation_continuation();
    }
    p.s.set_verify_written_refs(opts.verify_written_refs);
    p.s.set_verify_written_substitutions(opts.verify_written_refs && opts.written_ref_keys);
    p.s.set_fault_no_boundary(opts.fault_no_boundary);
    p.s.set_fault_skip_nns_probe(opts.fault_skip_nns_probe);
    p.s.set_written_ref_marks(opts.written_ref_marks);
    p.s.set_omit_completion_places(opts.omit_completion_places);
    p.s.set_discard_check(opts.discard_check.clone());
    // The consumer records its own facts (spec/ast.md §25.5).
    p.s.ast.static_init_facts = opts.static_init_facts;
    // The consumer records from its own options. A restored snapshot
    // carries the producer's records, which a consumer that records
    // continues and one that does not drops; a prefix without records
    // (the driver refuses such a snapshot, but a prefix parsed in process
    // without recording has none) leaves the prefix unrecorded
    // (spec/ast.md §29.6.6, §29.6.11).
    if opts.odr_uses || opts.verify_odr_uses {
        if !p.s.ast.odr_uses.is_on() {
            p.s.ast.odr_uses.enable();
            p.s.ast.odr_uses.set_prefix_unrecorded();
        }
    } else if p.s.ast.odr_uses.is_on() {
        p.s.ast.odr_uses = kiln_ast::odr_uses::OdrUses::default();
    }
    // The consumer's own choice (spec/diag.md §10.6): a restored queue
    // entry has no chain.
    p.s.set_drain_inst_chains(opts.drain_inst_chains);
    // The consumer's target decides availability (spec/sema.md
    // "Availability").
    p.s.ast.availability_target = opts.availability_target;
    // The consumer records from its own options; a restored prefix's
    // strings have no records (spec/ast.md §24.6, stage A).
    p.s.ast.fn_names.set_on(opts.fn_names);
    p.s.ast.fn_names.set_verify(opts.fn_names_verify);
    // The consumer records from its own options (spec/ast.md §19.6).
    p.s.ast.decl_extents.set_on(opts.decl_extents || opts.decl_order_verify);
    p.s.collect_lexical_text(opts.verify_lexical_lists);
    p.s.set_fault_lexical_lists(opts.fault_lexical_lists.as_deref());
    // The consumer records from its own options (spec/ast.md §27.4).
    p.s.ast.clause_extents.set_on(opts.clause_extents);
    if opts.header_unit {
        p.main_header_unit();
    }
    let phase = activity::enter(Phase::Parse, Loc::INVALID);
    p.parse_translation_unit();
    drop(phase);
    kiln_snap::timing::timed_part("finish unit", || finish_tu(p, &main, opts, None))
}
