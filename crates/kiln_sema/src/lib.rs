//! Semantic analysis: lookup, types, templates, overloads, conversions, initialization, reflection.
//!
//! See `docs/ARCHITECTURE.md` and `spec/sema.md` for the contract
//! this crate implements.
//!
//! The parser (`kiln_parse`) drives a [`Sema`] through `act_on_*` entry
//! points, clang's Parser/Sema split: the parser owns the grammar and the
//! token stream, `Sema` owns scopes, lookup, declarations, types and the
//! typed AST it builds through [`kiln_ast::AstBuilder`]. Conversions live
//! in [`conv`] (`spec/sema-conv.md`) and literal typing in [`literal`].
#![forbid(unsafe_code)]
#![allow(
    clippy::many_single_char_names,
    reason = "sema code uses the standard's short names (e, t, d, l, r)"
)]

mod absolute_value;
mod addr_space;
mod after_def;
mod align_redecl;
mod alloc_decl;
pub mod ambient;
mod annot;
mod annotate_attr;
mod arm_builtins;
mod array_align;
mod asm;
pub mod attr_args;
mod attr_cond;
mod attr_index;
mod attr_subjects;
pub mod attr_triage;
mod availability;
mod bit_int;
mod bitfield_constant;
mod bmi_ast;
pub use bmi_ast::{DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, decl_identity_key};
mod bmi_image;
mod builtins;
mod c_decl;
mod carries_dep_attr;
mod cconv;
pub mod cfg;
pub mod class;
mod class_b_attrs;
mod cleanup_attr;
mod code_model;
mod complex;
mod concept_operands;
mod const_init_attr;
mod consteval;
mod consteval_block;
mod consteval_only;
mod constexpr_body;
pub mod constfold;
mod contracts;
pub mod conv;
mod coroutine;
mod ctor_attr;
pub mod decl;
mod decl_attrs;
pub mod declspec;
mod deduce;
mod deprecated;
pub mod designator;
mod diagnose_if;
mod discard_marks;
mod empty_body;
mod enable_if;
mod entity;
mod error_attr;
pub mod except;
mod expansion;
pub mod expr;
mod extern_c;
mod fallthrough;
mod flex_array;
mod fmv;
mod fmv_x86;
mod for_loop_analysis;
mod format_string;
mod forms;
mod generic_sel;
mod gnu;
mod gnu_null;
mod gnu_typeof;
mod has_attribute;
mod impcast;
mod implicit_fallthrough;
mod imported_used;
mod infinite_recursion;
pub mod init;
mod init_dtor;
mod init_priority;
mod int_in_bool;
mod int_overflow;
mod int_range;
mod internal_linkage;
mod jump_scope;
mod kind_conflict;
pub mod lambda;
mod layout;
pub mod literal;
mod literal_op;
mod local_friend;
mod long_double;
pub mod lookup;
mod loop_hint;
mod macro_fixit;
mod main_decl;
mod meta;
mod missing_noreturn;
pub mod modules;
mod ms_struct;
mod musttail;
pub mod names;
mod never_constant;
pub mod new_delete;
mod nonnull;
mod null_compare;
mod null_deref;
mod nullability;
mod odr_uses;
mod oven_bridge;
pub mod overload;
mod packed;
mod param_attrs;
pub mod performer;
pub mod pragma_attr;
mod pragma_names;
pub mod pragma_pack;
mod predefined;
mod qualified_decl;
mod range_for;
mod reflect;
mod reflect_limit;
mod reflect_operand;
mod rtti;
pub mod scope;
pub mod section;
mod selectany;
mod self_ref;
pub mod session;
pub mod session_value;
mod shadow;
mod side_effects;
mod sme;
mod snap;
pub use snap::FinishedSema;
mod splice;
mod splice_local;
mod splice_object;
pub mod stack_guard;
mod static_init_facts;
mod static_tls;
pub mod stmt;
mod struct_bind;
mod subst_failed;
mod sve;
mod sve_calls;
mod swift_abi;
mod switch_conv;
mod switch_enum;
pub mod target;
pub mod templ;
mod template_id_typo;
mod tls_model;
mod transparent_union;
mod trivial_abi;
mod try_stmt;
mod type_diff;
mod undefined_used;
mod uninit;
mod unreachable_code;
mod unused_file_scope;
mod unused_var;
pub mod using;
mod vector;
mod vector_ops;
mod vexing;
mod visibility;
mod vla;
mod weak_import;
mod written_keys;
mod written_marks;
mod written_memos;
mod written_refs;
mod written_refs_oper;
mod written_refs_tokenless;
mod written_specs;
mod x86_interrupt;

use kiln_abi::Target;
use kiln_ast::types::{PrintOptions, TargetTypes, print_type};
use kiln_ast::{Ast, AstBuilder, DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagClass, DiagEngine, DiagId, DiagKind};
use kiln_source::{Loc, Span};

pub use ambient::{
    AmbientField, AmbientLog, AmbientPart, AmbientSample, AmbientSnapshot, PosChannel, PosRead,
};
pub use bmi_ast::CarriedSection as CarriedConstants;
pub use bmi_image::{CensusRow, ImageCensus, ModuleImage};
pub use class::{BaseSpecInfo, MemInitId, MemInitInfo};
pub use contracts::{ContractDeclKind, ContractScope};
pub use decl::{NameClass, TagDefinedIn, TagUse};
pub use declspec::{
    BindingId, Chunk, DeclSite, DeclSpec, Declarator, DeclaratorContext, Decomposition, DefaultArg,
    HeldAttrDiag, NullSpec, ParamInfo, Sign, SpecialName, StorageSpec, TagSite, TypeSpecKind,
    Width,
};
pub use discard_marks::DiscardCheck;
pub use empty_body::EmptyBodyStmt;
pub use expansion::{ExpansionHead, ExpansionInit, ExpansionInitMark};
pub use gnu::{OffsetofComponent, StmtExprScope};
pub use implicit_fallthrough::AttrMacro;
pub use init::{Designator, InitItem, InitList, InitValue, Initializer};
pub use kiln_oven::profile::Level as ProfileLevel;
pub use kiln_oven::{
    Budget, EvalContext, EvalFailure, EvalKind, FoldFlags, FoldPolicy, FoldValue, Oven,
};
pub use kiln_oven::{HostCalls, HostError, HostOut};
pub use modules::{ModuleAmbientSnapshot, ModulePhase};
pub use never_constant::BuiltinQuery;
#[doc(hidden)]
pub use oven_bridge::__eval_answer_with_oven_gate;
pub use oven_bridge::EvalAnswer;
pub use pragma_pack::{OrderedPragmaEvent, OrderedPragmaKind};
pub use range_for::{RangeCollect, RangeForHead, RangeInit};
pub use scope::ScopeKind;
pub use snap::{FieldClass, SNAPSHOT_FIELDS};
pub use template_id_typo::TemplateIdTypo;
pub use vector_ops::LaxVectorConversions;
pub use written_keys::{AttemptBuf, PartRead, ShadowFailedRepeat, TagHeadReads};
#[cfg(feature = "inst-work-counter")]
#[doc(hidden)]
pub use written_keys::{
    inst_event_work, reset_inst_event_work, reset_trait_init_work, trait_init_work,
};
pub use written_refs::MeasuredName;

/// A delayed-typo diagnostic held for the end of its full-expression
/// ([`Sema::begin_delayed_typos`]): its sequence number and the recovery
/// expression that stands for the `TypoExpr`.
#[derive(Debug)]
struct HeldTypo {
    seq: u32,
    expr: ExprId,
    diag: Diag,
    /// A speculative correction: `expr` is the corrected expression.
    spec: Option<Box<TypoSpec>>,
}

/// clang 19's typo correction of a template-id, tried ahead of its
/// correction point ([`Sema::speculate_template_id_typo`], WP-399): the
/// expression goes on with the corrected name while the diagnostics wait
/// ([`kiln_diag::DiagEngine::hold`]), and the correction stands if no
/// error came of an expression built on it.
#[derive(Debug)]
struct TypoSpec {
    /// The first held diagnostic issued after the correction.
    start: usize,
    /// Where the template-id's name is.
    loc: Loc,
    /// The diagnostic of the correction ("did you mean").
    suggest: Diag,
    /// What a failed speculation reports instead of the uncorrected
    /// diagnostic: the correction clang 19 goes on to (a variable the
    /// rejected function tied with, or the next distance's one value).
    fallback: Option<Diag>,
    /// The speculation is on a function another candidate at its
    /// distance ties with: valid, it makes the correction ambiguous
    /// (clang's `AmbiguousTypoExprs`) and nothing is corrected.
    ambiguous: bool,
    /// The tied value an `ambiguous` function speculation competes with,
    /// as the type and category of the expression it rebuilds into:
    /// an initializer it cannot initialize settles the tie for the
    /// function ([`Sema::settle_typo_tie`]).
    tie: Option<(QualType, kiln_ast::expr::ValueCategory)>,
    /// The full-expression warnings about an expression built on the
    /// correction, with their order ([`Sema::emit_after_typos`]): clang
    /// issues them after it corrects the `TypoExpr`.
    after: Vec<(u32, Diag)>,
}

/// Deferred inputs for lazily populating `Sema::friend_cmp_constraints` when
/// redeclaration matching of an instantiated friend function template actually
/// encounters a prior candidate with non-identical constraints (WP-4386).
#[derive(Debug)]
pub(crate) struct PendingFriendCmp {
    pub(crate) old_depth: u16,
    pub(crate) old_params: Vec<DeclId>,
    pub(crate) new_params: Vec<DeclId>,
    pub(crate) req: Option<ExprId>,
    pub(crate) pattern: DeclId,
    pub(crate) inst_ctx: DeclId,
    pub(crate) args: templ::args::MultiLevelArgs,
    pub(crate) pairs: Vec<(DeclId, DeclId)>,
}

/// Reference-counted in-process override enabling the exhaustive debug-build
/// rollback audit without mutating process environment variables (WP-5207).
#[cfg(debug_assertions)]
static FORCE_EXPR_ROLLBACK_AUDIT: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(debug_assertions)]
fn expr_rollback_audit_enabled() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| {
        std::env::var_os("KILN_AUDIT_EXPR_ROLLBACK").as_deref() == Some(std::ffi::OsStr::new("1"))
    }) || FORCE_EXPR_ROLLBACK_AUDIT.load(std::sync::atomic::Ordering::Relaxed) > 0
}

/// RAII guard enabling the exhaustive debug-build expression-rollback
/// invariant audit ([`Sema::assert_no_dangling_expr_ids`]) for tests without
/// mutating process environment variables (WP-5207).
#[cfg(debug_assertions)]
#[derive(Debug)]
pub struct ScopedExprRollbackAudit(());

#[cfg(debug_assertions)]
impl ScopedExprRollbackAudit {
    /// Enables the rollback audit until this guard is dropped.
    #[must_use]
    pub fn enter() -> Self {
        FORCE_EXPR_ROLLBACK_AUDIT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(())
    }
}

#[cfg(debug_assertions)]
impl Drop for ScopedExprRollbackAudit {
    fn drop(&mut self) {
        FORCE_EXPR_ROLLBACK_AUDIT.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Counters for scratch-expression rollback windows ([`Sema::rollback_stats`];
/// WP-5207).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RollbackStats {
    /// Total scratch-expression windows entered (`with_scratch_exprs`).
    pub windows: u64,
    /// Windows that rolled back at least one scratch expression.
    pub rolled_back: u64,
    /// Windows that allocated scratch expressions whose rollback was refused
    /// by a guard.
    pub refused: u64,
    /// Whole-table scan items visited by rollback mark, guard, or eviction
    /// logic (contract invariant: always `0`).
    pub scanned: u64,
}

/// Transient rollback tracking state on [`Sema`] (never serialized; WP-5207).
#[derive(Debug, Default)]
pub(crate) struct ExprRollbackState {
    /// Nesting depth of open `with_scratch_exprs` windows.
    pub(crate) depth: u32,
    /// Outermost open window's `expr_limit` (`None` when `depth == 0`).
    pub(crate) floor: Option<u32>,
    /// Class X inversion counter for `OverloadScratch::members`.
    pub(crate) members_inv: u64,
    /// Monotone insert counter for `OverloadScratch::members` (skips eviction
    /// loop when unchanged).
    pub(crate) members_gen: u64,
    /// Class X inversion counter for `OverloadScratch::template_id_refs`.
    pub(crate) template_id_refs_inv: u64,
    /// Monotone insert counter for `OverloadScratch::template_id_refs` (skips
    /// eviction loop when unchanged).
    pub(crate) template_id_refs_gen: u64,
    /// Class X inversion counter for `ConceptState::deferred_requires`.
    pub(crate) deferred_requires_inv: u64,
    /// Class J journal for `ConceptState::atom_cache` keys with `e > floor`.
    pub(crate) atom_cache_journal: Vec<templ::concepts::AtomKey>,
    /// Class J journal for `ConceptState::used_params` keys with `e > floor`.
    pub(crate) used_params_journal: Vec<(ExprId, u16)>,
    /// Rollback window counters.
    pub(crate) stats: RollbackStats,
}

/// Reused constraint-equivalence buffer and transient scratch-expression
/// rollback tracking state on [`Sema`] (`FieldClass::Scratch`; never
/// serialized; WP-5207).
#[derive(Debug, Default)]
pub(crate) struct EquivRollbackScratch {
    pub(crate) equiv: std::cell::RefCell<kiln_ast::types::EquivScratch>,
    pub(crate) rollback: ExprRollbackState,
}

/// Snapshot of AST, Oven, and Sema expression-owning state for guarded
/// rollback of scratch expressions ([`Sema::with_scratch_exprs`]; WP-5207).
#[derive(Debug)]
pub(crate) struct SemaExprRollbackMark {
    ast: kiln_ast::ast::ExprRollbackMark,
    oven: Option<kiln_oven::OvenExprMark>,
    oven_entered: bool,
    imm: consteval::ImmExprMark,
    srcloc: builtins::SrcLocExprMark,
    special: class::SpecialExprMark,
    ovl: overload::OvlExprMark,
    nttp_resolve: templ::NttpExprMark,
    inst: templ::InstExprMark,
    func: Option<stmt::FnExprMark>,
    members_inv: u64,
    members_gen: u64,
    template_id_refs_inv: u64,
    template_id_refs_gen: u64,
    deferred_requires_inv: u64,
    fold_ellipsis: usize,
    expr_errors: usize,
    splice_objects: usize,
    atom_cache_journal_len: usize,
    used_params_journal_len: usize,
    fn_saved: usize,
    mem_inits: (usize, usize),
    image_texprs_built: usize,
    exc_disabled_pattern: usize,
    consteval_only_pattern: usize,
    default_leaves: usize,
    volatile_assigns: usize,
    odr_pattern_vars: usize,
    misaligned: usize,
    braced_args: usize,
    friend_cmp_constraints: usize,
    conv_walk_stack: usize,
    inherited_defaults: usize,
    designator_rewarn: usize,
    null_deref_rewarn: usize,
    null_compare_rewarn: usize,
    vararg_recheck: usize,
    diagnose_if_recheck: usize,
    null_deref_seen: usize,
    std_non_addr_warned: usize,
    written_lists: usize,
    deferred_call_refs: usize,
    typo_exprs: usize,
    delayed_typos: usize,
    spec_failures: usize,
    copied_exc_marks: usize,
}

/// The semantic-analysis state of one translation unit (spec/sema.md §1).
///
/// `'a` is the borrow of the diagnostics engine and `'sm` the source
/// manager it reports against (two lifetimes: `DiagEngine` is invariant
/// in `'sm` and has drop glue, spec/sema.md §1).
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent language switches set by the driver")]
pub struct Sema<'a, 'sm> {
    /// The AST being built.
    pub ast: Ast,
    /// Where diagnostics go.
    pub diags: &'a DiagEngine<'sm>,
    /// The target's builtin type properties (the conversion machinery's
    /// view of the target, spec/sema-conv.md).
    pub target: TargetTypes,
    /// The full target description (layout for `sizeof`/`alignof`,
    /// spec/abi.md).
    pub abi: Target,
    /// The sealed class layout cache ([`layout::SealedLayoutCache`]),
    /// accessible exclusively through [`layout`] so every layout query (hit or
    /// miss) records its answer into the active reader's `layout_digest`.
    pub(crate) layout_cache: layout::SealedLayoutCache,
    /// The named sections seen, each with the first declaration placed in
    /// it and its flags (clang `ASTContext::SectionInfos`; [`section`]).
    pub(crate) sections: kiln_source::fx::FxHashMap<Box<[u8]>, section::SectionInfo>,
    /// Ambient translation-unit state (pragma stacks, reverted traits, glibc
    /// `_Float128` alias, active module region & visible imports). Every field
    /// is private to [`ambient`] so all mutations flow through
    /// [`Sema::ambient_mut`] and bump [`Sema::ambient_epoch`].
    pub(crate) ambient: ambient::Ambient,
    /// The known `no_sanitize("...")` arguments clang does not allow on a
    /// global variable, by attribute: warned about once the subject is
    /// known to be one (WP-675; `class_b_attrs`).
    pub(crate) no_sanitize_not_global: kiln_source::fx::FxHashMap<kiln_ast::AttrId, Vec<String>>,
    /// The attribute-token as written (scope, name) of each attribute
    /// spelled with a scope or a `__`-affixed name, by its location; how
    /// diagnostics name it ([`Sema::attr_shown`]).
    pub(crate) attr_spellings: kiln_source::fx::FxHashMap<
        Loc,
        (Option<kiln_source::symbol::Symbol>, kiln_source::symbol::Symbol),
    >,
    /// The builtin trait engine's quiet mode, used by the
    /// [meta.reflection.traits] functions (spec/reflection-traits.md).
    pub(crate) traits: templ::builtins::TraitState,
    /// C++ exceptions are enabled (`-f[no-]exceptions`; default on).
    pub exceptions: bool,
    /// The `throw`/`try` locations already diagnosed as used with
    /// exceptions disabled: a template's is reported at its first
    /// instantiation only (WP-607, [`Sema::check_exceptions_enabled`]).
    pub(crate) exc_disabled_seen: kiln_source::fx::FxHashSet<Loc>,
    /// The template patterns' non-dependent throw-expressions whose
    /// exceptions-disabled error waits for an instantiation: one the
    /// substitution shares instead of rebuilding is reported by
    /// [`Sema::note_shared_throws`].
    pub(crate) exc_disabled_pattern: kiln_source::fx::FxHashSet<ExprId>,
    /// Run-time type information is enabled (`-f[no-]rtti`; default on):
    /// `typeid` is an error otherwise.
    pub rtti: bool,
    /// C++ access checking is on (`-f[no-]access-control`; default on):
    /// off, every member and base is accessible (clang `AccessControl`).
    pub access_control: bool,
    /// `-freflection` (P2996 spike, WP-267; default off): `^^`, type
    /// splices and the reflection intrinsics (spec/reflection.md).
    pub reflection: bool,
    /// The consteval-only leaves of template definitions outside every
    /// immediate function context: checked again in each instantiation
    /// ([`Sema::note_inst_consteval_only`]).
    pub(crate) consteval_only_pattern: kiln_source::fx::FxHashSet<ExprId>,
    /// Variables whose constant initializer holds a consteval-only leaf
    /// or validates an immediate invocation that cannot fold on its own.
    /// Their value is checked once initialized
    /// ([`Sema::check_consteval_only_var`], P4101R1 [expr.const.const]/3).
    pub(crate) consteval_only_inits: kiln_source::fx::FxHashSet<DeclId>,
    /// Whether each evaluated variable is an immediate object (or refers
    /// to one), keyed by the variable ([`Sema::is_immediate_var`]).
    pub(crate) immediate_vars: kiln_source::fx::FxHashMap<DeclId, bool>,
    /// Potentially-evaluated references outside an immediate function
    /// context to variables not yet defined, keyed by first declaration:
    /// reported if the definition makes the variable an immediate object
    /// (P4101R1 [expr.const.const]/3, the odr-use sentence).
    pub(crate) early_odr_uses: kiln_source::fx::FxHashMap<DeclId, Vec<Loc>>,
    /// Variable pattern witnesses waiting for the end of their
    /// full-expression (spec/sema.md §5.2 "Pattern witnesses",
    /// [`Sema::queue_odr_pattern_var`]); only while recording.
    pub(crate) odr_pattern_vars: Vec<odr_uses::PatternVar>,
    /// The default member initializers being analysed while recording:
    /// (field, the function whose body was open, the instantiation
    /// depth), innermost last ([`Sema::begin_odr_dmi`]).
    pub(crate) odr_dmi: Vec<(DeclId, Option<DeclId>, usize)>,
    /// The consteval-only leaf of each default argument and default
    /// member initializer walked so far (`consteval_only.rs`).
    pub(crate) default_leaves: kiln_source::fx::FxHashMap<DeclId, Option<ExprId>>,
    /// Depth of expressions being rebuilt by substitution (their
    /// consteval-only leaves follow the pattern's, not the builders').
    pub(crate) subst_expr_depth: u32,
    /// The instantiation-stack length at which the last call that clang
    /// recovers with a `RecoveryExpr` failed (a call resolved by overload
    /// resolution, or a member function call whose arguments do not
    /// convert; spec/sema.md §1.2), with the recovery's type: a variable
    /// initialized by it stays valid ([`Sema::note_call_recovery`]).
    pub(crate) call_recovery: Option<(usize, Option<QualType>)>,
    /// A template-id is being formed by substituting into a dependent
    /// one: a class template specialization it creates records all its
    /// arguments as written, as GCC's (spec/reflection.md §3.9).
    pub(crate) subst_template_id: bool,
    /// `-fcoro-aligned-allocation` (default off): a coroutine frame is
    /// allocated and freed with the `std::align_val_t` forms of
    /// `operator new`/`operator delete` when available (P2014R0 option 2,
    /// as clang; spec/sema.md "Coroutines").
    pub coro_aligned_allocation: bool,
    /// `-flax-vector-conversions=` (default `all`, as clang; spec/types.md
    /// `Vector`).
    pub lax_vector_conversions: LaxVectorConversions,
    /// The temporaries of a for-range-initializer are extended to the
    /// whole loop (C++23, P2718R0; spec/sema-class.md §5.4).
    pub range_lifetime_extension: bool,
    /// Instantiating an enumerating expansion statement's
    /// for-range-declaration, whose element temporaries persist for its
    /// lifetime ([class.temporary]/8, CWG3043): the lifetime check
    /// (`check_var_lifetime`) has nothing to diagnose.
    pub(crate) expansion_element_init: bool,
    /// The variables of the expansion statements being expanded
    /// ([`kiln_oven::SemaBridge::expansion_var`]): C++26 rules for their
    /// constant initialization in every mode. Empty at rest.
    pub(crate) expansion_vars: Vec<DeclId>,
    /// A GNU dialect (`-std=gnu++NN`): some extension warnings are
    /// off by default (clang's `*_in_gnu_mode` diagnostics, WP-183).
    pub gnu: bool,
    /// The options the unit's tokens were lexed with, for measuring a
    /// token the parser no longer holds by lexing it again
    /// (`Sema::token_end`; set by the parser, `None` before it runs).
    pub lex_opts: Option<kiln_lex::LexOptions>,
    /// GNU89 inline semantics in C (`-fgnu89-inline`, or before C99):
    /// an `extern inline` definition is inline-only and may be followed
    /// by another definition (clang `canRedefineFunction`, WP-1286).
    pub gnu89_inline: bool,
    /// The C standard when the translation unit is C; `None` (the
    /// default) is C++ (spec/sema.md "Language mode"). Query it with
    /// [`Sema::is_c`] and [`Sema::c_at_least`].
    pub c: Option<kiln_lex::CStd>,
    /// The clang major `-fclang-compat` names (19 or 22; default 22, as the driver): the
    /// few spellings that differ between the two releases follow it, e.g.
    /// a closure type in `__PRETTY_FUNCTION__` (spec/sema.md
    /// "Predefined identifiers").
    pub clang_compat: u32,
    /// `-fcf-protection=branch` (or `full`) is on: `nocf_check` applies
    /// (clang `LangOptions::CFProtectionBranch`; WP-813).
    pub cf_protection_branch: bool,
    /// The `AArch64` `sve` target feature is on (`-march=armv8-a+sve`,
    /// `-target-feature +sve`): the SVE vector types are usable in
    /// expressions and as automatic variables (spec/sema.md "SVE").
    pub sve: bool,
    /// `-msve-vector-bits=N` (clang's `VScaleMin` = `VScaleMax` = N/128):
    /// the one size `arm_sve_vector_bits` accepts (spec/sema.md "SVE").
    pub sve_vector_bits: Option<u32>,
    /// Whether `name` is an `AArch64` CPU of clang 22 (`true`) or clang 19
    /// (`isValidCPUName`, case-sensitive): the `cpu=` and `tune=` check of
    /// a `target("...")` attribute (WP-1187; set by the driver from its
    /// CPU table, every name by default).
    pub aarch64_cpu_valid: fn(&str, bool) -> bool,
    /// The `AArch64` module's target features beyond the base
    /// `+fp-armv8,+neon,+v8a`, as `+name`/`-name` (the driver's
    /// `-march`/`-mcpu`/`-target-feature` result, codegen's
    /// `target_features`): the base a function's `target("...")`
    /// attribute applies to in the SVE type check ([`Sema::sve_features_of`],
    /// spec/sema.md "SVE").
    pub target_features: Vec<String>,
    /// x86-64: the module's feature map as `+name`/`-name` (the driver's
    /// `-march=` / `-m<feature>` / `-mgeneral-regs-only` result, codegen's
    /// `target_features`; empty: the default `x86-64`'s, where `x87`,
    /// `mmx` and `sse` are on). [`Sema::x86_feature_off`] reads it.
    pub x86_features: Vec<String>,
    /// The features of an `AArch64` `target("...")` string over the
    /// module's features (`+name`/`-name`, the last naming a feature
    /// wins) at the clang 22 level or not: the driver's attribute parser,
    /// the one codegen uses (clang `getFunctionFeatureMap`). The default
    /// gives none.
    pub target_attr_features: fn(&str, &[String], bool) -> Vec<String>,
    /// The begin of the nested-name-specifier whose component the parser
    /// is acting on (set around each `act_on_nested_name_*` call): clang
    /// 22's point of instantiation for a class or enumeration completed
    /// as a qualifier (`Sema::nns_poi`).
    pub nns_start: Option<Loc>,
    /// The typedef or alias the last written nested-name-specifier
    /// component's lookup found through a using-declaration, which that
    /// component's use does not diagnose ([`Sema::act_on_nns_component_use`]).
    pub(crate) nns_shadowed_typedef: Option<DeclId>,
    /// GCC's implicit library builtins (`-stdlib=libstdc++`, WP-380): a
    /// call of a recognized C library `ceil` / `floor` / `trunc` /
    /// `round` / `fabs` / `fmin` / `fmax` / `copysign` function folds in
    /// constant evaluation as its `__builtin_` twin, as GCC folds
    /// `::ceil` (spec/sema.md §5.4).
    pub gnu_lib_builtins: bool,
    /// `-fno-builtin` / `-ffreestanding` (clang `LangOptions::NoBuiltin`,
    /// WP-808): no library function is recognized as a builtin
    /// ([`Sema::lib_builtin_info`]), so none gets the implicit attributes
    /// or lowers as its `__builtin_` twin.
    pub no_builtin: bool,
    /// The `-fno-builtin-<name>` names, sorted (clang
    /// `LangOptions::NoBuiltinFuncs`): each is not recognized as a
    /// library builtin; `std-<name>` names a `std` one (WP-808).
    pub no_builtin_fns: Vec<String>,
    /// `-ffreestanding` (clang `LangOptions::Freestanding`): `main` is
    /// an ordinary name ([basic.start.main]/1; WP-1015).
    pub freestanding: bool,
    /// `-f[no-]contracts` (GCC 16.1): whether `pre` and `post` introduce
    /// function contract specifiers; `None` is "exactly at C++26"
    /// (spec/contracts.md §1-§2).
    pub contracts: Option<bool>,
    /// `-f[no-]sized-deallocation` (clang `LangOptions::SizedDeallocation`,
    /// default on; WP-808): off, the sized global `operator delete` and
    /// `operator delete[]` are not declared implicitly, and a global
    /// deallocation lookup never prefers a sized one
    /// ([`Sema::usual_delete_all`]).
    pub sized_deallocation: bool,
    /// Aligned allocation (clang `LangOptions::AlignedAllocation`, on from
    /// C++17; `-f[no-]aligned-allocation`, `-f[no-]aligned-new`; WP-1487):
    /// off, the `std::align_val_t` global allocation and deallocation
    /// functions are not declared implicitly and no new- or
    /// delete-expression passes an alignment ([expr.new]/19,
    /// [expr.delete]/10 are C++17 rules).
    pub aligned_allocation: bool,
    /// `-fcontracts-client-check=`, `-fcontracts-definition-check=`
    /// (spec/contracts.md §6.1, WP-1485): which function contract
    /// assertions a constant evaluation checks (`ContractChecks::
    /// evaluation_checks`, through the Oven bridge).
    pub contract_checks: kiln_ast::stmt::ContractChecks,
    /// `-f[no-]short-enums` (clang `LangOptions::ShortEnums`, default
    /// off): every enumeration without a fixed underlying type is laid
    /// out as a `packed` one (WP-1461).
    pub short_enums: bool,
    /// `-f[no-]char8_t` (clang `LangOptions::Char8`): `None` is the
    /// default, C++20 and later; see [`Sema::char8`].
    pub char8: Option<bool>,
    /// Whether a name is one of clang's library builtins at the clang 22
    /// level or not (clang `Builtin::Context::isBuiltinFunc`'s table, set
    /// by the parser from the preprocessor's): the names a `no_builtin`
    /// attribute accepts (WP-808).
    pub lib_builtin_name: fn(&str, bool) -> bool,
    /// Whether clang knows builtin `name` and constant-evaluates it
    /// (`__has_builtin` and `__has_constexpr_builtin`, the `Constexpr`
    /// markers of clang's `Builtins.td`) for the target, dialect and
    /// `-fclang-compat` level of the query: `None` when clang does not
    /// know it, else `Some(constexpr)`. Set by the parser from the
    /// preprocessor's tables; the default knows no builtin (WP-945, the
    /// never-constant check).
    pub clang_constexpr_builtin: fn(&str, BuiltinQuery) -> Option<bool>,
    /// The never-constant walk looks only at calls of builtins clang
    /// does not constant-evaluate (`never_constant.rs`).
    nc_strict_only: bool,
    /// The functions whose `no_builtin` attribute waits for their
    /// definition (clang checks the declarator's definition kind), with the
    /// attribute's location: a `{` body clears one, `= default` / `=
    /// delete` reports it, the end of the unit reports the rest as
    /// declarations (WP-808).
    pub(crate) no_builtin_pending: Vec<(DeclId, Loc)>,
    /// The command line's FP semantics (`-ffp-model=`, `-ffast-math`, ...).
    /// Without `math_errno` (clang `LangOptions::MathErrno`, the Linux
    /// default on) the errno-setting math library functions are
    /// implicitly `const` (spec/sema.md §5.4, WP-806); the FP pragmas
    /// check their value-changing flags (WP-1744).
    pub fp: kiln_ast::fp::FpOptions,
    /// `-ffp-eval-method=` was given (clang's `FPEvalMethod` is not
    /// `FEM_UnsetOnCommandLine`): `#pragma clang fp reassociate(on)` and
    /// `reciprocal(on)` are errors (WP-1798).
    pub fp_eval_on_command_line: bool,
    /// `-fcomplex-arithmetic=promoted` (clang 22's `-ffp-model=fast`
    /// too): a complex divisor whose element has no wider type is
    /// recorded for clang 22's end-of-TU
    /// `-Whigher-precision-for-complex-division` (WP-1795).
    pub complex_promoted: bool,
    /// clang 22 `LocationOfExcessPrecisionNotSatisfied` and
    /// `ExcessPrecisionNotSatisfied`: the first such division's operator,
    /// and per wider type its count (starting at its index in the list).
    pub(crate) complex_div_unmet: (Option<Loc>, Vec<(QualType, usize)>),
    /// The last tokens the parser consumed while the written-reference
    /// table is on (`Sema::note_consumed_token`): a recorded name's
    /// tokens are checked to be one run of source text
    /// (spec/ast.md §18.2.1).
    pub(crate) recent_toks: written_refs::RecentTokens,
    /// Transient ordinary-lookup provenance carried from the original lookup
    /// to written-reference route recording (WP-3885; empty when off).
    pub(crate) written_walk_prov: lookup::WrittenWalkScratch,
    /// `-fkiln-dump-cfg`: build the graph of every analysed body and
    /// append its dump to [`Sema::cfg_out`] (spec/sema.md §7.5.1).
    pub cfg_dump: bool,
    /// `-fkiln-cfg-stats`: build the graph of every analysed body and
    /// append a line with its size and build time to [`Sema::cfg_out`]
    /// (spec/sema.md §7.5.1).
    pub cfg_stats: bool,
    /// Every call candidate's deduction runs in full: the pre-filters
    /// that return a deduction's early failure without it
    /// (`deduce_call_prefail`, spec/sema.md §6.1) are off. A test hook
    /// (WP-657): the results are the same either way.
    #[doc(hidden)]
    pub full_deduction: bool,
    /// Every function redeclaration search scans its whole lookup entry:
    /// the redeclaration index (`overload/redecl_index.rs`, spec/sema.md
    /// §3) is off. A test hook (WP-658): the results are the same
    /// either way.
    #[doc(hidden)]
    pub full_redecl_scan: bool,
    /// The unit is a prefix: a header being precompiled, or the PCH
    /// producer's snapshot pass that stands in for it (clang
    /// `TU_Prefix`). The end of the unit skips the checks clang leaves
    /// to the unit that includes the header
    /// ([`Self::act_on_end_of_translation_unit`]).
    pub tu_prefix: bool,
    /// The redeclaration index (WP-658).
    pub(crate) redecl_index: overload::redecl_index::RedeclIndex,
    /// The explicit-argument substitution memo of deduction step 1
    /// (WP-661; off under [`Sema::full_deduction`]).
    pub(crate) explicit_memo: templ::explicit_memo::ExplicitMemo,
    /// GCC's `-fpermissive` (default off): the C++26 arithmetic between
    /// different enumerations or an enumeration and a floating type
    /// (P2864, ill-formed) is diagnosed with the C++20/23 deprecation
    /// warning, so GCC-built code still compiles, and `C::C` as a type
    /// names the class ([class.qual]/2 is not enforced; spec/driver.md).
    pub permissive: bool,
    /// The dumps of `-fkiln-dump-cfg` and lines of `-fkiln-cfg-stats`.
    pub cfg_out: String,
    /// `-fkiln-cfg-max-elems`: a body whose graph would hold more
    /// elements gets none; its flow-sensitive warnings are skipped with
    /// `-Rkiln-analysis-skipped` (spec/sema.md §7.5).
    pub cfg_max_elems: usize,
    /// The graph of the body being finished, its vectors reused from
    /// body to body.
    pub(crate) cfg_body: cfg::BodyCfg,
    /// The uninitialized-values analysis' reused buffers (spec/sema.md §7.11).
    pub(crate) uninit_scratch: uninit::Scratch,
    /// The functions (first declarations) clang 22 infers `noreturn`
    /// (`InferredNoReturnAttr`, [`Sema::infer_noreturn`]).
    pub(crate) inferred_noreturn: kiln_source::fx::FxHashSet<DeclId>,
    /// The classes (first declarations) clang infers `[[gsl::Pointer]]`
    /// on from a `std` container's `iterator` typedef naming them
    /// (`Sema::inferGslPointerAttribute`, spec/sema-class.md §5.6).
    pub(crate) gsl_inferred_pointers: kiln_source::fx::FxHashSet<DeclId>,
    /// Set while a typedef is instantiated: its gsl inference runs only
    /// for a pattern naming a dependent type (clang
    /// `TemplateDeclInstantiator::InstantiateTypedefNameDecl`).
    pub(crate) in_typedef_instantiation: bool,
    pub(crate) scopes: scope::ScopeStack,
    /// The current semantic declaration context.
    pub(crate) ctx: DeclId,
    pub(crate) func: Option<stmt::FnState>,
    /// Depth of unevaluated operands (`sizeof`, `alignof`).
    pub(crate) unevaluated: u32,
    /// Depth of the constructs being parsed whose expressions a type that
    /// can be mangled may hold (spec/ast.md §18.12.8, WP-5114).
    pub(crate) mangled_types: u32,
    /// The innermost region being parsed is one no mangled type holds (a
    /// function body, a default member initializer; spec/ast.md §18.12.8).
    pub(crate) unmangled_region: bool,
    /// A region being parsed was entered inside a mangled type (a lambda's
    /// body in a `decltype` operand): everything in it is held, nested
    /// regions included (spec/ast.md §18.12.8).
    pub(crate) held_region: bool,
    /// The id-expression being built is a qualified name that is the
    /// whole operand of unary `&` ([`Sema::act_on_id_expression_in`]).
    pub(crate) address_operand: bool,
    /// C: the `*` being built directly follows a unary `&` (clang's
    /// `IsAfterAmp`; [`Sema::act_on_deref_after_amp`]).
    pub(crate) deref_after_amp: bool,
    /// [`stmt::FnState::volatile_assigns`] outside a function body (a
    /// namespace-scope initializer, a default member initializer).
    pub(crate) volatile_assigns: Vec<ExprId>,
    /// The operands of the `decltype`s being parsed, innermost last: the
    /// unevaluated depth of each and the calls with an incomplete class
    /// prvalue result it deferred ([dcl.type.decltype]/2).
    pub(crate) decltype_calls: Vec<(u32, Vec<deduce::DeferredCall>)>,
    /// The `}` of the innermost braced aggregate list being checked: a
    /// brace-elided sublist's element destructor checks are located
    /// there (`init_dtor.rs`).
    /// The unrecoverable error count when the outermost braced list
    /// being checked started: clang's `InitListChecker::hadError`, which
    /// suppresses "excess elements" once an element failed (WP-420); and
    /// the instantiation depth it started at. A list checked at another
    /// depth (by an instantiation an element needed) saves this and
    /// [`Sema::agg_excess`], starts its own, and restores them (WP-5119).
    pub(crate) agg_error_mark: Option<(u32, usize)>,
    /// An initializer clause was left over in the outermost braced list
    /// being checked at this depth, or (despite the name) an element of
    /// it failed in a SFINAE context, where its error is trapped, not
    /// counted: the initialization failed (clang's `hadError`).
    pub(crate) agg_excess: std::cell::Cell<bool>,
    pub(crate) agg_list_end: Option<Loc>,
    /// Depth of immediate function contexts ([expr.const]/16) entered
    /// by `if consteval`.
    pub(crate) immediate: u32,
    /// Depth of [`Sema::act_on_constant_full_expr`]: the full-expression
    /// ending is a manifestly constant-evaluated constant-expression (no
    /// runtime-behavior warnings, clang's `ConstantEvaluated` context).
    pub(crate) constant_full_expr: u32,
    /// Ending the full-expression of a non-type template argument or of an
    /// alignment-specifier's (or `aligned`'s) argument: an odr-use of a
    /// by-copy capture there reads the captured variable, as clang 22 and
    /// GCC 16.1 do (the text names the closure member;
    /// docs/status/deviations.md, WP-1622, WP-1640).
    pub(crate) capture_reads_variable: bool,
    /// Inside the full-expressions of an initializer dropped after its
    /// diagnostic: an unexpanded pack in them is not reported again
    /// (clang's `AddInitializerToDecl` returns for an invalid variable;
    /// likewise a for-range-initializer, `ActOnCXXForRangeStmt`).
    pub(crate) discarding_init: bool,
    /// The language standard (set by the parser; spellings in notes).
    pub(crate) std: kiln_lex::Std,
    /// `DeclRefExpr`s of the current full-expression that are potential
    /// odr-uses ([basic.def.odr]/4): resolved at the end of the
    /// full-expression (spec/sema.md §5.2).
    pub(crate) pending_odr: Vec<ExprId>,
    /// While sema builds a use the source does not write (a protocol
    /// call, a conversion function call, a literal operator call;
    /// [`Sema::odr_implicit`]): the instantiation depth it builds at. A
    /// name resolved at that depth is recorded `Implicit`, not `Named`
    /// (spec/ast.md §29.6.4).
    pub(crate) odr_implicit_at: Option<usize>,
    /// The function whose definition holds the marks made after its body
    /// was finished (the subobject destructors of a destructor
    /// definition, `act_on_finish_function_body`): the holder of those
    /// records (spec/ast.md §29.6.3).
    pub(crate) odr_holder_fn: Option<DeclId>,
    /// The `DeclRefExpr`s of [`Sema::pending_odr`] built under
    /// [`Sema::odr_implicit_at`], recorded `Implicit` at the end of the
    /// full-expression (only while recording).
    pub(crate) odr_implicit_refs: kiln_source::fx::FxHashSet<ExprId>,
    /// The `DeclRefExpr`s of [`Sema::pending_odr`] naming a variable of
    /// reference type whose initializer that very naming instantiated (a
    /// variable template specialization or a static data member of a class
    /// template specialization, defined at its first reference): they stay
    /// odr-uses at the end of the full-expression although the reference
    /// is usable in constant expressions by then, as clang decides a
    /// reference's non-odr-use when it builds the `DeclRefExpr`, before it
    /// instantiates the definition (`BuildDeclRefExpr`, then
    /// `MarkDeclRefReferenced`; spec/sema.md §5.2, WP-3290).
    pub(crate) ref_odr_at_build: kiln_source::fx::FxHashSet<ExprId>,
    /// `DeclRefExpr`s of the current full-expression, in a dependent
    /// context inside a lambda, naming an enclosing local that might be
    /// usable in constant expressions: the potential captures decided at
    /// the end of the full-expression (clang
    /// `LambdaScopeInfo::PotentialCaptures`; spec/sema-lambda.md §3).
    pub(crate) potential_caps: Vec<ExprId>,
    /// `&m` of members a `packed` attribute may misalign, reported at the
    /// end of the full-expression (`-Waddress-of-packed-member`).
    pub(crate) misaligned: Vec<packed::Misaligned>,
    /// Immediate invocations and references to immediate functions of
    /// the current full-expression, and why escalated functions are
    /// immediate (spec/sema.md §5.10).
    pub(crate) imm: consteval::ImmState,
    /// Classes whose definitions are being processed (incomplete until
    /// their closing brace).
    pub(crate) defining: Vec<DeclId>,
    /// The classes being defined in the contexts an instantiation set
    /// aside (`in_inst_context`): still incomplete there ([class.mem.general]/8;
    /// `struct W { Y<W> y; };` instantiating `Y<W>`'s field `W t`).
    pub(crate) suspended_defining: Vec<DeclId>,
    /// Set while a member access resolved in a template's pattern is
    /// formed again for an instantiation; taken by the next object
    /// completeness check ([`Sema::member_object`]).
    pub(crate) pattern_member_access: bool,
    /// Of those, the ones made invalid by a member of incomplete type
    /// (clang's `Record->setInvalidDecl()` in `CheckFieldDecl`): a later
    /// use that needs them complete fails quietly (spec/sema.md §4.3).
    pub(crate) invalid_defining: kiln_source::fx::FxHashSet<DeclId>,
    /// Enumerations whose definitions are being processed.
    pub(crate) enums: Vec<decl::EnumBuild>,
    /// Block-scope function and `extern` variable declarations, by
    /// enclosing namespace (its first block, so every block of the
    /// namespace matches; an inline namespace is its own namespace, as in
    /// clang) and name: a later namespace-scope declaration redeclares
    /// them ([basic.link]/6, clang's local extern decls).
    pub(crate) local_externs: Vec<(DeclId, kiln_source::symbol::Symbol, DeclId)>,
    /// C: the tags declared in the parameter list of the function
    /// declarator just parsed, in scope in its body if it is a definition
    /// (C23 6.2.1p4, [`Sema::c_inject_param_tags`]).
    pub(crate) c_param_tags: Vec<(kiln_source::symbol::Symbol, DeclId)>,
    /// Block-scope variables whose qualified declarator-id was rejected
    /// (`static T(::a);`, [`qualified_decl::QualifiedDecl::DropLocal`]):
    /// declared invalid in the block, standing for a namespace member, so
    /// a later block-scope redeclaration sees a previous declaration with
    /// linkage (clang pushes the invalid out-of-line declaration on the
    /// block's scope chain; WP-235).
    pub(crate) dropped_qualified_locals: kiln_source::fx::FxHashSet<DeclId>,
    /// The open namespace definitions that pushed a `None` entry on `vis_stack`.
    pub(crate) vis_namespaces: Vec<DeclId>,
    /// Functions declared with a parameter that needed the missing-
    /// `typename` recovery: no qualified redeclaration matches them
    /// (spec/sema-templates.md, clang's invalid declaration).
    pub(crate) missing_typename_fns: kiln_source::fx::FxHashSet<DeclId>,
    /// The latest namespace-scope declaration of each function or
    /// variable with C language linkage, by name ([dcl.link]/6; clang's
    /// extern "C" context, `extern_c.rs`).
    pub(crate) extern_c: kiln_source::fx::FxHashMap<kiln_source::symbol::Symbol, DeclId>,
    /// The constant evaluator of the translation unit (spec/sema.md §8).
    /// Taken out for the duration of an evaluation, so the bridge can
    /// reach the rest of `Sema` (`ensure_body` instantiates through it,
    /// spec/sema-templates.md §4.11); `None` only while one runs. Boxed,
    /// so taking it out and putting it back moves a pointer, not the
    /// evaluator (WP-645).
    pub(crate) oven: Option<Box<Oven>>,
    /// A host-call handler is registered on the Oven, so
    /// `__builtin_kiln_host_call` is declared ([`Sema::set_host_calls`],
    /// spec/host-calls.md §1).
    pub(crate) host_calls: bool,
    /// The implicitly declared global allocation functions.
    pub(crate) global_ops: new_delete::GlobalOps,
    /// Braced-init-list call arguments awaiting their parameter types
    /// (placeholders of [`Sema::act_on_braced_arg`]).
    pub(crate) braced_args: Vec<(ExprId, InitList)>,
    /// The parameters declared so far in each enclosing
    /// parameter-declaration-clause being parsed
    /// ([`Sema::act_on_start_prototype`]).
    pub(crate) prototype_params: Vec<decl::PrototypeFrame>,
    /// The contexts of the qualified declarator-ids being parsed
    /// ([`Sema::act_on_enter_declarator_scope`]), the scope depth each
    /// one's scopes end at, the context to restore, and any prototype
    /// parameters created while the scope was active.
    pub(crate) declarator_records: Vec<decl::DeclaratorScope>,
    /// Parameters created by [`Sema::act_on_prototype_param`] that no
    /// function has adopted yet ([`Sema::create_params`]).
    pub(crate) unowned_params: kiln_source::fx::FxHashSet<DeclId>,
    /// The requires-expression parameter-declaration-clauses being parsed
    /// ([`Sema::act_on_start_requires_params`]), prototype scopes for
    /// `ParamData::scope_depth` alongside `prototype_params`.
    pub(crate) requires_param_scopes: usize,
    /// While a concept's constraint-expression is parsed in a module
    /// interface's purview: the TU-local entities it names, with where and
    /// the closure type of the outermost lambda around the use
    /// ([`Sema::act_concept`] reports the first, [basic.link]/14; WP-1845).
    pub(crate) concept_uses: Option<Vec<(DeclId, Loc, Option<DeclId>)>>,
    /// The declared type (`cv auto`, `auto &`, `auto &&`) of each
    /// decomposition declared in a template, which instantiation
    /// deduces anew (the pattern's own may be deduced, spec/sema.md).
    pub(crate) decomp_written: kiln_source::fx::FxHashMap<DeclId, QualType>,
    /// Instantiated local declarations and closures (their classes and
    /// call operators) by the pattern declaration each was substituted
    /// from, which `Ast::instantiated_from` does not record: the holders
    /// of per-specialization token-less rows (spec/ast.md §18.15.1,
    /// WP-3957). Empty unless written references are recorded.
    pub(crate) written_tl_patterns: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// The instantiated variable whose initializer is being substituted
    /// and the context around it then: a per-specialization token-less row
    /// recorded in that context is held by the variable, as the pattern's
    /// names in the initializer are (spec/ast.md §18.15.1).
    pub(crate) written_tl_claimant: Option<(DeclId, DeclId)>,
    /// The structured binding packs `...xs` declared so far (P1061,
    /// spec/sema.md §4.9).
    pub(crate) binding_packs: kiln_source::fx::FxHashSet<DeclId>,
    /// Constructor parameters that shadow a field, with the field
    /// (clang's `Sema::ShadowingDecls`): `-Wshadow-field-in-constructor`
    /// at the end of the definition unless a modification diagnosed one
    /// first (spec/diag.md §5).
    pub(crate) shadow_ctor: Vec<(DeclId, DeclId)>,
    /// A binding pack decomposed once its element count is known: the
    /// bindings it expanded into, which replace it in its decomposition's
    /// binding list (instantiation maps the pattern pack to them).
    pub(crate) binding_pack_elems: kiln_source::fx::FxHashMap<DeclId, kiln_ast::ListId>,
    /// clang `RefsMinusAssignments`: per local variable, its references
    /// minus those that are the target of a discarded assignment, and
    /// whether it is a condition variable (clang `isCXXCondDecl`)
    /// (`-Wunused-but-set-variable`, [`Self::diagnose_unused_locals`]).
    pub(crate) refs_minus_assign: kiln_source::fx::FxHashMap<DeclId, (i32, bool)>,
    /// The preprocessor's attribute-macro history and its generation, as
    /// last copied by [`Self::sync_attr_macros`] (the fix-it spelling of
    /// `-Wimplicit-fallthrough`).
    pub(crate) attr_macros: (u32, Vec<AttrMacro>),
    /// The declared (placeholder) return type of each function whose
    /// return type was deduced, by first declaration: redeclarations are
    /// matched against it ([dcl.spec.auto.general]/13).
    pub(crate) declared_returns: kiln_source::fx::FxHashMap<DeclId, QualType>,
    /// The type-specifier location of each handler's exception
    /// declaration (clang `getTypeSpecStartLoc`), where the handler-order
    /// warnings point ([except.handle]/4, WP-100).
    pub(crate) handler_type_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Where the first type-specifier was written for a declaration of
    /// dependent type, when not at its name: a substituted function
    /// return type (a member function's, or a function type in a
    /// variable's, data member's, parameter's or typedef's declarator)
    /// that is a function or array is diagnosed there (clang's
    /// `FunctionTypeLoc` begin; [dcl.fct]/11, WP-222, WP-241).
    pub(crate) type_spec_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Where a function declared `noinline`, `always_inline` or
    /// `flatten` begins (its leading attributes included; clang
    /// `Decl::getBeginLoc`): the note of a statement attribute that
    /// overrides it points there (WP-813).
    pub(crate) inline_fn_begin_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Where the outermost `&`/`&&` of a declaration of dependent
    /// reference type was written (`T &m;`): a substitution that forms
    /// a reference to `void` is diagnosed there (clang's
    /// `ReferenceTypeLoc`; [dcl.ref]/1).
    pub(crate) ref_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Where the innermost `*` or `[` of a declaration of dependent type
    /// was written, when it applies to the decl-specifiers (`T *m;`,
    /// `T const *volatile *m;`'s first `*`, `T a[3];`, a type parameter's
    /// `= T *`): a substitution that forms a pointer to (or an array of)
    /// references is diagnosed there, as clang's `TreeTransform` rebuilds
    /// the type at its `TypeLoc` sigil ([dcl.ref]/5, [dcl.array]/1).
    pub(crate) inner_chunk_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// [`Sema::inner_chunk_locs`] of the type parameter default or
    /// alias-declaration type just parsed, adopted by
    /// `act_on_template_param_default` / `act_on_alias_decl`.
    pub(crate) pending_chunk_loc: Loc,
    /// Where a `constexpr` special member function's declaration
    /// begins, when not at its name: a constexpr defaulted special member
    /// of a class with virtual bases is diagnosed there before C++26
    /// (clang `getBeginLoc`; [dcl.fct.def.default]/3, P3533R2).
    pub(crate) constexpr_begin_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// The `FriendDecl` of each friend function (or function template
    /// pattern) declared with a qualified name in a templated class
    /// (`friend void N::f(T);`, `template<class U> friend int
    /// B<T>::g(U, W<T>&);`): its instantiation is declared again with the
    /// row's qualifier (spec/ast.md §23), substituted when dependent, so
    /// it redeclares the member the qualifier names
    /// ([dcl.meaning.general]/2.3, [temp.friend]/1; WP-273, WP-1110).
    pub(crate) friend_fn_decls: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// The qualified friend function `act_on_function` just declared in
    /// a templated class, and whether its match waits for instantiation:
    /// taken by `declare_friend` with its `FriendDecl`.
    pub(crate) pending_qualified_friend: Option<(DeclId, bool)>,
    /// `-Wunsupported-friend` was given for the friend being declared
    /// (its row's `UNSUPPORTED`, spec/ast.md §23).
    pub(crate) pending_unsupported_friend: bool,
    /// The own head and name location of the friend class template
    /// `template<class U> friend class N::X;` being declared, and the
    /// qualifier the parser wrote it with and where that begins: its row
    /// (spec/ast.md §23.1), written by `act_on_friend`.
    pub(crate) pending_friend_class_head: Option<(Option<kiln_ast::ids::TemplateParamListId>, Loc)>,
    pub(crate) pending_friend_class_qual: Option<(kiln_ast::ids::NnsId, Loc)>,
    /// Where `override` / `final` were written on each member function
    /// whose override control is deferred to instantiation (a dependent
    /// class or type; `check_override_control`): the instantiation is
    /// declared with these locations ([class.virtual]/5).
    pub(crate) virt_spec_locs: kiln_source::fx::FxHashMap<DeclId, (Option<Loc>, Option<Loc>)>,
    /// A friend function template of a class template is being
    /// instantiated (`friend_function_template`): a qualified one that
    /// matches no template is not diagnosed (clang).
    pub(crate) instantiating_friend_template: bool,
    /// Functions defined in a class whose body is saved for the end of
    /// the outermost class ([class.mem.general]/7,
    /// `act_on_delayed_body`): a friend template of a class template
    /// specialization instantiated before the body is parsed (a use of
    /// the specialization in a body) is still instantiated from that
    /// definition (clang's `willHaveBody`).
    pub(crate) delayed_bodies: kiln_source::fx::FxHashSet<DeclId>,
    /// While a friend function template of a class template is
    /// redeclared (`friend_function_template`): its pattern's
    /// constraints (type-constraints, requires-clauses) mapped to their
    /// substitution with the specialization's levels, the friend's own
    /// parameters at their retained depth, which redeclaration matching
    /// compares instead ([temp.over.link]/6; clang's
    /// `AreConstraintExpressionsEqual`, WP-446).
    pub(crate) friend_cmp_constraints: kiln_source::fx::FxHashMap<ExprId, ExprId>,
    /// Deferred inputs for lazily populating `friend_cmp_constraints` only if
    /// redeclaration matching actually encounters a prior candidate with
    /// non-identical constraints ([temp.friend], [temp.constr.decl]; WP-4386).
    pub(crate) pending_friend_cmp: Option<PendingFriendCmp>,
    /// While a friend of a class template is redeclared: a friend
    /// function template one of whose constraints names an enclosing
    /// template's parameter, or a non-template friend with a
    /// requires-clause, declares a function (template) of its own, never
    /// one of another scope ([temp.friend]/9; clang's
    /// `FriendConstraintsDependOnEnclosingTemplate`, WP-726, WP-779).
    pub(crate) friend_template_apart: bool,
    /// Where `constinit` was written on each variable declaration that
    /// has it ([dcl.constinit]; WP-159).
    pub(crate) constinit_locs: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Whether each reference variable named so far, whose initializer
    /// is not a plain static lvalue, is constant-initialized (so usable
    /// in constant expressions, [expr.const]/4; WP-231): evaluated once.
    pub(crate) ref_usable: kiln_source::fx::FxHashMap<DeclId, bool>,
    /// The automatic variable a variable's constant value refers to
    /// (P2686R5; [`kiln_oven::automatic_referent`]), by the variable,
    /// once its value is known: a use outside that variable's function
    /// odr-uses it (`Sema::representable_here`).
    pub(crate) auto_referent: kiln_source::fx::FxHashMap<DeclId, Option<DeclId>>,
    /// Loops whose body is a same-line null statement, awaiting their
    /// enclosing compound statement (`-Wempty-body`, WP-191).
    pub(crate) empty_loop_bodies:
        kiln_source::fx::FxHashMap<kiln_ast::StmtId, (EmptyBodyStmt, Loc)>,
    /// The declared placeholder type and decl-specifiers' type location
    /// of each variable of a multi-declarator group in a template
    /// pattern: instantiation checks the group's deductions again
    /// ([dcl.spec.auto.general]/8).
    pub(crate) group_placeholders: kiln_source::fx::FxHashMap<DeclId, (QualType, Loc)>,
    /// Set while [`Sema::act_on_call_name`] builds an unqualified callee:
    /// a function it names is not marked referenced until the call is
    /// known to be non-dependent ([temp.dep.candidate]), and ADL applies
    /// (spec/sema-overload.md §2.2).
    pub(crate) deferring_call_ref: bool,
    /// Set while [`Sema::resolve_single_template_id`] builds the reference
    /// to an early-resolved function template-id, carrying its
    /// `UnresolvedLookupExpr`: its provisional use effects wait in
    /// `special.pending_tid_uses` until committed or dropped (WP-4832).
    pub(crate) deferring_template_id_use: Option<ExprId>,
    /// Set by [`Sema::act_on_call_name`] for a callee the parser
    /// classified; taken by the id-expression it builds.
    pub(crate) classified_call_ref: bool,
    /// Building the type of a function parameter pack's declarator:
    /// a declarator whose type is in error recovers as clang's
    /// `GetFullTypeForDeclarator` does (an erroneous base or chunk is
    /// `int`, a function returning an array or function returns `int`, a
    /// reference to a reference collapses), so the pack check still
    /// runs on it ([dcl.fct]/16; [`Sema::type_for_declarator_at`]).
    pub(crate) declarator_int_recovery: bool,
    /// The declarator whose type is being formed declares a function (not
    /// a typedef, parameter or type-id): its own function type's
    /// parameters are the function's, checked when they are instantiated,
    /// not as a nested function type's ([`Sema::note_nested_params`]).
    pub(crate) declarator_declares_fn: bool,
    /// The declarator whose type is being formed declares a non-static
    /// data member: a variable length array bound that does not fold is
    /// clang's `err_typecheck_field_variable_size` there
    /// ([`Sema::type_for_declarator_at`]).
    pub(crate) declarator_field: bool,
    /// The last [`Sema::type_for_declarator_at`] built its type but left
    /// the declaration invalid (clang `D.setInvalidType(true)` with "build
    /// the type anyway": `exception specifications are not allowed beyond
    /// a single level of indirection`). Taken by the declaration and
    /// parameter actions right after the call.
    pub(crate) declarator_distant_exc: bool,
    /// A redeclaration left out of its entity's redeclaration chain by an
    /// error (an `inline` declaration after a non-inline definition, a
    /// variable redefinition, ...), with the declaration it would have
    /// followed: the attributes it adds after the definition are still
    /// checked against it, as clang merges them first (`after_def.rs`,
    /// WP-1840). `None` for a redeclaration whose attributes clang never
    /// merges (a `static` function after a non-static one). Set by the
    /// declaration action, cleared when the declarator is done.
    pub(crate) after_def_prev: Option<(DeclId, Option<DeclId>)>,
    /// The errors of such a redeclaration (the inline-after-definition,
    /// constexpr-mismatch, redefinition and type-conflict errors), held
    /// until its attributes are checked: clang merges the attributes
    /// first, so their "must precede definition" warning comes before
    /// the errors (`Sema::release_after_def_held`, WP-1848).
    pub(crate) after_def_held: Vec<subst_failed::Stash>,
    /// The "unknown attribute ignored" warnings of the attribute-specifier
    /// being parsed, while one is: clang issues them when the
    /// declaration's attributes are processed, after the syntax errors
    /// later in the list (`Sema::hold_unknown_attrs`, WP-1854).
    pub(crate) unknown_attr_held: Option<Vec<HeldAttrDiag>>,
    /// Set when [`Sema::act_on_decl_spec_only`] reported the held unknown
    /// attributes of its decl-specifier-seq (WP-1882).
    pub(crate) unknown_attrs_reported: bool,
    /// Function types whose Swift parameter ABIs wait for the
    /// declaration's calling convention (`swift_abi.rs`, WP-1745).
    pub(crate) pending_param_abis: Vec<swift_abi::PendingParamAbis>,
    /// While a declarator part that may name `this` is parsed (a trailing
    /// return type): `Some`, holding the first `this` used there
    /// ([`Sema::act_on_start_this_watch`]).
    pub(crate) this_watch: class::ThisWatch,
    /// The diagnostic an alias-declaration's type-id left for its name: a
    /// variable length array bound at namespace or class scope folded
    /// (`-Wgnu-folding-constant`) or rejected (clang
    /// `CheckTypedefForVariablyModifiedType` on the `TypeAliasDecl`).
    pub(crate) pending_alias_vla: Option<DiagId>,
    /// Replaying a non-dependent class-scope using-declaration of a
    /// pattern: clang walks the pattern's shadow list, which is newest
    /// first, so the instantiation's shadows come in reverse (WP-159).
    pub(crate) reverse_using_shadows: bool,
    /// The type `__builtin_va_list` names (its typedef sugar; the `A` of
    /// a builtin signature), once declared.
    pub(crate) va_list_type: Option<QualType>,
    /// The types of the implicit typedefs `__int128_t` and `__uint128_t`
    /// ([`builtins::declare_int128_typedefs`]).
    pub(crate) int128_typedefs: [Option<QualType>; 2],
    /// The typedefs and alias-declarations naming an ext vector type
    /// directly, in declaration order: an element access names its
    /// result through the first that matches (clang `ExtVectorDecls`).
    pub(crate) ext_vector_typedefs: Vec<DeclId>,
    /// Splices whose operand was read as a frozen constant without an
    /// Oven evaluation (spec/reflection.md §5, the splice fast path);
    /// handed to the Oven's report by [`Sema::into_parts`].
    pub(crate) splice_fast: u64,
    /// The `typeid` expression operands being formed, innermost last:
    /// the open lambda count and the unevaluated depth inside each
    /// ([`Sema::enter_typeid_operand`]; [expr.prim.splice]/2.1.4
    /// disregards the effect of an enclosing `typeid`).
    pub(crate) typeid_operands: Vec<(usize, u32)>,
    /// The `std::meta::substitute` memo (spec/reflection.md §3.3).
    pub(crate) meta_subst: meta::SubstMemo,
    /// The placeholder [`Sema::lend_oven`] leaves in a bridge callback's
    /// Oven slot while the running Oven is lent, kept for the next loan
    /// (a loan allocates no Oven of its own).
    pub(crate) spare_oven: Option<Box<Oven>>,
    /// An evaluation session's records while one of its runs runs
    /// (spec/eval-session.md §5.1, §7); `None` otherwise.
    pub(crate) eval_replay: Option<Box<session::Replay>>,
    /// The open key scopes of the written-reference table's substitution
    /// keys (spec/ast.md §18.14.3); empty with the keys off.
    pub(crate) key_scopes: written_keys::KeyScopes,
    /// The written-reference owner while deducing an alias guide.
    pub(crate) alias_guide_scope: Option<written_specs::AliasGuideScope>,
    /// The made-by kind of the rows recorded under the specialization key
    /// override (`WrittenRefs::spec_key`) it was set with (§18.14.12).
    pub(crate) spec_key_kind: Option<((u32, DeclId), kiln_ast::written_refs::SpecUnkeyedKind)>,
    /// Live-cache provenance for alias substitution and constraints.
    pub(crate) written_memos: written_memos::WrittenMemos,
    /// The lookup-time marks' notes (spec/ast.md §18.17); empty with the
    /// marks off.
    pub(crate) lmarks: written_marks::LookupMarks,
    /// Transient capture/rewrite scratch for NTTP overload-set resolution
    /// (WP-3826).
    pub(crate) nttp_resolve: templ::NttpResolveScratch,
    /// Overload resolution's pooled candidate sets and counters
    /// (spec/sema-overload.md §1.4).
    pub(crate) ovl: overload::OverloadScratch,
    /// Notes the next error takes (the user-declared candidates of an
    /// operator whose built-in fallback fails, spec/sema-overload.md
    /// §6.2): set and cleared around the fallback.
    pub(crate) trailing_notes: std::cell::RefCell<Vec<Diag>>,
    /// The elements without an initializer whose value-initialization is
    /// being checked, innermost last: each error emitted meanwhile takes
    /// clang's `note_in_omitted_aggregate_initializer` for each, innermost
    /// first ([`Sema::with_omitted_init`]). Built into notes only when an
    /// error fires.
    pub(crate) omitted_inits: Vec<init::OmittedInit>,
    /// The errors [`Sema::emit`] was given, whether it printed, captured
    /// (a SFINAE context, a held-back typo) or suppressed them: what
    /// proves a failed instantiation step was diagnosed
    /// ([`Sema::failure_mark`]; spec/sema-templates.md §4.6, WP-1054).
    pub(crate) failures: std::cell::Cell<u64>,
    /// Non-captured, non-SFINAE-trapped error or SFINAE-failure-class
    /// diagnostics (`DiagClass::Error`, `is_default_error()`, or
    /// `is_sfinae_failure()`) seen by [`Sema::emit`], regardless of mapped
    /// severity (such as downgraded `-Wno-error=...` or suppressed `-Wno-...`).
    /// Keeps `alias_cache` from caching recovered or SFINAE-failing alias
    /// substitutions without inhibiting caching of clean aliases whose body
    /// ran a nested SFINAE probe (WP-4828).
    pub(crate) emitted_failures: std::cell::Cell<u64>,
    /// The parser's nesting depth of GNU `__extension__`. It silences
    /// default-off extension diagnostics in this scope (clang's
    /// `ExtensionRAIIObject` and `AllExtensionsSilenced`).
    /// Substitution failures still reach the active SFINAE trap
    /// (spec/parse.md "`__extension__`").
    pub extensions_silenced: std::cell::Cell<u32>,
    /// The designator warnings of a braced list checked in a template
    /// definition, by its semantic `InitListExpr`: an instantiation
    /// shares the non-dependent list but issues them again, as clang's
    /// re-checked list does (spec/sema.md §3.7, WP-196).
    pub(crate) designator_rewarn: kiln_source::fx::FxHashMap<ExprId, Vec<Diag>>,
    /// The `-Wnull-dereference` warnings of a template definition, by
    /// the dereference they point at, numbered in the order they were
    /// checked: an instantiation sharing the non-dependent expression
    /// issues them again, as clang's rebuilt one does (spec/sema.md
    /// §5.15, WP-235).
    pub(crate) null_deref_rewarn: kiln_source::fx::FxHashMap<ExprId, (usize, Diag)>,
    /// The always-non-null comparison warnings of a template definition,
    /// by the operand they point at: an instantiation sharing the
    /// non-dependent operand issues them again, as clang's rebuilt
    /// comparison does (spec/sema.md §5.26).
    pub(crate) null_compare_rewarn: kiln_source::fx::FxHashMap<ExprId, (usize, Diag)>,
    /// The non-dependent variadic arguments of a template definition's
    /// calls that the instantiation must diagnose (a `void` or non-trivial
    /// class argument), with the callee kind: clang checks them only in
    /// the instantiation, which shares the call (spec/sema.md §5.19).
    pub(crate) vararg_recheck: kiln_source::fx::FxHashMap<ExprId, u8>,
    /// The non-dependent calls of a template definition to a function
    /// with an argument-dependent `diagnose_if`, by their first converted
    /// argument: the function, the converted arguments and where to
    /// diagnose. clang checks them only in the instantiation, which shares
    /// the call (spec/sema.md "The `diagnose_if` attribute").
    pub(crate) diagnose_if_recheck: kiln_source::fx::FxHashMap<ExprId, (DeclId, Vec<ExprId>, Loc)>,
    /// Whether the translation unit has a `diagnose_if` attribute: until
    /// it does, calls and uses skip looking for one.
    pub(crate) any_diagnose_if: bool,
    /// The null dereferences warned about per instantiation context
    /// (`queue_null_deref`).
    pub(crate) null_deref_seen: kiln_source::fx::FxHashSet<(ExprId, u64)>,
    /// Pre-C++20 references to non-addressable `std` functions already warned
    /// about (`diagnose_non_addressable_std_fn`), avoiding duplicate warnings
    /// when a single expression is checked at both conversion and decay.
    pub(crate) std_non_addr_warned: kiln_source::fx::FxHashSet<ExprId>,
    /// The warnings of the list being checked in a template definition,
    /// collected for `designator_rewarn`.
    pub(crate) designator_pending: Option<Vec<Diag>>,
    /// The designated lists open in a template definition (the outermost
    /// clears [`Sema::written_lists`] when it ends).
    pub(crate) designated_depth: u32,
    /// The written form recorded for each designated list of the
    /// outermost one being checked, by its braces: an enclosing list's
    /// written form reuses its nested lists' instead of building them
    /// again, so a nest of N lists records O(N) nodes, not O(N^2)
    /// (WP-2478; spec/ast.md §5.6).
    pub(crate) written_lists: kiln_source::fx::FxHashMap<(Loc, Loc), ExprId>,
    /// Callees whose function is not marked referenced yet (see
    /// `deferring_call_ref`), resolved by [`Sema::act_on_call`].
    pub(crate) deferred_call_refs: Vec<(ExprId, DeclId)>,
    /// Classes being defined, innermost last (spec/sema-class.md §8.3).
    pub(crate) classes: Vec<class::ClassBuild>,
    /// The class stacks set aside by each enclosing instantiation
    /// context, outermost first: a class still being defined there keeps
    /// its friends for access checks made inside the instantiation
    /// (spec/sema-class.md §8.3).
    pub(crate) suspended_classes: Vec<Vec<class::ClassBuild>>,
    /// Which implicit special members each class has declared
    /// (`SpecialKind::bit`s; spec/sema-class.md §4.1).
    pub(crate) implicit_declared: kiln_source::fx::FxHashMap<DeclId, u8>,
    /// Special-member state (spec/sema-class.md §8.3).
    pub(crate) special: class::SpecialState,
    /// Access checks delayed until their declaration exists
    /// (spec/sema-class.md §2.4), tagged with a recording sequence number.
    pub(crate) delayed_access: Vec<(u64, class::AccessCheck)>,
    /// `delayed_access.len()`, the context and whether the checks are
    /// dropped ([temp.spec.general]/6) at each open delay point,
    /// innermost last.
    pub(crate) delayed_access_depth: Vec<(usize, DeclId, bool)>,
    /// Deprecation warnings held by the open delay points (with the
    /// 1-based depth of the point holding them and a recording sequence
    /// number), emitted when the declaration they belong to is formed
    /// and is not deprecated (spec/sema.md "Deprecation warnings").
    pub(crate) delayed_deprecations: Vec<(usize, Diag, bool, u64)>,
    /// Monotonic sequence counter shared by `delayed_access` and
    /// `delayed_deprecations` so interleaved delayed diagnostics flush in
    /// recording order (clang's single `ParsingDeclRAIIObject` pool).
    pub(crate) delayed_diag_seq: u64,
    /// The open deprecation delay points: the context each was opened in.
    pub(crate) depr_points: Vec<(DeclId, bool, Option<DeclId>)>,
    /// The declaration whose initializer is being parsed: a use in it is
    /// in that declaration's context for deprecation.
    pub(crate) depr_init: Option<DeclId>,
    /// The static data member whose in-class initializer is being parsed:
    /// suppresses deprecation/availability warnings in its context without
    /// making the class member a module-exposure owner ([basic.link]/15.1.2).
    pub(crate) member_depr_init: Option<DeclId>,
    /// The next delay point drops its checks (the declaration of an
    /// explicit instantiation or specialization; [`Sema::exempt_next_delayed_access`]).
    pub(crate) exempt_next_delay: bool,
    /// A standard conversion is being applied for an explicit cast (a
    /// complex-to-real conversion is then allowed; clang's
    /// `isCast(CCK)`).
    pub(crate) explicit_conv: bool,
    /// A C-style or functional cast is converting a pointer to a base
    /// class: the base may be inaccessible ([expr.cast]/4, clang's
    /// `IgnoreBaseAccess`).
    pub(crate) cast_ignores_base_access: bool,
    /// Access checks in a class template pattern (or partial
    /// specialization) that passed only because the class may instantiate
    /// to a befriended specialization, keyed by the pattern's first
    /// declaration; re-run in each instantiation (clang's dependent access
    /// diagnostics; spec/sema-templates.md §4.8). Those made in a
    /// requires-expression's requirements are keyed by its
    /// `RequiresExprBody` and re-run where it is evaluated
    /// ([`Sema::replay_requires_access`]).
    pub(crate) dependent_access: kiln_source::fx::FxHashMap<DeclId, Vec<class::AccessCheck>>,
    /// Set by the access check when friendship came only from such a
    /// befriended specialization.
    pub(crate) speculative_friend: std::cell::Cell<bool>,
    /// Namespace `std::meta` (primary context) once found: the associated
    /// namespace of `std::meta::info` for ADL (`overload/adl.rs`).
    pub(crate) std_meta_ns: std::cell::Cell<Option<DeclId>>,
    /// Access errors reported, as (member, location, innermost context),
    /// so a replayed check does not repeat one its instantiation redid.
    pub(crate) access_failed: kiln_source::fx::FxHashSet<(DeclId, Loc, DeclId)>,
    /// True while [`Sema::replay_dependent_access`] runs.
    pub(crate) replaying_access: bool,
    /// While [`Sema::replay_requires_access`] runs: set when a replayed
    /// check passes only speculatively again (instead of recording it).
    pub(crate) requires_access_replay: Option<bool>,
    /// The entity a failed initialization names in place of "a variable"
    /// (clang `InitializedEntity::EK_Temporary` "a value" for `T{x}`,
    /// `EK_New` "a new value"): a `sema_init_conversion_failed` select.
    pub(crate) init_entity: Option<&'static str>,
    /// The warning of the last usual arithmetic conversions (C++20's
    /// deprecated enumeration operands), for the caller to report at the
    /// operator ([`Sema::report_arith_warning`]).
    pub(crate) arith_warning: Option<conv::ConvError>,
    /// The variable whose initializer is being analysed (the entity of a
    /// top-level initializer list while [`Sema::init_entity`] is `None`;
    /// a flexible array member's initialization, §5.8).
    pub(crate) init_var: Option<DeclId>,
    /// The context access is checked from while a namespace-scope alias
    /// template is substituted in its own context: the use's
    /// (spec/sema-class.md §2.4, clang's `CheckTemplateIdType`).
    pub(crate) access_ctx: Option<DeclId>,
    /// Bumped by every access check that is not trivially satisfied (an
    /// alias template specialization whose substitution made one is not
    /// cached: its result depends on the context).
    pub(crate) access_checks: u32,
    /// The current full-expression's cleanup state (spec/sema-class.md
    /// §5.3).
    pub(crate) cleanup: class::CleanupState,
    /// The cleanup states of the enclosing full-expressions around
    /// unevaluated operands, innermost last.
    pub(crate) cleanup_saved: Vec<class::CleanupState>,
    /// The cleanup state at the start of each constant-expression being
    /// parsed, innermost last ([`Sema::enter_constant_evaluated`]).
    pub(crate) cleanup_marks: Vec<class::CleanupState>,
    /// The enclosing full-expression's pending cleanups at the start of a
    /// constant-expression that is completed later (a template argument
    /// converted while that full-expression is built), keyed by the
    /// constant-expression; restored by
    /// [`Sema::act_on_constant_full_expr`] (spec/sema-class.md §5.3).
    pub(crate) constant_outer_cleanups: kiln_source::fx::FxHashMap<ExprId, class::CleanupState>,
    /// Implicit special members being defined (spec/sema-class.md §4.5),
    /// innermost last: diagnostics emitted meanwhile get the note `in
    /// implicit ... for 'T' first required here`.
    pub(crate) synth: Vec<class::SynthContext>,
    /// Classes whose vtables are used ([basic.def.odr]/8; clang
    /// `VTableUses`), with the use: their virtual members are marked
    /// referenced at the end of the TU (spec/sema-class.md §3.5).
    pub(crate) vtable_uses: Vec<(DeclId, Loc)>,
    /// The classes ever pushed on `vtable_uses` (first declarations).
    pub(crate) vtables_used: kiln_source::fx::FxHashSet<DeclId>,
    /// The final overriders in each used vtable, by class (first
    /// declaration; `class/virtual/used.rs`, WP-414): each use of a
    /// vtable re-marks its bases' overriders, so a lattice computed them
    /// once per use and class.
    pub(crate) vtable_finals: kiln_source::fx::FxHashMap<DeclId, std::sync::Arc<[DeclId]>>,
    /// Module classes whose vtables are defined here even when their key
    /// function is defined in another unit (clang `DefinitionRequired`;
    /// spec/modules.md §7).
    pub(crate) module_vtables: kiln_source::fx::FxHashSet<DeclId>,
    /// The depth of `synth` whose notes were last printed (clang
    /// `LastEmittedCodeSynthesisContextDepth`).
    pub(crate) synth_noted: std::cell::Cell<usize>,
    /// The reused stack of the expression walks ([`Sema::take_walk_stack`]):
    /// a walk takes it, cleared, and puts it back, so a full-expression
    /// check allocates no stack per call (WP-645). A nested walk finds it
    /// empty and starts its own.
    pub(crate) walk_stack: std::cell::RefCell<Vec<ExprId>>,
    /// The name-classification memo ([`Sema::classify_name`], spec/parse.md
    /// §2.5): results valid while [`Sema::lookup_stamp`] is unchanged.
    pub(crate) classify_memo: std::cell::RefCell<decl::ClassifyMemo>,
    /// The last few [`Sema::begin_loc`] answers. A call of a chain
    /// `x.f().f()...` asks for its begin (or its callee's) when built,
    /// and the walk stops at an answer for the previous call, so the
    /// chain costs O(N), not O(N^2) (WP-2201).
    pub(crate) begin_memo: std::cell::Cell<expr::BeginMemo>,
    /// Imported functions (first declarations) whose bodies
    /// [`Sema::note_imported_body_used`] walked: a memo, walking one again
    /// hands nothing new (spec/modules.md §7, WP-1832).
    pub(crate) imported_bodies_walked: kiln_source::fx::FxHashSet<DeclId>,
    /// Inside [`Sema::in_inst_context`]: the [`Sema::parse_anchor`] of
    /// the context the outermost switch left, where a definition handed
    /// to codegen from inside the instantiation goes (`None` outside).
    pub(crate) inst_outer_anchor: Option<templ::class::OuterAnchor>,
    /// [`Sema::walk_stack`] for the implicit-conversion walk, whose work
    /// items carry the context location.
    pub(crate) conv_walk_stack: Vec<(ExprId, Loc, bool)>,
    /// The reused buffers of [`Sema::exprs_equivalent`] (WP-645).
    pub(crate) equiv_scratch: EquivRollbackScratch,
    /// The reused argument and option buffers of call-candidate
    /// deductions, one entry per nesting level (WP-657).
    pub(crate) cand_scratch: Vec<(Vec<overload::ArgInfo>, Vec<overload::IcsOptions>)>,
    /// The reused template-parameter buffers of deductions, one entry per
    /// nesting level (WP-657).
    pub(crate) deduce_scratch: Vec<Vec<DeclId>>,
    /// Delegating constructors and their targets, checked for cycles at
    /// the end of the translation unit ([class.base.init]/6).
    pub(crate) delegating: Vec<(DeclId, DeclId, Loc)>,
    /// C tentative definitions, completed at the end of the translation
    /// unit (`c_decl`, C23 6.9.2p2; WP-1286).
    pub(crate) c_tentatives: Vec<DeclId>,
    /// Functions and variables odr-used while undefined, as first
    /// declarations with their first such use, in use order (clang
    /// `UndefinedButUsed`), checked at the end of the translation unit
    /// (`undefined_used.rs`).
    pub(crate) undefined_used: Vec<(DeclId, Loc)>,
    /// The first declarations in [`Sema::undefined_used`].
    pub(crate) undefined_used_seen: kiln_source::fx::FxHashSet<DeclId>,
    /// The subobject the next constructor call initializes, set by a
    /// mem-initializer and consumed by the outermost constructor call it
    /// builds (clang's `InitializedEntity` for bases, members and
    /// delegation; spec/sema-class.md §4.9).
    pub(crate) ctor_entity: Option<(class::InitEntity, kiln_ast::expr::ConstructionKind)>,
    /// The type a failed constructor call names instead of the class:
    /// the reference a list-initialized temporary binds to (`'const E &'`,
    /// clang's entity type). Set around that construction only.
    pub(crate) ctor_diag_ty: Option<QualType>,
    /// The `{` of the braced list a variable is direct-list-initialized
    /// from and the variable's name (or the type of a `T{...}`
    /// temporary): the copy a single element of an aggregate class makes
    /// begins there ([dcl.init.list]/3.2, clang's construction range;
    /// spec/ast.md §21.2). Set around that initialization only.
    pub(crate) direct_list_entity: Option<(Loc, Loc)>,
    /// The "passing argument to parameter here" note of a non-aggregate
    /// class parameter list-initialized from a braced argument (`f({1})`):
    /// taken by the outermost list constructor call, whose explicit or
    /// deleted constructor error carries it (clang `PrintInitLocationNote`).
    pub(crate) list_param_note: Option<Diag>,
    /// The (class, `{` of the list) pairs whose initializer-list
    /// constructor call is being built (`init_list_ctor_init`): the
    /// visited guard that stops a list re-entering the same class's
    /// initializer-list constructor selection through a reference
    /// parameter's temporary (WP-962, an unbounded recursion).
    pub(crate) list_ctor_active: Vec<(DeclId, Loc)>,
    /// The aggregate temporary (and the reference's location) being
    /// list-initialized for a reference: the first `excess elements`
    /// error inside it takes clang's reference note (spec/sema.md).
    pub(crate) ref_temp_note: std::cell::Cell<Option<(QualType, Loc)>>,
    /// The mem-initializers of the constructor definition being parsed
    /// (spec/sema-class.md §4.9).
    pub(crate) mem_inits: class::MemInitState,
    /// Materialized temporaries collected for P2718 range-for lifetime
    /// extension (spec/sema-class.md §5.4).
    pub(crate) extend_collector: Option<Vec<ExprId>>,
    /// Diagnostics held back while a range-based `for` step runs, so
    /// clang's trailing notes (`when looking up 'begin' function...`)
    /// can be attached to the last of them (`range_for.rs`). The `usize`
    /// is the instantiation-stack length when the capture began: only
    /// diagnostics of the step itself are held, never one from an
    /// instantiation the step started (a SFINAE context traps those,
    /// [temp.deduct.general]/8, also WP-271's converting-constructor
    /// deduction for a rewritten `operator==`; a hard error keeps its
    /// context notes). With the `bool` set (the empty-pack length
    /// sweep, `templ/pack.rs`), diagnostics of the checking frames the
    /// held step pushes (prior-argument substitution and the like, not an
    /// instantiation nor a SFINAE boundary) are held too: what the step
    /// substitutes is discarded, and clang never forms it.
    pub(crate) diag_capture: std::cell::RefCell<Option<subst_failed::DiagCapture>>,
    /// The trap ledger: declarations made invalid while their errors were
    /// trapped, waiting for the trap's end (`subst_failed.rs`, WP-3281).
    pub(crate) subst_ledger: std::cell::RefCell<subst_failed::SubstLedger>,
    /// The "no member named" errors of qualified-ids held back until the
    /// end of the enclosing expression statement (clang's delayed typo
    /// correction, `TypoExpr`), while `typo_delay` is non-zero
    /// ([`Sema::begin_delayed_typos`], WP-308), in order.
    delayed_typos: Vec<HeldTypo>,
    /// The nesting depth of [`Sema::begin_delayed_typos`].
    typo_delay: u32,
    /// How many delayed-typo diagnostics were reported or held so far
    /// (also the sequence number of the next one, [`Sema::typo_mark`]).
    typo_count: u32,
    /// The recovery expressions that stand for a delayed typo (clang's
    /// `TypoExpr`s), reported or held ([`Sema::correct_delayed_typos_in`]).
    typo_exprs: kiln_source::fx::FxHashSet<ExprId>,
    /// Delayed typos whose expression the parser dropped without
    /// finishing it ([`Sema::drop_delayed_typos`]): clang never corrects
    /// such a `TypoExpr` and reports it at the end of the translation
    /// unit (WP-330).
    dropped_typos: Vec<Diag>,
    /// How many [`TypoSpec`]s are open (each holds the engine once).
    open_specs: u32,
    /// While specs are open: each recovery expression built, with the
    /// held-diagnostic count then (an error is the failure of the first
    /// recovery expression built after it).
    spec_failures: Vec<(ExprId, usize)>,
    /// While specs are open: the held diagnostics that are typo
    /// corrections themselves, never a failure of a speculation.
    spec_exempt: kiln_source::fx::FxHashSet<usize>,
    /// The scope depth at the point of instantiation (clang numbers the
    /// implicit `__begin`/`__end` variables of an instantiated dependent
    /// range-based `for` from `getCurScope()`); set by the outermost
    /// `in_inst_context`.
    pub(crate) range_for_outer_depth: Option<usize>,
    /// The active parse scope stack moved aside by the outermost
    /// `in_inst_context` (restored when it returns). Zero-cost: used only when
    /// written references are enabled to test whether Clang's instantiation-
    /// scope lookup can see a dependent range-for's definition-context operator
    /// (`KnownDivergenceKind::RangeForDefinitionLookup`, WP-4786).
    pub(crate) inst_outer_scopes: Option<scope::ScopeStack>,
    /// The variadic argument whose copy ([conv.lval]/3.2) is being
    /// initialized ([`Sema::check_variadic_args`]): copying it again while
    /// that runs is the copy selecting a variadic constructor that takes
    /// the object through its ellipsis, which never ends.
    pub(crate) vararg_copying: Option<ExprId>,
    /// The location of a condition that is clang 19's speculative typo
    /// correction: clang converts the uncorrected `TypoExpr` to `bool`
    /// (a no-op) and so never checks the corrected expression's
    /// conversion ([`Sema::act_on_condition`]).
    pub(crate) cond_typo_at: Loc,
    /// [`Sema::note_condition_typo`]'s location, taken by the next
    /// [`Sema::act_on_condition`].
    pending_cond_typo: Loc,
    /// The expressions that stand for clang's `ExprError` (a name lookup
    /// found nothing): an initializer holding one is not performed
    /// ([`Sema::is_expr_error`], clang's `ActOnInitializerError`).
    expr_errors: kiln_source::fx::FxHashSet<ExprId>,
    /// The C++26 rule for deleting a pointer to an incomplete type
    /// (P3144), as the parser last passed it to
    /// [`Sema::act_on_cxx_delete`]; reused when a dependent
    /// delete-expression is instantiated.
    pub(crate) delete_cxx26: bool,
    /// Member functions whose *noexcept-specifier* awaits replay
    /// (`ExcSpec::Deferred`, spec/sema-class.md §2.7).
    pub(crate) unparsed_exc: kiln_source::fx::FxHashSet<DeclId>,
    /// Redeclarations whose exception specification was not known when
    /// they were declared (a friend's, saved for its complete-class
    /// context or left uninstantiated), paired with the previous
    /// declaration: compared once it is (clang's
    /// `DelayedEquivalentExceptionSpecChecks`, spec/sema.md §4.7).
    pub(crate) delayed_exc_equiv: Vec<(DeclId, DeclId)>,
    /// Parameters whose default argument waits for its complete-class
    /// context, with the argument's location: a use before then is
    /// clang's "use of default argument to function ... that is declared
    /// later in class" ([class.mem.general]/7).
    pub(crate) unparsed_default_args: kiln_source::fx::FxHashMap<DeclId, Loc>,
    /// Members of class template specializations whose dependent
    /// *noexcept-specifier* is instantiated when needed ([temp.inst]/14,
    /// clang's `EST_Uninstantiated`): the first declaration maps to its
    /// pattern; its type carries `ExcSpec::Deferred(pattern)`.
    pub(crate) uninstantiated_exc: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// Specializations whose non-dependent `noexcept(expr)` was copied
    /// from the pattern and is not resolved yet: the first declaration
    /// maps to the operand, marked when resolved
    /// ([`Sema::note_copied_exc_spec`]).
    pub(crate) copied_exc_marks: kiln_source::fx::FxHashMap<DeclId, ExprId>,
    /// The `)` of each dynamic exception specification naming a
    /// dependent type, by its types (function types are interned, so a
    /// declaration's list may be an earlier one's): where clang reports a type its
    /// substitution makes invalid ([except.spec]/2; `SubstExceptionSpec`
    /// at the function type's end).
    pub(crate) dyn_exc_rparen: kiln_source::fx::FxHashMap<Vec<QualType>, Vec<Loc>>,
    /// Destructors first declared without an exception specification
    /// (clang `hasImplicitExceptionSpec`, which reads the type as
    /// written): their type's `ExcSpec::Deferred` is later replaced by
    /// the computed specification, which a redeclaration still compares
    /// as implicit ([except.spec]/4, DR1492).
    pub(crate) implicit_exc_dtors: kiln_source::fx::FxHashSet<DeclId>,
    /// Function template specializations and members of class template
    /// specializations whose dependent annotations are substituted when
    /// needed (spec/annotations.md §5): the specialization maps to its
    /// pattern.
    pub(crate) uninstantiated_annots: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// Set while the parser reads a base-specifier's
    /// attribute-specifier-seq: an annotation operand naming a pack is
    /// kept, since the base-specifier may turn out to be a pack expansion
    /// whose pattern includes it ([temp.variadic]/5.4; WP-867). The
    /// parser checks it once the `...` is known
    /// ([`Sema::check_base_annotation_packs`]).
    pub(crate) base_annotation_packs: bool,
    /// The annotation each annotation attribute already produced: one
    /// written on a declaration's leading attribute-specifier-seq
    /// appertains to every declarator's entity and is one annotation
    /// ([dcl.attr.annotation]/3; `[[=1]] int x, y;`).
    pub(crate) annot_of_attr: kiln_source::fx::FxHashMap<kiln_ast::AttrId, kiln_ast::annot::AnnId>,
    /// Whether each complete class type already used as an annotation's
    /// type is copy constructible (`check_annotation_copyable`): one
    /// trait evaluation per type, not per annotation.
    pub(crate) annot_copyable: kiln_source::fx::FxHashMap<QualType, bool>,
    /// The enclosing function's state and the scopes pushed for a member
    /// function definition, saved by `act_on_start_function_def` while a
    /// (local class's or out-of-line) member function body is analysed.
    pub(crate) fn_saved: Vec<class::SavedFn>,
    /// Names of non-static members whose meaning depends on the operand
    /// they appear in (spec/sema-class.md §2.5/§2.6): `&C::m` forms a
    /// pointer to member, anything else needs an object.
    pub(crate) member_refs: kiln_source::fx::FxHashMap<ExprId, class::MemberRef>,
    /// The expressions a splice-expression designating an object built
    /// other than as a variable or member reference (an element, a
    /// template parameter object): `decltype` of the unparenthesized
    /// splice is the object's type, not a reference ([dcl.type.decltype]/1.4;
    /// `Sema::decltype_of`). Filled only by object splices.
    pub(crate) splice_objects: kiln_source::fx::FxHashSet<ExprId>,
    /// The non-member candidates of the operator expression being rebuilt
    /// by a substitution (its definition-context set,
    /// `Ast::dependent_oper_candidates`, or the operator
    /// function a non-dependent expression selected at the definition),
    /// taken by the next [`Sema::oper_set`] instead of an unqualified
    /// lookup in the instantiation's context; `true` when
    /// argument-dependent lookup is added.
    pub(crate) oper_override: Option<overload::oper::OperRebuild>,
    /// Before C++17: the copy or move constructor of the elidable copy of
    /// a prvalue of class type that initializes an object of its class
    /// ([class.copy.elision]/1.3 of C++14), keyed by the prvalue. The copy
    /// is not built (the prvalue initializes the object, as codegen
    /// elides it); it is checked when the initialization is, and
    /// `noexcept` sees it ([except.spec]/6, [`Sema::can_throw`]). Empty
    /// from C++17 on.
    pub(crate) elided_ctors: kiln_source::fx::FxHashMap<ExprId, DeclId>,
    /// The next [`Sema::check_elided_ctor`] checks the copy of the
    /// temporary of a copy-initialization by user-defined conversion
    /// (the second step, C++11/14 [dcl.init]/17.6.3): its argument takes
    /// no user-defined conversion ([over.best.ics]/4).
    pub(crate) temp_copy_second_step: bool,
    /// The class the last `friend class X;` declared ([`TagUse::Friend`]),
    /// taken by [`Sema::act_on_friend`] as the `FriendDecl`'s owned tag.
    pub(crate) friend_tag: Option<DeclId>,
    /// The tag lookup decision carried to the next friend declaration.
    pub(crate) pending_friend_tag_binding: Option<kiln_ast::friend_form::FriendBinding>,
    /// Set by the parser for the class declaration after an extraneous
    /// `template<>` (`template<> struct S;`): clang's
    /// `err_template_tag_noparams`, emitted by [`Sema::act_on_tag`] (after
    /// the class-specifier's own errors, as clang's `ActOnTag`). One
    /// naming a non-template class is also clang's "specialization of
    /// member does not specialize an instantiated member".
    pub extraneous_tag_head: Option<Diag>,
    /// Set by the parser for a class declared inside another declaration
    /// (a parameter, a type-id, a condition): it consumes no template
    /// head, which belongs to the enclosing declaration ([temp.pre]/1;
    /// `template<class T> using A = struct S {};` declares no class
    /// template). Read and cleared by [`Sema::act_on_tag`].
    pub nested_tag: bool,
    /// Set when the last declarator's type was diagnosed invalid in a
    /// way clang records on its `Declarator` (an unexpanded pack,
    /// [temp.variadic]/12): clang's `ParseDeclGroup` reuses the
    /// declarator, so the flag sticks and the group's later declarators
    /// are parsed but not declared ([`Sema::take_declarator_type_invalid`]).
    pub(crate) declarator_type_invalid: bool,
    /// The "restrict requires a pointer or reference" the last
    /// decl-specifier-seq's type reported (its `__restrict` and type),
    /// repeated for each later declarator of its group as clang forms
    /// every declarator's type anew ([`Sema::take_declspec_restrict_error`]).
    pub(crate) declspec_restrict_error: Option<(Loc, QualType)>,
    /// The class template the last `template<..> friend class X;`
    /// befriended ([temp.friend]/1), taken by [`Sema::act_on_friend`].
    pub(crate) friend_class_template: Option<DeclId>,
    /// Default template arguments a template parameter inherits from
    /// another declaration of its template ([temp.param]/12), keyed by
    /// the parameter that has none of its own.
    /// The friend function template specializations of class template
    /// patterns (`friend bool operator==<>(const X&, const X&);`,
    /// [temp.friend]/1.3) whose noexcept-specifier waits for the end of
    /// the class, so it is not compared with the specialization's (their
    /// written form is the row, spec/ast.md §23).
    pub(crate) friend_late_exc: kiln_source::fx::FxHashSet<DeclId>,
    /// The [temp.friend]/5 friends (`template<class T> friend class
    /// A<T>::Member;`; spec/sema-templates.md §4.8, WP-1072).
    pub(crate) member_friends: class::member_friend::MemberFriends,
    pub(crate) inherited_defaults: kiln_source::fx::FxHashMap<DeclId, kiln_ast::types::TemplateArg>,
    /// The `alignas` / `aligned` attributes a variable or class
    /// declaration inherits from its previous declaration (clang
    /// `mergeAlignedAttrs`' inherited clones; [dcl.align]/6), in front of
    /// its own ([`crate::align_redecl`]).
    pub(crate) inherited_aligned: kiln_source::fx::FxHashMap<DeclId, Vec<kiln_ast::AttrId>>,
    /// The inheriting constructors declared, by (derived class, base
    /// constructor) (WP-114, clang `findInheritingConstructor`'s lookup).
    pub(crate) inh_ctors: kiln_source::fx::FxHashMap<(DeclId, DeclId), DeclId>,
    /// The base constructor of each inheriting constructor.
    pub(crate) inh_ctor_base: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// The unnamed namespace of each namespace scope, keyed by the
    /// scope's primary redeclaration context ([namespace.unnamed]/1;
    /// clang's `getAnonymousNamespace` on the original namespace), so an
    /// unnamed namespace in a reopened namespace or inside `extern "C++"`
    /// extends the first one.
    pub(crate) anon_namespaces: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// The `this` type of the default member initializers being parsed,
    /// innermost last, with their fields (`C*`, spec/sema-class.md §2.5).
    pub(crate) nsdmi_this: Vec<(DeclId, QualType)>,
    /// The closure types substitution created in the current top-level
    /// declaration, in creation (id) order: the parser's claims skip them,
    /// as their lambda-expressions are not in the claimer's text
    /// (spec/sema-lambda.md §3.6). Emptied at each top-level
    /// declaration's end.
    pub(crate) subst_closures: Vec<DeclId>,
    /// The contract assertions whose predicates are being analysed,
    /// innermost last (spec/contracts.md §5).
    pub(crate) contract_ctx: Vec<contracts::ContractCtx>,
    /// A contract assertion was seen: initializations are checked for
    /// contract violations ([`Sema::check_contract_init`]).
    pub(crate) has_contracts: bool,
    /// The parameters already diagnosed by the postcondition const rule
    /// ([dcl.contract.func]/7): each once, and the parameter stays
    /// valid, so the body's uses of it evaluate (spec/contracts.md §9).
    pub(crate) post_param_diagnosed: kiln_source::fx::FxHashSet<DeclId>,
    /// The locations of the template-pattern parameters of non-dependent
    /// type diagnosed by that rule at definition time, which their
    /// instantiations do not report again.
    pub(crate) post_param_pattern_locs: kiln_source::fx::FxHashSet<Loc>,
    /// A non-dependent friend function of a templated class -> the
    /// namespace-scope function it will redeclare once instantiated
    /// (`pattern_friend_prev`): its seq's const rule on postcondition
    /// parameters is checked on the pattern ([dcl.contract.func]/7).
    pub(crate) friend_pattern_prev: kiln_source::fx::FxHashMap<DeclId, DeclId>,
    /// The friend class templates of templated classes that are the first
    /// declaration of their entity, by enclosing namespace and name, in
    /// declaration order: a later declaration of the class template outside
    /// any templated class is keyed by the first one
    /// (`link_after_pattern_friend_class`; WP-5134). Such a friend is not
    /// in its namespace's lookup table ([temp.friend]/1, WP-3781). The key
    /// is the lookup table's (`Ast::lookup_local`: the namespace's primary
    /// context), made by `pattern_friend_class_key` and nowhere else.
    pub(crate) pattern_friend_class_firsts:
        kiln_source::fx::FxHashMap<(DeclId, kiln_source::symbol::Symbol), Vec<DeclId>>,
    /// The static data member whose out-of-line initializer is being
    /// analysed: its class is the access context ([class.access]/7).
    pub(crate) initializing: Option<DeclId>,
    /// The `enable_if` conditions of the pattern of the member function
    /// being instantiated by `Substituter::function_decl`, for the
    /// redeclaration check of the declaration it makes (whose attributes
    /// are instantiated after it is declared; clang instantiates them
    /// before `CheckFunctionDeclaration`). Taken by
    /// [`Sema::new_fn_enable_if`].
    pub(crate) inst_enable_if: Option<kiln_ast::ids::ListId>,
    /// Template heads and parse-time template state (WP-069,
    /// spec/sema-templates.md §11.2).
    pub(crate) templ: templ::TemplState,
    /// The expressions of the declaration image being built (WP-1300).
    pub(crate) image_texprs: bmi_image::TexprState,
    /// The instantiation engine (spec/sema-templates.md §11.2; WP-070a).
    pub inst: templ::InstState,
    /// The abstract classes whose unimplemented pure virtual functions
    /// were already noted (clang notes them on the first abstract-type
    /// diagnostic per class only; WP-078a).
    pub(crate) abstract_noted: kiln_source::fx::FxHashSet<DeclId>,
    /// The declarations already reported by the `long double` rule of
    /// `checkTypeSupport` (clang makes them invalid; `long_double.rs`).
    pub(crate) long_double_reported: kiln_source::fx::FxHashSet<DeclId>,
    /// State of the source-location builtins (`builtins.rs`).
    pub(crate) srcloc: builtins::SrcLocCache,
    /// The frozen strings and source locations of the `std::meta` names
    /// family, per reflection (`meta/names.rs`).
    pub(crate) meta_names: meta::names::NameCache,
    /// The member lists and access scope of the `std::meta` member
    /// queries (`meta/member.rs`; spec/reflection-members.md §2).
    pub(crate) meta_members: meta::member::MemberState,
    /// The element buffers of iterated range arguments that hold `V`s
    /// packed as scalars (a `bool` or array `range_value_t`), by the
    /// buffer's local: `V` (`meta/iterate.rs`; spec/reflection.md §3.5).
    pub(crate) meta_packed_elems: kiln_source::fx::FxHashMap<DeclId, QualType>,
    /// The lambdas whose bodies are being analysed, innermost last
    /// (spec/sema-lambda.md; WP-075).
    pub(crate) lambdas: Vec<lambda::LambdaScope>,
    /// How many of [`Sema::lambdas`] enclose the point of instantiation
    /// rather than the code being instantiated ([`Sema::in_inst_context`]
    /// sets the template heads aside, so those lambdas' head counts no
    /// longer index them).
    pub(crate) lambda_base: usize,
    /// The packs of enclosing scopes a finished lambda's body names
    /// outside an expansion ([`lambda::LambdaScope`]'s `packs`): what
    /// the lambda-expression's "contains an unexpanded parameter pack"
    /// diagnostic names.
    pub(crate) lambda_packs: kiln_source::fx::FxHashMap<kiln_ast::ids::LambdaId, Vec<DeclId>>,
    /// The mangling-number state of closure types (spec/sema-lambda.md).
    pub(crate) lambda_mangle: lambda::ManglingState,
    /// `size_t` as clang 22 spells it: the implicit, unnamed-by-lookup
    /// alias `__size_t` (clang's `PredefinedSugarType`), the type of
    /// `sizeof`/`alignof` and of the allocation functions' size under
    /// `-fclang-compat=22` ([`Sema::size_type`]).
    pub(crate) size_t_sugar: QualType,
    /// clang 22's `__signed_size_t` (a `z` literal) and `__ptrdiff_t`
    /// (pointer subtraction), implicit like [`Sema::size_t_sugar`]
    /// ([`Sema::signed_size_type`], [`Sema::ptrdiff_type`]).
    pub(crate) signed_size_t_sugar: QualType,
    pub(crate) ptrdiff_t_sugar: QualType,
    /// C++20 modules: the units being read (spec/modules.md).
    pub(crate) modules: modules::ModSema,
    /// Kind-2 module files: carried constant results (spec/modules.md §11.11).
    pub(crate) bmi: bmi_ast::BmiState,
    /// The decl-specifier nullability markers awaiting their declarator
    /// and the qualifier each stands for (`nullability.rs`).
    pub(crate) declspec_nulls: Vec<(QualType, NullSpec)>,
}

impl<'a, 'sm> Sema<'a, 'sm> {
    /// A `Sema` over `ast` reporting to `diags`, for the target whose
    /// builtin types are `target` (the layout target is picked from its
    /// `long double` format, [`target::target_for_types`]).
    pub fn new(ast: Ast, diags: &'a DiagEngine<'sm>, target: TargetTypes) -> Self {
        let abi = target::target_for_types(&target);
        Self::with_abi(ast, diags, abi, target)
    }

    /// The translation unit is C ([`Sema::c`] is set).
    pub fn is_c(&self) -> bool {
        self.c.is_some()
    }

    /// The translation unit is C of standard `std` or later.
    pub fn c_at_least(&self, std: kiln_lex::CStd) -> bool {
        self.c.is_some_and(|c| c >= std)
    }

    /// A `Sema` over `ast` reporting to `diags` for `abi`.
    pub fn for_target(ast: Ast, diags: &'a DiagEngine<'sm>, abi: Target) -> Self {
        let types = abi.types.clone();
        Self::with_abi(ast, diags, abi, types)
    }

    // One line per `Sema` field; the struct literal grows with every WP and
    // is not control flow (follow-up: derive `Default` for the state groups).
    #[allow(clippy::too_many_lines)]
    fn with_abi(
        mut ast: Ast,
        diags: &'a DiagEngine<'sm>,
        abi: Target,
        target: TargetTypes,
    ) -> Self {
        let tu = ast.tu;
        templ::builtins::declare_builtin_templates(&mut ast);
        let int128_typedefs = builtins::declare_int128_typedefs(&mut ast, &target);
        let size_t = QualType::unqual(target.size_t);
        let ptrdiff_t = QualType::unqual(target.ptrdiff_t);
        let mut s = Sema {
            ast,
            diags,
            target,
            abi,
            layout_cache: layout::SealedLayoutCache::default(),
            sections: kiln_source::fx::FxHashMap::default(),
            ambient: ambient::Ambient::default(),
            no_sanitize_not_global: kiln_source::fx::FxHashMap::default(),
            attr_spellings: kiln_source::fx::FxHashMap::default(),
            traits: templ::builtins::TraitState::default(),
            exceptions: true,
            exc_disabled_seen: kiln_source::fx::FxHashSet::default(),
            exc_disabled_pattern: kiln_source::fx::FxHashSet::default(),
            rtti: true,
            access_control: true,
            reflection: false,
            consteval_only_pattern: kiln_source::fx::FxHashSet::default(),
            consteval_only_inits: kiln_source::fx::FxHashSet::default(),
            immediate_vars: kiln_source::fx::FxHashMap::default(),
            early_odr_uses: kiln_source::fx::FxHashMap::default(),
            odr_pattern_vars: Vec::new(),
            odr_dmi: Vec::new(),
            default_leaves: kiln_source::fx::FxHashMap::default(),
            subst_expr_depth: 0,
            call_recovery: None,
            subst_template_id: false,
            coro_aligned_allocation: false,
            lax_vector_conversions: LaxVectorConversions::All,
            range_lifetime_extension: false,
            expansion_element_init: false,
            expansion_vars: Vec::new(),
            gnu: false,
            lex_opts: None,
            gnu89_inline: false,
            c: None,
            clang_compat: 22,
            cf_protection_branch: false,
            sve: false,
            sve_vector_bits: None,
            aarch64_cpu_valid: |_, _| true,
            target_features: Vec::new(),
            x86_features: Vec::new(),
            target_attr_features: |_, _, _| Vec::new(),
            nns_start: None,
            nns_shadowed_typedef: None,
            gnu_lib_builtins: false,
            no_builtin: false,
            sized_deallocation: true,
            aligned_allocation: true,
            contract_checks: kiln_ast::stmt::ContractChecks::default(),
            short_enums: false,
            char8: None,
            no_builtin_fns: Vec::new(),
            freestanding: false,
            contracts: None,
            lib_builtin_name: |n, _| kiln_ast::decl::builtin::lib_by_name(n).is_some(),
            clang_constexpr_builtin: |_, _| None,
            nc_strict_only: false,
            no_builtin_pending: Vec::new(),
            fp: kiln_ast::fp::FpOptions::default(),
            fp_eval_on_command_line: false,
            complex_promoted: false,
            complex_div_unmet: (None, Vec::new()),
            recent_toks: written_refs::RecentTokens::default(),
            written_walk_prov: lookup::WrittenWalkScratch::default(),
            cfg_dump: false,
            cfg_stats: false,
            full_deduction: false,
            full_redecl_scan: false,
            tu_prefix: false,
            redecl_index: overload::redecl_index::RedeclIndex::default(),
            explicit_memo: templ::explicit_memo::ExplicitMemo::default(),
            permissive: false,
            cfg_out: String::new(),
            cfg_max_elems: cfg::DEFAULT_MAX_ELEMS,
            cfg_body: cfg::BodyCfg::default(),
            uninit_scratch: uninit::Scratch::default(),
            inferred_noreturn: kiln_source::fx::FxHashSet::default(),
            gsl_inferred_pointers: kiln_source::fx::FxHashSet::default(),
            in_typedef_instantiation: false,
            scopes: scope::ScopeStack::from(vec![scope::Scope {
                first_decl: 0,
                ..scope::Scope::new(ScopeKind::TranslationUnit, Some(tu))
            }]),
            ctx: tu,
            func: None,
            unevaluated: 0,
            mangled_types: 0,
            unmangled_region: false,
            held_region: false,
            address_operand: false,
            deref_after_amp: false,
            volatile_assigns: Vec::new(),
            decltype_calls: Vec::new(),
            agg_list_end: None,
            agg_error_mark: None,
            agg_excess: std::cell::Cell::new(false),
            immediate: 0,
            constant_full_expr: 0,
            capture_reads_variable: false,
            discarding_init: false,
            std: kiln_lex::Std::Cxx26,
            pending_odr: Vec::new(),
            odr_implicit_at: None,
            odr_holder_fn: None,
            odr_implicit_refs: kiln_source::fx::FxHashSet::default(),
            ref_odr_at_build: kiln_source::fx::FxHashSet::default(),
            potential_caps: Vec::new(),
            misaligned: Vec::new(),
            imm: consteval::ImmState::default(),
            defining: Vec::new(),
            suspended_defining: Vec::new(),
            pattern_member_access: false,
            invalid_defining: kiln_source::fx::FxHashSet::default(),
            enums: Vec::new(),
            local_externs: Vec::new(),
            c_param_tags: Vec::new(),
            dropped_qualified_locals: kiln_source::fx::FxHashSet::default(),
            vis_namespaces: Vec::new(),
            missing_typename_fns: kiln_source::fx::FxHashSet::default(),
            extern_c: kiln_source::fx::FxHashMap::default(),
            oven: Some(Box::new(Oven::new(Budget::default()))),
            host_calls: false,
            global_ops: new_delete::GlobalOps::default(),
            braced_args: Vec::new(),
            prototype_params: Vec::new(),
            declarator_records: Vec::new(),
            unowned_params: kiln_source::fx::FxHashSet::default(),
            requires_param_scopes: 0,
            concept_uses: None,
            decomp_written: kiln_source::fx::FxHashMap::default(),
            written_tl_patterns: kiln_source::fx::FxHashMap::default(),
            written_tl_claimant: None,
            binding_packs: kiln_source::fx::FxHashSet::default(),
            shadow_ctor: Vec::new(),
            binding_pack_elems: kiln_source::fx::FxHashMap::default(),
            refs_minus_assign: kiln_source::fx::FxHashMap::default(),
            attr_macros: (0, Vec::new()),
            declared_returns: kiln_source::fx::FxHashMap::default(),
            handler_type_locs: kiln_source::fx::FxHashMap::default(),
            type_spec_locs: kiln_source::fx::FxHashMap::default(),
            inline_fn_begin_locs: kiln_source::fx::FxHashMap::default(),
            ref_locs: kiln_source::fx::FxHashMap::default(),
            inner_chunk_locs: kiln_source::fx::FxHashMap::default(),
            pending_chunk_loc: Loc::INVALID,
            constexpr_begin_locs: kiln_source::fx::FxHashMap::default(),
            friend_fn_decls: kiln_source::fx::FxHashMap::default(),
            pending_qualified_friend: None,
            pending_unsupported_friend: false,
            pending_friend_class_head: None,
            pending_friend_class_qual: None,
            virt_spec_locs: kiln_source::fx::FxHashMap::default(),
            instantiating_friend_template: false,
            delayed_bodies: kiln_source::fx::FxHashSet::default(),
            friend_cmp_constraints: kiln_source::fx::FxHashMap::default(),
            pending_friend_cmp: None,
            friend_template_apart: false,
            constinit_locs: kiln_source::fx::FxHashMap::default(),
            ref_usable: kiln_source::fx::FxHashMap::default(),
            auto_referent: kiln_source::fx::FxHashMap::default(),
            empty_loop_bodies: kiln_source::fx::FxHashMap::default(),
            group_placeholders: kiln_source::fx::FxHashMap::default(),
            deferring_call_ref: false,
            deferring_template_id_use: None,
            classified_call_ref: false,
            declarator_int_recovery: false,
            declarator_declares_fn: false,
            declarator_field: false,
            declarator_distant_exc: false,
            after_def_prev: None,
            after_def_held: Vec::new(),
            unknown_attr_held: None,
            unknown_attrs_reported: false,
            pending_param_abis: Vec::new(),
            this_watch: class::ThisWatch::Off,
            pending_alias_vla: None,
            reverse_using_shadows: false,
            va_list_type: None,
            int128_typedefs,
            ext_vector_typedefs: Vec::new(),
            splice_fast: 0,
            typeid_operands: Vec::new(),
            meta_subst: meta::SubstMemo::default(),
            spare_oven: None,
            eval_replay: None,
            key_scopes: written_keys::KeyScopes::default(),
            alias_guide_scope: None,
            spec_key_kind: None,
            written_memos: written_memos::WrittenMemos::default(),
            lmarks: written_marks::LookupMarks::default(),
            nttp_resolve: templ::NttpResolveScratch::default(),
            ovl: overload::OverloadScratch::default(),
            trailing_notes: std::cell::RefCell::new(Vec::new()),
            omitted_inits: Vec::new(),
            failures: std::cell::Cell::new(0),
            emitted_failures: std::cell::Cell::new(0),
            extensions_silenced: std::cell::Cell::new(0),
            designator_rewarn: kiln_source::fx::FxHashMap::default(),
            null_deref_rewarn: kiln_source::fx::FxHashMap::default(),
            null_compare_rewarn: kiln_source::fx::FxHashMap::default(),
            vararg_recheck: kiln_source::fx::FxHashMap::default(),
            any_diagnose_if: false,
            diagnose_if_recheck: kiln_source::fx::FxHashMap::default(),
            null_deref_seen: kiln_source::fx::FxHashSet::default(),
            std_non_addr_warned: kiln_source::fx::FxHashSet::default(),
            designator_pending: None,
            designated_depth: 0,
            written_lists: kiln_source::fx::FxHashMap::default(),
            deferred_call_refs: Vec::new(),
            classes: Vec::new(),
            suspended_classes: Vec::new(),
            implicit_declared: kiln_source::fx::FxHashMap::default(),
            special: class::SpecialState::default(),
            delayed_access: Vec::new(),
            delayed_access_depth: Vec::new(),
            delayed_deprecations: Vec::new(),
            delayed_diag_seq: 0,
            depr_points: Vec::new(),
            depr_init: None,
            member_depr_init: None,
            exempt_next_delay: false,
            explicit_conv: false,
            cast_ignores_base_access: false,
            dependent_access: kiln_source::fx::FxHashMap::default(),
            speculative_friend: std::cell::Cell::new(false),
            std_meta_ns: std::cell::Cell::new(None),
            access_failed: kiln_source::fx::FxHashSet::default(),
            replaying_access: false,
            requires_access_replay: None,
            init_entity: None,
            arith_warning: None,
            init_var: None,
            access_ctx: None,
            access_checks: 0,
            cleanup: class::CleanupState::default(),
            cleanup_saved: Vec::new(),
            cleanup_marks: Vec::new(),
            constant_outer_cleanups: kiln_source::fx::FxHashMap::default(),
            synth: Vec::new(),
            vtable_uses: Vec::new(),
            vtables_used: kiln_source::fx::FxHashSet::default(),
            vtable_finals: kiln_source::fx::FxHashMap::default(),
            module_vtables: kiln_source::fx::FxHashSet::default(),
            synth_noted: std::cell::Cell::new(0),
            walk_stack: std::cell::RefCell::new(Vec::new()),
            classify_memo: std::cell::RefCell::default(),
            begin_memo: std::cell::Cell::default(),
            imported_bodies_walked: kiln_source::fx::FxHashSet::default(),
            inst_outer_anchor: None,
            conv_walk_stack: Vec::new(),
            equiv_scratch: EquivRollbackScratch::default(),
            cand_scratch: Vec::new(),
            deduce_scratch: Vec::new(),
            delegating: Vec::new(),
            c_tentatives: Vec::new(),
            undefined_used: Vec::new(),
            undefined_used_seen: kiln_source::fx::FxHashSet::default(),
            ctor_entity: None,
            ctor_diag_ty: None,
            direct_list_entity: None,
            list_param_note: None,
            list_ctor_active: Vec::new(),
            ref_temp_note: std::cell::Cell::new(None),
            mem_inits: class::MemInitState::default(),
            extend_collector: None,
            diag_capture: std::cell::RefCell::new(None),
            subst_ledger: std::cell::RefCell::new(subst_failed::SubstLedger::default()),
            delayed_typos: Vec::new(),
            typo_delay: 0,
            typo_count: 0,
            typo_exprs: kiln_source::fx::FxHashSet::default(),
            dropped_typos: Vec::new(),
            open_specs: 0,
            spec_failures: Vec::new(),
            spec_exempt: kiln_source::fx::FxHashSet::default(),
            range_for_outer_depth: None,
            inst_outer_scopes: None,
            vararg_copying: None,
            cond_typo_at: Loc::INVALID,
            pending_cond_typo: Loc::INVALID,
            expr_errors: kiln_source::fx::FxHashSet::default(),
            delete_cxx26: true,
            unparsed_exc: kiln_source::fx::FxHashSet::default(),
            delayed_exc_equiv: Vec::new(),
            unparsed_default_args: kiln_source::fx::FxHashMap::default(),
            uninstantiated_exc: kiln_source::fx::FxHashMap::default(),
            copied_exc_marks: kiln_source::fx::FxHashMap::default(),
            dyn_exc_rparen: kiln_source::fx::FxHashMap::default(),
            implicit_exc_dtors: kiln_source::fx::FxHashSet::default(),
            uninstantiated_annots: kiln_source::fx::FxHashMap::default(),
            base_annotation_packs: false,
            annot_of_attr: kiln_source::fx::FxHashMap::default(),
            annot_copyable: kiln_source::fx::FxHashMap::default(),
            fn_saved: Vec::new(),
            member_refs: kiln_source::fx::FxHashMap::default(),
            splice_objects: kiln_source::fx::FxHashSet::default(),
            oper_override: None,
            elided_ctors: kiln_source::fx::FxHashMap::default(),
            temp_copy_second_step: false,
            friend_tag: None,
            pending_friend_tag_binding: None,
            extraneous_tag_head: None,
            nested_tag: false,
            declarator_type_invalid: false,
            lambda_packs: kiln_source::fx::FxHashMap::default(),
            declspec_restrict_error: None,
            friend_class_template: None,
            inherited_defaults: kiln_source::fx::FxHashMap::default(),
            inherited_aligned: kiln_source::fx::FxHashMap::default(),
            inh_ctors: kiln_source::fx::FxHashMap::default(),
            inh_ctor_base: kiln_source::fx::FxHashMap::default(),
            anon_namespaces: kiln_source::fx::FxHashMap::default(),
            friend_late_exc: kiln_source::fx::FxHashSet::default(),
            member_friends: class::member_friend::MemberFriends::default(),
            nsdmi_this: Vec::new(),
            subst_closures: Vec::new(),
            contract_ctx: Vec::new(),
            has_contracts: false,
            post_param_diagnosed: kiln_source::fx::FxHashSet::default(),
            post_param_pattern_locs: kiln_source::fx::FxHashSet::default(),
            friend_pattern_prev: kiln_source::fx::FxHashMap::default(),
            pattern_friend_class_firsts: kiln_source::fx::FxHashMap::default(),
            initializing: None,
            inst_enable_if: None,
            templ: templ::TemplState::default(),
            image_texprs: bmi_image::TexprState::default(),
            inst: templ::InstState::default(),
            abstract_noted: kiln_source::fx::FxHashSet::default(),
            long_double_reported: kiln_source::fx::FxHashSet::default(),
            srcloc: builtins::SrcLocCache::default(),
            meta_names: meta::names::NameCache::default(),
            meta_members: meta::member::MemberState::default(),
            meta_packed_elems: kiln_source::fx::FxHashMap::default(),
            lambdas: Vec::new(),
            lambda_base: 0,
            lambda_mangle: lambda::ManglingState::default(),
            size_t_sugar: size_t,
            signed_size_t_sugar: ptrdiff_t,
            ptrdiff_t_sugar: ptrdiff_t,
            modules: modules::ModSema::default(),
            bmi: bmi_ast::BmiState::default(),
            declspec_nulls: Vec::new(),
        };
        s.declare_size_t_sugar();
        s.declare_builtin_va_list();
        s.declare_sve_typedefs();
        s
    }

    /// The AST, mutably.
    pub fn ast_mut(&mut self) -> &mut Ast {
        &mut self.ast
    }

    /// A builder over the AST.
    pub fn builder(&mut self) -> AstBuilder<'_> {
        self.ast.builder()
    }

    /// The target's builtin type properties.
    pub fn target(&self) -> &TargetTypes {
        &self.target
    }

    /// The full target description.
    pub fn abi(&self) -> &Target {
        &self.abi
    }

    /// The current semantic declaration context.
    pub fn context(&self) -> DeclId {
        self.ctx
    }

    /// Consumes the `Sema`, returning the AST.
    pub fn into_ast(mut self) -> Ast {
        self.flush_subst_failed();
        self.ast
    }

    /// True if any error has been reported.
    pub fn has_errors(&self) -> bool {
        self.diags.error_count() > 0
    }

    /// A point to check, with [`Sema::failed_silently_since`], that a
    /// failure after it was diagnosed.
    pub(crate) fn failure_mark(&self) -> u64 {
        self.failures.get()
    }

    /// Whether a step begun at `mark` that failed did so without any
    /// diagnostic: no error was given to [`Sema::emit`] since (printed,
    /// captured or suppressed), and none was ever printed (a failure
    /// that names a declaration an earlier error left invalid stays
    /// quiet, clang's `hasUncompilableErrorOccurred`).
    pub(crate) fn failed_silently_since(&self, mark: u64) -> bool {
        self.failures.get() == mark && self.diags.error_count() == 0
    }

    // -- diagnostics helpers ---------------------------------------------

    /// A diagnostic `id` with its caret at `loc`.
    pub fn diag(&self, id: DiagId, loc: Loc) -> Diag {
        Diag::new(id, Span::empty(loc))
    }

    /// Emits `d`. Inside an instantiation (spec/sema-templates.md §10.2)
    /// the context notes are added to a diagnostic that shows, and a
    /// SFINAE context captures errors instead (§5.7). Inside an implicit
    /// special member definition the `in implicit ... first required
    /// here` note (spec/sema-class.md §4.5) goes first, as the innermost
    /// code-synthesis context.
    pub fn emit(&self, mut d: Diag) {
        // Clang classifies substitution failures before diagnostic
        // suppression. Outside that path, __extension__ silences only
        // extensions disabled by default, even if flags enable them.
        if self.extensions_silenced.get() > 0
            && d.id().is_some_and(|id| {
                id.kind() == DiagKind::Extension && !(is_sfinae_failure(id) && self.sfinae_traps())
            })
        {
            if !self.sfinae_traps()
                && !self.diag_capture.borrow().as_ref().is_some_and(|c| self.capture_holds(c))
                && d.id().is_some_and(is_sfinae_failure)
            {
                self.emitted_failures.set(self.emitted_failures.get() + 1);
            }
            return;
        }
        let is_failure = d.id().is_some_and(is_failure_diag);
        if is_failure {
            self.failures.set(self.failures.get() + 1);
            for &o in self.omitted_inits.iter().rev() {
                d = d.with_note(self.omitted_init_note(o));
            }
            if let Some(frame) = self.inst.stack.frames.last() {
                for &(shape, loc) in frame.cwg1558_clang_notes.iter().rev() {
                    d = d.with_note(Diag::text_note(
                        format!(
                            "instantiation-dependent {shape} operand is substituted per CWG 1558 (clang accepts this)"
                        ),
                        Span::empty(loc),
                    ));
                }
            }
        }
        // The overload candidates' notes go with the error they explain,
        // also when a range-based `for` holds it back.
        if !self.trailing_notes.borrow().is_empty()
            && d.id()
                .is_some_and(|id| self.diags.severity_at(id, d.loc()) >= kiln_diag::Severity::Error)
        {
            for n in self.trailing_notes.take() {
                d = d.with_note(n);
            }
        }
        // The error `incomplete_note` asked to drop is this one, also when
        // a capture would hold it: held, the request would outlive it and
        // drop the next error printed, perhaps the only one (WP-3283).
        if self.inst.suppress_next_error.replace(false) {
            return;
        }
        if let Some(c) = self.diag_capture.borrow_mut().as_mut()
            && self.capture_holds(c)
        {
            c.held.push(d);
            return;
        }
        let mut inst_notes = Vec::new();
        if !self.inst.stack.is_empty()
            && let Some(id) = d.id()
        {
            // Dedup is per instantiation (spec/diag.md §7.4).
            d = d.context(self.inst.stack.context_key());
            let hard_error = id.class() == DiagClass::Error;
            // clang's `NoSFINAE` errors (`SFINAE_Report`) print even in
            // a SFINAE context, with the context notes.
            if self.sfinae_traps()
                && !is_sfinae_report(id)
                && !(hard_error && self.host_failure_escapes())
            {
                if self.inst.suppress_access.get() && is_access_error(id) {
                    if let Some(s) = self.inst.sfinae.borrow_mut().last_mut()
                        && s.first.is_none()
                    {
                        s.first = Some(d);
                    }
                    return;
                }
                // Clang's SFINAE response is fixed by the diagnostic ID.
                let failure = hard_error || is_sfinae_failure(id);
                if failure && let Some(s) = self.inst.sfinae.borrow_mut().last_mut() {
                    s.errors += 1;
                    if s.first.is_none() {
                        s.first = Some(d);
                    }
                } else if !failure && self.diags.would_emit(&d) {
                    // A warning waits for the use of what the substitution
                    // forms (§5.7); clang 22 keeps the context notes with it
                    // (clang 19 none).
                    if self.clang_compat >= 22 {
                        d.prepend_notes(self.inst_context_notes());
                    }
                    if let Some(s) = self.inst.sfinae.borrow_mut().last_mut() {
                        s.warnings.push(d);
                    }
                }
                return;
            }
            // Only a diagnostic that will print takes the context notes,
            // which print once per depth (§10.2).
            if self.diags.would_emit(&d) {
                inst_notes = self.inst_context_notes();
            }
        }
        // The instantiations begun inside the innermost implicit
        // definition print first, then the definitions, then the rest.
        let synth_notes = self.synth_notes(&d);
        let inner = self
            .synth
            .last()
            .map_or(0, |c| self.inst.stack.len().saturating_sub(c.inst_depth))
            .min(inst_notes.len());
        let outer = inst_notes.split_off(inner);
        inst_notes.extend(synth_notes);
        inst_notes.extend(outer);
        d.prepend_notes(inst_notes);
        if is_failure {
            self.emitted_failures.set(self.emitted_failures.get() + 1);
        }
        d.emit(self.diags);
    }

    /// Whether a hard error emitted in a SFINAE context reports a
    /// constant evaluation that failed at a host call there
    /// (`Sema::note_host_failure_in_sfinae`, WP-2501): it prints, with
    /// the context notes, as clang's `SFINAE_Report` errors do, and the
    /// mark (`SfinaeState::host_failure` of the innermost SFINAE context)
    /// is spent; it ends with its context.
    fn host_failure_escapes(&self) -> bool {
        match self.inst.sfinae.borrow_mut().last_mut() {
            Some(s) if s.host_failure => {
                s.host_failure = false;
                true
            }
            _ => false,
        }
    }

    /// Starts holding back the diagnostics clang reports through delayed
    /// typo correction (a qualified-id that names no member, `S::nom`)
    /// until the matching [`Sema::end_delayed_typos`]. clang corrects a
    /// `TypoExpr` when the full-expression is finished, after the parser
    /// has checked the `;` of an expression statement, so `S::nom y;`
    /// reports "expected ';' after expression" first (WP-308). Returns
    /// the mark to end with (the sequence number of the next typo);
    /// scopes nest.
    pub fn begin_delayed_typos(&mut self) -> usize {
        self.typo_delay += 1;
        self.typo_count as usize
    }

    /// Ends the scope begun at `mark`. The diagnostics it held stay held
    /// while an enclosing scope is open (the full-expression has not
    /// ended: a subscript inside an expression statement) and are emitted
    /// in order otherwise.
    pub fn end_delayed_typos(&mut self, mark: usize) {
        self.typo_delay = self.typo_delay.saturating_sub(1);
        if self.typo_delay == 0 {
            let held = self.take_held_typos(mark);
            self.emit_typos(held, false);
        }
    }

    /// Ends the scope begun at `mark`, emitting what it held now, even
    /// inside an enclosing scope: clang's `ParseExpressionList` corrects
    /// the typos of the expressions it parsed after an error (WP-330).
    pub fn flush_delayed_typos(&mut self, mark: usize) {
        self.typo_delay = self.typo_delay.saturating_sub(1);
        self.flush_typos_from(mark);
    }

    /// Emits now the typos held since `mark` (a [`Sema::typo_mark`]),
    /// without ending a scope.
    pub fn flush_typos_from(&mut self, mark: usize) {
        let held = self.take_held_typos(mark);
        self.emit_typos(held, false);
    }

    /// The current typo mark: typos reported from here on have a
    /// sequence number at least this (for [`Sema::flush_typos_from`]).
    pub fn typo_mark(&self) -> usize {
        self.typo_count as usize
    }

    /// Ends the scope begun at `mark`, keeping what it held for the end
    /// of the translation unit ([`Sema::emit_dropped_typos`]): the parser
    /// dropped the expression (a subscript missing its `]`), so clang
    /// never corrects its `TypoExpr` (WP-330).
    pub fn drop_delayed_typos(&mut self, mark: usize) {
        self.typo_delay = self.typo_delay.saturating_sub(1);
        let held = self.take_held_typos(mark);
        self.emit_typos(held, true);
    }

    /// clang's `CorrectDelayedTyposInExpr(e)` as the parser calls it on a
    /// subexpression it is about to give up on (the callee of a call
    /// missing its `)`, the base of a subscript, WP-330): the typos held
    /// for the expressions in `e` are reported now. True if `e` holds a
    /// delayed typo, reported earlier or now (clang's `HadDelayedTypo`).
    pub fn correct_delayed_typos_in(&mut self, e: ExprId) -> bool {
        if self.typo_exprs.is_empty() {
            return false;
        }
        let mut found = kiln_source::fx::FxHashSet::default();
        let mut stack = vec![e];
        // A bound on the walk: recovery only, never a semantic result.
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            if self.typo_exprs.contains(&x) {
                found.insert(x);
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        if found.is_empty() {
            return false;
        }
        let (now, keep): (Vec<HeldTypo>, Vec<HeldTypo>) = std::mem::take(&mut self.delayed_typos)
            .into_iter()
            .partition(|t| found.contains(&t.expr));
        self.delayed_typos = keep;
        self.emit_typos(now, false);
        true
    }

    /// Reports the delayed typos `batch` at their correction point, in
    /// order (into [`Sema::emit_dropped_typos`]'s list if `dropped`).
    /// The speculative corrections among them ([`TypoSpec`]) stand
    /// together or not at all, as clang's `CorrectDelayedTyposInExpr`
    /// rebuilds the whole expression: one that an error came of
    /// ([`Sema::spec_failed_errors`]) and has no `fallback`, or one that
    /// succeeded but is `ambiguous`, makes them all report the typo
    /// uncorrected; a failed one with a `fallback` reports that instead.
    /// The errors are dropped either way (clang never built the failing
    /// expression), and an uncorrected typo's expression becomes an
    /// expression error ([`Sema::holds_uncorrected_typo`]). A dropped
    /// expression is never corrected.
    fn emit_typos(&mut self, batch: Vec<HeldTypo>, dropped: bool) {
        let specs = batch.iter().filter(|t| t.spec.is_some()).count();
        // Per speculation: whether an error came of it.
        let mut failures = Vec::with_capacity(batch.len());
        if specs > 0 {
            for t in &batch {
                let errors = match &t.spec {
                    Some(s) => self.spec_failed_errors(s.loc, s.start),
                    None => Vec::new(),
                };
                failures.push(!errors.is_empty());
                for i in errors {
                    self.diags.drop_held(i);
                }
            }
        } else {
            failures.resize(batch.len(), false);
        }
        // The speculations stand together: one failing with nowhere to
        // go, or one valid but ambiguous, leaves the whole batch
        // uncorrected.
        let failed = dropped
            || batch.iter().zip(&failures).any(|(t, &f)| {
                t.spec.as_ref().is_some_and(|s| if f { s.fallback.is_none() } else { s.ambiguous })
            });
        let mut after = Vec::new();
        for (t, f) in batch.into_iter().zip(failures) {
            if failed && t.spec.is_some() {
                // clang's uncorrected `TypoExpr` is an `ExprError`.
                self.expr_errors.insert(t.expr);
            }
            let d = match t.spec {
                Some(s) if !failed && !f => {
                    after.extend(s.after);
                    s.suggest
                }
                Some(s) if !failed => s.fallback.unwrap_or(t.diag),
                _ => t.diag,
            };
            if dropped {
                self.dropped_typos.push(d);
            } else {
                if self.open_specs > 0 {
                    self.spec_exempt.insert(self.diags.held_len());
                }
                self.emit(d);
            }
        }
        after.sort_by_key(|&(n, _)| n);
        for (_, d) in after {
            self.emit(d);
        }
        for _ in 0..specs {
            self.open_specs = self.open_specs.saturating_sub(1);
            self.diags.release();
        }
        if self.open_specs == 0 {
            self.spec_failures.clear();
            self.spec_exempt.clear();
        }
    }

    /// The held errors issued since `start` that come of an expression
    /// built on the speculative correction at `loc`: not the parser's,
    /// not a typo's, and either the failure of a recovery expression over
    /// the correction (an expression at `loc`: the reference, or what it
    /// was converted to) or of no recovery expression at all (a failed
    /// initialization).
    fn spec_failed_errors(&self, loc: Loc, start: usize) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, id) in self.diags.held_errors_from(start) {
            if id.name().starts_with("parse_") || self.spec_exempt.contains(&i) {
                continue;
            }
            let node = self.spec_failures.iter().find(|&&(_, n)| n > i).map(|&(e, _)| e);
            if node.is_none_or(|n| self.expr_contains_at(n, loc)) {
                out.push(i);
            }
        }
        out
    }

    /// Whether `e` holds a delayed typo (clang's `TypoExpr`, which is
    /// type-dependent: clang 19 diagnoses an unused result before it
    /// corrects the typos, so a corrected `val<int>;` is not "unused").
    pub(crate) fn holds_typo_expr(&self, e: ExprId) -> bool {
        if self.typo_exprs.is_empty() {
            return false;
        }
        let mut stack = vec![e];
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if self.typo_exprs.contains(&x) {
                return true;
            }
            if budget == 0 {
                return false;
            }
            budget -= 1;
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// Whether `e` or an expression under it is at `loc` (a bounded walk).
    fn expr_contains_at(&self, e: ExprId, loc: Loc) -> bool {
        let mut stack = vec![e];
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if self.ast.exprs.get(x).loc() == loc {
                return true;
            }
            if budget == 0 {
                return false;
            }
            budget -= 1;
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// Opens the speculative correction `u` of a delayed typo whose
    /// uncorrected diagnostic is `plain` and corrected one `suggest`
    /// ([`TypoSpec`]): the engine holds every diagnostic until its
    /// correction point.
    pub(crate) fn hold_typo_spec(
        &mut self,
        plain: Diag,
        suggest: Diag,
        u: ExprId,
        loc: Loc,
        fallback: Option<Diag>,
        ambiguous: bool,
    ) {
        let seq = self.typo_count;
        self.typo_count = self.typo_count.wrapping_add(1);
        self.typo_exprs.insert(u);
        if self.open_specs == 0 {
            self.spec_failures.clear();
            self.spec_exempt.clear();
        }
        self.open_specs += 1;
        self.diags.hold();
        let start = self.diags.held_len();
        let spec = Some(Box::new(TypoSpec {
            start,
            loc,
            suggest,
            fallback,
            ambiguous,
            tie: None,
            after: Vec::new(),
        }));
        self.delayed_typos.push(HeldTypo { seq, expr: u, diag: plain, spec });
    }

    /// Records the tied value of the speculation [`Sema::hold_typo_spec`]
    /// just opened at `loc` ([`TypoSpec::tie`]).
    pub(crate) fn set_typo_tie(
        &mut self,
        loc: Loc,
        tie: Option<(QualType, kiln_ast::expr::ValueCategory)>,
    ) {
        if let Some(s) = self.delayed_typos.last_mut().and_then(|h| h.spec.as_mut())
            && s.loc == loc
        {
            s.tie = tie;
        }
    }

    /// clang 19 rebuilds an initializer `= e` once per candidate of a
    /// speculative correction (`TransformTypos`): when `e` (parentheses
    /// aside) is a function speculation tied with a value
    /// ([`TypoSpec::tie`]) and no implicit conversion takes the value to
    /// `to`, the function is the one valid candidate and the correction
    /// is no longer ambiguous (`int (*p)(int) = valc<int>;` with
    /// `int vala; int valb(int);` is `valb`).
    pub(crate) fn settle_typo_tie(&mut self, e: ExprId, to: QualType) {
        if self.open_specs == 0 {
            return;
        }
        let at = self.expr_loc(self.ignore_parens(e));
        let Some(i) = self.delayed_typos.iter().rposition(|h| {
            h.spec.as_ref().is_some_and(|s| s.loc == at && s.ambiguous && s.tie.is_some())
        }) else {
            return;
        };
        let Some((ty, vk)) = self.delayed_typos[i].spec.as_ref().and_then(|s| s.tie) else {
            return;
        };
        let arg = overload::ArgInfo::of_type(ty, vk);
        let ics = self.try_implicit_conversion(&arg, to, overload::IcsOptions::NONE);
        if ics.is_bad()
            && let Some(s) = self.delayed_typos[i].spec.as_mut()
        {
            s.ambiguous = false;
        }
    }

    /// Called before the compat-19 correction scope of condition `e`
    /// ends: whether `e` (parentheses aside) is a speculative typo
    /// correction, which the next [`Sema::act_on_condition`] then does
    /// not check for `-Wpointer-bool-conversion` (clang 19 converts the
    /// `TypoExpr`, not the corrected expression).
    pub fn note_condition_typo(&mut self, e: ExprId) {
        let at = self.expr_loc(self.ignore_parens(e));
        let open = at.is_valid()
            && self.delayed_typos.iter().any(|h| h.spec.as_ref().is_some_and(|s| s.loc == at));
        self.pending_cond_typo = if open { at } else { Loc::INVALID };
    }

    /// Whether `e` stands for clang's `ExprError` rather than a
    /// `RecoveryExpr`: the name it refers to was not found (an undeclared
    /// identifier, `S::nom`), so clang's parser sees an invalid
    /// expression (WP-408).
    pub fn is_expr_error(&self, e: ExprId) -> bool {
        self.expr_errors.contains(&e)
    }

    /// Whether `e` holds a speculative typo correction that did not
    /// stand ([`TypoSpec`]): clang's full-expression is an `ExprError`.
    pub fn holds_uncorrected_typo(&self, e: ExprId) -> bool {
        if self.expr_errors.is_empty() || self.typo_exprs.is_empty() {
            return false;
        }
        let mut stack = vec![e];
        let mut budget = 1usize << 16;
        while let Some(x) = stack.pop() {
            if self.expr_errors.contains(&x) && self.typo_exprs.contains(&x) {
                return true;
            }
            if budget == 0 {
                return false;
            }
            budget -= 1;
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
        false
    }

    /// Records `e` as an `ExprError` ([`Sema::is_expr_error`]).
    pub(crate) fn mark_expr_error(&mut self, e: ExprId) -> ExprId {
        self.expr_errors.insert(e);
        e
    }

    /// Takes [`Sema::note_condition_typo`]'s mark if it is for `at`.
    pub(crate) fn take_condition_typo(&mut self, at: Loc) -> bool {
        std::mem::replace(&mut self.pending_cond_typo, Loc::INVALID) == at && at.is_valid()
    }

    /// Emits the full-expression warning `d` about `e`, or, if `e` is
    /// built on an open speculative correction ([`TypoSpec`]), keeps it
    /// for after the correction's diagnostic (dropped if the correction
    /// fails): clang 19 analyzes the full-expression once it has
    /// corrected its `TypoExpr`s.
    pub(crate) fn emit_after_typos(&mut self, e: ExprId, d: Diag) {
        if self.open_specs > 0 {
            let at = (0..self.delayed_typos.len()).rev().find(|&i| {
                self.delayed_typos[i].spec.as_ref().is_some_and(|s| self.expr_contains_at(e, s.loc))
            });
            if let Some(i) = at {
                let n = self.typo_count;
                self.typo_count = self.typo_count.wrapping_add(1);
                if let Some(s) = self.delayed_typos[i].spec.as_mut() {
                    s.after.push((n, d));
                }
                return;
            }
        }
        self.emit(d);
    }

    /// Records the recovery expression `e` just built while a
    /// speculative correction is open ([`Sema::spec_failed_errors`]).
    pub(crate) fn note_spec_recovery(&mut self, e: ExprId) {
        if self.open_specs > 0 {
            let n = self.diags.held_len();
            self.spec_failures.push((e, n));
        }
    }

    /// Starts a new full-expression context inside an expression (a
    /// lambda body, a statement expression): its statements and
    /// declarations end their own full-expressions, so their delayed
    /// typos are not held for the enclosing statement. Returns the depth
    /// to restore with [`Sema::resume_delayed_typos`] (WP-330).
    pub fn suspend_delayed_typos(&mut self) -> u32 {
        std::mem::take(&mut self.typo_delay)
    }

    /// Restores the depth [`Sema::suspend_delayed_typos`] returned.
    pub fn resume_delayed_typos(&mut self, depth: u32) {
        self.typo_delay = depth;
    }

    /// Removes the held typos numbered `mark` or later, in order.
    fn take_held_typos(&mut self, mark: usize) -> Vec<HeldTypo> {
        let i = self.delayed_typos.partition_point(|t| (t.seq as usize) < mark);
        self.delayed_typos.split_off(i)
    }

    /// Emits the delayed typos of dropped expressions, at the end of the
    /// translation unit after the pending instantiations, as clang
    /// (WP-330).
    pub(crate) fn emit_dropped_typos(&mut self) {
        // A speculative correction left open (no correction point
        // reached) reports uncorrected.
        let (open, keep): (Vec<HeldTypo>, Vec<HeldTypo>) =
            std::mem::take(&mut self.delayed_typos).into_iter().partition(|t| t.spec.is_some());
        self.delayed_typos = keep;
        self.emit_typos(open, true);
        while self.open_specs > 0 {
            self.open_specs -= 1;
            self.diags.release();
        }
        for d in std::mem::take(&mut self.dropped_typos) {
            self.emit(d);
        }
    }

    /// Emits `d` for the typo standing as recovery expression `e`, or
    /// holds it back inside a [`Sema::begin_delayed_typos`] scope
    /// (outside any instantiation, where a SFINAE context must see it).
    pub(crate) fn emit_delayed_typo(&mut self, d: Diag, e: ExprId) {
        let seq = self.typo_count;
        self.typo_count = self.typo_count.wrapping_add(1);
        if self.inst.stack.is_empty() {
            self.typo_exprs.insert(e);
        }
        if self.typo_delay > 0 && self.inst.stack.is_empty() {
            self.delayed_typos.push(HeldTypo { seq, expr: e, diag: d, spec: None });
        } else {
            self.emit(d);
        }
    }

    /// Emits a diagnostic with no arguments at `loc`.
    pub fn error(&self, id: DiagId, loc: Loc) {
        self.emit(self.diag(id, loc));
    }

    /// Scratch-expression rollback counters for this translation unit
    /// (WP-5207).
    pub fn rollback_stats(&self) -> RollbackStats {
        self.equiv_scratch.rollback.stats
    }

    /// Inserts an overloaded member record into `ovl.members` (Class X:
    /// bumps the inversion counter if `m.base` is not strictly older than
    /// `key`; WP-5207).
    pub(crate) fn insert_ovl_member(&mut self, key: ExprId, m: overload::OvlMember) {
        self.equiv_scratch.rollback.members_gen =
            self.equiv_scratch.rollback.members_gen.wrapping_add(1);
        if m.base.index() >= key.index() {
            self.equiv_scratch.rollback.members_inv =
                self.equiv_scratch.rollback.members_inv.wrapping_add(1);
        }
        let _ = self.ovl.members.insert(key, m);
    }

    /// Inserts a template-id reference into `ovl.template_id_refs` (Class X:
    /// bumps the inversion counter if `ule` is not strictly older than `key`;
    /// WP-5207).
    pub(crate) fn insert_template_id_ref(&mut self, key: ExprId, ule: ExprId) {
        self.equiv_scratch.rollback.template_id_refs_gen =
            self.equiv_scratch.rollback.template_id_refs_gen.wrapping_add(1);
        if ule.index() >= key.index() {
            self.equiv_scratch.rollback.template_id_refs_inv =
                self.equiv_scratch.rollback.template_id_refs_inv.wrapping_add(1);
        }
        let _ = self.ovl.template_id_refs.insert(key, ule);
    }

    /// Inserts a deferred requires record into
    /// `inst.concepts.deferred_requires` (Class X: bumps the inversion counter
    /// if `d.pattern` is not strictly older than `key`; WP-5207).
    pub(crate) fn insert_deferred_requires(
        &mut self,
        key: ExprId,
        d: templ::concepts::DeferredRequires,
    ) {
        if d.pattern.index() >= key.index() {
            self.equiv_scratch.rollback.deferred_requires_inv =
                self.equiv_scratch.rollback.deferred_requires_inv.wrapping_add(1);
        }
        self.inst.concepts.deferred_requires.insert(key, d);
    }

    /// Inserts an atom satisfaction cache entry into
    /// `inst.concepts.atom_cache` (Class J: journals keys above the outermost
    /// open scratch floor; WP-5207).
    pub(crate) fn insert_atom_cache(
        &mut self,
        k: templ::concepts::AtomKey,
        val: (bool, Vec<templ::concepts::SatRecord>),
    ) {
        if self.equiv_scratch.rollback.floor.is_some_and(|f| k.0.index() > f) {
            self.equiv_scratch.rollback.atom_cache_journal.push(k.clone());
        }
        self.inst.concepts.atom_cache.insert(k, val);
    }

    /// Inserts a used-parameter mask into `inst.concepts.used_params`
    /// (Class J: journals keys above the outermost open scratch floor;
    /// WP-5207).
    pub(crate) fn insert_used_params(&mut self, e: ExprId, level: u16, val: Option<u64>) {
        if self.equiv_scratch.rollback.floor.is_some_and(|f| e.index() > f) {
            self.equiv_scratch.rollback.used_params_journal.push((e, level));
        }
        self.inst.concepts.used_params.insert((e, level), val);
    }

    /// Runs `f` inside a guarded scratch-expression window (WP-5207).
    ///
    /// Brackets `pending_odr` and `potential_caps` around `f`, tracks the
    /// outermost window floor for Class J journals, and rolls back expressions
    /// allocated during `f` when all guards pass. On refusal (or when no
    /// expressions were allocated), all bracketed `pending_odr` /
    /// `potential_caps` entries are restored so behaviour equals not rolling
    /// back.
    pub(crate) fn with_scratch_exprs<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved_odr = std::mem::take(&mut self.pending_odr);
        let saved_caps = std::mem::take(&mut self.potential_caps);
        let mark = self.enter_scratch_exprs();
        let limit = mark.ast.expr_limit();
        let out = f(self);
        let scratch_odr = std::mem::replace(&mut self.pending_odr, saved_odr);
        let scratch_caps = std::mem::replace(&mut self.potential_caps, saved_caps);
        let rolled_back = self.exit_scratch_exprs(mark);
        if rolled_back {
            self.pending_odr.extend(scratch_odr.into_iter().filter(|e| e.index() <= limit));
            self.potential_caps.extend(scratch_caps.into_iter().filter(|e| e.index() <= limit));
        } else {
            self.pending_odr.extend(scratch_odr);
            self.potential_caps.extend(scratch_caps);
        }
        out
    }

    /// Opens a scratch-expression window and snapshots AST, Oven, and Sema
    /// expression-owning state ([`Self::with_scratch_exprs`]; WP-5207).
    fn enter_scratch_exprs(&mut self) -> SemaExprRollbackMark {
        let ast = self.ast.expr_rollback_mark();
        let limit = ast.expr_limit();
        if self.equiv_scratch.rollback.depth == 0 {
            self.equiv_scratch.rollback.floor = Some(limit);
        }
        self.equiv_scratch.rollback.depth += 1;
        self.equiv_scratch.rollback.stats.windows += 1;
        let oven = self.oven.as_deref_mut().map(|o| o.enter_scratch(limit));
        let oven_entered = oven.is_some();
        SemaExprRollbackMark {
            ast,
            oven,
            oven_entered,
            imm: self.imm.expr_mark(),
            srcloc: self.srcloc.expr_mark(),
            special: self.special.expr_mark(),
            ovl: self.ovl.expr_mark(),
            nttp_resolve: self.nttp_resolve.expr_mark(),
            inst: self.inst.expr_mark(),
            func: self.func.as_ref().map(stmt::FnState::expr_mark),
            members_inv: self.equiv_scratch.rollback.members_inv,
            members_gen: self.equiv_scratch.rollback.members_gen,
            template_id_refs_inv: self.equiv_scratch.rollback.template_id_refs_inv,
            template_id_refs_gen: self.equiv_scratch.rollback.template_id_refs_gen,
            deferred_requires_inv: self.equiv_scratch.rollback.deferred_requires_inv,
            fold_ellipsis: self.templ.fold_ellipsis.len(),
            expr_errors: self.expr_errors.len(),
            splice_objects: self.splice_objects.len(),
            atom_cache_journal_len: self.equiv_scratch.rollback.atom_cache_journal.len(),
            used_params_journal_len: self.equiv_scratch.rollback.used_params_journal.len(),
            fn_saved: self.fn_saved.len(),
            mem_inits: self.mem_inits.expr_counts(),
            image_texprs_built: self.image_texprs.built_len(),
            exc_disabled_pattern: self.exc_disabled_pattern.len(),
            consteval_only_pattern: self.consteval_only_pattern.len(),
            default_leaves: self.default_leaves.len(),
            volatile_assigns: self.volatile_assigns.len(),
            odr_pattern_vars: self.odr_pattern_vars.len(),
            misaligned: self.misaligned.len(),
            braced_args: self.braced_args.len(),
            friend_cmp_constraints: self.friend_cmp_constraints.len(),
            conv_walk_stack: self.conv_walk_stack.len(),
            inherited_defaults: self.inherited_defaults.len(),
            designator_rewarn: self.designator_rewarn.len(),
            null_deref_rewarn: self.null_deref_rewarn.len(),
            null_compare_rewarn: self.null_compare_rewarn.len(),
            vararg_recheck: self.vararg_recheck.len(),
            diagnose_if_recheck: self.diagnose_if_recheck.len(),
            null_deref_seen: self.null_deref_seen.len(),
            std_non_addr_warned: self.std_non_addr_warned.len(),
            written_lists: self.written_lists.len(),
            deferred_call_refs: self.deferred_call_refs.len(),
            typo_exprs: self.typo_exprs.len(),
            delayed_typos: self.delayed_typos.len(),
            spec_failures: self.spec_failures.len(),
            copied_exc_marks: self.copied_exc_marks.len(),
        }
    }

    /// True if rolling back expressions above `limit` cannot dangle any
    /// persistent Sema or Oven state recorded since `mark` (WP-5207).
    fn can_rollback_exprs(&self, mark: &SemaExprRollbackMark, limit: u32) -> bool {
        let oven_ok = match (self.oven.as_deref(), mark.oven.as_ref()) {
            (Some(oven), Some(m)) => oven.can_rollback_exprs(Some(m), limit),
            (None, None) => true,
            _ => false,
        };
        let func_ok = match (&self.func, &mark.func) {
            (Some(f), Some(m)) => f.unchanged_since(m),
            (None, None) => true,
            _ => false,
        };
        oven_ok
            && func_ok
            && self.equiv_scratch.rollback.members_inv == mark.members_inv
            && self.equiv_scratch.rollback.template_id_refs_inv == mark.template_id_refs_inv
            && self.equiv_scratch.rollback.deferred_requires_inv == mark.deferred_requires_inv
            && self.eval_replay.as_deref().is_none_or(|r| !r.has_expr_after(limit))
            && self.fn_saved.len() == mark.fn_saved
            && self.mem_inits.expr_counts() == mark.mem_inits
            && self.image_texprs.built_len() == mark.image_texprs_built
            && !self.bmi.has_expr_after(limit)
            && self.imm.unchanged_since(&mark.imm)
            && self.srcloc.unchanged_since(&mark.srcloc)
            && self.special.unchanged_since(&mark.special, limit)
            && self.ovl.can_rollback_exprs(&mark.ovl)
            && self.nttp_resolve.unchanged_since(&mark.nttp_resolve)
            && self.inst.can_rollback_exprs(&mark.inst, limit)
            && self.exc_disabled_pattern.len() == mark.exc_disabled_pattern
            && self.consteval_only_pattern.len() == mark.consteval_only_pattern
            && self.default_leaves.len() == mark.default_leaves
            && self.volatile_assigns.len() == mark.volatile_assigns
            && self.odr_pattern_vars.len() == mark.odr_pattern_vars
            && self.misaligned.len() == mark.misaligned
            && self.braced_args.len() == mark.braced_args
            && self.friend_cmp_constraints.len() == mark.friend_cmp_constraints
            && self.conv_walk_stack.len() == mark.conv_walk_stack
            && self.inherited_defaults.len() == mark.inherited_defaults
            && self.designator_rewarn.len() == mark.designator_rewarn
            && self.null_deref_rewarn.len() == mark.null_deref_rewarn
            && self.null_compare_rewarn.len() == mark.null_compare_rewarn
            && self.vararg_recheck.len() == mark.vararg_recheck
            && self.diagnose_if_recheck.len() == mark.diagnose_if_recheck
            && self.null_deref_seen.len() == mark.null_deref_seen
            && self.std_non_addr_warned.len() == mark.std_non_addr_warned
            && self.written_lists.len() == mark.written_lists
            && self.deferred_call_refs.len() == mark.deferred_call_refs
            && self.typo_exprs.len() == mark.typo_exprs
            && self.delayed_typos.len() == mark.delayed_typos
            && self.spec_failures.len() == mark.spec_failures
            && self.copied_exc_marks.len() == mark.copied_exc_marks
            && self.deferring_template_id_use.is_none()
            && self.extend_collector.is_none()
            && self.vararg_copying.is_none()
            && self
                .arith_warning
                .as_ref()
                .and_then(|w| w.recovered)
                .is_none_or(|e| e.index() <= limit)
    }

    /// Evicts Class J concept journals and Class K `Sema` maps over
    /// `first..=last` after an AST rollback (WP-5207).
    fn evict_sema_expr_range(
        &mut self,
        atom_start: usize,
        used_start: usize,
        expr_errors_prev: usize,
        splice_objects_prev: usize,
        first: u32,
        last: u32,
    ) {
        let in_range = |e: ExprId| e.index() >= first && e.index() <= last;
        {
            let j = &mut self.equiv_scratch.rollback.atom_cache_journal;
            let start = atom_start.min(j.len());
            let mut write = start;
            for read in start..j.len() {
                if in_range(j[read].0) {
                    self.inst.concepts.atom_cache.remove(&j[read]);
                } else {
                    if write != read {
                        j.swap(write, read);
                    }
                    write += 1;
                }
            }
            j.truncate(write);
        }
        {
            let j = &mut self.equiv_scratch.rollback.used_params_journal;
            let start = used_start.min(j.len());
            let mut write = start;
            for read in start..j.len() {
                let key = j[read];
                if in_range(key.0) {
                    self.inst.concepts.used_params.remove(&key);
                } else {
                    j[write] = key;
                    write += 1;
                }
            }
            j.truncate(write);
        }
        if !self.odr_implicit_refs.is_empty() {
            for raw in first..=last {
                self.odr_implicit_refs.remove(&ExprId::new(raw));
            }
        }
        if !self.ref_odr_at_build.is_empty() {
            for raw in first..=last {
                self.ref_odr_at_build.remove(&ExprId::new(raw));
            }
        }
        if !self.member_refs.is_empty() {
            for raw in first..=last {
                self.member_refs.remove(&ExprId::new(raw));
            }
        }
        if !self.elided_ctors.is_empty() {
            for raw in first..=last {
                self.elided_ctors.remove(&ExprId::new(raw));
            }
        }
        if self.expr_errors.len() != expr_errors_prev {
            for raw in first..=last {
                self.expr_errors.remove(&ExprId::new(raw));
            }
        }
        if !self.constant_outer_cleanups.is_empty() {
            for raw in first..=last {
                self.constant_outer_cleanups.remove(&ExprId::new(raw));
            }
        }
        if self.splice_objects.len() != splice_objects_prev {
            for raw in first..=last {
                self.splice_objects.remove(&ExprId::new(raw));
            }
        }
    }

    /// Closes a scratch-expression window, rolling back allocated expressions
    /// when all guards pass, and clearing outermost Class J journals (WP-5207).
    fn exit_scratch_exprs(&mut self, mark: SemaExprRollbackMark) -> bool {
        let limit = mark.ast.expr_limit();
        let allocated = self.ast.exprs.len() > limit as usize;
        let oven_entered = mark.oven_entered;
        let atom_start = mark.atom_cache_journal_len;
        let used_start = mark.used_params_journal_len;
        let mut rolled_back = false;
        if allocated {
            if self.can_rollback_exprs(&mark, limit)
                && let Some((first, last)) = self.ast.rollback_exprs(mark.ast)
            {
                rolled_back = true;
                self.equiv_scratch.rollback.stats.rolled_back += 1;
                if let (Some(oven), Some(om)) = (self.oven.as_deref_mut(), mark.oven) {
                    oven.forget_expr_range(om, first, last);
                }
                self.begin_memo.set(expr::BeginMemo::default());
                self.walk_stack.borrow_mut().clear();
                for (args, _) in &mut self.cand_scratch {
                    args.clear();
                }
                let members_changed = self.equiv_scratch.rollback.members_gen != mark.members_gen;
                let tids_changed =
                    self.equiv_scratch.rollback.template_id_refs_gen != mark.template_id_refs_gen;
                self.ovl.forget_expr_range(first, last, members_changed, tids_changed);
                if self.templ.fold_ellipsis.len() != mark.fold_ellipsis {
                    self.templ.forget_expr_range(first, last);
                }
                self.inst.forget_expr_range(&mark.inst, first, last);
                self.evict_sema_expr_range(
                    atom_start,
                    used_start,
                    mark.expr_errors,
                    mark.splice_objects,
                    first,
                    last,
                );
            } else {
                self.equiv_scratch.rollback.stats.refused += 1;
            }
        }
        if oven_entered && let Some(oven) = self.oven.as_deref_mut() {
            oven.exit_scratch();
        }
        debug_assert!(self.equiv_scratch.rollback.depth > 0);
        self.equiv_scratch.rollback.depth = self.equiv_scratch.rollback.depth.saturating_sub(1);
        if self.equiv_scratch.rollback.depth == 0 {
            self.equiv_scratch.rollback.floor = None;
            self.equiv_scratch.rollback.atom_cache_journal.clear();
            self.equiv_scratch.rollback.used_params_journal.clear();
        }
        #[cfg(debug_assertions)]
        if rolled_back && expr_rollback_audit_enabled() {
            self.assert_no_dangling_expr_ids(limit);
        }
        rolled_back
    }

    /// Asserts that NO `ExprId`-keyed or `ExprId`-holding table on [`Sema`],
    /// [`Ast`], [`Oven`], [`templ::InstState`], or
    /// [`templ::concepts::ConceptState`] retains an [`ExprId`] above `limit`
    /// (WP-5207). Exhaustive over every field of `Sema` so adding a new
    /// `ExprId` table forces an update here.
    #[cfg(debug_assertions)]
    #[allow(clippy::too_many_lines, reason = "exhaustive 339-field destructuring audit")]
    pub fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            ast,
            diags: _,
            target: _,
            abi: _,
            layout_cache: _,
            sections: _,
            ambient: _,
            no_sanitize_not_global: _,
            attr_spellings: _,
            traits: _,
            exceptions: _,
            exc_disabled_seen: _,
            exc_disabled_pattern,
            rtti: _,
            access_control: _,
            reflection: _,
            consteval_only_pattern,
            consteval_only_inits: _,
            immediate_vars: _,
            early_odr_uses: _,
            odr_pattern_vars,
            odr_dmi: _,
            default_leaves,
            subst_expr_depth: _,
            call_recovery: _,
            subst_template_id: _,
            coro_aligned_allocation: _,
            lax_vector_conversions: _,
            range_lifetime_extension: _,
            expansion_element_init: _,
            expansion_vars: _,
            gnu: _,
            lex_opts: _,
            gnu89_inline: _,
            c: _,
            clang_compat: _,
            cf_protection_branch: _,
            sve: _,
            sve_vector_bits: _,
            aarch64_cpu_valid: _,
            target_features: _,
            x86_features: _,
            target_attr_features: _,
            nns_start: _,
            nns_shadowed_typedef: _,
            gnu_lib_builtins: _,
            no_builtin: _,
            no_builtin_fns: _,
            freestanding: _,
            contracts: _,
            sized_deallocation: _,
            aligned_allocation: _,
            contract_checks: _,
            short_enums: _,
            char8: _,
            lib_builtin_name: _,
            clang_constexpr_builtin: _,
            nc_strict_only: _,
            no_builtin_pending: _,
            fp: _,
            fp_eval_on_command_line: _,
            complex_promoted: _,
            complex_div_unmet: _,
            recent_toks: _,
            written_walk_prov,
            cfg_dump: _,
            cfg_stats: _,
            full_deduction: _,
            full_redecl_scan: _,
            tu_prefix: _,
            redecl_index: _,
            explicit_memo: _,
            permissive: _,
            cfg_out: _,
            cfg_max_elems: _,
            cfg_body,
            uninit_scratch,
            inferred_noreturn: _,
            gsl_inferred_pointers: _,
            in_typedef_instantiation: _,
            scopes: _,
            ctx: _,
            func,
            unevaluated: _,
            mangled_types: _,
            unmangled_region: _,
            held_region: _,
            address_operand: _,
            deref_after_amp: _,
            volatile_assigns,
            decltype_calls: _,
            agg_error_mark: _,
            agg_excess: _,
            agg_list_end: _,
            immediate: _,
            constant_full_expr: _,
            capture_reads_variable: _,
            discarding_init: _,
            std: _,
            pending_odr,
            odr_implicit_at: _,
            odr_holder_fn: _,
            odr_implicit_refs,
            ref_odr_at_build,
            potential_caps,
            misaligned,
            imm,
            defining: _,
            suspended_defining: _,
            pattern_member_access: _,
            invalid_defining: _,
            enums: _,
            local_externs: _,
            c_param_tags: _,
            dropped_qualified_locals: _,
            vis_namespaces: _,
            missing_typename_fns: _,
            extern_c: _,
            oven,
            host_calls: _,
            global_ops: _,
            braced_args,
            prototype_params: _,
            declarator_records: _,
            unowned_params: _,
            requires_param_scopes: _,
            concept_uses: _,
            decomp_written: _,
            written_tl_patterns: _,
            written_tl_claimant: _,
            binding_packs: _,
            shadow_ctor: _,
            binding_pack_elems: _,
            refs_minus_assign: _,
            attr_macros: _,
            declared_returns: _,
            handler_type_locs: _,
            type_spec_locs: _,
            inline_fn_begin_locs: _,
            ref_locs: _,
            inner_chunk_locs: _,
            pending_chunk_loc: _,
            constexpr_begin_locs: _,
            friend_fn_decls: _,
            pending_qualified_friend: _,
            pending_unsupported_friend: _,
            pending_friend_class_head: _,
            pending_friend_class_qual: _,
            virt_spec_locs: _,
            instantiating_friend_template: _,
            delayed_bodies: _,
            friend_cmp_constraints,
            pending_friend_cmp,
            friend_template_apart: _,
            constinit_locs: _,
            ref_usable: _,
            auto_referent: _,
            empty_loop_bodies: _,
            group_placeholders: _,
            deferring_call_ref: _,
            deferring_template_id_use,
            classified_call_ref: _,
            declarator_int_recovery: _,
            declarator_declares_fn: _,
            declarator_field: _,
            declarator_distant_exc: _,
            after_def_prev: _,
            after_def_held: _,
            unknown_attr_held: _,
            unknown_attrs_reported: _,
            pending_param_abis: _,
            this_watch: _,
            pending_alias_vla: _,
            reverse_using_shadows: _,
            va_list_type: _,
            int128_typedefs: _,
            ext_vector_typedefs: _,
            splice_fast: _,
            typeid_operands: _,
            meta_subst: _,
            spare_oven,
            eval_replay,
            key_scopes,
            alias_guide_scope: _,
            spec_key_kind: _,
            written_memos,
            lmarks: _,
            nttp_resolve,
            ovl,
            trailing_notes: _,
            omitted_inits: _,
            failures: _,
            emitted_failures: _,
            extensions_silenced: _,
            designator_rewarn,
            null_deref_rewarn,
            null_compare_rewarn,
            vararg_recheck,
            diagnose_if_recheck,
            any_diagnose_if: _,
            null_deref_seen,
            std_non_addr_warned,
            designator_pending: _,
            designated_depth: _,
            written_lists,
            deferred_call_refs,
            classes: _,
            suspended_classes: _,
            implicit_declared: _,
            special,
            delayed_access: _,
            delayed_access_depth: _,
            delayed_deprecations: _,
            delayed_diag_seq: _,
            depr_points: _,
            depr_init: _,
            member_depr_init: _,
            exempt_next_delay: _,
            explicit_conv: _,
            cast_ignores_base_access: _,
            dependent_access: _,
            speculative_friend: _,
            std_meta_ns: _,
            access_failed: _,
            replaying_access: _,
            requires_access_replay: _,
            init_entity: _,
            arith_warning,
            init_var: _,
            access_ctx: _,
            access_checks: _,
            cleanup: _,
            cleanup_saved: _,
            cleanup_marks: _,
            constant_outer_cleanups,
            synth: _,
            vtable_uses: _,
            vtables_used: _,
            vtable_finals: _,
            module_vtables: _,
            synth_noted: _,
            walk_stack,
            classify_memo: _,
            begin_memo,
            imported_bodies_walked: _,
            inst_outer_anchor: _,
            conv_walk_stack,
            equiv_scratch,
            cand_scratch,
            deduce_scratch: _,
            delegating: _,
            c_tentatives: _,
            undefined_used: _,
            undefined_used_seen: _,
            ctor_entity: _,
            ctor_diag_ty: _,
            direct_list_entity: _,
            list_param_note: _,
            list_ctor_active: _,
            ref_temp_note: _,
            mem_inits,
            extend_collector,
            diag_capture: _,
            subst_ledger: _,
            delayed_typos,
            typo_delay: _,
            typo_count: _,
            typo_exprs,
            dropped_typos: _,
            open_specs: _,
            spec_failures,
            spec_exempt: _,
            range_for_outer_depth: _,
            inst_outer_scopes: _,
            vararg_copying,
            cond_typo_at: _,
            pending_cond_typo: _,
            expr_errors,
            delete_cxx26: _,
            unparsed_exc: _,
            delayed_exc_equiv: _,
            unparsed_default_args: _,
            uninstantiated_exc: _,
            copied_exc_marks,
            dyn_exc_rparen: _,
            implicit_exc_dtors: _,
            uninstantiated_annots: _,
            base_annotation_packs: _,
            annot_of_attr: _,
            annot_copyable: _,
            fn_saved,
            member_refs,
            splice_objects,
            oper_override: _,
            elided_ctors,
            temp_copy_second_step: _,
            friend_tag: _,
            pending_friend_tag_binding: _,
            extraneous_tag_head: _,
            nested_tag: _,
            declarator_type_invalid: _,
            declspec_restrict_error: _,
            friend_class_template: _,
            friend_late_exc: _,
            member_friends: _,
            inherited_defaults,
            inherited_aligned: _,
            inh_ctors: _,
            inh_ctor_base: _,
            anon_namespaces: _,
            nsdmi_this: _,
            subst_closures: _,
            contract_ctx: _,
            has_contracts: _,
            post_param_diagnosed: _,
            post_param_pattern_locs: _,
            friend_pattern_prev: _,
            pattern_friend_class_firsts: _,
            initializing: _,
            inst_enable_if: _,
            templ,
            image_texprs,
            inst,
            abstract_noted: _,
            long_double_reported: _,
            srcloc,
            meta_names: _,
            meta_members: _,
            meta_packed_elems: _,
            lambdas,
            lambda_base: _,
            lambda_packs: _,
            lambda_mangle: _,
            size_t_sugar: _,
            signed_size_t_sugar: _,
            ptrdiff_t_sugar: _,
            modules: _,
            bmi,
            declspec_nulls: _,
        } = self;
        ast.assert_no_dangling_expr_ids(limit);
        if let Some(o) = oven.as_deref() {
            o.assert_no_dangling_expr_ids(limit);
        }
        if let Some(o) = spare_oven.as_deref() {
            o.assert_no_dangling_expr_ids(limit);
        }
        imm.assert_no_dangling_expr_ids(limit);
        inst.assert_no_dangling_expr_ids(limit);
        ovl.assert_no_dangling_expr_ids(limit);
        special.assert_no_dangling_expr_ids(limit);
        srcloc.assert_no_dangling_expr_ids(limit);
        templ.assert_no_dangling_expr_ids(limit);
        nttp_resolve.assert_no_dangling_expr_ids(limit);
        bmi.assert_no_dangling_expr_ids(limit);
        image_texprs.assert_no_dangling_expr_ids(limit);
        mem_inits.assert_no_dangling_expr_ids(limit);
        cfg_body.assert_no_dangling_expr_ids(limit);
        uninit_scratch.assert_no_dangling_expr_ids(limit);
        written_walk_prov.assert_no_dangling_expr_ids(limit);
        key_scopes.assert_no_dangling_expr_ids(limit);
        written_memos.assert_no_dangling_expr_ids(limit);
        begin_memo.get().assert_no_dangling_expr_ids(limit);
        if let Some(r) = eval_replay.as_deref() {
            r.assert_no_dangling_expr_ids(limit);
        }
        if let Some(f) = func {
            f.assert_no_dangling_expr_ids(limit);
        }
        for sf in fn_saved {
            if let Some(f) = &sf.func {
                f.assert_no_dangling_expr_ids(limit);
            }
        }
        for l in lambdas {
            l.assert_no_dangling_expr_ids(limit);
        }
        macro_rules! chk_iter {
            ($name:literal, $it:expr) => {
                for e in $it {
                    assert!(
                        e.index() <= limit,
                        "dangling ExprId {e:?} > {limit} in Sema::{} after rollback",
                        $name
                    );
                }
            };
        }
        chk_iter!("exc_disabled_pattern", exc_disabled_pattern.iter().copied());
        chk_iter!("consteval_only_pattern", consteval_only_pattern.iter().copied());
        chk_iter!("default_leaves", default_leaves.values().flatten().copied());
        chk_iter!("volatile_assigns", volatile_assigns.iter().copied());
        chk_iter!("pending_odr", pending_odr.iter().copied());
        chk_iter!("odr_implicit_refs", odr_implicit_refs.iter().copied());
        chk_iter!("ref_odr_at_build", ref_odr_at_build.iter().copied());
        chk_iter!("potential_caps", potential_caps.iter().copied());
        chk_iter!("odr_pattern_vars", odr_pattern_vars.iter().map(|v| v.e));
        chk_iter!("misaligned", misaligned.iter().map(|m| m.member));
        for (e, list) in braced_args {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in Sema::braced_args");
            list.assert_no_dangling_expr_ids(limit);
        }
        for (&k, &v) in friend_cmp_constraints {
            assert!(
                k.index() <= limit && v.index() <= limit,
                "dangling ExprId ({k:?}, {v:?}) in Sema::friend_cmp_constraints"
            );
        }
        if let Some(e) = pending_friend_cmp.as_ref().and_then(|p| p.req) {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in Sema::pending_friend_cmp");
        }
        chk_iter!("deferring_template_id_use", deferring_template_id_use.iter().copied());
        chk_iter!("designator_rewarn", designator_rewarn.keys().copied());
        chk_iter!("null_deref_rewarn", null_deref_rewarn.keys().copied());
        chk_iter!("null_compare_rewarn", null_compare_rewarn.keys().copied());
        chk_iter!("vararg_recheck", vararg_recheck.keys().copied());
        for (&e, (_, args, _)) in diagnose_if_recheck {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in Sema::diagnose_if_recheck");
            chk_iter!("diagnose_if_recheck args", args.iter().copied());
        }
        chk_iter!("null_deref_seen", null_deref_seen.iter().map(|&(e, _)| e));
        chk_iter!("std_non_addr_warned", std_non_addr_warned.iter().copied());
        chk_iter!("written_lists", written_lists.values().copied());
        chk_iter!("deferred_call_refs", deferred_call_refs.iter().map(|&(e, _)| e));
        chk_iter!("constant_outer_cleanups", constant_outer_cleanups.keys().copied());
        chk_iter!("walk_stack", walk_stack.borrow().iter().copied());
        chk_iter!("conv_walk_stack", conv_walk_stack.iter().map(|&(e, _, _)| e));
        for (args, _) in cand_scratch {
            chk_iter!("cand_scratch", args.iter().filter_map(|a| a.expr));
        }
        if let Some(v) = extend_collector {
            chk_iter!("extend_collector", v.iter().copied());
        }
        chk_iter!("delayed_typos", delayed_typos.iter().map(|h| h.expr));
        chk_iter!("typo_exprs", typo_exprs.iter().copied());
        chk_iter!("spec_failures", spec_failures.iter().map(|&(e, _)| e));
        chk_iter!("vararg_copying", vararg_copying.iter().copied());
        chk_iter!("expr_errors", expr_errors.iter().copied());
        chk_iter!("copied_exc_marks", copied_exc_marks.values().copied());
        chk_iter!("member_refs", member_refs.keys().copied());
        chk_iter!("splice_objects", splice_objects.iter().copied());
        chk_iter!("elided_ctors", elided_ctors.keys().copied());
        if let Some(e) = arith_warning.as_ref().and_then(|w| w.recovered) {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in Sema::arith_warning");
        }
        for arg in inherited_defaults.values() {
            if let kiln_ast::types::ArgView::Expr { expr, .. } = arg.view() {
                assert!(
                    expr.index() <= limit,
                    "dangling ExprId {expr:?} in Sema::inherited_defaults"
                );
            }
        }
        chk_iter!(
            "rollback.atom_cache_journal",
            equiv_scratch.rollback.atom_cache_journal.iter().map(|(e, _)| *e)
        );
        chk_iter!(
            "rollback.used_params_journal",
            equiv_scratch.rollback.used_params_journal.iter().map(|&(e, _)| e)
        );
    }

    /// `q` as clang prints a type argument: `'T'`, or `'T' (aka 'int')`
    /// when the canonical spelling differs.
    /// A vector type adds ` (vector of N 'E' values)` (clang's
    /// `ConvertTypeToDiagnosticString`).
    /// clang's `desugarForDiagnostic`
    /// does not desugar `__builtin_va_list`, so a difference only there
    /// gives no `aka`.
    pub fn ty_arg(&self, q: QualType) -> String {
        names::sema_names(self).type_arg(q, self.va_list_type)
    }

    /// `q` printed canonically (fully qualified) without quotes.
    pub fn ty_canonical_str(&self, q: QualType) -> String {
        let names = names::sema_names(self);
        print_type(&self.ast.types, &names, q, PrintOptions::CANONICAL)
    }

    /// `q` printed without quotes.
    pub fn ty_str(&self, q: QualType) -> String {
        let names = names::sema_names(self);
        print_type(&self.ast.types, &names, q, PrintOptions::SUGARED)
    }

    /// `q` printed canonical and fully scoped, without quotes: how clang
    /// prints a declaration's own type (`Context.getTypeDeclType(D)`, a
    /// bare `RecordType`), e.g. `N::X<int>`.
    pub fn decl_ty_str(&self, q: QualType) -> String {
        let names = names::sema_names(self);
        print_type(&self.ast.types, &names, q, PrintOptions::CANONICAL)
    }

    /// The qualified name of `d`, as clang prints a declaration argument.
    pub fn qualified_decl_name(&self, d: DeclId) -> String {
        use kiln_ast::types::TypeNames as _;
        let mut s = String::new();
        names::sema_names(self).write_decl_name(d, true, &mut s);
        s
    }

    /// The unqualified name of `d` with its template arguments, as clang
    /// prints a `NamedDecl` argument without the `q` modifier.
    pub fn unqualified_decl_name(&self, d: DeclId) -> String {
        use kiln_ast::types::TypeNames as _;
        let mut s = String::new();
        names::sema_names(self).write_decl_name(d, false, &mut s);
        s
    }

    /// A nested-name-specifier as written (`N::M::`, `::`).
    pub fn nns_str(&self, n: kiln_ast::ids::NnsId) -> String {
        let mut s = String::new();
        kiln_ast::types::write_nns(&self.ast.types, &names::sema_names(self), n, &mut s);
        s
    }

    /// The simple name of `d` (empty when unnamed).
    pub fn decl_name(&self, d: DeclId) -> String {
        if self.ast.decls.decomp_bindings(d).is_some() {
            return self.decomp_name(d);
        }
        self.decl_name_str(self.ast.decls.get(d).name())
    }

    /// `name` as clang prints it in a diagnostic: identifiers, `operator+`,
    /// the class name for constructors, `~X`, `operator int`.
    pub fn decl_name_str(&self, name: kiln_ast::names::DeclName) -> String {
        self.ast.names.simple_spelling(name, self.ast.symbols()).unwrap_or_else(|| {
            let mut s = String::new();
            kiln_ast::dump::AstNames::new(&self.ast).write_decl_name_value(name, &mut s);
            s
        })
    }
}

/// clang's `NoSFINAE` errors: reported even in a SFINAE context, not a
/// substitution failure ([temp.constr.atomic]/3: a constraint whose
/// satisfaction depends on itself, a non-`bool` atomic constraint, or a
/// non-constant constraint expression).
fn is_sfinae_report(id: DiagId) -> bool {
    // `err_template_recursion_depth_exceeded` is `NoSFINAE` too: a
    // satisfaction check that recurses in a deduction stops with it
    // (WP-1456).
    matches!(
        id,
        DiagId::sema_constraint_depends_on_self
            | DiagId::sema_template_recursion_depth
            | DiagId::sema_non_bool_atomic_constraint
            | DiagId::sema_non_constant_constraint
    )
}

/// An access-control error ([class.access]) that clang's
/// `SuppressAccessChecks` discards.
fn is_access_error(id: DiagId) -> bool {
    matches!(
        id,
        DiagId::sema_access_base_conv
            | DiagId::sema_access_base_ctor
            | DiagId::sema_access_base_downcast
            | DiagId::sema_access_ctor
            | DiagId::sema_access_dtor
            | DiagId::sema_access_field_ctor
            | DiagId::sema_access_member
    )
}

/// clang's `SFINAEFailure` warnings: in a SFINAE context they are a
/// substitution failure whatever the mapped severity, even under
/// `-Wno-…` or `#pragma … ignored` (`Sema::EmitDiagnostic` consults the
/// SFINAE response before the mapping; narrowing: [dcl.init.list]/3,
/// [temp.deduct.general]/8). Outside one they are ordinary warnings.
/// The extension for a regular-vs-reversed rewritten-operator tie
/// ([over.match.best.general]/2, [over.match.oper]/3.4) is ill-formed
/// C++20 that clang and GCC accept only outside SFINAE (WP-1322); so are
/// a rewritten `operator==` not returning `bool`, too many braces around a
/// scalar initializer and brace elision in a designated initializer
/// (clang 19 marks each `SFINAEFailure`, WP-1236). So is a qualified
/// injected-class-name taken for its type or template despite the
/// `typename`/`template` keyword ([class.qual]/2, WP-1889). Clang also
/// marks C++17 bool increment ([expr.pre.incr]/1) and the C++11
/// extension converting a string literal to `char*` (WP-4084).
fn is_sfinae_failure(id: DiagId) -> bool {
    matches!(
        id,
        DiagId::ext_bad_cxx_cast_qualifiers_away_incoherent
            | DiagId::ext_pointer_to_const_ref_member_on_rvalue
            | DiagId::sema_cce_narrowing_value
            | DiagId::sema_designated_init_brace_elision
            | DiagId::sema_designated_init_reordered
            | DiagId::sema_increment_bool
            | DiagId::sema_init_list_constant_narrowing
            | DiagId::sema_init_list_constant_narrowing_const_reference
            | DiagId::sema_init_list_type_narrowing
            | DiagId::sema_init_list_type_narrowing_const_reference
            | DiagId::sema_init_list_variable_narrowing
            | DiagId::sema_init_list_variable_narrowing_const_reference
            | DiagId::sema_initializer_overrides
            | DiagId::sema_initializer_union_overrides
            | DiagId::sema_many_braces_around_scalar
            | DiagId::sema_ovl_ambiguous_reversed_operator
            | DiagId::sema_ovl_rewrite_equalequal_not_bool_ext
            | DiagId::sema_qualified_ctor_name_despite_keyword
            | DiagId::sema_writable_string_conversion
    )
}

/// Whether `id` counts as a failure diagnostic regardless of mapped severity
/// (an error, default-error warning, or SFINAE-failure-class diagnostic).
fn is_failure_diag(id: DiagId) -> bool {
    id.class() == DiagClass::Error || id.is_default_error() || is_sfinae_failure(id)
}

#[cfg(test)]
mod rollback_contract_tests {
    use std::path::{Path, PathBuf};

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("workspace root")
            .to_path_buf()
    }

    /// Strips `//` line comments and string literals from `src` (replacing
    /// their contents with spaces while keeping newlines) so brace matching
    /// and token checks inspect only code.
    fn strip_comments_and_strings(src: &str) -> String {
        let bytes = src.as_bytes();
        let mut out = String::with_capacity(src.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    out.push(' ');
                    i += 1;
                }
            } else if bytes[i] == b'"' {
                out.push('"');
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        out.push(' ');
                        out.push(' ');
                        i += 2;
                    } else if bytes[i] == b'"' {
                        out.push('"');
                        i += 1;
                        break;
                    } else {
                        out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                }
            } else {
                out.push(bytes[i] as char);
                i += 1;
            }
        }
        out
    }

    /// Extracts the body of `fn <name>` (including signature and `{ ... }`)
    /// from stripped source `code`.
    fn extract_fn_body<'a>(code: &'a str, fn_name: &str) -> Option<&'a str> {
        let needle = format!("fn {fn_name}");
        let mut offset = 0;
        while let Some(pos) = code[offset..].find(&needle) {
            let start = offset + pos;
            let after = start + needle.len();
            let next_ok = code.as_bytes().get(after).is_some_and(|&b| b == b'(' || b == b'<');
            if next_ok {
                let brace_rel = code[after..].find('{')?;
                let mut depth = 0usize;
                for (i, ch) in code[after + brace_rel..].char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(&code[start..=after + brace_rel + i]);
                            }
                        }
                        _ => {}
                    }
                }
                return None;
            }
            offset = after;
        }
        None
    }

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read_dir") {
            let p = entry.expect("dir entry").path();
            if p.is_dir() {
                collect_rs_files(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") {
                out.push(p);
            }
        }
    }

    /// Source lint enforcing the scratch-expression rollback cost contract
    /// (spec/ast.md §5.1, WP-5207):
    /// 1. Rollback mark, guard, and eviction functions across `kiln_sema`,
    ///    `kiln_oven`, and `kiln_ast` must contain zero `.retain(` calls and
    ///    zero whole-table `.iter().any(` / `.keys().any(` / `.values().any(`
    ///    / `.iter().all(` scans.
    /// 2. Class X and Class J `Sema` maps must only be inserted through their
    ///    single tracking helper in `crates/kiln_sema/src/lib.rs`.
    #[test]
    fn rollback_contract_forbids_whole_table_scans_and_bypassed_inserts() {
        let root = workspace_root();
        let targets: &[(&str, &[&str])] = &[
            (
                "crates/kiln_sema/src/lib.rs",
                &[
                    "with_scratch_exprs",
                    "enter_scratch_exprs",
                    "can_rollback_exprs",
                    "evict_sema_expr_range",
                    "exit_scratch_exprs",
                ],
            ),
            (
                "crates/kiln_sema/src/overload/mod.rs",
                &["expr_mark", "can_rollback_exprs", "forget_expr_range"],
            ),
            (
                "crates/kiln_sema/src/templ/concepts/mod.rs",
                &["expr_mark", "can_rollback_exprs", "forget_expr_range"],
            ),
            (
                "crates/kiln_sema/src/templ/mod.rs",
                &["expr_mark", "can_rollback_exprs", "forget_expr_range"],
            ),
            ("crates/kiln_sema/src/bmi_ast.rs", &["has_expr_after"]),
            ("crates/kiln_sema/src/session.rs", &["has_expr_after"]),
            (
                "crates/kiln_oven/src/reclaim.rs",
                &["enter_scratch", "exit_scratch", "can_rollback_exprs", "forget_expr_range"],
            ),
            ("crates/kiln_oven/src/frame.rs", &["remove_stub"]),
            (
                "crates/kiln_ast/src/ast.rs",
                &["expr_rollback_mark", "can_rollback_exprs", "rollback_exprs"],
            ),
            ("crates/kiln_ast/src/expr.rs", &["mark", "rollback_to", "remove_expr_range"]),
            (
                "crates/kiln_ast/src/templates.rs",
                &["expr_mark", "non_expr_unchanged", "rollback_requires", "remove_expr_range"],
            ),
        ];
        let forbidden =
            [".retain(", ".iter().any(", ".keys().any(", ".values().any(", ".iter().all("];
        for &(rel, fns) in targets {
            let src = std::fs::read_to_string(root.join(rel))
                .unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));
            let code = strip_comments_and_strings(&src);
            for &fn_name in fns {
                let body = extract_fn_body(&code, fn_name)
                    .unwrap_or_else(|| panic!("missing fn `{fn_name}` in {rel}"));
                for pat in forbidden {
                    assert!(
                        !body.contains(pat),
                        "rollback contract violation: `{rel}` fn `{fn_name}` contains forbidden whole-table scan `{pat}`"
                    );
                }
            }
        }

        // Verify Class X and Class J Sema map inserts only occur inside their
        // single helper in `crates/kiln_sema/src/lib.rs`.
        let mut files = Vec::new();
        collect_rs_files(&root.join("crates/kiln_sema/src"), &mut files);
        let tracked = [
            ".ovl.members.insert(",
            ".ovl.template_id_refs.insert(",
            ".inst.concepts.deferred_requires.insert(",
            ".inst.concepts.atom_cache.insert(",
            ".inst.concepts.used_params.insert(",
        ];
        let helper_file = root.join("crates/kiln_sema/src/lib.rs");
        for file in files {
            if file == helper_file {
                continue;
            }
            let src = std::fs::read_to_string(&file).expect("read sema source");
            let code = strip_comments_and_strings(&src);
            for pat in tracked {
                assert!(
                    !code.contains(pat),
                    "rollback contract violation: `{}` bypasses single insert helper with `{pat}`",
                    file.display()
                );
            }
        }
    }
}
