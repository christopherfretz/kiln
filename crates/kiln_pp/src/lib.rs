//! Translation phase 4: the preprocessor ([cpp]).
//!
//! See `docs/ARCHITECTURE.md` and `spec/pp.md` for the contract
//! this crate implements.
//!
//! The core ([`Preprocessor`]) owns directives, conditional skipping, macro
//! expansion, `_Pragma`, the predefined and builtin macros, and the
//! `-E` printer ([`print`]). Everything that depends on the outside world
//! is a hook installed on the preprocessor:
//!
//! - [`IncludeResolver`]: `#include`, `#include_next`, `#embed`,
//!   `__has_include`, `__has_embed` (header search WP-014, `#embed`
//!   resources WP-016);
//! - [`IfEvaluator`]: the value of a `#if` / `#elif` expression (WP-015);
//! - [`FeatureQueries`]: `__has_builtin`, `__has_attribute`,
//!   `__has_feature`, ... (the tables of WP-015);
//! - [`PpCallbacks`]: observers and pragma handlers (`-M` dependency
//!   output with WP-014, `-dD` / `-dI` with WP-017, phase-7 pragmas).
//!
//! `#pragma once` and the include-guard optimization (clang's
//! `MultipleIncludeOpt`) are in the core.
#![forbid(unsafe_code)]

pub mod bmi;
mod builtin;
mod callbacks;
mod cond;
mod diag_map;
mod directive;
mod expand;
mod features;
mod guard_proof;
mod ifeval;
mod include;
mod localtime;
mod lookups;
mod macro_history;
mod macros;
mod modules;
mod name_gate;
mod options;
mod pragma;
mod predef;
mod preprocessor;
pub mod print;
mod profile;
mod record;
mod resolver;
mod search;
mod shadow;
mod snap;
pub mod state;
mod tok;

pub use builtin::{
    Builtin, BuiltinPositionClass, CoordinateBuiltinKind, FeatureQueries, NoFeatures,
    StatefulBuiltinKind, TargetQuery,
};
pub use callbacks::{
    FileChange, ModuleFileRead, NoCallbacks, PpCallbacks, PragmaInfo, PragmaIntroducer,
    PragmaMessageKind,
};
pub use cond::{IfContext, IfEvaluator};
pub use diag_map::literal_diags;
pub use features::{
    ClangFeatures, FeatureFlag, FeatureTable, TargetBuiltins, is_builtin_func, is_library_builtin,
    table_keys,
};
pub use ifeval::IfEval;
pub use include::{
    EmbedData, EmbedRequest, IncludeKind, IncludeRequest, IncludeResolver, MemoryResolver,
    NoIncludes, ResolvedInclude, ResolvedSkippedHeader, SkippedDroppedDirReason,
    SkippedIncludeLookup, SkippedLookupResult, SkippedOpaqueReason, SkippedProbeEntry,
    SkippedProbeOrigin, SkippedProbeOutcome, SkippedTargetKey,
};
pub use lookups::{Found, Lookup, LookupForm, LookupLog, Trust};
pub use macros::{AttrMacro, MacroDef, MacroTable};
pub use modules::{
    DirectiveKind, DirectiveParts, ImageImport, LoadedBmi, ModuleDirective, ModuleOptions,
    StdModuleCache, StdModuleFile, has_module_lines, header_unit_key, header_unit_key_in,
};
pub use options::{
    ClangCompat, Havoc, MetaHint, MetaHintLib, MetaProbe, PpOptions, PpRecordScope, Shadow,
    ShadowFile, VolatileFn,
};
#[doc(hidden)]
pub use pragma::wrap_differential_pp_pragmas;
pub use predef::{
    ArmTarget, CmdMacro, OptLevel, PCH_LINE, PicModel, PredefConfig, build_predefines,
    pch_replay_end_offsets,
};
pub use preprocessor::{
    MacroDefDigest, Marker, ObservedBuiltinMacroKind, ObservedBuiltinMacroUse, ObservedDirective,
    ObservedDirectiveKind, ObservedMacroEvent, ObservedMacroUse, PpItem, Preprocessor,
};
pub use print::{PrintOptions, print_macros, print_preprocessed};
pub use record::{
    Arg, Carried, CarriedCheck, Compiled, CondIx, CondKind, CondOutcome, Conditional, DefEnd,
    DefIx, DefSource, Definition, DeliveredBefore, DirFact, DirLineKind, Divergence, DumpOptions,
    ExpFlags, ExpIx, Expansion, Fate, FateCheck, ImageUnit, IncContext, IncIx, IncKind, IncOutcome,
    Inclusion, Instance, LineDirective, Made, MadeKind, ModDirFact, NotCompiled, NotKnown, Origin,
    ParamUse, PpRecord, PragmaDisposition, PragmaOpFact, Provenance, Query, Read, ReadKind,
    ReadOwner, RecordCarry, RecordFlags, RestoredWhy, ShadowInfo, ShadowStats, SkippedIncIx,
    SkippedIncOperandKind, SkippedIncResolution, SkippedInclusion, SkippedMacro, SkippedMacroIx,
    SkippedMacroKind, SpelledIn, StackEvent, StackKind, Undef, Use,
};
pub use record::{NoWritten, Place, Written};
pub use resolver::{HeaderSearch, SearchEvent, SearchObserver};
pub use search::{
    Characteristic, DirGroup, DropReason, DroppedDir, HeaderFs, MemoryFs, OverlayFs, RealFs,
    SearchDir, SearchDirOrigin, SearchDirSpec, SearchList, SkippedFsProbe, SkippedHeaderFs,
    join_path, parent_dir,
};
pub use snap::{PP_SNAPSHOT_FIELDS, PpFieldClass};
