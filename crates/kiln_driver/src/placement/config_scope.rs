//! Query-time configuration-scope analysis for namespace placement
//! (spec/ast.md §4.3.1 step 7, WP-5217).
//!
//! Lexes the finished unit's read files lazily on the first placement query
//! using `kiln_lex::Lexer` with the unit's `LexOptions` and a private
//! `Interner` (never mutating `ast.symbols()`), and caches the result beside
//! [`PlacementIndex`].

mod a7;
mod annotation_uses;
pub use a7::{macro_name_status, paste_closure};
mod body_builtin_call;
mod compiler_call;
mod defined_pieces;
mod deprecated_annotation;
mod enum_alias;
mod export_annotation;
mod general_attribute;
mod include_operand;
mod numeric_fallback;
mod observed;
mod pieces;
mod pragma_ops;
pub(super) mod provenance;
mod skipped_definition;
mod text_shape;
#[cfg(test)]
mod wp5319_headers;

use pragma_ops::SkippedPragmaState;

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use kiln_ast::ns_placement::{PlacementIndex, PlacementScope, after_leading_splices};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{
    Interner, LexMode, LexOptions, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token,
};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, DefSource, IncKind, IncOutcome, PpRecord, PpRecordScope,
    RecordFlags, ResolvedSkippedHeader, SkippedIncOperandKind, SkippedIncResolution,
    SkippedIncludeLookup, SkippedLookupResult, SkippedMacro, SkippedTargetKey,
};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use super::{
    A5ExternalMacroPolicy, A5UnknownContributor, ArmLiveness, AssumedExternalMacros,
    AssumedObservedArms, AssumedPasteProducts, ExternalMacroNeutrality,
    ExternalMacroNeutralityEvidence, ExternalMacroUnknown, NonNeutralMacroProvenance,
    NonNeutralMacroReason, Placement, PlacementAssumptions, PlacementEvidence, PlacementHazard,
    PlacementHazardArm, PlacementHazardReport, PlacementHazardRule, PlacementOptions,
    PlacementReason, PlacementSite, UnknownNeutralityReason, WaivedArmTarget, condition_stack,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct PragmaOpsCacheKey {
    sm_id: u64,
    sm_files: usize,
    sm_expansions: u32,
    syms_id: u64,
    opts: LexOptions,
    record_shape: (Option<FileId>, usize, usize, usize, usize, usize, usize, usize),
}

impl PragmaOpsCacheKey {
    fn of(sm: &SourceManager, syms: &Interner, pp: &PpRecord, opts: LexOptions) -> Self {
        Self {
            sm_id: sm.instance_id(),
            sm_files: sm.file_count(),
            sm_expansions: sm.expansion_count(),
            syms_id: syms.instance_id(),
            opts,
            record_shape: (
                pp.main_file(),
                pp.prefix_main_files().len(),
                pp.defs().len(),
                pp.undefs().len(),
                pp.skipped_macros().len(),
                pp.stack_events().len(),
                pp.incs().len(),
                pp.conds().len(),
            ),
        }
    }
}

struct CachedSkippedPragmas {
    key: PragmaOpsCacheKey,
    state: SkippedPragmaState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CondArmMapCacheKey {
    sm_id: u64,
    sm_files: usize,
    sm_expansions: u32,
    incs_len: usize,
    conds_len: usize,
}

impl CondArmMapCacheKey {
    fn of(sm: &SourceManager, pp: &PpRecord) -> Self {
        Self {
            sm_id: sm.instance_id(),
            sm_files: sm.file_count(),
            sm_expansions: sm.expansion_count(),
            incs_len: pp.incs().len(),
            conds_len: pp.conds().len(),
        }
    }
}

struct CachedCondArmMap {
    key: CondArmMapCacheKey,
    map: CondArmMap,
}

// Per-PpRecord derived summaries that follow the same PpRecord mutation and
// restore lifetime. Building one summary must not trigger another.
#[derive(Default)]
struct RecordFacts {
    reach: OnceLock<compiler_call::ResultForUnit>,
    directives: OnceLock<provenance::RecordSites>,
    skipped_pragmas: OnceLock<CachedSkippedPragmas>,
    cond_arms: OnceLock<CachedCondArmMap>,
}

fn record_facts(pp: &PpRecord) -> Option<&RecordFacts> {
    pp.cached_condition_reach(|| Box::<RecordFacts>::default()).downcast_ref()
}

/// Lazily borrows the cached per-record [`CondArmMap`], falling back to a
/// local build if the cache key mismatches.
struct LazyCondArmMap<'a> {
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    fallback: OnceCell<CondArmMap>,
}

impl<'a> LazyCondArmMap<'a> {
    fn new(sm: &'a SourceManager, pp: &'a PpRecord) -> Self {
        Self { sm, pp, fallback: OnceCell::new() }
    }

    fn get(&self) -> &CondArmMap {
        let key = CondArmMapCacheKey::of(self.sm, self.pp);
        if let Some(facts) = record_facts(self.pp) {
            let entry = facts.cond_arms.get_or_init(|| CachedCondArmMap {
                key,
                map: CondArmMap::build(self.sm, self.pp, &cond_rows_by_instance(self.sm, self.pp)),
            });
            if entry.key == key {
                return &entry.map;
            }
        }
        self.fallback.get_or_init(|| {
            CondArmMap::build(self.sm, self.pp, &cond_rows_by_instance(self.sm, self.pp))
        })
    }
}

/// Step-7 certification evidence: assumption bitset paired with the complete
/// assumed external-macro name set (A5, WP-5278) and complete assumed
/// non-live conditional arm set (A6, WP-5282).
#[derive(Clone, Debug, Default)]
pub(crate) struct Step7Evidence {
    pub assumptions: PlacementAssumptions,
    pub assumed_external_macros: AssumedExternalMacros,
    pub assumed_observed_arms: AssumedObservedArms,
    pub assumed_paste_products: AssumedPasteProducts,
}

impl Step7Evidence {
    fn merge(&mut self, other: &Self) {
        self.assumptions.insert(other.assumptions);
        self.assumed_external_macros.merge(&other.assumed_external_macros);
        self.assumed_observed_arms.merge(&other.assumed_observed_arms);
        self.assumed_paste_products.merge(&other.assumed_paste_products);
    }

    fn insert_assumptions(&mut self, a: PlacementAssumptions) {
        self.assumptions.insert(a);
    }

    fn record_a5(&mut self, deps: &A5Deps, options: &PlacementOptions) {
        if !deps.is_none() {
            self.assumptions.insert(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL);
            if let A5Deps::Known(_, Some(arms)) = deps {
                if !options.a6_observed_configurations {
                    self.assumed_external_macros = AssumedExternalMacros::Unknown;
                    return;
                }
                self.record_a6(arms);
            }
            self.assumed_external_macros.merge(&deps.to_public());
        }
    }

    fn record_a6(&mut self, deps: &A6Deps) {
        debug_assert!(!deps.has_conflict(), "A6 must never credit a live or unterminated arm");
        if deps.is_admissible() {
            self.assumptions.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            self.assumed_observed_arms.merge(&deps.to_public());
        }
    }
}

/// Outcome of mapping a candidate waived arm or skipped `#include` site to a
/// canonical [`WaivedArmTarget`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum ArmTargetLookup {
    /// Stably identified non-live arm or skipped `#include` site.
    Target(WaivedArmTarget),
    /// Non-live, but could not be stably identified (e.g., synthetic file name
    /// or non-file location) -> upgrades `A6Deps` to `Unknown`.
    Unidentifiable,
    /// This arm or `#include` site WAS LIVE in another inclusion instance of
    /// the current compile command -> A6 MUST fail closed (`Conflict`).
    LiveElsewhere,
    /// The conditional never reached its closing directive. A malformed
    /// chain cannot supply a waiver, even for a cut before its opener.
    Unterminated,
}

/// Complete set of non-live conditional arms and skipped `#include` sites whose
/// non-execution must be assumed under A6 to waive a hazard or macro
/// instability (WP-5282).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum A6Deps {
    #[default]
    None,
    Known(BTreeSet<WaivedArmTarget>),
    Unknown,
    /// A site was live, its chain is unterminated, or preprocessing
    /// failed before we could certify the observed directives. None of
    /// these cases can be waived, even with an unknown receipt.
    Conflict,
}

impl A6Deps {
    const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    const fn has_conflict(&self) -> bool {
        matches!(self, Self::Conflict)
    }

    const fn is_admissible(&self) -> bool {
        !matches!(self, Self::None | Self::Conflict)
    }

    fn is_exact_known(&self) -> bool {
        matches!(self, Self::Known(known) if !known.is_empty())
    }

    fn into_waiver(self) -> Option<Self> {
        if self.is_admissible() { Some(self) } else { None }
    }

    fn insert_lookup(&mut self, lookup: ArmTargetLookup) {
        match (self, lookup) {
            (slot, ArmTargetLookup::LiveElsewhere | ArmTargetLookup::Unterminated) => {
                *slot = Self::Conflict;
            }
            (Self::Conflict | Self::Unknown, _) => {}
            (slot, ArmTargetLookup::Unidentifiable) => *slot = Self::Unknown,
            (slot @ Self::None, ArmTargetLookup::Target(t)) => {
                let mut set = BTreeSet::new();
                set.insert(t);
                *slot = Self::Known(set);
            }
            (Self::Known(set), ArmTargetLookup::Target(t)) => {
                set.insert(t);
            }
        }
    }

    fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (_, Self::None) | (Self::Conflict, _) => {}
            (slot, Self::Conflict) => *slot = Self::Conflict,
            (Self::Unknown, _) => {}
            (Self::None, Self::Known(b)) if b.is_empty() => {}
            (Self::None, _) => *self = other.clone(),
            (_, Self::Unknown) => *self = Self::Unknown,
            (Self::Known(a), Self::Known(b)) => a.extend(b.iter().cloned()),
        }
    }

    fn to_public(&self) -> AssumedObservedArms {
        match self {
            Self::None | Self::Conflict => AssumedObservedArms::None,
            Self::Known(set) if set.is_empty() => AssumedObservedArms::None,
            Self::Known(set) => AssumedObservedArms::Known(set.clone()),
            Self::Unknown => AssumedObservedArms::Unknown,
        }
    }
}

/// Ordered directive list for one conditional chain in a file instance.
#[derive(Clone, Debug)]
struct ChainDirList {
    explicit_arms: Vec<CondIx>,
    has_else: bool,
    endif: Option<CondIx>,
}

/// File-local, cross-command-stable conditional chain and arm numbering map
/// used to build canonical [`WaivedArmTarget`] records under A6 (WP-5282),
/// paired with command-wide live arm / live `#include` site sets so an arm or
/// `#include` live in ANY inclusion instance of a multiply-included header is
/// never waived as non-live.
#[derive(Clone, Debug, Default)]
struct CondArmMap {
    /// Opener `CondIx` -> 0-based chain index within its file instance in
    /// physical source order.
    chain_id: FxHashMap<CondIx, u32>,
    /// Any `CondIx` (opener, `#elif*`, `#else`, or `#endif`) -> 0-based arm
    /// index within its chain (`#endif` carries `num_explicit_arms`, used for
    /// untaken implicit `#else` arms).
    arm_index: FxHashMap<CondIx, u32>,
    /// Opener `CondIx` -> all explicit arms and optional closing `#endif`.
    chain_arms: FxHashMap<CondIx, ChainDirList>,
    /// Every `(FileId, hash_byte_offset)` of a conditional arm (including
    /// taken implicit `#else` arms keyed at `#endif`) that was LIVE in at least
    /// one inclusion instance of this compile command.
    live_arm_sites: FxHashSet<(FileId, u32)>,
    /// Same as `live_arm_sites`, keyed by `(file_name, hash_byte_offset)` for
    /// files opened via distinct `FileId`s with identical names.
    live_arm_by_name: FxHashSet<(String, u32)>,
    /// Every `(FileId, hash_byte_offset)` of a `#include` directive that was
    /// LIVE (`pp.incs()`) in at least one inclusion instance of this command.
    live_include_sites: FxHashSet<(FileId, u32)>,
    /// Same as `live_include_sites`, keyed by `(file_name, hash_byte_offset)`.
    live_include_by_name: FxHashSet<(String, u32)>,
}

fn live_include_site(sm: &SourceManager, inc: &kiln_pp::Inclusion) -> Option<(FileId, u32)> {
    if matches!(inc.kind, IncKind::CommandLine | IncKind::HeaderImport) || !inc.hash.is_file() {
        return None;
    }
    sm.offset_of(inc.hash)
}

#[cfg(test)]
std::thread_local! {
    static COND_ARM_MAP_BUILD_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn take_cond_arm_map_build_calls() -> usize {
    COND_ARM_MAP_BUILD_CALLS.with(|c| c.replace(0))
}

impl CondArmMap {
    fn build(
        sm: &SourceManager,
        pp: &PpRecord,
        conds_by_base: &FxHashMap<Loc, Vec<CondIx>>,
    ) -> Self {
        #[cfg(test)]
        COND_ARM_MAP_BUILD_CALLS.with(|c| c.set(c.get() + 1));

        let mut chain_id = FxHashMap::default();
        let mut arm_index = FxHashMap::default();
        let mut chain_arms = FxHashMap::default();
        let mut live_arm_sites = FxHashSet::default();
        let mut live_arm_by_name = FxHashSet::default();
        let mut live_include_sites = FxHashSet::default();
        let mut live_include_by_name = FxHashSet::default();

        for conds in conds_by_base.values() {
            let mut next_chain_id = 0u32;
            for &cix in conds {
                let row = pp.cond(cix);
                if !row.kind().is_opener() {
                    continue;
                }
                chain_id.insert(cix, next_chain_id);
                next_chain_id = next_chain_id.saturating_add(1);
                let mut explicit_arms = Vec::new();
                let mut has_else = false;
                let mut any_explicit_taken = false;
                let mut endif = None;
                let mut cur = Some(cix);
                let mut idx = 0u32;
                while let Some(arm) = cur {
                    if idx >= 100_000 {
                        endif = None;
                        break;
                    }
                    let crow = pp.cond(arm);
                    arm_index.insert(arm, idx);
                    if crow.kind() == CondKind::Endif {
                        endif = Some(arm);
                        break;
                    }
                    if crow.kind() == CondKind::Else {
                        has_else = true;
                    }
                    if crow.outcome() == CondOutcome::Taken {
                        any_explicit_taken = true;
                        if crow.hash.is_file()
                            && let Some((fid, start)) = sm.offset_of(crow.hash)
                        {
                            live_arm_sites.insert((fid, start));
                            live_arm_by_name.insert((sm.file_name(fid).to_owned(), start));
                        }
                    }
                    explicit_arms.push(arm);
                    idx += 1;
                    cur = crow.next();
                }
                if !has_else
                    && !any_explicit_taken
                    && let Some(endif_ix) = endif
                    && pp.cond(endif_ix).outcome() == CondOutcome::Closes
                {
                    let erow = pp.cond(endif_ix);
                    if erow.hash.is_file()
                        && let Some((fid, start)) = sm.offset_of(erow.hash)
                    {
                        live_arm_sites.insert((fid, start));
                        live_arm_by_name.insert((sm.file_name(fid).to_owned(), start));
                    }
                }
                chain_arms.insert(cix, ChainDirList { explicit_arms, has_else, endif });
            }
        }

        for inc in pp.incs() {
            if let Some((fid, start)) = live_include_site(sm, inc) {
                live_include_sites.insert((fid, start));
                live_include_by_name.insert((sm.file_name(fid).to_owned(), start));
            }
        }

        Self {
            chain_id,
            arm_index,
            chain_arms,
            live_arm_sites,
            live_arm_by_name,
            live_include_sites,
            live_include_by_name,
        }
    }

    fn has_stable_file_name(name: &str) -> bool {
        !name.is_empty() && !matches!(name, "<stdin>" | "-" | "<built-in>" | "<command line>")
    }

    fn is_arm_live_elsewhere(&self, sm: &SourceManager, fid: FileId, start: u32) -> bool {
        self.live_arm_sites.contains(&(fid, start))
            || self.live_arm_by_name.contains(&(sm.file_name(fid).to_owned(), start))
    }

    fn is_include_live_elsewhere(&self, sm: &SourceManager, fid: FileId, start: u32) -> bool {
        self.live_include_sites.contains(&(fid, start))
            || self.live_include_by_name.contains(&(sm.file_name(fid).to_owned(), start))
    }

    fn arm_target(
        &self,
        sm: &SourceManager,
        pp: &PpRecord,
        chain: CondIx,
        arm: CondIx,
    ) -> ArmTargetLookup {
        let crow = pp.cond(arm);
        if crow.hash.is_file()
            && let Some((fid, start)) = sm.offset_of(crow.hash)
            && self.is_arm_live_elsewhere(sm, fid, start)
        {
            return ArmTargetLookup::LiveElsewhere;
        }
        if self.chain_arms.get(&chain).is_some_and(|list| list.endif.is_none()) {
            return ArmTargetLookup::Unterminated;
        }
        let Some(&cid) = self.chain_id.get(&chain) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let Some(&aidx) = self.arm_index.get(&arm) else {
            return ArmTargetLookup::Unidentifiable;
        };
        if !crow.hash.is_file() || !crow.end.is_file() {
            return ArmTargetLookup::Unidentifiable;
        }
        let Some((fid, start)) = sm.offset_of(crow.hash) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let Some((efid, end)) = sm.offset_of(crow.end) else {
            return ArmTargetLookup::Unidentifiable;
        };
        if fid != efid || start > end {
            return ArmTargetLookup::Unidentifiable;
        }
        let file_name = sm.file_name(fid);
        if !Self::has_stable_file_name(file_name) {
            return ArmTargetLookup::Unidentifiable;
        }
        let text = sm.text(fid);
        let Some(slice) = text.get(start as usize..end as usize) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let trimmed = slice.trim_end_matches(['\r', '\n']);
        let Some(trimmed_end) =
            u32::try_from(trimmed.len()).ok().and_then(|len| start.checked_add(len))
        else {
            return ArmTargetLookup::Unidentifiable;
        };
        let condition_text = if crow.kind() == CondKind::Endif {
            "implicit #else".to_owned()
        } else {
            trimmed.to_owned()
        };
        ArmTargetLookup::Target(WaivedArmTarget::ConditionalArm {
            file: file_name.to_owned(),
            chain_id: cid,
            arm_index: aidx,
            byte_range: (start, trimmed_end),
            condition_text,
        })
    }

    fn skipped_include_target(
        &self,
        sm: &SourceManager,
        chain: CondIx,
        arm: CondIx,
        inc_hash: Loc,
    ) -> ArmTargetLookup {
        if inc_hash.is_file()
            && let Some((fid, start)) = sm.offset_of(inc_hash)
            && self.is_include_live_elsewhere(sm, fid, start)
        {
            return ArmTargetLookup::LiveElsewhere;
        }
        if self.chain_arms.get(&chain).is_some_and(|list| list.endif.is_none()) {
            return ArmTargetLookup::Unterminated;
        }
        let Some(&cid) = self.chain_id.get(&chain) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let Some(&aidx) = self.arm_index.get(&arm) else {
            return ArmTargetLookup::Unidentifiable;
        };
        if !inc_hash.is_file() {
            return ArmTargetLookup::Unidentifiable;
        }
        let Some((fid, start)) = sm.offset_of(inc_hash) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let file_name = sm.file_name(fid);
        if !Self::has_stable_file_name(file_name) {
            return ArmTargetLookup::Unidentifiable;
        }
        let text = sm.text(fid);
        let Some(end) = directive_line_trimmed_end(text, start as usize) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let Some(raw) = text.get(start as usize..end) else {
            return ArmTargetLookup::Unidentifiable;
        };
        let trimmed = raw.trim_end();
        let Some(trimmed_end) =
            u32::try_from(trimmed.len()).ok().and_then(|len| start.checked_add(len))
        else {
            return ArmTargetLookup::Unidentifiable;
        };
        ArmTargetLookup::Target(WaivedArmTarget::SkippedInclude {
            file: file_name.to_owned(),
            chain_id: cid,
            arm_index: aidx,
            byte_range: (start, trimmed_end),
            include_text: trimmed.to_owned(),
        })
    }

    /// Returns `A6Deps` covering every non-live arm of closed chain `chain`
    /// (including an untaken implicit `#else` arm keyed at `#endif`), or
    /// `A6Deps::Conflict` if the chain was unterminated or any candidate
    /// waived arm was live in another inclusion instance of this command.
    fn non_live_arms_of_chain(&self, sm: &SourceManager, pp: &PpRecord, chain: CondIx) -> A6Deps {
        let Some(list) = self.chain_arms.get(&chain) else {
            return A6Deps::Unknown;
        };
        let Some(endif) = list.endif else {
            return A6Deps::Conflict;
        };
        let mut deps = A6Deps::None;
        let mut any_explicit_taken = false;
        for &arm in &list.explicit_arms {
            if pp.cond(arm).outcome() == CondOutcome::Taken {
                any_explicit_taken = true;
            } else {
                deps.insert_lookup(self.arm_target(sm, pp, chain, arm));
            }
        }
        if !list.has_else && any_explicit_taken {
            deps.insert_lookup(self.arm_target(sm, pp, chain, endif));
        }
        deps
    }

    /// Builds diagnostic [`PlacementHazardArm`] entries for every explicit arm
    /// (and implicit `#else` arm, when present) of conditional chain `chain`
    /// (WP-5294).
    fn chain_arm_diagnostics(
        &self,
        sm: &SourceManager,
        pp: &PpRecord,
        chain: CondIx,
    ) -> Vec<PlacementHazardArm> {
        let Some(&cid) = self.chain_id.get(&chain) else {
            return Vec::new();
        };
        let Some(list) = self.chain_arms.get(&chain) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(list.explicit_arms.len() + usize::from(!list.has_else));
        let mut any_explicit_taken = false;
        let arm_span_and_text = |arm: CondIx| -> (String, (u32, u32), String) {
            let crow = pp.cond(arm);
            if crow.hash.is_file()
                && crow.end.is_file()
                && let Some((fid, start)) = sm.offset_of(crow.hash)
                && let Some((efid, end)) = sm.offset_of(crow.end)
                && fid == efid
                && start <= end
            {
                let file_name = sm.file_name(fid).to_owned();
                let text = sm.text(fid);
                if let Some(slice) = text.get(start as usize..end as usize) {
                    let trimmed = slice.trim_end_matches(['\r', '\n']);
                    let trimmed_end = u32::try_from(trimmed.len())
                        .ok()
                        .and_then(|len| start.checked_add(len))
                        .unwrap_or(end);
                    let condition_text = if crow.kind() == CondKind::Endif {
                        "implicit #else".to_owned()
                    } else {
                        trimmed.to_owned()
                    };
                    return (file_name, (start, trimmed_end), condition_text);
                }
                let fallback = if crow.kind() == CondKind::Endif {
                    "implicit #else".to_owned()
                } else {
                    String::new()
                };
                return (file_name, (start, end), fallback);
            }
            let fallback = if crow.kind() == CondKind::Endif {
                "implicit #else".to_owned()
            } else {
                String::new()
            };
            ("<unknown>".to_owned(), (0, 0), fallback)
        };
        for &arm in &list.explicit_arms {
            let crow = pp.cond(arm);
            let aidx = self.arm_index.get(&arm).copied().unwrap_or(0);
            let liveness = match crow.outcome() {
                CondOutcome::Taken => {
                    any_explicit_taken = true;
                    ArmLiveness::Taken
                }
                CondOutcome::NotTaken | CondOutcome::NotEvaluated => ArmLiveness::NotTaken,
                CondOutcome::Dead => ArmLiveness::Skipped,
                CondOutcome::Closes => ArmLiveness::Unknown,
            };
            let (file, byte_range, condition_text) = arm_span_and_text(arm);
            out.push(PlacementHazardArm {
                file,
                chain_id: cid,
                arm_index: aidx,
                byte_range,
                condition_text,
                liveness,
            });
        }
        if !list.has_else
            && let Some(endif) = list.endif
        {
            let aidx = self
                .arm_index
                .get(&endif)
                .copied()
                .unwrap_or_else(|| u32::try_from(list.explicit_arms.len()).unwrap_or(0));
            let liveness = match pp.cond(endif).outcome() {
                CondOutcome::Dead => ArmLiveness::Skipped,
                CondOutcome::Closes => {
                    if any_explicit_taken {
                        ArmLiveness::NotTaken
                    } else {
                        ArmLiveness::Taken
                    }
                }
                _ => ArmLiveness::Unknown,
            };
            let (file, byte_range, condition_text) = arm_span_and_text(endif);
            out.push(PlacementHazardArm {
                file,
                chain_id: cid,
                arm_index: aidx,
                byte_range,
                condition_text,
                liveness,
            });
        }
        out
    }
}

/// Finds the byte end (before any terminating `\r`/`\n`) of a logical
/// preprocessing directive line starting at `start` in `text`, respecting `\`
/// line splices and `/* ... */` block comments.
fn directive_line_trimmed_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if start >= bytes.len() {
        return None;
    }
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' | b'\r' => break,
            b'\\' => {
                // Skip physical line splice `\<ws>*\r?\n`.
                let mut k = i + 1;
                while k < bytes.len() && matches!(bytes[k], b' ' | b'\t' | 0x0b | 0x0c) {
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b'\r' {
                    k += 1;
                    if k < bytes.len() && bytes[k] == b'\n' {
                        k += 1;
                    }
                    i = k;
                } else if k < bytes.len() && bytes[k] == b'\n' {
                    i = k + 1;
                } else {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                if i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i = bytes.len();
                    break;
                }
            }
            _ => i += 1,
        }
    }
    Some(i)
}

/// Complete set of canonical external-macro names whose head-neutrality must
/// be assumed under A5 to waive a symbol, mention, hazard, or skipped header
/// (WP-5278).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum A5Deps {
    #[default]
    None,
    /// The optional A6 exclusion is part of the proof that this name
    /// set is complete. Without A6 the same dependency is Unknown.
    Known(BTreeSet<String>, Option<Box<A6Deps>>),
    Unknown(ExternalMacroUnknown, Vec<String>),
}

impl A5Deps {
    fn single(name: &str) -> Self {
        let mut set = BTreeSet::new();
        set.insert(name.to_owned());
        Self::Known(set, None)
    }

    const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    const fn unknown_reason(&self) -> Option<ExternalMacroUnknown> {
        match self {
            Self::Unknown(reason, _) => Some(*reason),
            Self::None | Self::Known(..) => None,
        }
    }

    fn unknown_macro(&self) -> Option<&str> {
        match self {
            Self::Unknown(_, names) => names.first().map(String::as_str),
            Self::None | Self::Known(..) => None,
        }
    }

    fn merge(&mut self, other: &Self) {
        match (&mut *self, other) {
            (Self::Unknown(_, names), Self::Unknown(_, more)) => {
                // Preserve the first contributor for the legacy diagnostic.
                for name in more {
                    if !names.contains(name) {
                        names.push(name.clone());
                    }
                }
            }
            (_, Self::None) | (Self::Unknown(_, _), _) => {}
            (Self::None, Self::Known(b, None)) if b.is_empty() => {}
            (Self::None, _) => *self = other.clone(),
            (_, Self::Unknown(r, name)) => *self = Self::Unknown(*r, name.clone()),
            (Self::Known(a, arms), Self::Known(b, more)) => {
                a.extend(b.iter().cloned());
                if let Some(more) = more {
                    arms.get_or_insert_with(Box::default).merge(more);
                }
            }
        }
    }

    fn to_public(&self) -> AssumedExternalMacros {
        match self {
            Self::None => AssumedExternalMacros::None,
            Self::Known(set, _) if set.is_empty() => AssumedExternalMacros::None,
            Self::Known(set, _) => AssumedExternalMacros::Known(set.clone()),
            Self::Unknown(_, _) => AssumedExternalMacros::Unknown,
        }
    }
}

/// Returns true iff `policy` authorizes assuming every external macro in `deps`
/// head-neutral. Under [`A5ExternalMacroPolicy::Allowlist`], [`A5Deps::Unknown`]
/// ALWAYS returns `false` (fail-closed).
fn a5_policy_admits(options: &PlacementOptions, deps: &A5Deps) -> bool {
    match (&options.a5, deps) {
        (_, A5Deps::None) | (A5ExternalMacroPolicy::DiscoverAll, _) => true,
        (A5ExternalMacroPolicy::Off, _)
        | (A5ExternalMacroPolicy::Allowlist(_), A5Deps::Unknown(_, _)) => false,
        (A5ExternalMacroPolicy::Allowlist(allowed), A5Deps::Known(needed, arms)) => {
            (arms.is_none() || options.a6_observed_configurations)
                && needed.iter().all(|name| allowed.contains(name))
        }
    }
}

mod conditional_last_member;
mod paste_defs;

/// A witnessing conditional `(chain_opener, offending_arm)`.
type CondWitness = (CondIx, CondIx);

/// Maps an optional conditional witness to the appropriate refusal reason.
fn reason_for(witness: Option<CondWitness>) -> PlacementReason {
    witness.map_or(PlacementReason::UnknownText, |(chain, arm)| {
        PlacementReason::ConditionalArmChangesScope { chain, arm }
    })
}

/// Primary cause category of a configuration-scope hazard (for diagnostics and
/// measurement).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(dead_code)]
pub(crate) enum HazardCause {
    OpenByTest,
    OpenByCmdline,
    UserPaste,
    PlatformPaste,
    RuleB1,
    RuleB2,
    RuleB3,
    SkippedInclude,
    ConditionalEntry,
    SystemIncludesUserText,
    Other,
}

/// A configuration-scope hazard active for every query strictly after `at`
/// (unless cancelled after `cancelled_after`, or waived by opt-in A5 / A6).
#[derive(Clone, Debug)]
struct Hazard {
    at: Loc,
    witness: Option<CondWitness>,
    #[allow(dead_code)]
    cause: HazardCause,
    /// True iff an A6 waiver for this hazard was rejected solely because a
    /// candidate waived arm or `#include` site was live in another inclusion
    /// instance of this compile command (diagnostic classification, WP-5294).
    a6_live_conflict: bool,
    /// True ONLY for summarized child-header entries pushed from
    /// `summarize_uncancelled_hazards` at an entered `#include` site (distinct
    /// from parent-owned hazards at the same `#include` `hash`, such as an R3
    /// unstable macro-form `#include CFG_HDR` operand).
    from_child_summary: bool,
    /// When `Some(deps)`, this hazard arises solely from external-definition
    /// openness under A3' on head-neutral macros, so caller opt-in A5 waives it
    /// iff `a5_policy_admits(policy, deps)` and records `deps` in the answer's
    /// [`AssumedExternalMacros`] (WP-5274, WP-5278).
    waived_by_a5: Option<Box<A5Deps>>,
    /// When `Some(deps)`, this hazard arises solely from conditional arms NOT
    /// live in this compile command, so caller opt-in A6 waives it iff
    /// `options.a6_observed_configurations` and records `deps` in the answer's
    /// [`AssumedObservedArms`] (WP-5282).
    waived_by_a6: Option<Box<A6Deps>>,
    /// When `Some((a5, a6))`, this hazard requires BOTH opt-in A5 (admitting
    /// `a5`) AND opt-in A6 (waiving `a6`) to certify (WP-5282).
    waived_by_a5_and_a6: Option<Box<(A5Deps, A6Deps)>>,
    /// If `Some(until)`, active only for queries `at <= until` (cancelled for
    /// every query strictly after `until`, used for paired conditional chains,
    /// paired linkage macros, and equal-delta chains).
    cancelled_after: Option<Loc>,
    /// If `Some((until, deps))`, cancelled strictly after `until` ONLY when
    /// caller opt-in A5 admits `deps` (used when a paired linkage macro relies
    /// on externally open head-neutral helpers under A5).
    cancelled_after_a5: Option<(Loc, Box<A5Deps>)>,
}

impl Hazard {
    const fn new(at: Loc, witness: Option<CondWitness>, cause: HazardCause) -> Self {
        Self {
            at,
            witness,
            cause,
            a6_live_conflict: false,
            from_child_summary: false,
            waived_by_a5: None,
            waived_by_a6: None,
            waived_by_a5_and_a6: None,
            cancelled_after: None,
            cancelled_after_a5: None,
        }
    }

    fn a5_waivable(
        at: Loc,
        witness: Option<CondWitness>,
        cause: HazardCause,
        deps: A5Deps,
    ) -> Self {
        debug_assert!(!deps.is_none(), "A5-waivable hazard must carry non-empty A5Deps or Unknown");
        let deps = if deps.is_none() {
            A5Deps::Unknown(ExternalMacroUnknown::IncompleteOrOpaque, Vec::new())
        } else {
            deps
        };
        Self {
            at,
            witness,
            cause,
            a6_live_conflict: false,
            from_child_summary: false,
            waived_by_a5: Some(Box::new(deps)),
            waived_by_a6: None,
            waived_by_a5_and_a6: None,
            cancelled_after: None,
            cancelled_after_a5: None,
        }
    }

    fn a6_waivable(
        at: Loc,
        witness: Option<CondWitness>,
        cause: HazardCause,
        deps: A6Deps,
    ) -> Self {
        let a6_live_conflict = deps.has_conflict();
        let waived_by_a6 = if a6_live_conflict {
            None
        } else {
            debug_assert!(
                !deps.is_none(),
                "A6-waivable hazard must carry non-empty A6Deps or Unknown"
            );
            Some(Box::new(if deps.is_none() { A6Deps::Unknown } else { deps }))
        };
        Self {
            at,
            witness,
            cause,
            a6_live_conflict,
            from_child_summary: false,
            waived_by_a5: None,
            waived_by_a6,
            waived_by_a5_and_a6: None,
            cancelled_after: None,
            cancelled_after_a5: None,
        }
    }

    fn a5_and_a6_waivable(
        at: Loc,
        witness: Option<CondWitness>,
        cause: HazardCause,
        a5: A5Deps,
        a6: A6Deps,
    ) -> Self {
        let a6_live_conflict = a6.has_conflict();
        let waived_by_a5_and_a6 = if a6_live_conflict {
            None
        } else {
            let a5 = if a5.is_none() {
                A5Deps::Unknown(ExternalMacroUnknown::IncompleteOrOpaque, Vec::new())
            } else {
                a5
            };
            let a6 = if a6.is_none() { A6Deps::Unknown } else { a6 };
            Some(Box::new((a5, a6)))
        };
        Self {
            at,
            witness,
            cause,
            a6_live_conflict,
            from_child_summary: false,
            waived_by_a5: None,
            waived_by_a6: None,
            waived_by_a5_and_a6,
            cancelled_after: None,
            cancelled_after_a5: None,
        }
    }

    fn with_a6(mut self, deps: Option<A6Deps>) -> Self {
        if let Some(d) = deps {
            if d.has_conflict() {
                self.a6_live_conflict = true;
            } else {
                self.waived_by_a6 = Some(Box::new(if d.is_none() { A6Deps::Unknown } else { d }));
            }
        }
        self
    }

    fn with_a5_and_a6(mut self, pair: Option<(A5Deps, A6Deps)>) -> Self {
        if let Some((a5, a6)) = pair {
            if a6.has_conflict() {
                self.a6_live_conflict = true;
            } else {
                let a5 = if a5.is_none() {
                    A5Deps::Unknown(ExternalMacroUnknown::IncompleteOrOpaque, Vec::new())
                } else {
                    a5
                };
                let a6 = if a6.is_none() { A6Deps::Unknown } else { a6 };
                self.waived_by_a5_and_a6 = Some(Box::new((a5, a6)));
            }
        }
        self
    }

    const fn with_a6_live_conflict(mut self, conflict: bool) -> Self {
        self.a6_live_conflict |= conflict;
        self
    }
}

/// A macro mention recorded in an instance's running text (for R4 / H3).
#[derive(Clone, Debug)]
struct MentionRecord {
    lo: Loc,
    hi: Loc,
    unstable: bool,
    witness: Option<CondWitness>,
    /// True iff this mention is a matched closer of a paired linkage/scope
    /// macro at a declaration boundary (admitted by H3 with `R1_PAIRED_CHAINS`).
    matched_paired_closer: bool,
    /// When `Some(deps)`, this mention is a matched closer of a paired
    /// linkage/scope macro that relies on A5 for `deps` (admitted by H3 iff
    /// `a5_policy_admits(policy, deps)`).
    matched_paired_closer_a5: Option<Box<A5Deps>>,
    /// True iff this mention is a locally-Fixed, non-hot, Rule-B-clean user
    /// macro invocation whose expansion is guaranteed to end at a declaration
    /// boundary (`;` or `}`) in every configuration `C'` (WP-5275).
    guaranteed_boundary: bool,
    /// When `Some(deps)`, this mention is Fixed in live text once the non-live
    /// conditional arms / skipped includes in `deps` are waived under A6
    /// (admitted by H3 iff `options.a6_observed_configurations`, WP-5282).
    a6_deps: Option<Box<A6Deps>>,
    /// When `Some((name, a5_deps))`, this bare mention passed the whole-unit
    /// `NameTable` candidate filter and has a skipped `#define` in an entered
    /// file. R4 H3 lazily evaluates `NeutralityIndex` + `numeric_fallback::prove_definitions`
    /// on first gap hit when `m.lo >= g_lo`, A6 is enabled, and `options.a5`
    /// admits `A5Deps::Known` `a5_deps` (WP-5304).
    numeric_fallback_waiver: Option<Box<(String, A5Deps)>>,
}

/// A directive location recorded in an instance (for R4 / H1).
#[derive(Clone, Copy, Debug)]
struct DirLoc {
    hash: Loc,
    witness: Option<CondWitness>,
}

/// A conditional directive row matched to `PpRecord::conds()` (for R4 / H2).
#[derive(Clone, Copy, Debug)]
struct CondRowRecord {
    hash: Loc,
    cond_ix: CondIx,
}

/// A closed conditional chain span `(opener_hash, endif_hash)` in an instance.
#[derive(Clone, Copy, Debug)]
struct ClosedChain {
    opener_hash: Loc,
    endif_hash: Loc,
}

/// An entered non-TU-system `#include` in an instance (for R3 / H4).
#[derive(Clone, Copy, Debug)]
struct EnteredChild {
    hash: Loc,
    child_base: Loc,
}

/// Effect of a fixed user macro on the declaration-boundary state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BoundaryEffect {
    /// Expands to nothing (or only allowlisted diagnostic `_Pragma`s):
    /// preserves the preceding boundary state and is transparent inside outer
    /// macro heads.
    Transparent,
    /// Unmatched closing brace(s) only (e.g. Fixed object-like `#define END }`):
    /// never creates a declaration boundary on its own, preserves caller
    /// `at_boundary`, and taints any outer macro head.
    PreservesBoundary,
    /// Ends at a complete declaration boundary (`;` or complete block `}`).
    EndsAtBoundary,
    /// Any other expansion (clears the declaration-boundary state).
    #[default]
    NonBoundary,
}

/// Canonical token for `#define` equality comparison in user text.
#[derive(Clone, PartialEq, Eq)]
enum CanonTok {
    Ident(Symbol),
    Punct(Punct),
    PpNumber(String),
    Other(String),
}

/// Canonical representation of one user `#define` directive.
#[derive(Clone, PartialEq, Eq)]
struct CanonDef {
    func_like: bool,
    variadic: bool,
    params: Vec<Symbol>,
    tokens: Vec<CanonTok>,
}

/// Shapes that may close an otherwise opaque A5 alias after the whole unit
/// has been read. A forwarding alias can coexist with ordinary definitions.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum A5CallAlias {
    #[default]
    Unseen,
    Terminal,
    Forward(Symbol),
    Ordinary,
    Unclosed,
}

impl A5CallAlias {
    fn record(&mut self, next: Self) {
        *self = match (*self, next) {
            (Self::Unseen, next) => next,
            (old, next) if old == next => old,
            (forward @ Self::Forward(_), Self::Ordinary)
            | (Self::Ordinary, forward @ Self::Forward(_)) => forward,
            _ => Self::Unclosed,
        };
    }
}

/// Classification of one top-level comma piece passed to a callee inside a
/// `#define` body, used to propagate LHS-of-`##` parameter positions (Rule P).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PasteArgKind {
    /// Single enclosing parameter index `p` (or `+/-` prefix or `p ## ident/num`),
    /// forwarding `p` if this argument reaches an LHS-of-`##` position.
    Param(u8),
    /// Non-empty sequence of `pp-number` / `+` / `-` whose last token is a
    /// `pp-number`: pasting onto its right always yields a `pp-number` (or is
    /// ill-formed under A1).
    EndsPpNumber,
    /// Non-empty sequence of identifiers / literals / `+` / `-` that is safe
    /// ONLY at an RHS-only position of a platform `paste*` callee (such as
    /// `__int_c(v, __int64_c_suffix)`).
    RhsSafeIdent,
    /// Empty piece or tokens outside paste-safe forms (always unclosable for a
    /// `paste*` callee).
    Other,
}

/// One Rule-P reference inside a `#define` body (user or platform).
#[derive(Clone, Debug, PartialEq, Eq)]
enum PasteRef {
    /// No `(` directly follows `target` (unclosed iff `paste*(q)` and `any_func_like(q)`).
    Bare { target: Symbol },
    /// One or more `(...)` groups directly follow `target`.
    Call { target: Symbol, args: Vec<PasteArgKind>, extra_groups: bool },
}

/// Single bracket-language frame used by Rule B (definitions and mentions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BracketFrame {
    /// `{` ... `}`.
    Brace,
    /// `(` ... `)`. In a `#define` body every paren group has `counted = true`;
    /// at a mention, plain-call groups (`f({1, 2})`) have `counted = false` and
    /// shield their content from B2 and B3 (not from B1).
    Paren { counted: bool },
    /// `__VA_OPT__(` ... `)`: does not count as a bracket for exposed/bare,
    /// only tracks matching `)` so nested brackets inside `__VA_OPT__(...)`
    /// cannot cross it.
    VaOpt,
}

fn is_exposed(stack: &[BracketFrame]) -> bool {
    !stack.iter().any(|f| matches!(f, BracketFrame::Paren { .. }))
}

fn is_bare(stack: &[BracketFrame]) -> bool {
    matches!(
        stack.iter().rev().find(|f| !matches!(f, BracketFrame::VaOpt)),
        Some(BracketFrame::Brace)
    )
}

fn in_counted_group(stack: &[BracketFrame]) -> bool {
    stack.iter().rev().find_map(|f| match *f {
        BracketFrame::Paren { counted } => Some(counted),
        _ => None,
    }) == Some(true)
}

/// Enclosing conditional `(chain, arm)` nesting path within one file instance.
type CondArmPath = Vec<(CondIx, CondIx)>;

/// Location and enclosing conditional path of a read `#define` directive.
type DefineSiteInfo = (Loc, Loc, CondArmPath);

/// Borrowed per-configuration arm key: `(instance_base, cond_arm_path)`.
type ArmKey<'a> = (Loc, &'a [(CondIx, CondIx)]);

/// One read `#define` site of a pure split opener or closer macro, keyed by
/// `(instance_base, cond_arm_path)` to enforce a 1-to-1 per-configuration arm
/// bijection with equal brace counts.
#[derive(Clone)]
struct SplitMacroDefSite {
    instance_base: Loc,
    def_hash: Loc,
    def_phys: Option<(FileId, u32)>,
    had_skipped_rescan: bool,
    cond_arm_path: CondArmPath,
    brace_count: usize,
}

/// Definition site of a Rule 3 paired linkage/scope opener or closer macro
/// arm, recording any nested object-like helper macro references (WP-5275).
#[derive(Clone)]
struct PairedMacroDefSite {
    instance_base: Loc,
    def_hash: Loc,
    def_phys: Option<(FileId, u32)>,
    cond_arm_path: CondArmPath,
    brace_count: usize,
    helpers: Vec<Symbol>,
    trailing_helpers: Vec<Symbol>,
}

/// Provenance of a user `#define` or `#undef` for A6 non-live arm tracking
/// (WP-5282).
#[derive(Clone, Debug)]
enum MacroA6Provenance<'a> {
    /// Live text outside non-guard conditionals (or inside a live non-guard
    /// conditional chain(s) listed in `live_chains`, whose non-live sibling
    /// arms must be waived to keep this macro Fixed in this command).
    Live { live_chains: &'a [CondIx] },
    /// Inside a non-live conditional arm `(chain, arm)` (outermost non-live
    /// arm in the instance).
    NonLiveArm(CondIx, CondIx),
    /// Inside a skipped `#include` directive at `inc_hash` enclosed by
    /// non-live arm `(chain, arm)`.
    SkippedInclude { chain: CondIx, arm: CondIx, inc_hash: Loc },
    /// Unmapped provenance (command line `-D`/`-U`, prefix file, or unmapped
    /// skipped include).
    Unmapped { is_live: bool },
}

impl MacroA6Provenance<'_> {
    fn is_live(&self) -> bool {
        matches!(self, Self::Live { .. } | Self::Unmapped { is_live: true })
    }
}

/// Classification of a user macro's read definitions as either pure
/// feature-test wrappers of matching arity or constant `0` of matching arity
/// (used under A6 for conditional `#ifndef`-guarded feature-test wrappers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FtOrZeroState {
    #[default]
    Unseen,
    Valid {
        arity: usize,
        saw_ft: bool,
    },
    Invalid,
}

impl FtOrZeroState {
    fn observe(&mut self, interner: &Interner, canon: &CanonDef) {
        if *self == Self::Invalid {
            return;
        }
        let next = if let Some(a) = pure_feature_test_wrapper_arity(interner, canon) {
            Some((a, true))
        } else {
            zero_wrapper_arity(canon).map(|a| (a, false))
        };
        let Some((a, is_ft)) = next else {
            *self = Self::Invalid;
            return;
        };
        *self = match *self {
            Self::Unseen => Self::Valid { arity: a, saw_ft: is_ft },
            Self::Valid { arity, saw_ft } if arity == a => {
                Self::Valid { arity, saw_ft: saw_ft || is_ft }
            }
            _ => Self::Invalid,
        };
    }
}

/// Whole-unit properties of a macro name `n` across all read files.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct NameEntry {
    /// Defined in user text (main file, user `#include`, prefix/`-include`/`-imacros`, `-D`).
    user_def: bool,
    /// Defined in live user text (all enclosing conditional arms `Taken`).
    live_user_def: bool,
    /// Exact sites to which an observed-table proof owes its answer.
    reduced: Vec<observed::Directive>,
    /// Include stack and hash of each live definition, to enforce order.
    executed: Vec<(Loc, Loc)>,
    /// First canonical user `#define` observed in live text (for A6 live-only
    /// stability tracking, WP-5282).
    live_first_canon: Option<CanonDef>,
    /// True iff this macro has LIVE-text instability that A6 cannot waive
    /// (differing live `#define`s, live `#undef`, live prefix `#define`, etc.).
    live_unstable_evidence: bool,
    /// True iff any live `#define` of this macro breaks Rule B1/B2.
    live_breaks_b: bool,
    /// True iff any live `#define` of this macro has unbalanced parens.
    live_paren_unbalanced: bool,
    /// True iff any live `#define` of this macro uses `##`.
    live_has_paste: bool,
    /// Non-parameter identifiers appearing in any LIVE user `#define` body
    /// (used to close `unstable_a6` and `a6_deps` without false taint from
    /// non-live arms, WP-5282).
    live_body_refs: Vec<Symbol>,
    /// Conditional arms whose non-execution is relied upon to treat this macro
    /// as Fixed under A6: `(chain, Some(non_live_arm))` for a non-live op, or
    /// `(chain, None)` for a live op inside `chain` (waiving all non-live arms
    /// of `chain`).
    a6_macro_arms: Vec<(CondIx, Option<CondIx>)>,
    /// Skipped `#include` sites `(chain, arm, inc_hash)` whose headers defined
    /// or `#undef`'d this macro in a non-live arm (WP-5282).
    a6_macro_skipped_incs: Vec<(CondIx, CondIx, Loc)>,
    /// True iff a non-live op on this macro lacked mappable arm provenance.
    a6_macro_arm_unknown: bool,
    /// Finalized: true iff this macro remains unstable even when A6 waives all
    /// non-live conditional arms (WP-5282).
    unstable_a6: bool,
    /// Finalized: complete `A6Deps` required to treat this macro as Fixed under
    /// A6 (meaningful when `unstable && !unstable_a6`, WP-5282).
    a6_deps: A6Deps,
    /// Defined in platform text (TU-scope system headers or `<built-in>` predefines).
    platform_def: bool,
    /// Named by this run's command-line `-D` or `-U`.
    cmdline: bool,
    /// Tested by `#ifdef`/`#ifndef`/`#elifdef`/`#elifndef`/`defined` in a
    /// non-guard conditional of user text (set **E**).
    tested: bool,
    tested_witness: Option<CondWitness>,
    /// Any read definition is function-like.
    any_func_like: bool,
    /// Any read definition is object-like.
    any_obj_like: bool,
    first_canon: Option<CanonDef>,
    /// One narrow declaration-shaped definition per site, or unavailable
    /// if any user definition does not have that shape and conditional path.
    conditional_member_defs: Option<Vec<conditional_last_member::Definition>>,
    /// Read definition violated B1 (bracket nesting) or B2 (bare `,`/variadic
    /// in counted group), or B3 (populated in `finalize` from `paren_refs`).
    breaks_b1: bool,
    breaks_b2: bool,
    breaks_b3: bool,
    /// Read definition had unbalanced `(`/`)` ignoring braces (makes the name
    /// `Unstable` so its mention cannot bypass L1).
    paren_unbalanced: bool,
    /// Read definition had unbalanced `[`/`]` (fails Rule 1 head-neutrality).
    bracket_unbalanced: bool,
    /// Any read user `#define` body contained a scope/linkage/module keyword
    /// (`namespace`, `extern`, `inline`, `using`, `export`, `module`, `import`).
    has_scope_keyword: bool,
    /// Any read user `#define` body contained a type/template head keyword
    /// (`class`, `struct`, `union`, `enum`, `template`), closed over `body_refs`
    /// (for equal-delta chain soundness guards, WP-5275).
    has_type_head_keyword: bool,
    /// Any read user `#define` body contained a `_Pragma` that was not a known
    /// scope-free diagnostic pragma (fails Rule 1 head-neutrality).
    has_non_inert_pragma: bool,
    /// True iff every read user `#define` of this macro is object-like and
    /// produces zero C++ tokens (empty, allowlisted diagnostic `_Pragma(...)`,
    /// or recursive zero-C++-token helper macros), tracked for Rule 3 paired
    /// macro boundary preservation (WP-5275).
    all_defs_zero_cpp_tokens: bool,
    zero_cpp_token_refs: Vec<Symbol>,
    /// True iff any read user `#define` failed the zero-C++-token check.
    non_zero_cpp_token_def: bool,
    /// Base comma-capability (`cc(n)`): `,` or variadic parameter at an exposed
    /// position in any read definition; closed to `cc*` in `finalize`.
    cc: bool,
    /// Base `##` presence in any read definition; closed to `paste*` in `finalize`.
    has_paste: bool,
    paste_star: bool,
    /// Body closure proved. Direct invocations still require a site proof.
    a7_closed: bool,
    /// Bitmask of parameter indices (`0..64`) that can reach the LHS operand
    /// of a `##` chain directly or through calls to `paste*` callees.
    paste_lhs_params: u64,
    /// Conservative overflow flag when any parameter index `>= 64` or variadic
    /// parameter can reach the LHS operand of a `##` chain.
    paste_lhs_all: bool,
    /// Any `##` chain in this name's closure has an operand to the right of a
    /// non-parameter identifier (or non-pp-number), or passes a non-parameter
    /// identifier to an LHS-of-`##` parameter position, or has an unclosable
    /// paste reference; such a reference is never closed (Rule P).
    unclosable_paste: bool,
    /// Non-parameter identifiers appearing anywhere in any read definition body.
    body_refs: Vec<Symbol>,
    /// Non-parameter identifiers appearing inside a paren group in any read
    /// definition body (checked against `cc*` for B3 in `finalize`).
    paren_refs: Vec<Symbol>,
    /// Non-literal references inside definitions (checked against `paste*` for
    /// Rule P in `finalize`, for both user and platform bodies).
    paste_refs: Vec<PasteRef>,
    /// Macro names targeted by `push_macro`/`pop_macro` string literals in this
    /// macro's replacement list (for attaching conditional witnesses).
    pragma_targets: Vec<Symbol>,
    /// Accumulated non-platform instability evidence (differing defs,
    /// conditional def/include, `#undef`, push/pop, prefix).
    unstable_evidence: bool,
    /// Finalized `hot*`, `hot_a5*`, and `unstable*` properties (computed in `finalize`).
    hot: bool,
    /// `hot*` when caller opt-in A5 (`A5-external-defs-neutral`) is active:
    /// `is_open()` alone does not set `hot_a5`, but any non-head-neutral read
    /// definition, Rule B violation, paste hazard, or `push_macro`/`pop_macro`
    /// taint still sets `hot_a5`.
    hot_a5: bool,
    /// True iff any read user `#define` of this macro is a macro alias
    /// (`#define A B` or `#define A(x) B(x)`, optionally parenthesized) whose
    /// expansion target cannot be closed locally for A5 name tracking (WP-5278).
    has_alias_def: bool,
    non_annotation_def: bool,
    annotation_deps: Option<Box<A5Deps>>,
    /// WP-5312 proved every definition and use of this function-like
    /// annotation. A shape match or general A5 neutrality is insufficient.
    proved_deprecation: bool,
    // Even a skipped attribute beside a live empty replacement needs
    // the WP-5312 operand and declaration-position proof.
    deprecation_candidate: bool,
    a5_call_alias: A5CallAlias,
    /// Some read replacement is outside the closed specifier grammar (WP-5303).
    non_specifier_def: bool,
    /// Complete set of canonical external-macro names assumed head-neutral
    /// under A5 for this symbol's transitive closure (computed in `finalize`,
    /// WP-5278). Non-`None` whenever `hot && !hot_a5`.
    a5_deps: A5Deps,
    hot_cause: Option<HazardCause>,
    /// Local instability of this name itself (before closing over `body_refs`).
    unstable_local: bool,
    unstable: bool,
    unstable_witness: Option<CondWitness>,
    /// True iff this name or any identifier in its transitive `body_refs`
    /// closure was exempted from `tested` by Rule 2 (`A3_FEATURE_TEST_OPERAND`).
    uses_ft_exempted: bool,
    /// Guard-arm A6 deps required when this name or a transitive `body_refs`
    /// identifier was exempted from `E` by an observed conditional
    /// `#ifndef`-guarded feature-test/0 wrapper (WP-5380).
    observed_ft_a6: A6Deps,
    /// Tracks whether every read user definition of this macro is a matching
    /// pure feature-test wrapper or constant `0` (WP-5380).
    ft_or_zero_state: FtOrZeroState,
    /// Exact `(delta, min_prefix)` for fixed, non-paste, object-like user macros.
    fixed_braces: Option<(i32, i32)>,
    /// Declaration-boundary effect for fixed, non-paste user macros.
    boundary_effect: BoundaryEffect,
    /// Guaranteed declaration-boundary effect for locally-Fixed, non-hot,
    /// non-paste, Rule-B-clean user macros (even when a body identifier is a
    /// non-hot transparent platform or head-neutral macro, WP-5275).
    guaranteed_boundary_effect: BoundaryEffect,
    /// Eligible for Rule P static paste evaluation: unique non-variadic user
    /// `#define` with `##`, otherwise Fixed (ignoring `has_paste`), Rule-B-clean,
    /// and all body identifiers Fixed, non-hot, non-paste, and non-open.
    static_paste_eligible: bool,
    /// Any read user `#define` of this name occurred in a prefix / PCH file.
    defined_in_prefix: bool,
    /// Any `#undef` of this name occurred in user text (live or skipped).
    has_undef: bool,
    /// Any read user `#define` of this name was neither empty nor a pure
    /// object-like namespace-opener sequence `[inline] namespace ... {`.
    non_pure_ns_opener_def: bool,
    /// Any read user `#define` of this name was neither empty nor a pure
    /// object-like linkage/namespace/brace opener (with optional allowlisted
    /// diagnostic `_Pragma` and object-like helper macros) for Rule 3 paired macros.
    non_pure_paired_opener_def: bool,
    /// Any read user `#define` of this name was neither empty nor pure `}+`.
    non_pure_rbrace_def: bool,
    /// Any read user `#define` of this name was neither empty nor a pure
    /// object-like `}+` closer (with optional allowlisted diagnostic `_Pragma`
    /// and object-like helper macros) for Rule 3 paired macros.
    non_pure_paired_closer_def: bool,
    /// All read user `#define` sites of this name while every definition stays
    /// a pure `[inline] namespace ... {` opener (or empty).
    pure_opener_defs: Vec<SplitMacroDefSite>,
    /// All read user `#define` sites of this name while every definition stays
    /// a pure linkage/namespace/brace opener (with optional helpers) for Rule 3.
    pure_paired_opener_defs: Vec<PairedMacroDefSite>,
    /// All read user `#define` sites of this name while every definition stays
    /// pure `}+` closing braces (or empty).
    pure_closer_defs: Vec<SplitMacroDefSite>,
    /// All read user `#define` sites of this name while every definition stays
    /// a pure `}+` closer (with optional helpers) for Rule 3.
    pure_paired_closer_defs: Vec<PairedMacroDefSite>,
    /// Single physical `(FileId, byte_offset)` where this user macro was
    /// `#define`d, if every read `#define` of it occurred at the exact same
    /// site (strict A4 include-guard check).
    single_def_site: Option<(FileId, u32)>,
    /// True if this macro was `#define`d at more than one physical site (or
    /// via `-D`, skipped `#include`, etc.), violating strict A4 ("defined only
    /// by its own `#define`").
    multiple_def_sites: bool,
    /// True if two read user `#define`s of this name (including `-D`) had
    /// differing canonical definitions (`[cpp.replace]/2-3`).
    has_differing_defs: bool,
    /// True if this name saw a non-bracket macro event outside live user
    /// instances (skipped `#include`, `<built-in>` `#undef`, prefix `#define`,
    /// or malformed `#define`).
    disqualified_for_local_bracket: bool,
    /// Structural eligibility for local define/`#undef` bracket closure
    /// (WP-5314): one or more disjoint live `#define`/`#undef` brackets of `n`
    /// (each at the same conditional nesting in one non-prefix live user
    /// instance, with no intervening `#include`, conditional, non-inert
    /// directive, non-inert `_Pragma`, or lex error), with no other
    /// definition/undef/test/pragma-stack/body/conditional/`#include`-operand
    /// occurrence anywhere in the TU (and when named on `-D`/`-U`, a single
    /// canonically identical bracket with zero mentions outside it).
    local_bracket_candidate: bool,
    /// Disjoint live `(instance_base, define_hash, undef_hash)` ranges of `n`'s
    /// closed local brackets (populated when `local_bracket_candidate` holds).
    local_bracket_ranges: Vec<(Loc, Loc, Loc)>,
    /// Closed-bracket referrers (`#define` bodies mentioning `n`, WP-5334):
    /// every referrer must itself close as a local bracket whose intervals are
    /// strictly nested inside `n`'s own brackets.
    local_bracket_referrers: Vec<Symbol>,
    /// Finalized local define/`#undef` bracket closure: `local_bracket_candidate`
    /// plus Rule-B, paren/bracket balance, inert-pragma cleanliness, and
    /// consistent object-/function-like kind.
    local_bracket_closed: bool,
}

impl NameEntry {
    fn has_def(&self) -> bool {
        self.user_def || self.platform_def
    }

    fn stable_numeric_wrapper(&self) -> bool {
        !self.unstable && !self.hot && !self.paste_star
    }

    fn is_platform(&self) -> bool {
        self.platform_def && !self.user_def && !self.cmdline && !self.tested
    }

    fn is_open(&self) -> bool {
        self.cmdline || self.tested
    }

    fn is_effective_open(&self) -> bool {
        self.is_open() && !self.local_bracket_closed
    }

    /// True iff `self` is provably undefined as a macro at `(inst_base, at)` in
    /// every configuration `C'` because all of its definitions in the TU are
    /// closed local `#define`/`#undef` brackets, it is not open on `-D`/`-U`,
    /// there is no unread skipped `#include`, and `(inst_base, at)` lies
    /// strictly outside every bracket range (WP-5314).
    fn is_provably_undef_at(
        &self,
        inst_base: Option<Loc>,
        at: Loc,
        any_unread_skipped_include: bool,
    ) -> bool {
        if !self.local_bracket_closed || self.cmdline || any_unread_skipped_include {
            return false;
        }
        !inst_base.is_some_and(|base| {
            self.local_bracket_ranges
                .iter()
                .any(|&(b, def_hash, undef_hash)| b == base && def_hash < at && at < undef_hash)
        })
    }

    fn breaks_b(&self) -> bool {
        self.breaks_b1 || self.breaks_b2 || self.breaks_b3
    }

    /// True iff any read definition of this macro locally violates Rule 1
    /// head-neutrality (Rule B, unbalanced parens/brackets, scope/linkage/module
    /// keyword, non-inert `_Pragma`, mixed object/function-like defs, or paste).
    fn fails_head_neutral_local(&self) -> bool {
        self.breaks_b()
            || self.paren_unbalanced
            || self.bracket_unbalanced
            || self.has_scope_keyword
            || self.has_non_inert_pragma
            || (self.any_obj_like && self.any_func_like)
            || (!self.a7_closed && (self.has_paste || self.unclosable_paste))
    }
}

/// A1 refusal for macro-produced `defined` or an opaque conditional paste.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DefinedInMacro {
    #[default]
    Absent,
    Present(Option<CondWitness>),
}

/// Whole-unit macro name table built from all read files (live and skipped).
struct NameTable {
    /// After closure, only for direct uses in running text.
    numeric_mentions: FxHashMap<Symbol, (A6Deps, PlacementAssumptions)>,
    /// A6 receipts for shipped resource `<stdint.h>` freestanding `#else`
    /// definitions excluded during conditional reachability (WP-5393).
    hosted_stdint_a6_deps: A6Deps,
    macro_sites: provenance::Sites,
    /// Second view of the same names, created only for A6 queries.
    observed: Option<Box<NameTable>>,
    a7: Option<Box<a7::Proofs>>,
    /// Replacement tokens for the opt-in A7 site and body proofs.
    paste_defs: paste_defs::Inputs,
    reach: cond_reach::Inputs,
    /// One independent vocabulary per test site that reaches a paste.
    /// Keep these even for products not interned until running text is checked.
    paste_sites: pieces::TestSites,
    entries: FxHashMap<Symbol, NameEntry>,
    all_unstable: bool,
    all_unstable_witness: Option<CondWitness>,
    /// A1 failures refuse every query with this witness (or `UnknownText`).
    defined_in_macro: DefinedInMacro,
    /// Names that have at least one non-empty or function-like `#define`
    /// (cannot be confirmed include guards).
    has_non_empty_def: FxHashSet<Symbol>,
    /// Names appearing in any `#define` replacement body or in running text of
    /// any user instance (cannot be confirmed include guards).
    used_in_body_or_running: FxHashSet<Symbol>,
    /// Names explicitly targeted by `#pragma push_macro` / `pop_macro` or a
    /// `_Pragma` string naming `push_macro` / `pop_macro`.
    pragma_pushed_or_popped: FxHashSet<Symbol>,
    /// Identifiers exempted from A3' definedness tests because they appeared
    /// inside a feature-test operator or certified wrapper operand (WP-5274).
    feature_test_exempted: FxHashSet<Symbol>,
    /// Per-operand A6 guard-arm receipts for identifiers exempted by an
    /// observed conditional `#ifndef`-guarded feature-test/0 wrapper (WP-5380).
    observed_ft_arms: FxHashMap<Symbol, A6Deps>,
    /// Conditional chains testing compiler support for attributes or features.
    specifier_chains: FxHashSet<CondIx>,
    /// A platform definition of `__attribute__` may do more than erase its argument.
    opaque_platform_attribute: bool,
}

mod cond_reach;
#[allow(dead_code, reason = "Shared API consumed by the subsequent placement passes")]
mod macro_closure;
mod macro_record;

impl NameTable {
    fn new() -> Self {
        Self {
            numeric_mentions: FxHashMap::default(),
            hosted_stdint_a6_deps: A6Deps::None,
            macro_sites: provenance::Sites::default(),
            observed: None,
            a7: None,
            paste_defs: paste_defs::Inputs::default(),
            reach: cond_reach::Inputs::default(),
            paste_sites: pieces::TestSites::default(),
            entries: FxHashMap::default(),
            all_unstable: false,
            all_unstable_witness: None,
            defined_in_macro: DefinedInMacro::Absent,
            has_non_empty_def: FxHashSet::default(),
            used_in_body_or_running: FxHashSet::default(),
            pragma_pushed_or_popped: FxHashSet::default(),
            feature_test_exempted: FxHashSet::default(),
            observed_ft_arms: FxHashMap::default(),
            specifier_chains: FxHashSet::default(),
            opaque_platform_attribute: false,
        }
    }

    fn possibly_derived(&self, spelling: &str) -> bool {
        self.paste_sites.can_form(spelling)
    }

    fn mark_all_unstable(&mut self, witness: Option<CondWitness>) {
        self.all_unstable = true;
        if self.all_unstable_witness.is_none() {
            self.all_unstable_witness = witness;
        }
    }

    fn mark_unstable(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.unstable_evidence = true;
        if e.unstable_witness.is_none() {
            e.unstable_witness = witness;
        }
    }

    fn mark_pragma_macro(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        self.mark_unstable(sym, witness);
        self.pragma_pushed_or_popped.insert(sym);
    }

    fn record_a6_macro_prov(e: &mut NameEntry, prov: &MacroA6Provenance<'_>) {
        match prov {
            MacroA6Provenance::Live { live_chains } => {
                for &chain in *live_chains {
                    if !e.a6_macro_arms.contains(&(chain, None)) {
                        e.a6_macro_arms.push((chain, None));
                    }
                }
            }
            &MacroA6Provenance::NonLiveArm(chain, arm) => {
                if !e.a6_macro_arms.contains(&(chain, Some(arm))) {
                    e.a6_macro_arms.push((chain, Some(arm)));
                }
            }
            &MacroA6Provenance::SkippedInclude { chain, arm, inc_hash } => {
                if !e.a6_macro_arms.contains(&(chain, Some(arm))) {
                    e.a6_macro_arms.push((chain, Some(arm)));
                }
                if !e.a6_macro_skipped_incs.contains(&(chain, arm, inc_hash)) {
                    e.a6_macro_skipped_incs.push((chain, arm, inc_hash));
                }
            }
            MacroA6Provenance::Unmapped { is_live: false } => {
                e.a6_macro_arm_unknown = true;
            }
            MacroA6Provenance::Unmapped { is_live: true } => {}
        }
    }

    fn record_skipped_include_macro_a6(
        &mut self,
        sym: Symbol,
        outer_non_live: Option<CondWitness>,
        inc_hash: Loc,
    ) {
        let e = self.entries.entry(sym).or_default();
        if let Some((chain, arm)) = outer_non_live {
            Self::record_a6_macro_prov(
                e,
                &MacroA6Provenance::SkippedInclude { chain, arm, inc_hash },
            );
        } else {
            e.a6_macro_arm_unknown = true;
        }
    }

    fn mark_user_undef(
        &mut self,
        sym: Symbol,
        witness: Option<CondWitness>,
        a6_prov: &MacroA6Provenance<'_>,
    ) {
        if let Some(live) = &mut self.observed
            && a6_prov.is_live()
        {
            live.mark_user_undef(sym, witness, a6_prov);
        }
        let e = self.entries.entry(sym).or_default();
        e.has_undef = true;
        e.unstable_evidence = true;
        if e.unstable_witness.is_none() {
            e.unstable_witness = witness;
        }
        if matches!(
            a6_prov,
            MacroA6Provenance::SkippedInclude { .. } | MacroA6Provenance::Unmapped { .. }
        ) {
            e.disqualified_for_local_bracket = true;
        }
        if a6_prov.is_live() {
            e.live_unstable_evidence = true;
        }
        Self::record_a6_macro_prov(e, a6_prov);
    }

    fn mark_cmdline_undef(&mut self, sym: Symbol) {
        let e = self.entries.entry(sym).or_default();
        e.cmdline = true;
        e.unstable_evidence = true;
    }

    fn mark_tested(&mut self, sym: Symbol, witness: CondWitness) {
        self.mark_tested_opt(sym, Some(witness));
    }

    fn mark_tested_opt(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.tested = true;
        if e.tested_witness.is_none() {
            e.tested_witness = witness;
        }
    }

    fn note_defined_in_body(&mut self, witness: Option<CondWitness>) {
        match &mut self.defined_in_macro {
            DefinedInMacro::Absent => self.defined_in_macro = DefinedInMacro::Present(witness),
            DefinedInMacro::Present(existing) if existing.is_none() => *existing = witness,
            DefinedInMacro::Present(_) => {}
        }
    }

    fn record_split_def_site(
        braces: Option<usize>,
        site: Option<DefineSiteInfo>,
        def_phys: Option<(FileId, u32)>,
        cmdline: bool,
        in_prefix: bool,
        non_pure: &mut bool,
        defs: &mut Vec<SplitMacroDefSite>,
    ) {
        if let (Some(brace_count), Some((instance_base, def_hash, cond_arm_path))) = (braces, site)
            && !*non_pure
        {
            defs.push(SplitMacroDefSite {
                instance_base,
                def_hash,
                def_phys,
                had_skipped_rescan: false,
                cond_arm_path,
                brace_count,
            });
        } else if !cmdline
            && !in_prefix
            && !*non_pure
            && let (Some(brace_count), Some(phys)) = (braces, def_phys)
            && let Some(existing) =
                defs.iter_mut().find(|d| d.def_phys == Some(phys) && d.brace_count == brace_count)
        {
            // SkippedHeaderCache re-scanned the exact same physical `#define`
            // site from a header already entered live; keep the live split
            // definition rather than wiping the table, and record that the
            // site was rescanned so unguarded re-inclusion stays refused.
            existing.had_skipped_rescan = true;
        } else {
            *non_pure = true;
            defs.clear();
        }
    }

    fn record_paired_def_site(
        info: Option<(usize, Vec<Symbol>, Vec<Symbol>)>,
        site: Option<DefineSiteInfo>,
        def_phys: Option<(FileId, u32)>,
        cmdline: bool,
        in_prefix: bool,
        non_pure: &mut bool,
        defs: &mut Vec<PairedMacroDefSite>,
    ) {
        match (info, site) {
            (
                Some((brace_count, helpers, trailing_helpers)),
                Some((instance_base, def_hash, cond_arm_path)),
            ) if !*non_pure => {
                defs.push(PairedMacroDefSite {
                    instance_base,
                    def_hash,
                    def_phys,
                    cond_arm_path,
                    brace_count,
                    helpers,
                    trailing_helpers,
                });
            }
            (Some((brace_count, helpers, trailing_helpers)), None)
                if !cmdline
                    && !in_prefix
                    && !*non_pure
                    && let Some(phys) = def_phys
                    && defs.iter().any(|d| {
                        d.def_phys == Some(phys)
                            && d.brace_count == brace_count
                            && d.helpers == helpers
                            && d.trailing_helpers == trailing_helpers
                    }) =>
            {
                // SkippedHeaderCache re-scanned the exact same physical `#define`
                // site from a header already entered live; keep the live paired
                // definition rather than wiping the table.
            }
            _ => {
                *non_pure = true;
                defs.clear();
            }
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn record_user_define(
        &mut self,
        interner: &Interner,
        name: Symbol,
        canon: CanonDef,
        parsed: ParsedBody,
        cmdline: bool,
        in_prefix: bool,
        unstable_def: bool,
        witness: Option<CondWitness>,
        def_site: Option<DefineSiteInfo>,
        def_phys: Option<(FileId, u32)>,
        a6_prov: &MacroA6Provenance<'_>,
    ) {
        if parsed.spelled_defined {
            self.note_defined_in_body(witness);
        }
        if parsed.func_like || !parsed.is_empty {
            self.has_non_empty_def.insert(name);
        }
        for &r in &parsed.body_refs {
            self.used_in_body_or_running.insert(r);
        }
        let pure_opener_braces = is_pure_ns_opener_or_empty(interner, &canon);
        let pure_paired_opener = parse_paired_opener_def(interner, &canon);
        let pure_rbrace_braces = is_pure_rbraces_or_empty(&canon);
        let pure_paired_closer = parse_paired_closer_def(interner, &canon);
        let zero_cpp_refs = parse_zero_cpp_tokens_def(interner, &canon);
        let has_non_inert_pragma = body_has_non_inert_pragma(interner, &canon);
        let deprecation = deprecated_annotation::candidate(interner, &canon);
        let is_alias = is_alias_def(interner, name, &canon) || deprecation;
        let annotation = export_annotation::recognized(interner, &canon)
            || deprecated_annotation::recognized(interner, &canon);
        let a5_call_alias = classify_a5_call_alias(interner, &canon, is_alias);
        let is_live_op = a6_prov.is_live();
        if is_live_op && let Some(live) = &mut self.observed {
            live.record_user_define(
                interner,
                name,
                canon.clone(),
                parsed.clone(),
                cmdline,
                in_prefix,
                in_prefix || cmdline,
                None,
                def_site.clone(),
                def_phys,
                a6_prov,
            );
        }
        let e = self.entries.entry(name).or_default();
        e.ft_or_zero_state.observe(interner, &canon);
        e.deprecation_candidate |= deprecation;
        e.non_specifier_def |= !compiler_call::specifier_body(interner, &canon);
        if !e.user_def || e.conditional_member_defs.is_some() {
            e.conditional_member_defs =
                conditional_last_member::Definition::read(interner, &canon, def_site.as_ref()).map(
                    |def| {
                        let mut defs = e.conditional_member_defs.take().unwrap_or_default();
                        defs.push(def);
                        defs
                    },
                );
        }
        match (def_phys, e.single_def_site) {
            (Some(site), None) if !e.multiple_def_sites => e.single_def_site = Some(site),
            (Some(site), Some(prev)) if prev == site => {}
            _ => {
                e.multiple_def_sites = true;
                e.single_def_site = None;
            }
        }
        if is_live_op {
            if let Some((base, hash, _)) = &def_site {
                e.executed.push((*base, *hash));
            }
            if e.live_user_def {
                if e.live_first_canon.as_ref().is_some_and(|first| *first != canon) {
                    e.live_unstable_evidence = true;
                }
            } else {
                e.live_user_def = true;
                e.live_first_canon = Some(canon.clone());
            }
            if in_prefix {
                e.live_unstable_evidence = true;
            }
            e.live_breaks_b |= parsed.breaks_b1 || parsed.breaks_b2;
            e.live_paren_unbalanced |= parsed.paren_unbalanced;
            e.live_has_paste |= parsed.has_paste;
            for &r in &parsed.body_refs {
                if !e.live_body_refs.contains(&r) {
                    e.live_body_refs.push(r);
                }
            }
        }
        Self::record_a6_macro_prov(e, a6_prov);
        if e.user_def {
            if e.first_canon.as_ref().is_some_and(|first| *first != canon) {
                e.has_differing_defs = true;
                e.unstable_evidence = true;
                if e.unstable_witness.is_none() {
                    e.unstable_witness = witness;
                }
            }
        } else {
            e.user_def = true;
            e.first_canon = Some(canon);
        }
        if in_prefix || (!cmdline && def_site.is_none()) {
            e.disqualified_for_local_bracket = true;
        }
        e.cmdline |= cmdline;
        e.defined_in_prefix |= in_prefix;
        Self::record_split_def_site(
            pure_opener_braces,
            def_site.clone(),
            def_phys,
            cmdline,
            in_prefix,
            &mut e.non_pure_ns_opener_def,
            &mut e.pure_opener_defs,
        );
        Self::record_paired_def_site(
            pure_paired_opener,
            def_site.clone(),
            def_phys,
            cmdline,
            in_prefix,
            &mut e.non_pure_paired_opener_def,
            &mut e.pure_paired_opener_defs,
        );
        Self::record_split_def_site(
            pure_rbrace_braces,
            def_site.clone(),
            def_phys,
            cmdline,
            in_prefix,
            &mut e.non_pure_rbrace_def,
            &mut e.pure_closer_defs,
        );
        Self::record_paired_def_site(
            pure_paired_closer,
            def_site,
            def_phys,
            cmdline,
            in_prefix,
            &mut e.non_pure_paired_closer_def,
            &mut e.pure_paired_closer_defs,
        );
        if let Some(zrefs) = zero_cpp_refs
            && !e.non_zero_cpp_token_def
        {
            for r in zrefs {
                if !e.zero_cpp_token_refs.contains(&r) {
                    e.zero_cpp_token_refs.push(r);
                }
            }
        } else {
            e.non_zero_cpp_token_def = true;
            e.zero_cpp_token_refs.clear();
        }
        e.any_func_like |= parsed.func_like;
        e.any_obj_like |= !parsed.func_like;
        e.breaks_b1 |= parsed.breaks_b1;
        e.breaks_b2 |= parsed.breaks_b2;
        e.paren_unbalanced |= parsed.paren_unbalanced;
        e.bracket_unbalanced |= parsed.bracket_unbalanced;
        e.has_scope_keyword |= parsed.has_scope_keyword;
        e.has_type_head_keyword |= parsed.has_type_head_keyword;
        e.has_non_inert_pragma |= has_non_inert_pragma;
        e.has_alias_def |= is_alias;
        e.non_annotation_def |= !annotation;
        e.a5_call_alias.record(a5_call_alias);
        e.cc |= parsed.cc;
        e.has_paste |= parsed.has_paste;
        e.paste_lhs_params |= parsed.paste_lhs_params;
        e.paste_lhs_all |= parsed.paste_lhs_all;
        e.unclosable_paste |= parsed.unclosable_paste;
        if unstable_def {
            e.unstable_evidence = true;
            if e.unstable_witness.is_none() {
                e.unstable_witness = witness;
            }
        }
        for r in parsed.body_refs {
            if !e.body_refs.contains(&r) {
                e.body_refs.push(r);
            }
        }
        for r in parsed.paren_refs {
            if !e.paren_refs.contains(&r) {
                e.paren_refs.push(r);
            }
        }
        for pr in parsed.paste_refs {
            if !e.paste_refs.contains(&pr) {
                e.paste_refs.push(pr);
            }
        }
        for t in parsed.pragma_targets {
            if !e.pragma_targets.contains(&t) {
                e.pragma_targets.push(t);
            }
        }
    }

    /// Pass exactly the lists retained by each table to its paste proofs.
    #[allow(clippy::too_many_arguments)]
    fn record_paste_body(
        &mut self,
        sm: &SourceManager,
        name: Symbol,
        pparams: &ParsedParams,
        derived: Vec<paste_defs::Atom>,
        spans: &[Span],
        in_prefix: bool,
        a6_prov: &MacroA6Provenance<'_>,
    ) {
        if let Some(proofs) = self.a7.as_mut() {
            proofs.note_body(sm, name, &pparams.params, &derived, spans, a6_prov);
        } else {
            return;
        }
        if let Some(live) = &mut self.observed
            && a6_prov.is_live()
        {
            if let Some(proofs) = live.a7.as_mut() {
                proofs.note_body(sm, name, &pparams.params, &derived, spans, a6_prov);
            }
            live.paste_defs.define(name, pparams, derived.clone(), in_prefix);
        }
        self.paste_defs.define(name, pparams, derived, in_prefix);
    }

    fn record_platform_define(&mut self, name: Symbol, parsed: ParsedBody) {
        if let Some(live) = &mut self.observed {
            live.record_platform_define(name, parsed.clone());
        }
        if parsed.spelled_defined {
            self.note_defined_in_body(None);
        }
        if parsed.func_like || !parsed.is_empty {
            self.has_non_empty_def.insert(name);
        }
        for &r in &parsed.body_refs {
            self.used_in_body_or_running.insert(r);
        }
        let e = self.entries.entry(name).or_default();
        e.platform_def = true;
        e.any_func_like |= parsed.func_like;
        e.any_obj_like |= !parsed.func_like;
        e.breaks_b1 |= parsed.breaks_b1;
        e.breaks_b2 |= parsed.breaks_b2;
        e.paren_unbalanced |= parsed.paren_unbalanced;
        e.bracket_unbalanced |= parsed.bracket_unbalanced;
        e.cc |= parsed.cc;
        e.has_paste |= parsed.has_paste;
        e.paste_lhs_params |= parsed.paste_lhs_params;
        e.paste_lhs_all |= parsed.paste_lhs_all;
        e.unclosable_paste |= parsed.unclosable_paste;
        for r in parsed.body_refs {
            if !e.body_refs.contains(&r) {
                e.body_refs.push(r);
            }
        }
        for r in parsed.paren_refs {
            if !e.paren_refs.contains(&r) {
                e.paren_refs.push(r);
            }
        }
        for pr in parsed.paste_refs {
            if !e.paste_refs.contains(&pr) {
                e.paste_refs.push(pr);
            }
        }
    }

    /// Prove the exact terminal call (and one forwarding hop) without changing
    /// openness, stability, or any of the ordinary head-neutrality checks.
    fn close_a5_call_aliases(&mut self) {
        if self.all_unstable {
            return;
        }
        let terminals: FxHashSet<_> = self
            .entries
            .iter()
            .filter_map(|(&sym, e)| {
                (e.a5_call_alias == A5CallAlias::Terminal
                    && !e.platform_def
                    && !e.has_undef
                    && !self.pragma_pushed_or_popped.contains(&sym)
                    && e.body_refs.iter().all(|r| {
                        self.entries.get(r).is_none_or(|ref_entry| {
                            !ref_entry.has_def()
                                && !ref_entry.is_open()
                                && !ref_entry.unstable_evidence
                        })
                    }))
                .then_some(sym)
            })
            .collect();
        for (&sym, e) in &mut self.entries {
            let closed_forwarder = matches!(e.a5_call_alias, A5CallAlias::Forward(target)
                if terminals.contains(&target))
                && !e.is_open()
                && !e.platform_def
                && !e.has_undef
                && !self.pragma_pushed_or_popped.contains(&sym);
            if terminals.contains(&sym) || closed_forwarder {
                e.has_alias_def = false;
            }
        }
    }

    /// Runs the fixpoint closures for `cc*`, `paste*`, `unclosable_paste`, B3,
    /// Rule P, `hot*`, `unstable*`, `unstable_a6*`, `BoundaryEffect`, and
    /// `fixed_braces`.
    #[allow(clippy::too_many_lines)]
    fn finalize(
        &mut self,
        sm: &SourceManager,
        pp: &PpRecord,
        interner: &Interner,
        cond_arm_map: &CondArmMap,
        opts: LexOptions,
    ) {
        let syms: Vec<Symbol> = self.entries.keys().copied().collect();

        // 1. Seed `paste_star` from `has_paste`, then close `cc*` and `paste*`
        //    over `body_refs`.
        for &sym in &syms {
            let e = self.entries.get_mut(&sym).expect("key exists");
            e.paste_star = e.has_paste;
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                let refs = self.entries[&sym].body_refs.clone();
                let mut add_cc = false;
                let mut add_paste = false;
                for r in refs {
                    if let Some(re) = self.entries.get(&r) {
                        add_cc |= re.cc;
                        add_paste |= re.paste_star;
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if add_cc && !e.cc {
                    e.cc = true;
                    changed = true;
                }
                if add_paste && !e.paste_star {
                    e.paste_star = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Conditional reach has already established the command's test
        // inventory. A7 still needs the replacement tokens for paste sites.
        if let Some(mut proofs) = self.a7.take() {
            let inputs = std::mem::take(&mut self.paste_defs);
            proofs.close_bodies(self, &inputs, interner, opts, sm, pp);
            self.a7 = Some(proofs);
            self.paste_defs = inputs;
        }
        // A terminal call may name a product opened by a conditional test.
        self.close_a5_call_aliases();

        // 1b. Close `paste_lhs_params` / `paste_lhs_all` through calls to
        //     `paste*` callees, and seed `unclosable_paste` from any body
        //     passing a non-parameter identifier / unclosed form into an
        //     LHS-of-`##` parameter position (or passing a bare function-like
        //     `paste*` name, or passing an identifier in a non-platform body).
        loop {
            let mut changed = false;
            for &sym in &syms {
                let is_platform = self.entries[&sym].is_platform();
                let paste_refs = self.entries[&sym].paste_refs.clone();
                let mut add_lhs_params = 0u64;
                let mut add_lhs_all = false;
                let mut add_unclosable = false;

                for pr in &paste_refs {
                    match pr {
                        PasteRef::Bare { target } => {
                            if self
                                .entries
                                .get(target)
                                .is_some_and(|te| te.paste_star && te.any_func_like)
                            {
                                add_unclosable = true;
                            }
                        }
                        PasteRef::Call { target, args, extra_groups } => {
                            let Some(te) = self.entries.get(target).filter(|te| te.paste_star)
                            else {
                                continue;
                            };
                            if *extra_groups || te.unclosable_paste {
                                add_unclosable = true;
                                continue;
                            }
                            for (arg_idx, &kind) in args.iter().enumerate() {
                                let is_lhs_pos = te.paste_lhs_all
                                    || (arg_idx < 64
                                        && (te.paste_lhs_params & (1u64 << arg_idx)) != 0);
                                match kind {
                                    PasteArgKind::Param(p) => {
                                        if is_lhs_pos {
                                            if p < 64 {
                                                add_lhs_params |= 1u64 << p;
                                            } else {
                                                add_lhs_all = true;
                                            }
                                        }
                                    }
                                    PasteArgKind::EndsPpNumber => {}
                                    PasteArgKind::RhsSafeIdent => {
                                        if is_lhs_pos || !is_platform {
                                            add_unclosable = true;
                                        }
                                    }
                                    PasteArgKind::Other => {
                                        add_unclosable = true;
                                    }
                                }
                            }
                        }
                    }
                }

                let e = self.entries.get_mut(&sym).expect("key exists");
                if (e.paste_lhs_params | add_lhs_params) != e.paste_lhs_params {
                    e.paste_lhs_params |= add_lhs_params;
                    changed = true;
                }
                if add_lhs_all && !e.paste_lhs_all {
                    e.paste_lhs_all = true;
                    changed = true;
                }
                if add_unclosable && !e.unclosable_paste {
                    e.unclosable_paste = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                if self.entries[&sym].unclosable_paste {
                    continue;
                }
                let refs = self.entries[&sym].body_refs.clone();
                if refs.iter().any(|r| self.entries.get(r).is_some_and(|re| re.unclosable_paste)) {
                    self.entries.get_mut(&sym).expect("key exists").unclosable_paste = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 2a. Apply B3 (comma-capable identifier inside a paren group of any
        //     read definition), `uses_ft_exempted`, and local bracket closure.
        for &sym in &syms {
            let paren_refs = self.entries[&sym].paren_refs.clone();
            let b3 = paren_refs.iter().any(|r| self.entries.get(r).is_some_and(|re| re.cc));

            let ft_hit = self.feature_test_exempted.contains(&sym)
                || self.entries[&sym]
                    .body_refs
                    .iter()
                    .any(|r| self.feature_test_exempted.contains(r));
            let mut obs_ft_a6 = A6Deps::None;
            if let Some(deps) = self.observed_ft_arms.get(&sym) {
                obs_ft_a6.merge(deps);
            }
            for r in &self.entries[&sym].body_refs {
                if let Some(deps) = self.observed_ft_arms.get(r) {
                    obs_ft_a6.merge(deps);
                }
            }

            let e = self.entries.get_mut(&sym).expect("key exists");
            e.breaks_b3 |= b3;
            e.uses_ft_exempted = ft_hit;
            e.observed_ft_a6 = obs_ft_a6;
            let mixed_kind = e.any_obj_like && e.any_func_like;
            e.local_bracket_closed = e.local_bracket_candidate
                && !e.breaks_b()
                && !e.paren_unbalanced
                && !e.bracket_unbalanced
                && !e.has_non_inert_pragma
                && !mixed_kind;
        }

        // 2b. Monotone pruning for nested closed-bracket helpers (WP-5334):
        //     if a helper is referenced inside another bracket macro's `#define`
        //     body, every such referrer must itself finish `local_bracket_closed`.
        loop {
            let mut changed = false;
            for &sym in &syms {
                if !self.entries[&sym].local_bracket_closed {
                    continue;
                }
                let bad_referrer = self.entries[&sym]
                    .local_bracket_referrers
                    .iter()
                    .any(|r| !self.entries.get(r).is_some_and(|re| re.local_bracket_closed));
                if bad_referrer {
                    self.entries.get_mut(&sym).expect("key exists").local_bracket_closed = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 2c. Apply Rule P (unclosed paste reference in any non-platform name)
        //     and seed base `hot`, `hot_a5`, and `unstable`.
        for &sym in &syms {
            let is_platform = self.entries[&sym].is_platform();
            let pragma_tainted = self.all_unstable || self.pragma_pushed_or_popped.contains(&sym);
            let e = self.entries.get_mut(&sym).expect("key exists");
            let local_bracket_closed = e.local_bracket_closed;
            if local_bracket_closed {
                e.unstable_witness = None;
            }
            let is_open = e.is_effective_open();

            // Base `unstable(n)`.
            e.unstable_local = is_open
                || e.platform_def
                || e.paren_unbalanced
                || (!is_platform && e.has_paste && !e.a7_closed)
                || (e.unstable_evidence && !local_bracket_closed)
                || self.all_unstable;
            e.unstable = e.unstable_local;
            if is_open && e.unstable_witness.is_none() {
                e.unstable_witness = e.tested_witness;
            }
            if self.all_unstable && e.unstable_witness.is_none() {
                e.unstable_witness = self.all_unstable_witness;
            }

            let fails_hn = e.fails_head_neutral_local();

            // Base `hot(n)`, `hot_a5(n)`, `a5_deps(n)`, and primary cause.
            if is_open {
                e.hot = true;
                e.hot_cause = Some(if e.cmdline {
                    HazardCause::OpenByCmdline
                } else {
                    HazardCause::OpenByTest
                });
                e.hot_a5 = fails_hn || (pragma_tainted && e.annotation_deps.is_none());
                e.a5_deps = if e.hot_a5 {
                    A5Deps::None
                } else if e.has_alias_def {
                    A5Deps::Unknown(
                        ExternalMacroUnknown::MacroAlias,
                        vec![interner.as_str(sym).to_owned()],
                    )
                } else if let Some(deps) = e.annotation_deps.as_deref() {
                    deps.clone()
                } else if e.has_undef {
                    A5Deps::Unknown(
                        ExternalMacroUnknown::UndefRedefChain,
                        vec![interner.as_str(sym).to_owned()],
                    )
                } else {
                    A5Deps::single(interner.as_str(sym))
                };
            } else if e.breaks_b() {
                e.hot = true;
                e.hot_a5 = true;
                e.hot_cause = Some(if e.breaks_b1 {
                    HazardCause::RuleB1
                } else if e.breaks_b2 {
                    HazardCause::RuleB2
                } else {
                    HazardCause::RuleB3
                });
            } else if !is_platform && !e.a7_closed && (e.has_paste || e.unclosable_paste) {
                e.hot = true;
                e.hot_a5 = true;
                e.hot_cause = Some(if e.has_paste {
                    HazardCause::UserPaste
                } else {
                    HazardCause::PlatformPaste
                });
            } else if !is_platform && e.unstable_local && fails_hn {
                e.hot = true;
                e.hot_a5 = true;
                e.hot_cause = Some(HazardCause::Other);
            }
        }

        // 3. Fixpoint closure of `hot*`, `hot_a5*`, `a5_deps*`, `unstable*`,
        //    `has_scope_keyword`, `has_type_head_keyword`, and
        //    `uses_ft_exempted` over `body_refs`.
        loop {
            let mut changed = false;
            for &sym in &syms {
                let is_platform = self.entries[&sym].is_platform();
                let self_is_alias = self.entries[&sym].has_alias_def;
                let refs = self.entries[&sym].body_refs.clone();
                let mut add_hot = false;
                let mut add_hot_a5 = false;
                let mut add_hot_cause = None;
                let mut add_a5_deps = A5Deps::None;
                let mut add_unstable = false;
                let mut add_witness = None;
                let mut add_ft = false;
                let mut add_obs_ft_a6 = A6Deps::None;
                let mut add_scope_kw = false;
                let mut add_type_kw = false;
                for r in refs {
                    if let Some(re) = self.entries.get(&r) {
                        if re.hot {
                            add_hot = true;
                            if add_hot_cause.is_none() {
                                add_hot_cause = re.hot_cause;
                            }
                        }
                        if re.hot_a5 {
                            add_hot_a5 = true;
                        } else if re.hot {
                            if self_is_alias {
                                add_a5_deps = A5Deps::Unknown(
                                    ExternalMacroUnknown::MacroAlias,
                                    vec![interner.as_str(sym).to_owned()],
                                );
                            } else {
                                add_a5_deps.merge(&re.a5_deps);
                            }
                        }
                        if re.unstable {
                            add_unstable = true;
                            if add_witness.is_none() {
                                add_witness = re.unstable_witness;
                            }
                        }
                        if re.uses_ft_exempted {
                            add_ft = true;
                        }
                        if !re.observed_ft_a6.is_none() {
                            add_obs_ft_a6.merge(&re.observed_ft_a6);
                        }
                        if re.has_scope_keyword {
                            add_scope_kw = true;
                        }
                        if re.has_type_head_keyword {
                            add_type_kw = true;
                        }
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if add_scope_kw && !e.has_scope_keyword {
                    e.has_scope_keyword = true;
                    changed = true;
                }
                if add_type_kw && !e.has_type_head_keyword {
                    e.has_type_head_keyword = true;
                    changed = true;
                }
                if add_unstable && !e.unstable {
                    e.unstable = true;
                    if e.unstable_witness.is_none() {
                        e.unstable_witness = add_witness;
                    }
                    changed = true;
                } else if e.unstable && e.unstable_witness.is_none() && add_witness.is_some() {
                    e.unstable_witness = add_witness;
                    changed = true;
                }
                // Only locally unstable user macros become `hot` when failing
                // local head-neutrality; a locally-Fixed, Rule-B-clean user
                // macro whose body references a non-hot transparent platform
                // or head-neutral macro keeps its fixed brace/head structure
                // (WP-5275).
                if !is_platform && e.unstable_local && e.fails_head_neutral_local() {
                    add_hot = true;
                    add_hot_a5 = true;
                }
                if add_hot && !e.hot {
                    e.hot = true;
                    if e.hot_cause.is_none() {
                        e.hot_cause = add_hot_cause.or(Some(HazardCause::Other));
                    }
                    changed = true;
                }
                if add_hot_a5 && !e.hot_a5 {
                    e.hot_a5 = true;
                    e.a5_deps = A5Deps::None;
                    changed = true;
                }
                if !e.hot_a5 && !add_a5_deps.is_none() {
                    let prev = e.a5_deps.clone();
                    e.a5_deps.merge(&add_a5_deps);
                    if let Some(ann_deps) = e.annotation_deps.as_deref() {
                        e.a5_deps.merge(ann_deps);
                    }
                    if e.has_alias_def {
                        e.a5_deps = A5Deps::Unknown(
                            ExternalMacroUnknown::MacroAlias,
                            vec![interner.as_str(sym).to_owned()],
                        );
                    } else if e.is_effective_open() && e.has_undef && e.annotation_deps.is_none() {
                        e.a5_deps = A5Deps::Unknown(
                            ExternalMacroUnknown::UndefRedefChain,
                            vec![interner.as_str(sym).to_owned()],
                        );
                    }
                    if e.a5_deps != prev {
                        changed = true;
                    }
                }
                if add_ft && !e.uses_ft_exempted {
                    e.uses_ft_exempted = true;
                    changed = true;
                }
                if !add_obs_ft_a6.is_none() {
                    let prev = e.observed_ft_a6.clone();
                    e.observed_ft_a6.merge(&add_obs_ft_a6);
                    if e.observed_ft_a6 != prev {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 3a. Fixpoint for `all_defs_zero_cpp_tokens` (used by Rule 3 paired
        //     closers to certify boundary preservation through helper macros).
        for &sym in &syms {
            let e = self.entries.get_mut(&sym).expect("key exists");
            e.all_defs_zero_cpp_tokens = e.user_def
                && !e.non_zero_cpp_token_def
                && !e.any_func_like
                && !e.platform_def
                && !e.is_open()
                && !e.has_undef
                && !e.has_paste
                && !self.all_unstable
                && !self.pragma_pushed_or_popped.contains(&sym);
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                if !self.entries[&sym].all_defs_zero_cpp_tokens {
                    continue;
                }
                let refs = self.entries[&sym].zero_cpp_token_refs.clone();
                if refs
                    .iter()
                    .any(|r| !self.entries.get(r).is_some_and(|re| re.all_defs_zero_cpp_tokens))
                {
                    self.entries.get_mut(&sym).expect("key exists").all_defs_zero_cpp_tokens =
                        false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 3b. Mark user `##` macros eligible for Rule P static paste closure.
        for &sym in &syms {
            let eligible = {
                let e = &self.entries[&sym];
                e.has_paste
                    && e.first_canon.as_ref().is_some_and(|c| !c.variadic)
                    && !e.has_differing_defs
                    && !e.is_effective_open()
                    && !e.platform_def
                    && !e.paren_unbalanced
                    && !e.breaks_b()
                    && (!e.unstable_evidence || e.local_bracket_closed)
                    && !self.all_unstable
                    && e.pragma_targets.is_empty()
                    && e.body_refs.iter().all(|r| {
                        self.entries.get(r).is_none_or(|re| {
                            !re.hot && !re.unstable && !re.paste_star && !re.is_open()
                        })
                    })
            };
            self.entries.get_mut(&sym).expect("key exists").static_paste_eligible = eligible;
        }

        // 3c. Compute `unstable_a6` and `a6_deps` (WP-5282):
        //     A macro is Fixed under A6 iff it is NOT open (`cmdline || tested`),
        //     NOT platform-defined, NOT tainted by `push_macro`/`pop_macro` or
        //     `all_unstable`, has NO live-text instability (differing live defs,
        //     live `#undef`, live prefix def, live unbalanced parens, live paste),
        //     and every macro referenced in its LIVE body closure is likewise
        //     `!unstable_a6`.
        for &sym in &syms {
            let pragma_tainted = self.all_unstable || self.pragma_pushed_or_popped.contains(&sym);
            let e = self.entries.get_mut(&sym).expect("key exists");
            let local_unstable_a6 = e.is_effective_open()
                || e.platform_def
                || pragma_tainted
                || (e.live_unstable_evidence && !e.local_bracket_closed)
                || e.live_paren_unbalanced
                || e.live_has_paste;
            e.unstable_a6 = local_unstable_a6;
            if local_unstable_a6 || e.local_bracket_closed {
                e.a6_deps = A6Deps::None;
            } else {
                let deps = e.definition_credit(
                    sm,
                    pp,
                    cond_arm_map,
                    interner.as_str(sym),
                    observed::LiveDefinition::CheckArms,
                );
                // If `e.unstable_local` is true (e.g. unconfirmed guard def)
                // yet no admissible non-live arm was recorded (or a candidate
                // arm was live in another inclusion instance), fail closed to
                // `unstable_a6 = true`!
                if deps.has_conflict() || (e.unstable_local && deps.is_none()) {
                    e.unstable_a6 = true;
                    e.a6_deps = A6Deps::None;
                } else {
                    e.a6_deps = deps;
                }
            }
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                if self.entries[&sym].unstable_a6 {
                    continue;
                }
                let live_refs = self.entries[&sym].live_body_refs.clone();
                let mut becomes_unstable = false;
                let mut add_a6 = A6Deps::None;
                for r in live_refs {
                    if let Some(re) = self.entries.get(&r) {
                        if re.unstable_a6 || re.a6_deps.has_conflict() {
                            becomes_unstable = true;
                            break;
                        }
                        add_a6.merge(&re.a6_deps);
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if becomes_unstable || add_a6.has_conflict() {
                    e.unstable_a6 = true;
                    e.a6_deps = A6Deps::None;
                    changed = true;
                } else if !add_a6.is_none() {
                    let prev = e.a6_deps.clone();
                    e.a6_deps.merge(&add_a6);
                    if e.a6_deps != prev {
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 4. Compute `BoundaryEffect`, `guaranteed_boundary_effect`, and
        //    `fixed_braces` for fixed / locally-fixed user macros.
        for &sym in &syms {
            let eff = self.compute_boundary_effect(interner, sym, &mut FxHashSet::default());
            let geff =
                self.compute_guaranteed_boundary_effect(interner, sym, &mut FxHashSet::default());
            let fb = self.compute_fixed_braces(sym, &mut FxHashSet::default());
            if let Some(e) = self.entries.get_mut(&sym) {
                e.boundary_effect = eff;
                e.guaranteed_boundary_effect = geff;
                e.fixed_braces = fb;
            }
        }
    }

    fn compute_guaranteed_boundary_effect(
        &self,
        interner: &Interner,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> BoundaryEffect {
        let Some(e) = self.entries.get(&sym) else {
            return BoundaryEffect::NonBoundary;
        };
        if !e.user_def
            || e.has_differing_defs
            || e.unstable_local
            || e.paste_star
            || e.breaks_b()
            || e.hot
            || e.has_non_inert_pragma
        {
            return BoundaryEffect::NonBoundary;
        }
        let Some(def) = &e.first_canon else {
            return BoundaryEffect::NonBoundary;
        };
        if !visiting.insert(sym) {
            return BoundaryEffect::NonBoundary;
        }
        let eff = self.classify_tokens_boundary_effect(interner, def, false, false, &mut |id| {
            self.entries
                .get(&id)
                .filter(|ce| {
                    ce.user_def
                        && !ce.has_differing_defs
                        && !ce.unstable_local
                        && !ce.paste_star
                        && !ce.breaks_b()
                        && !ce.hot
                        && !ce.has_non_inert_pragma
                })
                .map(|ce| {
                    (
                        ce.any_func_like,
                        self.compute_guaranteed_boundary_effect(interner, id, visiting),
                    )
                })
        });
        visiting.remove(&sym);
        eff
    }

    fn compute_boundary_effect(
        &self,
        interner: &Interner,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> BoundaryEffect {
        let Some(e) = self.entries.get(&sym) else {
            return BoundaryEffect::NonBoundary;
        };
        if !e.user_def
            || e.has_differing_defs
            || e.platform_def
            || e.is_effective_open()
            || e.unstable
            || e.paste_star
        {
            return BoundaryEffect::NonBoundary;
        }
        let Some(def) = &e.first_canon else {
            return BoundaryEffect::NonBoundary;
        };
        if !visiting.insert(sym) {
            return BoundaryEffect::NonBoundary;
        }
        let eff = self.classify_tokens_boundary_effect(interner, def, true, false, &mut |id| {
            self.entries
                .get(&id)
                .filter(|ce| {
                    ce.user_def
                        && !ce.has_differing_defs
                        && !ce.platform_def
                        && !ce.is_effective_open()
                        && !ce.unstable
                        && !ce.paste_star
                })
                .map(|ce| (ce.any_func_like, self.compute_boundary_effect(interner, id, visiting)))
        });
        visiting.remove(&sym);
        eff
    }

    /// Classifies whether canonical replacement tokens `def` terminate at a
    /// complete C++ declaration boundary (`;` or a complete namespace/linkage/
    /// function-definition `}`, WP-5334), without recursing into other macros.
    /// Used for static-paste closure and live-only A6 fallback checks.
    fn canon_ends_at_boundary(
        &self,
        interner: &Interner,
        def: &CanonDef,
        allow_paste_in_name: bool,
    ) -> bool {
        matches!(
            self.classify_tokens_boundary_effect(
                interner,
                def,
                false,
                allow_paste_in_name,
                &mut |_| None,
            ),
            BoundaryEffect::EndsAtBoundary
        )
    }

    /// Returns true iff every token in a nested function-like macro call's
    /// argument slice inside a `#define` body is safe to substitute into a
    /// complete-declaration head (no `=`, brackets, braces, semicolons, nested
    /// parens, scope/type-head/decl-hazard keywords, or macro mentions, WP-5334).
    fn nested_call_args_clean(
        &self,
        interner: &Interner,
        caller_params: &[Symbol],
        arg_tokens: &[CanonTok],
    ) -> bool {
        for tok in arg_tokens {
            match tok {
                CanonTok::Punct(
                    Punct::Equal
                    | Punct::LSquare
                    | Punct::RSquare
                    | Punct::LBrace
                    | Punct::RBrace
                    | Punct::Semi
                    | Punct::LParen
                    | Punct::RParen,
                ) => return false,
                CanonTok::Ident(aid) if !caller_params.contains(aid) => {
                    let s = interner.as_str(*aid);
                    if is_scope_keyword(s)
                        || is_non_block_head_keyword(s)
                        || is_decl_head_hazard_keyword(s)
                        || is_fixed_builtin_macro(s)
                        || is_context_sensitive_builtin(s)
                        || self
                            .entries
                            .get(aid)
                            .is_some_and(|ae| ae.has_def() || ae.cmdline || ae.tested)
                    {
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// Shared complete-declaration boundary classifier (spec/ast.md §4.3.1,
    /// WP-5275, WP-5334) serving both Fixed macros and closed-bracket macros.
    ///
    /// A balanced top-level `{ ... }` closes a complete declaration ONLY when
    /// preceded by a namespace head (`[inline] namespace ...`), an `extern "..."`
    /// linkage head, or a function-definition declarator whose parameter list
    /// `(...)` follows a return-type/specifier plus a declarator name (or
    /// `operator <op>`) and is followed only by valid function trailing
    /// qualifiers / `noexcept` / `-> return-type`. Braced-initialized variables
    /// (`decltype(0) n {}`, `int (n) {}`, `const int (n) {}`, `int x = {}`,
    /// `auto f = []() {}`), type definitions (`struct S {}`), and bare blocks
    /// fail closed (`BoundaryEffect::NonBoundary`).
    #[allow(clippy::too_many_lines)]
    fn classify_tokens_boundary_effect(
        &self,
        interner: &Interner,
        def: &CanonDef,
        allow_unbalanced: bool,
        allow_paste_in_name: bool,
        resolve_callee: &mut impl FnMut(Symbol) -> Option<(bool, BoundaryEffect)>,
    ) -> BoundaryEffect {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum FnHeadStage {
            Start,
            SawSpec,
            SawDeclaratorName,
            InParams,
            AfterParams,
            AfterTrailingArrow,
            Invalid,
        }

        #[allow(clippy::struct_excessive_bools)]
        struct DeclHeadState {
            expect_template_angles: bool,
            prev_was_operator: bool,
            prev_was_noexcept: bool,
            saw_type_spec: bool,
            after_coloncolon: bool,
            after_paste: bool,
            fn_stage: FnHeadStage,
            is_ns_head: bool,
            ns_prefix_ok: bool,
            extern_stage: u8, // 0 = none, 1 = saw `extern`, 2 = saw `extern "..."`
            head_tainted: bool,
            top_block_completes_decl: bool,
        }

        impl DeclHeadState {
            fn new() -> Self {
                Self {
                    expect_template_angles: false,
                    prev_was_operator: false,
                    prev_was_noexcept: false,
                    saw_type_spec: false,
                    after_coloncolon: false,
                    after_paste: false,
                    fn_stage: FnHeadStage::Start,
                    is_ns_head: false,
                    ns_prefix_ok: true,
                    extern_stage: 0,
                    head_tainted: false,
                    top_block_completes_decl: false,
                }
            }

            fn reset(&mut self) {
                *self = Self::new();
            }

            fn taint(&mut self) {
                self.head_tainted = true;
                self.fn_stage = FnHeadStage::Invalid;
                self.is_ns_head = false;
                self.ns_prefix_ok = false;
                self.extern_stage = 0;
                self.prev_was_operator = false;
                self.prev_was_noexcept = false;
                self.after_coloncolon = false;
                self.after_paste = false;
            }
        }

        let mut saw_non_transparent = false;
        let mut saw_unmatched_rbrace = false;
        let mut at_boundary = false;
        let mut brace_depth = 0u32;
        let mut paren_depth = 0u32;
        let mut angle_depth = 0u32;
        // Stack of `brace_depth` at each open `(` inside a top-level `{ ... }`
        // block so mis-nested `( ... { ... )` or `( ... } ... )` fails closed.
        let mut body_paren_brace_depths: Vec<u32> = Vec::new();
        let mut st = DeclHeadState::new();

        let toks = &def.tokens;
        let mut k = 0usize;
        while k < toks.len() {
            // Allowlisted diagnostic `_Pragma("...")` produces zero C++ tokens.
            if let [
                CanonTok::Ident(id),
                CanonTok::Punct(Punct::LParen),
                CanonTok::Other(lit),
                CanonTok::Punct(Punct::RParen),
                ..,
            ] = &toks[k..]
                && interner.as_str(*id) == "_Pragma"
                && decode_cleaned_string_literal(lit).is_some_and(|d| {
                    is_known_diagnostic_u_pragma_decoded(&d)
                        || parse_pragma_string_macro_name(&d).is_some()
                })
            {
                k += 4;
                continue;
            }

            // Inside a top-level `{ ... }` block: keep a single bracket stack
            // for `(`/`)` and `{`/`}` and fail closed if a referenced macro can
            // break brace balance or alter scope.
            if brace_depth > 0 {
                saw_non_transparent = true;
                match &toks[k] {
                    CanonTok::Punct(Punct::LParen) => {
                        body_paren_brace_depths.push(brace_depth);
                    }
                    CanonTok::Punct(Punct::RParen) => {
                        if body_paren_brace_depths.pop() != Some(brace_depth) {
                            return BoundaryEffect::NonBoundary;
                        }
                    }
                    CanonTok::Punct(Punct::LBrace) => {
                        brace_depth += 1;
                    }
                    CanonTok::Punct(Punct::RBrace) => {
                        if body_paren_brace_depths.last().is_some_and(|&d| d >= brace_depth) {
                            return BoundaryEffect::NonBoundary;
                        }
                        brace_depth -= 1;
                        if brace_depth == 0 {
                            if st.top_block_completes_decl
                                && paren_depth == 0
                                && angle_depth == 0
                                && body_paren_brace_depths.is_empty()
                            {
                                at_boundary = true;
                                st.reset();
                            } else {
                                at_boundary = false;
                                st.taint();
                                st.top_block_completes_decl = false;
                            }
                        }
                    }
                    // `breaks_b()` is per-definition and NOT closed over callees,
                    // so a Rule-B-clean alias/wrapper expanding to a brace- or
                    // paren-breaking helper (`#define CL ECL` / `#define ECL }`)
                    // has `breaks_b() == false` while `hot_a5 == true`
                    // (propagated through `NameTable`). Checking
                    // `ce.breaks_b() || ce.hot_a5` closes both direct and
                    // transitive brace/scope-breaking callees across all callers
                    // (including `compute_boundary_effect` and the A6 live-only
                    // `canon_ends_at_boundary` fallback).
                    CanonTok::Ident(id)
                        if !def.params.contains(id)
                            && self
                                .entries
                                .get(id)
                                .is_some_and(|ce| ce.breaks_b() || ce.hot_a5) =>
                    {
                        return BoundaryEffect::NonBoundary;
                    }
                    _ => {}
                }
                k += 1;
                continue;
            }

            // Inside `< ... >` template parameter/argument list at top level.
            if angle_depth > 0 {
                saw_non_transparent = true;
                at_boundary = false;
                match &toks[k] {
                    CanonTok::Punct(Punct::Less) => angle_depth += 1,
                    CanonTok::Punct(Punct::Greater) => {
                        angle_depth -= 1;
                        if angle_depth == 0 {
                            st.expect_template_angles = false;
                        }
                    }
                    CanonTok::Punct(Punct::GreaterGreater) => {
                        angle_depth = angle_depth.saturating_sub(2);
                        if angle_depth == 0 {
                            st.expect_template_angles = false;
                        }
                    }
                    CanonTok::Punct(Punct::LBrace | Punct::RBrace | Punct::Semi) => {
                        // Unexpected block/semicolon inside `<...>`: fail closed.
                        angle_depth = 0;
                        st.expect_template_angles = false;
                        st.taint();
                        continue;
                    }
                    // Rule B tracks parens and braces, not template `< >`, so
                    // any non-parameter known macro inside `< ... >` could
                    // close the angle bracket and inject a non-boundary tail.
                    CanonTok::Ident(id)
                        if !def.params.contains(id)
                            && (self.entries.contains_key(id)
                                || is_fixed_builtin_macro(interner.as_str(*id))
                                || is_context_sensitive_builtin(interner.as_str(*id))) =>
                    {
                        return BoundaryEffect::NonBoundary;
                    }
                    _ => {}
                }
                k += 1;
                continue;
            }

            // Inside top-level function parameter list `( ... )`.
            if paren_depth > 0 {
                saw_non_transparent = true;
                at_boundary = false;
                match &toks[k] {
                    CanonTok::Punct(Punct::LParen) => paren_depth += 1,
                    CanonTok::Punct(Punct::RParen) => {
                        paren_depth -= 1;
                        if paren_depth == 0 && st.fn_stage == FnHeadStage::InParams {
                            st.fn_stage = FnHeadStage::AfterParams;
                        }
                    }
                    CanonTok::Punct(Punct::LBrace | Punct::RBrace | Punct::Semi) => {
                        st.taint();
                    }
                    // Defense in depth: escaping `(...)` via a direct or
                    // transitive paren/brace-breaking helper (`breaks_b()` is
                    // per-definition while `hot_a5` closes over callees) fails
                    // closed across every caller, including the A6 live-only
                    // fallback.
                    CanonTok::Ident(id)
                        if !def.params.contains(id)
                            && self
                                .entries
                                .get(id)
                                .is_some_and(|ce| ce.breaks_b() || ce.hot_a5) =>
                    {
                        return BoundaryEffect::NonBoundary;
                    }
                    _ => {}
                }
                k += 1;
                continue;
            }

            // Top-level token (`brace_depth == 0`, `paren_depth == 0`, `angle_depth == 0`).
            match &toks[k] {
                CanonTok::Punct(Punct::Semi) => {
                    saw_non_transparent = true;
                    at_boundary = true;
                    st.reset();
                    k += 1;
                }
                CanonTok::Punct(Punct::LBrace) => {
                    let is_extern_c = st.extern_stage == 2;
                    let valid_block_head = !st.head_tainted
                        && (st.is_ns_head
                            || is_extern_c
                            || matches!(
                                st.fn_stage,
                                FnHeadStage::AfterParams | FnHeadStage::AfterTrailingArrow
                            ));
                    st.top_block_completes_decl = valid_block_head;
                    brace_depth = 1;
                    saw_non_transparent = true;
                    at_boundary = allow_unbalanced && valid_block_head;
                    k += 1;
                }
                CanonTok::Punct(Punct::RBrace) => {
                    // An unmatched closing `}` at top level never creates a
                    // declaration boundary on its own (for example `#define
                    // CLOSE_INIT 3 }` closes an initializer list). Pure Fixed
                    // object-like closing-brace macros (`#define END }`)
                    // preserve the caller's boundary state without creating one.
                    if allow_unbalanced && !def.func_like && !def.variadic && !saw_non_transparent {
                        saw_unmatched_rbrace = true;
                        st.reset();
                    } else {
                        saw_non_transparent = true;
                        at_boundary = false;
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::LParen) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.is_ns_head = false;
                    st.extern_stage = 0;
                    if st.prev_was_operator
                        && matches!(toks.get(k + 1), Some(CanonTok::Punct(Punct::RParen)))
                    {
                        st.prev_was_operator = false;
                        st.after_paste = false;
                        k += 2;
                    } else if st.fn_stage == FnHeadStage::SawDeclaratorName
                        && !st.after_coloncolon
                        && !st.after_paste
                        && !st.prev_was_operator
                    {
                        st.fn_stage = FnHeadStage::InParams;
                        paren_depth = 1;
                        st.prev_was_operator = false;
                        st.prev_was_noexcept = false;
                        st.after_coloncolon = false;
                        st.after_paste = false;
                        k += 1;
                    } else if st.fn_stage == FnHeadStage::AfterParams && st.prev_was_noexcept {
                        st.prev_was_noexcept = false;
                        st.after_paste = false;
                        if let Some(end) = skip_balanced_canon_parens(toks, k) {
                            k = end;
                        } else {
                            st.taint();
                            k += 1;
                        }
                    } else {
                        // Parenthesized declarator (`int (n) {}`), bare `()`,
                        // single-token head (`head () {}`), or unexpected `(`.
                        st.taint();
                        if let Some(end) = skip_balanced_canon_parens(toks, k) {
                            k = end;
                        } else {
                            k += 1;
                        }
                    }
                }
                CanonTok::Punct(Punct::LSquare) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.after_paste = false;
                    if st.prev_was_operator
                        && matches!(toks.get(k + 1), Some(CanonTok::Punct(Punct::RSquare)))
                    {
                        st.prev_was_operator = false;
                        st.prev_was_noexcept = false;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                        k += 2;
                    } else {
                        st.taint();
                        k += 1;
                    }
                }
                CanonTok::Punct(Punct::Equal) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                        st.prev_was_noexcept = false;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::Arrow) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                        st.prev_was_noexcept = false;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                    } else if st.fn_stage == FnHeadStage::AfterParams {
                        st.fn_stage = FnHeadStage::AfterTrailingArrow;
                        st.prev_was_noexcept = false;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::ColonColon) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    st.prev_was_operator = false;
                    st.after_paste = false;
                    if st.is_ns_head
                        || matches!(
                            st.fn_stage,
                            FnHeadStage::Start
                                | FnHeadStage::SawSpec
                                | FnHeadStage::SawDeclaratorName
                                | FnHeadStage::AfterTrailingArrow
                        )
                    {
                        st.after_coloncolon = true;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::Less) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.is_ns_head = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                    } else if st.expect_template_angles
                        || matches!(
                            st.fn_stage,
                            FnHeadStage::SawSpec
                                | FnHeadStage::SawDeclaratorName
                                | FnHeadStage::AfterTrailingArrow
                        )
                    {
                        angle_depth = 1;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::Star | Punct::Amp | Punct::AmpAmp) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.is_ns_head = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    st.after_coloncolon = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                    } else if matches!(
                        st.fn_stage,
                        FnHeadStage::SawSpec
                            | FnHeadStage::AfterParams
                            | FnHeadStage::AfterTrailingArrow
                    ) {
                        // Pointer/reference in return type or ref-qualifier after params.
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::Tilde) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.is_ns_head = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                    } else if st.after_coloncolon && st.fn_stage == FnHeadStage::SawDeclaratorName {
                        // Keep `after_coloncolon = true` so the destructor name
                        // immediately after `:: ~` remains in `SawDeclaratorName`.
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(Punct::HashHash) if allow_paste_in_name => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.is_ns_head = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    if matches!(st.fn_stage, FnHeadStage::SawSpec | FnHeadStage::SawDeclaratorName)
                    {
                        st.after_paste = true;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Punct(_) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.after_paste = false;
                    if st.prev_was_operator {
                        st.prev_was_operator = false;
                        st.prev_was_noexcept = false;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                        st.after_coloncolon = false;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Ident(id) if !def.params.contains(id) => {
                    let s = interner.as_str(*id);
                    let is_known_macro = is_fixed_builtin_macro(s)
                        || is_context_sensitive_builtin(s)
                        || self
                            .entries
                            .get(id)
                            .is_some_and(|ce| ce.has_def() || ce.cmdline || ce.tested);
                    if is_known_macro {
                        if let Some((is_func_like, ceff)) = resolve_callee(*id) {
                            let (is_call, next_k, args_clean) = if is_func_like {
                                if matches!(toks.get(k + 1), Some(CanonTok::Punct(Punct::LParen))) {
                                    if let Some(end) = skip_balanced_canon_parens(toks, k + 1) {
                                        let clean = self.nested_call_args_clean(
                                            interner,
                                            &def.params,
                                            &toks[k + 2..end - 1],
                                        );
                                        (true, end, clean)
                                    } else {
                                        (false, k + 1, false)
                                    }
                                } else {
                                    (false, k + 1, false)
                                }
                            } else {
                                (true, k + 1, true)
                            };
                            if is_call && args_clean {
                                match ceff {
                                    BoundaryEffect::Transparent => {}
                                    BoundaryEffect::EndsAtBoundary => {
                                        saw_non_transparent = true;
                                        let clean_start = st.fn_stage == FnHeadStage::Start
                                            && !st.saw_type_spec
                                            && !st.head_tainted
                                            && !st.is_ns_head
                                            && st.extern_stage == 0
                                            && !st.expect_template_angles;
                                        if clean_start {
                                            at_boundary = true;
                                            st.reset();
                                        } else {
                                            at_boundary = false;
                                            st.taint();
                                        }
                                    }
                                    BoundaryEffect::PreservesBoundary
                                    | BoundaryEffect::NonBoundary => {
                                        saw_non_transparent = true;
                                        at_boundary = false;
                                        st.taint();
                                    }
                                }
                            } else {
                                saw_non_transparent = true;
                                at_boundary = false;
                                st.taint();
                            }
                            k = next_k;
                            continue;
                        }
                        // Unresolved/opaque macro at top level before `{`: fail closed.
                        saw_non_transparent = true;
                        at_boundary = false;
                        st.taint();
                        k += 1;
                        continue;
                    }

                    saw_non_transparent = true;
                    at_boundary = false;
                    st.prev_was_noexcept = false;
                    if s == "template" && st.fn_stage == FnHeadStage::Start && !st.saw_type_spec {
                        st.expect_template_angles = true;
                        st.ns_prefix_ok = false;
                        st.extern_stage = 0;
                        st.after_paste = false;
                        k += 1;
                    } else if s == "namespace"
                        && st.fn_stage == FnHeadStage::Start
                        && !st.saw_type_spec
                        && !st.head_tainted
                        && st.ns_prefix_ok
                    {
                        st.is_ns_head = true;
                        st.fn_stage = FnHeadStage::Invalid;
                        st.extern_stage = 0;
                        st.after_paste = false;
                        k += 1;
                    } else if s == "extern"
                        && st.fn_stage == FnHeadStage::Start
                        && !st.saw_type_spec
                    {
                        st.extern_stage = 1;
                        st.ns_prefix_ok = false;
                        st.after_paste = false;
                        k += 1;
                    } else if is_type_def_keyword(s) || is_decl_head_hazard_keyword(s) {
                        if is_paren_type_spec_keyword(s)
                            && matches!(
                                st.fn_stage,
                                FnHeadStage::Start
                                    | FnHeadStage::SawSpec
                                    | FnHeadStage::AfterTrailingArrow
                            )
                            && matches!(toks.get(k + 1), Some(CanonTok::Punct(Punct::LParen)))
                            && let Some(end) = skip_balanced_canon_parens(toks, k + 1)
                        {
                            st.ns_prefix_ok = false;
                            st.is_ns_head = false;
                            st.extern_stage = 0;
                            st.saw_type_spec = true;
                            if st.fn_stage == FnHeadStage::Start {
                                st.fn_stage = FnHeadStage::SawSpec;
                            }
                            st.after_coloncolon = false;
                            st.after_paste = false;
                            k = end;
                        } else {
                            st.taint();
                            k += 1;
                        }
                    } else if s == "operator" {
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                        st.after_paste = false;
                        if matches!(
                            st.fn_stage,
                            FnHeadStage::Start
                                | FnHeadStage::SawSpec
                                | FnHeadStage::SawDeclaratorName
                        ) {
                            st.fn_stage = FnHeadStage::SawDeclaratorName;
                            st.prev_was_operator = true;
                            st.after_coloncolon = false;
                        } else {
                            st.taint();
                        }
                        k += 1;
                    } else if s == "noexcept" && st.fn_stage == FnHeadStage::AfterParams {
                        st.prev_was_noexcept = true;
                        st.after_paste = false;
                        k += 1;
                    } else if st.fn_stage == FnHeadStage::AfterParams && is_fn_trailing_keyword(s) {
                        st.after_paste = false;
                        k += 1;
                    } else if is_decl_spec_qualifier(s) {
                        if s != "inline" {
                            st.ns_prefix_ok = false;
                        }
                        st.extern_stage = 0;
                        st.after_paste = false;
                        if st.is_ns_head && s == "inline" {
                            // `namespace a::inline b { ... }`
                        } else if matches!(
                            st.fn_stage,
                            FnHeadStage::Start
                                | FnHeadStage::SawSpec
                                | FnHeadStage::AfterTrailingArrow
                        ) {
                            st.after_coloncolon = false;
                        } else {
                            st.taint();
                        }
                        k += 1;
                    } else if is_builtin_type_keyword(s) {
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.extern_stage = 0;
                        st.after_coloncolon = false;
                        st.after_paste = false;
                        if st.prev_was_operator {
                            st.prev_was_operator = false;
                        } else if matches!(st.fn_stage, FnHeadStage::Start | FnHeadStage::SawSpec) {
                            st.saw_type_spec = true;
                            st.fn_stage = FnHeadStage::SawSpec;
                        } else if st.fn_stage == FnHeadStage::AfterTrailingArrow {
                            // Allowed in trailing return type.
                        } else {
                            st.taint();
                        }
                        k += 1;
                    } else {
                        st.ns_prefix_ok = false;
                        st.extern_stage = 0;
                        if st.is_ns_head {
                            st.after_coloncolon = false;
                            st.after_paste = false;
                        } else if st.prev_was_operator {
                            st.prev_was_operator = false;
                            st.after_paste = false;
                        } else if st.fn_stage == FnHeadStage::Start {
                            st.saw_type_spec = true;
                            st.fn_stage = FnHeadStage::SawSpec;
                            st.after_coloncolon = false;
                            st.after_paste = false;
                        } else if st.fn_stage == FnHeadStage::SawSpec {
                            if st.after_coloncolon || st.after_paste {
                                st.after_coloncolon = false;
                                st.after_paste = false;
                            } else {
                                st.fn_stage = FnHeadStage::SawDeclaratorName;
                            }
                        } else if st.fn_stage == FnHeadStage::SawDeclaratorName {
                            if st.after_coloncolon || st.after_paste {
                                st.after_coloncolon = false;
                                st.after_paste = false;
                            } else {
                                // Only a parameter list `(` directly after the
                                // declarator name (or `::`/`##` continuation)
                                // may open `InParams`; trailing identifiers
                                // (`alignas`, `asm`, `__VA_OPT__`, etc.) taint.
                                st.taint();
                            }
                        } else if st.fn_stage == FnHeadStage::AfterTrailingArrow {
                            st.after_coloncolon = false;
                            st.after_paste = false;
                        } else {
                            st.taint();
                        }
                        k += 1;
                    }
                }
                CanonTok::Ident(_) => {
                    // Macro parameter at top level.
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.ns_prefix_ok = false;
                    st.extern_stage = 0;
                    st.prev_was_noexcept = false;
                    if st.is_ns_head {
                        st.after_coloncolon = false;
                        st.after_paste = false;
                    } else if st.prev_was_operator {
                        st.prev_was_operator = false;
                        st.after_paste = false;
                    } else if st.fn_stage == FnHeadStage::Start {
                        st.saw_type_spec = true;
                        st.fn_stage = FnHeadStage::SawSpec;
                        st.after_coloncolon = false;
                        st.after_paste = false;
                    } else if st.fn_stage == FnHeadStage::SawSpec {
                        if st.after_coloncolon || st.after_paste {
                            st.after_coloncolon = false;
                            st.after_paste = false;
                        } else {
                            st.fn_stage = FnHeadStage::SawDeclaratorName;
                        }
                    } else if st.fn_stage == FnHeadStage::SawDeclaratorName {
                        if st.after_coloncolon || st.after_paste {
                            st.after_coloncolon = false;
                            st.after_paste = false;
                        } else {
                            st.taint();
                        }
                    } else if st.fn_stage == FnHeadStage::AfterTrailingArrow {
                        st.after_coloncolon = false;
                        st.after_paste = false;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::Other(lit) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.after_paste = false;
                    if st.extern_stage == 1 && lit.starts_with('"') {
                        st.extern_stage = 2;
                        st.ns_prefix_ok = false;
                        st.is_ns_head = false;
                        st.prev_was_noexcept = false;
                        st.prev_was_operator = false;
                    } else {
                        st.taint();
                    }
                    k += 1;
                }
                CanonTok::PpNumber(_) => {
                    saw_non_transparent = true;
                    at_boundary = false;
                    st.taint();
                    k += 1;
                }
            }
        }

        if !saw_non_transparent {
            if saw_unmatched_rbrace {
                BoundaryEffect::PreservesBoundary
            } else {
                BoundaryEffect::Transparent
            }
        } else if at_boundary
            && (allow_unbalanced || brace_depth == 0)
            && paren_depth == 0
            && angle_depth == 0
            && body_paren_brace_depths.is_empty()
        {
            BoundaryEffect::EndsAtBoundary
        } else {
            BoundaryEffect::NonBoundary
        }
    }

    fn compute_fixed_braces(
        &self,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> Option<(i32, i32)> {
        let e = self.entries.get(&sym)?;
        if !e.user_def
            || e.has_differing_defs
            || e.platform_def
            || e.is_effective_open()
            || e.any_func_like
            || e.unstable
            || e.paste_star
        {
            return None;
        }
        let def = e.first_canon.as_ref()?;
        if !visiting.insert(sym) {
            return None;
        }
        let mut delta = 0i32;
        let mut min_d = 0i32;
        for tok in &def.tokens {
            match tok {
                CanonTok::Punct(Punct::LBrace) => delta += 1,
                CanonTok::Punct(Punct::RBrace) => {
                    delta -= 1;
                    min_d = min_d.min(delta);
                }
                CanonTok::Ident(id) if self.entries.get(id).is_some_and(NameEntry::has_def) => {
                    let Some((cd, cm)) = self.compute_fixed_braces(*id, visiting) else {
                        visiting.remove(&sym);
                        return None;
                    };
                    min_d = min_d.min(delta + cm);
                    delta += cd;
                }
                _ => {}
            }
        }
        visiting.remove(&sym);
        Some((delta, min_d))
    }

    fn is_unstable(&self, sym: Symbol) -> bool {
        self.all_unstable || self.entries.get(&sym).is_some_and(|e| e.unstable)
    }

    fn unstable_witness(&self, sym: Symbol) -> Option<CondWitness> {
        self.entries.get(&sym).and_then(|e| e.unstable_witness).or(self.all_unstable_witness)
    }
}

/// Kind of inclusion directive encountered during raw lexing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IncDirKind {
    Include,
    IncludeNext,
    Import,
    Embed,
}

/// Normalized token in a `#if`/`#elif` controlling condition for Rule 3
/// paired-chain comparison (WP-5274).
#[derive(Clone, PartialEq, Eq)]
enum NormTok {
    Ident(Symbol),
    Punct(Punct),
    PpNumber(String),
    Other(String),
}

/// Canonical normalized conditional arm condition for Rule 3 paired-chain
/// matching (`#ifdef X` <-> `#if defined(X)` <-> `#if defined X`, etc.).
#[derive(Clone, PartialEq, Eq)]
enum NormArmCond {
    Expr { tokens: Vec<NormTok>, deps: Vec<Symbol>, has_context_sensitive: bool },
    Else,
}

/// A `W(...)` call inside a `#if` / `#elif` expression deferred until Pass 1
/// finishes so certified single-definition feature-test wrappers can exempt
/// their operand identifiers from A3' definedness tests (WP-5274).
struct CondWrapperCall {
    wrapper: Symbol,
    arity: usize,
    arg_idents: Vec<Symbol>,
    /// `(instance_base, directive_hash)` for live instances (`None` for skipped headers).
    live_site: Option<(Loc, Loc)>,
    /// Canonical key for skipped headers (`None` for live instances).
    skipped_key: Option<SkippedTargetKey>,
}

/// Canonical per-arm signature of a certified paired linkage/scope opener or
/// closer macro (`(instance_base, cond_arm_path, brace_count)` sorted by
/// `(instance_base, cond_arm_path)`), plus all its `#define` sites for TU-order
/// verification before use sites.
#[derive(Clone)]
struct PairedMacroSig {
    arms: Vec<(Loc, CondArmPath, usize)>,
    def_sites: Vec<(Loc, Loc)>,
    /// Opener and matching closer symbols sharing `arms`, so any live or
    /// skipped `#include` macro op on them between opener and closer taints
    /// the pending pair (WP-5386).
    paired_syms: Vec<Symbol>,
    /// Complete set of canonical external-macro names assumed head-neutral
    /// under A5 by any nested helper macro (WP-5278).
    a5_deps: A5Deps,
    /// True iff any arm referenced a head-neutral helper macro.
    uses_helper: bool,
    /// True iff every trailing helper after the last `}` (or in a 0-brace arm)
    /// is proved zero-C++-tokens (boundary-preserving for R4 H3).
    boundary_preserving: bool,
}

/// Token/directive events collected during Pass 1 for a single user instance.
enum ScanEvent {
    Cond {
        hash: Loc,
        cond_ix: CondIx,
        clean: bool,
    },
    Include {
        hash: Loc,
        kind: IncDirKind,
        is_header_name: bool,
        operand_idents: Vec<Symbol>,
    },
    MacroOp {
        hash: Loc,
        sym: Symbol,
        is_define: bool,
    },
    InertDir {
        hash: Loc,
    },
    NonInertDir {
        hash: Loc,
    },
    Ident {
        span: Span,
        sym: Symbol,
    },
    Punct {
        punct: Punct,
        lo: Loc,
        hi: Loc,
    },
    StringTok {
        pragma_inert: bool,
        linkage: bool,
    },
    /// Preprocessing number (paste-safe LHS or RHS literal for Rule P).
    PpNumber(Span),
    /// Character literal (paste-safe RHS literal, NOT an LHS pp-number).
    CharLit,
    OtherTok,
    LexError {
        at: Loc,
    },
}

/// One `#define` or `#undef` recorded during Pass 1 (for Rule E provably-dead
/// prior instance exclusion).
#[derive(Clone, Copy)]
struct RawMacroOp {
    hash: Loc,
    sym: Symbol,
    is_define: bool,
    guard_only_cond: Option<CondIx>,
    in_other_cond: bool,
}

/// Finalized `#define` or `#undef` recorded on an `InstanceScan`.
#[derive(Clone, Copy)]
struct MacroOp {
    hash: Loc,
    sym: Symbol,
    is_define: bool,
    /// Outside every conditional except this instance's `sound_guard_opener`.
    unconditional: bool,
}

/// Tracks whether a file instance is wrapped end-to-end by a single top-level
/// `NotTaken` `#ifndef G` or `#if !defined(G)` group (no `#else`/`#elif`, no
/// tokens or other directives outside the group).
#[derive(Clone, Copy, PartialEq, Eq)]
enum WholeFileDeadGuard {
    Start,
    Open(Symbol),
    Closed(Symbol),
    Invalid,
}

/// Temporary Pass-1 scan output for one user file instance.
struct RawInstance {
    base: Loc,
    in_prefix: bool,
    row_mismatch: bool,
    /// Top-level (`cond_stack` empty) candidate include guard `(opener, macro)`.
    top_guard_candidate: Option<(CondIx, Symbol)>,
    /// Hash location of the first `#define` of `top_guard_candidate`'s macro
    /// standing directly inside the guard's opening group (not nested inside
    /// any inner conditional).
    direct_guard_define_hash: Option<Loc>,
    /// Enclosing live non-guard conditional chain openers on this instance's
    /// include stack.
    enclosing_non_guard_chains: Vec<CondIx>,
    /// Hash location of the first `#pragma once` outside every conditional in
    /// this file.
    unconditional_pragma_once_hash: Option<Loc>,
    /// If this entire instance is wrapped end-to-end by a single `NotTaken`
    /// `#ifndef G` / `#if !defined(G)` group, `Some(G)`.
    dead_ifndef_guard: Option<Symbol>,
    /// `#define` / `#undef` directives in source order.
    macro_ops: Vec<RawMacroOp>,
    /// Normalized arm conditions aligned 1-to-1 with `ScanEvent::Cond` in `events`.
    cond_norms: Vec<Option<NormArmCond>>,
    events: Vec<ScanEvent>,
}

/// Confirmed empty, unused include guard whose controlling macro fails strict
/// A4 stability solely because its direct `#define` stands inside live
/// enclosing non-guard conditional(s) whose non-taken sibling arms carry
/// admissible, conflict-free `A6Deps` (Rule E under A6, WP-5391).
#[derive(Clone, Debug)]
struct A6SoundGuard {
    opener: CondIx,
    define_hash: Loc,
    deps: A6Deps,
}

/// Finalized query-time facts for one user file instance.
#[allow(clippy::struct_excessive_bools)]
struct InstanceScan {
    /// True if `pp.conds()` rows did not match re-lexed conditional directives.
    row_mismatch: bool,
    /// R1 + R2 + R3 hazards, sorted by `at` (strictly before `query_at`).
    hazards: Vec<Hazard>,
    /// Hazards from unterminated conditional chains (no `#endif` in this
    /// instance), sorted by opener `at`; active for every `at > h.at`
    /// regardless of any `outer` floor.
    unterminated: Vec<Hazard>,
    /// All directive locations in source order (for H1).
    dirs: Vec<DirLoc>,
    /// Conditional rows in source order (for H2).
    cond_rows: Vec<CondRowRecord>,
    /// Fast lookup from `CondIx` to `boundary_ok` (for H2 chain walks).
    cond_boundary: FxHashMap<CondIx, bool>,
    /// When `cond_boundary[c]` is `false` solely because of a non-live
    /// conditional arm, maps `c` to the `A6Deps` required to waive it under A6
    /// (for H2 under A6, WP-5282).
    cond_boundary_a6: FxHashMap<CondIx, A6Deps>,
    /// Closed conditional chains `(opener_hash, endif_hash)` in this instance.
    closed_chains: Vec<ClosedChain>,
    /// All macro mentions in running text in source order (for H3).
    mentions: Vec<MentionRecord>,
    /// Entered non-TU-system child inclusions in source order (for H4).
    entered_children: Vec<EnteredChild>,
    /// Hash locations of entered TU-scope system headers in source order
    /// (for Rule E provably-dead intervening-header fail-closed checks).
    entered_sys_children: Vec<Loc>,
    /// Guard- or once-skipped `#include` directives in source order (for H4).
    skipped_guard_children: Vec<(Loc, Option<FileId>)>,
    /// Whether this instance's effective last running-text token is a
    /// declaration boundary (`;`, `}`, `EndsAtBoundary`, or none).
    ends_at_boundary: bool,
    /// Whether this instance's LIVE running text ends at a declaration boundary
    /// (for H4 and prefix checks under A6 when a non-live arm broke
    /// `ends_at_boundary`, WP-5282).
    live_ends_at_boundary: bool,
    /// Complete `A6Deps` required when `live_ends_at_boundary && !ends_at_boundary`.
    live_boundary_a6_deps: A6Deps,
    /// Top-level raw brace balance (for live `#include` inside a conditional arm).
    top_brace_depth: i32,
    top_brace_min: i32,
    /// True if top-level live text had any `Hot` mention without a fixed brace delta.
    has_opaque_top_hot: bool,
    /// Opener of this instance's sound include guard (confirmed under A4,
    /// Fixed controlling macro, direct `#define` in the guard group; Rule E1).
    sound_guard_opener: Option<CondIx>,
    /// Earliest shield point `σ` in this instance: `#define G` of a sound
    /// guard, or `#pragma once` outside every conditional (Rule E2/E3).
    shield_at: Option<Loc>,
    /// A6-observed fallback include guard when strict `sound_guard_opener` is
    /// absent solely due to live enclosing non-guard conditional(s) (WP-5391).
    a6_sound_guard: Option<A6SoundGuard>,
    /// Controlling macro `G` if this entire instance is a `NotTaken` whole-file
    /// `#ifndef G` / `#if !defined(G)` group (Rule E provably-dead exclusion).
    dead_ifndef_guard: Option<Symbol>,
    /// `#define` / `#undef` directives in source order (Rule E provably-dead check).
    macro_ops: Vec<MacroOp>,
    /// All macro symbols `#define`'d or `#undef`'d anywhere in this instance or
    /// its entered/certified-skipped children (for Rule 3 paired-chain invariance).
    all_macro_ops: FxHashSet<Symbol>,
    /// True if this instance (or a transitive child) contained an uncertified
    /// skipped `#include` or guard-skipped include whose macro effects are opaque.
    has_opaque_macro_effect: bool,
    /// Certification assumptions recorded at directive/include/mention sites in
    /// source order (WP-5271, WP-5274).
    assumptions: Vec<(Loc, PlacementAssumptions)>,
    /// Union of all certification assumptions relied upon anywhere in this
    /// instance and its entered children (WP-5271, WP-5274).
    all_assumptions: PlacementAssumptions,
    /// Guard-arm A6 receipts for observed conditional feature-test/0 wrappers
    /// relied upon at conditional or mention sites in source order (WP-5380).
    observed_ft_a6: Vec<(Loc, A6Deps)>,
    /// Union of `observed_ft_a6` across this instance (for guard-skipped re-entry).
    all_observed_ft_a6: A6Deps,
}

impl InstanceScan {
    #[cfg(test)]
    fn first_hazard_in(&self, lo: Loc, at: Loc) -> Option<Hazard> {
        let default_opts = PlacementOptions::off();
        self.check_hazards_in_exempt(lo, at, &[], &default_opts).err()
    }

    fn try_waive_hazard(
        h: &Hazard,
        at: Loc,
        exempt_locs: &[Loc],
        options: &PlacementOptions,
        ev: &mut Step7Evidence,
    ) -> bool {
        if exempt_locs.contains(&h.at) || h.cancelled_after.is_some_and(|until| until < at) {
            return true;
        }
        // An admitted A5 route already covers this hazard, except that when A6
        // is enabled and the standalone A5 route is `Unknown`, an exact
        // combined A5+A6 proof (`Known` names + non-empty `Known` arms admitted
        // by `options`; WP-5295, WP-5317, WP-5325) or a conflict-free pure A6
        // proof (non-empty `Known` arms needing zero A5 assumptions; WP-5392)
        // closes it without leaving A5 `Unknown`.
        let cancellation = h
            .cancelled_after_a5
            .as_ref()
            .filter(|(until, _)| *until < at)
            .map(|(_, deps)| deps.as_ref());
        let a5_route = cancellation
            .into_iter()
            .chain(h.waived_by_a5.as_deref())
            .filter(|deps| a5_policy_admits(options, deps))
            .min_by_key(|deps| {
                options.a6_observed_configurations && matches!(deps, A5Deps::Unknown(_, _))
            });
        if options.a6_observed_configurations && matches!(a5_route, Some(A5Deps::Unknown(_, _))) {
            if let Some(pair) = &h.waived_by_a5_and_a6 {
                let (a5_deps, a6_deps) = pair.as_ref();
                if matches!(a5_deps, A5Deps::Known(..))
                    && !matches!(
                        a5_deps,
                        A5Deps::Known(_, Some(arms)) if !arms.is_exact_known()
                    )
                    && a6_deps.is_exact_known()
                    && a5_policy_admits(options, a5_deps)
                {
                    ev.record_a5(a5_deps, options);
                    ev.record_a6(a6_deps);
                    return true;
                }
            }
            if let Some(deps) = &h.waived_by_a6
                && deps.is_exact_known()
            {
                ev.record_a6(deps);
                return true;
            }
        }
        if let Some(deps) = a5_route {
            ev.record_a5(deps, options);
            return true;
        }
        if options.a6_observed_configurations {
            if let Some(deps) = &h.waived_by_a6
                && deps.is_admissible()
            {
                ev.record_a6(deps);
                return true;
            }
            if let Some(pair) = &h.waived_by_a5_and_a6 {
                let (a5_deps, a6_deps) = pair.as_ref();
                if a6_deps.is_admissible() && a5_policy_admits(options, a5_deps) {
                    ev.record_a5(a5_deps, options);
                    ev.record_a6(a6_deps);
                    return true;
                }
            }
        }
        false
    }

    fn check_hazards_in_exempt(
        &self,
        lo: Loc,
        at: Loc,
        exempt_locs: &[Loc],
        options: &PlacementOptions,
    ) -> Result<Step7Evidence, Hazard> {
        if self.row_mismatch {
            return Err(Hazard::new(Loc::INVALID, None, HazardCause::Other));
        }
        let mut ev = Step7Evidence::default();
        let mut unterm: Option<&Hazard> = None;
        for h in self.unterminated.iter().take_while(|h| h.at < at) {
            if Self::try_waive_hazard(h, at, exempt_locs, options, &mut ev) {
                continue;
            }
            unterm = Some(h);
            break;
        }
        let start = self.hazards.partition_point(|h| h.at < lo);
        let mut ordinary: Option<&Hazard> = None;
        for h in self.hazards[start..].iter().take_while(|h| h.at < at) {
            if Self::try_waive_hazard(h, at, exempt_locs, options, &mut ev) {
                continue;
            }
            ordinary = Some(h);
            break;
        }
        match (unterm, ordinary) {
            (Some(u), Some(o)) => Err(if o.at <= u.at { o.clone() } else { u.clone() }),
            (Some(h), None) | (None, Some(h)) => Err(h.clone()),
            (None, None) => Ok(ev),
        }
    }

    /// Summarizes all uncancelled hazards in this child instance into at most
    /// one merged hazard per waiver category (Hard, A5-only,
    /// A5-Unknown-or-Both, A6-only, three `Either` A5-or-A6 buckets, and
    /// A5-and-A6), sorted by each bucket's earliest original `at` so A5, A6,
    /// and A5+A6 compose losslessly across included headers (WP-5278, WP-5282,
    /// WP-5392).
    ///
    /// `Either` hazards are partitioned into three buckets so sibling hazards
    /// cannot taint exact A5 macro names or exact pure-A6 receipts:
    /// 1. `Known` A5 (`either_known`);
    /// 2. `Unknown` A5 + exact conflict-free `Known` A6 (`either_unknown_exact_a6`);
    /// 3. `Unknown` A5 + inexact admissible A6 (`either_unknown_inexact_a6`;
    ///    hazards with missing or conflicting A6 stay in `a5_only` /
    ///    `a5_unknown_or_both`).
    ///
    /// Because `either_known` is separated from the `Unknown`-A5 buckets, with
    /// A6 OFF and an `Allowlist`, the first refusal witness now names the
    /// earliest `Unknown`-A5 hazard that actually refuses rather than an
    /// earlier `Known`-A5 hazard that was waived by the allowlist.
    #[allow(clippy::too_many_lines)]
    fn summarize_uncancelled_hazards(
        &self,
        any_unread_skipped_include: bool,
    ) -> Vec<(Loc, Hazard)> {
        fn merge_either<'a>(
            slot: &mut Option<(&'a Hazard, A5Deps, A6Deps)>,
            h: &'a Hazard,
            d5: &A5Deps,
            d6: &A6Deps,
        ) {
            let entry = slot.get_or_insert((h, A5Deps::None, A6Deps::None));
            entry.1.merge(d5);
            entry.2.merge(d6);
        }

        let mut hard: Option<&Hazard> = None;
        let mut a5_only: Option<(&Hazard, A5Deps)> = None;
        let mut a5_unknown_or_both: Option<(&Hazard, A5Deps, A5Deps, A6Deps)> = None;
        let mut a6_only: Option<(&Hazard, A6Deps)> = None;
        let mut either_known: Option<(&Hazard, A5Deps, A6Deps)> = None;
        let mut either_unknown_exact_a6: Option<(&Hazard, A5Deps, A6Deps)> = None;
        let mut either_unknown_inexact_a6: Option<(&Hazard, A5Deps, A6Deps)> = None;
        let mut both: Option<(&Hazard, A5Deps, A6Deps)> = None;

        for h in &self.hazards {
            if h.cancelled_after.is_some() {
                continue;
            }
            let a5_opt: Option<&A5Deps> = if any_unread_skipped_include {
                None
            } else {
                h.waived_by_a5
                    .as_deref()
                    .or_else(|| h.cancelled_after_a5.as_ref().map(|(_, d)| d.as_ref()))
            };
            let a6_opt: Option<&A6Deps> = h.waived_by_a6.as_deref().filter(|d| d.is_admissible());
            let both_opt = h.waived_by_a5_and_a6.as_deref().filter(|(_, d6)| d6.is_admissible());
            match (a5_opt, a6_opt, both_opt) {
                (Some(d5_unk @ A5Deps::Unknown(_, _)), Some(d6), _) if d6.is_exact_known() => {
                    merge_either(&mut either_unknown_exact_a6, h, d5_unk, d6);
                }
                (Some(d5_unk @ A5Deps::Unknown(_, _)), Some(d6), _) => {
                    merge_either(&mut either_unknown_inexact_a6, h, d5_unk, d6);
                }
                (Some(d5), Some(d6), _) => merge_either(&mut either_known, h, d5, d6),
                (Some(d5_unk @ A5Deps::Unknown(_, _)), None, Some((d5, d6)))
                    if matches!(d5, A5Deps::Known(..))
                        && !matches!(
                            d5,
                            A5Deps::Known(_, Some(arms)) if !arms.is_exact_known()
                        )
                        && d6.is_exact_known() =>
                {
                    let entry = a5_unknown_or_both.get_or_insert((
                        h,
                        A5Deps::None,
                        A5Deps::None,
                        A6Deps::None,
                    ));
                    entry.1.merge(d5_unk);
                    entry.2.merge(d5);
                    entry.3.merge(d6);
                }
                (Some(d5), None, _) => {
                    let entry = a5_only.get_or_insert((h, A5Deps::None));
                    entry.1.merge(d5);
                }
                (None, Some(d6), _) => {
                    let entry = a6_only.get_or_insert((h, A6Deps::None));
                    entry.1.merge(d6);
                }
                (None, None, Some((d5, d6))) => {
                    let entry = both.get_or_insert((h, A5Deps::None, A6Deps::None));
                    entry.1.merge(d5);
                    entry.2.merge(d6);
                }
                (None, None, None) => {
                    hard.get_or_insert(h);
                }
            }
        }

        let mut out: Vec<(Loc, Hazard)> = Vec::new();
        if let Some(h) = hard {
            let any_live_conflict = self.hazards.iter().any(|x| {
                x.cancelled_after.is_none()
                    && x.waived_by_a5.is_none()
                    && x.waived_by_a6.is_none()
                    && x.waived_by_a5_and_a6.is_none()
                    && x.a6_live_conflict
            });
            out.push((
                h.at,
                Hazard::new(h.at, h.witness, h.cause)
                    .with_a6_live_conflict(h.a6_live_conflict || any_live_conflict),
            ));
        }
        if let Some((h, d5)) = a5_only {
            out.push((h.at, Hazard::a5_waivable(h.at, h.witness, h.cause, d5)));
        }
        if let Some((h, d5_unk, d5, d6)) = a5_unknown_or_both {
            out.push((
                h.at,
                Hazard::a5_waivable(h.at, h.witness, h.cause, d5_unk)
                    .with_a5_and_a6(Some((d5, d6))),
            ));
        }
        if let Some((h, d6)) = a6_only {
            out.push((h.at, Hazard::a6_waivable(h.at, h.witness, h.cause, d6)));
        }
        for (h, d5, d6) in
            [either_known, either_unknown_exact_a6, either_unknown_inexact_a6].into_iter().flatten()
        {
            out.push((h.at, Hazard::a5_waivable(h.at, h.witness, h.cause, d5).with_a6(Some(d6))));
        }
        if let Some((h, d5, d6)) = both {
            out.push((h.at, Hazard::a5_and_a6_waivable(h.at, h.witness, h.cause, d5, d6)));
        }
        out.sort_by_key(|(orig_at, _)| *orig_at);
        out
    }

    fn assumptions_in(&self, lo: Loc, at: Loc) -> PlacementAssumptions {
        let start = self.assumptions.partition_point(|&(loc, _)| loc < lo);
        let mut out = PlacementAssumptions::NONE;
        for &(loc, a) in &self.assumptions[start..] {
            if loc >= at {
                break;
            }
            out.insert(a);
        }
        out
    }

    fn observed_ft_a6_in(&self, lo: Loc, at: Loc) -> A6Deps {
        let start = self.observed_ft_a6.partition_point(|(loc, _)| *loc < lo);
        let mut out = A6Deps::None;
        for (loc, deps) in &self.observed_ft_a6[start..] {
            if *loc >= at {
                break;
            }
            out.merge(deps);
        }
        out
    }

    fn is_inside_closed_chain_in(&self, loc: Loc, g_lo: Loc, g_hi: Loc) -> bool {
        self.closed_chains.iter().any(|c| {
            g_lo <= c.opener_hash
                && c.opener_hash < loc
                && loc < c.endif_hash
                && c.endif_hash < g_hi
        })
    }
}

/// One user file instance queued for Pass-1 lexing.
struct ScanTarget {
    file: FileId,
    base: Loc,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_non_guard_chains: Vec<CondIx>,
    enclosing_guard: Option<CondIx>,
}

/// Skipped `#include` queued during Pass 1 for discovery once all live user
/// instances have recorded their candidate include guards.
struct PendingSkippedInc {
    includer_file: FileId,
    hash: Loc,
    parsed_hdr: Option<(String, bool)>,
    ng: Option<CondWitness>,
    outer_non_live: Option<CondWitness>,
}

/// Pass-1 deferred guard and `#if`-expression records resolved once the whole
/// unit's definitions have been collected.
#[derive(Default)]
struct Pass1Deferred {
    /// Candidate include guards `(opener, guard_macro_sym)`.
    guard_candidates: Vec<(CondIx, Symbol)>,
    /// Definitions / undefs inside a candidate guard without an enclosing
    /// non-guard conditional `(sym, guard_opener)`.
    defs_in_candidate_guard: Vec<(Symbol, CondIx)>,
    /// Written identifiers retained for the debug subset oracle only:
    /// non-guards, skipped headers, and as-yet unconfirmed guards.
    bare_if_idents: Vec<(Symbol, CondWitness)>,
    skipped_bare_if_idents: Vec<(Symbol, Option<CondWitness>)>,
    guard_if_idents: Vec<(CondIx, Symbol, CondWitness)>,
    /// Deferred `W(...)` calls in `#if`/`#elif` expressions (Rule 2 feature-test
    /// wrapper exemption, WP-5274).
    wrapper_calls: Vec<CondWrapperCall>,
    /// Live instance `(base, hash)` sites where a direct feature-test operator
    /// (`__has_cpp_attribute(...)`, etc.) exempted an operand identifier.
    direct_ft_sites: Vec<(Loc, Loc)>,
    /// Skipped header keys where a direct or wrapped feature-test operator
    /// exempted an operand identifier.
    skipped_ft_keys: FxHashSet<SkippedTargetKey>,
    /// Skipped non-`#embed` `#include`/`#include_next`/`#import` sites
    /// `(parent_base, hash, outer_non_live_arm)` in user instances (for Rule E
    /// and A6 waived-site attribution).
    skipped_inc_sites: Vec<(Loc, Loc, Option<CondWitness>)>,
    /// Skipped `#include` sites queued during Pass 1 for discovery once all
    /// live user instances have recorded their candidate include guards.
    skipped_inc_to_discover: Vec<PendingSkippedInc>,
    /// Every non-`defined` identifier appearing in any conditional directive
    /// (`#if`/`#ifdef`/`#ifndef`/`#elif`/`#elifdef`/`#elifndef`, live or
    /// skipped, guard or non-guard), used to disqualify local define/`#undef`
    /// brackets (WP-5314).
    cond_mentioned: FxHashSet<Symbol>,
}

/// Classification of an inclusion site for Rule E (single entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SiteKind {
    /// Live `#include`, `#import`, forced include, or TU start whose target
    /// file is fixed across every `C'`.
    Known(FileId),
    /// Skipped `#include`, `#include_next`, unstable/builtin macro-form
    /// operand, or directive with no entered or guard-/once-skipped file.
    Open,
}

/// One inclusion site in the unit (live, skipped, forced, TU-system entering
/// non-system, or TU start), used by Rule E.
#[derive(Clone, Debug)]
struct IncSite {
    /// Instance base containing this site (`Loc::INVALID` for `-include` /
    /// `-imacros` from `<built-in>`).
    parent_base: Loc,
    /// Expansion location of `#` in `parent_base` (or site key in
    /// `prefix_order` for `-include`/`-imacros`, or `main_base` for TU start).
    hash: Loc,
    /// Entered instance base if this site entered a live instance (used to
    /// exclude `e(f)` itself from `K(f)`).
    entered_base: Option<Loc>,
    /// Whether this site has a fixed known target `g` or is open.
    kind: SiteKind,
    /// When `Some(deps)`, this site is a skipped inclusion inside a non-live
    /// conditional arm and can be waived from `K(f)` under opt-in A6 (WP-5282).
    skipped_in_non_live_a6: Option<Box<A6Deps>>,
}

/// Skipped `#include` site whose inertness for Rule E depends on opt-in A5
/// for `a5_deps` (WP-5278): when `a5_policy_admits(policy, &a5_deps)` holds,
/// it contributes `Known(fid)` for each `fid` in `sm_files` (plus `assumptions`
/// and `a5_deps`); otherwise it behaves as `SiteKind::Open` (or is waived
/// under opt-in A6 via `a6_deps`, WP-5282).
struct RuleEA5SkippedSite {
    parent_base: Loc,
    hash: Loc,
    sm_files: Vec<FileId>,
    assumptions: PlacementAssumptions,
    a5_deps: A5Deps,
    a6_deps: A6Deps,
}

/// Lazily built, cached configuration-scope index for a finished unit.
pub(crate) struct ConfigScopeIndex {
    macro_sites: provenance::Index,
    /// Keep the exact snapshot of transitive skipped user headers. The
    /// per-command annotation check must see the same text as placement.
    skipped_sources: Option<Box<SourceManager>>,
    a7: a7::Index,
    definition_credits: FxHashMap<String, A6Deps>,
    /// Canonical set of open macro names (`NameEntry::is_open()`, i.e. named by
    /// `-D`/`-U` or in `E` across live and skipped read definitions), or `None`
    /// when the table fell closed (`all_unstable`, incomplete reach, BMI image,
    /// or `defined` in macro). Reused by A2' neutrality eligibility (WP-5380).
    open_names: Option<FxHashSet<String>>,
    /// Per-operand A6 guard-arm receipts for identifiers kept out of
    /// `open_names` by an observed conditional `#ifndef`-guarded feature-test/0
    /// wrapper (WP-5380).
    observed_ft_wrapper_arms: FxHashMap<String, A6Deps>,
    /// True when the unit imported a BMI / module image whose macro text is
    /// not present in source buffers (R3 fail-closed).
    has_bmi_image: bool,
    /// True when any uncertified skipped `#include` prevents standalone A5
    /// waiving inside entered child headers (matching `summarize_uncancelled_hazards`).
    any_unread_skipped_include: bool,
    /// Assumption A1: if any read `#define` body spells `defined`, every query
    /// refuses with this witness.
    defined_in_macro: DefinedInMacro,
    /// File-local conditional chain/arm map for A6 target reporting (WP-5282).
    cond_arm_map: CondArmMap,
    /// Finalized per-instance scans keyed by instance base `Loc`.
    instances: FxHashMap<Loc, InstanceScan>,
    /// Instance bases skipped as TU-scope system headers (A2').
    tu_system_instances: FxHashSet<Loc>,
    /// TU-scope system-header instances (and non-system descendants entered
    /// under them) that transitively include a non-system file.
    system_includes_user: FxHashSet<Loc>,
    /// Bases belonging to a prefix file (`-include`/`-imacros`/PCH prefix) or
    /// included from one.
    prefix_bases: FxHashSet<Loc>,
    /// Ordered prefix root keys (PCH prefix main files then `-include` /
    /// `-imacros` sites) for TU-order comparisons in Rule E.
    prefix_order: Vec<Loc>,
    /// All unconditional Rule E sites across the unit.
    inc_sites: Vec<IncSite>,
    open_operands: FxHashMap<Loc, include_operand::Operand>,
    /// Entered instance bases whose entering site was classified `SiteKind::Known`
    /// (for Rule E0).
    known_entered_bases: FxHashSet<Loc>,
    /// Whether every entered instance of `FileId` ends at a declaration boundary.
    file_ends_at_boundary: FxHashMap<FileId, bool>,
    /// Whether every entered instance of `FileId` ends at a declaration boundary
    /// in LIVE text (for H4 under A6, WP-5282).
    file_live_ends_at_boundary: FxHashMap<FileId, bool>,
    /// Union of A6 deps required for `file_live_ends_at_boundary` per `FileId`.
    file_live_boundary_a6_deps: FxHashMap<FileId, A6Deps>,
    /// Union of skipped-include assumptions across entered instances of `FileId`.
    file_assumptions: FxHashMap<FileId, PlacementAssumptions>,
    /// Union of observed conditional feature-test wrapper A6 guard arms across
    /// entered instances of `FileId` (for guard-skipped re-entry, WP-5380).
    file_observed_ft_a6: FxHashMap<FileId, A6Deps>,
    /// Non-prefix live entered user instances of `FileId` that establish a
    /// strict A4 guard shield or unconditional `#pragma once`: `(base, sigma)`.
    file_live_shielded_instances: FxHashMap<FileId, Vec<(Loc, Loc)>>,
    /// Skipped `#include` sites certified non-`Open` for Rule E without A5,
    /// with their certification assumptions `(parent_base, hash, assumptions)`.
    rule_e_skipped_assumptions: Vec<(Loc, Loc, PlacementAssumptions)>,
    /// Skipped `#include` sites certified non-`Open` for Rule E only when the
    /// active A5 policy admits their `a5_deps` (WP-5278).
    rule_e_a5_skipped_sites: Vec<RuleEA5SkippedSite>,
    /// True if an unanalyzable `push_macro`/`pop_macro` marked all names unstable.
    all_unstable: bool,
    /// Macro names targeted by `push_macro`/`pop_macro`.
    pragma_pushed_or_popped: FxHashSet<Symbol>,
    /// User macro names whose every read definition (live or skipped) is either
    /// empty or a pure `[inline] namespace ... {` opener with no macro/open/
    /// prefix/undef/push-pop taint, mapped to all their read `#define` sites
    /// (for per-arm split-cut paired opener exemption).
    pure_split_openers: FxHashMap<String, Vec<SplitMacroDefSite>>,
    /// User macro names whose every read definition (live or skipped) is either
    /// empty or pure `}+` closing braces with no open/prefix/undef/push-pop
    /// taint, mapped to all their read `#define` sites.
    pure_split_closers: FxHashMap<String, Vec<SplitMacroDefSite>>,
    /// Candidate macro names for lazy R4 H3 numeric-fallback proofs (empty if
    /// no candidate exists or if unread skipped-include receipts could not be
    /// formed fail-closed).
    numeric_fallback_candidates: FxHashSet<String>,
    /// Unread user skipped-include A6 receipts merged into every numeric-fallback
    /// proof (`A6Deps::None` when no unread skipped includes exist,
    /// `A6Deps::Conflict` when an unread site or its enclosing arm was live
    /// elsewhere).
    numeric_fallback_unread_inc_a6: A6Deps,
    /// Lazily built R4 H3 numeric-fallback proofs, initialized via
    /// `NeutralityIndex::new` only on the first R4 H3 gap hit for a candidate.
    numeric_fallback_proofs: OnceLock<FxHashMap<String, A6Deps>>,
    /// A6 receipts for shipped resource `<stdint.h>` freestanding `#else`
    /// definitions excluded during Step 7 conditional reachability (WP-5393).
    hosted_stdint_a6_deps: A6Deps,
    conditional_members: FxHashMap<String, conditional_last_member::ClosedChain>,
}

/// Bounds for transitive skipped-`#include` lex verification (WP-5271).
/// Exceeding any bound fails closed (treats the skipped `#include` as non-inert).
const MAX_SKIPPED_DEPTH: usize = 64;
const MAX_SKIPPED_FILES: usize = 512;
const MAX_SKIPPED_BYTES: usize = 4 * 1024 * 1024;
const MAX_SKIPPED_TOKENS: usize = 1_000_000;

/// Pass-1 resolution of a skipped `#include` site in a user instance.
enum SkippedIncSiteResolution {
    Opaque,
    NotFound,
    PlatformSystem { sm_file: Option<FileId> },
    UserHeader { root: SkippedTargetKey },
}

/// One `#include` edge encountered while lexing a skipped non-platform header.
#[derive(Clone)]
enum SkippedChildEdge {
    Opaque,
    NotFound,
    PlatformSystem { sm_file: Option<FileId> },
    UserHeader(SkippedTargetKey),
}

/// Pass-1 raw lex output for one unique skipped non-platform header (memoized
/// per canonical [`SkippedTargetKey`]).
struct SkippedFileRaw {
    sm_file: Option<FileId>,
    budget_exceeded: bool,
    has_lex_error: bool,
    events: Vec<ScanEvent>,
    cond_kinds: Vec<CondKind>,
    cond_norms: Vec<Option<NormArmCond>>,
    child_edges: Vec<SkippedChildEdge>,
    expressions: Vec<Vec<cond_reach::Atom>>,
    macro_ops: Vec<(Symbol, bool)>,
}

/// Compact boundary-effect instruction stream for one skipped header, used to
/// compute exact cycle-safe [`BoundaryEffect`] fixpoints over the skipped
/// include graph.
#[derive(Clone)]
enum BoundaryOp {
    Set(BoundaryEffect),
    Child(SkippedTargetKey),
    PushCond,
    NextArm { is_else: bool },
    PopCond,
}

/// Local (single-file) Phase-2 evaluation of one skipped non-platform header.
struct SkippedFileLocal {
    local_inert: bool,
    local_inert_a5: bool,
    live_children: Vec<SkippedTargetKey>,
    direct_sm_files: Vec<FileId>,
    direct_assumptions: PlacementAssumptions,
    direct_assumptions_a5: PlacementAssumptions,
    direct_a5_deps: A5Deps,
    boundary_ops: Vec<BoundaryOp>,
}

/// Finalized transitive Phase-2 summary for one skipped non-platform header.
#[derive(Clone)]
struct SkippedFileSummary {
    inert: bool,
    inert_a5: bool,
    impossible_unresolvable: bool,
    boundary: BoundaryEffect,
    sm_files: Vec<FileId>,
    macro_ops: Vec<(Symbol, bool)>,
    assumptions: PlacementAssumptions,
    assumptions_a5: PlacementAssumptions,
    a5_deps: A5Deps,
}

/// Finalized Phase-2 evaluation of one skipped `#include` site in a user instance.
enum SkippedSiteEval {
    Unresolvable,
    PlatformSystem {
        sm_file: Option<FileId>,
    },
    InertUser {
        impossible_unresolvable: bool,
        boundary: BoundaryEffect,
        sm_files: Vec<FileId>,
        macro_ops: Vec<(Symbol, bool)>,
        assumptions: PlacementAssumptions,
    },
    /// Inert only when opt-in A5 admits `a5_deps` (every hazard in the skipped
    /// header's closure is an A5-waivable open head-neutral mention, WP-5275,
    /// WP-5278).
    InertUserA5 {
        boundary: BoundaryEffect,
        sm_files: Vec<FileId>,
        macro_ops: Vec<(Symbol, bool)>,
        assumptions: PlacementAssumptions,
        a5_deps: A5Deps,
    },
    NonInert,
}

/// Memoized, cycle-safe, bounded skipped-`#include` cache shared across Pass 1
/// and Pass 2 of [`ConfigScopeIndex::build`] (WP-5271).
struct SkippedHeaderCache {
    scratch_sm: SourceManager,
    files: FxHashMap<SkippedTargetKey, SkippedFileRaw>,
    visiting: FxHashSet<SkippedTargetKey>,
    sites: FxHashMap<Loc, SkippedIncSiteResolution>,
    files_lexed: usize,
    bytes_lexed: usize,
    tokens_lexed: usize,
    any_budget_exceeded: bool,
}

impl SkippedHeaderCache {
    fn new() -> Self {
        Self {
            scratch_sm: SourceManager::new(),
            files: FxHashMap::default(),
            visiting: FxHashSet::default(),
            sites: FxHashMap::default(),
            files_lexed: 0,
            bytes_lexed: 0,
            tokens_lexed: 0,
            any_budget_exceeded: false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn discover_site(
        &mut self,
        sm: &SourceManager,
        lookup: Option<&dyn SkippedIncludeLookup>,
        interner: &Interner,
        opts: LexOptions,
        includer_file: FileId,
        site_hash: Loc,
        header: Option<&(String, bool)>,
        witness: Option<CondWitness>,
        outer_non_live: Option<CondWitness>,
        file_guard_sites: &FxHashMap<FileId, (u32, u32)>,
        table: &mut NameTable,
        deferred: &mut Pass1Deferred,
    ) {
        let (Some(lookup), Some((name, angled))) = (lookup, header) else {
            self.sites.insert(site_hash, SkippedIncSiteResolution::Opaque);
            return;
        };
        let includer_name = sm.include_search_name(includer_file);
        let res = match lookup.resolve_skipped(sm, name, *angled, Some(includer_name)) {
            SkippedLookupResult::NotFound => SkippedIncSiteResolution::NotFound,
            SkippedLookupResult::PlatformSystem { sm_file } => {
                SkippedIncSiteResolution::PlatformSystem { sm_file }
            }
            SkippedLookupResult::Opaque => SkippedIncSiteResolution::Opaque,
            SkippedLookupResult::Found(hdr) => {
                let root = hdr.key.clone();
                if self.lex_transitive(
                    sm,
                    lookup,
                    interner,
                    opts,
                    hdr,
                    witness,
                    outer_non_live,
                    site_hash,
                    file_guard_sites,
                    table,
                    deferred,
                    0,
                ) {
                    self.record_skipped_sites(&root, site_hash, witness, table);
                    SkippedIncSiteResolution::UserHeader { root }
                } else {
                    SkippedIncSiteResolution::Opaque
                }
            }
        };
        self.sites.insert(site_hash, res);
    }

    /// Cache expressions by physical header, but bind them at each outer
    /// include site. Walk the completed graph once per site so shared children
    /// and cycles do not duplicate tests within the same arm path.
    fn record_skipped_sites(
        &self,
        root: &SkippedTargetKey,
        site_hash: Loc,
        witness: Option<CondWitness>,
        table: &mut NameTable,
    ) {
        let mut pending = vec![root];
        let mut seen = FxHashSet::default();
        while let Some(key) = pending.pop() {
            if !seen.insert(key) {
                continue;
            }
            let Some(raw) = self.files.get(key) else { continue };
            for expression in &raw.expressions {
                table.reach.skipped_site(site_hash, witness, expression.clone());
            }
            for edge in &raw.child_edges {
                if let SkippedChildEdge::UserHeader(child) = edge {
                    pending.push(child);
                }
            }
        }
    }

    fn record_cached_macro_ops_a6(
        &self,
        key: &SkippedTargetKey,
        outer_non_live: Option<CondWitness>,
        site_hash: Loc,
        table: &mut NameTable,
        seen: &mut FxHashSet<SkippedTargetKey>,
    ) {
        if !seen.insert(key.clone()) {
            return;
        }
        let Some(raw) = self.files.get(key) else {
            return;
        };
        for event in &raw.events {
            if let ScanEvent::MacroOp { hash, sym, is_define } = *event {
                table.record_skipped_include_macro_a6(sym, outer_non_live, site_hash);
                table.reduced_directive(&self.scratch_sm, hash, sym, is_define, outer_non_live);
            }
        }
        for edge in &raw.child_edges {
            if let SkippedChildEdge::UserHeader(ckey) = edge {
                self.record_cached_macro_ops_a6(ckey, outer_non_live, site_hash, table, seen);
            }
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn lex_single_file(
        &mut self,
        interner: &Interner,
        opts: LexOptions,
        hdr: &ResolvedSkippedHeader,
        witness: Option<CondWitness>,
        outer_non_live: Option<CondWitness>,
        site_hash: Loc,
        file_guard_sites: &FxHashMap<FileId, (u32, u32)>,
        table: &mut NameTable,
        deferred: &mut Pass1Deferred,
    ) -> Option<(SkippedFileRaw, Vec<PendingSkippedChild>)> {
        // Cost-bounding fail-closed limits: exceeding the file, byte, or token
        // budget conservatively aborts lexing so callers refuse exemptions and
        // retain their `SkippedInclude` receipts.
        if self.files_lexed >= MAX_SKIPPED_FILES
            || self.bytes_lexed.saturating_add(hdr.text.len()) > MAX_SKIPPED_BYTES
            || self.tokens_lexed >= MAX_SKIPPED_TOKENS
        {
            self.any_budget_exceeded = true;
            return None;
        }
        let Ok(sfid) = self.scratch_sm.add_virtual(&hdr.search_name, hdr.text.to_string()) else {
            self.any_budget_exceeded = true;
            return None;
        };
        let Some(len) = self.scratch_sm.file_len(sfid) else {
            self.any_budget_exceeded = true;
            return None;
        };
        let sbase = self.scratch_sm.loc(sfid, 0);
        let own_guard = hdr.sm_file.and_then(|fid| file_guard_sites.get(&fid).copied());
        self.files_lexed += 1;
        self.bytes_lexed += hdr.text.len();

        let mut events = Vec::new();
        let mut cond_kinds = Vec::new();
        let mut cond_norms = Vec::new();
        let mut child_edges = Vec::new();
        let mut expressions = Vec::new();
        let mut macro_ops = Vec::new();
        let mut budget_exceeded = false;
        let mut has_lex_error = false;
        let mut pending_children: Vec<(usize, String, bool)> = Vec::new();

        {
            let mut lexer =
                Lexer::new_in_range(&self.scratch_sm, interner, sfid, 0..len, sbase, opts);
            lexer.set_start_of_line(true);
            lexer.set_keep_comments(false);
            lexer.set_record_comments(false);

            loop {
                let tok = lexer.next();
                let before_errs = events.len();
                drain_lex_errors(&mut lexer, &mut events);
                if events.len() != before_errs {
                    has_lex_error = true;
                }
                if tok.kind == TokKind::Eof {
                    break;
                }
                self.tokens_lexed += 1;
                if self.tokens_lexed > MAX_SKIPPED_TOKENS {
                    budget_exceeded = true;
                    self.any_budget_exceeded = true;
                    break;
                }
                if tok.kind == TokKind::Punct(Punct::Hash)
                    && tok.flags.contains(TokFlags::START_OF_LINE)
                {
                    let hash = tok.span.lo;
                    let hash_off = self.scratch_sm.offset_of(hash).map(|(_, o)| o);
                    lexer.set_in_directive(true);
                    let dir_tok = lexer.next();
                    match dir_tok.kind {
                        TokKind::Eod | TokKind::Eof => {
                            events.push(ScanEvent::InertDir { hash });
                        }
                        TokKind::PpNumber => {
                            consume_to_eod(&mut lexer, dir_tok.kind);
                            events.push(ScanEvent::InertDir { hash });
                        }
                        TokKind::Identifier(id) => {
                            let kw = interner.as_str(id);
                            if let Some(ck) = parse_cond_kind(kw) {
                                let cond_scan = scan_cond_directive(
                                    &self.scratch_sm,
                                    &mut lexer,
                                    interner,
                                    opts,
                                    ck,
                                );
                                for &sym in &cond_scan.all_idents {
                                    deferred.cond_mentioned.insert(sym);
                                }
                                let is_own_guard_opener =
                                    own_guard.is_some_and(|(goff, _)| hash_off == Some(goff));
                                if !is_own_guard_opener {
                                    if matches!(ck, CondKind::If | CondKind::Elif) {
                                        expressions.push(cond_scan.expression);
                                    }
                                    for sym in cond_scan.tested {
                                        table.mark_tested_opt(sym, witness);
                                    }
                                    for sym in cond_scan.bare_if {
                                        deferred.skipped_bare_if_idents.push((sym, witness));
                                    }
                                    if !cond_scan.direct_ft_idents.is_empty() {
                                        for sym in cond_scan.direct_ft_idents {
                                            table.feature_test_exempted.insert(sym);
                                        }
                                        deferred.skipped_ft_keys.insert(hdr.key.clone());
                                    }
                                    for (wrapper, arity, arg_idents) in cond_scan.wrapper_calls {
                                        deferred.wrapper_calls.push(CondWrapperCall {
                                            wrapper,
                                            arity,
                                            arg_idents,
                                            live_site: None,
                                            skipped_key: Some(hdr.key.clone()),
                                        });
                                    }
                                }
                                cond_kinds.push(ck);
                                cond_norms.push(cond_scan.norm);
                                events.push(ScanEvent::Cond {
                                    hash,
                                    cond_ix: CondIx::from_index(0),
                                    clean: cond_scan.clean,
                                });
                            } else {
                                match kw {
                                    "define" => {
                                        let def_phys = hdr.sm_file.zip(hash_off);
                                        let is_own_guard_def = own_guard
                                            .is_some_and(|(_, doff)| hash_off == Some(doff));
                                        let a6_prov = match outer_non_live {
                                            Some((chain, arm)) => {
                                                MacroA6Provenance::SkippedInclude {
                                                    chain,
                                                    arm,
                                                    inc_hash: site_hash,
                                                }
                                            }
                                            None => MacroA6Provenance::Unmapped { is_live: false },
                                        };
                                        let defined_name = parse_user_define_into_table(
                                            &self.scratch_sm,
                                            interner,
                                            &mut lexer,
                                            opts,
                                            table,
                                            false,
                                            false,
                                            !is_own_guard_def,
                                            witness,
                                            None,
                                            def_phys,
                                            &a6_prov,
                                        );
                                        if let Some(sym) = defined_name {
                                            table.reduced_directive(
                                                &self.scratch_sm,
                                                hash,
                                                sym,
                                                true,
                                                outer_non_live,
                                            );
                                            table.macro_sites.skipped(
                                                sym,
                                                &self.scratch_sm,
                                                hash,
                                                true,
                                            );
                                            macro_ops.push((sym, true));
                                            events.push(ScanEvent::MacroOp {
                                                hash,
                                                sym,
                                                is_define: true,
                                            });
                                        } else {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        }
                                    }
                                    "undef" => {
                                        let target = lexer.next();
                                        let mut undef_sym = None;
                                        if let TokKind::Identifier(sym) = target.kind {
                                            let a6_prov = match outer_non_live {
                                                Some((chain, arm)) => {
                                                    MacroA6Provenance::SkippedInclude {
                                                        chain,
                                                        arm,
                                                        inc_hash: site_hash,
                                                    }
                                                }
                                                None => {
                                                    MacroA6Provenance::Unmapped { is_live: false }
                                                }
                                            };
                                            table.mark_user_undef(sym, witness, &a6_prov);
                                            table.reduced_directive(
                                                &self.scratch_sm,
                                                hash,
                                                sym,
                                                false,
                                                outer_non_live,
                                            );
                                            table.macro_sites.skipped(
                                                sym,
                                                &self.scratch_sm,
                                                hash,
                                                false,
                                            );
                                            macro_ops.push((sym, false));
                                            undef_sym = Some(sym);
                                        }
                                        consume_to_eod(&mut lexer, target.kind);
                                        if let Some(sym) = undef_sym {
                                            events.push(ScanEvent::MacroOp {
                                                hash,
                                                sym,
                                                is_define: false,
                                            });
                                        } else {
                                            events.push(ScanEvent::InertDir { hash });
                                        }
                                    }
                                    "include" | "include_next" | "import" | "embed" => {
                                        let ik = match kw {
                                            "include" => IncDirKind::Include,
                                            "include_next" => IncDirKind::IncludeNext,
                                            "import" => IncDirKind::Import,
                                            _ => IncDirKind::Embed,
                                        };
                                        let (is_header_name, operand_idents, parsed_hdr) =
                                            scan_include_operand(
                                                &self.scratch_sm,
                                                &mut lexer,
                                                opts,
                                            );
                                        if ik == IncDirKind::Embed {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        } else {
                                            let edge_idx = child_edges.len();
                                            child_edges.push(SkippedChildEdge::Opaque);
                                            if ik == IncDirKind::Include
                                                && let Some((cname, cangled)) = parsed_hdr
                                            {
                                                pending_children.push((edge_idx, cname, cangled));
                                            }
                                            events.push(ScanEvent::Include {
                                                hash,
                                                kind: ik,
                                                is_header_name,
                                                operand_idents,
                                            });
                                        }
                                    }
                                    "pragma" => {
                                        let (inert, _) = scan_pragma_directive(
                                            &self.scratch_sm,
                                            interner,
                                            &mut lexer,
                                            opts,
                                            table,
                                            witness,
                                        );
                                        if inert {
                                            events.push(ScanEvent::InertDir { hash });
                                        } else {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        }
                                    }
                                    "error" | "warning" => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        let _ = lexer.take_diagnostics();
                                        events.push(ScanEvent::InertDir { hash });
                                    }
                                    "line" => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        events.push(ScanEvent::InertDir { hash });
                                    }
                                    _ => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        events.push(ScanEvent::NonInertDir { hash });
                                    }
                                }
                            }
                        }
                        _ => {
                            consume_to_eod(&mut lexer, dir_tok.kind);
                            events.push(ScanEvent::NonInertDir { hash });
                        }
                    }
                    lexer.set_in_directive(false);
                    let before_errs = events.len();
                    drain_lex_errors(&mut lexer, &mut events);
                    if events.len() != before_errs {
                        has_lex_error = true;
                    }
                    continue;
                }

                match tok.kind {
                    TokKind::Identifier(sym) => {
                        table.used_in_body_or_running.insert(sym);
                        if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                            table.mark_all_unstable(witness);
                        }
                        let span = Span::new(
                            after_leading_splices(&self.scratch_sm, tok.span.lo, opts),
                            tok.span.hi,
                        );
                        events.push(ScanEvent::Ident { span, sym });
                    }
                    TokKind::Punct(punct) => {
                        events.push(ScanEvent::Punct { punct, lo: tok.span.lo, hi: tok.span.hi });
                    }
                    TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                        inspect_string_for_pragma_macro(
                            &self.scratch_sm,
                            interner,
                            tok,
                            opts,
                            table,
                            witness,
                            None,
                        );
                        let pragma_inert =
                            decode_simple_string_literal(&self.scratch_sm, tok, opts).is_some_and(
                                |d| {
                                    is_known_diagnostic_u_pragma_decoded(&d)
                                        || parse_pragma_string_macro_name(&d).is_some()
                                },
                            );
                        events.push(ScanEvent::StringTok { pragma_inert, linkage: false });
                    }
                    TokKind::PpNumber => {
                        events.push(ScanEvent::PpNumber(tok.span));
                    }
                    TokKind::CharLit(_) => {
                        events.push(ScanEvent::CharLit);
                    }
                    TokKind::Unknown => {
                        has_lex_error = true;
                        events.push(ScanEvent::LexError { at: tok.span.lo });
                    }
                    _ => {
                        events.push(ScanEvent::OtherTok);
                    }
                }
            }
        }

        Some((
            SkippedFileRaw {
                sm_file: hdr.sm_file,
                budget_exceeded,
                has_lex_error,
                events,
                cond_kinds,
                cond_norms,
                child_edges,
                expressions,
                macro_ops,
            },
            pending_children,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn lex_transitive(
        &mut self,
        sm: &SourceManager,
        lookup: &dyn SkippedIncludeLookup,
        interner: &Interner,
        opts: LexOptions,
        hdr: ResolvedSkippedHeader,
        witness: Option<CondWitness>,
        outer_non_live: Option<CondWitness>,
        site_hash: Loc,
        file_guard_sites: &FxHashMap<FileId, (u32, u32)>,
        table: &mut NameTable,
        deferred: &mut Pass1Deferred,
        depth: usize,
    ) -> bool {
        if self.files.contains_key(&hdr.key) {
            let mut seen = FxHashSet::default();
            self.record_cached_macro_ops_a6(&hdr.key, outer_non_live, site_hash, table, &mut seen);
            return true;
        }
        if self.visiting.contains(&hdr.key) {
            return true;
        }
        if depth >= MAX_SKIPPED_DEPTH {
            self.any_budget_exceeded = true;
            return false;
        }
        let Some((mut raw, pending_children)) = self.lex_single_file(
            interner,
            opts,
            &hdr,
            witness,
            outer_non_live,
            site_hash,
            file_guard_sites,
            table,
            deferred,
        ) else {
            return false;
        };
        self.visiting.insert(hdr.key.clone());

        if !raw.budget_exceeded {
            for (edge_idx, cname, cangled) in pending_children {
                let edge = match lookup.resolve_skipped(sm, &cname, cangled, Some(&hdr.search_name))
                {
                    SkippedLookupResult::NotFound => SkippedChildEdge::NotFound,
                    SkippedLookupResult::PlatformSystem { sm_file } => {
                        SkippedChildEdge::PlatformSystem { sm_file }
                    }
                    SkippedLookupResult::Opaque => SkippedChildEdge::Opaque,
                    SkippedLookupResult::Found(chdr) => {
                        let ckey = chdr.key.clone();
                        if self.lex_transitive(
                            sm,
                            lookup,
                            interner,
                            opts,
                            chdr,
                            witness,
                            outer_non_live,
                            site_hash,
                            file_guard_sites,
                            table,
                            deferred,
                            depth + 1,
                        ) {
                            SkippedChildEdge::UserHeader(ckey)
                        } else {
                            SkippedChildEdge::Opaque
                        }
                    }
                };
                raw.child_edges[edge_idx] = edge;
            }
        }

        self.visiting.remove(&hdr.key);
        let ok = !raw.budget_exceeded;
        self.files.insert(hdr.key, raw);
        ok
    }

    /// True iff any skipped `#include` site (or transitive child edge) could
    /// not be lexed into `NameTable` (`Opaque` or `budget_exceeded`), meaning
    /// unread `#define`s could exist outside the unit's macro table.
    fn has_any_unread_include(&self) -> bool {
        self.any_budget_exceeded
            || self.sites.values().any(|r| matches!(r, SkippedIncSiteResolution::Opaque))
            || self.files.values().any(|raw| {
                raw.budget_exceeded
                    || raw.child_edges.iter().any(|e| matches!(e, SkippedChildEdge::Opaque))
            })
    }

    fn has_any_budget_exceeded(&self) -> bool {
        self.any_budget_exceeded || self.files.values().any(|raw| raw.budget_exceeded)
    }

    fn has_site(&self, site_hash: Loc) -> bool {
        self.sites.contains_key(&site_hash)
    }

    fn file_reaches_unread(
        &self,
        key: &SkippedTargetKey,
        seen: &mut FxHashSet<SkippedTargetKey>,
    ) -> bool {
        if !seen.insert(key.clone()) {
            return false;
        }
        let Some(raw) = self.files.get(key) else {
            return true;
        };
        if raw.budget_exceeded {
            return true;
        }
        raw.child_edges.iter().any(|edge| match edge {
            SkippedChildEdge::Opaque => true,
            SkippedChildEdge::UserHeader(ckey) => self.file_reaches_unread(ckey, seen),
            SkippedChildEdge::NotFound | SkippedChildEdge::PlatformSystem { .. } => false,
        })
    }

    /// Returns the hash `Loc` of every skipped `#include` site in `self.sites`
    /// that is directly `Opaque` or transitively reaches an `Opaque` edge or
    /// budget-exceeded skipped file.
    fn unread_site_hashes(&self) -> FxHashSet<Loc> {
        let mut unread = FxHashSet::default();
        for (&site_hash, res) in &self.sites {
            let is_unread = match res {
                SkippedIncSiteResolution::Opaque => true,
                SkippedIncSiteResolution::UserHeader { root } => {
                    let mut seen = FxHashSet::default();
                    self.file_reaches_unread(root, &mut seen)
                }
                SkippedIncSiteResolution::NotFound
                | SkippedIncSiteResolution::PlatformSystem { .. } => false,
            };
            if is_unread {
                unread.insert(site_hash);
            }
        }
        unread
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn evaluate_all(
        &self,
        interner: &Interner,
        opts: LexOptions,
        table: &NameTable,
        skipped_ft_keys: &FxHashSet<SkippedTargetKey>,
        pragma_op_sym: Symbol,
        va_opt_sym: Symbol,
        defined_sym: Symbol,
    ) -> FxHashMap<Loc, SkippedSiteEval> {
        if self.sites.is_empty() {
            return FxHashMap::default();
        }

        // Step 2a: compute `impossible_map` via monotone fixpoint over
        // top-level (cond_depth == 0) `NotFound` / `UserHeader` edges.
        let mut top_level_children: FxHashMap<&SkippedTargetKey, Vec<&SkippedTargetKey>> =
            FxHashMap::default();
        let mut impossible_map: FxHashMap<&SkippedTargetKey, bool> = FxHashMap::default();
        let mut cond_balanced: FxHashMap<&SkippedTargetKey, bool> = FxHashMap::default();

        for (key, raw) in &self.files {
            let mut depth = 0usize;
            let mut balanced = !raw.budget_exceeded && !raw.has_lex_error;
            let mut direct_not_found = false;
            let mut top_children = Vec::new();
            let mut c_idx = 0usize;
            let mut e_idx = 0usize;
            for ev in &raw.events {
                match ev {
                    ScanEvent::Cond { .. } => {
                        let ck = raw.cond_kinds[c_idx];
                        c_idx += 1;
                        match ck {
                            CondKind::If | CondKind::Ifdef | CondKind::Ifndef => depth += 1,
                            CondKind::Elif
                            | CondKind::Elifdef
                            | CondKind::Elifndef
                            | CondKind::Else => {
                                if depth == 0 {
                                    balanced = false;
                                }
                            }
                            CondKind::Endif => {
                                if depth == 0 {
                                    balanced = false;
                                } else {
                                    depth -= 1;
                                }
                            }
                        }
                    }
                    ScanEvent::Include { .. } => {
                        let edge = &raw.child_edges[e_idx];
                        e_idx += 1;
                        if depth == 0 {
                            match edge {
                                SkippedChildEdge::NotFound => direct_not_found = true,
                                SkippedChildEdge::UserHeader(ck) => top_children.push(ck),
                                SkippedChildEdge::Opaque
                                | SkippedChildEdge::PlatformSystem { .. } => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if depth != 0 {
                balanced = false;
            }
            cond_balanced.insert(key, balanced);
            impossible_map.insert(key, balanced && direct_not_found);
            top_level_children.insert(key, top_children);
        }

        loop {
            let mut changed = false;
            for (key, children) in &top_level_children {
                if !cond_balanced.get(key).copied().unwrap_or(false)
                    || impossible_map.get(key).copied().unwrap_or(false)
                {
                    continue;
                }
                if children.iter().any(|ck| impossible_map.get(ck).copied().unwrap_or(false)) {
                    impossible_map.insert(key, true);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Step 2b: evaluate each unique skipped file locally (ONCE per file)
        // against the finalized `NameTable`.
        let any_unread = self.has_any_unread_include();
        let mut local_eval: FxHashMap<&SkippedTargetKey, SkippedFileLocal> = FxHashMap::default();
        for (key, raw) in &self.files {
            local_eval.insert(
                key,
                eval_skipped_file_local(
                    &self.scratch_sm,
                    interner,
                    opts,
                    table,
                    any_unread,
                    skipped_ft_keys.contains(key),
                    pragma_op_sym,
                    va_opt_sym,
                    defined_sym,
                    raw,
                    &impossible_map,
                ),
            );
        }

        // Step 2c: exact monotone fixpoint for `BoundaryEffect` over the
        // skipped include graph (starts at conservative `NonBoundary`).
        let mut boundary_map: FxHashMap<&SkippedTargetKey, BoundaryEffect> = self
            .files
            .keys()
            .map(|k| {
                let init = if impossible_map.get(k).copied().unwrap_or(false) {
                    BoundaryEffect::Transparent
                } else {
                    BoundaryEffect::NonBoundary
                };
                (k, init)
            })
            .collect();
        loop {
            let mut changed = false;
            for (key, local) in &local_eval {
                if impossible_map.get(key).copied().unwrap_or(false)
                    || !(local.local_inert || local.local_inert_a5)
                {
                    continue;
                }
                let next = eval_boundary_ops(&local.boundary_ops, &boundary_map);
                let prev = boundary_map[key];
                if next != prev && boundary_rank(next) > boundary_rank(prev) {
                    boundary_map.insert(key, next);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Step 2d: memoize transitive `SkippedFileSummary` per root key.
        let mut summaries: FxHashMap<&SkippedTargetKey, SkippedFileSummary> = FxHashMap::default();
        let mut results: FxHashMap<Loc, SkippedSiteEval> = FxHashMap::default();
        for (&hash, res) in &self.sites {
            let eval = match res {
                SkippedIncSiteResolution::Opaque => SkippedSiteEval::NonInert,
                SkippedIncSiteResolution::NotFound => SkippedSiteEval::Unresolvable,
                SkippedIncSiteResolution::PlatformSystem { sm_file } => {
                    SkippedSiteEval::PlatformSystem { sm_file: *sm_file }
                }
                SkippedIncSiteResolution::UserHeader { root } => {
                    let summary = summaries
                        .entry(root)
                        .or_insert_with(|| {
                            build_skipped_file_summary(
                                root,
                                &self.files,
                                &local_eval,
                                &impossible_map,
                                &boundary_map,
                            )
                        })
                        .clone();
                    if summary.inert {
                        SkippedSiteEval::InertUser {
                            impossible_unresolvable: summary.impossible_unresolvable,
                            boundary: summary.boundary,
                            sm_files: summary.sm_files,
                            macro_ops: summary.macro_ops,
                            assumptions: summary.assumptions,
                        }
                    } else if summary.inert_a5 {
                        SkippedSiteEval::InertUserA5 {
                            boundary: summary.boundary,
                            sm_files: summary.sm_files,
                            macro_ops: summary.macro_ops,
                            assumptions: summary.assumptions_a5,
                            a5_deps: summary.a5_deps,
                        }
                    } else {
                        SkippedSiteEval::NonInert
                    }
                }
            };
            results.insert(hash, eval);
        }
        results
    }
}

fn boundary_rank(b: BoundaryEffect) -> u8 {
    match b {
        BoundaryEffect::NonBoundary => 0,
        BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => 1,
        BoundaryEffect::EndsAtBoundary => 2,
    }
}

fn seq_boundary(a: BoundaryEffect, b: BoundaryEffect) -> BoundaryEffect {
    match b {
        BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => a,
        BoundaryEffect::EndsAtBoundary => BoundaryEffect::EndsAtBoundary,
        BoundaryEffect::NonBoundary => BoundaryEffect::NonBoundary,
    }
}

fn join_boundary(a: BoundaryEffect, b: BoundaryEffect) -> BoundaryEffect {
    match (a, b) {
        (BoundaryEffect::NonBoundary, _) | (_, BoundaryEffect::NonBoundary) => {
            BoundaryEffect::NonBoundary
        }
        (BoundaryEffect::EndsAtBoundary, BoundaryEffect::EndsAtBoundary) => {
            BoundaryEffect::EndsAtBoundary
        }
        _ => BoundaryEffect::Transparent,
    }
}

fn eval_boundary_ops(
    ops: &[BoundaryOp],
    boundary_map: &FxHashMap<&SkippedTargetKey, BoundaryEffect>,
) -> BoundaryEffect {
    struct BFrame {
        entry: BoundaryEffect,
        joined: Option<BoundaryEffect>,
        has_else: bool,
    }
    let mut cur = BoundaryEffect::Transparent;
    let mut stack: Vec<BFrame> = Vec::new();
    for op in ops {
        match op {
            BoundaryOp::Set(b) => cur = seq_boundary(cur, *b),
            BoundaryOp::Child(k) => {
                let cb = boundary_map.get(k).copied().unwrap_or(BoundaryEffect::NonBoundary);
                cur = seq_boundary(cur, cb);
            }
            BoundaryOp::PushCond => {
                stack.push(BFrame { entry: cur, joined: None, has_else: false });
            }
            BoundaryOp::NextArm { is_else } => {
                if let Some(frame) = stack.last_mut() {
                    frame.joined = Some(match frame.joined {
                        Some(prev) => join_boundary(prev, cur),
                        None => cur,
                    });
                    if *is_else {
                        frame.has_else = true;
                    }
                    cur = frame.entry;
                } else {
                    return BoundaryEffect::NonBoundary;
                }
            }
            BoundaryOp::PopCond => {
                if let Some(frame) = stack.pop() {
                    let mut out = match frame.joined {
                        Some(prev) => join_boundary(prev, cur),
                        None => cur,
                    };
                    if !frame.has_else {
                        out = join_boundary(out, frame.entry);
                    }
                    cur = out;
                } else {
                    return BoundaryEffect::NonBoundary;
                }
            }
        }
    }
    if !stack.is_empty() {
        return BoundaryEffect::NonBoundary;
    }
    cur
}

/// Per-arm brace & purity summary for Rule 3 paired identical-condition chains
/// and WP-5275 equal-delta chains.
#[allow(clippy::struct_excessive_bools)]
struct ChainArmSummary {
    cond: Option<NormArmCond>,
    brace_depth: i32,
    brace_min: i32,
    has_non_brace_hazard: bool,
    has_non_block_head_keyword: bool,
    is_impossible: bool,
    arm_boundary: bool,
}

/// Checks whether a non-guard conditional chain with explicit `#else` has the
/// exact same positive brace delta `d > 0` across every arm, with non-negative
/// prefix depth, no non-brace hazards, and no non-block head keywords
/// (`namespace`, `extern`, `export`, `class`, `struct`, `union`, `enum`,
/// `module`, `import`, `template`) or `#include`s (WP-5275).
fn classify_equal_delta_chain(arms: &[ChainArmSummary], has_else: bool) -> Option<i32> {
    if !has_else || arms.len() < 2 {
        return None;
    }
    let first = &arms[0];
    if first.is_impossible
        || first.has_non_brace_hazard
        || first.has_non_block_head_keyword
        || first.brace_min < 0
        || first.brace_depth <= 0
    {
        return None;
    }
    let d = first.brace_depth;
    for arm in &arms[1..] {
        if arm.is_impossible
            || arm.has_non_brace_hazard
            || arm.has_non_block_head_keyword
            || arm.brace_min < 0
            || arm.brace_depth != d
        {
            return None;
        }
    }
    Some(d)
}

/// Tracks whether a conditional arm's body consists solely of `#undef M`
/// (used to certify `#ifdef M / #undef M / #endif` as unconditionally undefining `M`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArmUndefState {
    Empty,
    Undef(Symbol),
    Other,
}

/// Returns `Some(m)` iff a single-arm conditional chain has condition `#ifdef m`
/// / `#if defined(m)` / `#if defined m` and body consisting solely of `#undef m`,
/// guaranteeing `m` is undefined after `#endif` in every configuration `C'`.
fn is_single_arm_ifdef_undef(
    cond: Option<&NormArmCond>,
    defined_sym: Symbol,
    arm_undef_only: ArmUndefState,
) -> Option<Symbol> {
    let ArmUndefState::Undef(target) = arm_undef_only else {
        return None;
    };
    let NormArmCond::Expr { tokens, .. } = cond? else {
        return None;
    };
    if let [
        NormTok::Ident(d),
        NormTok::Punct(Punct::LParen),
        NormTok::Ident(m),
        NormTok::Punct(Punct::RParen),
    ] = tokens.as_slice()
        && *d == defined_sym
        && *m == target
    {
        Some(target)
    } else {
        None
    }
}

/// Pending open braces from a certified equal-delta conditional chain waiting
/// for their matching closing `}`s in the enclosing block (WP-5275).
struct PendingEqualDelta {
    hazard_idx: Option<usize>,
    depth_to_close: i32,
    tainted: bool,
}

/// Checks whether `arms` can serve as the opening half `C1` of a paired chain.
fn classify_opening_chain_deps(
    table: &NameTable,
    interner: &Interner,
    arms: &[ChainArmSummary],
    chain_macro_ops: &[Symbol],
    chain_opaque_macro_effect: bool,
) -> Option<FxHashSet<Symbol>> {
    if arms.is_empty() || chain_opaque_macro_effect {
        return None;
    }
    let mut any_opens = false;
    let mut all_deps: FxHashSet<Symbol> = FxHashSet::default();
    for arm in arms {
        if arm.has_non_brace_hazard || arm.brace_min < 0 || arm.brace_depth < 0 {
            return None;
        }
        if arm.brace_depth > 0 {
            if !arm.arm_boundary {
                return None;
            }
            any_opens = true;
        }
        match arm.cond.as_ref()? {
            NormArmCond::Else => {}
            NormArmCond::Expr { deps, has_context_sensitive, .. } => {
                if *has_context_sensitive {
                    return None;
                }
                let closure = cond_dep_closure(table, interner, deps)?;
                all_deps.extend(closure);
            }
        }
    }
    if !any_opens {
        return None;
    }
    if chain_macro_ops.iter().any(|s| all_deps.contains(s)) {
        return None;
    }
    Some(all_deps)
}

/// Checks whether closing chain `c2_arms` matches opening chain `c1_arms`.
fn chains_pair_match(
    c1_arms: &[ChainArmSummary],
    c2_arms: &[ChainArmSummary],
    between_brace_depth: i32,
    between_brace_min: i32,
    between_tainted: bool,
) -> bool {
    if between_tainted || between_brace_depth != 0 || between_brace_min < 0 {
        return false;
    }
    if c1_arms.len() != c2_arms.len() || c1_arms.is_empty() {
        return false;
    }
    for (a1, a2) in c1_arms.iter().zip(c2_arms.iter()) {
        if a2.has_non_brace_hazard {
            return false;
        }
        if a1.cond.is_none() || a1.cond != a2.cond {
            return false;
        }
        if a2.brace_depth != -a1.brace_depth {
            return false;
        }
        if a1.brace_depth + a2.brace_min < 0 {
            return false;
        }
        if a2.brace_depth < 0 && !a2.arm_boundary {
            return false;
        }
    }
    true
}

/// Pending open chain in a skipped header (for Rule 3 inside skipped includes).
struct SkippedPendingChain {
    arms: Vec<ChainArmSummary>,
    deps: FxHashSet<Symbol>,
    between_brace_depth: i32,
    between_brace_min: i32,
    between_tainted: bool,
}

#[allow(clippy::struct_excessive_bools)]
struct SkippedCondFrame {
    cur_cond: Option<NormArmCond>,
    brace_depth: i32,
    brace_min: i32,
    paren_depth: i32,
    bracket_depth: i32,
    arm_paren_or_bracket_bad: bool,
    arm_has_non_block_head_kw: bool,
    arm_ends_boundary: bool,
    arm_non_inert: bool,
    arm_non_inert_a5: bool,
    arm_has_lex_error: bool,
    arm_impossible_unresolvable: bool,
    arm_children: Vec<SkippedTargetKey>,
    arm_sm_files: Vec<FileId>,
    arm_assumptions: PlacementAssumptions,
    arm_assumptions_a5: PlacementAssumptions,
    arm_a5_deps: A5Deps,
    arm_bops_start: usize,
    arm_undef_only: ArmUndefState,
    has_else: bool,
    chain_non_inert: bool,
    chain_non_inert_a5: bool,
    chain_a5_deps: A5Deps,
    chain_arms: Vec<ChainArmSummary>,
    chain_macro_ops: Vec<Symbol>,
    chain_opaque_macro_effect: bool,
    pending_chains: Vec<SkippedPendingChain>,
    pending_equal_deltas: Vec<PendingEqualDelta>,
    known_undef: FxHashSet<Symbol>,
    chain_defined_syms: FxHashSet<Symbol>,
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn eval_skipped_file_local(
    scratch_sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    any_unread_skipped_include: bool,
    has_ft_exemption: bool,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    raw: &SkippedFileRaw,
    impossible_map: &FxHashMap<&SkippedTargetKey, bool>,
) -> SkippedFileLocal {
    let mut direct_sm_files = Vec::new();
    if let Some(f) = raw.sm_file {
        direct_sm_files.push(f);
    }
    if raw.budget_exceeded {
        return SkippedFileLocal {
            local_inert: false,
            local_inert_a5: false,
            live_children: Vec::new(),
            direct_sm_files,
            direct_assumptions: PlacementAssumptions::NONE,
            direct_assumptions_a5: PlacementAssumptions::NONE,
            direct_a5_deps: A5Deps::None,
            boundary_ops: vec![BoundaryOp::Set(BoundaryEffect::NonBoundary)],
        };
    }

    let mut top_non_inert = raw.has_lex_error;
    let mut top_non_inert_a5 = raw.has_lex_error;
    let mut top_a5_deps = A5Deps::None;
    let mut top_brace_depth = 0i32;
    let mut top_brace_min = 0i32;
    let mut live_children: Vec<SkippedTargetKey> = Vec::new();
    let mut direct_assumptions = if has_ft_exemption {
        PlacementAssumptions::A3_FEATURE_TEST_OPERAND
    } else {
        PlacementAssumptions::NONE
    };
    let mut direct_assumptions_a5 = direct_assumptions;
    let mut boundary_ops: Vec<BoundaryOp> = Vec::new();
    let mut stack: Vec<SkippedCondFrame> = Vec::new();
    let mut top_pending_chains: Vec<SkippedPendingChain> = Vec::new();
    let mut top_pending_equal_deltas: Vec<PendingEqualDelta> = Vec::new();
    let mut top_known_undef: FxHashSet<Symbol> = FxHashSet::default();

    let mut c_idx = 0usize;
    let mut e_idx = 0usize;
    let events = &raw.events;
    let mut i = 0usize;

    let finish_skipped_arm =
        |frame: &mut SkippedCondFrame,
         boundary_ops: &mut Vec<BoundaryOp>,
         live_children: &mut Vec<SkippedTargetKey>,
         direct_sm_files: &mut Vec<FileId>,
         direct_assumptions: &mut PlacementAssumptions,
         direct_assumptions_a5: &mut PlacementAssumptions| {
            if !frame.pending_chains.is_empty() || !frame.pending_equal_deltas.is_empty() {
                frame.arm_non_inert = true;
                frame.arm_non_inert_a5 = true;
                frame.pending_chains.clear();
                frame.pending_equal_deltas.clear();
            }
            if frame.arm_impossible_unresolvable && !frame.arm_has_lex_error {
                // Impossible arm under A1/A3'-unresolvable: discard its local
                // non-inert markers and treat its boundary effect as Transparent.
                boundary_ops.truncate(frame.arm_bops_start);
                direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                direct_assumptions_a5.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                frame.chain_arms.push(ChainArmSummary {
                    cond: frame.cur_cond.take(),
                    brace_depth: 0,
                    brace_min: 0,
                    has_non_brace_hazard: true,
                    has_non_block_head_keyword: true,
                    is_impossible: true,
                    arm_boundary: true,
                });
                return;
            }
            let has_non_brace_hazard = frame.arm_non_inert
                || frame.arm_has_lex_error
                || frame.arm_paren_or_bracket_bad
                || frame.paren_depth != 0
                || frame.bracket_depth != 0;
            frame.chain_arms.push(ChainArmSummary {
                cond: frame.cur_cond.take(),
                brace_depth: frame.brace_depth,
                brace_min: frame.brace_min,
                has_non_brace_hazard,
                has_non_block_head_keyword: frame.arm_has_non_block_head_kw,
                is_impossible: false,
                arm_boundary: frame.arm_ends_boundary,
            });
            if frame.arm_non_inert || frame.brace_depth != 0 || frame.brace_min < 0 {
                frame.chain_non_inert = true;
            }
            if frame.arm_non_inert_a5 || frame.brace_depth != 0 || frame.brace_min < 0 {
                frame.chain_non_inert_a5 = true;
            }
            frame.chain_a5_deps.merge(&frame.arm_a5_deps);
            live_children.append(&mut frame.arm_children);
            direct_sm_files.append(&mut frame.arm_sm_files);
            direct_assumptions.insert(frame.arm_assumptions);
            direct_assumptions_a5.insert(frame.arm_assumptions_a5);
        };

    while i < events.len() {
        match &events[i] {
            ScanEvent::Cond { .. } => {
                let ck = raw.cond_kinds[c_idx];
                let norm = raw.cond_norms.get(c_idx).cloned().flatten();
                c_idx += 1;
                match ck {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        if let Some(outer) = stack.last_mut() {
                            outer.arm_undef_only = ArmUndefState::Other;
                        }
                        let inherited_undef = stack
                            .last()
                            .map_or_else(|| top_known_undef.clone(), |f| f.known_undef.clone());
                        boundary_ops.push(BoundaryOp::PushCond);
                        let arm_bops_start = boundary_ops.len();
                        stack.push(SkippedCondFrame {
                            cur_cond: norm,
                            brace_depth: 0,
                            brace_min: 0,
                            paren_depth: 0,
                            bracket_depth: 0,
                            arm_paren_or_bracket_bad: false,
                            arm_has_non_block_head_kw: false,
                            arm_ends_boundary: true,
                            arm_non_inert: false,
                            arm_non_inert_a5: false,
                            arm_has_lex_error: false,
                            arm_impossible_unresolvable: false,
                            arm_children: Vec::new(),
                            arm_sm_files: Vec::new(),
                            arm_assumptions: PlacementAssumptions::NONE,
                            arm_assumptions_a5: PlacementAssumptions::NONE,
                            arm_a5_deps: A5Deps::None,
                            arm_bops_start,
                            arm_undef_only: ArmUndefState::Empty,
                            has_else: false,
                            chain_non_inert: false,
                            chain_non_inert_a5: false,
                            chain_a5_deps: A5Deps::None,
                            chain_arms: Vec::new(),
                            chain_macro_ops: Vec::new(),
                            chain_opaque_macro_effect: false,
                            pending_chains: Vec::new(),
                            pending_equal_deltas: Vec::new(),
                            known_undef: inherited_undef,
                            chain_defined_syms: FxHashSet::default(),
                        });
                    }
                    CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
                        let parent_undef = stack.len().checked_sub(2).map_or_else(
                            || top_known_undef.clone(),
                            |idx| stack[idx].known_undef.clone(),
                        );
                        if let Some(frame) = stack.last_mut() {
                            finish_skipped_arm(
                                frame,
                                &mut boundary_ops,
                                &mut live_children,
                                &mut direct_sm_files,
                                &mut direct_assumptions,
                                &mut direct_assumptions_a5,
                            );
                            boundary_ops
                                .push(BoundaryOp::NextArm { is_else: ck == CondKind::Else });
                            if ck == CondKind::Else {
                                frame.has_else = true;
                            }
                            frame.cur_cond = norm;
                            frame.brace_depth = 0;
                            frame.brace_min = 0;
                            frame.paren_depth = 0;
                            frame.bracket_depth = 0;
                            frame.arm_paren_or_bracket_bad = false;
                            frame.arm_has_non_block_head_kw = false;
                            frame.arm_ends_boundary = true;
                            frame.arm_non_inert = false;
                            frame.arm_non_inert_a5 = false;
                            frame.arm_has_lex_error = false;
                            frame.arm_impossible_unresolvable = false;
                            frame.arm_children.clear();
                            frame.arm_sm_files.clear();
                            frame.arm_assumptions = PlacementAssumptions::NONE;
                            frame.arm_assumptions_a5 = PlacementAssumptions::NONE;
                            frame.arm_a5_deps = A5Deps::None;
                            frame.arm_bops_start = boundary_ops.len();
                            frame.arm_undef_only = ArmUndefState::Other;
                            frame.known_undef = parent_undef;
                        } else {
                            top_non_inert = true;
                            top_non_inert_a5 = true;
                        }
                    }
                    CondKind::Endif => {
                        if let Some(mut frame) = stack.pop() {
                            let single_arm_undef = if frame.chain_arms.is_empty() && !frame.has_else
                            {
                                is_single_arm_ifdef_undef(
                                    frame.cur_cond.as_ref(),
                                    defined_sym,
                                    frame.arm_undef_only,
                                )
                            } else {
                                None
                            };
                            finish_skipped_arm(
                                &mut frame,
                                &mut boundary_ops,
                                &mut live_children,
                                &mut direct_sm_files,
                                &mut direct_assumptions,
                                &mut direct_assumptions_a5,
                            );
                            boundary_ops.push(BoundaryOp::PopCond);
                            // Propagate `#define` invalidations and unconditional
                            // `#ifdef M / #undef M / #endif` to enclosing scope.
                            let parent_undef = stack
                                .last_mut()
                                .map_or(&mut top_known_undef, |f| &mut f.known_undef);
                            if frame.chain_opaque_macro_effect {
                                parent_undef.clear();
                            } else {
                                for s in &frame.chain_defined_syms {
                                    parent_undef.remove(s);
                                }
                            }
                            if let Some(m) = single_arm_undef
                                && !table.all_unstable
                                && !table.pragma_pushed_or_popped.contains(&m)
                            {
                                parent_undef.insert(m);
                            }
                            // Propagate macro ops from inner chain to enclosing frames.
                            for outer in &mut stack {
                                outer.chain_macro_ops.extend(frame.chain_macro_ops.iter().copied());
                                outer
                                    .chain_defined_syms
                                    .extend(frame.chain_defined_syms.iter().copied());
                                outer.chain_opaque_macro_effect |= frame.chain_opaque_macro_effect;
                                for p in &mut outer.pending_chains {
                                    if frame.chain_opaque_macro_effect
                                        || frame.chain_macro_ops.iter().any(|s| p.deps.contains(s))
                                    {
                                        p.between_tainted = true;
                                    }
                                }
                            }
                            for p in &mut top_pending_chains {
                                if frame.chain_opaque_macro_effect
                                    || frame.chain_macro_ops.iter().any(|s| p.deps.contains(s))
                                {
                                    p.between_tainted = true;
                                }
                            }
                            if frame.chain_arms.iter().any(|a| a.has_non_block_head_keyword)
                                && let Some(outer) = stack.last_mut()
                            {
                                outer.arm_has_non_block_head_kw = true;
                            }
                            if frame.chain_non_inert {
                                let parent_pending = stack
                                    .last_mut()
                                    .map_or(&mut top_pending_chains, |f| &mut f.pending_chains);
                                // Check if this chain closes the top pending opener chain.
                                let matched_close = parent_pending.last().is_some_and(|open| {
                                    chains_pair_match(
                                        &open.arms,
                                        &frame.chain_arms,
                                        open.between_brace_depth,
                                        open.between_brace_min,
                                        open.between_tainted,
                                    )
                                });
                                if matched_close {
                                    parent_pending.pop();
                                    direct_assumptions
                                        .insert(PlacementAssumptions::R1_PAIRED_CHAINS);
                                    direct_assumptions_a5
                                        .insert(PlacementAssumptions::R1_PAIRED_CHAINS);
                                } else if let Some(d) =
                                    classify_equal_delta_chain(&frame.chain_arms, frame.has_else)
                                {
                                    // Equal-delta chain: add `+d` braces to enclosing
                                    // scope and require matching closing `}`s.
                                    if let Some(outer) = stack.last_mut() {
                                        outer.brace_depth += d;
                                        for p in &mut outer.pending_chains {
                                            p.between_brace_depth += d;
                                        }
                                        for eq in &mut outer.pending_equal_deltas {
                                            eq.depth_to_close += d;
                                        }
                                        outer.pending_equal_deltas.push(PendingEqualDelta {
                                            hazard_idx: None,
                                            depth_to_close: d,
                                            tainted: false,
                                        });
                                    } else {
                                        top_brace_depth += d;
                                        for p in &mut top_pending_chains {
                                            p.between_brace_depth += d;
                                        }
                                        for eq in &mut top_pending_equal_deltas {
                                            eq.depth_to_close += d;
                                        }
                                        top_pending_equal_deltas.push(PendingEqualDelta {
                                            hazard_idx: None,
                                            depth_to_close: d,
                                            tainted: false,
                                        });
                                    }
                                    direct_assumptions
                                        .insert(PlacementAssumptions::R1_EQUAL_DELTA_CHAIN);
                                    direct_assumptions_a5
                                        .insert(PlacementAssumptions::R1_EQUAL_DELTA_CHAIN);
                                } else if let Some(deps) = classify_opening_chain_deps(
                                    table,
                                    interner,
                                    &frame.chain_arms,
                                    &frame.chain_macro_ops,
                                    frame.chain_opaque_macro_effect,
                                ) {
                                    parent_pending.push(SkippedPendingChain {
                                        arms: frame.chain_arms,
                                        deps,
                                        between_brace_depth: 0,
                                        between_brace_min: 0,
                                        between_tainted: false,
                                    });
                                } else {
                                    for p in parent_pending.iter_mut() {
                                        p.between_tainted = true;
                                    }
                                    if let Some(outer) = stack.last_mut() {
                                        outer.arm_non_inert = true;
                                        if frame.chain_non_inert_a5 {
                                            outer.arm_non_inert_a5 = true;
                                            for eq in &mut outer.pending_equal_deltas {
                                                eq.tainted = true;
                                            }
                                        } else {
                                            outer.arm_a5_deps.merge(&frame.chain_a5_deps);
                                        }
                                    } else {
                                        top_non_inert = true;
                                        if frame.chain_non_inert_a5 {
                                            top_non_inert_a5 = true;
                                            for eq in &mut top_pending_equal_deltas {
                                                eq.tainted = true;
                                            }
                                        } else {
                                            top_a5_deps.merge(&frame.chain_a5_deps);
                                        }
                                    }
                                }
                            }
                        } else {
                            top_non_inert = true;
                            top_non_inert_a5 = true;
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::Include { .. } => {
                let edge = &raw.child_edges[e_idx];
                e_idx += 1;
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                    frame.arm_has_non_block_head_kw = true;
                }
                // Any non-unresolvable child include inside a skipped header may
                // define/undef macros, clearing `known_undef` and tainting open chains.
                let mark_opaque = !matches!(edge, SkippedChildEdge::NotFound);
                if mark_opaque {
                    top_known_undef.clear();
                    for f in &mut stack {
                        f.known_undef.clear();
                        f.chain_opaque_macro_effect = true;
                        for p in &mut f.pending_chains {
                            p.between_tainted = true;
                        }
                    }
                    for p in &mut top_pending_chains {
                        p.between_tainted = true;
                    }
                }
                match edge {
                    SkippedChildEdge::Opaque => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_non_inert = true;
                            frame.arm_non_inert_a5 = true;
                            frame.arm_ends_boundary = false;
                            for eq in &mut frame.pending_equal_deltas {
                                eq.tainted = true;
                            }
                        } else {
                            top_non_inert = true;
                            top_non_inert_a5 = true;
                            for eq in &mut top_pending_equal_deltas {
                                eq.tainted = true;
                            }
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    SkippedChildEdge::NotFound => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_impossible_unresolvable = true;
                            frame.arm_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            frame
                                .arm_assumptions_a5
                                .insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                        } else {
                            direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            direct_assumptions_a5.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                        }
                    }
                    SkippedChildEdge::PlatformSystem { sm_file } => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                            frame.arm_assumptions_a5.insert(PlacementAssumptions::A2_PLATFORM);
                            if let Some(f) = *sm_file {
                                frame.arm_sm_files.push(f);
                            }
                        } else {
                            direct_assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                            direct_assumptions_a5.insert(PlacementAssumptions::A2_PLATFORM);
                            if let Some(f) = *sm_file {
                                direct_sm_files.push(f);
                            }
                        }
                    }
                    SkippedChildEdge::UserHeader(ck) => {
                        let child_imp = impossible_map.get(ck).copied().unwrap_or(false);
                        if child_imp {
                            if let Some(frame) = stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                                frame
                                    .arm_assumptions
                                    .insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                                frame
                                    .arm_assumptions_a5
                                    .insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            } else {
                                direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                                direct_assumptions_a5
                                    .insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            }
                        } else {
                            if let Some(frame) = stack.last_mut() {
                                frame.arm_children.push(ck.clone());
                                frame
                                    .arm_assumptions
                                    .insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                                frame
                                    .arm_assumptions_a5
                                    .insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                                frame.arm_ends_boundary = false;
                            } else {
                                live_children.push(ck.clone());
                                direct_assumptions.insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                                direct_assumptions_a5
                                    .insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                            }
                            boundary_ops.push(BoundaryOp::Child(ck.clone()));
                        }
                    }
                }
                i += 1;
            }
            &ScanEvent::MacroOp { sym, is_define, .. } => {
                if is_define {
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_undef_only = ArmUndefState::Other;
                        frame.known_undef.remove(&sym);
                        frame.chain_defined_syms.insert(sym);
                    } else {
                        top_known_undef.remove(&sym);
                    }
                } else if let Some(frame) = stack.last_mut() {
                    if !table.all_unstable && !table.pragma_pushed_or_popped.contains(&sym) {
                        frame.known_undef.insert(sym);
                    }
                    frame.arm_undef_only = match frame.arm_undef_only {
                        ArmUndefState::Empty => ArmUndefState::Undef(sym),
                        ArmUndefState::Undef(prev) if prev == sym => ArmUndefState::Undef(sym),
                        _ => ArmUndefState::Other,
                    };
                } else if !table.all_unstable && !table.pragma_pushed_or_popped.contains(&sym) {
                    top_known_undef.insert(sym);
                }
                for f in &mut stack {
                    f.chain_macro_ops.push(sym);
                    for p in &mut f.pending_chains {
                        if p.deps.contains(&sym) {
                            p.between_tainted = true;
                        }
                    }
                }
                for p in &mut top_pending_chains {
                    if p.deps.contains(&sym) {
                        p.between_tainted = true;
                    }
                }
                i += 1;
            }
            ScanEvent::InertDir { .. } => {
                i += 1;
            }
            ScanEvent::NonInertDir { .. } => {
                top_known_undef.clear();
                for f in &mut stack {
                    f.known_undef.clear();
                }
                for p in stack
                    .last_mut()
                    .map_or(&mut top_pending_chains, |f| &mut f.pending_chains)
                    .iter_mut()
                {
                    p.between_tainted = true;
                }
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                    frame.arm_non_inert = true;
                    frame.arm_non_inert_a5 = true;
                    for eq in &mut frame.pending_equal_deltas {
                        eq.tainted = true;
                    }
                } else {
                    top_non_inert = true;
                    top_non_inert_a5 = true;
                    for eq in &mut top_pending_equal_deltas {
                        eq.tainted = true;
                    }
                }
                i += 1;
            }
            ScanEvent::LexError { .. } => {
                top_known_undef.clear();
                for f in &mut stack {
                    f.known_undef.clear();
                }
                for p in stack
                    .last_mut()
                    .map_or(&mut top_pending_chains, |f| &mut f.pending_chains)
                    .iter_mut()
                {
                    p.between_tainted = true;
                }
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                    frame.arm_has_lex_error = true;
                    frame.arm_non_inert = true;
                    frame.arm_non_inert_a5 = true;
                    frame.arm_ends_boundary = false;
                    for eq in &mut frame.pending_equal_deltas {
                        eq.tainted = true;
                    }
                } else {
                    top_non_inert = true;
                    top_non_inert_a5 = true;
                    for eq in &mut top_pending_equal_deltas {
                        eq.tainted = true;
                    }
                }
                boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                i += 1;
            }
            &ScanEvent::Punct { punct, .. } => {
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                match punct {
                    Punct::LBrace => {
                        if let Some(frame) = stack.last_mut() {
                            frame.brace_depth += 1;
                            frame.arm_ends_boundary = true;
                            for p in &mut frame.pending_chains {
                                p.between_brace_depth += 1;
                            }
                            for eq in &mut frame.pending_equal_deltas {
                                eq.depth_to_close += 1;
                            }
                        } else {
                            top_brace_depth += 1;
                            for p in &mut top_pending_chains {
                                p.between_brace_depth += 1;
                            }
                            for eq in &mut top_pending_equal_deltas {
                                eq.depth_to_close += 1;
                            }
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    Punct::RBrace => {
                        if let Some(frame) = stack.last_mut() {
                            frame.brace_depth -= 1;
                            frame.brace_min = frame.brace_min.min(frame.brace_depth);
                            frame.arm_ends_boundary = true;
                            for p in &mut frame.pending_chains {
                                p.between_brace_depth -= 1;
                                p.between_brace_min =
                                    p.between_brace_min.min(p.between_brace_depth);
                            }
                            let mut any_tainted_close = false;
                            frame.pending_equal_deltas.retain_mut(|eq| {
                                eq.depth_to_close -= 1;
                                if eq.depth_to_close <= 0 {
                                    if eq.tainted {
                                        any_tainted_close = true;
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if any_tainted_close {
                                frame.arm_non_inert = true;
                                frame.arm_non_inert_a5 = true;
                            }
                        } else {
                            top_brace_depth -= 1;
                            top_brace_min = top_brace_min.min(top_brace_depth);
                            for p in &mut top_pending_chains {
                                p.between_brace_depth -= 1;
                                p.between_brace_min =
                                    p.between_brace_min.min(p.between_brace_depth);
                            }
                            let mut any_tainted_close = false;
                            top_pending_equal_deltas.retain_mut(|eq| {
                                eq.depth_to_close -= 1;
                                if eq.depth_to_close <= 0 {
                                    if eq.tainted {
                                        any_tainted_close = true;
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if any_tainted_close {
                                top_non_inert = true;
                                top_non_inert_a5 = true;
                            }
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    Punct::Semi => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_ends_boundary = true;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    Punct::LParen => {
                        if let Some(frame) = stack.last_mut() {
                            frame.paren_depth += 1;
                            frame.arm_ends_boundary = false;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    Punct::RParen => {
                        if let Some(frame) = stack.last_mut() {
                            frame.paren_depth -= 1;
                            if frame.paren_depth < 0 {
                                frame.arm_paren_or_bracket_bad = true;
                            }
                            frame.arm_ends_boundary = false;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    Punct::LSquare => {
                        if let Some(frame) = stack.last_mut() {
                            frame.bracket_depth += 1;
                            frame.arm_ends_boundary = false;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    Punct::RSquare => {
                        if let Some(frame) = stack.last_mut() {
                            frame.bracket_depth -= 1;
                            if frame.bracket_depth < 0 {
                                frame.arm_paren_or_bracket_bad = true;
                            }
                            frame.arm_ends_boundary = false;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    _ => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_ends_boundary = false;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                }
                i += 1;
            }
            ScanEvent::StringTok { .. }
            | ScanEvent::PpNumber(_)
            | ScanEvent::CharLit
            | ScanEvent::OtherTok => {
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                    frame.arm_ends_boundary = false;
                }
                boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                i += 1;
            }
            &ScanEvent::Ident { sym, span } => {
                if let Some(frame) = stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                if sym == pragma_op_sym
                    && let [
                        ScanEvent::Punct { punct: Punct::LParen, .. },
                        ScanEvent::StringTok { pragma_inert, .. },
                        ScanEvent::Punct { punct: Punct::RParen, .. },
                        ..,
                    ] = &events[i + 1..]
                {
                    if !*pragma_inert {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_non_inert = true;
                            frame.arm_non_inert_a5 = true;
                            for eq in &mut frame.pending_equal_deltas {
                                eq.tainted = true;
                            }
                        } else {
                            top_non_inert = true;
                            top_non_inert_a5 = true;
                            for eq in &mut top_pending_equal_deltas {
                                eq.tainted = true;
                            }
                        }
                    }
                    i += 4;
                    continue;
                }

                if is_non_block_head_keyword(interner.as_str(sym))
                    && let Some(frame) = stack.last_mut()
                {
                    frame.arm_has_non_block_head_kw = true;
                }

                // If `sym` is locally provably `#undef`'d (unconditional `#undef`
                // or `#ifdef M / #undef M / #endif` with no intervening `#define`
                // or `#include`), or all its TU definitions are closed local
                // `#define`/`#undef` brackets outside this skipped header, it
                // cannot expand as a macro in any `C'`.
                let locally_undef = !table.all_unstable
                    && !table.pragma_pushed_or_popped.contains(&sym)
                    && stack.last().map_or(&top_known_undef, |f| &f.known_undef).contains(&sym);
                let outside_closed_bracket = table.entries.get(&sym).is_some_and(|e| {
                    e.is_provably_undef_at(None, Loc::INVALID, any_unread_skipped_include)
                });
                if locally_undef || outside_closed_bracket {
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_ends_boundary = false;
                    }
                    boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    i += 1;
                    continue;
                }

                let Some(entry) = table.entries.get(&sym).filter(|e| e.has_def() || e.is_open())
                else {
                    if table.observed_ft_arms.contains_key(&sym) {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_non_inert = true;
                            frame.arm_non_inert_a5 = true;
                        } else {
                            top_non_inert = true;
                            top_non_inert_a5 = true;
                        }
                    }
                    if table.feature_test_exempted.contains(&sym) {
                        if let Some(frame) = stack.last_mut() {
                            frame
                                .arm_assumptions
                                .insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                            frame
                                .arm_assumptions_a5
                                .insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                        } else {
                            direct_assumptions
                                .insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                            direct_assumptions_a5
                                .insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                        }
                    }
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_ends_boundary = false;
                    }
                    boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    i += 1;
                    continue;
                };

                if (entry.has_scope_keyword || entry.has_type_head_keyword)
                    && let Some(frame) = stack.last_mut()
                {
                    frame.arm_has_non_block_head_kw = true;
                }

                let mut is_hot = entry.hot || !entry.observed_ft_a6.is_none();
                let mut is_hot_a5 = entry.hot_a5 || !entry.observed_ft_a6.is_none();
                let mut mention_a5_deps =
                    if entry.hot && !entry.hot_a5 { entry.a5_deps.clone() } else { A5Deps::None };
                let mut is_unstable = entry.unstable || table.all_unstable;

                let mut next_i = i + 1;
                let mut num_groups = 0u32;
                let mut all_groups_literal_only = true;
                let mut first_group_pp_mask = 0u64;
                let mut first_group_all_pp = false;
                let mut arg_hot = false;
                let mut arg_unstable = false;
                let mut arg_stopped = false;
                let mut arg_scope_kw_or_bracket = false;
                let mut arg_macro_mention = false;
                let mut arg_boundary_hazard = false;
                while matches!(
                    events.get(next_i),
                    Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                ) {
                    num_groups += 1;
                    let arg_scan = scan_macro_group(
                        events,
                        next_i,
                        interner,
                        table,
                        va_opt_sym,
                        true,
                        None,
                        None,
                        any_unread_skipped_include,
                        None,
                    );
                    next_i = arg_scan.end_i;
                    if num_groups == 1 {
                        first_group_pp_mask = arg_scan.piece_pp_mask;
                        first_group_all_pp = arg_scan.all_pieces_end_pp_number;
                    }
                    all_groups_literal_only &= arg_scan.literal_only;
                    if arg_scan.hot_cause.is_some() {
                        arg_hot = true;
                        is_hot = true;
                    }
                    if arg_scan.hot_a5_cause.is_some() {
                        is_hot_a5 = true;
                    }
                    mention_a5_deps.merge(&arg_scan.a5_deps);
                    if arg_scan.has_unstable {
                        arg_unstable = true;
                        is_unstable = true;
                    }
                    if arg_scan.has_scope_keyword || arg_scan.bracket_unbalanced {
                        arg_scope_kw_or_bracket = true;
                    }
                    if arg_scan.has_macro_mention {
                        arg_macro_mention = true;
                    }
                    if arg_scan.has_boundary_arg_hazard {
                        arg_boundary_hazard = true;
                    }
                    if (arg_scan.has_scope_keyword || arg_scan.has_non_block_head_kw)
                        && let Some(frame) = stack.last_mut()
                    {
                        frame.arm_has_non_block_head_kw = true;
                    }
                    if arg_scan.stopped_early {
                        arg_stopped = true;
                        break;
                    }
                }

                let static_paste_closed = entry.static_paste_eligible
                    && !arg_hot
                    && !arg_unstable
                    && !arg_stopped
                    && entry.first_canon.as_ref().is_some_and(|canon| {
                        eval_static_paste_mention(
                            scratch_sm,
                            interner,
                            opts,
                            table,
                            pragma_op_sym,
                            va_opt_sym,
                            defined_sym,
                            canon,
                            events,
                            i + 1,
                            num_groups,
                        )
                    });
                if static_paste_closed {
                    is_hot = false;
                    is_hot_a5 = false;
                    mention_a5_deps = A5Deps::None;
                    is_unstable = false;
                } else if entry.a7_closed {
                    if table.a7.as_ref().is_some_and(|a| !a.use_site(true, span.lo)) {
                        is_hot = true;
                        is_hot_a5 = true;
                        is_unstable = true;
                    }
                } else if entry.paste_star {
                    let closed = !entry.unclosable_paste
                        && if num_groups == 0 {
                            !entry.any_func_like
                        } else if entry.paste_lhs_all {
                            num_groups == 1 && all_groups_literal_only && first_group_all_pp
                        } else if entry.paste_lhs_params != 0 {
                            num_groups == 1
                                && all_groups_literal_only
                                && (first_group_pp_mask & entry.paste_lhs_params)
                                    == entry.paste_lhs_params
                        } else {
                            all_groups_literal_only
                        };
                    if !closed {
                        is_hot = true;
                        is_hot_a5 = true;
                    }
                }

                // Rule 1 function-like call-site check for unstable user macros
                // and open macros invoked with arguments.
                if (!entry.is_platform()
                    && entry.user_def
                    && is_unstable
                    && entry.any_func_like
                    && (num_groups == 0 || arg_stopped || arg_scope_kw_or_bracket))
                    || (entry.is_effective_open()
                        && num_groups > 0
                        && (arg_stopped || arg_scope_kw_or_bracket))
                {
                    is_hot = true;
                    is_hot_a5 = true;
                }

                if is_hot {
                    for p in stack
                        .last_mut()
                        .map_or(&mut top_pending_chains, |f| &mut f.pending_chains)
                        .iter_mut()
                    {
                        p.between_tainted = true;
                    }
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_non_inert = true;
                        if is_hot_a5 {
                            frame.arm_non_inert_a5 = true;
                            for eq in &mut frame.pending_equal_deltas {
                                eq.tainted = true;
                            }
                        } else {
                            frame.arm_a5_deps.merge(&mention_a5_deps);
                        }
                    } else {
                        top_non_inert = true;
                        if is_hot_a5 {
                            top_non_inert_a5 = true;
                            for eq in &mut top_pending_equal_deltas {
                                eq.tainted = true;
                            }
                        } else {
                            top_a5_deps.merge(&mention_a5_deps);
                        }
                    }
                } else if !entry.is_platform() && entry.user_def && is_unstable {
                    let mut a = PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO;
                    if entry.uses_ft_exempted {
                        a.insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                    }
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_assumptions.insert(a);
                        frame.arm_assumptions_a5.insert(a);
                    } else {
                        direct_assumptions.insert(a);
                        direct_assumptions_a5.insert(a);
                    }
                }

                let arg_boundary_clean = !arg_hot
                    && !arg_stopped
                    && !arg_scope_kw_or_bracket
                    && !arg_macro_mention
                    && !arg_boundary_hazard;
                // An object-like macro directly followed by a `(` group in
                // running text may end in a function-like macro name that
                // rescan invokes with that group, so it never establishes or
                // preserves a declaration boundary.
                let obj_followed_by_paren = !entry.any_func_like && num_groups != 0;
                let func_bad_call = entry.any_func_like && (!arg_boundary_clean || num_groups != 1);
                let boundary_call_shape_ok = !obj_followed_by_paren && !func_bad_call;
                let beff = if !is_unstable && !entry.paste_star {
                    if obj_followed_by_paren
                        || (func_bad_call
                            && matches!(
                                entry.boundary_effect,
                                BoundaryEffect::EndsAtBoundary | BoundaryEffect::PreservesBoundary
                            ))
                    {
                        BoundaryEffect::NonBoundary
                    } else {
                        entry.boundary_effect
                    }
                } else if static_paste_closed
                    && boundary_call_shape_ok
                    && entry
                        .first_canon
                        .as_ref()
                        .is_some_and(|c| table.canon_ends_at_boundary(interner, c, true))
                {
                    BoundaryEffect::EndsAtBoundary
                } else if !is_hot
                    && boundary_call_shape_ok
                    && entry.user_def
                    && !entry.unstable_local
                    && !entry.paste_star
                    && !entry.breaks_b()
                {
                    entry.guaranteed_boundary_effect
                } else {
                    BoundaryEffect::NonBoundary
                };
                if let Some(frame) = stack.last_mut() {
                    match beff {
                        BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => {}
                        BoundaryEffect::EndsAtBoundary => frame.arm_ends_boundary = true,
                        BoundaryEffect::NonBoundary => frame.arm_ends_boundary = false,
                    }
                }
                if !matches!(beff, BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary)
                {
                    boundary_ops.push(BoundaryOp::Set(beff));
                }

                i = next_i;
            }
        }
    }

    if !top_pending_chains.is_empty() || !top_pending_equal_deltas.is_empty() {
        top_non_inert = true;
        top_non_inert_a5 = true;
    }

    let local_inert =
        !top_non_inert && stack.is_empty() && top_brace_depth == 0 && top_brace_min >= 0;
    let local_inert_a5 =
        !top_non_inert_a5 && stack.is_empty() && top_brace_depth == 0 && top_brace_min >= 0;

    SkippedFileLocal {
        local_inert,
        local_inert_a5,
        live_children,
        direct_sm_files,
        direct_assumptions,
        direct_assumptions_a5,
        direct_a5_deps: top_a5_deps,
        boundary_ops,
    }
}

fn build_skipped_file_summary(
    root: &SkippedTargetKey,
    files: &FxHashMap<SkippedTargetKey, SkippedFileRaw>,
    local_eval: &FxHashMap<&SkippedTargetKey, SkippedFileLocal>,
    impossible_map: &FxHashMap<&SkippedTargetKey, bool>,
    boundary_map: &FxHashMap<&SkippedTargetKey, BoundaryEffect>,
) -> SkippedFileSummary {
    if impossible_map.get(root).copied().unwrap_or(false) {
        return SkippedFileSummary {
            inert: true,
            inert_a5: true,
            impossible_unresolvable: true,
            boundary: BoundaryEffect::Transparent,
            sm_files: Vec::new(),
            macro_ops: Vec::new(),
            assumptions: PlacementAssumptions::A1_A3_UNRESOLVABLE,
            assumptions_a5: PlacementAssumptions::A1_A3_UNRESOLVABLE,
            a5_deps: A5Deps::None,
        };
    }

    let mut visited: FxHashSet<&SkippedTargetKey> = FxHashSet::default();
    let mut worklist: Vec<&SkippedTargetKey> = vec![root];
    let mut inert = true;
    let mut inert_a5 = true;
    let mut sm_files_set: FxHashSet<FileId> = FxHashSet::default();
    let mut macro_ops: Vec<(Symbol, bool)> = Vec::new();
    let mut assumptions = PlacementAssumptions::R1_TRANSITIVE_LEX;
    let mut assumptions_a5 = PlacementAssumptions::R1_TRANSITIVE_LEX;
    let mut a5_deps = A5Deps::None;

    while let Some(k) = worklist.pop() {
        if !visited.insert(k) {
            continue;
        }
        let (Some(raw), Some(loc)) = (files.get(k), local_eval.get(k)) else {
            inert = false;
            inert_a5 = false;
            break;
        };
        if !loc.local_inert {
            inert = false;
        }
        if !loc.local_inert_a5 {
            inert_a5 = false;
            break;
        }
        assumptions.insert(loc.direct_assumptions);
        assumptions_a5.insert(loc.direct_assumptions_a5);
        a5_deps.merge(&loc.direct_a5_deps);
        for &f in &loc.direct_sm_files {
            sm_files_set.insert(f);
        }
        macro_ops.extend(raw.macro_ops.iter().copied());
        for ck in &loc.live_children {
            if !visited.contains(ck) {
                worklist.push(ck);
            }
        }
    }

    let boundary = if inert || inert_a5 {
        boundary_map.get(root).copied().unwrap_or(BoundaryEffect::NonBoundary)
    } else {
        BoundaryEffect::NonBoundary
    };

    SkippedFileSummary {
        inert,
        inert_a5,
        impossible_unresolvable: false,
        boundary,
        sm_files: sm_files_set.into_iter().collect(),
        macro_ops,
        assumptions,
        assumptions_a5,
        a5_deps,
    }
}

impl ConfigScopeIndex {
    #[allow(clippy::too_many_lines)]
    fn build(
        ast: &Ast,
        sm: &SourceManager,
        pp: &PpRecord,
        index: &PlacementIndex,
        enable_a7: bool,
        enable_observed: bool,
    ) -> Self {
        let Some(opts) = ast.placement_lex_options else {
            return Self {
                macro_sites: provenance::Index::default(),
                skipped_sources: None,
                a7: a7::Index::default(),
                definition_credits: FxHashMap::default(),
                open_names: None,
                observed_ft_wrapper_arms: FxHashMap::default(),
                has_bmi_image: true,
                any_unread_skipped_include: false,
                defined_in_macro: DefinedInMacro::Absent,
                cond_arm_map: CondArmMap::default(),
                instances: FxHashMap::default(),
                tu_system_instances: FxHashSet::default(),
                system_includes_user: FxHashSet::default(),
                prefix_bases: FxHashSet::default(),
                prefix_order: Vec::new(),
                inc_sites: Vec::new(),
                open_operands: FxHashMap::default(),
                known_entered_bases: FxHashSet::default(),
                file_ends_at_boundary: FxHashMap::default(),
                file_live_ends_at_boundary: FxHashMap::default(),
                file_live_boundary_a6_deps: FxHashMap::default(),
                file_assumptions: FxHashMap::default(),
                file_observed_ft_a6: FxHashMap::default(),
                file_live_shielded_instances: FxHashMap::default(),
                rule_e_skipped_assumptions: Vec::new(),
                rule_e_a5_skipped_sites: Vec::new(),
                all_unstable: true,
                pragma_pushed_or_popped: FxHashSet::default(),
                pure_split_openers: FxHashMap::default(),
                pure_split_closers: FxHashMap::default(),
                numeric_fallback_candidates: FxHashSet::default(),
                numeric_fallback_unread_inc_a6: A6Deps::None,
                numeric_fallback_proofs: OnceLock::new(),
                hosted_stdint_a6_deps: A6Deps::None,
                conditional_members: FxHashMap::default(),
            };
        };

        let has_bmi_image = !pp.images().is_empty();

        // Pre-bucket `pp.conds()` by instance base `Loc`, and build the stable
        // per-file conditional chain/arm map for A6 (WP-5282).
        let mut conds_by_base: FxHashMap<Loc, Vec<CondIx>> = FxHashMap::default();
        for (i, row) in pp.conds().iter().enumerate() {
            if let Some((b, _)) = sm.entry_bounds(row.hash) {
                conds_by_base.entry(b).or_default().push(CondIx::from_index(i));
            }
        }
        let cond_arm_map = CondArmMap::build(sm, pp, &conds_by_base);

        // Map `#include` directive expansion `#` Loc -> index in `pp.incs()`.
        let mut inc_by_hash: FxHashMap<Loc, usize> = FxHashMap::default();
        for (i, inc) in pp.incs().iter().enumerate() {
            if inc.kind != IncKind::CommandLine && inc.kind != IncKind::HeaderImport {
                inc_by_hash.entry(sm.expansion_loc(inc.hash)).or_insert(i);
            }
        }

        // Track prefix main files and command-line `-include`/`-imacros` bases
        // in TU order.
        let mut prefix_order: Vec<Loc> = Vec::new();
        let prefix_set: FxHashSet<Loc> = pp
            .prefix_main_files()
            .iter()
            .map(|&f| {
                let b = sm.loc(f, 0);
                prefix_order.push(b);
                b
            })
            .collect();
        let mut cmdline_bases: FxHashSet<Loc> = FxHashSet::default();
        for inc in pp.incs() {
            if inc.kind == IncKind::CommandLine {
                let key = match inc.outcome {
                    IncOutcome::Entered { base } => {
                        cmdline_bases.insert(base);
                        base
                    }
                    _ => inc.hash,
                };
                if !prefix_order.contains(&key) {
                    prefix_order.push(key);
                }
            }
        }

        let interner = Interner::new();
        let mut table = NameTable::new();
        if enable_a7 {
            table.a7 = Some(Box::default());
        }
        if enable_observed {
            let mut live = NameTable::new();
            if enable_a7 {
                live.a7 = Some(Box::default());
            }
            table.observed = Some(Box::new(live));
        }
        let mut deferred = Pass1Deferred::default();

        // Pass 1a: lex `<built-in>` virtual buffers. Predefines before
        // `<command line>` (and after `# 1 "<built-in>" 2`) are platform text
        // (A2'); definitions/undefs inside `<command line>` are `-D`/`-U` (A3').
        for file in sm.file_ids() {
            if sm.is_virtual(file) && sm.file_name(file) == "<built-in>" {
                lex_builtin_buffer(sm, &interner, file, opts, &mut table);
            }
        }

        // Collect all user and TU-scope system-header instances, and detect
        // any TU-scope system header that transitively includes a non-system file.
        let mut to_scan: Vec<ScanTarget> = Vec::new();
        let mut sys_files: Vec<(FileId, Loc)> = Vec::new();
        let mut seen_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut tu_system_instances: FxHashSet<Loc> = FxHashSet::default();
        let mut system_includes_user: FxHashSet<Loc> = FxHashSet::default();
        let mut seen_sys_files: FxHashSet<FileId> = FxHashSet::default();
        let mut prefix_bases: FxHashSet<Loc> = FxHashSet::default();

        if let Some(main) = pp.main_file() {
            let base = sm.loc(main, 0);
            if seen_bases.insert(base) {
                to_scan.push(ScanTarget {
                    file: main,
                    base,
                    in_prefix: false,
                    enclosing_non_guard: None,
                    enclosing_non_guard_chains: Vec::new(),
                    enclosing_guard: None,
                });
            }
        }
        for &pf in pp.prefix_main_files() {
            let base = sm.loc(pf, 0);
            if sm.is_in_system_header(base) {
                tu_system_instances.insert(base);
                if seen_sys_files.insert(pf) {
                    sys_files.push((pf, base));
                }
            } else if seen_bases.insert(base) {
                prefix_bases.insert(base);
                to_scan.push(ScanTarget {
                    file: pf,
                    base,
                    in_prefix: true,
                    enclosing_non_guard: None,
                    enclosing_non_guard_chains: Vec::new(),
                    enclosing_guard: None,
                });
            }
        }
        for inc in pp.incs() {
            if inc.kind == IncKind::Embed {
                continue;
            }
            // Check if this live inclusion sits inside a TU-scope system header
            // (or inside an already-tainted descendant of one) and resolved to
            // a non-system file: if so, mark the whole TU-system ancestor chain
            // (and this entered base, if entered) as `system_includes_user`.
            let parent_base_opt = inc.parent().and_then(|pi| match pp.inc(pi).outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            });
            let under_tu_sys = parent_base_opt.is_some_and(|pb| {
                tu_system_instances.contains(&pb) || system_includes_user.contains(&pb)
            });
            if under_tu_sys
                && (!inc.resolved_system
                    || parent_base_opt.is_some_and(|pb| system_includes_user.contains(&pb)))
                && matches!(
                    inc.outcome,
                    IncOutcome::Entered { .. }
                        | IncOutcome::SkippedGuard { .. }
                        | IncOutcome::SkippedOnce
                )
            {
                if let IncOutcome::Entered { base } = inc.outcome {
                    system_includes_user.insert(base);
                }
                let mut p_opt = inc.parent();
                while let Some(pi) = p_opt {
                    let pinc = pp.inc(pi);
                    if let IncOutcome::Entered { base: pbase } = pinc.outcome
                        && (tu_system_instances.contains(&pbase)
                            || system_includes_user.contains(&pbase))
                    {
                        system_includes_user.insert(pbase);
                    }
                    p_opt = pinc.parent();
                }
            }

            let (Some(file), IncOutcome::Entered { base }) = (inc.file, inc.outcome) else {
                continue;
            };
            if (under_tu_sys && inc.resolved_system)
                || is_tu_system_header(sm, index, inc.kind, inc.hash, base, inc.resolved_system)
            {
                tu_system_instances.insert(base);
                if seen_sys_files.insert(file) {
                    sys_files.push((file, base));
                }
                continue;
            }
            if !seen_bases.insert(base) {
                continue;
            }
            let in_prefix =
                is_in_prefix_chain(sm, index, &prefix_set, &cmdline_bases, inc.kind, base);
            if in_prefix {
                prefix_bases.insert(base);
            }
            let (enclosing_non_guard, enclosing_non_guard_chains, enclosing_guard) =
                enclosing_cond_on_include_stack(sm, pp, index, base);
            to_scan.push(ScanTarget {
                file,
                base,
                in_prefix,
                enclosing_non_guard,
                enclosing_non_guard_chains,
                enclosing_guard,
            });
        }

        // Pass 1b (platform): read `#define` lines from TU-scope system headers
        // into `NameTable`. Retain removal and stack operations for binding.
        for (file, base) in &sys_files {
            lex_system_header_into_table(sm, &interner, *file, *base, opts, &mut table);
        }

        // Pass 1b (user): lex every user instance, cross-check `pp.conds()`,
        // collect E (tested names in non-guard conditionals) and user defs.
        // A recursive re-entry of a file whose outer instance has already
        // executed its direct guard `#define` is skipped by the guard in this
        // run (`NotTaken` wrapping the file), equivalent to `SkippedGuard`.
        let mut raw_instances: Vec<RawInstance> = Vec::with_capacity(to_scan.len());
        let mut open_guards: FxHashMap<Loc, (FileId, CondIx, Symbol, Loc)> = FxHashMap::default();
        let mut guard_skipped_reentries: Vec<(Loc, CondIx, Symbol)> = Vec::new();
        for t in to_scan {
            let expected = conds_by_base.get(&t.base).map_or(&[][..], Vec::as_slice);
            if let Some((outer_opener, gsym)) =
                find_guard_skipped_reentry(sm, pp, index, t.file, t.base, expected, &open_guards)
            {
                guard_skipped_reentries.push((t.base, outer_opener, gsym));
                continue;
            }
            let raw = lex_user_instance(
                sm,
                pp,
                &interner,
                t.file,
                t.base,
                opts,
                t.in_prefix,
                t.enclosing_non_guard,
                &t.enclosing_non_guard_chains,
                t.enclosing_guard,
                expected,
                &mut table,
                &mut deferred,
            );
            if let (Some((opener, gsym)), Some(def_hash)) =
                (raw.top_guard_candidate, raw.direct_guard_define_hash)
            {
                open_guards.insert(t.base, (t.file, opener, gsym, def_hash));
            }
            raw_instances.push(raw);
        }

        // Collect every live user file's candidate include-guard `(opener_off,
        // define_off)` so transitive lexing of a skipped `#include` that
        // reaches a live guarded file preserves that file's own include guard.
        let mut file_guard_sites: FxHashMap<FileId, (u32, u32)> = FxHashMap::default();
        for raw in &raw_instances {
            if let (Some((opener, _)), Some(def_hash)) =
                (raw.top_guard_candidate, raw.direct_guard_define_hash)
                && let (Some((fid, opener_off)), Some((dfid, def_off))) =
                    (sm.offset_of(pp.cond(opener).hash), sm.offset_of(def_hash))
                && fid == dfid
            {
                file_guard_sites.insert(fid, (opener_off, def_off));
            }
        }
        let mut skipped_cache = SkippedHeaderCache::new();
        let skipped_lookup = pp.skipped_include_lookup().map(AsRef::as_ref);
        let skipped_to_discover = std::mem::take(&mut deferred.skipped_inc_to_discover);
        for pending in skipped_to_discover {
            skipped_cache.discover_site(
                sm,
                skipped_lookup,
                &interner,
                opts,
                pending.includer_file,
                pending.hash,
                pending.parsed_hdr.as_ref(),
                pending.ng,
                pending.outer_non_live,
                &file_guard_sites,
                &mut table,
                &mut deferred,
            );
        }

        // Confirm include guards: a guard is confirmed only if its macro has an
        // empty replacement list and appears in no body or running text;
        // otherwise its operand joins E and enclosed definitions become unstable.
        let mut confirmed_guards: FxHashSet<CondIx> = FxHashSet::default();
        for &(opener, gsym) in &deferred.guard_candidates {
            let empty_only = !table.has_non_empty_def.contains(&gsym);
            let unused = !table.used_in_body_or_running.contains(&gsym);
            if empty_only && unused {
                confirmed_guards.insert(opener);
            } else {
                table.mark_tested(gsym, (opener, opener));
            }
        }
        for &(sym, opener) in &deferred.defs_in_candidate_guard {
            if !confirmed_guards.contains(&opener) {
                table.mark_unstable(sym, Some((opener, opener)));
            }
        }
        // Resolve deferred Rule 2 feature-test wrapper calls (`W(...)` in `#if`
        // / `#elif` expressions) once all read `#define`s and include guards
        // have been settled, before `table.finalize()`.
        let mut ft_wrappers: FxHashMap<Symbol, usize> = FxHashMap::default();
        let mut observed_ft_wrappers: FxHashMap<Symbol, (usize, A6Deps)> = FxHashMap::default();
        if !table.all_unstable {
            for (&sym, e) in &table.entries {
                if e.user_def
                    && !e.is_open()
                    && !e.platform_def
                    && !e.defined_in_prefix
                    && !e.has_undef
                    && !e.unstable_evidence
                    && !table.pragma_pushed_or_popped.contains(&sym)
                    && let Some(canon) = &e.first_canon
                    && let Some(arity) = pure_feature_test_wrapper_arity(&interner, canon)
                {
                    ft_wrappers.insert(sym, arity);
                } else if enable_observed
                    && !has_bmi_image
                    && table.defined_in_macro == DefinedInMacro::Absent
                    && let Some((arity, guard_deps)) = find_conditional_ft_wrapper_guard(
                        ast,
                        sm,
                        pp,
                        &interner,
                        opts,
                        sym,
                        e,
                        &confirmed_guards,
                        &cond_arm_map,
                        &skipped_cache,
                        &deferred,
                        &table,
                    )
                {
                    ft_wrappers.insert(sym, arity);
                    observed_ft_wrappers.insert(sym, (arity, guard_deps));
                }
            }
        }
        // A wrapper reached before its definition is itself open. Invalidate
        // its operand exemption and continue until no wrapper is removed.
        let reach = std::mem::take(&mut table.reach);
        let complete = loop {
            let previous = ft_wrappers.len();
            let complete = reach.resolve(
                &mut table,
                &mut cond_reach::Context {
                    graph: None,
                    sm,
                    index,
                    pp,
                    ast,
                    syms: &interner,
                    guards: &confirmed_guards,
                    prefix: &prefix_order,
                    wrappers: &ft_wrappers,
                    systems: &tu_system_instances,
                    scratch: Some(&skipped_cache.scratch_sm),
                    arms: &cond_arm_map,
                    allow_hosted_stdint_a6: enable_observed,
                },
            );
            ft_wrappers.retain(|id, _| {
                !table.entries[id].is_open() || observed_ft_wrappers.contains_key(id)
            });
            if !complete || previous == ft_wrappers.len() {
                break complete;
            }
        };
        drop(reach);
        let mut ft_assumption_sites: FxHashMap<Loc, Vec<Loc>> = FxHashMap::default();
        let mut observed_ft_wrapper_arms: FxHashMap<String, A6Deps> = FxHashMap::default();
        for &(base, hash) in &deferred.direct_ft_sites {
            ft_assumption_sites.entry(base).or_default().push(hash);
        }
        for call in &deferred.wrapper_calls {
            let exempted = ft_wrappers.get(&call.wrapper) == Some(&call.arity);
            if exempted && !call.arg_idents.is_empty() {
                let obs_guard = observed_ft_wrappers
                    .get(&call.wrapper)
                    .filter(|(arity, _)| *arity == call.arity)
                    .map(|(_, deps)| deps);
                for &sym in &call.arg_idents {
                    table.feature_test_exempted.insert(sym);
                    if let Some(guard_deps) = obs_guard {
                        table.observed_ft_arms.entry(sym).or_default().merge(guard_deps);
                        observed_ft_wrapper_arms
                            .entry(interner.as_str(sym).to_owned())
                            .or_default()
                            .merge(guard_deps);
                    }
                }
                if let Some((base, hash)) = call.live_site {
                    ft_assumption_sites.entry(base).or_default().push(hash);
                }
                if let Some(ref skey) = call.skipped_key {
                    deferred.skipped_ft_keys.insert(skey.clone());
                }
            }
        }

        // The old written-test rule must remain a subset of a completed
        // closure. A1 aborts the traversal and refuses the whole unit.
        if cfg!(debug_assertions) && complete {
            let old_open =
                |sym: &Symbol| table.entries.get(sym).is_some_and(|e| e.has_def() || e.tested);
            for &(opener, sym, _) in &deferred.guard_if_idents {
                debug_assert!(confirmed_guards.contains(&opener) || old_open(&sym));
            }
            for (sym, _) in &deferred.bare_if_idents {
                debug_assert!(old_open(sym));
            }
            for (sym, _) in &deferred.skipped_bare_if_idents {
                debug_assert!(old_open(sym));
            }
            for call in &deferred.wrapper_calls {
                if ft_wrappers.get(&call.wrapper) != Some(&call.arity) {
                    debug_assert!(call.arg_idents.iter().all(old_open));
                }
            }
        }

        // Propagate conditional witnesses for macros whose bodies contain
        // `push_macro`/`pop_macro` strings when mentioned inside a conditional arm.
        attach_pragma_macro_witnesses(pp, &confirmed_guards, &raw_instances, &mut table);

        let pragma_op_sym = interner.intern("_Pragma");
        let va_opt_sym = interner.intern("__VA_OPT__");
        let defined_sym = interner.intern("defined");

        // Certify local define/`#undef` brackets (WP-5314) before fixpoint
        // closures run so their `#undef` does not taint mentions strictly
        // inside `[define, undef)` and static paste closure can cover them.
        detect_local_undef_brackets(
            pp,
            &interner,
            pragma_op_sym,
            &raw_instances,
            &skipped_cache,
            &deferred.cond_mentioned,
            &mut table,
        );

        // Fixpoint closures (cc*, paste*, unclosable_paste, B3, Rule P, hot*,
        // hot_a5*, unstable*, unstable_a6*, BoundaryEffect, fixed_braces).
        export_annotation::close_aliases(
            ast,
            sm,
            pp,
            &cond_arm_map,
            &interner,
            &mut table,
            &skipped_cache.scratch_sm,
        );
        if let Some(proofs) = table.a7.as_mut() {
            proofs.unread = skipped_cache.has_any_unread_include();
        }
        table.finalize(sm, pp, &interner, &cond_arm_map, opts);
        if let Some(mut live) = table.observed.take() {
            live.retain_marks(&table);
            if let Some(proofs) = live.a7.as_mut() {
                proofs.unread = skipped_cache.has_any_unread_include();
            }
            live.finalize(sm, pp, &interner, &cond_arm_map, opts);
            if let Some(mut proofs) = live.a7.take() {
                proofs.locations(ast, sm, pp);
                proofs.scan(&live, &interner, opts, sm, pp, &raw_instances, &skipped_cache);
                live.a7 = Some(proofs);
            }
            table.observed = Some(live);
        }
        numeric_fallback::index_mentions(
            ast,
            sm,
            pp,
            &cond_arm_map,
            &interner,
            &skipped_cache,
            &mut table,
        );
        if let Some(mut proofs) = table.a7.take() {
            proofs.locations(ast, sm, pp);
            proofs.scan(&table, &interner, opts, sm, pp, &raw_instances, &skipped_cache);
            table.a7 = Some(proofs);
        }

        // Evaluate all discovered skipped `#include` sites against the finalized
        // `NameTable` (memoized per canonical target key, cycle-safe, bounded).
        let skipped_inc_results = skipped_cache.evaluate_all(
            &interner,
            opts,
            &table,
            &deferred.skipped_ft_keys,
            pragma_op_sym,
            va_opt_sym,
            defined_sym,
        );

        // True iff any skipped `#include` site or transitive child could not
        // be lexed into `NameTable` (`Opaque` or `budget_exceeded`), so unseen
        // `#define`s could exist outside the unit's macro table.
        let any_unread_skipped_include = skipped_cache.has_any_unread_include();

        // Build Rule 3 certified paired linkage/scope macro tables (e.g.
        // `C_BEGIN` / `C_END` defined 1-to-1 across arms of the same chain,
        // optionally referencing head-neutral helper macros).
        let (paired_macro_openers, paired_macro_closers) =
            build_paired_macro_tables(&table, any_unread_skipped_include);

        // Collect all Rule E sites through one classifier (`site_kind`).
        let mut inc_sites: Vec<IncSite> = Vec::new();
        let mut known_entered_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut open_operands = FxHashMap::default();
        let operand_context = include_operand::Context {
            sm,
            pp,
            symbols: ast.symbols(),
            scratch: &interner,
            table: &table,
            guards: &confirmed_guards,
            arms: &cond_arm_map,
            opts,
        };
        let check_operands = pp.scope() == PpRecordScope::Full
            && macro_neutrality_record_complete(pp)
            && !any_unread_skipped_include;
        for raw in &raw_instances {
            for ev in &raw.events {
                if let ScanEvent::Include { hash, is_header_name: false, operand_idents, .. } = ev
                    && operand_is_open(&table, &interner, operand_idents)
                {
                    let proof =
                        match (check_operands, inc_by_hash.get(hash), operand_idents.as_slice()) {
                            (true, Some(&i), &[name]) => operand_context.binding(i, name),
                            _ => None,
                        };
                    if proof.as_ref().is_some_and(|p| p.a6.is_none()) {
                        continue;
                    }
                    let name = operand_idents.first().map(|&id| interner.as_str(id).to_owned());
                    let operand = include_operand::Operand { name, proof };
                    // Rule E uses the raw event location. R3 reports hazards
                    // at the physical '#' after leading splices (WP-5283).
                    let tok_hash = after_leading_splices(sm, *hash, opts);
                    if tok_hash != *hash {
                        open_operands.insert(tok_hash, operand.clone());
                    }
                    open_operands.insert(*hash, operand);
                }
            }
        }
        if let Some(main) = pp.main_file() {
            let main_base = sm.loc(main, 0);
            inc_sites.push(IncSite {
                parent_base: main_base,
                hash: main_base,
                entered_base: Some(main_base),
                kind: SiteKind::Known(main),
                skipped_in_non_live_a6: None,
            });
        }
        for inc in pp.incs() {
            if inc.kind == IncKind::Embed {
                continue;
            }
            let entered_base = match inc.outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            };
            if inc.kind == IncKind::CommandLine {
                if let Some(eb) = entered_base
                    && tu_system_instances.contains(&eb)
                {
                    continue;
                }
                let key = entered_base.unwrap_or(inc.hash);
                let kind = site_kind(inc, key, &open_operands);
                if let Some(eb) = entered_base
                    && matches!(kind, SiteKind::Known(_))
                {
                    known_entered_bases.insert(eb);
                }
                inc_sites.push(IncSite {
                    parent_base: Loc::INVALID,
                    hash: key,
                    entered_base,
                    kind,
                    skipped_in_non_live_a6: None,
                });
                continue;
            }
            let hash = sm.expansion_loc(inc.hash);
            let parent_base = sm.entry_bounds(hash).map_or(Loc::INVALID, |(b, _)| b);
            if tu_system_instances.contains(&parent_base)
                && (inc.resolved_system
                    || !matches!(
                        inc.outcome,
                        IncOutcome::Entered { .. }
                            | IncOutcome::SkippedGuard { .. }
                            | IncOutcome::SkippedOnce
                    ))
            {
                continue;
            }
            let kind = site_kind(inc, hash, &open_operands);
            if let Some(eb) = entered_base
                && matches!(kind, SiteKind::Known(_))
            {
                known_entered_bases.insert(eb);
            }
            inc_sites.push(IncSite {
                parent_base,
                hash,
                entered_base,
                kind,
                skipped_in_non_live_a6: None,
            });
        }
        let mut rule_e_skipped_assumptions: Vec<(Loc, Loc, PlacementAssumptions)> = Vec::new();
        let mut rule_e_a5_skipped_sites: Vec<RuleEA5SkippedSite> = Vec::new();
        let mut all_non_live_skipped_includes = A6Deps::None;
        for &(parent_base, hash, opt_non_live_arm) in &deferred.skipped_inc_sites {
            let mut site_a6_deps = A6Deps::None;
            if let Some((chain, arm)) = opt_non_live_arm {
                site_a6_deps.insert_lookup(cond_arm_map.arm_target(sm, pp, chain, arm));
                site_a6_deps
                    .insert_lookup(cond_arm_map.skipped_include_target(sm, chain, arm, hash));
            } else {
                site_a6_deps = A6Deps::Unknown;
            }
            match skipped_inc_results.get(&hash) {
                Some(SkippedSiteEval::Unresolvable) => {
                    rule_e_skipped_assumptions.push((
                        parent_base,
                        hash,
                        PlacementAssumptions::A1_A3_UNRESOLVABLE,
                    ));
                }
                Some(SkippedSiteEval::PlatformSystem { sm_file }) => {
                    if let Some(fid) = *sm_file {
                        inc_sites.push(IncSite {
                            parent_base,
                            hash,
                            entered_base: None,
                            kind: SiteKind::Known(fid),
                            skipped_in_non_live_a6: Some(Box::new(site_a6_deps)),
                        });
                    }
                    rule_e_skipped_assumptions.push((
                        parent_base,
                        hash,
                        PlacementAssumptions::A2_PLATFORM,
                    ));
                }
                Some(SkippedSiteEval::InertUser { sm_files, assumptions, .. }) => {
                    for &fid in sm_files {
                        inc_sites.push(IncSite {
                            parent_base,
                            hash,
                            entered_base: None,
                            kind: SiteKind::Known(fid),
                            skipped_in_non_live_a6: Some(Box::new(site_a6_deps.clone())),
                        });
                    }
                    rule_e_skipped_assumptions.push((parent_base, hash, *assumptions));
                }
                Some(SkippedSiteEval::InertUserA5 { sm_files, assumptions, a5_deps, .. }) => {
                    if any_unread_skipped_include {
                        all_non_live_skipped_includes.merge(&site_a6_deps);
                        inc_sites.push(IncSite {
                            parent_base,
                            hash,
                            entered_base: None,
                            kind: SiteKind::Open,
                            skipped_in_non_live_a6: Some(Box::new(site_a6_deps)),
                        });
                    } else {
                        rule_e_a5_skipped_sites.push(RuleEA5SkippedSite {
                            parent_base,
                            hash,
                            sm_files: sm_files.clone(),
                            assumptions: *assumptions,
                            a5_deps: a5_deps.clone(),
                            a6_deps: site_a6_deps,
                        });
                    }
                }
                Some(SkippedSiteEval::NonInert) | None => {
                    all_non_live_skipped_includes.merge(&site_a6_deps);
                    inc_sites.push(IncSite {
                        parent_base,
                        hash,
                        entered_base: None,
                        kind: SiteKind::Open,
                        skipped_in_non_live_a6: Some(Box::new(site_a6_deps)),
                    });
                }
            }
        }

        // Pass 2: finalize user instances in DESCENDING `base` order so every
        // entered child inclusion is already finalized when its parent runs.
        raw_instances.sort_unstable_by_key(|b| std::cmp::Reverse(b.base));
        let mut instances: FxHashMap<Loc, InstanceScan> = FxHashMap::default();
        for (inner_base, outer_opener, gsym) in guard_skipped_reentries {
            let valid = confirmed_guards.contains(&outer_opener)
                && !table.all_unstable
                && table
                    .entries
                    .get(&gsym)
                    .is_some_and(|e| e.user_def && !e.unstable && !e.multiple_def_sites);
            instances.insert(
                inner_base,
                InstanceScan {
                    row_mismatch: !valid,
                    hazards: Vec::new(),
                    unterminated: Vec::new(),
                    dirs: Vec::new(),
                    cond_rows: Vec::new(),
                    cond_boundary: FxHashMap::default(),
                    cond_boundary_a6: FxHashMap::default(),
                    closed_chains: Vec::new(),
                    mentions: Vec::new(),
                    entered_children: Vec::new(),
                    entered_sys_children: Vec::new(),
                    skipped_guard_children: Vec::new(),
                    ends_at_boundary: valid,
                    live_ends_at_boundary: valid,
                    live_boundary_a6_deps: A6Deps::None,
                    top_brace_depth: 0,
                    top_brace_min: 0,
                    has_opaque_top_hot: false,
                    sound_guard_opener: None,
                    shield_at: None,
                    a6_sound_guard: None,
                    dead_ifndef_guard: None,
                    macro_ops: Vec::new(),
                    all_macro_ops: FxHashSet::default(),
                    has_opaque_macro_effect: false,
                    assumptions: Vec::new(),
                    all_assumptions: PlacementAssumptions::NONE,
                    observed_ft_a6: Vec::new(),
                    all_observed_ft_a6: A6Deps::None,
                },
            );
        }
        let mut numeric_fallback_candidate_syms: FxHashSet<Symbol> = FxHashSet::default();
        let mut numeric_fallback_candidates: FxHashSet<String> = FxHashSet::default();
        let mut numeric_fallback_unread_inc_a6 = A6Deps::None;
        let unread_inc_a6_opt = (!table.all_unstable
            && pp.scope() == PpRecordScope::Full
            && macro_neutrality_record_complete(pp))
        .then(|| {
            collect_unread_skipped_include_receipts(
                sm,
                pp,
                &skipped_cache,
                &deferred.skipped_inc_sites,
                &cond_arm_map,
            )
        })
        .flatten();
        if let Some(unread_inc_a6) = &unread_inc_a6_opt {
            for row in pp.skipped_macros() {
                if row.is_define()
                    && !row.function_like
                    && let Some(name) = row.name()
                {
                    let sym = interner.intern(name);
                    if let Some(entry) = table.entries.get(&sym)
                        && entry.unstable
                        && !entry.hot_a5
                        && !entry.any_func_like
                        && !entry.unclosable_paste
                        && !table.pragma_pushed_or_popped.contains(&sym)
                        && numeric_fallback_candidate_syms.insert(sym)
                    {
                        numeric_fallback_candidates.insert(name.to_owned());
                    }
                }
            }
            if !numeric_fallback_candidates.is_empty() {
                numeric_fallback_unread_inc_a6 = unread_inc_a6.clone();
            }
        }
        // Build A5+A6 closure proofs for macros whose only A5-Unknown alias
        // definitions or `#undef`s lie inside audited non-taken conditional
        // guards (WP-5317, WP-5325).
        let mut guarded_alias_proofs: FxHashMap<Symbol, (A5Deps, A6Deps)> = FxHashMap::default();
        let mut neutrality_index = None;
        if !table.all_unstable
            && pp.scope() == PpRecordScope::Full
            && macro_neutrality_record_complete(pp)
        {
            let mut seen: FxHashSet<&str> = FxHashSet::default();
            for row in pp.skipped_macros() {
                if !row.is_define() && !row.is_undef() {
                    continue;
                }
                let Some(name) = row.name() else { continue };
                if !seen.insert(name) {
                    continue;
                }
                let sym = interner.intern(name);
                let Some(entry) = table.entries.get(&sym) else { continue };
                if !entry.hot
                    || entry.hot_a5
                    || !matches!(entry.a5_deps, A5Deps::Unknown(_, _))
                    || (!entry.has_alias_def && !entry.has_undef)
                    || entry.any_func_like
                    || entry.unclosable_paste
                    || table.pragma_pushed_or_popped.contains(&sym)
                {
                    continue;
                }
                let nidx =
                    neutrality_index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp));
                let Some(&macro_name) = nidx.all_macro_names.get(name) else { continue };
                if !matches!(
                    nidx.eval_local_root(macro_name),
                    ExternalMacroNeutrality::HeadNeutral
                        | ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
                ) {
                    continue;
                }
                let Some(mut guard_a6) =
                    numeric_fallback::prove_definitions(nidx, pp, &cond_arm_map, name)
                else {
                    continue;
                };
                if any_unread_skipped_include {
                    guard_a6.merge(&all_non_live_skipped_includes);
                }
                if matches!(&guard_a6, A6Deps::Known(known) if !known.is_empty()) {
                    guarded_alias_proofs.insert(sym, (A5Deps::single(name), guard_a6));
                }
            }
        }

        let effective_onces: FxHashSet<Loc> =
            pp.onces().iter().map(|&at| sm.expansion_loc(at)).collect();
        let declaration_braces = DeclarationBraces::collect(
            ast,
            sm,
            pp,
            &interner,
            &raw_instances,
            &table,
            &skipped_cache,
            any_unread_skipped_include,
            unread_inc_a6_opt.as_ref(),
            &cond_arm_map,
            &mut neutrality_index,
        );
        let empty_ft_sites: Vec<Loc> = Vec::new();
        for raw in &raw_instances {
            let base = raw.base;
            let ft_sites = ft_assumption_sites.get(&base).unwrap_or(&empty_ft_sites);
            let scan = analyze_instance(
                &declaration_braces,
                sm,
                pp,
                index,
                &interner,
                opts,
                &table,
                &confirmed_guards,
                &effective_onces,
                &prefix_order,
                pragma_op_sym,
                va_opt_sym,
                defined_sym,
                &inc_by_hash,
                &open_operands,
                &tu_system_instances,
                &system_includes_user,
                &skipped_inc_results,
                any_unread_skipped_include,
                &all_non_live_skipped_includes,
                &cond_arm_map,
                &guarded_alias_proofs,
                &paired_macro_openers,
                &paired_macro_closers,
                &numeric_fallback_candidate_syms,
                ft_sites,
                &instances,
                raw,
            );
            instances.insert(base, scan);
        }

        // Build per-file boundary, assumption, and live shielded-instance maps
        // for H4 checks on guard-/once-skipped includes.
        let mut file_ends_at_boundary: FxHashMap<FileId, bool> = FxHashMap::default();
        let mut file_live_ends_at_boundary: FxHashMap<FileId, bool> = FxHashMap::default();
        let mut file_live_boundary_a6_deps: FxHashMap<FileId, A6Deps> = FxHashMap::default();
        let mut file_assumptions: FxHashMap<FileId, PlacementAssumptions> = FxHashMap::default();
        let mut file_observed_ft_a6: FxHashMap<FileId, A6Deps> = FxHashMap::default();
        let mut file_live_shielded_instances: FxHashMap<FileId, Vec<(Loc, Loc)>> =
            FxHashMap::default();
        for &(file, _) in &sys_files {
            file_ends_at_boundary.entry(file).or_insert(true);
            file_live_ends_at_boundary.entry(file).or_insert(true);
        }
        for (&base, scan) in &instances {
            if let Some((f, _)) = sm.offset_of(base) {
                *file_ends_at_boundary.entry(f).or_insert(true) &= scan.ends_at_boundary;
                *file_live_ends_at_boundary.entry(f).or_insert(true) &= scan.live_ends_at_boundary;
                if scan.live_ends_at_boundary && !scan.ends_at_boundary {
                    file_live_boundary_a6_deps
                        .entry(f)
                        .or_default()
                        .merge(&scan.live_boundary_a6_deps);
                }
                file_assumptions
                    .entry(f)
                    .or_insert(PlacementAssumptions::NONE)
                    .insert(scan.all_assumptions);
                if !scan.all_observed_ft_a6.is_none() {
                    file_observed_ft_a6.entry(f).or_default().merge(&scan.all_observed_ft_a6);
                }
                if !prefix_bases.contains(&base)
                    && !scan.row_mismatch
                    && let Some(sigma) = scan.shield_at
                {
                    file_live_shielded_instances.entry(f).or_default().push((base, sigma));
                }
            }
        }

        // Fail closed on any live macro expansion in a user instance whose name
        // has no read definition in `NameTable`.
        add_unclosed_live_expansion_hazards(
            sm,
            &interner,
            opts,
            &table,
            &tu_system_instances,
            &mut instances,
            &include_operand::HeaderNames::new(pp, &open_operands),
        );

        let mut pure_split_openers: FxHashMap<String, Vec<SplitMacroDefSite>> =
            FxHashMap::default();
        let mut pure_split_closers: FxHashMap<String, Vec<SplitMacroDefSite>> =
            FxHashMap::default();
        if !table.all_unstable {
            for (&sym, e) in &table.entries {
                let clean_base = e.user_def
                    && !e.is_open()
                    && !e.platform_def
                    && !e.defined_in_prefix
                    && !e.has_undef
                    && !e.has_paste
                    && !table.pragma_pushed_or_popped.contains(&sym);
                if !clean_base {
                    continue;
                }
                let rescan_shielded = |defs: &[SplitMacroDefSite]| {
                    defs.iter().all(|d| {
                        !d.had_skipped_rescan
                            || instances
                                .get(&d.instance_base)
                                .is_some_and(|ins| ins.shield_at.is_some())
                    })
                };
                if !e.non_pure_ns_opener_def
                    && !e.pure_opener_defs.is_empty()
                    && rescan_shielded(&e.pure_opener_defs)
                    && e.body_refs.iter().all(|r| !table.entries.contains_key(r))
                {
                    pure_split_openers
                        .insert(interner.as_str(sym).to_owned(), e.pure_opener_defs.clone());
                }
                if !e.non_pure_rbrace_def
                    && !e.pure_closer_defs.is_empty()
                    && rescan_shielded(&e.pure_closer_defs)
                {
                    pure_split_closers
                        .insert(interner.as_str(sym).to_owned(), e.pure_closer_defs.clone());
                }
            }
        }

        let definition_credits = table.definition_credits(sm, pp, &interner, &cond_arm_map);
        let table_closed_ok = !table.all_unstable
            && complete
            && !has_bmi_image
            && table.defined_in_macro == DefinedInMacro::Absent;
        let open_names = table_closed_ok.then(|| {
            table
                .entries
                .iter()
                .filter(|(_, e)| e.is_open())
                .map(|(&sym, _)| interner.as_str(sym).to_owned())
                .collect()
        });
        let conditional_members = conditional_last_member::closed_chains(
            pp,
            &interner,
            opts,
            &table,
            &raw_instances,
            &instances,
            any_unread_skipped_include
                || deferred
                    .skipped_inc_sites
                    .iter()
                    .any(|&(_, hash, _)| !skipped_cache.sites.contains_key(&hash)),
        );
        let mut a7 = table.a7.map(|a| a.finish(&instances)).unwrap_or_default();
        if let Some(proofs) = table.observed.and_then(|live| live.a7) {
            a7.add_observed(proofs.finish(&instances));
        }
        Self {
            skipped_sources: (!skipped_cache.files.is_empty())
                .then(|| Box::new(skipped_cache.scratch_sm)),
            a7,
            definition_credits,
            open_names,
            observed_ft_wrapper_arms,
            has_bmi_image,
            any_unread_skipped_include,
            macro_sites: table.macro_sites.finish(&interner),
            defined_in_macro: table.defined_in_macro,
            cond_arm_map,
            instances,
            tu_system_instances,
            system_includes_user,
            prefix_bases,
            prefix_order,
            inc_sites,
            open_operands,
            known_entered_bases,
            file_ends_at_boundary,
            file_live_ends_at_boundary,
            file_live_boundary_a6_deps,
            file_assumptions,
            file_observed_ft_a6,
            file_live_shielded_instances,
            rule_e_skipped_assumptions,
            rule_e_a5_skipped_sites,
            all_unstable: table.all_unstable,
            pragma_pushed_or_popped: table.pragma_pushed_or_popped,
            pure_split_openers,
            pure_split_closers,
            numeric_fallback_candidates,
            numeric_fallback_unread_inc_a6,
            numeric_fallback_proofs: OnceLock::new(),
            hosted_stdint_a6_deps: table.hosted_stdint_a6_deps,
            conditional_members,
        }
    }

    /// Lazily computes and caches R4 H3 integer-fallback A6 receipts via
    /// `NeutralityIndex` + `numeric_fallback::prove_definitions` on the first
    /// gap hit for an admitted candidate macro (WP-5304).
    ///
    /// Keeps the fail-closed live-provider check (`has_unconditional_or_guarded_live_def`)
    /// on the R4 H3 gap path without altering per-command neutrality (`numeric_fallback::prove`).
    fn numeric_fallback_proof(
        &self,
        ast: &Ast,
        sm: &SourceManager,
        pp: &PpRecord,
        name: &str,
    ) -> Option<&A6Deps> {
        if !self.numeric_fallback_candidates.contains(name) {
            return None;
        }
        let proofs = self.numeric_fallback_proofs.get_or_init(|| {
            let mut neutrality_index = NeutralityIndex::new(ast, sm, pp);
            let mut proved = FxHashMap::default();
            for cand in &self.numeric_fallback_candidates {
                if let Some(&interned) = neutrality_index.all_macro_names.get(cand.as_str())
                    && neutrality_index.eval_local_root(interned)
                        == ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
                    && has_unconditional_or_guarded_live_def(&neutrality_index, pp, cand)
                    && let Some(mut deps) = numeric_fallback::prove_definitions(
                        &neutrality_index,
                        pp,
                        &self.cond_arm_map,
                        cand,
                    )
                {
                    deps.merge(&self.numeric_fallback_unread_inc_a6);
                    if !deps.is_none() {
                        proved.insert(cand.clone(), deps);
                    }
                }
            }
            proved
        });
        proofs.get(name)
    }
}

/// Returns true iff `name` has a single live file definition whose enclosing
/// conditionals within its own instance are all `Taken` include guards that do
/// not mention `name` itself. Kept on the R4 H3 gap path so a conditionally
/// provided or self-guarded live definition stays fail-closed in gaps without
/// restricting per-command `numeric_fallback::prove` (WP-5304).
fn has_unconditional_or_guarded_live_def(
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    name: &str,
) -> bool {
    let Some([live]) = index.defs_by_name.get(name).map(Vec::as_slice) else {
        return false;
    };
    let Some((base, _)) = index.sm.entry_bounds(live.hash) else {
        return false;
    };
    let syms = Interner::new();
    let name_kind = TokKind::Identifier(syms.intern(name));
    for arm in condition_stack(index.sm, pp, base, live.hash) {
        let cond = pp.cond(arm);
        if cond.outcome() != CondOutcome::Taken
            || !cond.is_guard()
            || numeric_fallback::range_tokens(
                index.sm, &syms, index.opts, cond.cond, cond.end, true,
            )
            .is_none_or(|tokens| tokens.iter().any(|token| token.kind == name_kind))
        {
            return false;
        }
    }
    true
}

/// Collects exact `WaivedArmTarget::SkippedInclude` receipts for every unread
/// user skipped `#include` site (direct `Opaque`, skipped `#include_next` /
/// `#import`, or skipped user header transitively reaching an `Opaque` edge).
/// Fails closed (`None`) on any skipped-header lexing budget overflow, live
/// never-entered header, unidentifiable site/arm, or unrepresented unread site;
/// propagates `LiveElsewhere` into `A6Deps::Conflict` so callers fail
/// closed on `is_admissible()`.
fn collect_unread_skipped_include_receipts(
    sm: &SourceManager,
    pp: &PpRecord,
    skipped_cache: &SkippedHeaderCache,
    skipped_inc_sites: &[(Loc, Loc, Option<CondWitness>)],
    cond_arm_map: &CondArmMap,
) -> Option<A6Deps> {
    if skipped_cache.has_any_budget_exceeded() {
        return None;
    }
    let entered_files = collect_entered_files(pp);
    if has_live_never_entered_header(pp, &entered_files) {
        return None;
    }
    let mut unread_sites = skipped_cache.unread_site_hashes();
    let mut deps = A6Deps::None;
    for &(_parent_base, hash, opt_non_live_arm) in skipped_inc_sites {
        let is_unread = unread_sites.remove(&hash) || !skipped_cache.has_site(hash);
        if !is_unread {
            continue;
        }
        let (chain, arm) = opt_non_live_arm?;
        let arm_lookup = cond_arm_map.arm_target(sm, pp, chain, arm);
        let inc_lookup = cond_arm_map.skipped_include_target(sm, chain, arm, hash);
        match (arm_lookup, inc_lookup) {
            (ArmTargetLookup::Unidentifiable, _) | (_, ArmTargetLookup::Unidentifiable) => {
                return None;
            }
            (ArmTargetLookup::Unterminated, _) | (_, ArmTargetLookup::Unterminated) => {
                deps.insert_lookup(ArmTargetLookup::Unterminated);
            }
            (ArmTargetLookup::LiveElsewhere, _) | (_, ArmTargetLookup::LiveElsewhere) => {
                deps.insert_lookup(ArmTargetLookup::LiveElsewhere);
            }
            (ArmTargetLookup::Target(_), target @ ArmTargetLookup::Target(_)) => {
                deps.insert_lookup(target);
            }
        }
    }
    if !unread_sites.is_empty() {
        return None;
    }
    Some(deps)
}

/// Verifies per-configuration 1-to-1 conditional-arm pairing with identical
/// brace counts for a split-cut paired opener/closer macro exemption.
fn split_macro_pair_is_matched(
    sm: &SourceManager,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opener_base: Loc,
    opener_loc: Loc,
    opener_name: &str,
    closer_name: &str,
) -> bool {
    let (Some(openers), Some(closers)) =
        (cs.pure_split_openers.get(opener_name), cs.pure_split_closers.get(closer_name))
    else {
        return false;
    };
    if openers.is_empty() || openers.len() != closers.len() {
        return false;
    }
    let opener_path = tu_path(sm, index, opener_base, opener_loc);
    let mut opener_by_arm: FxHashMap<ArmKey<'_>, usize> = FxHashMap::default();
    for def in openers {
        let def_path = tu_path(sm, index, def.instance_base, def.def_hash);
        if tu_cmp_paths(cs, &def_path, &opener_path) != std::cmp::Ordering::Less {
            return false;
        }
        if opener_by_arm
            .insert((def.instance_base, def.cond_arm_path.as_slice()), def.brace_count)
            .is_some()
        {
            return false;
        }
    }
    let mut seen_closer_arms: FxHashSet<ArmKey<'_>> = FxHashSet::default();
    for def in closers {
        let def_path = tu_path(sm, index, def.instance_base, def.def_hash);
        if tu_cmp_paths(cs, &def_path, &opener_path) != std::cmp::Ordering::Less {
            return false;
        }
        let key = (def.instance_base, def.cond_arm_path.as_slice());
        if !seen_closer_arms.insert(key) {
            return false;
        }
        if opener_by_arm.get(&key) != Some(&def.brace_count) {
            return false;
        }
    }
    seen_closer_arms.len() == opener_by_arm.len()
}

/// Diagnostic-only collector threaded through the unified step-7 checker when
/// running [`super::placement_hazards`] / [`super::placement_hazards_in`]
/// (WP-5294).
///
/// When `None` is passed to [`check_config_scope`], the checker runs in
/// `FirstRefusal` mode and early-exits on the first refusal with zero
/// diagnostic overhead.
struct HazardSink<'a> {
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    hazards: Vec<PlacementHazard>,
    /// First blocking refusal in exact `FirstRefusal` evaluation order.
    first_refusal: Option<PlacementReason>,
    /// First unmerged leaf/per-chain contributor of `A5Deps::Unknown`,
    /// recorded before category merging and separately from `first_refusal`.
    first_unknown_a5: Option<A5UnknownContributor>,
    /// Entered child instances already expanded into `hazards` in this pass.
    visited_children: FxHashSet<Loc>,
}

impl<'a> HazardSink<'a> {
    fn new(sm: &'a SourceManager, pp: &'a PpRecord) -> Self {
        Self {
            sm,
            pp,
            hazards: Vec::new(),
            first_refusal: None,
            first_unknown_a5: None,
            visited_children: FxHashSet::default(),
        }
    }

    fn record_refusal(&mut self, reason: PlacementReason) {
        if self.first_refusal.is_none() {
            self.first_refusal = Some(reason);
        }
    }

    fn record_unknown_a5_deps(
        &mut self,
        deps: &A5Deps,
        chain_opener: Option<PlacementSite>,
        raising_site: Option<PlacementSite>,
    ) {
        if self.first_unknown_a5.is_none()
            && let A5Deps::Unknown(reason, macro_name) = deps
        {
            self.first_unknown_a5 = Some(A5UnknownContributor {
                reason: *reason,
                macro_name: macro_name.first().cloned(),
                chain_opener,
                raising_site,
            });
        }
    }

    fn push_hazard(&mut self, h: PlacementHazard) {
        if self.first_unknown_a5.is_none() && matches!(h.a5_macros, AssumedExternalMacros::Unknown)
        {
            self.first_unknown_a5 = Some(A5UnknownContributor {
                reason: h.a5_unknown_reason.unwrap_or(ExternalMacroUnknown::IncompleteOrOpaque),
                macro_name: h.a5_unknown_macro.clone(),
                chain_opener: h.chain_opener.clone(),
                raising_site: h.raising_site.clone(),
            });
        }
        self.hazards.push(h);
    }

    fn push_blocking(&mut self, h: PlacementHazard) {
        self.record_refusal(h.reason);
        self.push_hazard(h);
    }
}

fn simple_hazard(
    reason: PlacementReason,
    rule: PlacementHazardRule,
    site: Option<PlacementSite>,
) -> PlacementHazard {
    PlacementHazard {
        reason,
        rule,
        chain_opener: site.clone(),
        raising_site: site,
        arms: Vec::new(),
        a5_macros: AssumedExternalMacros::None,
        include_operand: None,
        a5_unknown_reason: None,
        a5_unknown_macro: None,
        a5_unknown_provenance: Vec::new(),
        a6_receipt: AssumedObservedArms::None,
        waived_by: PlacementAssumptions::NONE,
    }
}

/// Entry point called from `placement` after `check_gap`.
///
/// When `outer_first` is `None` (`outer == ast.tu`), enforces R1–R4 and Rule E
/// over the entire file instance, entered inclusions, includer chain, and
/// PCH/`-include`/`-imacros` prefixes (WP-5217). When `outer_first` is
/// `Some(first_decl)`, certifies a cut relative to `outer` (WP-5224): floors
/// R1–R3 at the start of R4's gap `G` before `outer`'s declaration, enforces
/// R4 (`H1`–`H4`) on `at` and on every enclosing namespace opening from `outer`
/// inwards (including `outer` itself), and omits the Rule E, includer-chain,
/// and PCH/`-include`-prefix walks above `outer`'s file.
///
/// `exempt_pairs` holds `(opener_loc, opener_name, closer_name)` tuples for
/// paired macro openers proved by `validate_reopen_chain` (empty for public
/// `placement_admissible` and `placement_admissible_in`). An opener is exempted
/// only if every read definition (live and skipped) of `opener_name` is empty
/// or a pure `[inline] namespace ... {` opener and every read definition of
/// `closer_name` is empty or pure `}+`, neither is open, platform,
/// prefix-defined, `#undef`'d, `##`-bearing, or `push_macro` /
/// `pop_macro`-tainted, and their read `#define` sites form a 1-to-1 bijection
/// by `(instance_base, cond_arm_path)` with equal brace counts strictly before
/// `opener_loc` in TU order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn check_config_scope_with_exemptions(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    opening: DeclId,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    outer_first: Option<DeclId>,
    exempt_pairs: &[(Loc, &str, &str)],
    options: &PlacementOptions,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    check_config_scope(
        ast,
        sm,
        pp,
        index,
        opening,
        at_gap_lo,
        base,
        at,
        outer_first,
        exempt_pairs,
        options,
        true,
        None,
    )
}

/// Diagnostic-only single-pass collector for step 7 (spec/ast.md §4.3.1,
/// WP-5294).
///
/// Runs the exact same [`check_config_scope`] implementation with a
/// [`HazardSink`] attached so every blocking and waived hazard is recorded in
/// one pass while preserving exact verdict equality with
/// [`check_config_scope_with_exemptions`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_config_scope_hazards(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    placement: Placement,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    outer_first: Option<DeclId>,
    exempt_pairs: &[(Loc, &str, &str)],
    options: &PlacementOptions,
) -> PlacementHazardReport {
    let mut sink = HazardSink::new(sm, pp);
    let ev = check_config_scope(
        ast,
        sm,
        pp,
        index,
        placement.opening,
        at_gap_lo,
        base,
        at,
        outer_first,
        exempt_pairs,
        options,
        true,
        Some(&mut sink),
    )
    .unwrap_or_else(|(reason, _)| {
        // Preserve verdict equality for any refusal without its own row.
        sink.push_blocking(simple_hazard(
            reason,
            PlacementHazardRule::R3LiveDirectiveOrText,
            site_of_loc(sm, at),
        ));
        Step7Evidence::default()
    });
    dedup_hazards_in_place(&mut sink.hazards);
    provenance::complete_report(ast, sm, pp, &mut sink.hazards);
    let verdict = if let Some(reason) = sink.first_refusal {
        Err(reason)
    } else {
        Ok(PlacementEvidence {
            placement,
            assumptions: ev.assumptions,
            assumed_external_macros: ev.assumed_external_macros,
            assumed_observed_arms: ev.assumed_observed_arms,
            assumed_paste_products: ev.assumed_paste_products,
        })
    };
    PlacementHazardReport {
        verdict,
        hazards: sink.hazards,
        first_unknown_a5: sink.first_unknown_a5,
    }
}

#[allow(clippy::too_many_arguments)]
fn check_config_scope<'a>(
    ast: &Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    index: &PlacementIndex,
    opening: DeclId,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    outer_first: Option<DeclId>,
    exempt_pairs: &[(Loc, &str, &str)],
    options: &PlacementOptions,
    allow_conditional_last_member: bool,
    mut sink: Option<&mut HazardSink<'a>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    // Retry the entire check with fresh evidence. In diagnostic mode a
    // blocking row is a refusal even when the traversal ran to completion.
    let paste = !matches!(options.a7, super::A7PasteProductPolicy::Off);
    let check = |observed, target: Option<&mut HazardSink<'a>>| {
        let cs = a7::scope(ast, sm, pp, index, paste, observed);
        check_index(
            ast,
            sm,
            pp,
            index,
            cs,
            opening,
            at_gap_lo,
            base,
            at,
            outer_first,
            exempt_pairs,
            options,
            allow_conditional_last_member,
            target,
        )
    };
    let full = check(false, sink.as_deref_mut());
    if (full.is_err() || sink.as_ref().is_some_and(|s| s.first_refusal.is_some()))
        && options.a6_observed_configurations
        && !pp.has_preprocessing_error()
    {
        if let Some(s) = sink.as_deref_mut() {
            *s = HazardSink::new(sm, pp);
        }
        check(true, sink)
    } else {
        full
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn check_index(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opening: DeclId,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    outer_first: Option<DeclId>,
    exempt_pairs: &[(Loc, &str, &str)],
    options: &PlacementOptions,
    allow_conditional_last_member: bool,
    mut sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    if cs.has_bmi_image {
        if let Some(sink) = sink.as_deref_mut() {
            sink.push_blocking(simple_hazard(
                PlacementReason::UnknownText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sm, at),
            ));
        } else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
    }
    if let DefinedInMacro::Present(witness) = cs.defined_in_macro {
        if let Some(sink) = sink.as_deref_mut() {
            let (chain_opener, raising_site, arms) = if let Some((chain, arm)) = witness {
                (
                    site_of_cond(sm, pp, chain),
                    site_of_cond(sm, pp, arm),
                    cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                )
            } else {
                (None, site_of_loc(sm, at), Vec::new())
            };
            sink.push_blocking(PlacementHazard {
                reason: reason_for(witness),
                rule: PlacementHazardRule::Step7Precheck,
                chain_opener,
                raising_site,
                arms,
                a5_macros: AssumedExternalMacros::None,
                include_operand: None,
                a5_unknown_reason: None,
                a5_unknown_macro: None,
                a5_unknown_provenance: Vec::new(),
                a6_receipt: AssumedObservedArms::None,
                waived_by: PlacementAssumptions::NONE,
            });
        } else {
            return Err((reason_for(witness), HazardCause::Other));
        }
    }
    if cs.system_includes_user.contains(&base) {
        if let Some(sink) = sink.as_deref_mut() {
            sink.push_blocking(simple_hazard(
                PlacementReason::SystemIncludesUserText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sm, base),
            ));
        } else {
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
    }
    let exempt_locs: Vec<Loc> = exempt_pairs
        .iter()
        .filter(|&&(loc, opener, closer)| {
            sm.entry_bounds(loc).is_some_and(|(opener_base, _)| {
                split_macro_pair_is_matched(sm, index, cs, opener_base, loc, opener, closer)
            })
        })
        .map(|&(loc, _, _)| {
            ast.placement_lex_options.map_or(loc, |opts| after_leading_splices(sm, loc, opts))
        })
        .collect();

    // When certifying relative to `outer`, floor R1–R3 at the start of R4's
    // gap `G` before `outer`'s outermost shared declaration.
    let floor = if let Some(first_decl) = outer_first {
        let Some(first_def) = ast.decl_extents.namespace_def(ast, first_decl) else {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(PlacementHazard::gap_or_boundary(
                    PlacementReason::OuterNotEnclosing,
                    site_of_loc(sm, at),
                ));
                return Ok(Step7Evidence::default());
            }
            return Err((PlacementReason::OuterNotEnclosing, HazardCause::Other));
        };
        let Some(ext) = ast.decl_extents.get(first_decl) else {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(PlacementHazard::gap_or_boundary(
                    PlacementReason::UnknownText,
                    site_of_loc(sm, at),
                ));
                return Ok(Step7Evidence::default());
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        let head_lo = opening_edge(sm, ext.full.lo, false);
        match opening_gap_lo(index, first_decl, first_def.parent, base, head_lo) {
            Ok(g_lo) => Some(g_lo),
            Err((r, cause)) => {
                if let Some(sink) = sink.as_deref_mut() {
                    sink.push_blocking(PlacementHazard::gap_or_boundary(
                        r,
                        site_of_loc(sm, head_lo),
                    ));
                    return Ok(Step7Evidence::default());
                }
                return Err((r, cause));
            }
        }
    } else {
        None
    };

    let mut evidence = Step7Evidence::default();
    if !cs.hosted_stdint_a6_deps.is_none() {
        if !options.a6_observed_configurations || !cs.hosted_stdint_a6_deps.is_admissible() {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::UnknownText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, at),
                ));
                return Ok(Step7Evidence::default());
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
        evidence.record_a6(&cs.hosted_stdint_a6_deps);
    }

    // R1 + R2 + R3 for `[floor.unwrap_or(base), at)` in the queried instance.
    evidence.merge(&check_instance_in_span_exempt(
        cs,
        base,
        floor,
        at,
        &exempt_locs,
        options,
        sink.as_deref_mut(),
    )?);

    // R4 for `at` itself: gap `G = [at_gap_lo, at)`.
    let conditional_member = (allow_conditional_last_member && !cs.conditional_members.is_empty())
        .then(|| {
            let member = index.neighbours(opening, base, at).0?;
            if member.span.hi != at_gap_lo {
                return None;
            }
            let start = conditional_last_member::member_start(ast, sm, pp, cs, base, member)?;
            let (file, offset) = sm.offset_of(start)?;
            let (before, before_base, before_at, before_gap) =
                super::placement_admissible_lexical(ast, sm, pp, file, offset).ok()?;
            if before.opening != opening
                || before.next != Some(member.decl)
                || before_base != base
                || before_at != start
            {
                return None;
            }
            let evidence = check_index(
                ast,
                sm,
                pp,
                index,
                cs,
                opening,
                before_gap,
                base,
                start,
                outer_first,
                exempt_pairs,
                options,
                false,
                None,
            )
            .ok()?;
            Some((start, evidence))
        })
        .flatten();
    evidence.merge(&check_gap_r4(
        ast,
        sm,
        pp,
        index,
        cs,
        base,
        at_gap_lo,
        at,
        &exempt_locs,
        options,
        conditional_member.as_ref(),
        sink.as_deref_mut(),
    )?);

    // R4 for every enclosing namespace opening `O` of `at` (from `outer`
    // inwards, including `outer`, when `outer_first` is `Some`).
    evidence.merge(&check_enclosing_openings_r4(
        ast,
        sm,
        pp,
        index,
        cs,
        opening,
        outer_first,
        &exempt_locs,
        options,
        sink.as_deref_mut(),
    )?);

    if outer_first.is_some() {
        return Ok(evidence);
    }

    // Rule E (entry uniqueness) for every file on `at`'s includer path.
    evidence.merge(&check_rule_e_on_includer_path(
        sm,
        pp,
        index,
        cs,
        base,
        options,
        sink.as_deref_mut(),
    )?);

    // Walk up the includer chain to the translation-unit root.
    let mut cur_base = base;
    while let Some(inc) = index.sources.entries.get(&cur_base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur_base) else {
            break;
        };
        let is_builtin = sm
            .offset_of(parent_base)
            .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>");
        if is_builtin {
            break;
        }
        if cs.system_includes_user.contains(&parent_base) {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::SystemIncludesUserText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, parent_base),
                ));
            } else {
                return Err((
                    PlacementReason::SystemIncludesUserText,
                    HazardCause::SystemIncludesUserText,
                ));
            }
        } else {
            evidence.merge(&check_instance_before(
                cs,
                parent_base,
                hash,
                options,
                sink.as_deref_mut(),
            )?);
        }
        // R4 for the `#include` site on the includer path.
        let prev_sib = index.neighbours(ast.tu, parent_base, hash).0;
        let g_lo = prev_sib.map_or(parent_base, |m| m.span.hi);
        evidence.merge(&check_gap_r4(
            ast,
            sm,
            pp,
            index,
            cs,
            parent_base,
            g_lo,
            hash,
            &[],
            options,
            None,
            sink.as_deref_mut(),
        )?);
        cur_base = parent_base;
    }

    // Check prior main files replaced by `enter_next_main_file` (PCH snapshot
    // prefix files) and `-include`/`-imacros` command-line forced headers
    // entered before the current root file.
    for &prefix_file in pp.prefix_main_files() {
        let Some(len) = sm.file_len(prefix_file) else { continue };
        let pbase = sm.loc(prefix_file, 0);
        if pbase == cur_base {
            continue;
        }
        if cs.system_includes_user.contains(&pbase) {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::SystemIncludesUserText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, pbase),
                ));
                continue;
            }
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
        if cs.tu_system_instances.contains(&pbase) {
            continue;
        }
        evidence.merge(&check_prefix_instance(
            cs,
            pbase,
            pbase.with_offset(len),
            options,
            sink.as_deref_mut(),
        )?);
    }
    for inc in pp.incs() {
        if inc.kind != IncKind::CommandLine {
            continue;
        }
        let (Some(cmd_file), IncOutcome::Entered { base: cmd_base }) = (inc.file, inc.outcome)
        else {
            continue;
        };
        if cmd_base == cur_base {
            break;
        }
        if cs.system_includes_user.contains(&cmd_base) {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::SystemIncludesUserText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, cmd_base),
                ));
                continue;
            }
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
        if cs.tu_system_instances.contains(&cmd_base) {
            continue;
        }
        let Some(len) = sm.file_len(cmd_file) else { continue };
        evidence.merge(&check_prefix_instance(
            cs,
            cmd_base,
            cmd_base.with_offset(len),
            options,
            sink.as_deref_mut(),
        )?);
    }

    Ok(evidence)
}

/// Builds a [`PlacementSite`] from a file `Loc` (with zero-length byte range).
fn site_of_loc(sm: &SourceManager, loc: Loc) -> Option<PlacementSite> {
    if !loc.is_valid() {
        return None;
    }
    let phys = if loc.is_file() { loc } else { sm.expansion_loc(loc) };
    let (fid, start) = sm.offset_of(phys)?;
    let line = sm.line_col(phys).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(fid).to_owned(), byte_range: (start, start), line })
}

/// Builds a [`PlacementSite`] from a file `Span` `[lo, hi)`.
fn site_of_span(sm: &SourceManager, lo: Loc, hi: Loc) -> Option<PlacementSite> {
    if !lo.is_valid() {
        return None;
    }
    let plo = if lo.is_file() { lo } else { sm.expansion_loc(lo) };
    let (fid, start) = sm.offset_of(plo)?;
    let end = if hi.is_valid() {
        let phi = if hi.is_file() { hi } else { sm.expansion_loc(hi) };
        sm.offset_of(phi).filter(|&(efid, e)| efid == fid && e >= start).map_or(start, |(_, e)| e)
    } else {
        start
    };
    let line = sm.line_col(plo).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(fid).to_owned(), byte_range: (start, end), line })
}

/// Builds a [`PlacementSite`] covering the trimmed directive line of conditional
/// directive `cix`.
fn site_of_cond(sm: &SourceManager, pp: &PpRecord, cix: CondIx) -> Option<PlacementSite> {
    let crow = pp.cond(cix);
    if !crow.hash.is_file() {
        return site_of_loc(sm, crow.hash);
    }
    let (fid, start) = sm.offset_of(crow.hash)?;
    let end = if crow.end.is_file()
        && let Some((efid, raw_end)) = sm.offset_of(crow.end)
        && efid == fid
        && raw_end >= start
    {
        let text = sm.text(fid);
        text.get(start as usize..raw_end as usize).map_or(raw_end, |slice| {
            let trimmed = slice.trim_end_matches(['\r', '\n']);
            u32::try_from(trimmed.len())
                .ok()
                .and_then(|len| start.checked_add(len))
                .unwrap_or(raw_end)
        })
    } else {
        start
    };
    let line = sm.line_col(crow.hash).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(fid).to_owned(), byte_range: (start, end), line })
}

/// Builds a [`PlacementSite`] covering a directive line starting at `hash`.
fn site_of_directive_line(sm: &SourceManager, hash: Loc) -> Option<PlacementSite> {
    if !hash.is_file() {
        return site_of_loc(sm, hash);
    }
    let (fid, start) = sm.offset_of(hash)?;
    let text = sm.text(fid);
    let end = directive_line_trimmed_end(text, start as usize).map_or(start, |raw_end| {
        text.get(start as usize..raw_end).map_or(start, |raw| {
            let trimmed = raw.trim_end();
            u32::try_from(trimmed.len())
                .ok()
                .and_then(|len| start.checked_add(len))
                .unwrap_or(start)
        })
    });
    let line = sm.line_col(hash).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(fid).to_owned(), byte_range: (start, end), line })
}

/// Builds a [`PlacementSite`] for a hazard's raising location `loc`: trimmed
/// directive line when `loc` starts at `#`, identifier token span when `loc`
/// starts at an identifier (e.g. a macro mention), or zero-length offset
/// otherwise.
fn site_of_raising_loc(sm: &SourceManager, loc: Loc) -> Option<PlacementSite> {
    if !loc.is_valid() {
        return None;
    }
    let phys = if loc.is_file() { loc } else { sm.expansion_loc(loc) };
    let (fid, start) = sm.offset_of(phys)?;
    let text = sm.text(fid);
    let bytes = text.as_bytes();
    let start_usize = start as usize;
    let end = match bytes.get(start_usize) {
        Some(&b'#') => directive_line_trimmed_end(text, start_usize).map_or(start, |raw_end| {
            text.get(start_usize..raw_end).map_or(start, |raw| {
                let trimmed = raw.trim_end();
                u32::try_from(trimmed.len())
                    .ok()
                    .and_then(|len| start.checked_add(len))
                    .unwrap_or(start)
            })
        }),
        Some(&b) if b.is_ascii_alphabetic() || b == b'_' => {
            let mut i = start_usize + 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            u32::try_from(i).unwrap_or(start)
        }
        _ => start,
    };
    let line = sm.line_col(phys).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(fid).to_owned(), byte_range: (start, end), line })
}

/// Looks up the entered child instance base at `#include` directive location
/// `hash` in `inst` (`entered_children` is sorted by ascending `hash`).
fn entered_child_at(inst: &InstanceScan, hash: Loc) -> Option<Loc> {
    inst.entered_children
        .binary_search_by_key(&hash, |ch| ch.hash)
        .ok()
        .map(|idx| inst.entered_children[idx].child_base)
}

/// Returns `Some(child)` when `child_base` is a finalized user child instance
/// whose raw per-chain hazards can be expanded directly in place of the
/// parent's merged `summarize_uncancelled_hazards` entries.
fn expandable_child(cs: &ConfigScopeIndex, child_base: Loc) -> Option<&InstanceScan> {
    if cs.tu_system_instances.contains(&child_base) {
        return None;
    }
    let child = cs.instances.get(&child_base)?;
    (!child.row_mismatch).then_some(child)
}

/// Classifies a single `Hazard` from `InstanceScan` into a diagnostic
/// [`PlacementHazard`] and updates `evidence` identically to
/// `InstanceScan::try_waive_hazard` (WP-5294).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn evaluate_instance_hazard(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    h: &Hazard,
    is_unterminated: bool,
    at: Option<Loc>,
    exempt_locs: &[Loc],
    options: &PlacementOptions,
    evidence: &mut Step7Evidence,
) -> Option<PlacementHazard> {
    if exempt_locs.contains(&h.at)
        || h.cancelled_after.is_some_and(|until| at.is_none_or(|a| until < a))
    {
        return None;
    }
    // Inside an entered child header, standalone A5 waivers are suppressed when
    // the TU contains any uncertified skipped `#include`, matching
    // `summarize_uncancelled_hazards(any_unread_skipped_include)`.
    let suppress_a5_only = at.is_none() && cs.any_unread_skipped_include;

    let mut waived_by = PlacementAssumptions::NONE;
    let cancel_a5 = (!suppress_a5_only)
        .then(|| {
            h.cancelled_after_a5
                .as_ref()
                .filter(|(until, deps)| {
                    at.is_none_or(|a| *until < a) && a5_policy_admits(options, deps)
                })
                .map(|(_, deps)| (deps.as_ref(), true))
        })
        .flatten();
    let direct_a5 = (!suppress_a5_only)
        .then(|| {
            h.waived_by_a5
                .as_deref()
                .filter(|deps| a5_policy_admits(options, deps))
                .map(|deps| (deps, false))
        })
        .flatten();
    let a5_route = cancel_a5.into_iter().chain(direct_a5).min_by_key(|(deps, _)| {
        options.a6_observed_configurations && matches!(deps, A5Deps::Unknown(_, _))
    });
    let standalone_a5_is_unknown = match h.waived_by_a5.as_deref() {
        Some(A5Deps::Unknown(_, _)) => true,
        Some(A5Deps::Known(..) | A5Deps::None) => false,
        None => h.cancelled_after_a5.as_ref().is_some_and(|(until, d)| {
            at.is_none_or(|a| *until < a) && matches!(d.as_ref(), A5Deps::Unknown(_, _))
        }),
    };
    let mut used_a5_and_a6 = false;
    let mut used_pure_a6_over_unknown = false;
    if options.a6_observed_configurations
        && matches!(a5_route, Some((A5Deps::Unknown(_, _), _)))
        && let Some(pair) = &h.waived_by_a5_and_a6
        && matches!(pair.0, A5Deps::Known(..))
        && !matches!(
            &pair.0,
            A5Deps::Known(_, Some(arms)) if !arms.is_exact_known()
        )
        && pair.1.is_exact_known()
        && a5_policy_admits(options, &pair.0)
    {
        evidence.record_a5(&pair.0, options);
        evidence.record_a6(&pair.1);
        waived_by.insert(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL);
        waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        used_a5_and_a6 = true;
    } else if options.a6_observed_configurations
        && matches!(a5_route, Some((A5Deps::Unknown(_, _), _)))
        && let Some(deps) = &h.waived_by_a6
        && deps.is_exact_known()
    {
        evidence.record_a6(deps);
        waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        used_pure_a6_over_unknown = true;
    } else if let Some((deps, is_paired)) = a5_route {
        evidence.record_a5(deps, options);
        waived_by.insert(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL);
        if is_paired {
            waived_by.insert(PlacementAssumptions::R1_PAIRED_CHAINS);
        }
        if options.a6_observed_configurations && matches!(deps, A5Deps::Known(_, Some(_))) {
            waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        }
    } else if options.a6_observed_configurations {
        if let Some(deps) = &h.waived_by_a6
            && deps.is_admissible()
        {
            evidence.record_a6(deps);
            waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            if deps.is_exact_known() && standalone_a5_is_unknown {
                used_pure_a6_over_unknown = true;
            }
        } else if let Some(pair) = &h.waived_by_a5_and_a6 {
            let (a5_deps, a6_deps) = pair.as_ref();
            if a6_deps.is_admissible() && a5_policy_admits(options, a5_deps) {
                evidence.record_a5(a5_deps, options);
                evidence.record_a6(a6_deps);
                waived_by.insert(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL);
                waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
                used_a5_and_a6 = true;
            }
        }
    }

    let reason = if h.cause == HazardCause::SystemIncludesUserText {
        PlacementReason::SystemIncludesUserText
    } else {
        reason_for(h.witness)
    };

    // Extract A5 macro requirements (even when currently blocking so callers see
    // what A5 allowlist entries or unknown causes are needed). When pure A6
    // waived an `Unknown` A5 hazard (WP-5392), report no A5 requirement so
    // `first_unknown_a5` stays clear and walk/diagnostic parity holds. When A6
    // is enabled and an exact A5+A6 pair supersedes `Unknown` A5, report the
    // pair's closed `Known` A5 set even before the allowlist admits it.
    let exact_pair_for_unknown = options.a6_observed_configurations
        && standalone_a5_is_unknown
        && h.waived_by_a5_and_a6.as_deref().is_some_and(|(a5, a6)| {
            matches!(a5, A5Deps::Known(..))
                && !matches!(a5, A5Deps::Known(_, Some(arms)) if !arms.is_exact_known())
                && a6.is_exact_known()
        });
    let a5_deps_opt: Option<&A5Deps> = if used_pure_a6_over_unknown {
        None
    } else if used_a5_and_a6 || suppress_a5_only || exact_pair_for_unknown {
        h.waived_by_a5_and_a6.as_deref().map(|(a5, _)| a5)
    } else {
        h.waived_by_a5
            .as_deref()
            .or_else(|| h.waived_by_a5_and_a6.as_deref().map(|(a5, _)| a5))
            .or_else(|| {
                h.cancelled_after_a5
                    .as_ref()
                    .and_then(|(until, d)| at.is_none_or(|a| *until < a).then_some(d.as_ref()))
            })
    };
    let a5_macros = a5_deps_opt.map_or(AssumedExternalMacros::None, A5Deps::to_public);
    let a5_unknown_reason = a5_deps_opt.and_then(A5Deps::unknown_reason);
    let a5_unknown_macro = a5_deps_opt.and_then(A5Deps::unknown_macro).map(str::to_owned);

    // Extract A6 receipt requirements (even when A6 is OFF). When the combined
    // A5+A6 pair route waived this hazard, report that pair's A6 arms rather
    // than any separate `waived_by_a6` field (WP-5325).
    let a6_deps_opt: Option<&A6Deps> = if used_a5_and_a6 {
        h.waived_by_a5_and_a6.as_deref().map(|(_, a6)| a6)
    } else {
        h.waived_by_a6
            .as_deref()
            .or_else(|| h.waived_by_a5_and_a6.as_deref().map(|(_, a6)| a6))
            .or_else(|| match a5_deps_opt {
                Some(A5Deps::Known(_, Some(arms))) => Some(arms.as_ref()),
                _ => None,
            })
    };
    let a6_receipt = a6_deps_opt.map_or(AssumedObservedArms::None, A6Deps::to_public);
    let a6_is_unknown = matches!(a6_deps_opt, Some(A6Deps::Unknown));

    let rule = if is_unterminated {
        PlacementHazardRule::R1CrossesChain
    } else if h.a6_live_conflict {
        PlacementHazardRule::A6LiveConflict
    } else if a6_is_unknown {
        PlacementHazardRule::A6UnidentifiableArm
    } else {
        match h.cause {
            HazardCause::OpenByTest | HazardCause::OpenByCmdline => {
                if a5_deps_opt.is_some() || used_pure_a6_over_unknown {
                    PlacementHazardRule::A5ExternalMacro
                } else {
                    PlacementHazardRule::R2UnstableMacro
                }
            }
            HazardCause::SkippedInclude => PlacementHazardRule::R1SkippedInclude,
            HazardCause::ConditionalEntry => PlacementHazardRule::RuleEConditionalEntry,
            HazardCause::SystemIncludesUserText => PlacementHazardRule::Step7Precheck,
            HazardCause::UserPaste
            | HazardCause::PlatformPaste
            | HazardCause::RuleB2
            | HazardCause::RuleB3 => PlacementHazardRule::R2UnstableMacro,
            HazardCause::RuleB1 => {
                if h.witness.is_some() {
                    PlacementHazardRule::R1InactiveBranch
                } else {
                    PlacementHazardRule::R2UnstableMacro
                }
            }
            HazardCause::Other => {
                if h.witness.is_some() {
                    PlacementHazardRule::R1InactiveBranch
                } else {
                    PlacementHazardRule::R3LiveDirectiveOrText
                }
            }
        }
    };

    let raising_site = site_of_raising_loc(sm, h.at);
    let (chain_opener, arms) = if let Some((chain, _)) = h.witness {
        (site_of_cond(sm, pp, chain), cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain))
    } else {
        (raising_site.clone(), Vec::new())
    };

    Some(PlacementHazard {
        reason,
        rule,
        chain_opener,
        raising_site,
        arms,
        a5_macros,
        include_operand: cs.open_operands.get(&h.at).and_then(|op| op.name.clone()),
        a5_unknown_reason,
        a5_unknown_macro,
        a5_unknown_provenance: a5_deps_opt
            .map_or_else(Vec::new, |deps| provenance::placement(deps, sm, pp, cs, options)),
        a6_receipt,
        waived_by,
    })
}

/// Recursively expands raw per-chain hazards inside an entered child header
/// without emitting intermediate `summarize_uncancelled_hazards` merges, so
/// every distinct chain appears with only its own A5 names, `Unknown`
/// attribution, raising site, and A6 receipt (WP-5294).
fn expand_child_instance_hazards(
    sink: &mut HazardSink<'_>,
    cs: &ConfigScopeIndex,
    child_base: Loc,
    options: &PlacementOptions,
) {
    if !sink.visited_children.insert(child_base) {
        return;
    }
    let Some(child) = expandable_child(cs, child_base) else {
        return;
    };
    let sm = sink.sm;
    let pp = sink.pp;
    let slice = child.hazards.as_slice();
    let mut i = 0usize;
    while i < slice.len() {
        let h = &slice[i];
        i += 1;
        let cur_at = h.at;
        if h.from_child_summary
            && let Some(nested_base) = entered_child_at(child, cur_at)
        {
            let batch_start = i - 1;
            while i < slice.len() && slice[i].at == cur_at && slice[i].from_child_summary {
                i += 1;
            }
            let batch = &slice[batch_start..i];
            let any_active = batch.iter().any(|entry| entry.cancelled_after.is_none());
            if !any_active {
                continue;
            }
            if expandable_child(cs, nested_base).is_some() {
                expand_child_instance_hazards(sink, cs, nested_base, options);
            } else {
                for entry in batch {
                    let mut scratch = Step7Evidence::default();
                    if let Some(diag) = evaluate_instance_hazard(
                        sm,
                        pp,
                        cs,
                        entry,
                        false,
                        None,
                        &[],
                        options,
                        &mut scratch,
                    ) {
                        sink.push_hazard(diag);
                    }
                }
            }
            continue;
        }
        let mut scratch = Step7Evidence::default();
        if let Some(diag) =
            evaluate_instance_hazard(sm, pp, cs, h, false, None, &[], options, &mut scratch)
        {
            sink.push_hazard(diag);
        }
    }
}

/// Returns true iff `a` and `b` carry the exact same hazard payload ignoring
/// `raising_site`, so repeated identical call sites of one macro collapse to
/// their first raising site while distinct payloads (e.g. different A5 sets
/// from the same conditional chain) remain separate with their own raising
/// sites.
fn same_hazard_payload(a: &PlacementHazard, b: &PlacementHazard) -> bool {
    a.reason == b.reason
        && a.rule == b.rule
        && a.chain_opener == b.chain_opener
        && a.arms == b.arms
        && a.a5_macros == b.a5_macros
        && a.a5_unknown_reason == b.a5_unknown_reason
        && a.a5_unknown_macro == b.a5_unknown_macro
        && a.a5_unknown_provenance == b.a5_unknown_provenance
        && a.a6_receipt == b.a6_receipt
        && a.waived_by == b.waived_by
}

/// Removes duplicate [`PlacementHazard`] entries with identical payloads while
/// preserving first-occurrence order and the first entry's `raising_site`.
fn dedup_hazards_in_place(hazards: &mut Vec<PlacementHazard>) {
    let mut by_key: FxHashMap<(PlacementHazardRule, Option<PlacementSite>), Vec<usize>> =
        FxHashMap::default();
    let mut keep = Vec::with_capacity(hazards.len());
    for h in hazards.drain(..) {
        let key = (h.rule, h.chain_opener.clone());
        let bucket = by_key.entry(key).or_default();
        if bucket.iter().any(|&idx| same_hazard_payload(&keep[idx], &h)) {
            continue;
        }
        bucket.push(keep.len());
        keep.push(h);
    }
    *hazards = keep;
}

/// Detects a recursive re-entry of `file` while an outer instance of `file` on
/// its include stack has already executed its direct guard `#define`, so this
/// inner entry is skipped in full by the same guard (`NotTaken` wrapping the
/// file, equivalent to `IncOutcome::SkippedGuard`).
fn find_guard_skipped_reentry(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    file: FileId,
    inner_base: Loc,
    expected_conds: &[CondIx],
    open_guards: &FxHashMap<Loc, (FileId, CondIx, Symbol, Loc)>,
) -> Option<(CondIx, Symbol)> {
    let &first_c = expected_conds.first()?;
    let c0 = pp.cond(first_c);
    if c0.outcome() != CondOutcome::NotTaken {
        return None;
    }
    let next_c = c0.next()?;
    if pp.cond(next_c).kind() != CondKind::Endif {
        return None;
    }
    let c0_off = sm.offset_of(c0.hash)?.1;
    let mut cur = inner_base;
    while let Some(inc) = index.sources.entries.get(&cur) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur) else {
            break;
        };
        if let Some(&(of, outer_opener, gsym, def_hash)) = open_guards.get(&parent_base)
            && of == file
            && hash > def_hash
            && pp.cond(outer_opener).kind() == c0.kind()
            && sm.offset_of(pp.cond(outer_opener).hash).is_some_and(|(_, off)| off == c0_off)
        {
            return Some((outer_opener, gsym));
        }
        cur = parent_base;
    }
    None
}

/// Whether a macro-form `#include` operand is open: walks `operand_idents`
/// through `body_refs` and returns true if any reached identifier is unstable
/// (including open, platform, or `all_unstable`) or a dynamic built-in macro
/// (such as `__FILE__`, `__LINE__`, `__COUNTER__`, `__INCLUDE_LEVEL__`).
fn operand_is_open(table: &NameTable, interner: &Interner, operand_idents: &[Symbol]) -> bool {
    if table.all_unstable || operand_idents.is_empty() {
        return true;
    }
    let mut visited: FxHashSet<Symbol> = FxHashSet::default();
    let mut stack: Vec<Symbol> = operand_idents.to_vec();
    while let Some(sym) = stack.pop() {
        if !visited.insert(sym) {
            continue;
        }
        // A7 proves only text and body sites. In particular it cannot
        // make an otherwise computed include operand Fixed for E0 or R3.
        if table.is_unstable(sym)
            || table.entries.get(&sym).is_some_and(|e| e.a7_closed)
            || is_fixed_builtin_macro(interner.as_str(sym))
        {
            return true;
        }
        if let Some(entry) = table.entries.get(&sym) {
            if entry
                .first_canon
                .as_ref()
                .is_some_and(|d| d.tokens.iter().any(|t| matches!(t, CanonTok::Punct(Punct::Hash))))
            {
                return true;
            }
            stack.extend(entry.body_refs.iter().copied());
        }
    }
    false
}

/// Single classifier for Rule E sites (used by E0 and `inc_sites`).
fn site_kind(
    inc: &kiln_pp::Inclusion,
    hash: Loc,
    open_operands: &FxHashMap<Loc, include_operand::Operand>,
) -> SiteKind {
    match inc.kind {
        IncKind::Include | IncKind::Import | IncKind::CommandLine => {}
        IncKind::IncludeNext | IncKind::HeaderImport | IncKind::Embed => return SiteKind::Open,
    }
    if inc.kind != IncKind::CommandLine && open_operands.contains_key(&hash) {
        return SiteKind::Open;
    }
    match inc.outcome {
        IncOutcome::Entered { .. } | IncOutcome::SkippedGuard { .. } | IncOutcome::SkippedOnce => {
            inc.file.map_or(SiteKind::Open, SiteKind::Known)
        }
        _ => SiteKind::Open,
    }
}

/// Computes the root-to-leaf inclusion path `[(base_0, loc_0), ...]` for a
/// directive site `(parent_base, loc)` so two sites can be compared in TU order.
fn tu_path(
    sm: &SourceManager,
    index: &PlacementIndex,
    parent_base: Loc,
    loc: Loc,
) -> Vec<(Loc, Loc)> {
    if parent_base == Loc::INVALID {
        return vec![(loc, loc)];
    }
    let mut path = vec![(parent_base, loc)];
    let mut cur = parent_base;
    while let Some(inc) = index.sources.entries.get(&cur) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((pb, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur) else {
            break;
        };
        let is_builtin = sm
            .offset_of(pb)
            .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>");
        if is_builtin {
            break;
        }
        path.push((pb, hash));
        cur = pb;
    }
    path.reverse();
    path
}

/// Total order on root-to-leaf TU paths matching preprocessor execution order.
fn tu_cmp_paths_order(
    prefix_order: &[Loc],
    pa: &[(Loc, Loc)],
    pb: &[(Loc, Loc)],
) -> std::cmp::Ordering {
    let ra = pa[0].0;
    let rb = pb[0].0;
    if ra != rb {
        let pos_a = prefix_order.iter().position(|&b| b == ra);
        let pos_b = prefix_order.iter().position(|&b| b == rb);
        return match (pos_a, pos_b) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => ra.cmp(&rb),
        };
    }
    for k in 0..pa.len().min(pb.len()) {
        if pa[k].0 != pb[k].0 {
            return pa[k].0.cmp(&pb[k].0);
        }
        if pa[k].1 != pb[k].1 {
            return pa[k].1.cmp(&pb[k].1);
        }
    }
    pa.len().cmp(&pb.len())
}

fn tu_cmp_paths(cs: &ConfigScopeIndex, pa: &[(Loc, Loc)], pb: &[(Loc, Loc)]) -> std::cmp::Ordering {
    tu_cmp_paths_order(&cs.prefix_order, pa, pb)
}

/// One file instance on `at`'s path from leaf (`at`'s file) to root (main file).
struct PathStep {
    base: Loc,
    file: FileId,
    /// `None` for the root main file (`e(main)` = TU start);
    /// `Some((parent_base, hash, from_builtin))` for an included file.
    entry: Option<(Loc, Loc, bool)>,
}

/// E1 (certain entry): every path directive from the main file down to
/// `path[from_idx]` lies outside every conditional group of its file other than
/// that file's sound guard group, and is not in or entered from a prefix file.
fn path_entry_is_certain(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    path: &[PathStep],
    from_idx: usize,
) -> bool {
    for anc in &path[from_idx..] {
        if cs.prefix_bases.contains(&anc.base) {
            return false;
        }
        let Some((p_base, s_hash, from_builtin)) = anc.entry else {
            continue;
        };
        if from_builtin || cs.prefix_bases.contains(&p_base) {
            return false;
        }
        let parent_guard = cs.instances.get(&p_base).and_then(|ins| ins.sound_guard_opener);
        let ok = condition_stack(sm, pp, p_base, s_hash).into_iter().all(|c| {
            let opener = pp.cond(c).opener().unwrap_or(c);
            parent_guard == Some(opener)
        });
        if !ok {
            return false;
        }
    }
    true
}

/// Builds the leaf-to-root includer path starting at `base` up to the main file
/// (or a `<built-in>` entry).
fn build_includer_path(sm: &SourceManager, index: &PlacementIndex, base: Loc) -> Vec<PathStep> {
    let mut path: Vec<PathStep> = Vec::new();
    let mut cur_base = base;
    while let Some((cur_file, _)) = sm.offset_of(cur_base) {
        if sm.is_virtual(cur_file) && sm.file_name(cur_file) == "<built-in>" {
            break;
        }
        let Some(inc) = index.sources.entries.get(&cur_base) else {
            path.push(PathStep { base: cur_base, file: cur_file, entry: None });
            break;
        };
        let s_hash = sm.expansion_loc(inc.lo);
        let s_parent_opt = sm.entry_bounds(s_hash).filter(|&(p, _)| p < cur_base).map(|(p, _)| p);
        let from_builtin = s_parent_opt.is_none_or(|p| {
            sm.offset_of(p)
                .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>")
        });
        path.push(PathStep {
            base: cur_base,
            file: cur_file,
            entry: Some((s_parent_opt.unwrap_or(Loc::INVALID), s_hash, from_builtin)),
        });
        if from_builtin {
            break;
        }
        let Some(next_base) = s_parent_opt else { break };
        cur_base = next_base;
    }
    path
}

/// Returns true iff `instance` (and all its entered children) cannot `#undef`
/// or alter macro `g`. Fails closed on TU-scope system headers because their
/// `#undef` directives are not scanned into the name table.
fn instance_leaves_macro_alone(cs: &ConfigScopeIndex, base: Loc, g: Symbol) -> bool {
    if cs.tu_system_instances.contains(&base) {
        return false;
    }
    let Some(scan) = cs.instances.get(&base) else {
        return false;
    };
    if scan.row_mismatch
        || !scan.skipped_guard_children.is_empty()
        || !scan.entered_sys_children.is_empty()
    {
        return false;
    }
    if scan.macro_ops.iter().any(|op| op.sym == g) {
        return false;
    }
    scan.entered_children.iter().all(|c| instance_leaves_macro_alone(cs, c.child_base, g))
}

/// Rule E provably-dead prior instance exclusion:
/// Returns true iff `site` (a `Known(f)` site entering `b`) is guaranteed in
/// every configuration `C'` to skip its entire file `f` (emitting zero tokens
/// and zero directives and never reaching `at`):
/// 1. `site` stands in a certain-entry parent instance `p` (outside every
///    conditional except `p`'s sound guard, not in a prefix file), with no
///    `Open` site before `site` in TU order and no prior site targeting any
///    file on `p`'s includer path before its entry;
/// 2. `b` is wrapped end-to-end by a single top-level `NotTaken` `#ifndef G`
///    or `#if !defined(G)` group (no `#else`/`#elif`, no tokens outside);
/// 3. `p` has an unconditional `#define G` (outside every conditional except
///    `p`'s sound guard) before `site`, with no intervening `#undef G`, no
///    conditional `#define`/`#undef` of `G` in `p` or any entered child between
///    that `#define G` and `site`, no guard-/once-skipped `#include` between
///    them, and no `push_macro`/`pop_macro` affecting `G` (and `!all_unstable`).
fn is_site_provably_dead(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    site: &IncSite,
    site_path: &[(Loc, Loc)],
    options: &PlacementOptions,
) -> bool {
    let Some(b) = site.entered_base else {
        return false;
    };
    let Some(g) = cs.instances.get(&b).and_then(|ins| ins.dead_ifndef_guard) else {
        return false;
    };
    if cs.all_unstable || cs.pragma_pushed_or_popped.contains(&g) {
        return false;
    }
    let p = site.parent_base;
    if p == Loc::INVALID || cs.prefix_bases.contains(&p) {
        return false;
    }
    let Some(p_scan) = cs.instances.get(&p) else {
        return false;
    };
    if p_scan.row_mismatch {
        return false;
    }
    // `site` itself must lie outside every conditional in `p` except `p`'s sound guard.
    let p_guard = p_scan.sound_guard_opener;
    let site_uncond = condition_stack(sm, pp, p, site.hash).into_iter().all(|c| {
        let opener = pp.cond(c).opener().unwrap_or(c);
        p_guard == Some(opener)
    });
    if !site_uncond {
        return false;
    }
    // `p` itself must have certain entry along known sites with no prior open
    // sites in TU order and no prior site targeting any file on `p`'s path.
    let p_path = build_includer_path(sm, index, p);
    if p_path.is_empty() {
        return false;
    }
    for step in &p_path {
        if step.entry.is_some() && !cs.known_entered_bases.contains(&step.base) {
            return false;
        }
    }
    if !path_entry_is_certain(sm, pp, cs, &p_path, 0) {
        return false;
    }
    for other in &cs.inc_sites {
        let other_sp = tu_path(sm, index, other.parent_base, other.hash);
        if tu_cmp_paths(cs, &other_sp, site_path) != std::cmp::Ordering::Less {
            continue;
        }
        if matches!(other.kind, SiteKind::Open) {
            return false;
        }
        for step in &p_path {
            if other.entered_base != Some(step.base) && other.kind == SiteKind::Known(step.file) {
                return false;
            }
        }
    }
    for other in &cs.rule_e_a5_skipped_sites {
        let other_sp = tu_path(sm, index, other.parent_base, other.hash);
        if tu_cmp_paths(cs, &other_sp, site_path) != std::cmp::Ordering::Less {
            continue;
        }
        if !a5_policy_admits(options, &other.a5_deps) {
            return false;
        }
        for step in &p_path {
            if other.sm_files.contains(&step.file) {
                return false;
            }
        }
    }
    // Condition 3: last `#define`/`#undef` of `g` in `p` before `site.hash`
    // must be an unconditional `#define G`, with no intervening child altering `g`.
    let Some(last_op) = p_scan.macro_ops.iter().rev().find(|op| op.hash < site.hash && op.sym == g)
    else {
        return false;
    };
    if !last_op.is_define || !last_op.unconditional {
        return false;
    }
    let def_hash = last_op.hash;
    if p_scan.skipped_guard_children.iter().any(|&(h, _)| def_hash < h && h < site.hash)
        || p_scan.entered_sys_children.iter().any(|&h| def_hash < h && h < site.hash)
    {
        return false;
    }
    for child in &p_scan.entered_children {
        if def_hash < child.hash
            && child.hash < site.hash
            && !instance_leaves_macro_alone(cs, child.child_base, g)
        {
            return false;
        }
    }
    true
}

/// Computes the A6 waiver required to make path entry E1 certain for
/// `path[from_idx..]` when all path directives are outside prefix/builtin files
/// and only enclosed in live non-guard conditionals whose non-live sibling arms
/// can be waived (WP-5282). Returns `None` if entry fails E1 for a non-conditional
/// reason (prefix file or `<built-in>`).
fn path_entry_a6_waiver(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    path: &[PathStep],
    from_idx: usize,
) -> Option<A6Deps> {
    let mut deps = A6Deps::None;
    for anc in &path[from_idx..] {
        if cs.prefix_bases.contains(&anc.base) {
            return None;
        }
        let Some((p_base, s_hash, from_builtin)) = anc.entry else {
            continue;
        };
        if from_builtin || cs.prefix_bases.contains(&p_base) {
            return None;
        }
        let p_inst = cs.instances.get(&p_base);
        let parent_guard = p_inst.and_then(|ins| ins.sound_guard_opener);
        let parent_a6_guard = p_inst.and_then(|ins| ins.a6_sound_guard.as_ref());
        for c in condition_stack(sm, pp, p_base, s_hash) {
            let opener = pp.cond(c).opener().unwrap_or(c);
            if parent_guard == Some(opener) {
                continue;
            }
            if let Some(a6_guard) = parent_a6_guard
                && c == a6_guard.opener
            {
                deps.merge(&a6_guard.deps);
                continue;
            }
            if pp.cond(c).outcome() != CondOutcome::Taken {
                return None;
            }
            deps.merge(&cs.cond_arm_map.non_live_arms_of_chain(sm, pp, opener));
            if deps.has_conflict() {
                return None;
            }
        }
    }
    if deps.has_conflict() { None } else { Some(deps) }
}

/// Rule E (single entry, spec/ast.md §4.3.1 step 7):
/// - **E0:** every path directive is a known site.
/// - Walk leaf to root (main file included) with horizon `h` (initially end of
///   TU). For each path file `f`, let `K(f)` be every site before `h`, other
///   than `e(f)` (and excluding provably-dead prior instances), that is open or
///   known with target `f`. If `K(f)` is non-empty, require **E1** (certain
///   entry), **E2** (shield point `σ`), and **E3** (every site in `K(f)`
///   strictly after `σ`), then set `h = σ`.
#[allow(clippy::too_many_lines)]
fn check_rule_e_on_includer_path(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    base: Loc,
    options: &PlacementOptions,
    mut sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    let path = build_includer_path(sm, index, base);

    let mut evidence = Step7Evidence::default();
    // E0: every path directive is a known site.
    for step in &path {
        if step.entry.is_some() && !cs.known_entered_bases.contains(&step.base) {
            let operand = step.entry.and_then(|(_, hash, _)| cs.open_operands.get(&hash));
            let proof = operand.and_then(|op| op.proof.as_ref()).filter(|p| p.target == step.file);
            let admitted = proof.filter(|p| p.admitted(options));
            if let Some(p) = admitted {
                p.record(&mut evidence, options);
            }
            if let Some(sink) = sink.as_deref_mut() {
                let site = step
                    .entry
                    .and_then(|(_, hash, _)| site_of_directive_line(sm, hash))
                    .or_else(|| site_of_loc(sm, step.base));
                let hazard = PlacementHazard {
                    reason: PlacementReason::ConditionalEntry { file: step.file },
                    rule: PlacementHazardRule::RuleEConditionalEntry,
                    chain_opener: site.clone(),
                    raising_site: site,
                    arms: Vec::new(),
                    a5_macros: proof.map_or(AssumedExternalMacros::None, |p| p.a5.to_public()),
                    include_operand: operand.and_then(|op| op.name.clone()),
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: proof.map_or(AssumedObservedArms::None, |p| p.a6.to_public()),
                    waived_by: admitted
                        .map_or(PlacementAssumptions::NONE, include_operand::Binding::assumptions),
                };
                if admitted.is_some() {
                    sink.push_hazard(hazard);
                } else {
                    sink.push_blocking(hazard);
                }
            } else if admitted.is_none() {
                return Err((
                    PlacementReason::ConditionalEntry { file: step.file },
                    HazardCause::ConditionalEntry,
                ));
            }
        }
    }

    // Walk leaf to root with horizon `h` (initially end of TU).
    let mut horizon: Option<Vec<(Loc, Loc)>> = None;
    for (idx, step) in path.iter().enumerate() {
        let step_site = if sink.is_some() {
            step.entry
                .and_then(|(_, hash, _)| site_of_directive_line(sm, hash))
                .or_else(|| site_of_loc(sm, step.base))
        } else {
            None
        };
        for &(p_base, hash, a) in &cs.rule_e_skipped_assumptions {
            if let Some(hp) = &horizon {
                let sp = tu_path(sm, index, p_base, hash);
                if tu_cmp_paths(cs, &sp, hp) != std::cmp::Ordering::Less {
                    continue;
                }
            }
            evidence.insert_assumptions(a);
            cs.a7.record(
                p_base,
                hash..hash.with_offset(1),
                options,
                &mut evidence,
                sink.as_deref_mut(),
                cs.skipped_sources.as_deref(),
            )?;
        }
        let mut live_k_paths: Vec<Vec<(Loc, Loc)>> = Vec::new();
        let mut a6_k_sites: Vec<(Vec<(Loc, Loc)>, &A6Deps)> = Vec::new();
        let mut any_live_conflict = false;
        let mut a6_candidate_when_off = A6Deps::None;
        let mut all_sites_a6_waivable_if_on = true;
        let mut first_k_site: Option<PlacementSite> = None;
        let mut first_operand = None;

        for site in &cs.inc_sites {
            if site.entered_base == Some(step.base) {
                continue;
            }
            let matches_f =
                matches!(site.kind, SiteKind::Open) || site.kind == SiteKind::Known(step.file);
            if !matches_f {
                continue;
            }
            let sp = tu_path(sm, index, site.parent_base, site.hash);
            if let Some(hp) = &horizon
                && tu_cmp_paths(cs, &sp, hp) != std::cmp::Ordering::Less
            {
                continue;
            }
            if site.kind == SiteKind::Known(step.file)
                && is_site_provably_dead(sm, pp, index, cs, site, &sp, options)
            {
                continue;
            }
            // A proved operand excludes other files only. The actual resolved
            // target stays in K(f) exactly as it does for a literal include.
            let operand = cs.open_operands.get(&site.hash);
            if let Some(proof) = operand.and_then(|op| op.proof.as_ref())
                && proof.target != step.file
                && proof.admitted(options)
            {
                proof.record(&mut evidence, options);
                if let Some(sink) = sink.as_deref_mut() {
                    sink.push_hazard(PlacementHazard {
                        reason: PlacementReason::ConditionalEntry { file: step.file },
                        rule: PlacementHazardRule::RuleEConditionalEntry,
                        chain_opener: step_site.clone(),
                        raising_site: site_of_directive_line(sm, site.hash),
                        arms: Vec::new(),
                        a5_macros: proof.a5.to_public(),
                        include_operand: operand.and_then(|op| op.name.clone()),
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt: proof.a6.to_public(),
                        waived_by: proof.assumptions(),
                    });
                }
                continue;
            }
            if sink.is_some() {
                if first_k_site.is_none() {
                    first_k_site = site_of_directive_line(sm, site.hash);
                    first_operand = operand;
                }
                if let Some(a6_deps) = site.skipped_in_non_live_a6.as_deref() {
                    if a6_deps.has_conflict() {
                        any_live_conflict = true;
                        all_sites_a6_waivable_if_on = false;
                    } else if a6_deps.is_admissible() {
                        a6_candidate_when_off.merge(a6_deps);
                    } else {
                        all_sites_a6_waivable_if_on = false;
                    }
                } else {
                    all_sites_a6_waivable_if_on = false;
                }
            }
            if options.a6_observed_configurations
                && let Some(a6_deps) = site.skipped_in_non_live_a6.as_deref()
                && a6_deps.is_admissible()
            {
                a6_k_sites.push((sp, a6_deps));
            } else {
                live_k_paths.push(sp);
            }
        }
        for site in &cs.rule_e_a5_skipped_sites {
            let sp = tu_path(sm, index, site.parent_base, site.hash);
            if let Some(hp) = &horizon
                && tu_cmp_paths(cs, &sp, hp) != std::cmp::Ordering::Less
            {
                continue;
            }
            if a5_policy_admits(options, &site.a5_deps) {
                evidence.insert_assumptions(site.assumptions);
                cs.a7.record(
                    site.parent_base,
                    site.hash..site.hash.with_offset(1),
                    options,
                    &mut evidence,
                    sink.as_deref_mut(),
                    cs.skipped_sources.as_deref(),
                )?;
                evidence.record_a5(&site.a5_deps, options);
                if let Some(sink) = sink.as_deref_mut() {
                    sink.record_unknown_a5_deps(
                        &site.a5_deps,
                        step_site.clone(),
                        site_of_directive_line(sm, site.hash),
                    );
                }
                if site.sm_files.contains(&step.file) {
                    if sink.is_some() {
                        if first_k_site.is_none() {
                            first_k_site = site_of_directive_line(sm, site.hash);
                        }
                        if site.a6_deps.has_conflict() {
                            any_live_conflict = true;
                            all_sites_a6_waivable_if_on = false;
                        } else if site.a6_deps.is_admissible() {
                            a6_candidate_when_off.merge(&site.a6_deps);
                        } else {
                            all_sites_a6_waivable_if_on = false;
                        }
                    }
                    if options.a6_observed_configurations && site.a6_deps.is_admissible() {
                        a6_k_sites.push((sp, &site.a6_deps));
                    } else {
                        live_k_paths.push(sp);
                    }
                }
            } else {
                if sink.is_some() {
                    if first_k_site.is_none() {
                        first_k_site = site_of_directive_line(sm, site.hash);
                    }
                    if site.a6_deps.has_conflict() {
                        any_live_conflict = true;
                        all_sites_a6_waivable_if_on = false;
                    } else if site.a6_deps.is_admissible() {
                        a6_candidate_when_off.merge(&site.a6_deps);
                    } else {
                        all_sites_a6_waivable_if_on = false;
                    }
                }
                if options.a6_observed_configurations && site.a6_deps.is_admissible() {
                    a6_k_sites.push((sp, &site.a6_deps));
                } else {
                    live_k_paths.push(sp);
                }
            }
        }
        if live_k_paths.is_empty() && a6_k_sites.is_empty() {
            continue;
        }
        // First check if E1 + E2 + E3 already hold without waiving any A6 sites
        // (so we never spuriously emit `A6-observed-configurations`).
        let certain_no_a6 = path_entry_is_certain(sm, pp, cs, &path, idx);
        let sigma_loc_opt = cs.instances.get(&step.base).and_then(|ins| ins.shield_at);
        if certain_no_a6 && let Some(sigma_loc) = sigma_loc_opt {
            let sigma_path = tu_path(sm, index, step.base, sigma_loc);
            let all_after = live_k_paths
                .iter()
                .chain(a6_k_sites.iter().map(|(sp, _)| sp))
                .all(|sp| tu_cmp_paths(cs, sp, &sigma_path) == std::cmp::Ordering::Greater);
            if all_after {
                horizon = Some(sigma_path);
                continue;
            }
        }
        let raising_site = first_k_site.or_else(|| step_site.clone());
        if !options.a6_observed_configurations {
            if let Some(sink) = sink.as_deref_mut() {
                let a6_receipt =
                    if all_sites_a6_waivable_if_on && a6_candidate_when_off.is_admissible() {
                        a6_candidate_when_off.to_public()
                    } else {
                        AssumedObservedArms::None
                    };
                let rule = if any_live_conflict {
                    PlacementHazardRule::A6LiveConflict
                } else {
                    PlacementHazardRule::RuleEConditionalEntry
                };
                sink.push_blocking(PlacementHazard {
                    reason: PlacementReason::ConditionalEntry { file: step.file },
                    rule,
                    chain_opener: step_site,
                    raising_site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: first_operand.and_then(|op| op.name.clone()),
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt,
                    waived_by: PlacementAssumptions::NONE,
                });
                continue;
            }
            return Err((
                PlacementReason::ConditionalEntry { file: step.file },
                HazardCause::ConditionalEntry,
            ));
        }
        // Under A6: waive non-live skipped `#include` sites in `a6_k_sites`
        // (recording ONLY the ones actually needed to clear `K(f)`).
        if live_k_paths.is_empty() {
            let mut merged_a6 = A6Deps::None;
            for (_, deps) in &a6_k_sites {
                evidence.record_a6(deps);
                if sink.is_some() {
                    merged_a6.merge(deps);
                }
            }
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_hazard(PlacementHazard {
                    reason: PlacementReason::ConditionalEntry { file: step.file },
                    rule: PlacementHazardRule::RuleEConditionalEntry,
                    chain_opener: step_site,
                    raising_site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: first_operand.and_then(|op| op.name.clone()),
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: merged_a6.to_public(),
                    waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                });
            }
            continue;
        }
        // Live sites remain in `K(f)`: require E1 (optionally waiving live
        // enclosing non-guard conditionals' non-live sibling arms), E2 (strict
        // shield or A6-observed sound guard fallback, WP-5391), and E3 for all
        // live sites; waive any `a6_k_sites` that lie `<= sigma_path`.
        let e1_a6 = if certain_no_a6 {
            Some(A6Deps::None)
        } else {
            path_entry_a6_waiver(sm, pp, cs, &path, idx)
        };
        let a6_guard_opt = cs.instances.get(&step.base).and_then(|ins| ins.a6_sound_guard.as_ref());
        let chosen_shield = e1_a6.and_then(|e1_deps| {
            if let Some(sigma_loc) = sigma_loc_opt {
                let sigma_path = tu_path(sm, index, step.base, sigma_loc);
                if live_k_paths
                    .iter()
                    .all(|sp| tu_cmp_paths(cs, sp, &sigma_path) == std::cmp::Ordering::Greater)
                {
                    return Some((e1_deps, sigma_path, None));
                }
            }
            if let Some(a6_guard) = a6_guard_opt {
                let sigma_path = tu_path(sm, index, step.base, a6_guard.define_hash);
                if live_k_paths
                    .iter()
                    .all(|sp| tu_cmp_paths(cs, sp, &sigma_path) == std::cmp::Ordering::Greater)
                {
                    return Some((e1_deps, sigma_path, Some(&a6_guard.deps)));
                }
            }
            None
        });
        let Some((e1_deps, sigma_path, guard_a6_deps)) = chosen_shield else {
            if let Some(sink) = sink.as_deref_mut() {
                let rule = if any_live_conflict {
                    PlacementHazardRule::A6LiveConflict
                } else {
                    PlacementHazardRule::RuleEConditionalEntry
                };
                sink.push_blocking(PlacementHazard {
                    reason: PlacementReason::ConditionalEntry { file: step.file },
                    rule,
                    chain_opener: step_site,
                    raising_site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: first_operand.and_then(|op| op.name.clone()),
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: AssumedObservedArms::None,
                    waived_by: PlacementAssumptions::NONE,
                });
                continue;
            }
            return Err((
                PlacementReason::ConditionalEntry { file: step.file },
                HazardCause::ConditionalEntry,
            ));
        };
        evidence.record_a6(&e1_deps);
        let mut used_a6 = if sink.is_some() { e1_deps } else { A6Deps::None };
        if let Some(deps) = guard_a6_deps {
            evidence.record_a6(deps);
            if sink.is_some() {
                used_a6.merge(deps);
            }
        }
        for (sp, deps) in &a6_k_sites {
            if tu_cmp_paths(cs, sp, &sigma_path) != std::cmp::Ordering::Greater {
                evidence.record_a6(deps);
                if sink.is_some() {
                    used_a6.merge(deps);
                }
            }
        }
        if let Some(sink) = sink.as_deref_mut()
            && used_a6.is_admissible()
        {
            sink.push_hazard(PlacementHazard {
                reason: PlacementReason::ConditionalEntry { file: step.file },
                rule: PlacementHazardRule::RuleEConditionalEntry,
                chain_opener: step_site,
                raising_site,
                arms: Vec::new(),
                a5_macros: AssumedExternalMacros::None,
                include_operand: first_operand.and_then(|op| op.name.clone()),
                a5_unknown_reason: None,
                a5_unknown_macro: None,
                a5_unknown_provenance: Vec::new(),
                a6_receipt: used_a6.to_public(),
                waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
            });
        }
        horizon = Some(sigma_path);
    }
    Ok(evidence)
}

fn check_prefix_instance(
    cs: &ConfigScopeIndex,
    base: Loc,
    end: Loc,
    options: &PlacementOptions,
    mut sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    let mut evidence = check_instance_before(cs, base, end, options, sink.as_deref_mut())?;
    if !cs.tu_system_instances.contains(&base)
        && let Some(inst) = cs.instances.get(&base)
        && !inst.ends_at_boundary
    {
        let waived = options.a6_observed_configurations
            && inst.live_ends_at_boundary
            && !inst.live_boundary_a6_deps.has_conflict();
        if waived {
            evidence.record_a6(&inst.live_boundary_a6_deps);
            if let Some(sink) = sink {
                let site = site_of_loc(sink.sm, base);
                sink.push_hazard(PlacementHazard {
                    reason: PlacementReason::UnknownText,
                    rule: PlacementHazardRule::PrefixBoundary,
                    chain_opener: site.clone(),
                    raising_site: site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: inst.live_boundary_a6_deps.to_public(),
                    waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                });
            }
        } else if let Some(sink) = sink {
            let site = site_of_loc(sink.sm, base);
            let rule = if inst.live_boundary_a6_deps.has_conflict() {
                PlacementHazardRule::A6LiveConflict
            } else {
                PlacementHazardRule::PrefixBoundary
            };
            sink.push_blocking(PlacementHazard {
                reason: PlacementReason::UnknownText,
                rule,
                chain_opener: site.clone(),
                raising_site: site,
                arms: Vec::new(),
                a5_macros: AssumedExternalMacros::None,
                include_operand: None,
                a5_unknown_reason: None,
                a5_unknown_macro: None,
                a5_unknown_provenance: Vec::new(),
                a6_receipt: inst.live_boundary_a6_deps.to_public(),
                waived_by: PlacementAssumptions::NONE,
            });
        } else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
    }
    Ok(evidence)
}

fn check_instance_before(
    cs: &ConfigScopeIndex,
    base: Loc,
    at: Loc,
    options: &PlacementOptions,
    sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    check_instance_in_span_exempt(cs, base, None, at, &[], options, sink)
}

#[allow(clippy::too_many_lines)]
fn check_instance_in_span_exempt(
    cs: &ConfigScopeIndex,
    base: Loc,
    floor: Option<Loc>,
    at: Loc,
    exempt_locs: &[Loc],
    options: &PlacementOptions,
    sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    if cs.system_includes_user.contains(&base) {
        if let Some(sink) = sink {
            sink.push_blocking(simple_hazard(
                PlacementReason::SystemIncludesUserText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sink.sm, base),
            ));
            return Ok(Step7Evidence::default());
        }
        return Err((PlacementReason::SystemIncludesUserText, HazardCause::SystemIncludesUserText));
    }
    if cs.tu_system_instances.contains(&base) {
        return Ok(Step7Evidence::default());
    }
    let Some(inst) = cs.instances.get(&base) else {
        if let Some(sink) = sink {
            sink.push_blocking(simple_hazard(
                PlacementReason::UnknownText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sink.sm, base),
            ));
            return Ok(Step7Evidence::default());
        }
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    };
    let lo = floor.unwrap_or(base).max(base);
    let Some(sink) = sink else {
        // Fast `FirstRefusal` path: zero diagnostic overhead, exact early exit.
        let mut extra = match inst.check_hazards_in_exempt(lo, at, exempt_locs, options) {
            Ok(ev) => ev,
            Err(h) => {
                let reason = if h.cause == HazardCause::SystemIncludesUserText {
                    PlacementReason::SystemIncludesUserText
                } else {
                    reason_for(h.witness)
                };
                return Err((reason, h.cause));
            }
        };
        extra.insert_assumptions(inst.assumptions_in(lo, at));
        let ft_a6 = inst.observed_ft_a6_in(lo, at);
        if !ft_a6.is_none() {
            extra.record_a6(&ft_a6);
        }
        cs.a7.record(base, lo..at, options, &mut extra, None, None)?;
        return Ok(extra);
    };

    if inst.row_mismatch {
        let site = site_of_loc(sink.sm, base);
        sink.push_blocking(PlacementHazard {
            reason: PlacementReason::UnknownText,
            rule: PlacementHazardRule::Step7Precheck,
            chain_opener: site.clone(),
            raising_site: site,
            arms: Vec::new(),
            a5_macros: AssumedExternalMacros::None,
            include_operand: None,
            a5_unknown_reason: None,
            a5_unknown_macro: None,
            a5_unknown_provenance: Vec::new(),
            a6_receipt: AssumedObservedArms::None,
            waived_by: PlacementAssumptions::NONE,
        });
        return Ok(Step7Evidence::default());
    }

    let sm = sink.sm;
    let pp = sink.pp;
    let mut extra = Step7Evidence::default();
    let unterm_end = inst.unterminated.partition_point(|h| h.at < at);
    let unterm_slice = &inst.unterminated[..unterm_end];
    let ord_start = inst.hazards.partition_point(|h| h.at < lo);
    let ord_end = inst.hazards[ord_start..].partition_point(|h| h.at < at) + ord_start;
    let ord_slice = &inst.hazards[ord_start..ord_end];

    // Two-pointer merge in ascending `h.at` order (ordinary before unterminated
    // on tie `o.at <= u.at`, matching `InstanceScan::check_hazards_in_exempt`).
    let mut ui = 0usize;
    let mut oi = 0usize;
    while ui < unterm_slice.len() || oi < ord_slice.len() {
        let take_ord = match (ord_slice.get(oi), unterm_slice.get(ui)) {
            (Some(o), Some(u)) => o.at <= u.at,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if take_ord {
            let h = &ord_slice[oi];
            oi += 1;
            let cur_at = h.at;
            if h.from_child_summary
                && let Some(child_base) = entered_child_at(inst, cur_at)
            {
                let batch_start = oi - 1;
                while oi < ord_slice.len()
                    && ord_slice[oi].at == cur_at
                    && ord_slice[oi].from_child_summary
                {
                    oi += 1;
                }
                let batch = &ord_slice[batch_start..oi];
                // Step A: evaluate the parent summary batch identically to
                // `FirstRefusal` so `extra` and `sink.first_refusal` match the
                // normal path bit-for-bit.
                let mut first_batch_refusal: Option<(&Hazard, PlacementReason)> = None;
                for entry in batch {
                    if !InstanceScan::try_waive_hazard(entry, at, exempt_locs, options, &mut extra)
                    {
                        let reason = if entry.cause == HazardCause::SystemIncludesUserText {
                            PlacementReason::SystemIncludesUserText
                        } else {
                            reason_for(entry.witness)
                        };
                        sink.record_refusal(reason);
                        if first_batch_refusal.is_none() {
                            first_batch_refusal = Some((entry, reason));
                        }
                    }
                }
                // Step B: emit per-chain child diagnostics (and first-leaf
                // `A5Deps::Unknown` attribution) without cross-chain summary
                // merging.
                let any_active = batch.iter().any(|entry| {
                    !exempt_locs.contains(&entry.at)
                        && entry.cancelled_after.is_none_or(|until| until >= at)
                });
                if any_active {
                    let start_len = sink.hazards.len();
                    if expandable_child(cs, child_base).is_some() {
                        expand_child_instance_hazards(sink, cs, child_base, options);
                        // If this entered header's summary batch refused, ensure
                        // the first blocking hazard in this child's slice has
                        // exact `reason == summary_reason`. When per-chain
                        // expansion already yields that exact witness first, keep
                        // only the clean per-chain entries; otherwise prepend the
                        // refusing summary hazard right before the per-chain
                        // entries so `first_blocking.reason == verdict_err` holds
                        // unconditionally under every policy.
                        if let Some((refusing_entry, summary_reason)) = first_batch_refusal {
                            let first_child_blocking = sink.hazards[start_len..]
                                .iter()
                                .find(|h| h.waived_by.is_empty())
                                .map(|h| h.reason);
                            if first_child_blocking != Some(summary_reason) {
                                let mut scratch = Step7Evidence::default();
                                if let Some(mut summary_diag) = evaluate_instance_hazard(
                                    sm,
                                    pp,
                                    cs,
                                    refusing_entry,
                                    false,
                                    Some(at),
                                    exempt_locs,
                                    options,
                                    &mut scratch,
                                ) {
                                    summary_diag.waived_by = PlacementAssumptions::NONE;
                                    sink.hazards.insert(start_len, summary_diag);
                                }
                            }
                        }
                    } else {
                        for entry in batch {
                            let mut scratch = Step7Evidence::default();
                            if let Some(diag) = evaluate_instance_hazard(
                                sm,
                                pp,
                                cs,
                                entry,
                                false,
                                Some(at),
                                exempt_locs,
                                options,
                                &mut scratch,
                            ) {
                                sink.push_hazard(diag);
                            }
                        }
                    }
                }
                continue;
            }
            if exempt_locs.contains(&h.at) {
                continue;
            }
            if let Some(diag) = evaluate_instance_hazard(
                sm,
                pp,
                cs,
                h,
                false,
                Some(at),
                exempt_locs,
                options,
                &mut extra,
            ) {
                if diag.waived_by.is_empty() {
                    sink.record_refusal(diag.reason);
                }
                sink.push_hazard(diag);
            }
        } else {
            let h = &unterm_slice[ui];
            ui += 1;
            if exempt_locs.contains(&h.at) {
                continue;
            }
            if let Some(diag) = evaluate_instance_hazard(
                sm,
                pp,
                cs,
                h,
                true,
                Some(at),
                exempt_locs,
                options,
                &mut extra,
            ) {
                if diag.waived_by.is_empty() {
                    sink.record_refusal(diag.reason);
                }
                sink.push_hazard(diag);
            }
        }
    }

    extra.insert_assumptions(inst.assumptions_in(lo, at));
    let ft_a6 = inst.observed_ft_a6_in(lo, at);
    if !ft_a6.is_none() {
        extra.record_a6(&ft_a6);
    }
    cs.a7.record(base, lo..at, options, &mut extra, Some(sink), cs.skipped_sources.as_deref())?;
    Ok(extra)
}

/// Computes the start `g_lo` of R4's gap `G` preceding namespace opening `decl`
/// within instance `o_base`: the end of `decl`'s previous lexical sibling in
/// `parent`, else `parent`'s opening `{`, else `o_base`.
fn opening_gap_lo(
    index: &PlacementIndex,
    decl: DeclId,
    parent: DeclId,
    o_base: Loc,
    head_lo: Loc,
) -> Result<Loc, (PlacementReason, HazardCause)> {
    let parent_body_lo = match index.scope_at(head_lo) {
        Some(PlacementScope::Namespace(_, pbody)) => pbody.lo,
        Some(PlacementScope::LinkageOrExport) => {
            return Err((PlacementReason::InsideLinkageOrExport, HazardCause::Other));
        }
        Some(PlacementScope::SpansFiles) => {
            return Err((PlacementReason::OpeningSpansFiles, HazardCause::Other));
        }
        None => o_base,
    };
    let prev_sib = index
        .neighbours(parent, o_base, head_lo)
        .0
        .filter(|m| m.decl != decl && m.span.hi <= head_lo);
    Ok(prev_sib.map_or(parent_body_lo, |m| m.span.hi).max(o_base))
}

/// R4 (H1–H4) for every enclosing namespace opening `O` of `at` (stopping after
/// `stop_at_outer` when `placement_admissible_in` targets a namespace opening).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn check_enclosing_openings_r4(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opening: DeclId,
    stop_at_outer: Option<DeclId>,
    exempt_locs: &[Loc],
    options: &PlacementOptions,
    mut sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    let mut evidence = Step7Evidence::default();
    let mut cur = opening;
    while cur != ast.tu {
        let Some(def) = ast.decl_extents.namespace_def(ast, cur) else {
            break;
        };
        if def.component_index > 0 {
            cur = def.first_decl;
            continue;
        }
        let Some(ext) = ast.decl_extents.get(cur) else {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(PlacementHazard::gap_or_boundary(
                    PlacementReason::UnknownText,
                    None,
                ));
                if stop_at_outer == Some(cur) {
                    break;
                }
                cur = def.parent;
                continue;
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        let head_lo = opening_edge(sm, ext.full.lo, false);
        let lbrace_lo = opening_edge(sm, def.lbrace, false);
        let lbrace_hi = opening_edge(sm, def.lbrace, true);
        let Some((o_base, _)) = sm.entry_bounds(head_lo) else {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(PlacementHazard::gap_or_boundary(
                    PlacementReason::UnknownText,
                    site_of_loc(sm, head_lo),
                ));
                if stop_at_outer == Some(cur) {
                    break;
                }
                cur = def.parent;
                continue;
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if sm.same_entry_distance(head_lo, lbrace_lo).is_none() {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(PlacementHazard::gap_or_boundary(
                    PlacementReason::OpeningSpansFiles,
                    site_of_loc(sm, head_lo),
                ));
                if stop_at_outer == Some(cur) {
                    break;
                }
                cur = def.parent;
                continue;
            }
            return Err((PlacementReason::OpeningSpansFiles, HazardCause::Other));
        }
        let Some(inst) = cs.instances.get(&o_base) else {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::UnknownText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, o_base),
                ));
                if stop_at_outer == Some(cur) {
                    break;
                }
                cur = def.parent;
                continue;
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if inst.row_mismatch {
            if let Some(sink) = sink.as_deref_mut() {
                sink.push_blocking(simple_hazard(
                    PlacementReason::UnknownText,
                    PlacementHazardRule::Step7Precheck,
                    site_of_loc(sm, o_base),
                ));
                if stop_at_outer == Some(cur) {
                    break;
                }
                cur = def.parent;
                continue;
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }

        // H1: no directive between `O`'s first token and its `{`.
        let d_start = inst.dirs.partition_point(|d| d.hash < head_lo);
        if let Some(sink) = sink.as_deref_mut() {
            for d in &inst.dirs[d_start..] {
                if d.hash >= lbrace_lo {
                    break;
                }
                let raising_site = site_of_directive_line(sm, d.hash);
                let (chain_opener, arms) = if let Some((chain, _)) = d.witness {
                    (
                        site_of_cond(sm, pp, chain),
                        cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                    )
                } else {
                    (raising_site.clone(), Vec::new())
                };
                sink.push_blocking(PlacementHazard {
                    reason: reason_for(d.witness),
                    rule: PlacementHazardRule::R4H1OpeningDirective,
                    chain_opener,
                    raising_site,
                    arms,
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: AssumedObservedArms::None,
                    waived_by: PlacementAssumptions::NONE,
                });
            }
        } else if let Some(d) = inst.dirs.get(d_start)
            && d.hash < lbrace_lo
        {
            return Err((reason_for(d.witness), HazardCause::Other));
        }

        // Compute `G = [g_lo, g_hi)` for opening `O`.
        let g_lo = match opening_gap_lo(index, cur, def.parent, o_base, head_lo) {
            Ok(g_lo) => g_lo,
            Err((r, cause)) => {
                if let Some(sink) = sink.as_deref_mut() {
                    sink.push_blocking(PlacementHazard::gap_or_boundary(
                        r,
                        site_of_loc(sm, head_lo),
                    ));
                    if stop_at_outer == Some(cur) {
                        break;
                    }
                    cur = def.parent;
                    continue;
                }
                return Err((r, cause));
            }
        };
        // When `{` itself came from a macro invocation (e.g. `BEGIN_V`),
        // extend `g_hi` past the invocation so H3 inspects that mention too.
        let g_hi = if def.lbrace.is_macro() { lbrace_hi } else { lbrace_lo };
        evidence.merge(&check_gap_r4(
            ast,
            sm,
            pp,
            index,
            cs,
            o_base,
            g_lo,
            g_hi,
            exempt_locs,
            options,
            None,
            sink.as_deref_mut(),
        )?);

        if stop_at_outer == Some(cur) {
            break;
        }
        cur = def.parent;
    }
    Ok(evidence)
}

/// Outermost-to-innermost enclosing conditional arms at `loc` within instance
/// `base`, excluding `base`'s own strict A4 `sound_guard_opener`.
fn non_guard_conds(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    base: Loc,
    loc: Loc,
) -> Vec<CondIx> {
    let guard = cs.instances.get(&base).and_then(|ins| ins.sound_guard_opener);
    let mut stack: Vec<CondIx> = condition_stack(sm, pp, base, loc)
        .filter(|&c| {
            let opener = pp.cond(c).opener().unwrap_or(c);
            guard != Some(opener)
        })
        .collect();
    stack.reverse();
    stack
}

/// Returns true iff a guard-skipped or `#pragma once`-skipped re-entry of
/// `target_file` at `(parent_base, hash)` is guaranteed to be skipped in every
/// admissible configuration `C'` (contributing zero tokens) because an earlier
/// live entry `e_base` of `target_file` establishes a strict A4 include guard
/// or unconditional `#pragma once` shield `σ` that dominates `(parent_base, hash)`.
fn is_guard_reentry_guaranteed_skipped(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    parent_base: Loc,
    hash: Loc,
    target_file: FileId,
) -> bool {
    let Some(candidates) = cs.file_live_shielded_instances.get(&target_file) else {
        return false;
    };
    let s_path = tu_path(sm, index, parent_base, hash);
    if s_path.is_empty() {
        return false;
    }
    for &(e_base, sigma_loc) in candidates {
        let e_path = tu_path(sm, index, e_base, sigma_loc);
        if e_path.is_empty() || e_path[0].0 != s_path[0].0 {
            continue;
        }
        let mut lca_idx = 0usize;
        let max_common = e_path.len().min(s_path.len());
        while lca_idx + 1 < max_common && e_path[lca_idx + 1].0 == s_path[lca_idx + 1].0 {
            lca_idx += 1;
        }
        let lca_base = e_path[lca_idx].0;
        let e_loc = e_path[lca_idx].1;
        let s_loc = s_path[lca_idx].1;
        if e_loc >= s_loc {
            continue;
        }
        let e_conds = non_guard_conds(sm, pp, cs, lca_base, e_loc);
        let s_conds = non_guard_conds(sm, pp, cs, lca_base, s_loc);
        if !s_conds.starts_with(&e_conds) {
            continue;
        }
        let mut chain_ok = true;
        for j in (lca_idx + 1)..e_path.len() {
            let step_base = e_path[j].0;
            if !cs.known_entered_bases.contains(&step_base) || cs.prefix_bases.contains(&step_base)
            {
                chain_ok = false;
                break;
            }
            if j > lca_idx + 1 {
                let p_base = e_path[j - 1].0;
                let p_loc = e_path[j - 1].1;
                if !non_guard_conds(sm, pp, cs, p_base, p_loc).is_empty() {
                    chain_ok = false;
                    break;
                }
            }
        }
        if chain_ok {
            return true;
        }
    }
    false
}

/// Checks R4 rules H2, H3, and H4 on gap `[g_lo, g_hi)` within instance `base`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn check_gap_r4(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    base: Loc,
    g_lo: Loc,
    g_hi: Loc,
    exempt_locs: &[Loc],
    options: &PlacementOptions,
    conditional_member: Option<&(Loc, Step7Evidence)>,
    mut sink: Option<&mut HazardSink<'_>>,
) -> Result<Step7Evidence, (PlacementReason, HazardCause)> {
    if cs.tu_system_instances.contains(&base) {
        return Ok(Step7Evidence::default());
    }
    let Some(inst) = cs.instances.get(&base) else {
        if let Some(sink) = sink.as_deref_mut() {
            sink.push_blocking(simple_hazard(
                PlacementReason::UnknownText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sm, base),
            ));
            return Ok(Step7Evidence::default());
        }
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    };
    if inst.row_mismatch {
        if let Some(sink) = sink.as_deref_mut() {
            sink.push_blocking(simple_hazard(
                PlacementReason::UnknownText,
                PlacementHazardRule::Step7Precheck,
                site_of_loc(sm, base),
            ));
            return Ok(Step7Evidence::default());
        }
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    }
    if g_hi < g_lo {
        return Ok(Step7Evidence::default());
    }

    let mut evidence = Step7Evidence::default();

    cs.a7.record(
        base,
        g_lo..g_hi,
        options,
        &mut evidence,
        sink.as_deref_mut(),
        cs.skipped_sources.as_deref(),
    )?;
    // H3 also covers a mention that supplies the last token of the previous
    // sibling (`m.hi == g_lo`), even when `g_lo == g_hi`.
    let m_start = inst.mentions.partition_point(|m| m.hi < g_lo);
    for m in &inst.mentions[m_start..] {
        if m.lo >= g_hi {
            break;
        }
        if m.matched_paired_closer {
            evidence.insert_assumptions(PlacementAssumptions::R1_PAIRED_CHAINS);
            continue;
        }
        if let Some(deps) = &m.matched_paired_closer_a5 {
            if a5_policy_admits(options, deps) {
                evidence.insert_assumptions(PlacementAssumptions::R1_PAIRED_CHAINS);
                evidence.record_a5(deps, options);
                if let Some(sink) = sink.as_deref_mut() {
                    let raising_site = site_of_span(sm, m.lo, m.hi);
                    let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                        (
                            site_of_cond(sm, pp, chain),
                            cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        )
                    } else {
                        (raising_site.clone(), Vec::new())
                    };
                    let a6_receipt = match deps.as_ref() {
                        A5Deps::Known(_, Some(arms)) => arms.to_public(),
                        _ => AssumedObservedArms::None,
                    };
                    let mut waived_by = PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                        .union(PlacementAssumptions::R1_PAIRED_CHAINS);
                    if options.a6_observed_configurations
                        && matches!(deps.as_ref(), A5Deps::Known(_, Some(_)))
                    {
                        waived_by.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
                    }
                    sink.push_hazard(PlacementHazard {
                        reason: reason_for(m.witness),
                        rule: PlacementHazardRule::R4H3GapMacro,
                        chain_opener,
                        raising_site,
                        arms,
                        a5_macros: deps.to_public(),
                        include_operand: None,
                        a5_unknown_reason: deps.unknown_reason(),
                        a5_unknown_macro: deps.unknown_macro().map(str::to_owned),
                        a5_unknown_provenance: provenance::placement(deps, sm, pp, cs, options),
                        a6_receipt,
                        waived_by,
                    });
                }
                continue;
            }
            if exempt_locs.contains(&m.lo) {
                continue;
            }
            if !inst.is_inside_closed_chain_in(m.lo, g_lo, g_hi) {
                if let Some(sink) = sink.as_deref_mut() {
                    let raising_site = site_of_span(sm, m.lo, m.hi);
                    let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                        (
                            site_of_cond(sm, pp, chain),
                            cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        )
                    } else {
                        (raising_site.clone(), Vec::new())
                    };
                    sink.push_blocking(PlacementHazard {
                        reason: reason_for(m.witness),
                        rule: PlacementHazardRule::R4H3GapMacro,
                        chain_opener,
                        raising_site,
                        arms,
                        a5_macros: deps.to_public(),
                        include_operand: None,
                        a5_unknown_reason: deps.unknown_reason(),
                        a5_unknown_macro: deps.unknown_macro().map(str::to_owned),
                        a5_unknown_provenance: provenance::placement(deps, sm, pp, cs, options),
                        a6_receipt: AssumedObservedArms::None,
                        waived_by: PlacementAssumptions::NONE,
                    });
                } else {
                    return Err((reason_for(m.witness), HazardCause::Other));
                }
            }
            continue;
        }
        if m.guaranteed_boundary {
            continue;
        }
        if m.unstable && !inst.is_inside_closed_chain_in(m.lo, g_lo, g_hi) {
            if exempt_locs.contains(&m.lo) {
                continue;
            }
            if let Some((start, prefix_evidence)) = conditional_member
                && m.lo == *start
                && m.hi == g_lo
            {
                evidence.merge(prefix_evidence);
                evidence.insert_assumptions(PlacementAssumptions::R4_CONDITIONAL_LAST_MEMBER);
                if let Some(sink) = sink.as_deref_mut() {
                    let raising_site = site_of_span(sm, m.lo, m.hi);
                    let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                        (
                            site_of_cond(sm, pp, chain),
                            cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        )
                    } else {
                        (raising_site.clone(), Vec::new())
                    };
                    let a6_receipt =
                        m.a6_deps.as_deref().map_or(AssumedObservedArms::None, A6Deps::to_public);
                    sink.push_hazard(PlacementHazard {
                        reason: reason_for(m.witness),
                        rule: PlacementHazardRule::R4H3GapMacro,
                        chain_opener,
                        raising_site,
                        arms,
                        a5_macros: AssumedExternalMacros::None,
                        include_operand: None,
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt,
                        waived_by: PlacementAssumptions::R4_CONDITIONAL_LAST_MEMBER,
                    });
                }
                continue;
            }
            if options.a6_observed_configurations
                && let Some(deps) = &m.a6_deps
                && deps.is_admissible()
            {
                evidence.record_a6(deps);
                if let Some(sink) = sink.as_deref_mut() {
                    let raising_site = site_of_span(sm, m.lo, m.hi);
                    let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                        (
                            site_of_cond(sm, pp, chain),
                            cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        )
                    } else {
                        (raising_site.clone(), Vec::new())
                    };
                    let rule = if matches!(deps.as_ref(), A6Deps::Unknown) {
                        PlacementHazardRule::A6UnidentifiableArm
                    } else {
                        PlacementHazardRule::R4H3GapMacro
                    };
                    sink.push_hazard(PlacementHazard {
                        reason: reason_for(m.witness),
                        rule,
                        chain_opener,
                        raising_site,
                        arms,
                        a5_macros: AssumedExternalMacros::None,
                        include_operand: None,
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt: deps.to_public(),
                        waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    });
                }
                continue;
            }
            if m.lo >= g_lo
                && options.a6_observed_configurations
                && let Some((name, a5_deps)) = m.numeric_fallback_waiver.as_deref()
                && matches!(a5_deps, A5Deps::Known(names, _) if !names.is_empty())
                && a5_policy_admits(options, a5_deps)
                && let Some(a6_deps) = cs.numeric_fallback_proof(ast, sm, pp, name)
                && a6_deps.is_admissible()
            {
                evidence.record_a5(a5_deps, options);
                evidence.record_a6(a6_deps);
                if let Some(sink) = sink.as_deref_mut() {
                    let raising_site = site_of_span(sm, m.lo, m.hi);
                    let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                        (
                            site_of_cond(sm, pp, chain),
                            cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        )
                    } else {
                        (raising_site.clone(), Vec::new())
                    };
                    sink.push_hazard(PlacementHazard {
                        reason: reason_for(m.witness),
                        rule: PlacementHazardRule::R4H3GapMacro,
                        chain_opener,
                        raising_site,
                        arms,
                        a5_macros: a5_deps.to_public(),
                        include_operand: None,
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt: a6_deps.to_public(),
                        waived_by: PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                            .union(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS),
                    });
                }
                continue;
            }
            if let Some(sink) = sink.as_deref_mut() {
                let raising_site = site_of_span(sm, m.lo, m.hi);
                let (chain_opener, arms) = if let Some((chain, _)) = m.witness {
                    (
                        site_of_cond(sm, pp, chain),
                        cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                    )
                } else {
                    (raising_site.clone(), Vec::new())
                };
                let is_conflict = m.a6_deps.as_deref().is_some_and(A6Deps::has_conflict);
                let is_unknown = matches!(m.a6_deps.as_deref(), Some(A6Deps::Unknown));
                let rule = if is_conflict {
                    PlacementHazardRule::A6LiveConflict
                } else if is_unknown {
                    PlacementHazardRule::A6UnidentifiableArm
                } else {
                    PlacementHazardRule::R4H3GapMacro
                };
                let a6_receipt =
                    m.a6_deps.as_deref().map_or(AssumedObservedArms::None, A6Deps::to_public);
                sink.push_blocking(PlacementHazard {
                    reason: reason_for(m.witness),
                    rule,
                    chain_opener,
                    raising_site,
                    arms,
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt,
                    waived_by: PlacementAssumptions::NONE,
                });
            } else {
                return Err((reason_for(m.witness), HazardCause::Other));
            }
        }
    }

    if g_hi == g_lo {
        return Ok(evidence);
    }

    // H2: every conditional chain with a directive in `G` has ALL its
    // conditional directives before `g_hi` at a declaration boundary.
    let c_start = inst.cond_rows.partition_point(|r| r.hash < g_lo);
    let mut checked_chains: FxHashSet<CondIx> = FxHashSet::default();
    for r in &inst.cond_rows[c_start..] {
        if r.hash >= g_hi {
            break;
        }
        let chain = pp.cond(r.cond_ix).opener().unwrap_or(r.cond_ix);
        if !checked_chains.insert(chain) {
            continue;
        }
        let mut cur = Some(chain);
        while let Some(c) = cur {
            let crow = pp.cond(c);
            if crow.hash >= g_hi {
                break;
            }
            if !inst.cond_boundary.get(&c).copied().unwrap_or(false) {
                let deps_opt = inst.cond_boundary_a6.get(&c);
                let waived = options.a6_observed_configurations
                    && deps_opt.is_some_and(|d| !d.has_conflict());
                if waived {
                    if let Some(deps) = deps_opt {
                        evidence.record_a6(deps);
                    }
                    if let Some(sink) = sink.as_deref_mut() {
                        sink.push_hazard(PlacementHazard {
                            reason: PlacementReason::ConditionalArmChangesScope { chain, arm: c },
                            rule: PlacementHazardRule::R4H2Chain,
                            chain_opener: site_of_cond(sm, pp, chain),
                            raising_site: site_of_cond(sm, pp, c),
                            arms: cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                            a5_macros: AssumedExternalMacros::None,
                            include_operand: None,
                            a5_unknown_reason: None,
                            a5_unknown_macro: None,
                            a5_unknown_provenance: Vec::new(),
                            a6_receipt: deps_opt
                                .map_or(AssumedObservedArms::None, A6Deps::to_public),
                            waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                        });
                    }
                } else if let Some(sink) = sink.as_deref_mut() {
                    let is_conflict = deps_opt.is_some_and(A6Deps::has_conflict);
                    let rule = if is_conflict {
                        PlacementHazardRule::A6LiveConflict
                    } else {
                        PlacementHazardRule::R4H2Chain
                    };
                    sink.push_blocking(PlacementHazard {
                        reason: PlacementReason::ConditionalArmChangesScope { chain, arm: c },
                        rule,
                        chain_opener: site_of_cond(sm, pp, chain),
                        raising_site: site_of_cond(sm, pp, c),
                        arms: cs.cond_arm_map.chain_arm_diagnostics(sm, pp, chain),
                        a5_macros: AssumedExternalMacros::None,
                        include_operand: None,
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt: deps_opt.map_or(AssumedObservedArms::None, A6Deps::to_public),
                        waived_by: PlacementAssumptions::NONE,
                    });
                } else {
                    return Err((
                        PlacementReason::ConditionalArmChangesScope { chain, arm: c },
                        HazardCause::Other,
                    ));
                }
            }
            cur = crow.next();
        }
    }

    // H4: every entered user `#include` in `G` (outside a closed chain in `G`)
    // must end at a declaration boundary (`;`, `}`, `EndsAtBoundary`, or empty).
    let i_start = inst.entered_children.partition_point(|ch| ch.hash < g_lo);
    for ch in &inst.entered_children[i_start..] {
        if ch.hash >= g_hi {
            break;
        }
        if inst.is_inside_closed_chain_in(ch.hash, g_lo, g_hi) {
            continue;
        }
        let Some(child) = cs.instances.get(&ch.child_base) else {
            if let Some(sink) = sink.as_deref_mut() {
                let site = site_of_directive_line(sm, ch.hash);
                sink.push_blocking(PlacementHazard {
                    reason: PlacementReason::UnknownText,
                    rule: PlacementHazardRule::R4H4GapInclude,
                    chain_opener: site.clone(),
                    raising_site: site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: AssumedObservedArms::None,
                    waived_by: PlacementAssumptions::NONE,
                });
                continue;
            }
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if !child.ends_at_boundary {
            let waived = options.a6_observed_configurations
                && child.live_ends_at_boundary
                && !child.live_boundary_a6_deps.has_conflict();
            if waived {
                evidence.record_a6(&child.live_boundary_a6_deps);
                if let Some(sink) = sink.as_deref_mut() {
                    let site = site_of_directive_line(sm, ch.hash);
                    sink.push_hazard(PlacementHazard {
                        reason: PlacementReason::UnknownText,
                        rule: PlacementHazardRule::R4H4GapInclude,
                        chain_opener: site.clone(),
                        raising_site: site,
                        arms: Vec::new(),
                        a5_macros: AssumedExternalMacros::None,
                        include_operand: None,
                        a5_unknown_reason: None,
                        a5_unknown_macro: None,
                        a5_unknown_provenance: Vec::new(),
                        a6_receipt: child.live_boundary_a6_deps.to_public(),
                        waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    });
                }
            } else if let Some(sink) = sink.as_deref_mut() {
                let site = site_of_directive_line(sm, ch.hash);
                let rule = if child.live_boundary_a6_deps.has_conflict() {
                    PlacementHazardRule::A6LiveConflict
                } else {
                    PlacementHazardRule::R4H4GapInclude
                };
                sink.push_blocking(PlacementHazard {
                    reason: PlacementReason::UnknownText,
                    rule,
                    chain_opener: site.clone(),
                    raising_site: site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: child.live_boundary_a6_deps.to_public(),
                    waived_by: PlacementAssumptions::NONE,
                });
            } else {
                return Err((PlacementReason::UnknownText, HazardCause::Other));
            }
        }
    }

    // H4 (guard-/once-skipped includes): a skipped `#include` in `G` is
    // admissible if either every entered instance of that file ends at a
    // declaration boundary, OR a dominating prior unconditional live entry
    // already established a strict A4 include guard or unconditional `#pragma
    // once` shield so this re-entry contributes zero tokens in every `C'`.
    let s_start = inst.skipped_guard_children.partition_point(|&(h, _)| h < g_lo);
    for &(hash, opt_file) in &inst.skipped_guard_children[s_start..] {
        if hash >= g_hi {
            break;
        }
        if inst.is_inside_closed_chain_in(hash, g_lo, g_hi) {
            continue;
        }
        if let Some(f) = opt_file {
            cs.a7.record_file(
                sm,
                f,
                options,
                &mut evidence,
                sink.as_deref_mut(),
                cs.skipped_sources.as_deref(),
            )?;
        }
        let boundary_ok =
            opt_file.and_then(|f| cs.file_ends_at_boundary.get(&f).copied()).unwrap_or(false);
        let mut admitted_file: Option<FileId> = None;
        if boundary_ok {
            admitted_file = opt_file;
        } else if let Some(f) = opt_file
            && is_guard_reentry_guaranteed_skipped(sm, pp, index, cs, base, hash, f)
        {
            evidence.insert_assumptions(PlacementAssumptions::A4_GUARD_REENTRY);
            admitted_file = Some(f);
        } else if options.a6_observed_configurations
            && let Some(f) = opt_file
            && cs.file_live_ends_at_boundary.get(&f).copied().unwrap_or(false)
            && cs.file_live_boundary_a6_deps.get(&f).is_none_or(|d| !d.has_conflict())
        {
            let deps_opt = cs.file_live_boundary_a6_deps.get(&f);
            if let Some(deps) = deps_opt {
                evidence.record_a6(deps);
            }
            admitted_file = Some(f);
            if let Some(sink) = sink.as_deref_mut() {
                let site = site_of_directive_line(sm, hash);
                sink.push_hazard(PlacementHazard {
                    reason: PlacementReason::UnknownText,
                    rule: PlacementHazardRule::R4H4GapInclude,
                    chain_opener: site.clone(),
                    raising_site: site,
                    arms: Vec::new(),
                    a5_macros: AssumedExternalMacros::None,
                    include_operand: None,
                    a5_unknown_reason: None,
                    a5_unknown_macro: None,
                    a5_unknown_provenance: Vec::new(),
                    a6_receipt: deps_opt.map_or(AssumedObservedArms::None, A6Deps::to_public),
                    waived_by: PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                });
            }
        } else if let Some(sink) = sink.as_deref_mut() {
            let deps_opt = opt_file.and_then(|f| cs.file_live_boundary_a6_deps.get(&f));
            let is_conflict = deps_opt.is_some_and(A6Deps::has_conflict);
            let rule = if is_conflict {
                PlacementHazardRule::A6LiveConflict
            } else {
                PlacementHazardRule::R4H4GapInclude
            };
            let site = site_of_directive_line(sm, hash);
            sink.push_blocking(PlacementHazard {
                reason: PlacementReason::UnknownText,
                rule,
                chain_opener: site.clone(),
                raising_site: site,
                arms: Vec::new(),
                a5_macros: AssumedExternalMacros::None,
                include_operand: None,
                a5_unknown_reason: None,
                a5_unknown_macro: None,
                a5_unknown_provenance: Vec::new(),
                a6_receipt: deps_opt.map_or(AssumedObservedArms::None, A6Deps::to_public),
                waived_by: PlacementAssumptions::NONE,
            });
        } else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
        if let Some(f) = admitted_file {
            if let Some(&a) = cs.file_assumptions.get(&f) {
                evidence.insert_assumptions(a);
            }
            if let Some(ft_a6) = cs.file_observed_ft_a6.get(&f) {
                evidence.record_a6(ft_a6);
            }
        }
    }

    Ok(evidence)
}

fn opening_edge(sm: &SourceManager, at: Loc, end: bool) -> Loc {
    if at.is_macro() {
        let span = sm.expansion_span(at);
        if end { span.hi } else { span.lo }
    } else {
        at
    }
}

/// Returns true iff an entered inclusion is a system header entered at TU scope
/// (Assumption A2'). Requires `resolved_system` so a non-system file included
/// from a system header (or a user file with `#pragma GCC system_header`) is
/// never treated as platform text.
fn is_tu_system_header(
    sm: &SourceManager,
    index: &PlacementIndex,
    kind: IncKind,
    inc_hash: Loc,
    base: Loc,
    resolved_system: bool,
) -> bool {
    if !resolved_system || !sm.is_in_system_header(base) {
        return false;
    }
    if kind == IncKind::CommandLine {
        return true;
    }
    let mut site = sm.expansion_loc(inc_hash);
    loop {
        if index.lexical_opening_at(site).is_some() {
            return false;
        }
        let Some((parent_base, _)) = sm.entry_bounds(site) else {
            return true;
        };
        let Some(parent_inc) = index.sources.entries.get(&parent_base) else {
            return true;
        };
        site = sm.expansion_loc(parent_inc.lo);
    }
}

/// Returns true iff `base` is a `-include` / `-imacros` / PCH prefix file or
/// included from one.
fn is_in_prefix_chain(
    sm: &SourceManager,
    index: &PlacementIndex,
    prefix_set: &FxHashSet<Loc>,
    cmdline_bases: &FxHashSet<Loc>,
    kind: IncKind,
    mut base: Loc,
) -> bool {
    if kind == IncKind::CommandLine || prefix_set.contains(&base) || cmdline_bases.contains(&base) {
        return true;
    }
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        if prefix_set.contains(&parent_base) || cmdline_bases.contains(&parent_base) {
            return true;
        }
        base = parent_base;
    }
    false
}

/// Walks the entire includer chain above `base` and returns:
/// - the innermost enclosing non-guard conditional `(chain, arm)` if any,
/// - all enclosing non-guard conditional chain openers on the include stack, and
/// - the innermost enclosing candidate include-guard opener `CondIx` if any.
fn enclosing_cond_on_include_stack(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    mut base: Loc,
) -> (Option<CondWitness>, Vec<CondIx>, Option<CondIx>) {
    let mut non_guard = None;
    let mut non_guard_chains = Vec::new();
    let mut guard = None;
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        for c in condition_stack(sm, pp, parent_base, hash) {
            let opener = pp.cond(c).opener().unwrap_or(c);
            if pp.cond(opener).is_guard() {
                if guard.is_none() {
                    guard = Some(opener);
                }
            } else {
                if non_guard.is_none() {
                    non_guard = Some((opener, c));
                }
                if !non_guard_chains.contains(&opener) {
                    non_guard_chains.push(opener);
                }
            }
        }
        base = parent_base;
    }
    (non_guard, non_guard_chains, guard)
}

/// Pass 1a: lex a `<built-in>` virtual buffer. Predefines outside
/// `<command line>` count as platform text (A2'); `#define`/`#undef` inside
/// `# 1 "<command line>" 1` .. `# 1 "<built-in>" 2` count as `-D`/`-U` (A3').
fn lex_builtin_buffer(
    sm: &SourceManager,
    interner: &Interner,
    file: FileId,
    opts: LexOptions,
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let base = sm.loc(file, 0);
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut in_cmdline = false;

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            let name_tok = lexer.next();
            match name_tok.kind {
                TokKind::PpNumber => {
                    let fname_tok = lexer.next();
                    if matches!(fname_tok.kind, TokKind::StringLit(_))
                        && let Some(decoded) = decode_simple_string_literal(sm, fname_tok, opts)
                    {
                        if decoded == "<command line>" {
                            in_cmdline = true;
                        } else if decoded == "<built-in>" {
                            in_cmdline = false;
                        }
                    }
                    consume_to_eod(&mut lexer, fname_tok.kind);
                }
                TokKind::Identifier(id) => match interner.as_str(id) {
                    "define" => {
                        if in_cmdline {
                            let _ = parse_user_define_into_table(
                                sm,
                                interner,
                                &mut lexer,
                                opts,
                                table,
                                true,
                                false,
                                true,
                                None,
                                None,
                                None,
                                &MacroA6Provenance::Unmapped { is_live: true },
                            );
                        } else {
                            parse_platform_define_into_table(
                                sm,
                                interner,
                                &mut lexer,
                                opts,
                                table,
                                cond_reach::Platform::Builtin,
                            );
                        }
                    }
                    "undef" => {
                        let target = lexer.next();
                        if let TokKind::Identifier(sym) = target.kind {
                            table.reach.invalidate(sym);
                            if in_cmdline {
                                table.mark_cmdline_undef(sym);
                            } else {
                                table.mark_unstable(sym, None);
                                let entry = table.entries.entry(sym).or_default();
                                entry.disqualified_for_local_bracket = true;
                                entry.live_unstable_evidence = true;
                            }
                        }
                        consume_to_eod(&mut lexer, target.kind);
                    }
                    "pragma" => {
                        let _ = scan_pragma_directive(sm, interner, &mut lexer, opts, table, None);
                    }
                    _ => consume_to_eod(&mut lexer, name_tok.kind),
                },
                _ => consume_to_eod(&mut lexer, name_tok.kind),
            }
            lexer.set_in_directive(false);
        }
    }
}

/// Pass 1b (platform): collect all read replacements and mutations,
/// including skipped groups. Binding checks live instances separately.
fn lex_system_header_into_table(
    sm: &SourceManager,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            if let TokKind::Identifier(id) = dir_tok.kind {
                match interner.as_str(id) {
                    "define" => parse_platform_define_into_table(
                        sm,
                        interner,
                        &mut lexer,
                        opts,
                        table,
                        cond_reach::Platform::Header(tok.span.lo),
                    ),
                    "undef" => {
                        let target = lexer.next();
                        if let TokKind::Identifier(sym) = target.kind {
                            table.reach.platform_undef(sym, tok.span.lo);
                        }
                        consume_to_eod(&mut lexer, target.kind);
                    }
                    "pragma" => {
                        let pragma = lexer.next();
                        if matches!(pragma.kind, TokKind::Identifier(sym)
                            if matches!(interner.as_str(sym), "push_macro" | "pop_macro"))
                        {
                            let mut args = Vec::new();
                            loop {
                                let arg = lexer.next();
                                if matches!(arg.kind, TokKind::Eod | TokKind::Eof) {
                                    break;
                                }
                                args.push(arg);
                                if arg.kind == TokKind::Punct(Punct::RParen) {
                                    consume_to_eod(&mut lexer, arg.kind);
                                    break;
                                }
                            }
                            if let Some(name) = parse_pragma_macro_tokens(sm, &args, opts) {
                                table.reach.invalidate(interner.intern(&name));
                            }
                        } else {
                            consume_to_eod(&mut lexer, pragma.kind);
                        }
                    }
                    "error" | "warning" => {
                        consume_to_eod(&mut lexer, dir_tok.kind);
                        let _ = lexer.take_diagnostics();
                    }
                    _ => consume_to_eod(&mut lexer, dir_tok.kind),
                }
            } else {
                consume_to_eod(&mut lexer, dir_tok.kind);
            }
            lexer.set_in_directive(false);
        } else {
            check_platform_pragma_literal(sm, interner, tok, opts, table);
        }
    }
}

/// Active Pass-1 conditional frame in user instances.
struct Pass1CondFrame {
    chain: CondIx,
    cur_arm: CondIx,
    is_guard: bool,
}

fn current_non_guard_witness(
    stack: &[Pass1CondFrame],
    outer: Option<CondWitness>,
) -> Option<CondWitness> {
    stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm)).or(outer)
}

fn current_candidate_guard(
    stack: &[Pass1CondFrame],
    outer_guard: Option<CondIx>,
) -> Option<CondIx> {
    stack.iter().rev().find(|f| f.is_guard).map(|f| f.chain).or(outer_guard)
}

/// Pass 1b (user): lex a user file instance, cross-check every conditional
/// directive against `expected_conds`, populate E and `NameTable`, and collect
/// `ScanEvent`s.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn lex_user_instance(
    sm: &SourceManager,
    pp: &PpRecord,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_non_guard_chains: &[CondIx],
    enclosing_guard: Option<CondIx>,
    expected_conds: &[CondIx],
    table: &mut NameTable,
    deferred: &mut Pass1Deferred,
) -> RawInstance {
    let Some(len) = sm.file_len(file) else {
        return RawInstance {
            base,
            in_prefix,
            row_mismatch: true,
            top_guard_candidate: None,
            direct_guard_define_hash: None,
            enclosing_non_guard_chains: Vec::new(),
            unconditional_pragma_once_hash: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            cond_norms: Vec::new(),
            events: Vec::new(),
        };
    };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut events = Vec::new();
    let mut cond_norms = Vec::new();
    let mut cond_cursor = 0usize;
    let mut row_mismatch = false;
    let mut cond_stack: Vec<Pass1CondFrame> = Vec::new();
    let mut top_guard_candidate: Option<(CondIx, Symbol)> = None;
    let mut direct_guard_define_hash: Option<Loc> = None;
    let mut unconditional_pragma_once_hash: Option<Loc> = None;
    let mut dead_guard_state = WholeFileDeadGuard::Start;
    let mut macro_ops: Vec<RawMacroOp> = Vec::new();

    loop {
        let tok = lexer.next();
        let before_errs = events.len();
        drain_lex_errors(&mut lexer, &mut events);
        if events.len() != before_errs && cond_stack.is_empty() {
            dead_guard_state = WholeFileDeadGuard::Invalid;
        }
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            let hash = tok.span.lo;
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            match dir_tok.kind {
                TokKind::Eod | TokKind::Eof => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::PpNumber => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::Identifier(id) => {
                    let kw = interner.as_str(id);
                    if let Some(ck) = parse_cond_kind(kw) {
                        let cond_scan = scan_cond_directive(sm, &mut lexer, interner, opts, ck);
                        for &sym in &cond_scan.all_idents {
                            deferred.cond_mentioned.insert(sym);
                        }
                        if let Some(&cix) = expected_conds.get(cond_cursor)
                            && pp.cond(cix).hash == hash
                            && pp.cond(cix).kind() == ck
                        {
                            cond_cursor += 1;
                            if cond_stack.is_empty() {
                                if dead_guard_state == WholeFileDeadGuard::Start
                                    && let Some(gsym) = cond_scan.not_defined_guard
                                    && pp.cond(cix).outcome() == CondOutcome::NotTaken
                                {
                                    dead_guard_state = WholeFileDeadGuard::Open(gsym);
                                } else {
                                    dead_guard_state = WholeFileDeadGuard::Invalid;
                                }
                            } else if cond_stack.len() == 1 {
                                if ck == CondKind::Endif {
                                    if let WholeFileDeadGuard::Open(gsym) = dead_guard_state {
                                        dead_guard_state = WholeFileDeadGuard::Closed(gsym);
                                    } else {
                                        dead_guard_state = WholeFileDeadGuard::Invalid;
                                    }
                                } else if matches!(
                                    ck,
                                    CondKind::Else
                                        | CondKind::Elif
                                        | CondKind::Elifdef
                                        | CondKind::Elifndef
                                ) {
                                    dead_guard_state = WholeFileDeadGuard::Invalid;
                                }
                            }
                            let opener = pp.cond(cix).opener().unwrap_or(cix);
                            if matches!(ck, CondKind::If | CondKind::Elif) {
                                table.reach.site(hash, Some((opener, cix)), cond_scan.expression);
                            }
                            let is_guard_cand = pp.cond(opener).is_guard();
                            if is_guard_cand && cix == opener && cond_scan.tested.len() == 1 {
                                deferred.guard_candidates.push((opener, cond_scan.tested[0]));
                                if cond_stack.is_empty() && top_guard_candidate.is_none() {
                                    top_guard_candidate = Some((opener, cond_scan.tested[0]));
                                }
                                for sym in cond_scan.bare_if {
                                    deferred.guard_if_idents.push((opener, sym, (opener, cix)));
                                }
                            } else {
                                for sym in cond_scan.tested {
                                    table.mark_tested(sym, (opener, cix));
                                }
                                for sym in cond_scan.bare_if {
                                    deferred.bare_if_idents.push((sym, (opener, cix)));
                                }
                                if !cond_scan.direct_ft_idents.is_empty() {
                                    for sym in cond_scan.direct_ft_idents {
                                        table.feature_test_exempted.insert(sym);
                                    }
                                    if compiler_call::specifier_test(
                                        interner,
                                        cond_scan.norm.as_ref(),
                                    ) {
                                        table.specifier_chains.insert(opener);
                                    }
                                    deferred.direct_ft_sites.push((base, hash));
                                }
                                for (wrapper, arity, arg_idents) in cond_scan.wrapper_calls {
                                    deferred.wrapper_calls.push(CondWrapperCall {
                                        wrapper,
                                        arity,
                                        arg_idents,
                                        live_site: Some((base, hash)),
                                        skipped_key: None,
                                    });
                                }
                            }
                            update_pass1_cond_stack(pp, cix, ck, &mut cond_stack);
                            cond_norms.push(cond_scan.norm);
                            events.push(ScanEvent::Cond {
                                hash,
                                cond_ix: cix,
                                clean: cond_scan.clean,
                            });
                        } else {
                            row_mismatch = true;
                        }
                    } else {
                        if cond_stack.is_empty() {
                            dead_guard_state = WholeFileDeadGuard::Invalid;
                        }
                        match kw {
                            "define" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let cand_guard = if ng.is_none() {
                                    current_candidate_guard(&cond_stack, enclosing_guard)
                                } else {
                                    None
                                };
                                let outer_non_live = cond_stack
                                    .iter()
                                    .find(|f| pp.cond(f.cur_arm).outcome() != CondOutcome::Taken)
                                    .map(|f| (f.chain, f.cur_arm));
                                let live_chains: Vec<CondIx> = if outer_non_live.is_none() {
                                    let mut chains = enclosing_non_guard_chains.to_vec();
                                    for f in &cond_stack {
                                        if !f.is_guard && !chains.contains(&f.chain) {
                                            chains.push(f.chain);
                                        }
                                    }
                                    chains
                                } else {
                                    Vec::new()
                                };
                                let a6_prov = match outer_non_live {
                                    Some((chain, arm)) => MacroA6Provenance::NonLiveArm(chain, arm),
                                    None => MacroA6Provenance::Live { live_chains: &live_chains },
                                };
                                let cond_arm_path: Vec<(CondIx, CondIx)> =
                                    cond_stack.iter().map(|f| (f.chain, f.cur_arm)).collect();
                                let defined_name = parse_user_define_into_table(
                                    sm,
                                    interner,
                                    &mut lexer,
                                    opts,
                                    table,
                                    false,
                                    in_prefix,
                                    in_prefix || ng.is_some(),
                                    ng,
                                    Some((base, hash, cond_arm_path)),
                                    sm.offset_of(hash),
                                    &a6_prov,
                                );
                                if let Some(sym) = defined_name {
                                    table.reduced_directive(sm, hash, sym, true, outer_non_live);
                                    let (guard_only_cond, in_other_cond) =
                                        classify_macro_op_cond(&cond_stack, top_guard_candidate);
                                    table.macro_sites.entered(
                                        sym,
                                        hash,
                                        true,
                                        outer_non_live.is_some(),
                                    );
                                    macro_ops.push(RawMacroOp {
                                        hash,
                                        sym,
                                        is_define: true,
                                        guard_only_cond,
                                        in_other_cond,
                                    });
                                    if cond_stack.len() == 1
                                        && cond_stack[0].cur_arm == cond_stack[0].chain
                                        && top_guard_candidate == Some((cond_stack[0].chain, sym))
                                    {
                                        direct_guard_define_hash.get_or_insert(hash);
                                    }
                                    if let Some(g) = cand_guard {
                                        deferred.defs_in_candidate_guard.push((sym, g));
                                    }
                                    events.push(ScanEvent::MacroOp { hash, sym, is_define: true });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "undef" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let outer_non_live = cond_stack
                                    .iter()
                                    .find(|f| pp.cond(f.cur_arm).outcome() != CondOutcome::Taken)
                                    .map(|f| (f.chain, f.cur_arm));
                                let live_chains: Vec<CondIx> = if outer_non_live.is_none() {
                                    let mut chains = enclosing_non_guard_chains.to_vec();
                                    for f in &cond_stack {
                                        if !f.is_guard && !chains.contains(&f.chain) {
                                            chains.push(f.chain);
                                        }
                                    }
                                    chains
                                } else {
                                    Vec::new()
                                };
                                let a6_prov = match outer_non_live {
                                    Some((chain, arm)) => MacroA6Provenance::NonLiveArm(chain, arm),
                                    None => MacroA6Provenance::Live { live_chains: &live_chains },
                                };
                                let target = lexer.next();
                                let mut undef_sym = None;
                                if let TokKind::Identifier(sym) = target.kind {
                                    table.mark_user_undef(sym, ng, &a6_prov);
                                    table.reduced_directive(sm, hash, sym, false, outer_non_live);
                                    let (guard_only_cond, in_other_cond) =
                                        classify_macro_op_cond(&cond_stack, top_guard_candidate);
                                    table.macro_sites.entered(
                                        sym,
                                        hash,
                                        false,
                                        outer_non_live.is_some(),
                                    );
                                    macro_ops.push(RawMacroOp {
                                        hash,
                                        sym,
                                        is_define: false,
                                        guard_only_cond,
                                        in_other_cond,
                                    });
                                    undef_sym = Some(sym);
                                }
                                consume_to_eod(&mut lexer, target.kind);
                                if let Some(sym) = undef_sym {
                                    events.push(ScanEvent::MacroOp { hash, sym, is_define: false });
                                } else {
                                    events.push(ScanEvent::InertDir { hash });
                                }
                            }
                            "include" | "include_next" | "import" | "embed" => {
                                let ik = match kw {
                                    "include" => IncDirKind::Include,
                                    "include_next" => IncDirKind::IncludeNext,
                                    "import" => IncDirKind::Import,
                                    _ => IncDirKind::Embed,
                                };
                                let (is_header_name, operand_idents, parsed_hdr) =
                                    scan_include_operand(sm, &mut lexer, opts);
                                let outer_non_live = cond_stack
                                    .iter()
                                    .find(|f| pp.cond(f.cur_arm).outcome() != CondOutcome::Taken)
                                    .map(|f| (f.chain, f.cur_arm));
                                let is_skipped = outer_non_live.is_some();
                                if is_skipped && ik != IncDirKind::Embed {
                                    deferred.skipped_inc_sites.push((base, hash, outer_non_live));
                                    if ik == IncDirKind::Include {
                                        let ng = current_non_guard_witness(
                                            &cond_stack,
                                            enclosing_non_guard,
                                        );
                                        deferred.skipped_inc_to_discover.push(PendingSkippedInc {
                                            includer_file: file,
                                            hash,
                                            parsed_hdr,
                                            ng,
                                            outer_non_live,
                                        });
                                    }
                                }
                                events.push(ScanEvent::Include {
                                    hash,
                                    kind: ik,
                                    is_header_name,
                                    operand_idents,
                                });
                            }
                            "pragma" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let (inert, is_once) = scan_pragma_directive(
                                    sm, interner, &mut lexer, opts, table, ng,
                                );
                                if is_once && cond_stack.is_empty() {
                                    unconditional_pragma_once_hash.get_or_insert(hash);
                                }
                                if inert {
                                    events.push(ScanEvent::InertDir { hash });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "error" | "warning" => {
                                if kw == "error" {
                                    table.reach.error(hash);
                                }
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                // Discard lex diagnostics produced by free-form
                                // `#error`/`#warning` prose (e.g. apostrophes).
                                let _ = lexer.take_diagnostics();
                                events.push(ScanEvent::InertDir { hash });
                            }
                            "line" => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::InertDir { hash });
                            }
                            _ => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::NonInertDir { hash });
                            }
                        }
                    }
                }
                _ => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::NonInertDir { hash });
                }
            }
            lexer.set_in_directive(false);
            let before_errs = events.len();
            drain_lex_errors(&mut lexer, &mut events);
            if events.len() != before_errs && cond_stack.is_empty() {
                dead_guard_state = WholeFileDeadGuard::Invalid;
            }
            continue;
        }

        if cond_stack.is_empty() {
            dead_guard_state = WholeFileDeadGuard::Invalid;
        }

        // Running-text token.
        match tok.kind {
            TokKind::Identifier(sym) => {
                table.used_in_body_or_running.insert(sym);
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                    table.mark_all_unstable(ng);
                }
                let span = Span::new(after_leading_splices(sm, tok.span.lo, opts), tok.span.hi);
                events.push(ScanEvent::Ident { span, sym });
            }
            TokKind::Punct(punct) => {
                events.push(ScanEvent::Punct { punct, lo: tok.span.lo, hi: tok.span.hi });
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                inspect_string_for_pragma_macro(sm, interner, tok, opts, table, ng, None);
                let pragma_inert = decode_simple_string_literal(sm, tok, opts).is_some_and(|d| {
                    is_known_diagnostic_u_pragma_decoded(&d)
                        || parse_pragma_string_macro_name(&d).is_some()
                });
                let linkage = matches!(sm.span_text(tok.span), Some("\"C\"" | "\"C++\""));
                events.push(ScanEvent::StringTok { pragma_inert, linkage });
            }
            TokKind::PpNumber => {
                events.push(ScanEvent::PpNumber(tok.span));
            }
            TokKind::CharLit(_) => {
                events.push(ScanEvent::CharLit);
            }
            TokKind::Unknown => {
                events.push(ScanEvent::LexError { at: tok.span.lo });
            }
            _ => {
                events.push(ScanEvent::OtherTok);
            }
        }
    }

    if cond_cursor != expected_conds.len() {
        row_mismatch = true;
    }

    let dead_ifndef_guard = if !row_mismatch && let WholeFileDeadGuard::Closed(g) = dead_guard_state
    {
        Some(g)
    } else {
        None
    };

    RawInstance {
        base,
        in_prefix,
        row_mismatch,
        top_guard_candidate,
        direct_guard_define_hash,
        enclosing_non_guard_chains: enclosing_non_guard_chains.to_vec(),
        unconditional_pragma_once_hash,
        dead_ifndef_guard,
        macro_ops,
        cond_norms,
        events,
    }
}

fn classify_macro_op_cond(
    cond_stack: &[Pass1CondFrame],
    top_guard_candidate: Option<(CondIx, Symbol)>,
) -> (Option<CondIx>, bool) {
    if cond_stack.is_empty() {
        (None, false)
    } else if cond_stack.len() == 1
        && cond_stack[0].cur_arm == cond_stack[0].chain
        && top_guard_candidate.is_some_and(|(opener, _)| opener == cond_stack[0].chain)
    {
        (Some(cond_stack[0].chain), false)
    } else {
        (None, true)
    }
}

/// Attaches a conditional witness to any macro targeted by a `push_macro` /
/// `pop_macro` string literal inside a macro body (e.g. `#define DO_POP
/// _Pragma("pop_macro(\"BEGIN_V\")")`) when that macro is mentioned inside a
/// non-guard conditional arm.
fn attach_pragma_macro_witnesses(
    pp: &PpRecord,
    confirmed_guards: &FxHashSet<CondIx>,
    raws: &[RawInstance],
    table: &mut NameTable,
) {
    let has_any = table.entries.values().any(|e| !e.pragma_targets.is_empty());
    if !has_any {
        return;
    }
    for raw in raws {
        let mut stack: Vec<Pass1CondFrame> = Vec::new();
        for ev in &raw.events {
            match *ev {
                ScanEvent::Cond { cond_ix, .. } => {
                    let ck = pp.cond(cond_ix).kind();
                    match ck {
                        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                            stack.push(Pass1CondFrame {
                                chain: cond_ix,
                                cur_arm: cond_ix,
                                is_guard: confirmed_guards.contains(&cond_ix),
                            });
                        }
                        CondKind::Elif
                        | CondKind::Elifdef
                        | CondKind::Elifndef
                        | CondKind::Else => {
                            if let Some(top) = stack.last_mut() {
                                top.cur_arm = cond_ix;
                            }
                        }
                        CondKind::Endif => {
                            let _ = stack.pop();
                        }
                    }
                }
                ScanEvent::Ident { sym, .. } => {
                    if let Some(f) = stack.iter().rev().find(|f| !f.is_guard)
                        && let Some(targets) = table
                            .entries
                            .get(&sym)
                            .filter(|e| !e.pragma_targets.is_empty())
                            .map(|e| e.pragma_targets.clone())
                    {
                        for t in targets {
                            table.mark_unstable(t, Some((f.chain, f.cur_arm)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Detects macros whose sole local instability is one or more disjoint closed
/// `#define` / `#undef` brackets in live user file instances (spec/ast.md
/// §4.3.1, WP-5314):
/// - every `#define` of `n` in the TU is a live `#define` in a non-prefix live
///   user instance paired with a live `#undef` in the same instance at the
///   exact same conditional nesting, with no intervening `#include`,
///   conditional directive, non-inert directive, non-inert `_Pragma`, or lex
///   error;
/// - no other `#define`, `#undef`, platform definition, prefix-file definition,
///   definedness/conditional-expression mention, `#include`-operand mention,
///   `#define`-body reference, or `push_macro`/`pop_macro` for `n` anywhere in
///   the TU (live or skipped);
/// - when `n` is named on the command line (`-D`/`-U`), requires a single
///   canonically identical bracket (`!has_differing_defs`) and zero running-text
///   occurrences of `n` outside `[define, undef)` anywhere in the TU;
/// - when `n` is NOT named on the command line (`!cmdline`), ordinary
///   running-text identifiers spelling `n` outside every bracket range are
///   provably undefined in every configuration `C'` (assuming no unread skipped
///   `#include`) and do not poison or invalidate the brackets.
#[allow(clippy::too_many_lines)]
fn detect_local_undef_brackets(
    pp: &PpRecord,
    interner: &Interner,
    pragma_op_sym: Symbol,
    raw_instances: &[RawInstance],
    skipped_cache: &SkippedHeaderCache,
    cond_mentioned: &FxHashSet<Symbol>,
    table: &mut NameTable,
) {
    const MAX_LOCAL_BRACKET_NESTING: usize = 8;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BracketState {
        Unseen,
        Open(usize, Loc),
        Closed,
        Invalid,
    }

    struct CandidateBracket {
        state: BracketState,
        ranges: Vec<(Loc, Loc, Loc)>,
        has_outside_ident: bool,
    }

    fn nesting_depth(
        sym: Symbol,
        valid: &FxHashMap<Symbol, CandidateBracket>,
        body_referrers: &FxHashMap<Symbol, Vec<Symbol>>,
        visiting: &mut FxHashSet<Symbol>,
    ) -> Option<usize> {
        if !visiting.insert(sym) {
            return None;
        }
        let mut best = 0usize;
        if let Some(refs) = body_referrers.get(&sym) {
            for &m in refs {
                if !valid.contains_key(&m) {
                    visiting.remove(&sym);
                    return None;
                }
                let d = nesting_depth(m, valid, body_referrers, visiting)?;
                best = best.max(d + 1);
                if best > MAX_LOCAL_BRACKET_NESTING {
                    visiting.remove(&sym);
                    return None;
                }
            }
        }
        visiting.remove(&sym);
        Some(best)
    }

    if table.all_unstable {
        return;
    }

    let mut candidates: FxHashSet<Symbol> = table
        .entries
        .iter()
        .filter_map(|(&sym, e)| {
            let name = interner.as_str(sym);
            let cmdline_differing = e.cmdline && e.has_differing_defs;
            (e.user_def
                && e.has_undef
                && !e.platform_def
                && !e.defined_in_prefix
                && !e.tested
                && !cmdline_differing
                && !e.disqualified_for_local_bracket
                && !table.pragma_pushed_or_popped.contains(&sym)
                && e.pragma_targets.is_empty()
                && !cond_mentioned.contains(&sym)
                && name != "defined"
                && !is_fixed_builtin_macro(name))
            .then_some(sym)
        })
        .collect();
    if candidates.is_empty() {
        return;
    }

    // Allow a local-bracket candidate `H` to be referenced in another macro
    // `M`'s `#define` body ONLY when `M` is itself a local-bracket candidate
    // (not `H` itself) whose every bracket interval is strictly nested inside
    // one of `H`'s own brackets (WP-5334). Any non-candidate or self-referrer
    // disqualifies `H` immediately (preserving WP-5314's fail-closed invariant).
    let mut body_referrers: FxHashMap<Symbol, Vec<Symbol>> = FxHashMap::default();
    let mut disqualified_by_ref: FxHashSet<Symbol> = FxHashSet::default();
    for (&owner, e) in &table.entries {
        for &r in &e.body_refs {
            if !candidates.contains(&r) {
                continue;
            }
            if owner == r || !candidates.contains(&owner) {
                disqualified_by_ref.insert(r);
            } else {
                let refs = body_referrers.entry(r).or_default();
                if !refs.contains(&owner) {
                    refs.push(owner);
                }
            }
        }
    }
    for sym in disqualified_by_ref {
        candidates.remove(&sym);
    }
    loop {
        let drop: Vec<Symbol> = candidates
            .iter()
            .copied()
            .filter(|sym| {
                body_referrers
                    .get(sym)
                    .is_some_and(|refs| refs.iter().any(|m| !candidates.contains(m)))
            })
            .collect();
        if drop.is_empty() {
            break;
        }
        for sym in drop {
            candidates.remove(&sym);
        }
    }
    if candidates.is_empty() {
        return;
    }

    // Disqualify any candidate `#define`d/`#undef`d or used in a `#include`
    // operand inside a skipped `#include` file; record ordinary running-text
    // identifiers in skipped headers as outside occurrences.
    let mut skipped_outside_idents: FxHashSet<Symbol> = FxHashSet::default();
    for raw in skipped_cache.files.values() {
        for ev in &raw.events {
            match ev {
                ScanEvent::MacroOp { sym, .. } => {
                    candidates.remove(sym);
                }
                ScanEvent::Ident { sym, .. } => {
                    if candidates.contains(sym) {
                        skipped_outside_idents.insert(*sym);
                    }
                }
                ScanEvent::Include { operand_idents, .. } => {
                    for sym in operand_idents {
                        candidates.remove(sym);
                    }
                }
                _ => {}
            }
        }
    }
    if candidates.is_empty() {
        return;
    }

    let mut states: FxHashMap<Symbol, CandidateBracket> = candidates
        .into_iter()
        .map(|sym| {
            let has_outside_ident = skipped_outside_idents.contains(&sym);
            (
                sym,
                CandidateBracket {
                    state: BracketState::Unseen,
                    ranges: Vec::new(),
                    has_outside_ident,
                },
            )
        })
        .collect();
    let mut currently_open: Vec<Symbol> = Vec::new();

    for (inst_idx, raw) in raw_instances.iter().enumerate() {
        let valid_inst = !raw.row_mismatch && !raw.in_prefix;
        let mut cond_live_stack: Vec<bool> = Vec::new();
        for (ev_idx, ev) in raw.events.iter().enumerate() {
            let all_live = cond_live_stack.iter().all(|&b| b);
            match ev {
                &ScanEvent::Cond { cond_ix, .. } => {
                    for open_sym in currently_open.drain(..) {
                        if let Some(cb) = states.get_mut(&open_sym) {
                            cb.state = BracketState::Invalid;
                        }
                    }
                    let crow = pp.cond(cond_ix);
                    let is_taken = crow.outcome() == CondOutcome::Taken;
                    match crow.kind() {
                        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                            cond_live_stack.push(is_taken);
                        }
                        CondKind::Elif
                        | CondKind::Elifdef
                        | CondKind::Elifndef
                        | CondKind::Else => {
                            if let Some(top) = cond_live_stack.last_mut() {
                                *top = is_taken;
                            }
                        }
                        CondKind::Endif => {
                            let _ = cond_live_stack.pop();
                        }
                    }
                }
                ScanEvent::Include { operand_idents, .. } => {
                    for open_sym in currently_open.drain(..) {
                        if let Some(cb) = states.get_mut(&open_sym) {
                            cb.state = BracketState::Invalid;
                        }
                    }
                    for sym in operand_idents {
                        if let Some(cb) = states.get_mut(sym) {
                            cb.state = BracketState::Invalid;
                        }
                    }
                }
                ScanEvent::NonInertDir { .. } | ScanEvent::LexError { .. } => {
                    for open_sym in currently_open.drain(..) {
                        if let Some(cb) = states.get_mut(&open_sym) {
                            cb.state = BracketState::Invalid;
                        }
                    }
                }
                &ScanEvent::MacroOp { hash, sym, is_define } => {
                    if let Some(cb) = states.get_mut(&sym) {
                        if is_define {
                            if matches!(cb.state, BracketState::Unseen | BracketState::Closed)
                                && all_live
                                && valid_inst
                            {
                                cb.state = BracketState::Open(inst_idx, hash);
                                currently_open.push(sym);
                            } else {
                                if matches!(cb.state, BracketState::Open(..)) {
                                    currently_open.retain(|&s| s != sym);
                                }
                                cb.state = BracketState::Invalid;
                            }
                        } else if let BracketState::Open(open_inst, def_hash) = cb.state
                            && open_inst == inst_idx
                            && all_live
                            && valid_inst
                        {
                            cb.state = BracketState::Closed;
                            cb.ranges.push((raw.base, def_hash, hash));
                            currently_open.retain(|&s| s != sym);
                        } else {
                            if matches!(cb.state, BracketState::Open(..)) {
                                currently_open.retain(|&s| s != sym);
                            }
                            cb.state = BracketState::Invalid;
                        }
                    }
                }
                &ScanEvent::Ident { sym, .. } => {
                    if sym == pragma_op_sym && !currently_open.is_empty() {
                        let is_inert_pragma = matches!(
                            raw.events.get(ev_idx + 1..),
                            Some([
                                ScanEvent::Punct { punct: Punct::LParen, .. },
                                ScanEvent::StringTok { pragma_inert: true, .. },
                                ScanEvent::Punct { punct: Punct::RParen, .. },
                                ..,
                            ])
                        );
                        if !is_inert_pragma {
                            for open_sym in currently_open.drain(..) {
                                if let Some(cb) = states.get_mut(&open_sym) {
                                    cb.state = BracketState::Invalid;
                                }
                            }
                        }
                    }
                    if let Some(cb) = states.get_mut(&sym)
                        && !(matches!(cb.state, BracketState::Open(open_inst, _) if open_inst == inst_idx)
                            && all_live
                            && valid_inst)
                    {
                        cb.has_outside_ident = true;
                    }
                }
                ScanEvent::InertDir { .. }
                | ScanEvent::Punct { .. }
                | ScanEvent::StringTok { .. }
                | ScanEvent::PpNumber(_)
                | ScanEvent::CharLit
                | ScanEvent::OtherTok => {}
            }
        }
        // Any bracket still open at EOF of this file instance is unclosed.
        for open_sym in currently_open.drain(..) {
            if let Some(cb) = states.get_mut(&open_sym) {
                cb.state = BracketState::Invalid;
            }
        }
    }

    let mut valid: FxHashMap<Symbol, CandidateBracket> = FxHashMap::default();
    for (sym, cb) in states {
        if cb.state == BracketState::Closed
            && !cb.ranges.is_empty()
            && let Some(e) = table.entries.get(&sym)
        {
            // When named on the command line (`-D`/`-U`), require a single
            // canonically identical bracket with zero outside mentions so a
            // counterfactual `-D` cannot expand outside `[define, undef)`.
            if e.cmdline && (cb.ranges.len() != 1 || e.has_differing_defs || cb.has_outside_ident) {
                continue;
            }
            valid.insert(sym, cb);
        }
    }

    // Strict bracket nesting + single-canonical-definition + bounded-depth
    // pruning for closed-bracket helpers referenced by other `#define` bodies
    // (WP-5334).
    loop {
        let drop: Vec<Symbol> = valid
            .keys()
            .copied()
            .filter(|&h| {
                let Some(refs) = body_referrers.get(&h) else {
                    return false;
                };
                if refs.is_empty() {
                    return false;
                }
                if table.entries.get(&h).is_none_or(|e| e.has_differing_defs) {
                    return true;
                }
                let h_ranges = &valid[&h].ranges;
                for &m in refs {
                    let Some(m_cb) = valid.get(&m) else {
                        return true;
                    };
                    let all_nested = m_cb.ranges.iter().all(|&(m_base, m_def, m_undef)| {
                        h_ranges.iter().any(|&(h_base, h_def, h_undef)| {
                            m_base == h_base && h_def < m_def && m_undef < h_undef
                        })
                    });
                    if !all_nested {
                        return true;
                    }
                }
                nesting_depth(h, &valid, &body_referrers, &mut FxHashSet::default()).is_none()
            })
            .collect();
        if drop.is_empty() {
            break;
        }
        for sym in drop {
            valid.remove(&sym);
        }
    }

    for (sym, cb) in valid {
        if let Some(e) = table.entries.get_mut(&sym) {
            e.local_bracket_candidate = true;
            e.local_bracket_ranges = cb.ranges;
            e.local_bracket_referrers = body_referrers.remove(&sym).unwrap_or_default();
        }
    }
}

/// Returns true for preprocessor built-in predicate operators whose balanced
/// parenthesized argument lists should not be scanned as bare `#if` macro names.
fn is_pp_cond_builtin_op(name: &str) -> bool {
    matches!(
        name,
        "__has_include"
            | "__has_include_next"
            | "__has_embed"
            | "__has_builtin"
            | "__has_constexpr_builtin"
            | "__has_feature"
            | "__has_extension"
            | "__has_attribute"
            | "__has_cpp_attribute"
            | "__has_c_attribute"
            | "__has_declspec_attribute"
            | "__has_warning"
            | "__is_identifier"
    )
}

/// Returns true for C++ keywords / alternative operator tokens that can appear
/// in `#if` expressions without naming a macro.
fn is_pp_cond_keyword(name: &str) -> bool {
    matches!(
        name,
        "true"
            | "false"
            | "and"
            | "or"
            | "not"
            | "bitand"
            | "bitor"
            | "xor"
            | "compl"
            | "and_eq"
            | "or_eq"
            | "xor_eq"
            | "not_eq"
    )
}

/// Returns true for context-sensitive compiler built-in macros whose expansion
/// can vary across lines or positions in the same configuration (Rule 3).
fn is_context_sensitive_builtin(name: &str) -> bool {
    matches!(
        name,
        "__LINE__"
            | "__COUNTER__"
            | "__INCLUDE_LEVEL__"
            | "__FILE__"
            | "__BASE_FILE__"
            | "__FILE_NAME__"
            | "__TIME__"
            | "__DATE__"
            | "__TIMESTAMP__"
    )
}

/// Computes the transitive macro-dependency closure of `deps` over
/// `NameTable::body_refs`, returning `None` if `table.all_unstable` holds or
/// any reached identifier is context-sensitive or targeted by `push_macro` /
/// `pop_macro` (Rule 3).
fn cond_dep_closure(
    table: &NameTable,
    interner: &Interner,
    deps: &[Symbol],
) -> Option<FxHashSet<Symbol>> {
    if table.all_unstable {
        return None;
    }
    let mut visited: FxHashSet<Symbol> = FxHashSet::default();
    let mut work: Vec<Symbol> = deps.to_vec();
    while let Some(sym) = work.pop() {
        if !visited.insert(sym) {
            continue;
        }
        if is_context_sensitive_builtin(interner.as_str(sym))
            || table.pragma_pushed_or_popped.contains(&sym)
        {
            return None;
        }
        if let Some(e) = table.entries.get(&sym) {
            work.extend(e.body_refs.iter().copied());
        }
    }
    Some(visited)
}

/// Returns `Some(arity)` iff `canon` is a non-variadic function-like macro
/// whose parameters appear ONLY inside balanced parenthesized operands of
/// preprocessor feature-test operators (`is_pp_cond_builtin_op`), with no
/// `defined`, `#`, `##`, or arbitrary macro calls outside those operands
/// (Rule 2, WP-5274).
fn pure_feature_test_wrapper_arity(interner: &Interner, canon: &CanonDef) -> Option<usize> {
    if !canon.func_like || canon.variadic || canon.params.is_empty() {
        return None;
    }
    let toks = &canon.tokens;
    let mut paren_depth = 0i32;
    let mut ft_depth = 0u32;
    let mut saw_ft_op = false;
    let mut saw_param_in_ft = false;
    let mut k = 0usize;
    while k < toks.len() {
        match &toks[k] {
            CanonTok::Punct(Punct::Hash | Punct::HashHash) => return None,
            CanonTok::Ident(id) => {
                let s = interner.as_str(*id);
                if s == "defined" {
                    return None;
                }
                if ft_depth == 0 {
                    if is_pp_cond_builtin_op(s)
                        && matches!(toks.get(k + 1), Some(CanonTok::Punct(Punct::LParen)))
                    {
                        saw_ft_op = true;
                        ft_depth = 1;
                        paren_depth += 1;
                        k += 2;
                        continue;
                    }
                    if canon.params.contains(id) || !is_pp_cond_keyword(s) {
                        return None;
                    }
                } else if canon.params.contains(id) {
                    saw_param_in_ft = true;
                }
            }
            CanonTok::Punct(Punct::LParen) => {
                paren_depth += 1;
                if ft_depth > 0 {
                    ft_depth += 1;
                }
            }
            CanonTok::Punct(Punct::RParen) => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return None;
                }
                ft_depth = ft_depth.saturating_sub(1);
            }
            _ => {}
        }
        k += 1;
    }
    (paren_depth == 0 && ft_depth == 0 && saw_ft_op && saw_param_in_ft)
        .then_some(canon.params.len())
}

/// Returns `Some(arity)` iff `canon` is a non-variadic function-like macro
/// taking `arity >= 1` parameters whose body (ignoring balanced outer
/// parentheses) is the constant integer `0` (WP-5380).
fn zero_wrapper_arity(canon: &CanonDef) -> Option<usize> {
    if !canon.func_like || canon.variadic || canon.params.is_empty() {
        return None;
    }
    let mut toks = canon.tokens.as_slice();
    while let [CanonTok::Punct(Punct::LParen), mid @ .., CanonTok::Punct(Punct::RParen)] = toks {
        toks = mid;
    }
    matches!(toks, [CanonTok::PpNumber(s)] if s == "0").then_some(canon.params.len())
}

/// Returns `true` iff `cond` is a `Taken` `#ifndef name` / `#if !defined(name)`
/// / `#if !defined name` directive.
/// Extracts the guard macro name `M` from a taken `#ifndef M`, `#if !defined M`,
/// or `#if !defined(M)` directive.
fn taken_ifndef_guard_name(
    sm: &SourceManager,
    opts: LexOptions,
    cond: &kiln_pp::Conditional,
) -> Option<String> {
    if cond.outcome() != CondOutcome::Taken {
        return None;
    }
    let syms = Interner::new();
    let toks = short_range_tokens(sm, &syms, opts, cond.cond, cond.end, true)?;
    let defined = TokKind::Identifier(syms.intern("defined"));
    let kinds: Vec<_> = toks.iter().map(|t| t.kind).collect();
    let id = match (cond.kind(), kinds.as_slice()) {
        (CondKind::Ifndef, [TokKind::Identifier(id)]) => *id,
        (CondKind::If, [TokKind::Punct(Punct::Exclaim), d, TokKind::Identifier(id)])
            if *d == defined =>
        {
            *id
        }
        (
            CondKind::If,
            [
                TokKind::Punct(Punct::Exclaim),
                d,
                TokKind::Punct(Punct::LParen),
                TokKind::Identifier(id),
                TokKind::Punct(Punct::RParen),
            ],
        ) if *d == defined => *id,
        _ => return None,
    };
    Some(syms.as_str(id).to_owned())
}

fn is_taken_ifndef_guard_for(
    sm: &SourceManager,
    opts: LexOptions,
    cond: &kiln_pp::Conditional,
    name: &str,
) -> bool {
    taken_ifndef_guard_name(sm, opts, cond).as_deref() == Some(name)
}

/// Under A6 (`observed == true`), checks whether `sym` is a conditional
/// `#ifndef`-guarded feature-test/0 wrapper (such as `LLVM_HAS_CPP_ATTRIBUTE`)
/// whose operands may be kept out of `E` by charging the `#ifndef` guard's
/// untaken arm(s) (WP-5380).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn find_conditional_ft_wrapper_guard(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    interner: &Interner,
    opts: LexOptions,
    sym: Symbol,
    e: &NameEntry,
    confirmed_guards: &FxHashSet<CondIx>,
    cond_arm_map: &CondArmMap,
    skipped_cache: &SkippedHeaderCache,
    deferred: &Pass1Deferred,
    table: &NameTable,
) -> Option<(usize, A6Deps)> {
    let FtOrZeroState::Valid { arity, saw_ft: true } = e.ft_or_zero_state else {
        return None;
    };
    // `-DW` makes `#ifndef W` untaken (rejected by `DefSource::File` and
    // `live_count == 0` below); `-UW` leaves `#ifndef W` taken and charging its
    // untaken arm excludes any `-DW` configuration.
    if !e.user_def
        || e.platform_def
        || e.defined_in_prefix
        || e.has_undef
        || table.pragma_pushed_or_popped.contains(&sym)
    {
        return None;
    }
    let name = interner.as_str(sym);
    let ast_syms = ast.symbols();

    // Collect every live and skipped `#define` of `name` and verify they all
    // sit inside the same single `Taken` `#ifndef name` guard arm.
    let mut guard_opener: Option<CondIx> = None;
    let mut def_arms: FxHashSet<CondIx> = FxHashSet::default();
    let mut live_def_conds: Vec<CondIx> = Vec::new();
    let mut live_count = 0usize;

    let find_guard_for = |start_cond: CondIx| -> Option<(CondIx, Vec<CondIx>)> {
        let chain: Vec<CondIx> =
            std::iter::successors(Some(start_cond), |&c| pp.enclosing(c)).collect();
        let pos =
            chain.iter().rposition(|&c| is_taken_ifndef_guard_for(sm, opts, pp.cond(c), name))?;
        let opener = chain[pos];
        if !chain[pos + 1..].iter().all(|c| confirmed_guards.contains(c)) {
            return None;
        }
        Some((opener, chain[..pos].to_vec()))
    };

    for d in pp.defs() {
        if ast_syms.as_str(d.def.name()) != name {
            continue;
        }
        if d.source != DefSource::File
            || d.def.is_builtin()
            || sm.is_in_system_header(d.hash)
            || !d.def.is_function_like()
            || d.def.is_variadic()
            || d.def.params().len() != arity
        {
            return None;
        }
        let c = pp.cond_at(sm, d.hash)?;
        let (opener, inner) = find_guard_for(c)?;
        if let Some(prev) = guard_opener {
            if prev != opener {
                return None;
            }
        } else {
            guard_opener = Some(opener);
        }
        for &ic in &inner {
            def_arms.insert(ic);
        }
        live_def_conds.push(c);
        live_count += 1;
    }
    if live_count == 0 {
        return None;
    }

    for row in pp.skipped_macros() {
        if row.name() != Some(name) {
            continue;
        }
        if !row.is_define() || !row.function_like || sm.is_in_system_header(row.hash) {
            return None;
        }
        let c = row.cond()?;
        let (opener, inner) = find_guard_for(c)?;
        if guard_opener != Some(opener) {
            return None;
        }
        for &ic in &inner {
            def_arms.insert(ic);
        }
    }

    let guard_opener = guard_opener?;
    let (guard_file, _) = sm.offset_of(pp.cond(guard_opener).hash)?;
    // Reject any OTHER skipped user header that defines or undefs `sym`; a
    // skipped transitive re-inclusion of `guard_file` itself (e.g. a skipped
    // platform header that also `#include`s `Compiler.h`) is the same already-
    // verified file.
    if skipped_cache
        .files
        .values()
        .any(|f| f.sm_file != Some(guard_file) && f.macro_ops.iter().any(|&(n, _)| n == sym))
    {
        return None;
    }
    // Locate the guard's closing `#endif`.
    let mut cur = guard_opener;
    let guard_endif = loop {
        let next = pp.cond(cur).next()?;
        if pp.cond(next).kind() == CondKind::Endif {
            if pp.cond(next).outcome() != CondOutcome::Closes {
                return None;
            }
            break next;
        }
        cur = next;
    };

    // Every inner conditional chain strictly inside `guard_opener` enclosing a
    // live `#define` must have an explicit `#else` arm and every arm of that
    // chain must contain a verified `#define` of `name`.
    for start_c in live_def_conds {
        for c in std::iter::successors(Some(start_c), |&x| pp.enclosing(x)) {
            if c == guard_opener {
                break;
            }
            let inner_opener = pp.cond(c).opener().unwrap_or(c);
            let mut saw_else = false;
            let mut arm = inner_opener;
            loop {
                let kind = pp.cond(arm).kind();
                if kind == CondKind::Endif {
                    if pp.cond(arm).outcome() != CondOutcome::Closes {
                        return None;
                    }
                    break;
                }
                if kind == CondKind::Else {
                    saw_else = true;
                }
                if !def_arms.contains(&arm) {
                    return None;
                }
                arm = pp.cond(arm).next()?;
            }
            if !saw_else {
                return None;
            }
        }
    }

    // Verify all calls to `sym` occur in live files strictly after
    // `guard_endif` (or in a skipped re-inclusion of `guard_file` itself).
    // Mismatched-arity calls are never exempted by `cond_reach` or the
    // `wrapper_calls` exemption loop (both require exact `arity`), matching
    // unconditional Rule 2 wrappers; checking position on all calls is
    // conservative.
    let guard_end_hash = pp.cond(guard_endif).hash;
    let mut saw_call = false;
    for call in &deferred.wrapper_calls {
        if call.wrapper != sym {
            continue;
        }
        if let Some(ref key) = call.skipped_key {
            if skipped_cache.files.get(key).is_none_or(|f| f.sm_file != Some(guard_file)) {
                return None;
            }
            continue;
        }
        let (_, call_hash) = call.live_site?;
        if kiln_ast::decl_order::tu_cmp(sm, guard_end_hash, call_hash) != std::cmp::Ordering::Less {
            return None;
        }
        saw_call = true;
    }
    if !saw_call {
        return None;
    }

    let guard_deps = cond_arm_map.non_live_arms_of_chain(sm, pp, guard_opener);
    match &guard_deps {
        A6Deps::Known(arms) if !arms.is_empty() => Some((arity, guard_deps)),
        _ => None,
    }
}

/// Returns true iff `canon` contains a `_Pragma` token that is not an
/// allowlisted scope-free diagnostic `_Pragma("...")` (WP-5275).
fn body_has_non_inert_pragma(interner: &Interner, canon: &CanonDef) -> bool {
    let toks = &canon.tokens;
    let mut k = 0usize;
    while k < toks.len() {
        if let CanonTok::Ident(id) = toks[k]
            && interner.as_str(id) == "_Pragma"
        {
            if let [
                CanonTok::Punct(Punct::LParen),
                CanonTok::Other(lit),
                CanonTok::Punct(Punct::RParen),
                ..,
            ] = &toks[k + 1..]
                && let Some(decoded) = decode_cleaned_string_literal(lit)
                && is_known_diagnostic_u_pragma_decoded(&decoded)
            {
                k += 4;
                continue;
            }
            return true;
        }
        k += 1;
    }
    false
}

/// Returns true iff `s` is a valid bare object-like helper macro identifier
/// inside a Rule 3 paired opener/closer macro arm (not a scope/type/template
/// keyword or preprocessing operator).
fn is_paired_helper_ident(s: &str) -> bool {
    !is_scope_keyword(s)
        && !is_type_head_keyword(s)
        && !matches!(s, "_Pragma" | "defined" | "__VA_OPT__" | "typedef" | "static_assert")
}

/// Returns `Some(helper_refs)` iff `canon` is an object-like definition whose
/// body produces zero C++ tokens (empty, allowlisted diagnostic `_Pragma(...)`,
/// or bare object-like helper macro identifiers).
fn parse_zero_cpp_tokens_def(interner: &Interner, canon: &CanonDef) -> Option<Vec<Symbol>> {
    if canon.func_like || canon.variadic {
        return None;
    }
    let toks = &canon.tokens;
    let mut refs = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        if let [
            CanonTok::Ident(id),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Other(lit),
            CanonTok::Punct(Punct::RParen),
            ..,
        ] = &toks[i..]
            && interner.as_str(*id) == "_Pragma"
            && decode_cleaned_string_literal(lit)
                .is_some_and(|d| is_known_diagnostic_u_pragma_decoded(&d))
        {
            i += 4;
            continue;
        }
        if let CanonTok::Ident(id) = toks[i]
            && is_paired_helper_ident(interner.as_str(id))
        {
            if !refs.contains(&id) {
                refs.push(id);
            }
            i += 1;
            continue;
        }
        return None;
    }
    Some(refs)
}

/// Returns `Some((brace_count, helpers, trailing_helpers))` iff `canon` is an
/// object-like empty definition (`0` braces) or a sequence of pure linkage/
/// namespace/brace openers (`extern "..." {`,
/// `[inline] namespace [ident (:: [inline] ident)*] {`, or `{`), allowlisted
/// diagnostic `_Pragma("...")`, and bare object-like helper macro identifiers
/// for Rule 3 paired macros (WP-5274, WP-5275).
fn parse_paired_opener_def(
    interner: &Interner,
    canon: &CanonDef,
) -> Option<(usize, Vec<Symbol>, Vec<Symbol>)> {
    if canon.func_like || canon.variadic {
        return None;
    }
    let toks = &canon.tokens;
    let mut braces = 0usize;
    let mut helpers = Vec::new();
    let mut trailing_helpers = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        if let [
            CanonTok::Ident(id),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Other(lit),
            CanonTok::Punct(Punct::RParen),
            ..,
        ] = &toks[i..]
            && interner.as_str(*id) == "_Pragma"
            && decode_cleaned_string_literal(lit)
                .is_some_and(|d| is_known_diagnostic_u_pragma_decoded(&d))
        {
            i += 4;
            continue;
        }
        match toks.get(i) {
            Some(CanonTok::Punct(Punct::LBrace)) => {
                braces += 1;
                trailing_helpers.clear();
                i += 1;
            }
            Some(CanonTok::Ident(id)) if interner.as_str(*id) == "extern" => {
                let Some(CanonTok::Other(lit)) = toks.get(i + 1) else {
                    return None;
                };
                decode_cleaned_string_literal(lit)?;
                if !matches!(toks.get(i + 2), Some(CanonTok::Punct(Punct::LBrace))) {
                    return None;
                }
                braces += 1;
                trailing_helpers.clear();
                i += 3;
            }
            Some(CanonTok::Ident(id)) if matches!(interner.as_str(*id), "inline" | "namespace") => {
                if interner.as_str(*id) == "inline" {
                    i += 1;
                }
                let Some(CanonTok::Ident(ns)) = toks.get(i) else {
                    return None;
                };
                if interner.as_str(*ns) != "namespace" {
                    return None;
                }
                i += 1;
                if let Some(CanonTok::Ident(name)) = toks.get(i) {
                    if is_scope_keyword(interner.as_str(*name)) {
                        return None;
                    }
                    i += 1;
                    while matches!(toks.get(i), Some(CanonTok::Punct(Punct::ColonColon))) {
                        i += 1;
                        if let Some(CanonTok::Ident(s)) = toks.get(i)
                            && interner.as_str(*s) == "inline"
                        {
                            i += 1;
                        }
                        let Some(CanonTok::Ident(seg)) = toks.get(i) else {
                            return None;
                        };
                        if is_scope_keyword(interner.as_str(*seg)) {
                            return None;
                        }
                        i += 1;
                    }
                }
                if !matches!(toks.get(i), Some(CanonTok::Punct(Punct::LBrace))) {
                    return None;
                }
                braces += 1;
                trailing_helpers.clear();
                i += 1;
            }
            Some(CanonTok::Ident(id)) if is_paired_helper_ident(interner.as_str(*id)) => {
                if !helpers.contains(id) {
                    helpers.push(*id);
                }
                if !trailing_helpers.contains(id) {
                    trailing_helpers.push(*id);
                }
                i += 1;
            }
            _ => return None,
        }
    }
    Some((braces, helpers, trailing_helpers))
}

/// Returns `Some((brace_count, helpers, trailing_helpers))` iff `canon` is an
/// object-like empty definition (`0` braces) or a sequence of `}`, allowlisted
/// diagnostic `_Pragma("...")`, and bare object-like helper macro identifiers
/// for Rule 3 paired macros (WP-5275).
fn parse_paired_closer_def(
    interner: &Interner,
    canon: &CanonDef,
) -> Option<(usize, Vec<Symbol>, Vec<Symbol>)> {
    if canon.func_like || canon.variadic {
        return None;
    }
    let toks = &canon.tokens;
    let mut braces = 0usize;
    let mut helpers = Vec::new();
    let mut trailing_helpers = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        if let [
            CanonTok::Ident(id),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Other(lit),
            CanonTok::Punct(Punct::RParen),
            ..,
        ] = &toks[i..]
            && interner.as_str(*id) == "_Pragma"
            && decode_cleaned_string_literal(lit)
                .is_some_and(|d| is_known_diagnostic_u_pragma_decoded(&d))
        {
            i += 4;
            continue;
        }
        match toks.get(i) {
            Some(CanonTok::Punct(Punct::RBrace)) => {
                braces += 1;
                trailing_helpers.clear();
                i += 1;
            }
            Some(CanonTok::Ident(id)) if is_paired_helper_ident(interner.as_str(*id)) => {
                if !helpers.contains(id) {
                    helpers.push(*id);
                }
                if !trailing_helpers.contains(id) {
                    trailing_helpers.push(*id);
                }
                i += 1;
            }
            _ => return None,
        }
    }
    Some((braces, helpers, trailing_helpers))
}

/// Builds Rule 3 certified paired opener/closer macro tables (`C_BEGIN` / `C_END`)
/// whose definitions form a 1-to-1 arm bijection with equal brace counts in a
/// single conditional chain, optionally referencing head-neutral object-like
/// helper macros, with no `#undef`, prefix, `##`, open, or
/// `push_macro`/`pop_macro` taint (WP-5274, WP-5275).
#[allow(clippy::too_many_lines)]
fn build_paired_macro_tables(
    table: &NameTable,
    any_unread_skipped_include: bool,
) -> (FxHashMap<Symbol, PairedMacroSig>, FxHashMap<Symbol, PairedMacroSig>) {
    if table.all_unstable || any_unread_skipped_include {
        return (FxHashMap::default(), FxHashMap::default());
    }
    let build_sig = |defs: &[PairedMacroDefSite]| -> Option<PairedMacroSig> {
        if defs.is_empty() || !defs.iter().any(|d| d.brace_count > 0) {
            return None;
        }
        let first = &defs[0];
        if first.cond_arm_path.is_empty() {
            return None;
        }
        let path_len = first.cond_arm_path.len();
        let chain_prefix = &first.cond_arm_path[..path_len - 1];
        let chain_opener = first.cond_arm_path[path_len - 1].0;
        let mut arms: Vec<(Loc, CondArmPath, usize)> = Vec::with_capacity(defs.len());
        let mut def_sites: Vec<(Loc, Loc)> = Vec::with_capacity(defs.len());
        let mut a5_deps = A5Deps::None;
        let mut uses_helper = false;
        let mut boundary_preserving = true;
        for d in defs {
            if d.instance_base != first.instance_base
                || d.cond_arm_path.len() != path_len
                || d.cond_arm_path[..path_len - 1] != *chain_prefix
                || d.cond_arm_path[path_len - 1].0 != chain_opener
            {
                return None;
            }
            for &h in &d.helpers {
                uses_helper = true;
                let he = table.entries.get(&h)?;
                if he.any_func_like
                    || he.has_undef
                    || he.fails_head_neutral_local()
                    || he.has_scope_keyword
                    || table.pragma_pushed_or_popped.contains(&h)
                {
                    return None;
                }
                if he.hot {
                    if he.hot_a5 {
                        return None;
                    }
                    a5_deps.merge(&he.a5_deps);
                }
            }
            for &th in &d.trailing_helpers {
                let Some(he) = table.entries.get(&th) else {
                    boundary_preserving = false;
                    continue;
                };
                if !he.all_defs_zero_cpp_tokens && (!he.is_open() || he.hot_a5) {
                    boundary_preserving = false;
                }
            }
            arms.push((d.instance_base, d.cond_arm_path.clone(), d.brace_count));
            def_sites.push((d.instance_base, d.def_hash));
        }
        arms.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        for w in arms.windows(2) {
            if w[0].0 == w[1].0 && w[0].1 == w[1].1 {
                return None;
            }
        }
        Some(PairedMacroSig {
            arms,
            def_sites,
            paired_syms: Vec::new(),
            a5_deps,
            uses_helper,
            boundary_preserving,
        })
    };

    let mut cand_openers: Vec<(Symbol, PairedMacroSig)> = Vec::new();
    let mut cand_closers: Vec<(Symbol, PairedMacroSig)> = Vec::new();
    for (&sym, e) in &table.entries {
        let clean = e.user_def
            && e.unstable
            && !e.is_open()
            && !e.platform_def
            && !e.defined_in_prefix
            && !e.has_undef
            && !e.has_paste
            && !e.any_func_like
            && !table.pragma_pushed_or_popped.contains(&sym);
        if !clean {
            continue;
        }
        if !e.non_pure_paired_opener_def
            && !e.pure_paired_opener_defs.is_empty()
            && let Some(sig) = build_sig(&e.pure_paired_opener_defs)
        {
            cand_openers.push((sym, sig));
        }
        if !e.non_pure_paired_closer_def
            && !e.pure_paired_closer_defs.is_empty()
            && let Some(sig) = build_sig(&e.pure_paired_closer_defs)
        {
            cand_closers.push((sym, sig));
        }
    }

    let mut openers: FxHashMap<Symbol, PairedMacroSig> = FxHashMap::default();
    let mut closers: FxHashMap<Symbol, PairedMacroSig> = FxHashMap::default();
    for (osym, osig) in &cand_openers {
        let matching_closers: Vec<Symbol> = cand_closers
            .iter()
            .filter(|(_, csig)| csig.arms == osig.arms)
            .map(|(csym, _)| *csym)
            .collect();
        if !matching_closers.is_empty() {
            let mut sig = osig.clone();
            sig.paired_syms.push(*osym);
            for csym in matching_closers {
                if !sig.paired_syms.contains(&csym) {
                    sig.paired_syms.push(csym);
                }
            }
            openers.insert(*osym, sig);
        }
    }
    for (csym, csig) in &cand_closers {
        if openers.values().any(|osig| osig.arms == csig.arms) {
            closers.insert(*csym, csig.clone());
        }
    }
    (openers, closers)
}

/// Output of scanning one conditional directive's condition line.
struct CondDirectiveScan {
    expression: Vec<cond_reach::Atom>,
    tested: Vec<Symbol>,
    bare_if: Vec<Symbol>,
    all_idents: Vec<Symbol>,
    not_defined_guard: Option<Symbol>,
    direct_ft_idents: Vec<Symbol>,
    wrapper_calls: Vec<(Symbol, usize, Vec<Symbol>)>,
    norm: Option<NormArmCond>,
    clean: bool,
}

/// Scans a conditional directive's condition tokens to EOD, collecting:
/// - `expression`: the raw tokens of a value test, before expansion,
/// - `tested`: macro names explicitly tested for definedness,
/// - `bare_if`: other identifiers in `#if`/`#elif` expressions,
/// - `all_idents`: every non-`defined` identifier on the condition line,
/// - `not_defined_guard`: `Some(G)` for bare `#ifndef G` / `#if !defined(G)`,
/// - `direct_ft_idents`: identifiers inside direct feature-test operator operands,
/// - `wrapper_calls`: `W(...)` calls deferred for Rule 2 feature-test wrappers,
/// - `norm`: canonical normalized arm condition for Rule 3 paired chains.
#[allow(clippy::too_many_lines)]
fn scan_cond_directive(
    sm: &SourceManager,
    lexer: &mut Lexer<'_>,
    interner: &Interner,
    opts: LexOptions,
    ck: CondKind,
) -> CondDirectiveScan {
    let mut tested = Vec::new();
    let mut bare_if = Vec::new();
    let mut all_idents = Vec::new();
    let mut not_defined_guard = None;
    let mut direct_ft_idents = Vec::new();
    let mut wrapper_calls = Vec::new();
    let mut norm = None;
    let mut clean_endif = false;
    let mut expression = Vec::new();

    match ck {
        CondKind::Ifdef | CondKind::Ifndef | CondKind::Elifdef | CondKind::Elifndef => {
            let t = lexer.next();
            if let TokKind::Identifier(sym) = t.kind {
                tested.push(sym);
                all_idents.push(sym);
                let after = lexer.next();
                let clean = matches!(after.kind, TokKind::Eod | TokKind::Eof);
                if clean {
                    if ck == CondKind::Ifndef {
                        not_defined_guard = Some(sym);
                    }
                    let defined_sym = interner.intern("defined");
                    let mut tokens = Vec::with_capacity(5);
                    if matches!(ck, CondKind::Ifndef | CondKind::Elifndef) {
                        tokens.push(NormTok::Punct(Punct::Exclaim));
                    }
                    tokens.push(NormTok::Ident(defined_sym));
                    tokens.push(NormTok::Punct(Punct::LParen));
                    tokens.push(NormTok::Ident(sym));
                    tokens.push(NormTok::Punct(Punct::RParen));
                    norm = Some(NormArmCond::Expr {
                        tokens,
                        deps: vec![sym],
                        has_context_sensitive: is_context_sensitive_builtin(interner.as_str(sym)),
                    });
                } else {
                    let mut cur = after;
                    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
                        if let TokKind::Identifier(extra) = cur.kind
                            && !all_idents.contains(&extra)
                        {
                            all_idents.push(extra);
                        }
                        cur = lexer.next();
                    }
                }
            } else {
                consume_to_eod(lexer, t.kind);
            }
        }
        CondKind::If | CondKind::Elif => {
            let mut raw_toks: Vec<Token> = Vec::new();
            loop {
                let t = lexer.next();
                if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                    break;
                }
                raw_toks.push(t);
            }

            expression =
                raw_toks.iter().map(|&t| cond_reach::Atom::read(sm, interner, t)).collect();

            // Build canonical normalized condition (normalizing `defined X` ->
            // `defined ( X )` so `#ifdef X`, `#if defined(X)`, and `#if defined X`
            // all compare equal).
            let defined_sym = interner.intern("defined");
            for tok in &raw_toks {
                if let TokKind::Identifier(id) = tok.kind
                    && id != defined_sym
                    && !all_idents.contains(&id)
                {
                    all_idents.push(id);
                }
            }
            let mut norm_toks: Vec<NormTok> = Vec::with_capacity(raw_toks.len());
            let mut deps: Vec<Symbol> = Vec::new();
            let mut has_context_sensitive = false;
            let mut k = 0usize;
            while k < raw_toks.len() {
                let tok = raw_toks[k];
                match tok.kind {
                    TokKind::Identifier(id) => {
                        let s = interner.as_str(id);
                        if s == "defined" {
                            norm_toks.push(NormTok::Ident(defined_sym));
                            if let Some(next) = raw_toks.get(k + 1)
                                && let TokKind::Identifier(sym) = next.kind
                            {
                                norm_toks.push(NormTok::Punct(Punct::LParen));
                                norm_toks.push(NormTok::Ident(sym));
                                norm_toks.push(NormTok::Punct(Punct::RParen));
                                if !deps.contains(&sym) {
                                    deps.push(sym);
                                }
                                has_context_sensitive |=
                                    is_context_sensitive_builtin(interner.as_str(sym));
                                k += 2;
                                continue;
                            }
                        } else {
                            norm_toks.push(NormTok::Ident(id));
                            if !is_pp_cond_keyword(s) && !is_pp_cond_builtin_op(s) {
                                if !deps.contains(&id) {
                                    deps.push(id);
                                }
                                has_context_sensitive |= is_context_sensitive_builtin(s);
                            }
                        }
                    }
                    TokKind::Punct(p) => norm_toks.push(NormTok::Punct(p)),
                    TokKind::PpNumber => {
                        let text = sm
                            .span_text(tok.span)
                            .map(|s| kiln_lex::clean(s, tok.kind, opts.trigraphs))
                            .unwrap_or_default();
                        norm_toks.push(NormTok::PpNumber(text));
                    }
                    _ => {
                        let text = sm
                            .span_text(tok.span)
                            .map(|s| kiln_lex::clean(s, tok.kind, opts.trigraphs))
                            .unwrap_or_default();
                        norm_toks.push(NormTok::Other(text));
                    }
                }
                k += 1;
            }
            if !norm_toks.is_empty() {
                norm = Some(NormArmCond::Expr { tokens: norm_toks, deps, has_context_sensitive });
            }

            // Detect exact `#if !defined G` or `#if !defined(G)`.
            if ck == CondKind::If {
                match raw_toks.as_slice() {
                    [t0, t1, t2]
                        if t0.kind == TokKind::Punct(Punct::Exclaim)
                            && t1.kind == TokKind::Identifier(defined_sym)
                            && let TokKind::Identifier(g) = t2.kind =>
                    {
                        not_defined_guard = Some(g);
                    }
                    [t0, t1, t2, t3, t4]
                        if t0.kind == TokKind::Punct(Punct::Exclaim)
                            && t1.kind == TokKind::Identifier(defined_sym)
                            && t2.kind == TokKind::Punct(Punct::LParen)
                            && t4.kind == TokKind::Punct(Punct::RParen)
                            && let TokKind::Identifier(g) = t3.kind =>
                    {
                        not_defined_guard = Some(g);
                    }
                    _ => {}
                }
            }

            // Extract `tested`, `bare_if`, `direct_ft_idents`, and `wrapper_calls`.
            let mut idx = 0usize;
            while idx < raw_toks.len() {
                let TokKind::Identifier(id) = raw_toks[idx].kind else {
                    idx += 1;
                    continue;
                };
                let s = interner.as_str(id);
                if s == "defined" {
                    if let Some(next) = raw_toks.get(idx + 1) {
                        match next.kind {
                            TokKind::Identifier(sym) => {
                                if !tested.contains(&sym) {
                                    tested.push(sym);
                                }
                                idx += 2;
                                continue;
                            }
                            TokKind::Punct(Punct::LParen) => {
                                if let Some(inner) = raw_toks.get(idx + 2)
                                    && let TokKind::Identifier(sym) = inner.kind
                                {
                                    if !tested.contains(&sym) {
                                        tested.push(sym);
                                    }
                                    idx += 3;
                                    continue;
                                }
                                idx += 2;
                                continue;
                            }
                            _ => {}
                        }
                    }
                    idx += 1;
                } else if is_pp_cond_builtin_op(s) {
                    if raw_toks
                        .get(idx + 1)
                        .is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
                    {
                        let mut depth = 1u32;
                        let mut j = idx + 2;
                        let mut idents = Vec::new();
                        while j < raw_toks.len() && depth > 0 {
                            match raw_toks[j].kind {
                                TokKind::Punct(Punct::LParen) => depth += 1,
                                TokKind::Punct(Punct::RParen) => depth -= 1,
                                TokKind::Identifier(inner_sym) => {
                                    if !is_pp_cond_keyword(interner.as_str(inner_sym))
                                        && !idents.contains(&inner_sym)
                                    {
                                        idents.push(inner_sym);
                                    }
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                        if depth == 0 {
                            for sym in idents {
                                if !direct_ft_idents.contains(&sym) {
                                    direct_ft_idents.push(sym);
                                }
                            }
                            idx = j;
                            continue;
                        }
                    }
                    idx += 1;
                } else if !is_pp_cond_keyword(s) {
                    if !bare_if.contains(&id) {
                        bare_if.push(id);
                    }
                    if raw_toks
                        .get(idx + 1)
                        .is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
                    {
                        let mut depth = 1u32;
                        let mut j = idx + 2;
                        let mut commas = 0usize;
                        let mut has_nested_special = false;
                        let mut arg_idents = Vec::new();
                        let start_j = j;
                        while j < raw_toks.len() && depth > 0 {
                            match raw_toks[j].kind {
                                TokKind::Punct(Punct::LParen) => depth += 1,
                                TokKind::Punct(Punct::RParen) => depth -= 1,
                                TokKind::Punct(Punct::Comma) if depth == 1 => commas += 1,
                                TokKind::Identifier(asym) => {
                                    let astr = interner.as_str(asym);
                                    if astr == "defined" || is_pp_cond_builtin_op(astr) {
                                        has_nested_special = true;
                                    } else if !is_pp_cond_keyword(astr)
                                        && !arg_idents.contains(&asym)
                                    {
                                        arg_idents.push(asym);
                                    }
                                }
                                _ => {}
                            }
                            j += 1;
                        }
                        let non_empty = j > start_j + 1;
                        if depth == 0 && !has_nested_special && non_empty {
                            wrapper_calls.push((id, commas + 1, arg_idents));
                            idx = j;
                            continue;
                        }
                    }
                    idx += 1;
                } else {
                    idx += 1;
                }
            }
        }
        CondKind::Else => {
            let t = lexer.next();
            if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
                norm = Some(NormArmCond::Else);
            } else {
                consume_to_eod(lexer, t.kind);
            }
        }
        CondKind::Endif => {
            let t = lexer.next();
            clean_endif = matches!(t.kind, TokKind::Eod | TokKind::Eof);
            consume_to_eod(lexer, t.kind);
        }
    }

    let clean = clean_endif || norm.is_some();
    CondDirectiveScan {
        expression,
        tested,
        bare_if,
        all_idents,
        not_defined_guard,
        direct_ft_idents,
        wrapper_calls,
        norm,
        clean,
    }
}

fn update_pass1_cond_stack(
    pp: &PpRecord,
    cix: CondIx,
    ck: CondKind,
    stack: &mut Vec<Pass1CondFrame>,
) {
    match ck {
        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
            let is_guard = pp.cond(cix).is_guard();
            stack.push(Pass1CondFrame { chain: cix, cur_arm: cix, is_guard });
        }
        CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
            if let Some(top) = stack.last_mut() {
                top.cur_arm = cix;
            }
        }
        CondKind::Endif => {
            let _ = stack.pop();
        }
    }
}

fn parse_cond_kind(kw: &str) -> Option<CondKind> {
    match kw {
        "if" => Some(CondKind::If),
        "ifdef" => Some(CondKind::Ifdef),
        "ifndef" => Some(CondKind::Ifndef),
        "elif" => Some(CondKind::Elif),
        "elifdef" => Some(CondKind::Elifdef),
        "elifndef" => Some(CondKind::Elifndef),
        "else" => Some(CondKind::Else),
        "endif" => Some(CondKind::Endif),
        _ => None,
    }
}

fn drain_lex_errors(lexer: &mut Lexer<'_>, events: &mut Vec<ScanEvent>) {
    for diag in lexer.take_diagnostics() {
        if diag.kind.severity() == LexSeverity::Error {
            events.push(ScanEvent::LexError { at: diag.span.lo });
        }
    }
}

fn consume_to_eod(lexer: &mut Lexer<'_>, last: TokKind) {
    if matches!(last, TokKind::Eod | TokKind::Eof) {
        return;
    }
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
    }
}

fn scan_include_operand(
    sm: &SourceManager,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
) -> (bool, Vec<Symbol>, Option<(String, bool)>) {
    lexer.set_mode(LexMode::HeaderName);
    let first = lexer.next();
    lexer.set_mode(LexMode::Normal);
    if matches!(first.kind, TokKind::Eod | TokKind::Eof) {
        return (false, Vec::new(), None);
    }
    if first.kind == TokKind::HeaderName {
        let trailing = lexer.next();
        let clean_eod = matches!(trailing.kind, TokKind::Eod | TokKind::Eof);
        if !clean_eod {
            consume_to_eod(lexer, trailing.kind);
        }
        let parsed = clean_eod.then(|| sm.span_text(first.span)).flatten().and_then(|raw| {
            let cleaned = kiln_lex::clean(raw, first.kind, opts.trigraphs);
            if cleaned.len() >= 3 && cleaned.starts_with('<') && cleaned.ends_with('>') {
                Some((cleaned[1..cleaned.len() - 1].to_owned(), true))
            } else if cleaned.len() >= 3 && cleaned.starts_with('"') && cleaned.ends_with('"') {
                Some((cleaned[1..cleaned.len() - 1].to_owned(), false))
            } else {
                None
            }
        });
        return (true, Vec::new(), parsed);
    }
    let mut idents = Vec::new();
    let mut cur = first;
    loop {
        if let TokKind::Identifier(sym) = cur.kind {
            idents.push(sym);
        }
        if matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        cur = lexer.next();
    }
    (false, idents, None)
}

/// Lightweight token kind used for Rule B & Rule P analysis on a `#define` body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BodyTok {
    Ident(Symbol),
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    PpNumber,
    PlusMinus,
    CharOrStringLit,
    HashHash,
    Other,
}

/// Extracted Rule-B / Rule-P / Rule-1 / A1 facts for a single `#define` body.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone)]
struct ParsedBody {
    func_like: bool,
    is_empty: bool,
    breaks_b1: bool,
    breaks_b2: bool,
    paren_unbalanced: bool,
    bracket_unbalanced: bool,
    has_scope_keyword: bool,
    has_type_head_keyword: bool,
    cc: bool,
    has_paste: bool,
    paste_lhs_params: u64,
    paste_lhs_all: bool,
    unclosable_paste: bool,
    spelled_defined: bool,
    body_refs: Vec<Symbol>,
    paren_refs: Vec<Symbol>,
    paste_refs: Vec<PasteRef>,
    pragma_targets: Vec<Symbol>,
}

/// Parses the parameter list (if any) of a `#define` after the macro name.
/// Returns `None` if a function-like parameter list is unclosed.
struct ParsedParams {
    func_like: bool,
    variadic: bool,
    variadic_param: Option<Symbol>,
    params: Vec<Symbol>,
    first_body_tok: Token,
}

fn parse_define_params(lexer: &mut Lexer<'_>, interner: &Interner) -> Option<ParsedParams> {
    let cur = lexer.next();
    if cur.kind != TokKind::Punct(Punct::LParen) || cur.flags.contains(TokFlags::LEADING_SPACE) {
        return Some(ParsedParams {
            func_like: false,
            variadic: false,
            variadic_param: None,
            params: Vec::new(),
            first_body_tok: cur,
        });
    }
    let mut params = Vec::new();
    let mut variadic = false;
    let mut variadic_param = None;
    let mut last_ident = None;
    let mut closed = false;
    loop {
        let p = lexer.next();
        match p.kind {
            TokKind::Punct(Punct::RParen) => {
                closed = true;
                break;
            }
            TokKind::Identifier(psym) => {
                params.push(psym);
                last_ident = Some(psym);
            }
            TokKind::Punct(Punct::Ellipsis) => {
                variadic = true;
                variadic_param = Some(last_ident.unwrap_or_else(|| interner.intern("__VA_ARGS__")));
            }
            TokKind::Punct(Punct::Comma) => {
                last_ident = None;
            }
            TokKind::Eod | TokKind::Eof => break,
            _ => last_ident = None,
        }
    }
    if !closed {
        return None;
    }
    Some(ParsedParams {
        func_like: true,
        variadic,
        variadic_param,
        params,
        first_body_tok: lexer.next(),
    })
}

/// Runs Rule B (single bracket stack, with `__VA_OPT__(`..`)` nested on its own)
/// and Rule P over a `#define` replacement list.
#[allow(clippy::too_many_lines)]
fn analyze_define_body(
    interner: &Interner,
    body: &[BodyTok],
    params: &[Symbol],
    variadic_param: Option<Symbol>,
    func_like: bool,
    pragma_targets: Vec<Symbol>,
) -> ParsedBody {
    let va_opt_sym = interner.intern("__VA_OPT__");
    let defined_sym = interner.intern("defined");

    let mut stack: Vec<BracketFrame> = Vec::new();
    let mut bracket_depths: Vec<usize> = Vec::new();
    let mut paren_only_depth = 0u32;
    let mut paren_unbalanced = false;
    let mut bracket_unbalanced = false;
    let mut has_scope_keyword = false;
    let mut has_type_head_keyword = false;
    let mut breaks_b1 = false;
    let mut breaks_b2 = false;
    let mut cc = false;
    let mut has_paste = false;
    let mut paste_lhs_params = 0u64;
    let mut paste_lhs_all = false;
    let mut unclosable_paste = false;
    let mut spelled_defined = false;
    let mut body_refs: Vec<Symbol> = Vec::new();
    let mut paren_refs: Vec<Symbol> = Vec::new();
    let mut paste_refs: Vec<PasteRef> = Vec::new();

    let mut k = 0usize;
    while k < body.len() {
        // `__VA_OPT__(` must nest on its own; its parens are not a group for
        // exposed/bare/counted.
        if let [BodyTok::Ident(id), BodyTok::LParen, ..] = &body[k..]
            && *id == va_opt_sym
        {
            stack.push(BracketFrame::VaOpt);
            paren_only_depth += 1;
            k += 2;
            continue;
        }
        match body[k] {
            BodyTok::LBrace => stack.push(BracketFrame::Brace),
            BodyTok::RBrace => {
                if bracket_depths.last().is_some_and(|&d| d == stack.len()) {
                    bracket_unbalanced = true;
                }
                if stack.pop() != Some(BracketFrame::Brace) {
                    breaks_b1 = true;
                }
            }
            BodyTok::LParen => {
                stack.push(BracketFrame::Paren { counted: true });
                paren_only_depth += 1;
            }
            BodyTok::RParen => {
                if bracket_depths.last().is_some_and(|&d| d == stack.len()) {
                    bracket_unbalanced = true;
                }
                if paren_only_depth == 0 {
                    paren_unbalanced = true;
                } else {
                    paren_only_depth -= 1;
                }
                match stack.pop() {
                    Some(BracketFrame::Paren { .. } | BracketFrame::VaOpt) => {}
                    _ => breaks_b1 = true,
                }
            }
            BodyTok::LBracket => {
                bracket_depths.push(stack.len());
            }
            BodyTok::RBracket => {
                if bracket_depths.pop() != Some(stack.len()) {
                    bracket_unbalanced = true;
                }
            }
            BodyTok::Comma => {
                if is_exposed(&stack) {
                    cc = true;
                }
                if in_counted_group(&stack) && is_bare(&stack) {
                    breaks_b2 = true;
                }
            }
            BodyTok::HashHash => {
                has_paste = true;
                // Rule P: inspect the LHS operand of `##`.
                // A `pp-number` LHS always yields a `pp-number` (or is
                // ill-formed under A1); a parameter LHS records its parameter
                // index so callers must supply a `pp-number`; any non-parameter
                // identifier or other token makes the paste unclosable.
                if k > 0 && k + 1 < body.len() {
                    match body[k - 1] {
                        BodyTok::PpNumber => {}
                        BodyTok::Ident(lhs) => {
                            if let Some(pos) = params.iter().position(|&p| p == lhs) {
                                if variadic_param == Some(lhs) || pos >= 64 {
                                    paste_lhs_all = true;
                                } else {
                                    paste_lhs_params |= 1u64 << pos;
                                }
                            } else if variadic_param == Some(lhs) {
                                paste_lhs_all = true;
                            } else {
                                unclosable_paste = true;
                            }
                        }
                        _ => {
                            unclosable_paste = true;
                        }
                    }
                }
            }
            BodyTok::Ident(sym) => {
                let is_variadic = variadic_param == Some(sym);
                if is_variadic {
                    if is_exposed(&stack) {
                        cc = true;
                    }
                    if in_counted_group(&stack) && is_bare(&stack) {
                        breaks_b2 = true;
                    }
                } else if !params.contains(&sym) {
                    if sym == defined_sym {
                        spelled_defined = true;
                    }
                    if is_scope_keyword(interner.as_str(sym)) {
                        has_scope_keyword = true;
                    }
                    if is_type_head_keyword(interner.as_str(sym)) {
                        has_type_head_keyword = true;
                    }
                    if !body_refs.contains(&sym) {
                        body_refs.push(sym);
                    }
                    if in_counted_group(&stack) && !paren_refs.contains(&sym) {
                        paren_refs.push(sym);
                    }
                    let pr = classify_body_paste_ref(sym, body, k + 1, params, variadic_param);
                    if !paste_refs.contains(&pr) {
                        paste_refs.push(pr);
                    }
                }
            }
            BodyTok::PpNumber | BodyTok::PlusMinus | BodyTok::CharOrStringLit | BodyTok::Other => {}
        }
        k += 1;
    }

    if !stack.is_empty() {
        breaks_b1 = true;
    }
    if paren_only_depth != 0 {
        paren_unbalanced = true;
    }
    if !bracket_depths.is_empty() {
        bracket_unbalanced = true;
    }

    ParsedBody {
        func_like,
        is_empty: body.is_empty(),
        breaks_b1,
        breaks_b2,
        paren_unbalanced,
        bracket_unbalanced,
        has_scope_keyword,
        has_type_head_keyword,
        cc,
        has_paste,
        paste_lhs_params,
        paste_lhs_all,
        unclosable_paste,
        spelled_defined,
        body_refs,
        paren_refs,
        paste_refs,
        pragma_targets,
    }
}

/// Classifies one top-level comma piece passed in a body call for Rule P.
fn classify_body_paste_arg(
    piece: &[BodyTok],
    params: &[Symbol],
    variadic_param: Option<Symbol>,
) -> PasteArgKind {
    if piece.is_empty() {
        return PasteArgKind::Other;
    }
    // Single parameter `p`, optional `+/-` prefix before `p`, or `p ## ident/num`
    // (as in clang's `__uint_c(v, suffix) __int_c_join(v##U, suffix)`).
    if let [BodyTok::Ident(sym)] = piece
        && variadic_param != Some(*sym)
        && let Some(pos) = params.iter().position(|&p| p == *sym)
        && let Ok(p) = u8::try_from(pos)
    {
        return PasteArgKind::Param(p);
    }
    if let [BodyTok::Ident(sym), BodyTok::HashHash, rhs] = piece
        && matches!(rhs, BodyTok::Ident(_) | BodyTok::PpNumber)
        && variadic_param != Some(*sym)
        && let Some(pos) = params.iter().position(|&p| p == *sym)
        && let Ok(p) = u8::try_from(pos)
    {
        return PasteArgKind::Param(p);
    }
    // Non-empty `+/-` + `pp-number` ending in a `pp-number`.
    if piece.iter().all(|t| matches!(t, BodyTok::PpNumber | BodyTok::PlusMinus))
        && matches!(piece.last(), Some(BodyTok::PpNumber))
    {
        return PasteArgKind::EndsPpNumber;
    }
    // Non-empty RHS-safe sequence (identifiers, literals, `+/-`).
    if piece.iter().all(|t| {
        matches!(
            t,
            BodyTok::Ident(_) | BodyTok::PpNumber | BodyTok::PlusMinus | BodyTok::CharOrStringLit
        )
    }) {
        return PasteArgKind::RhsSafeIdent;
    }
    PasteArgKind::Other
}

/// Classifies a non-parameter identifier reference inside a `#define` body
/// (user or platform) for Rule P.
fn classify_body_paste_ref(
    target: Symbol,
    body: &[BodyTok],
    mut idx: usize,
    params: &[Symbol],
    variadic_param: Option<Symbol>,
) -> PasteRef {
    if !matches!(body.get(idx), Some(BodyTok::LParen)) {
        return PasteRef::Bare { target };
    }
    idx += 1;
    let mut depth = 1u32;
    let mut args: Vec<PasteArgKind> = Vec::new();
    let mut piece_start = idx;
    let mut closed = false;
    while idx < body.len() && depth > 0 {
        match body[idx] {
            BodyTok::LParen => depth += 1,
            BodyTok::RParen => {
                depth -= 1;
                if depth == 0 {
                    args.push(classify_body_paste_arg(
                        &body[piece_start..idx],
                        params,
                        variadic_param,
                    ));
                    closed = true;
                }
            }
            BodyTok::Comma if depth == 1 => {
                args.push(classify_body_paste_arg(&body[piece_start..idx], params, variadic_param));
                piece_start = idx + 1;
            }
            _ => {}
        }
        idx += 1;
    }
    let extra_groups = !closed || matches!(body.get(idx), Some(BodyTok::LParen));
    PasteRef::Call { target, args, extra_groups }
}

fn tok_to_body_tok(kind: TokKind) -> BodyTok {
    match kind {
        TokKind::Identifier(sym) => BodyTok::Ident(sym),
        TokKind::Punct(Punct::LParen) => BodyTok::LParen,
        TokKind::Punct(Punct::RParen) => BodyTok::RParen,
        TokKind::Punct(Punct::LBrace) => BodyTok::LBrace,
        TokKind::Punct(Punct::RBrace) => BodyTok::RBrace,
        TokKind::Punct(Punct::LSquare) => BodyTok::LBracket,
        TokKind::Punct(Punct::RSquare) => BodyTok::RBracket,
        TokKind::Punct(Punct::Comma) => BodyTok::Comma,
        TokKind::Punct(Punct::HashHash) => BodyTok::HashHash,
        TokKind::PpNumber => BodyTok::PpNumber,
        TokKind::Punct(Punct::Plus | Punct::Minus) => BodyTok::PlusMinus,
        TokKind::CharLit(_) | TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
            BodyTok::CharOrStringLit
        }
        _ => BodyTok::Other,
    }
}

/// Parses a `#define` line in user text (or `<command line>`) into `NameTable`.
/// Returns `Some(name)` on a well-formed directive, `None` otherwise.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn parse_user_define_into_table(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    cmdline: bool,
    in_prefix: bool,
    unstable_def: bool,
    witness: Option<CondWitness>,
    def_site: Option<DefineSiteInfo>,
    def_phys: Option<(FileId, u32)>,
    a6_prov: &MacroA6Provenance<'_>,
) -> Option<Symbol> {
    let name_tok = lexer.next();
    let TokKind::Identifier(name) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return None;
    };
    let Some(pparams) = parse_define_params(lexer, interner) else {
        table.mark_unstable(name, witness);
        let entry = table.entries.entry(name).or_default();
        entry.disqualified_for_local_bracket = true;
        entry.multiple_def_sites = true;
        entry.single_def_site = None;
        return None;
    };

    let mut tokens: Vec<CanonTok> = Vec::new();
    let mut body: Vec<BodyTok> = Vec::new();
    let mut pragma_targets: Vec<Symbol> = Vec::new();
    let mut atoms = Vec::new();
    let mut spans = Vec::new();
    let mut cur = pparams.first_body_tok;

    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
        atoms.push(cond_reach::Atom::read(sm, interner, cur));
        if table.a7.is_some() {
            spans.push(cur.span);
        }
        body.push(tok_to_body_tok(cur.kind));
        match cur.kind {
            TokKind::Identifier(sym) => {
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    table.mark_all_unstable(witness);
                }
                tokens.push(CanonTok::Ident(sym));
            }
            TokKind::Punct(p) => {
                tokens.push(CanonTok::Punct(p));
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                inspect_string_for_pragma_macro(
                    sm,
                    interner,
                    cur,
                    opts,
                    table,
                    witness,
                    Some(&mut pragma_targets),
                );
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
            TokKind::PpNumber => {
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::PpNumber(text));
            }
            _ => {
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
        }
        cur = lexer.next();
    }

    let parsed = analyze_define_body(
        interner,
        &body,
        &pparams.params,
        pparams.variadic_param,
        pparams.func_like,
        pragma_targets,
    );
    table.record_paste_body(sm, name, &pparams, atoms.clone(), &spans, in_prefix, a6_prov);
    // A -D replacement can supply a callee, alias or paste operand.
    // Its tokens participate in reach, but it cannot bind the name in C'.
    let hash = def_site.as_ref().filter(|_| !cmdline && !in_prefix).map(|site| site.1);
    table.reach.user(name, &pparams, atoms, hash);
    let canon = CanonDef {
        func_like: pparams.func_like,
        variadic: pparams.variadic,
        params: pparams.params,
        tokens,
    };
    table.record_user_define(
        interner,
        name,
        canon,
        parsed,
        cmdline,
        in_prefix,
        unstable_def,
        witness,
        def_site,
        def_phys,
        a6_prov,
    );
    Some(name)
}

/// Parses a `#define` line in platform text, retaining paste operands
/// for tests written in user files.
fn parse_platform_define_into_table(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    origin: cond_reach::Platform,
) {
    let name_tok = lexer.next();
    let TokKind::Identifier(name) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return;
    };
    let Some(pparams) = parse_define_params(lexer, interner) else {
        return;
    };

    let mut body: Vec<BodyTok> = Vec::new();
    let mut atoms = Vec::new();
    let mut cur = pparams.first_body_tok;
    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
        check_platform_pragma_literal(sm, interner, cur, opts, table);
        atoms.push(cond_reach::Atom::read(sm, interner, cur));
        body.push(tok_to_body_tok(cur.kind));
        cur = lexer.next();
    }

    let parsed = analyze_define_body(
        interner,
        &body,
        &pparams.params,
        pparams.variadic_param,
        pparams.func_like,
        Vec::new(),
    );
    if interner.as_str(name) == "__attribute__"
        && !(pparams.func_like && !pparams.variadic && pparams.params.len() == 1 && parsed.is_empty)
    {
        table.opaque_platform_attribute = true;
    }
    if table.a7.is_some() {
        if let Some(live) = &mut table.observed {
            live.paste_defs.define(name, &pparams, atoms.clone(), false);
        }
        table.paste_defs.define(name, &pparams, atoms.clone(), false);
    }
    table.reach.platform(name, &pparams, atoms, origin);
    table.record_platform_define(name, parsed);
}

/// A platform macro can carry a `_Pragma` payload. Invalidate only the
/// named binding, without changing the scope rules for system-header text.
fn check_platform_pragma_literal(
    sm: &SourceManager,
    interner: &Interner,
    tok: Token,
    opts: LexOptions,
    table: &mut NameTable,
) {
    if matches!(tok.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_))
        && let Some(payload) = decode_simple_string_literal(sm, tok, opts)
        && let Some(name) = parse_pragma_string_macro_name(&payload)
    {
        table.reach.invalidate(interner.intern(&name));
    }
}

/// Scans a `#pragma` line (after `pragma`). Updates `NameTable` for
/// `push_macro`/`pop_macro` and returns `(is_inert, is_once)`.
fn scan_pragma_directive(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
) -> (bool, bool) {
    let mut toks: Vec<Token> = Vec::new();
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        toks.push(t);
    }
    let Some(first) = toks.first() else {
        return (true, false); // empty `#pragma`
    };
    let TokKind::Identifier(first_id) = first.kind else {
        return (false, false);
    };
    let first_str = interner.as_str(first_id);
    if matches!(first_str, "push_macro" | "pop_macro") {
        let parsed = parse_pragma_macro_tokens(sm, &toks[1..], opts);
        if let Some(name) = parsed {
            let sym = interner.intern(&name);
            table.mark_pragma_macro(sym, witness);
        } else {
            table.mark_all_unstable(witness);
        }
        return (true, false);
    }

    for &t in &toks[1..] {
        if let TokKind::Identifier(id) = t.kind
            && matches!(interner.as_str(id), "push_macro" | "pop_macro")
        {
            table.mark_all_unstable(witness);
        } else if matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            inspect_string_for_pragma_macro(sm, interner, t, opts, table, witness, None);
        }
    }

    let second_str = toks.get(1).and_then(|t| match t.kind {
        TokKind::Identifier(id) => Some(interner.as_str(id)),
        _ => None,
    });
    (is_known_scope_free_pragma(first_str, second_str), first_str == "once")
}

fn is_known_scope_free_pragma(first: &str, second: Option<&str>) -> bool {
    match first {
        "once" | "warning" | "diagnostic" | "pack" | "message" | "region" | "endregion"
        | "comment" | "STDC" | "ident" | "mark" | "hdrstop" | "system_header" | "intrinsic"
        | "function" | "optimize" | "section" | "init_seg" | "data_seg" | "code_seg"
        | "const_seg" | "bss_seg" | "vtordisp" | "float_control" | "fp_contract"
        | "fenv_access" | "include_alias" | "detect_mismatch" | "deprecated" | "unroll"
        | "nounroll" | "ivdep" => true,
        "GCC" => matches!(
            second,
            Some(
                "diagnostic"
                    | "warning"
                    | "error"
                    | "system_header"
                    | "dependency"
                    | "poison"
                    | "ivdep"
                    | "unroll"
                    | "novector"
                    | "optimize"
                    | "target"
            )
        ),
        "clang" => matches!(
            second,
            Some(
                "diagnostic"
                    | "loop"
                    | "fp"
                    | "optimize"
                    | "section"
                    | "builtin"
                    | "final"
                    | "deprecated"
                    | "denormal_fpenv"
                    | "system_header"
            )
        ),
        _ => false,
    }
}

/// Parses `( "NAME" )` after `#pragma push_macro` / `#pragma pop_macro`.
fn parse_pragma_macro_tokens(
    sm: &SourceManager,
    rest: &[Token],
    opts: LexOptions,
) -> Option<String> {
    if rest.len() < 3 {
        return None;
    }
    if rest.first()?.kind != TokKind::Punct(Punct::LParen)
        || rest.last()?.kind != TokKind::Punct(Punct::RParen)
    {
        return None;
    }
    let mut name = String::new();
    for &t in &rest[1..rest.len() - 1] {
        if !matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            return None;
        }
        let s = decode_simple_string_literal(sm, t, opts)?;
        name.push_str(&s);
    }
    (!name.is_empty()).then_some(name)
}

/// Inspects a string or raw-string literal for `push_macro`/`pop_macro`
/// (e.g. `_Pragma("pop_macro(\"FOO\")")`).
fn inspect_string_for_pragma_macro(
    sm: &SourceManager,
    interner: &Interner,
    tok: Token,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
    out_targets: Option<&mut Vec<Symbol>>,
) {
    let Some(raw) = sm.span_text(tok.span) else { return };
    let maybe_macro = raw.contains("macro")
        || raw.contains("\\x")
        || raw.contains("\\u")
        || raw.contains("\\U")
        || raw.contains("\\0")
        || raw.contains("\\1")
        || (raw.contains("push") && raw.contains('\\'))
        || (raw.contains("pop") && raw.contains('\\'));
    if !maybe_macro {
        return;
    }
    let Some(decoded) = decode_simple_string_literal(sm, tok, opts) else {
        if raw.contains("push") || raw.contains("pop") || raw.contains("macro") {
            table.mark_all_unstable(witness);
        }
        return;
    };
    if !decoded.contains("push_macro") && !decoded.contains("pop_macro") {
        return;
    }
    if let Some(name) = parse_pragma_string_macro_name(&decoded) {
        let sym = interner.intern(&name);
        table.mark_pragma_macro(sym, witness);
        if let Some(targets) = out_targets
            && !targets.contains(&sym)
        {
            targets.push(sym);
        }
    } else {
        table.mark_all_unstable(witness);
    }
}

/// Returns true iff a decoded `_Pragma(...)` string is one of the strictly
/// allowlisted scope-free diagnostic pragmas (WP-5275):
/// - `clang diagnostic push` / `pop`
/// - `clang diagnostic ignored|warning|error "..."`
/// - `GCC diagnostic push` / `pop`
/// - `GCC diagnostic ignored|warning|error "..."`
///
/// Rejects `push_macro`, `pop_macro`, `once`, or any unrecognized pragma.
fn is_known_diagnostic_u_pragma_decoded(decoded: &str) -> bool {
    fn next_word(src: &str) -> (&str, &str) {
        let s = src.trim_start();
        let end =
            s.bytes().position(|b| !(b.is_ascii_alphanumeric() || b == b'_')).unwrap_or(s.len());
        (&s[..end], &s[end..])
    }
    let (vendor, rest) = next_word(decoded);
    if !matches!(vendor, "clang" | "GCC") {
        return false;
    }
    if !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let (diag, rest) = next_word(rest);
    if diag != "diagnostic" || !rest.starts_with(char::is_whitespace) {
        return false;
    }
    let (action, rest) = next_word(rest);
    match action {
        "push" | "pop" => rest.trim().is_empty(),
        "ignored" | "warning" | "error" => {
            if !rest.starts_with(char::is_whitespace) {
                return false;
            }
            let tail = rest.trim();
            let Some(after_open) = tail.strip_prefix('"') else {
                return false;
            };
            let mut chars = after_open.chars();
            let mut inner = String::new();
            let mut closed = false;
            while let Some(c) = chars.next() {
                if c == '"' {
                    closed = true;
                    break;
                }
                if c == '\\' {
                    inner.push(c);
                    let Some(esc) = chars.next() else {
                        return false;
                    };
                    inner.push(esc);
                } else {
                    inner.push(c);
                }
            }
            closed && chars.as_str().trim().is_empty() && unescape_c_string(&inner).is_some()
        }
        _ => false,
    }
}

/// Decodes a cleaned string or raw-string literal (as stored in `CanonTok::Other`).
fn decode_cleaned_string_literal(cleaned: &str) -> Option<String> {
    let quote = cleaned.find('"')?;
    let prefix = &cleaned[..quote];
    if prefix.ends_with('R') {
        let after_quote = &cleaned[quote + 1..];
        let open_paren = after_quote.find('(')?;
        let delim = &after_quote[..open_paren];
        let close_pat = format!("){delim}\"");
        let body_and_rest = &after_quote[open_paren + 1..];
        let close_pos = body_and_rest.rfind(&close_pat)?;
        Some(body_and_rest[..close_pos].to_owned())
    } else {
        let last_q = cleaned.rfind('"')?;
        if last_q <= quote {
            return None;
        }
        unescape_c_string(&cleaned[quote + 1..last_q])
    }
}

/// Decodes a C++ string literal or raw-string literal to its character payload.
fn decode_simple_string_literal(
    sm: &SourceManager,
    tok: Token,
    opts: LexOptions,
) -> Option<String> {
    let raw = sm.span_text(tok.span)?;
    let cleaned = kiln_lex::clean(raw, tok.kind, opts.trigraphs);
    match tok.kind {
        TokKind::RawStringLit(_) | TokKind::StringLit(_) => decode_cleaned_string_literal(&cleaned),
        _ => None,
    }
}

/// Minimal C/C++ string escape decoder sufficient for `_Pragma` / `#pragma` strings.
fn unescape_c_string(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let esc = chars.next()?;
        match esc {
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '\\' => out.push('\\'),
            '?' => out.push('?'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0B'),
            'f' => out.push('\x0C'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'x' => {
                let mut val = 0u32;
                let mut any = false;
                while let Some(&h) = chars.peek() {
                    let Some(d) = h.to_digit(16) else { break };
                    any = true;
                    val = val.checked_mul(16)?.checked_add(d)?;
                    chars.next();
                }
                if !any {
                    return None;
                }
                out.push(char::from_u32(val)?);
            }
            '0'..='7' => {
                let mut val = esc.to_digit(8)?;
                for _ in 0..2 {
                    if let Some(&o) = chars.peek()
                        && let Some(d) = o.to_digit(8)
                    {
                        val = val * 8 + d;
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push(char::from_u32(val)?);
            }
            'u' | 'U' => {
                let n = if esc == 'u' { 4 } else { 8 };
                let mut val = 0u32;
                for _ in 0..n {
                    val = val * 16 + chars.next()?.to_digit(16)?;
                }
                out.push(char::from_u32(val)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Parses a `_Pragma` payload of the form `push_macro("NAME")` or
/// `pop_macro("NAME")` (ignoring surrounding whitespace). Returns `None` for
/// any other form so the caller fails closed (`all_unstable = true`).
fn parse_pragma_string_macro_name(decoded: &str) -> Option<String> {
    let s = decoded.trim();
    let rest = s.strip_prefix("push_macro").or_else(|| s.strip_prefix("pop_macro"))?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut inner = String::new();
    let mut chars = rest.chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            closed = true;
            break;
        }
        if c == '\\' {
            inner.push(c);
            inner.push(chars.next()?);
        } else {
            inner.push(c);
        }
    }
    if !closed {
        return None;
    }
    let tail = chars.as_str().trim_start();
    let tail = tail.strip_prefix(')')?.trim();
    if !tail.is_empty() {
        return None;
    }
    let name = unescape_c_string(&inner)?;
    (!name.is_empty()).then_some(name)
}

/// Pending opening half of a Rule 3 paired identical-condition chain or paired
/// linkage/scope macro within one enclosing conditional context (WP-5274).
enum PendingPair {
    Chain {
        opens_skipped_scope: bool,
        hazard_idx: Option<usize>,
        witness: CondWitness,
        arms: Vec<ChainArmSummary>,
        deps: FxHashSet<Symbol>,
        between_brace_depth: i32,
        between_brace_min: i32,
        between_tainted: bool,
        live_brace_delta: bool,
    },
    Macro {
        hazard_idx: Option<usize>,
        witness: Option<CondWitness>,
        sig: PairedMacroSig,
        between_brace_depth: i32,
        between_brace_min: i32,
        between_tainted: bool,
    },
}

impl PendingPair {
    fn add_braces(&mut self, delta: i32, min_delta: i32) {
        match self {
            Self::Chain { between_brace_depth, between_brace_min, .. }
            | Self::Macro { between_brace_depth, between_brace_min, .. } => {
                *between_brace_min = (*between_brace_min).min(*between_brace_depth + min_delta);
                *between_brace_depth += delta;
            }
        }
    }

    fn taint(&mut self) {
        match self {
            Self::Chain { between_tainted, .. } | Self::Macro { between_tainted, .. } => {
                *between_tainted = true;
            }
        }
    }

    fn note_macro_op(&mut self, sym: Symbol) {
        match self {
            Self::Chain { deps, between_tainted, .. } => {
                if deps.contains(&sym) {
                    *between_tainted = true;
                }
            }
            Self::Macro { sig, between_tainted, .. } => {
                if sig.paired_syms.contains(&sym) {
                    *between_tainted = true;
                }
            }
        }
    }

    fn note_sys_include(&mut self, table: &NameTable, cxx_sym: Symbol) {
        if let Self::Chain { deps, between_tainted, .. } = self
            && deps
                .iter()
                .any(|&d| d != cxx_sym && table.entries.get(&d).is_some_and(|e| e.platform_def))
        {
            *between_tainted = true;
        }
    }

    fn note_guard_skipped_include(&mut self, table: &NameTable) {
        if let Self::Chain { deps, between_tainted, .. } = self
            && deps
                .iter()
                .any(|&d| table.entries.get(&d).is_some_and(|e| e.user_def || e.has_undef))
        {
            *between_tainted = true;
        }
    }
}

/// Per-frame conditional state maintained during Pass 2.
#[allow(clippy::struct_excessive_bools)]
struct CondFrame {
    /// Raw skipped braces unmatched inside the current arm. True only
    /// for a direct namespace or language-linkage opener.
    skipped_scopes: Vec<bool>,
    chain: CondIx,
    cur_arm: CondIx,
    chain_lo: Loc,
    is_guard: bool,
    arm_is_live: bool,
    cur_cond: Option<NormArmCond>,
    brace_depth: i32,
    brace_min: i32,
    paren_depth: i32,
    bracket_depth: i32,
    arm_paren_or_bracket_bad: bool,
    arm_has_non_block_head_kw: bool,
    used_live_fixed_macro: bool,
    arm_non_inert_witness: Option<(CondWitness, HazardCause)>,
    arm_non_inert_a5_witness: Option<(CondWitness, HazardCause)>,
    arm_a5_deps: A5Deps,
    /// A5 deps from the LIVE arm only (for A5+A6 composition, WP-5282).
    arm_live_a5_deps: A5Deps,
    arm_has_lex_error: bool,
    arm_impossible_unresolvable: bool,
    arm_undef_only: ArmUndefState,
    /// True iff this arm is live and suffered a hard live-arm hazard that A6
    /// must NEVER waive (live lex error, live failed `#include`, live non-inert
    /// directive, live non-A6-waivable child/inner-chain/macro hazard).
    arm_live_hard_hazard: bool,
    /// True iff this arm is live and opened/closed braces (or contained a live
    /// inner chain/macro that did), so EVERY non-live arm of this chain
    /// (including implicit `#else`) must be waived under A6.
    arm_live_brace_delta: bool,
    /// A6 deps collected inside this arm (skipped `#include`s in a non-live
    /// arm, or A6-waivable inner chains/children/macros inside a live arm).
    arm_a6_deps: A6Deps,
    non_inert_witness: Option<(CondWitness, HazardCause)>,
    non_inert_a5_witness: Option<(CondWitness, HazardCause)>,
    chain_a5_deps: A5Deps,
    chain_live_a5_deps: A5Deps,
    chain_live_hard_hazard: bool,
    chain_live_needs_all_non_live: bool,
    chain_a6_deps: A6Deps,
    /// Non-live arms of this chain that broke declaration-boundary state (for
    /// `live_boundary_a6_deps` when `!at_boundary && live_at_boundary`).
    chain_boundary_a6_deps: A6Deps,
    entry_boundary: bool,
    entry_live_boundary: bool,
    entry_live_boundary_a6_deps: A6Deps,
    live_arm_end_boundary: Option<(bool, A6Deps)>,
    all_arms_boundary: bool,
    has_else: bool,
    chain_arms: Vec<ChainArmSummary>,
    chain_macro_ops: Vec<Symbol>,
    chain_defined_syms: FxHashSet<Symbol>,
    chain_opaque_macro_effect: bool,
    pending_pairs: Vec<PendingPair>,
    pending_equal_deltas: Vec<PendingEqualDelta>,
    known_undef: FxHashSet<Symbol>,
}

/// Returns the `pending_pairs` stack of the innermost enclosing non-guard
/// conditional frame, or `top_pending_pairs` if outside all non-guard frames.
fn current_pending_pairs<'a>(
    cond_stack: &'a mut [CondFrame],
    top_pending_pairs: &'a mut Vec<PendingPair>,
) -> &'a mut Vec<PendingPair> {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        &mut frame.pending_pairs
    } else {
        top_pending_pairs
    }
}

/// Returns the `pending_equal_deltas` stack of the innermost enclosing
/// non-guard conditional frame, or `top_pending_equal_deltas` if outside all
/// non-guard frames.
fn current_pending_equal_deltas<'a>(
    cond_stack: &'a mut [CondFrame],
    top_pending_equal_deltas: &'a mut Vec<PendingEqualDelta>,
) -> &'a mut Vec<PendingEqualDelta> {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        &mut frame.pending_equal_deltas
    } else {
        top_pending_equal_deltas
    }
}

/// Returns true iff every `#define` site in `def_sites` strictly precedes
/// `(use_base, use_loc)` in TU order.
fn all_defs_precede_use(
    sm: &SourceManager,
    index: &PlacementIndex,
    prefix_order: &[Loc],
    def_sites: &[(Loc, Loc)],
    use_base: Loc,
    use_loc: Loc,
) -> bool {
    let use_path = tu_path(sm, index, use_base, use_loc);
    def_sites.iter().all(|&(dbase, dhash)| {
        if dbase == use_base {
            dhash < use_loc
        } else {
            let dp = tu_path(sm, index, dbase, dhash);
            tu_cmp_paths_order(prefix_order, &dp, &use_path) == std::cmp::Ordering::Less
        }
    })
}

/// Only file-spelled declaration bodies supply running-text boundaries.
/// A closing brace in an initializer or a lambda expression does not end
/// its declaration. Skipped text without a parsed body has no such proof.
/// Keep the two edges separate: adjacent tokens can share an endpoint.
#[derive(Default)]
struct DeclarationBraces {
    opens: FxHashSet<Loc>,
    closes: FxHashSet<Loc>,
    a6_opens: FxHashMap<Loc, A6Deps>,
    a6_closes: FxHashMap<Loc, A6Deps>,
}

impl DeclarationBraces {
    /// The declaration extent can start its body at a ctor-initializer
    /// colon or a function-try-block's `try`. Only the actual compound
    /// statement supplies the opening edge ([dcl.fct.def.general]).
    /// Return that edge and the opening brace through which the head
    /// must stay stable. A function-try-block ends in its final handler,
    /// whose head can change independently of the try block ([except.pre]).
    fn function_open(ast: &Ast, d: DeclId) -> Option<(Loc, Loc)> {
        use kiln_ast::stmt::StmtKind;
        let mut stmt = ast.decls.function(d)?.body?;
        if ast.stmts.get(stmt).kind() == StmtKind::CoroutineBodyStmt {
            stmt = ast.stmts.coroutine_body(stmt).body;
        }
        let compound = |id| {
            let node = ast.stmts.get(id);
            (node.kind() == StmtKind::CompoundStmt).then(|| node.loc())
        };
        if ast.stmts.get(stmt).kind() == StmtKind::CXXTryStmt {
            let last = ast.lists.iter(ast.stmts.try_handlers(stmt)).last()?;
            let open = compound(ast.stmts.try_block(stmt))?;
            let handler = compound(ast.stmts.catch_block(last))?;
            Some((open, handler))
        } else {
            let open = compound(stmt)?;
            Some((open, open))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn a6_decl_head_macro_deps<'a>(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        interner: &Interner,
        table: &NameTable,
        skipped_cache: &SkippedHeaderCache,
        unread_inc_a6: Option<&A6Deps>,
        cond_arm_map: &CondArmMap,
        neutrality_index: &mut Option<NeutralityIndex<'a>>,
        sym: Symbol,
    ) -> Option<A6Deps> {
        let unread_a6 = unread_inc_a6?;
        let entry = table.entries.get(&sym)?;
        if table.pragma_pushed_or_popped.contains(&sym)
            || entry.has_undef
            || skipped_cache
                .files
                .values()
                .any(|file| file.macro_ops.iter().any(|&(n, _)| n == sym))
        {
            return None;
        }
        // `prove_definitions` rejects `-D` and `-include` prefix definitions
        // (`DefSource::File` and `IncKind::Include | IncludeNext`), `-U` / live
        // `#undef` / live stack ops (`live_macro_state_changes`), function-like
        // definitions, and any live or skipped body outside the audited
        // numeric/identifier fallback grammar (excluding `{`, `}`, `;`, and
        // unbalanced parens/brackets).
        let name = interner.as_str(sym);
        let nidx = neutrality_index.get_or_insert_with(|| NeutralityIndex::new(ast, sm, pp));
        let mut deps = numeric_fallback::prove_definitions(nidx, pp, cond_arm_map, name)?;
        for &(chain, arm) in &entry.a6_macro_arms {
            if arm.is_none() {
                deps.merge(&cond_arm_map.non_live_arms_of_chain(sm, pp, chain));
            }
        }
        deps.merge(unread_a6);
        Some(deps)
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn collect<'a>(
        ast: &'a Ast,
        sm: &'a SourceManager,
        pp: &'a PpRecord,
        interner: &Interner,
        instances: &[RawInstance],
        table: &NameTable,
        skipped_cache: &SkippedHeaderCache,
        any_unread_skipped_include: bool,
        unread_inc_a6: Option<&A6Deps>,
        cond_arm_map: &CondArmMap,
        neutrality_index: &mut Option<NeutralityIndex<'a>>,
    ) -> Self {
        use kiln_ast::decl::{DeclKind, PayloadClass};
        // Only user instances are scanned by analyze_instance. Avoid
        // inspecting the declarations and conditional stacks of system
        // headers (usually the bulk of the TU).
        let mut ranges: Vec<_> = instances.iter().filter_map(|i| sm.entry_bounds(i.base)).collect();
        ranges.sort_unstable();
        let user_edge = |at: Loc| {
            at.is_file()
                && ranges
                    .get(ranges.partition_point(|&(_, hi)| hi < at))
                    .is_some_and(|&(lo, _)| lo <= at)
        };
        // Use raw events: an identifier absent from the current expansion
        // can still make a declarator out of an alternative head.
        let mut hard_changes = Vec::new();
        let mut ident_changes: Vec<(Loc, Symbol)> = Vec::new();
        for instance in instances {
            for event in &instance.events {
                match event {
                    ScanEvent::Cond { hash, .. } | ScanEvent::Include { hash, .. } => {
                        hard_changes.push(*hash);
                    }
                    ScanEvent::Ident { span, sym } if table.is_unstable(*sym) => {
                        // Unconditionally head-preserving macros:
                        // - WP-5312 proved function-like deprecation annotations
                        //   (their normal Hot mention still requires A5/A6),
                        // - Proved object-like specifier/attribute macros whose
                        //   every read definition is closed and brace-/semicolon-free.
                        let proved = !table.all_unstable
                            && table.entries.get(sym).is_some_and(|e| {
                                (e.proved_deprecation
                                    && e.hot
                                    && !e.hot_a5
                                    && matches!(e.a5_deps, A5Deps::Known(..)))
                                    || compiler_call::proved_specifier_macro(
                                        interner,
                                        table,
                                        *sym,
                                        e,
                                        any_unread_skipped_include,
                                    )
                            });
                        if !proved {
                            ident_changes.push((span.lo, *sym));
                        }
                    }
                    _ => {}
                }
            }
        }
        hard_changes.sort_unstable();
        ident_changes.sort_unstable_by_key(|&(at, _)| at);
        let mut a6_ident_cache: FxHashMap<Symbol, Option<A6Deps>> = FxHashMap::default();
        let mut result = Self::default();
        for (d, extent) in ast.decl_extents.iter() {
            let body = extent.body;
            if !body.is_valid() || !(user_edge(body.lo) || user_edge(body.hi)) {
                continue;
            }
            let kind = ast.decls.get(d).kind();
            if !kind.is_function()
                && kind.payload() != PayloadClass::Record
                && !matches!(
                    kind,
                    DeclKind::Enum | DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export
                )
            {
                continue;
            }
            let start = sm.expansion_loc(extent.full.lo);
            let (edge, through) = if kind.is_function() {
                let Some(edges) = Self::function_open(ast, d) else { continue };
                edges
            } else {
                (body.lo, body.lo)
            };
            let open = sm.expansion_loc(edge);
            let through = sm.expansion_loc(through);
            let next_hard = hard_changes.partition_point(|&at| at < start);
            // Even a namespace name or linkage string can expand to the
            // end of a head followed by an initializer in a sibling arm.
            if sm.same_entry_distance(start, open).is_none()
                || (through != open && sm.same_entry_distance(open, through).is_none())
                || hard_changes.get(next_hard).is_some_and(|&at| at < through)
            {
                continue;
            }
            if kind.is_function() {
                let close = sm.expansion_loc(body.hi);
                if sm.same_entry_distance(through, close).is_none()
                    || pp.cond_at(sm, open) != pp.cond_at(sm, close)
                {
                    continue;
                }
            }
            let next_ident = ident_changes.partition_point(|&(at, _)| at < start);
            let mut head_a6 = A6Deps::None;
            let mut a6_blocked = false;
            for &(at, sym) in &ident_changes[next_ident..] {
                if at >= through {
                    break;
                }
                let deps = a6_ident_cache.entry(sym).or_insert_with(|| {
                    Self::a6_decl_head_macro_deps(
                        ast,
                        sm,
                        pp,
                        interner,
                        table,
                        skipped_cache,
                        unread_inc_a6,
                        cond_arm_map,
                        neutrality_index,
                        sym,
                    )
                });
                if let Some(d6) = deps {
                    head_a6.merge(d6);
                } else {
                    a6_blocked = true;
                    break;
                }
            }
            if a6_blocked {
                continue;
            }
            if head_a6.is_none() {
                if edge.is_file() {
                    result.opens.insert(edge);
                }
                // The tag specifier can be followed by a declarator. The
                // declaration itself still needs its terminating semicolon.
                if body.hi.is_file()
                    && !matches!(kind.payload(), PayloadClass::Record | PayloadClass::Enum)
                {
                    result.closes.insert(body.hi);
                }
            } else if matches!(&head_a6, A6Deps::Known(set) if !set.is_empty()) {
                if edge.is_file() {
                    result.a6_opens.insert(edge, head_a6.clone());
                }
                if body.hi.is_file()
                    && !matches!(kind.payload(), PayloadClass::Record | PayloadClass::Enum)
                {
                    result.a6_closes.insert(body.hi, head_a6);
                }
            }
        }
        result
    }
}

/// No AST exists for an inactive arm. Only an unambiguous, non-macro
/// namespace or linkage head can establish a skipped body edge.
fn skipped_scope_head(events: &[ScanEvent], interner: &Interner, table: &NameTable) -> bool {
    let plain = |sym: Symbol| !table.all_unstable && !table.entries.contains_key(&sym);
    match events {
        [.., ScanEvent::Ident { sym, .. }, ScanEvent::StringTok { linkage: true, .. }] => {
            plain(*sym) && interner.as_str(*sym) == "extern"
        }
        [.., ScanEvent::Ident { sym, .. }] if interner.as_str(*sym) == "namespace" => plain(*sym),
        [.., ScanEvent::Ident { sym, .. }, ScanEvent::Ident { sym: name, .. }] => {
            plain(*sym) && plain(*name) && interner.as_str(*sym) == "namespace"
        }
        _ => false,
    }
}

fn skipped_scope_close(stack: &mut [CondFrame], top: &mut Vec<PendingPair>) -> bool {
    let Some((frame, outer)) = stack.split_last_mut() else { return false };
    if let Some(scope) = frame.skipped_scopes.pop() {
        return scope;
    }
    // A paired linkage wrapper may put the opening and closing braces
    // in two separate single-arm chains. R1 still checks the full pair.
    let Some(PendingPair::Chain {
        opens_skipped_scope: true,
        arms,
        between_brace_depth: 0,
        between_brace_min: 0,
        between_tainted: false,
        ..
    }) = current_pending_pairs(outer, top).last()
    else {
        return false;
    };
    matches!(arms.as_slice(), [arm] if arm.brace_depth == 1
        && frame.brace_depth == -1
        && frame.cur_cond.is_some()
        && arm.cond == frame.cur_cond)
}

/// Computes the A6-observed fallback include guard (WP-5391) for a user
/// instance whose strict `sound_guard` failed solely because its direct
/// `#define` stands inside live enclosing non-guard conditional(s) whose
/// non-taken sibling arms have admissible, conflict-free `A6Deps`.
#[allow(clippy::too_many_arguments)]
fn compute_a6_sound_guard(
    sm: &SourceManager,
    pp: &PpRecord,
    table: &NameTable,
    confirmed_guards: &FxHashSet<CondIx>,
    cond_arm_map: &CondArmMap,
    top_guard_candidate: Option<(CondIx, Symbol)>,
    direct_guard_define_hash: Option<Loc>,
    enclosing_non_guard_chains: &[CondIx],
) -> Option<A6SoundGuard> {
    let (opener, gsym) = top_guard_candidate?;
    let define_hash = direct_guard_define_hash?;
    if !confirmed_guards.contains(&opener)
        || pp.cond(opener).outcome() != CondOutcome::Taken
        || table.all_unstable
        || table.pragma_pushed_or_popped.contains(&gsym)
    {
        return None;
    }
    let e = table.entries.get(&gsym)?;
    if !e.user_def
        || e.multiple_def_sites
        || e.has_undef
        || e.cmdline
        || e.tested
        || e.defined_in_prefix
        || e.platform_def
        || e.live_unstable_evidence
        || e.a6_macro_arm_unknown
    {
        return None;
    }
    let mut deps = A6Deps::None;
    for &chain in enclosing_non_guard_chains {
        deps.merge(&cond_arm_map.non_live_arms_of_chain(sm, pp, chain));
    }
    deps.into_waiver().map(|deps| A6SoundGuard { opener, define_hash, deps })
}

/// Pass 2: analyze one user instance (after all its entered children have been
/// finalized) to produce hazards, H1–H4 tables, and top-level balance.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn analyze_instance(
    declaration_braces: &DeclarationBraces,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    confirmed_guards: &FxHashSet<CondIx>,
    effective_onces: &FxHashSet<Loc>,
    prefix_order: &[Loc],
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    inc_by_hash: &FxHashMap<Loc, usize>,
    open_operands: &FxHashMap<Loc, include_operand::Operand>,
    tu_system_instances: &FxHashSet<Loc>,
    system_includes_user: &FxHashSet<Loc>,
    skipped_inc_results: &FxHashMap<Loc, SkippedSiteEval>,
    any_uncertified_skipped_include: bool,
    all_non_live_skipped_includes: &A6Deps,
    cond_arm_map: &CondArmMap,
    guarded_alias_proofs: &FxHashMap<Symbol, (A5Deps, A6Deps)>,
    paired_macro_openers: &FxHashMap<Symbol, PairedMacroSig>,
    paired_macro_closers: &FxHashMap<Symbol, PairedMacroSig>,
    numeric_fallback_candidates: &FxHashSet<Symbol>,
    ft_assumption_sites: &[Loc],
    done_children: &FxHashMap<Loc, InstanceScan>,
    raw: &RawInstance,
) -> InstanceScan {
    let sound_guard = raw.top_guard_candidate.filter(|&(opener, gsym)| {
        raw.direct_guard_define_hash.is_some()
            && confirmed_guards.contains(&opener)
            && !table.all_unstable
            && table
                .entries
                .get(&gsym)
                .is_some_and(|e| e.user_def && !e.unstable && !e.multiple_def_sites)
    });
    let sound_guard_opener = sound_guard.map(|(opener, _)| opener);
    let a6_sound_guard = if sound_guard.is_some() {
        None
    } else {
        compute_a6_sound_guard(
            sm,
            pp,
            table,
            confirmed_guards,
            cond_arm_map,
            raw.top_guard_candidate,
            raw.direct_guard_define_hash,
            &raw.enclosing_non_guard_chains,
        )
    };
    let guard_shield = sound_guard.and(raw.direct_guard_define_hash);
    // `#pragma once` in the main file is ignored unless the main file is
    // compiled as a header (`opts.main_is_header`); `pp.onces()` records only
    // directives that took effect.
    let once_shield = raw.unconditional_pragma_once_hash.filter(|h| effective_onces.contains(h));
    let shield_at = match (guard_shield, once_shield) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if raw.row_mismatch {
        return InstanceScan {
            row_mismatch: true,
            hazards: Vec::new(),
            unterminated: Vec::new(),
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            cond_boundary_a6: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: false,
            live_ends_at_boundary: false,
            live_boundary_a6_deps: A6Deps::None,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            a6_sound_guard: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            all_macro_ops: FxHashSet::default(),
            has_opaque_macro_effect: true,
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
            observed_ft_a6: Vec::new(),
            all_observed_ft_a6: A6Deps::None,
        };
    }
    let cxx_sym = interner.intern("__cplusplus");
    let mut macro_ops: Vec<MacroOp> = raw
        .macro_ops
        .iter()
        .map(|op| MacroOp {
            hash: op.hash,
            sym: op.sym,
            is_define: op.is_define,
            unconditional: !op.in_other_cond
                && (op.guard_only_cond.is_none() || op.guard_only_cond == sound_guard_opener),
        })
        .collect();
    let mut all_macro_ops: FxHashSet<Symbol> = macro_ops.iter().map(|op| op.sym).collect();
    let mut has_opaque_macro_effect = false;

    let mut hazards: Vec<Hazard> = Vec::new();
    let mut dirs: Vec<DirLoc> = Vec::new();
    let mut cond_rows: Vec<CondRowRecord> = Vec::new();
    let mut cond_boundary: FxHashMap<CondIx, bool> = FxHashMap::default();
    let mut cond_boundary_a6: FxHashMap<CondIx, A6Deps> = FxHashMap::default();
    let mut closed_chains: Vec<ClosedChain> = Vec::new();
    let mut mentions: Vec<MentionRecord> = Vec::new();
    let mut entered_children: Vec<EnteredChild> = Vec::new();
    let mut entered_sys_children: Vec<Loc> = Vec::new();
    let mut skipped_guard_children: Vec<(Loc, Option<FileId>)> = Vec::new();
    let mut assumptions: Vec<(Loc, PlacementAssumptions)> = Vec::new();
    let mut all_assumptions = PlacementAssumptions::NONE;
    let mut observed_ft_a6: Vec<(Loc, A6Deps)> = Vec::new();
    let mut all_observed_ft_a6 = A6Deps::None;
    for &loc in ft_assumption_sites {
        assumptions.push((loc, PlacementAssumptions::A3_FEATURE_TEST_OPERAND));
        all_assumptions.insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
    }

    let mut cond_stack: Vec<CondFrame> = Vec::new();
    let mut top_pending_pairs: Vec<PendingPair> = Vec::new();
    let mut top_pending_equal_deltas: Vec<PendingEqualDelta> = Vec::new();
    let mut top_known_undef: FxHashSet<Symbol> = FxHashSet::default();
    let mut at_boundary = true;
    let mut live_at_boundary = true;
    let mut live_boundary_a6_deps = A6Deps::None;
    let mut top_brace_depth = 0i32;
    let mut top_brace_min = 0i32;
    let mut has_opaque_top_hot = false;

    let events = &raw.events;
    let mut cond_norm_idx = 0usize;
    let mut i = 0usize;
    while i < events.len() {
        let all_live = cond_stack.iter().all(|f| f.arm_is_live);
        match &events[i] {
            &ScanEvent::Cond { hash, cond_ix, .. } => {
                let norm = raw.cond_norms.get(cond_norm_idx).cloned().flatten();
                cond_norm_idx += 1;
                let crow = pp.cond(cond_ix);
                let ck = crow.kind();
                let opener = crow.opener().unwrap_or(cond_ix);
                dirs.push(DirLoc { hash, witness: Some((opener, cond_ix)) });
                cond_rows.push(CondRowRecord { hash, cond_ix });

                match ck {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        if let Some(outer) = cond_stack.last_mut() {
                            outer.arm_undef_only = ArmUndefState::Other;
                        }
                        let inherited_undef = cond_stack
                            .last()
                            .map_or_else(|| top_known_undef.clone(), |f| f.known_undef.clone());
                        cond_boundary.insert(cond_ix, at_boundary);
                        if !at_boundary && all_live && live_at_boundary {
                            cond_boundary_a6.insert(cond_ix, live_boundary_a6_deps.clone());
                        } else if !at_boundary && !all_live {
                            let mut deps = A6Deps::None;
                            if let Some(f) = cond_stack.iter().find(|f| !f.arm_is_live) {
                                deps.insert_lookup(
                                    cond_arm_map.arm_target(sm, pp, f.chain, f.cur_arm),
                                );
                            } else {
                                deps = A6Deps::Unknown;
                            }
                            cond_boundary_a6.insert(cond_ix, deps);
                        }
                        let is_guard = confirmed_guards.contains(&cond_ix);
                        let arm_is_live = crow.outcome() == CondOutcome::Taken;
                        cond_stack.push(CondFrame {
                            skipped_scopes: Vec::new(),
                            chain: cond_ix,
                            cur_arm: cond_ix,
                            chain_lo: hash,
                            is_guard,
                            arm_is_live,
                            cur_cond: norm,
                            brace_depth: 0,
                            brace_min: 0,
                            paren_depth: 0,
                            bracket_depth: 0,
                            arm_paren_or_bracket_bad: false,
                            arm_has_non_block_head_kw: false,
                            used_live_fixed_macro: false,
                            arm_non_inert_witness: None,
                            arm_non_inert_a5_witness: None,
                            arm_a5_deps: A5Deps::None,
                            arm_live_a5_deps: A5Deps::None,
                            arm_has_lex_error: false,
                            arm_impossible_unresolvable: false,
                            arm_undef_only: ArmUndefState::Empty,
                            arm_live_hard_hazard: false,
                            arm_live_brace_delta: false,
                            arm_a6_deps: A6Deps::None,
                            non_inert_witness: None,
                            non_inert_a5_witness: None,
                            chain_a5_deps: A5Deps::None,
                            chain_live_a5_deps: A5Deps::None,
                            chain_live_hard_hazard: false,
                            chain_live_needs_all_non_live: false,
                            chain_a6_deps: A6Deps::None,
                            chain_boundary_a6_deps: A6Deps::None,
                            entry_boundary: at_boundary,
                            entry_live_boundary: live_at_boundary,
                            entry_live_boundary_a6_deps: live_boundary_a6_deps.clone(),
                            live_arm_end_boundary: None,
                            all_arms_boundary: true,
                            has_else: false,
                            chain_arms: Vec::new(),
                            chain_macro_ops: Vec::new(),
                            chain_defined_syms: FxHashSet::default(),
                            chain_opaque_macro_effect: false,
                            pending_pairs: Vec::new(),
                            pending_equal_deltas: Vec::new(),
                            known_undef: inherited_undef,
                        });
                    }
                    CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
                        let parent_undef = cond_stack.len().checked_sub(2).map_or_else(
                            || top_known_undef.clone(),
                            |idx| cond_stack[idx].known_undef.clone(),
                        );
                        let outer_live = cond_stack
                            .len()
                            .checked_sub(1)
                            .is_none_or(|n| cond_stack[..n].iter().all(|f| f.arm_is_live));
                        let outer_non_live = cond_stack
                            .len()
                            .checked_sub(1)
                            .and_then(|n| cond_stack[..n].iter().find(|f| !f.arm_is_live))
                            .map(|f| (f.chain, f.cur_arm));
                        if let Some(frame) = cond_stack.last_mut() {
                            let (arm_boundary, arm_boundary_a6) = finish_arm_check(
                                sm,
                                pp,
                                index,
                                cond_arm_map,
                                outer_live,
                                outer_non_live,
                                frame,
                                at_boundary,
                                live_at_boundary,
                                &live_boundary_a6_deps,
                            );
                            cond_boundary.insert(cond_ix, arm_boundary);
                            if !arm_boundary && let Some(deps) = arm_boundary_a6 {
                                cond_boundary_a6.insert(cond_ix, deps);
                            }
                            frame.all_arms_boundary &= arm_boundary;
                            if ck == CondKind::Else {
                                frame.has_else = true;
                            }
                            frame.skipped_scopes.clear();
                            frame.cur_arm = cond_ix;
                            frame.cur_cond = norm;
                            frame.arm_is_live = crow.outcome() == CondOutcome::Taken;
                            frame.brace_depth = 0;
                            frame.brace_min = 0;
                            frame.paren_depth = 0;
                            frame.bracket_depth = 0;
                            frame.arm_paren_or_bracket_bad = false;
                            frame.arm_has_non_block_head_kw = false;
                            frame.used_live_fixed_macro = false;
                            frame.arm_non_inert_witness = None;
                            frame.arm_non_inert_a5_witness = None;
                            frame.arm_a5_deps = A5Deps::None;
                            frame.arm_live_a5_deps = A5Deps::None;
                            frame.arm_has_lex_error = false;
                            frame.arm_impossible_unresolvable = false;
                            frame.arm_undef_only = ArmUndefState::Other;
                            frame.arm_live_hard_hazard = false;
                            frame.arm_live_brace_delta = false;
                            frame.arm_a6_deps = A6Deps::None;
                            frame.known_undef = parent_undef;
                            at_boundary = frame.entry_boundary;
                            live_at_boundary = frame.entry_live_boundary;
                            live_boundary_a6_deps = frame.entry_live_boundary_a6_deps.clone();
                        } else {
                            cond_boundary.insert(cond_ix, at_boundary);
                            hazards.push(Hazard::new(
                                hash,
                                Some((opener, cond_ix)),
                                HazardCause::Other,
                            ));
                            at_boundary = false;
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    CondKind::Endif => {
                        if let Some(mut frame) = cond_stack.pop() {
                            let outer_live = cond_stack.iter().all(|f| f.arm_is_live);
                            let outer_non_live = cond_stack
                                .iter()
                                .find(|f| !f.arm_is_live)
                                .map(|f| (f.chain, f.cur_arm));
                            let single_arm_undef = if frame.chain_arms.is_empty() && !frame.has_else
                            {
                                is_single_arm_ifdef_undef(
                                    frame.cur_cond.as_ref(),
                                    defined_sym,
                                    frame.arm_undef_only,
                                )
                            } else {
                                None
                            };
                            let (arm_boundary, arm_boundary_a6) = finish_arm_check(
                                sm,
                                pp,
                                index,
                                cond_arm_map,
                                outer_live,
                                outer_non_live,
                                &mut frame,
                                at_boundary,
                                live_at_boundary,
                                &live_boundary_a6_deps,
                            );
                            cond_boundary.insert(cond_ix, arm_boundary);
                            if !arm_boundary && let Some(deps) = arm_boundary_a6 {
                                cond_boundary_a6.insert(cond_ix, deps);
                            }
                            closed_chains.push(ClosedChain {
                                opener_hash: frame.chain_lo,
                                endif_hash: hash,
                            });
                            // Propagate `#define` invalidations and unconditional
                            // `#ifdef M / #undef M / #endif` to enclosing scope.
                            let parent_undef = cond_stack
                                .last_mut()
                                .map_or(&mut top_known_undef, |f| &mut f.known_undef);
                            if frame.chain_opaque_macro_effect {
                                parent_undef.clear();
                            } else {
                                for s in &frame.chain_defined_syms {
                                    parent_undef.remove(s);
                                }
                            }
                            if let Some(m) = single_arm_undef
                                && !table.all_unstable
                                && !table.pragma_pushed_or_popped.contains(&m)
                            {
                                parent_undef.insert(m);
                            }
                            // Propagate inner chain's macro ops to all enclosing frames & open pairs.
                            for outer in &mut cond_stack {
                                outer.chain_macro_ops.extend(frame.chain_macro_ops.iter().copied());
                                outer
                                    .chain_defined_syms
                                    .extend(frame.chain_defined_syms.iter().copied());
                                outer.chain_opaque_macro_effect |= frame.chain_opaque_macro_effect;
                                for p in &mut outer.pending_pairs {
                                    if frame.chain_opaque_macro_effect {
                                        p.taint();
                                    } else {
                                        for &s in &frame.chain_macro_ops {
                                            p.note_macro_op(s);
                                        }
                                    }
                                }
                            }
                            for p in &mut top_pending_pairs {
                                if frame.chain_opaque_macro_effect {
                                    p.taint();
                                } else {
                                    for &s in &frame.chain_macro_ops {
                                        p.note_macro_op(s);
                                    }
                                }
                            }
                            if !frame.is_guard
                                && frame.chain_arms.iter().any(|a| a.has_non_block_head_keyword)
                                && let Some(outer) =
                                    cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                            {
                                outer.arm_has_non_block_head_kw = true;
                            }
                            // Compute A6 waiver for this closed non-guard chain.
                            let chain_a6_raw: A6Deps = if frame.is_guard {
                                A6Deps::None
                            } else if !outer_live {
                                let mut deps = frame.chain_a6_deps.clone();
                                if let Some((wchain, warm)) = outer_non_live {
                                    deps.insert_lookup(
                                        cond_arm_map.arm_target(sm, pp, wchain, warm),
                                    );
                                } else {
                                    deps.insert_lookup(ArmTargetLookup::Unidentifiable);
                                }
                                deps
                            } else if frame.chain_live_hard_hazard {
                                A6Deps::None
                            } else {
                                let mut deps = frame.chain_a6_deps.clone();
                                if frame.chain_live_needs_all_non_live {
                                    deps.merge(&cond_arm_map.non_live_arms_of_chain(
                                        sm,
                                        pp,
                                        frame.chain,
                                    ));
                                }
                                deps
                            };
                            let chain_a6_live_conflict = chain_a6_raw.has_conflict();
                            let chain_a6_waiver: Option<A6Deps> = chain_a6_raw.into_waiver();
                            let chain_pure_a6: Option<A6Deps> =
                                if frame.chain_live_a5_deps.is_none() {
                                    chain_a6_waiver.clone()
                                } else {
                                    None
                                };
                            let mut chain_a5_and_a6_live_conflict = chain_a6_live_conflict;
                            let chain_a5_and_a6: Option<(A5Deps, A6Deps)> =
                                if frame.chain_live_a5_deps.is_none() {
                                    None
                                } else {
                                    chain_a6_waiver.as_ref().and_then(|d6| {
                                        let mut a6 = d6.clone();
                                        if any_uncertified_skipped_include {
                                            a6.merge(all_non_live_skipped_includes);
                                        }
                                        if a6.has_conflict() {
                                            chain_a5_and_a6_live_conflict = true;
                                        }
                                        a6.into_waiver()
                                            .map(|valid| (frame.chain_live_a5_deps.clone(), valid))
                                    })
                                };
                            if !frame.is_guard
                                && let Some((w, cause)) = frame.non_inert_witness
                            {
                                let a5_waivable = frame.non_inert_a5_witness.is_none()
                                    && !any_uncertified_skipped_include;
                                let parent_pending =
                                    current_pending_pairs(&mut cond_stack, &mut top_pending_pairs);
                                // Check if this chain closes the top pending opening chain.
                                let matched_close = matches!(
                                    parent_pending.last(),
                                    Some(PendingPair::Chain {
                                        arms,
                                        between_brace_depth,
                                        between_brace_min,
                                        between_tainted,
                                        ..
                                    }) if chains_pair_match(
                                        arms,
                                        &frame.chain_arms,
                                        *between_brace_depth,
                                        *between_brace_min,
                                        *between_tainted,
                                    )
                                );
                                if matched_close {
                                    if let Some(PendingPair::Chain { hazard_idx, .. }) =
                                        parent_pending.pop()
                                        && let Some(hidx) = hazard_idx
                                    {
                                        hazards[hidx].cancelled_after = Some(hash);
                                    }
                                    assumptions
                                        .push((hash, PlacementAssumptions::R1_PAIRED_CHAINS));
                                    all_assumptions.insert(PlacementAssumptions::R1_PAIRED_CHAINS);
                                } else if let Some(d) =
                                    classify_equal_delta_chain(&frame.chain_arms, frame.has_else)
                                {
                                    // Equal-delta chain: every arm opens the exact
                                    // same `d > 0` statement/block braces with no
                                    // head keywords. Record a hazard active until
                                    // the matching `d` closing `}`s arrive.
                                    let hazard_idx = if outer_live {
                                        let hidx = hazards.len();
                                        hazards.push(
                                            Hazard::new(hash, Some(w), HazardCause::RuleB1)
                                                .with_a6(chain_pure_a6.clone())
                                                .with_a5_and_a6(chain_a5_and_a6.clone())
                                                .with_a6_live_conflict(
                                                    chain_a5_and_a6_live_conflict,
                                                ),
                                        );
                                        Some(hidx)
                                    } else {
                                        None
                                    };
                                    for p in parent_pending.iter_mut() {
                                        p.add_braces(d, 0);
                                    }
                                    if let Some(outer) =
                                        cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        outer.brace_depth += d;
                                    } else if outer_live {
                                        top_brace_depth += d;
                                    }
                                    let parent_eqs = current_pending_equal_deltas(
                                        &mut cond_stack,
                                        &mut top_pending_equal_deltas,
                                    );
                                    for eq in parent_eqs.iter_mut() {
                                        eq.depth_to_close += d;
                                    }
                                    parent_eqs.push(PendingEqualDelta {
                                        hazard_idx,
                                        depth_to_close: d,
                                        tainted: false,
                                    });
                                    assumptions
                                        .push((hash, PlacementAssumptions::R1_EQUAL_DELTA_CHAIN));
                                    all_assumptions
                                        .insert(PlacementAssumptions::R1_EQUAL_DELTA_CHAIN);
                                } else if let Some(deps) = classify_opening_chain_deps(
                                    table,
                                    interner,
                                    &frame.chain_arms,
                                    &frame.chain_macro_ops,
                                    frame.chain_opaque_macro_effect,
                                ) {
                                    // Record hazard at `c1_endif` (active for queries strictly
                                    // between `C1` and `C2`; cancelled after `c2_endif` if paired).
                                    let hidx = hazards.len();
                                    hazards.push(
                                        Hazard::new(hash, Some(w), HazardCause::RuleB1)
                                            .with_a6(chain_pure_a6.clone())
                                            .with_a5_and_a6(chain_a5_and_a6.clone())
                                            .with_a6_live_conflict(chain_a5_and_a6_live_conflict),
                                    );
                                    parent_pending.push(PendingPair::Chain {
                                        opens_skipped_scope: frame.skipped_scopes.as_slice()
                                            == [true],
                                        hazard_idx: Some(hidx),
                                        witness: w,
                                        arms: frame.chain_arms,
                                        deps,
                                        between_brace_depth: 0,
                                        between_brace_min: 0,
                                        between_tainted: false,
                                        live_brace_delta: frame.chain_live_needs_all_non_live,
                                    });
                                    if let Some(outer) =
                                        cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        if outer_live {
                                            if let Some(d6) = &chain_a6_waiver {
                                                outer.arm_a6_deps.merge(d6);
                                                if frame.chain_live_needs_all_non_live {
                                                    outer.arm_live_brace_delta = true;
                                                }
                                                outer
                                                    .arm_live_a5_deps
                                                    .merge(&frame.chain_live_a5_deps);
                                            } else {
                                                outer.arm_live_hard_hazard = true;
                                            }
                                        } else {
                                            outer.arm_a6_deps.merge(&frame.chain_a6_deps);
                                        }
                                    }
                                } else {
                                    for p in parent_pending.iter_mut() {
                                        p.taint();
                                    }
                                    if a5_waivable {
                                        hazards.push(
                                            Hazard::a5_waivable(
                                                hash,
                                                Some(w),
                                                cause,
                                                frame.chain_a5_deps.clone(),
                                            )
                                            .with_a6(chain_pure_a6.clone())
                                            .with_a5_and_a6(chain_a5_and_a6.clone())
                                            .with_a6_live_conflict(chain_a5_and_a6_live_conflict),
                                        );
                                    } else {
                                        for eq in current_pending_equal_deltas(
                                            &mut cond_stack,
                                            &mut top_pending_equal_deltas,
                                        ) {
                                            eq.tainted = true;
                                        }
                                        hazards.push(
                                            Hazard::new(hash, Some(w), cause)
                                                .with_a6(chain_pure_a6.clone())
                                                .with_a5_and_a6(chain_a5_and_a6.clone())
                                                .with_a6_live_conflict(
                                                    chain_a5_and_a6_live_conflict,
                                                ),
                                        );
                                    }
                                    if let Some(outer) =
                                        cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        outer.arm_non_inert_witness.get_or_insert((w, cause));
                                        if let Some(wa5) = frame.non_inert_a5_witness {
                                            outer.arm_non_inert_a5_witness.get_or_insert(wa5);
                                        } else if !a5_waivable {
                                            outer
                                                .arm_non_inert_a5_witness
                                                .get_or_insert((w, cause));
                                        } else {
                                            outer.arm_a5_deps.merge(&frame.chain_a5_deps);
                                        }
                                        if outer_live {
                                            if let Some(d6) = &chain_a6_waiver {
                                                outer.arm_a6_deps.merge(d6);
                                                if frame.chain_live_needs_all_non_live {
                                                    outer.arm_live_brace_delta = true;
                                                }
                                                outer
                                                    .arm_live_a5_deps
                                                    .merge(&frame.chain_live_a5_deps);
                                            } else if a5_waivable {
                                                outer.arm_live_a5_deps.merge(&frame.chain_a5_deps);
                                            } else {
                                                outer.arm_live_hard_hazard = true;
                                            }
                                        } else {
                                            outer.arm_a6_deps.merge(&frame.chain_a6_deps);
                                        }
                                    }
                                }
                            } else if !outer_live
                                && !frame.chain_a6_deps.is_none()
                                && let Some(outer) =
                                    cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                            {
                                outer.arm_a6_deps.merge(&frame.chain_a6_deps);
                            }
                            at_boundary = frame.all_arms_boundary
                                && arm_boundary
                                && (frame.has_else || frame.entry_boundary);
                            if outer_live {
                                if let Some((lb, mut ldeps)) = frame.live_arm_end_boundary {
                                    live_at_boundary = lb;
                                    if lb && !at_boundary {
                                        ldeps.merge(&frame.chain_boundary_a6_deps);
                                        if !frame.has_else && !frame.entry_boundary {
                                            ldeps.merge(&cond_arm_map.non_live_arms_of_chain(
                                                sm,
                                                pp,
                                                frame.chain,
                                            ));
                                        }
                                    }
                                    live_boundary_a6_deps = ldeps;
                                } else {
                                    live_at_boundary = frame.entry_live_boundary;
                                    let mut ldeps = frame.entry_live_boundary_a6_deps;
                                    if live_at_boundary && !at_boundary {
                                        ldeps.merge(&frame.chain_boundary_a6_deps);
                                    }
                                    live_boundary_a6_deps = ldeps;
                                }
                            }
                        } else {
                            cond_boundary.insert(cond_ix, at_boundary);
                            hazards.push(Hazard::new(
                                hash,
                                Some((opener, cond_ix)),
                                HazardCause::Other,
                            ));
                            at_boundary = false;
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::Include { hash, kind, is_header_name, operand_idents } => {
                let hash = *hash;
                let kind = *kind;
                let is_header_name = *is_header_name;
                dirs.push(DirLoc { hash, witness: None });
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                    frame.arm_has_non_block_head_kw = true;
                }

                if !all_live {
                    let outer_non_live =
                        cond_stack.iter().find(|f| !f.arm_is_live).map(|f| (f.chain, f.cur_arm));
                    let make_skipped_inc_a6 = || {
                        let mut d = A6Deps::None;
                        if let Some((wchain, warm)) = outer_non_live {
                            d.insert_lookup(cond_arm_map.arm_target(sm, pp, wchain, warm));
                            d.insert_lookup(
                                cond_arm_map.skipped_include_target(sm, wchain, warm, hash),
                            );
                        } else {
                            d = A6Deps::Unknown;
                        }
                        d
                    };
                    match skipped_inc_results.get(&hash) {
                        Some(SkippedSiteEval::Unresolvable) => {
                            let a = PlacementAssumptions::A1_A3_UNRESOLVABLE;
                            assumptions.push((hash, a));
                            all_assumptions.insert(a);
                            if let Some(frame) = cond_stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                            }
                        }
                        Some(SkippedSiteEval::PlatformSystem { .. }) => {
                            top_known_undef.clear();
                            for f in &mut cond_stack {
                                f.known_undef.clear();
                            }
                            let a = PlacementAssumptions::A2_PLATFORM;
                            assumptions.push((hash, a));
                            all_assumptions.insert(a);
                            for f in &mut cond_stack {
                                for p in &mut f.pending_pairs {
                                    p.note_sys_include(table, cxx_sym);
                                }
                            }
                            for p in &mut top_pending_pairs {
                                p.note_sys_include(table, cxx_sym);
                            }
                        }
                        Some(SkippedSiteEval::InertUser {
                            impossible_unresolvable,
                            boundary,
                            macro_ops: skipped_mops,
                            assumptions: a,
                            ..
                        }) => {
                            if !*impossible_unresolvable {
                                top_known_undef.clear();
                                for f in &mut cond_stack {
                                    f.known_undef.clear();
                                }
                            }
                            assumptions.push((hash, *a));
                            all_assumptions.insert(*a);
                            for &(sym, is_define) in skipped_mops {
                                all_macro_ops.insert(sym);
                                macro_ops.push(MacroOp {
                                    hash,
                                    sym,
                                    is_define,
                                    unconditional: false,
                                });
                                for f in &mut cond_stack {
                                    f.chain_macro_ops.push(sym);
                                    if is_define {
                                        f.chain_defined_syms.insert(sym);
                                    }
                                    for p in &mut f.pending_pairs {
                                        p.note_macro_op(sym);
                                    }
                                }
                                for p in &mut top_pending_pairs {
                                    p.note_macro_op(sym);
                                }
                            }
                            if *impossible_unresolvable && let Some(frame) = cond_stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                            }
                            match boundary {
                                BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => {
                                }
                                BoundaryEffect::EndsAtBoundary => at_boundary = true,
                                BoundaryEffect::NonBoundary => at_boundary = false,
                            }
                        }
                        Some(SkippedSiteEval::InertUserA5 {
                            boundary,
                            macro_ops: skipped_mops,
                            assumptions: a,
                            a5_deps,
                            ..
                        }) => {
                            top_known_undef.clear();
                            for f in &mut cond_stack {
                                f.known_undef.clear();
                            }
                            assumptions.push((hash, *a));
                            all_assumptions.insert(*a);
                            for &(sym, is_define) in skipped_mops {
                                all_macro_ops.insert(sym);
                                macro_ops.push(MacroOp {
                                    hash,
                                    sym,
                                    is_define,
                                    unconditional: false,
                                });
                                for f in &mut cond_stack {
                                    f.chain_macro_ops.push(sym);
                                    if is_define {
                                        f.chain_defined_syms.insert(sym);
                                    }
                                    for p in &mut f.pending_pairs {
                                        p.note_macro_op(sym);
                                    }
                                }
                                for p in &mut top_pending_pairs {
                                    p.note_macro_op(sym);
                                }
                            }
                            mark_innermost_non_guard_non_inert(
                                &mut cond_stack,
                                HazardCause::OpenByTest,
                                any_uncertified_skipped_include,
                            );
                            let inc_a6 = make_skipped_inc_a6();
                            if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                                if !any_uncertified_skipped_include {
                                    frame.arm_a5_deps.merge(a5_deps);
                                }
                                frame.arm_a6_deps.merge(&inc_a6);
                            }
                            match boundary {
                                BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => {
                                }
                                BoundaryEffect::EndsAtBoundary => at_boundary = true,
                                BoundaryEffect::NonBoundary => at_boundary = false,
                            }
                        }
                        Some(SkippedSiteEval::NonInert) | None => {
                            top_known_undef.clear();
                            for f in &mut cond_stack {
                                f.known_undef.clear();
                            }
                            has_opaque_macro_effect = true;
                            for f in &mut cond_stack {
                                f.chain_opaque_macro_effect = true;
                                for p in &mut f.pending_pairs {
                                    p.taint();
                                }
                                for eq in &mut f.pending_equal_deltas {
                                    eq.tainted = true;
                                }
                            }
                            for p in &mut top_pending_pairs {
                                p.taint();
                            }
                            for eq in &mut top_pending_equal_deltas {
                                eq.tainted = true;
                            }
                            mark_innermost_non_guard_non_inert(
                                &mut cond_stack,
                                HazardCause::SkippedInclude,
                                true,
                            );
                            let inc_a6 = make_skipped_inc_a6();
                            if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                                frame.arm_a6_deps.merge(&inc_a6);
                            }
                            at_boundary = false;
                        }
                    }
                    i += 1;
                    continue;
                }

                top_known_undef.clear();
                for f in &mut cond_stack {
                    f.known_undef.clear();
                }

                // Physical `#` location after any leading Phase-2 line splices
                // (WP-5283): `inc_by_hash` and `open_operands` key on raw
                // `hash`, while hazard/child positions use `tok_hash` so a cut
                // at `#` of a spliced `#include` sits before that inclusion.
                let tok_hash = after_leading_splices(sm, hash, opts);

                // R3: macro-form operand must be all fixed (no unstable/platform/open/builtin ident).
                if !is_header_name && let Some(op) = open_operands.get(&hash) {
                    let w = operand_idents
                        .iter()
                        .find_map(|&s| table.is_unstable(s).then(|| table.unstable_witness(s)))
                        .flatten();
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other, true);
                    if let Some(proof) = &op.proof {
                        if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                            frame.arm_live_a5_deps.merge(&proof.a5);
                            frame.arm_a6_deps.merge(&proof.a6);
                        }
                        hazards.push(if proof.a5.is_none() {
                            Hazard::a6_waivable(tok_hash, w, HazardCause::Other, proof.a6.clone())
                        } else {
                            Hazard::a5_and_a6_waivable(
                                tok_hash,
                                w,
                                HazardCause::Other,
                                proof.a5.clone(),
                                proof.a6.clone(),
                            )
                        });
                    } else {
                        hazards.push(Hazard::new(tok_hash, w, HazardCause::Other));
                        mark_innermost_live_hard(&mut cond_stack);
                    }
                    for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                        p.taint();
                    }
                }

                if kind == IncDirKind::Embed {
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other, true);
                    mark_innermost_live_hard(&mut cond_stack);
                    for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                        p.taint();
                    }
                    at_boundary = false;
                    live_at_boundary = false;
                    live_boundary_a6_deps = A6Deps::None;
                    i += 1;
                    continue;
                }

                let Some(&inc_idx) = inc_by_hash.get(&hash) else {
                    has_opaque_macro_effect = true;
                    hazards.push(Hazard::new(tok_hash, None, HazardCause::Other));
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other, true);
                    mark_innermost_live_hard(&mut cond_stack);
                    for f in &mut cond_stack {
                        f.chain_opaque_macro_effect = true;
                        for p in &mut f.pending_pairs {
                            p.taint();
                        }
                    }
                    for p in &mut top_pending_pairs {
                        p.taint();
                    }
                    at_boundary = false;
                    live_at_boundary = false;
                    live_boundary_a6_deps = A6Deps::None;
                    i += 1;
                    continue;
                };
                match pp.incs()[inc_idx].outcome {
                    IncOutcome::Entered { base: child_base } => {
                        if tu_system_instances.contains(&child_base) {
                            entered_sys_children.push(tok_hash);
                            for f in &mut cond_stack {
                                for p in &mut f.pending_pairs {
                                    p.note_sys_include(table, cxx_sym);
                                }
                            }
                            for p in &mut top_pending_pairs {
                                p.note_sys_include(table, cxx_sym);
                            }
                            if system_includes_user.contains(&child_base) {
                                hazards.push(Hazard::new(
                                    tok_hash,
                                    None,
                                    HazardCause::SystemIncludesUserText,
                                ));
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::SystemIncludesUserText,
                                    true,
                                );
                                mark_innermost_live_hard(&mut cond_stack);
                            }
                            // A2': TU-scope system header is balanced and hazard-free.
                            at_boundary = true;
                            live_at_boundary = true;
                            live_boundary_a6_deps = A6Deps::None;
                        } else if let Some(child) = done_children.get(&child_base) {
                            entered_children.push(EnteredChild { hash: tok_hash, child_base });
                            if !child.all_assumptions.is_empty() {
                                assumptions.push((tok_hash, child.all_assumptions));
                                all_assumptions.insert(child.all_assumptions);
                            }
                            if !child.all_observed_ft_a6.is_none() {
                                observed_ft_a6.push((tok_hash, child.all_observed_ft_a6.clone()));
                                all_observed_ft_a6.merge(&child.all_observed_ft_a6);
                            }
                            all_macro_ops.extend(child.all_macro_ops.iter().copied());
                            has_opaque_macro_effect |= child.has_opaque_macro_effect;
                            for f in &mut cond_stack {
                                f.chain_macro_ops.extend(child.all_macro_ops.iter().copied());
                                f.chain_opaque_macro_effect |= child.has_opaque_macro_effect;
                                for p in &mut f.pending_pairs {
                                    if child.has_opaque_macro_effect {
                                        p.taint();
                                    } else {
                                        for &s in &child.all_macro_ops {
                                            p.note_macro_op(s);
                                        }
                                    }
                                }
                            }
                            for p in &mut top_pending_pairs {
                                if child.has_opaque_macro_effect {
                                    p.taint();
                                } else {
                                    for &s in &child.all_macro_ops {
                                        p.note_macro_op(s);
                                    }
                                }
                            }
                            if child.row_mismatch {
                                hazards.push(Hazard::new(tok_hash, None, HazardCause::Other));
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::Other,
                                    true,
                                );
                                mark_innermost_live_hard(&mut cond_stack);
                            } else {
                                let child_summaries = child
                                    .summarize_uncancelled_hazards(any_uncertified_skipped_include);
                                let mut any_non_a5 = false;
                                let mut any_hard_for_a6 = false;
                                let mut first_cause = None;
                                for (_, mut ch_h) in child_summaries {
                                    ch_h.at = tok_hash;
                                    ch_h.from_child_summary = true;
                                    first_cause.get_or_insert(ch_h.cause);
                                    if ch_h.waived_by_a5.is_none() {
                                        any_non_a5 = true;
                                    }
                                    let has_complete_both = ch_h
                                        .waived_by_a5_and_a6
                                        .as_deref()
                                        .is_some_and(|(b5, b6)| {
                                            matches!(b5, A5Deps::Known(..)) && b6.is_admissible()
                                        });
                                    if let Some(d5) = &ch_h.waived_by_a5
                                        && let Some(frame) =
                                            cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        frame.arm_a5_deps.merge(d5);
                                        if ch_h.waived_by_a6.is_none()
                                            && !(matches!(d5.as_ref(), A5Deps::Unknown(_, _))
                                                && has_complete_both)
                                        {
                                            frame.arm_live_a5_deps.merge(d5);
                                        }
                                    }
                                    if let Some(d6) = &ch_h.waived_by_a6
                                        && let Some(frame) =
                                            cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        frame.arm_a6_deps.merge(d6);
                                    }
                                    if let Some(pair) = &ch_h.waived_by_a5_and_a6
                                        && let Some(frame) =
                                            cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                    {
                                        frame.arm_live_a5_deps.merge(&pair.0);
                                        frame.arm_a6_deps.merge(&pair.1);
                                    }
                                    if ch_h.waived_by_a5.is_none()
                                        && ch_h.waived_by_a6.is_none()
                                        && ch_h.waived_by_a5_and_a6.is_none()
                                    {
                                        any_hard_for_a6 = true;
                                    }
                                    hazards.push(ch_h);
                                }
                                if let Some(cause) = first_cause {
                                    mark_innermost_non_guard_non_inert(
                                        &mut cond_stack,
                                        cause,
                                        any_non_a5,
                                    );
                                    if any_hard_for_a6 {
                                        mark_innermost_live_hard(&mut cond_stack);
                                    }
                                }
                            }
                            if child.top_brace_depth != 0
                                || child.top_brace_min < 0
                                || child.has_opaque_top_hot
                            {
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::RuleB1,
                                    true,
                                );
                                if child.has_opaque_top_hot {
                                    mark_innermost_live_hard(&mut cond_stack);
                                } else if let Some(frame) =
                                    cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                {
                                    frame.arm_live_brace_delta = true;
                                }
                            }
                            if child.has_opaque_top_hot {
                                for p in
                                    current_pending_pairs(&mut cond_stack, &mut top_pending_pairs)
                                {
                                    p.taint();
                                }
                            } else {
                                for p in
                                    current_pending_pairs(&mut cond_stack, &mut top_pending_pairs)
                                {
                                    p.add_braces(child.top_brace_depth, child.top_brace_min);
                                }
                            }
                            if let Some(frame) = cond_stack.last_mut()
                                && !frame.is_guard
                            {
                                frame.brace_min =
                                    frame.brace_min.min(frame.brace_depth + child.top_brace_min);
                                frame.brace_depth += child.top_brace_depth;
                            } else {
                                top_brace_min =
                                    top_brace_min.min(top_brace_depth + child.top_brace_min);
                                top_brace_depth += child.top_brace_depth;
                            }
                            at_boundary = child.ends_at_boundary;
                            if child.ends_at_boundary {
                                live_at_boundary = true;
                                live_boundary_a6_deps = A6Deps::None;
                            } else if child.live_ends_at_boundary {
                                live_at_boundary = true;
                                live_boundary_a6_deps = child.live_boundary_a6_deps.clone();
                            } else {
                                live_at_boundary = false;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        } else {
                            has_opaque_macro_effect = true;
                            hazards.push(Hazard::new(tok_hash, None, HazardCause::Other));
                            mark_innermost_non_guard_non_inert(
                                &mut cond_stack,
                                HazardCause::Other,
                                true,
                            );
                            mark_innermost_live_hard(&mut cond_stack);
                            for f in &mut cond_stack {
                                f.chain_opaque_macro_effect = true;
                                for p in &mut f.pending_pairs {
                                    p.taint();
                                }
                            }
                            for p in &mut top_pending_pairs {
                                p.taint();
                            }
                            at_boundary = false;
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    IncOutcome::SkippedOnce | IncOutcome::SkippedGuard { .. } => {
                        skipped_guard_children.push((tok_hash, pp.incs()[inc_idx].file));
                        for f in &mut cond_stack {
                            for p in &mut f.pending_pairs {
                                p.note_guard_skipped_include(table);
                            }
                        }
                        for p in &mut top_pending_pairs {
                            p.note_guard_skipped_include(table);
                        }
                    }
                    IncOutcome::Imported
                    | IncOutcome::NotFound
                    | IncOutcome::DepthLimit
                    | IncOutcome::AfterDepthLimit
                    | IncOutcome::Malformed
                    | IncOutcome::Embedded => {
                        has_opaque_macro_effect = true;
                        hazards.push(Hazard::new(tok_hash, None, HazardCause::Other));
                        mark_innermost_non_guard_non_inert(
                            &mut cond_stack,
                            HazardCause::Other,
                            true,
                        );
                        mark_innermost_live_hard(&mut cond_stack);
                        for f in &mut cond_stack {
                            f.chain_opaque_macro_effect = true;
                            for p in &mut f.pending_pairs {
                                p.taint();
                            }
                        }
                        for p in &mut top_pending_pairs {
                            p.taint();
                        }
                        at_boundary = false;
                        live_at_boundary = false;
                        live_boundary_a6_deps = A6Deps::None;
                    }
                }
                i += 1;
            }
            &ScanEvent::MacroOp { hash, sym, is_define } => {
                dirs.push(DirLoc { hash, witness: None });
                all_macro_ops.insert(sym);
                if is_define {
                    if let Some(frame) = cond_stack.last_mut() {
                        frame.arm_undef_only = ArmUndefState::Other;
                        frame.known_undef.remove(&sym);
                        frame.chain_defined_syms.insert(sym);
                    } else {
                        top_known_undef.remove(&sym);
                    }
                } else if let Some(frame) = cond_stack.last_mut() {
                    if !table.all_unstable && !table.pragma_pushed_or_popped.contains(&sym) {
                        frame.known_undef.insert(sym);
                    }
                    frame.arm_undef_only = match frame.arm_undef_only {
                        ArmUndefState::Empty => ArmUndefState::Undef(sym),
                        ArmUndefState::Undef(prev) if prev == sym => ArmUndefState::Undef(sym),
                        _ => ArmUndefState::Other,
                    };
                } else if !table.all_unstable && !table.pragma_pushed_or_popped.contains(&sym) {
                    top_known_undef.insert(sym);
                }
                for f in &mut cond_stack {
                    f.chain_macro_ops.push(sym);
                    for p in &mut f.pending_pairs {
                        p.note_macro_op(sym);
                    }
                }
                for p in &mut top_pending_pairs {
                    p.note_macro_op(sym);
                }
                i += 1;
            }
            &ScanEvent::InertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                i += 1;
            }
            &ScanEvent::NonInertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                top_known_undef.clear();
                for f in &mut cond_stack {
                    f.known_undef.clear();
                }
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other, true);
                if all_live {
                    mark_innermost_live_hard(&mut cond_stack);
                }
                for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                    p.taint();
                }
                for eq in
                    current_pending_equal_deltas(&mut cond_stack, &mut top_pending_equal_deltas)
                {
                    eq.tainted = true;
                }
                i += 1;
            }
            &ScanEvent::LexError { at } => {
                top_known_undef.clear();
                for f in &mut cond_stack {
                    f.known_undef.clear();
                }
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                    p.taint();
                }
                for eq in
                    current_pending_equal_deltas(&mut cond_stack, &mut top_pending_equal_deltas)
                {
                    eq.tainted = true;
                }
                if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                    frame.arm_has_lex_error = true;
                    frame
                        .arm_non_inert_witness
                        .get_or_insert(((frame.chain, frame.cur_arm), HazardCause::Other));
                    frame
                        .arm_non_inert_a5_witness
                        .get_or_insert(((frame.chain, frame.cur_arm), HazardCause::Other));
                    if all_live {
                        frame.arm_live_hard_hazard = true;
                    }
                } else if all_live {
                    hazards.push(Hazard::new(at, None, HazardCause::Other));
                }
                at_boundary = false;
                if all_live {
                    live_at_boundary = false;
                    live_boundary_a6_deps = A6Deps::None;
                }
                i += 1;
            }
            &ScanEvent::Punct { punct, lo, hi } => {
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                match punct {
                    Punct::LBrace => {
                        for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                            p.add_braces(1, 0);
                        }
                        for eq in current_pending_equal_deltas(
                            &mut cond_stack,
                            &mut top_pending_equal_deltas,
                        ) {
                            eq.depth_to_close += 1;
                        }
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth += 1;
                        } else if all_live {
                            top_brace_depth += 1;
                        }
                        at_boundary = if all_live {
                            declaration_braces.opens.contains(&lo)
                        } else {
                            let scope = skipped_scope_head(&events[..i], interner, table);
                            if let Some(frame) = cond_stack.last_mut() {
                                frame.skipped_scopes.push(scope);
                            }
                            scope
                        };
                        if all_live {
                            if at_boundary {
                                live_at_boundary = true;
                                live_boundary_a6_deps = A6Deps::None;
                            } else if let Some(deps) = declaration_braces.a6_opens.get(&lo) {
                                live_at_boundary = true;
                                live_boundary_a6_deps = deps.clone();
                            } else {
                                live_at_boundary = false;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        }
                    }
                    Punct::RBrace => {
                        for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                            p.add_braces(-1, -1);
                        }
                        let mut any_tainted_eq_close = false;
                        for eq in current_pending_equal_deltas(
                            &mut cond_stack,
                            &mut top_pending_equal_deltas,
                        ) {
                            eq.depth_to_close -= 1;
                            if eq.depth_to_close <= 0 {
                                if eq.tainted {
                                    any_tainted_eq_close = true;
                                } else if let Some(hidx) = eq.hazard_idx {
                                    hazards[hidx].cancelled_after = Some(hi);
                                }
                            }
                        }
                        current_pending_equal_deltas(
                            &mut cond_stack,
                            &mut top_pending_equal_deltas,
                        )
                        .retain(|eq| eq.depth_to_close > 0);
                        if any_tainted_eq_close {
                            mark_innermost_non_guard_non_inert(
                                &mut cond_stack,
                                HazardCause::RuleB1,
                                true,
                            );
                            if all_live {
                                mark_innermost_live_hard(&mut cond_stack);
                            }
                        }
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth -= 1;
                            frame.brace_min = frame.brace_min.min(frame.brace_depth);
                        } else if all_live {
                            top_brace_depth -= 1;
                            top_brace_min = top_brace_min.min(top_brace_depth);
                        }
                        at_boundary = if all_live {
                            declaration_braces.closes.contains(&hi)
                        } else {
                            skipped_scope_close(&mut cond_stack, &mut top_pending_pairs)
                        };
                        if all_live {
                            if at_boundary {
                                live_at_boundary = true;
                                live_boundary_a6_deps = A6Deps::None;
                            } else if let Some(deps) = declaration_braces.a6_closes.get(&hi) {
                                live_at_boundary = true;
                                live_boundary_a6_deps = deps.clone();
                            } else {
                                live_at_boundary = false;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        }
                    }
                    Punct::Semi => {
                        at_boundary = true;
                        if all_live {
                            live_at_boundary = true;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    Punct::LParen => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.paren_depth += 1;
                        }
                        at_boundary = false;
                        if all_live {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    Punct::RParen => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.paren_depth -= 1;
                            if frame.paren_depth < 0 {
                                frame.arm_paren_or_bracket_bad = true;
                            }
                        }
                        at_boundary = false;
                        if all_live {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    Punct::LSquare => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.bracket_depth += 1;
                        }
                        at_boundary = false;
                        if all_live {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    Punct::RSquare => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.bracket_depth -= 1;
                            if frame.bracket_depth < 0 {
                                frame.arm_paren_or_bracket_bad = true;
                            }
                        }
                        at_boundary = false;
                        if all_live {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                    _ => {
                        at_boundary = false;
                        if all_live {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                }
                i += 1;
            }
            &ScanEvent::StringTok { .. }
            | &ScanEvent::PpNumber(_)
            | &ScanEvent::CharLit
            | &ScanEvent::OtherTok => {
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                at_boundary = false;
                if all_live {
                    live_at_boundary = false;
                    live_boundary_a6_deps = A6Deps::None;
                }
                i += 1;
            }
            &ScanEvent::Ident { span, sym } => {
                if let Some(frame) = cond_stack.last_mut() {
                    frame.arm_undef_only = ArmUndefState::Other;
                }
                // `_Pragma("...")` is a preprocessing operator producing zero
                // C++ tokens; preserve `at_boundary` and check arm inertness.
                if sym == pragma_op_sym
                    && let [
                        ScanEvent::Punct { punct: Punct::LParen, .. },
                        ScanEvent::StringTok { pragma_inert, .. },
                        ScanEvent::Punct { punct: Punct::RParen, .. },
                        ..,
                    ] = &events[i + 1..]
                {
                    dirs.push(DirLoc { hash: span.lo, witness: None });
                    if !*pragma_inert {
                        mark_innermost_non_guard_non_inert(
                            &mut cond_stack,
                            HazardCause::Other,
                            true,
                        );
                        if all_live {
                            mark_innermost_live_hard(&mut cond_stack);
                        }
                        for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                            p.taint();
                        }
                        for eq in current_pending_equal_deltas(
                            &mut cond_stack,
                            &mut top_pending_equal_deltas,
                        ) {
                            eq.tainted = true;
                        }
                    }
                    i += 4;
                    continue;
                }

                if is_non_block_head_keyword(interner.as_str(sym))
                    && let Some(frame) = cond_stack.last_mut()
                {
                    frame.arm_has_non_block_head_kw = true;
                }

                // Locally provably `#undef`'d identifier (or identifier outside
                // every closed local `#define`/`#undef` bracket) cannot expand
                // as a macro in any `C'`.
                let locally_undef = !table.all_unstable
                    && !table.pragma_pushed_or_popped.contains(&sym)
                    && cond_stack
                        .last()
                        .map_or(&top_known_undef, |f| &f.known_undef)
                        .contains(&sym);
                let outside_closed_bracket = table.entries.get(&sym).is_some_and(|e| {
                    e.is_provably_undef_at(Some(raw.base), span.lo, any_uncertified_skipped_include)
                });
                if locally_undef || outside_closed_bracket {
                    at_boundary = false;
                    if all_live {
                        live_at_boundary = false;
                        live_boundary_a6_deps = A6Deps::None;
                    }
                    i += 1;
                    continue;
                }

                // Mention = any running-text identifier with a read definition
                // or that is open.
                let Some(entry) = table.entries.get(&sym).filter(|e| e.has_def() || e.is_open())
                else {
                    if table.feature_test_exempted.contains(&sym) {
                        assumptions.push((span.lo, PlacementAssumptions::A3_FEATURE_TEST_OPERAND));
                        all_assumptions.insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                    }
                    if let Some(deps) = table.observed_ft_arms.get(&sym) {
                        observed_ft_a6.push((span.lo, deps.clone()));
                        all_observed_ft_a6.merge(deps);
                    }
                    at_boundary = false;
                    if all_live {
                        live_at_boundary = false;
                        live_boundary_a6_deps = A6Deps::None;
                    }
                    i += 1;
                    continue;
                };

                if (entry.has_scope_keyword || entry.has_type_head_keyword)
                    && let Some(frame) = cond_stack.last_mut()
                {
                    frame.arm_has_non_block_head_kw = true;
                }

                let mut is_hot = entry.hot;
                let mut is_hot_a5 = entry.hot_a5;
                let mut mention_a5_deps =
                    if entry.hot && !entry.hot_a5 { entry.a5_deps.clone() } else { A5Deps::None };
                let mut hot_cause = entry.hot_cause;
                let mut is_unstable = entry.unstable || table.all_unstable;
                let mut is_unstable_a6 = entry.unstable_a6
                    || table.all_unstable
                    || (!entry.a6_deps.is_none()
                        && !all_defs_precede_use(
                            sm,
                            index,
                            prefix_order,
                            &entry.executed,
                            raw.base,
                            span.lo,
                        ));
                let mut mention_a6_deps =
                    if is_unstable_a6 { A6Deps::None } else { entry.a6_deps.clone() };
                let mut witness = entry.unstable_witness.or(table.all_unstable_witness);

                let mut numeric_arms = A6Deps::None;
                // Always scan every paren group that directly follows `n`.
                let mut next_i = i + 1;
                let mut mention_hi = span.hi;
                let mut num_groups = 0u32;
                let mut all_groups_literal_only = true;
                let mut first_group_pp_mask = 0u64;
                let mut first_group_all_pp = false;
                let mut arg_hot = false;
                let mut arg_unstable = false;
                let mut arg_stopped = false;
                let mut arg_scope_kw_or_bracket = false;
                let mut arg_macro_mention = false;
                let mut arg_boundary_hazard = false;
                let mut arg_via_a6_ok = true;
                let mut arg_used_guarded_alias = false;
                let mut arg_via_a6_a5 = A5Deps::None;
                let mut arg_via_a6_a6 = A6Deps::None;
                while matches!(
                    events.get(next_i),
                    Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                ) {
                    num_groups += 1;
                    let arg_scan = scan_macro_group(
                        events,
                        next_i,
                        interner,
                        table,
                        va_opt_sym,
                        false,
                        Some(guarded_alias_proofs),
                        Some(raw.base),
                        any_uncertified_skipped_include,
                        entry.stable_numeric_wrapper().then_some(&mut numeric_arms),
                    );
                    next_i = arg_scan.end_i;
                    if let Some(ehi) = arg_scan.end_hi {
                        mention_hi = ehi;
                    }
                    if num_groups == 1 {
                        first_group_pp_mask = arg_scan.piece_pp_mask;
                        first_group_all_pp = arg_scan.all_pieces_end_pp_number;
                    }
                    all_groups_literal_only &= arg_scan.literal_only;
                    if let Some(c) = arg_scan.hot_cause {
                        arg_hot = true;
                        is_hot = true;
                        if hot_cause.is_none() {
                            hot_cause = Some(c);
                        }
                    }
                    if arg_scan.hot_a5_cause.is_some() {
                        is_hot_a5 = true;
                    }
                    mention_a5_deps.merge(&arg_scan.a5_deps);
                    arg_via_a6_ok &= arg_scan.a5_via_a6_ok;
                    arg_used_guarded_alias |= arg_scan.used_guarded_alias;
                    arg_via_a6_a5.merge(&arg_scan.a5_via_a6_a5);
                    arg_via_a6_a6.merge(&arg_scan.a5_via_a6_a6);
                    if arg_scan.has_unstable {
                        arg_unstable = true;
                        is_unstable = true;
                        if witness.is_none() {
                            witness = arg_scan.unstable_witness;
                        }
                    }
                    if arg_scan.has_unstable_a6 || arg_scan.stopped_early {
                        is_unstable_a6 = true;
                    } else {
                        mention_a6_deps.merge(&arg_scan.a6_deps);
                    }
                    if arg_scan.has_scope_keyword || arg_scan.bracket_unbalanced {
                        arg_scope_kw_or_bracket = true;
                    }
                    if arg_scan.has_macro_mention {
                        arg_macro_mention = true;
                    }
                    if arg_scan.has_boundary_arg_hazard {
                        arg_boundary_hazard = true;
                    }
                    if (arg_scan.has_scope_keyword || arg_scan.has_non_block_head_kw)
                        && let Some(frame) = cond_stack.last_mut()
                    {
                        frame.arm_has_non_block_head_kw = true;
                    }
                    if arg_scan.stopped_early {
                        arg_stopped = true;
                        break;
                    }
                }

                // Rule P static paste closure: if `n` is an otherwise-Fixed,
                // Rule-B-clean user `##` macro and every `##` chain evaluates
                // statically (with raw argument tokens per `[cpp.concat]`) to a
                // single identifier/pp-number that is neither Open nor Hot /
                // Unstable / paste* / function-like, the mention is Identical.
                let static_paste_closed = entry.static_paste_eligible
                    && !arg_hot
                    && !arg_unstable
                    && !arg_stopped
                    && entry.first_canon.as_ref().is_some_and(|canon| {
                        eval_static_paste_mention(
                            sm,
                            interner,
                            opts,
                            table,
                            pragma_op_sym,
                            va_opt_sym,
                            defined_sym,
                            canon,
                            events,
                            i + 1,
                            num_groups,
                        )
                    });
                if num_groups == 0
                    && let Some((arms, extra_a)) = table.numeric_mentions.get(&sym)
                {
                    numeric_arms.merge(arms);
                    if !extra_a.is_empty() {
                        assumptions.push((span.lo, *extra_a));
                        all_assumptions.insert(*extra_a);
                    }
                    is_hot_a5 = false;
                    mention_a5_deps = A5Deps::single(interner.as_str(sym));
                } else if static_paste_closed {
                    is_hot = false;
                    is_hot_a5 = false;
                    mention_a5_deps = A5Deps::None;
                    hot_cause = None;
                    is_unstable = false;
                    is_unstable_a6 = false;
                    mention_a6_deps = A6Deps::None;
                    witness = None;
                } else if entry.a7_closed {
                    if table.a7.as_ref().is_some_and(|a| !a.use_site(false, span.lo)) {
                        is_hot = true;
                        is_hot_a5 = true;
                        is_unstable = true;
                        is_unstable_a6 = true;
                        hot_cause = Some(HazardCause::UserPaste);
                    }
                } else if entry.paste_star {
                    // Rule P on `n` itself: if `paste*(n)` holds, it must be closed
                    // (not `unclosable_paste`, either bare with `!any_func_like` or
                    // literal-only groups with every LHS-of-`##` argument ending in
                    // a `pp-number`).
                    let closed = !entry.unclosable_paste
                        && if num_groups == 0 {
                            !entry.any_func_like
                        } else if entry.paste_lhs_all {
                            num_groups == 1 && all_groups_literal_only && first_group_all_pp
                        } else if entry.paste_lhs_params != 0 {
                            num_groups == 1
                                && all_groups_literal_only
                                && (first_group_pp_mask & entry.paste_lhs_params)
                                    == entry.paste_lhs_params
                        } else {
                            all_groups_literal_only
                        };
                    if !closed {
                        is_hot = true;
                        is_hot_a5 = true;
                        if hot_cause.is_none() {
                            hot_cause = Some(if entry.is_platform() {
                                HazardCause::PlatformPaste
                            } else {
                                HazardCause::UserPaste
                            });
                        }
                    }
                }

                // Rule 3 paired linkage/scope macros (`C_BEGIN` / `C_END`, WP-5274):
                // handle exact 1-to-1 arm-matched unstable opener and closer mentions
                // before ordinary Hot/Unstable emission (Fixed macros inside a
                // confirmed include guard are NOT paired-cancelled).
                if is_unstable && num_groups == 0 && !arg_hot && !arg_stopped {
                    // Check closer first (matches top pending paired macro opener).
                    if let Some(csig) = paired_macro_closers.get(&sym)
                        && all_defs_precede_use(
                            sm,
                            index,
                            prefix_order,
                            &csig.def_sites,
                            raw.base,
                            span.lo,
                        )
                    {
                        let parent_pending =
                            current_pending_pairs(&mut cond_stack, &mut top_pending_pairs);
                        let matched_close = matches!(
                            parent_pending.last(),
                            Some(PendingPair::Macro {
                                sig,
                                between_brace_depth,
                                between_brace_min,
                                between_tainted,
                                ..
                            }) if !between_tainted
                                && *between_brace_depth == 0
                                && *between_brace_min >= 0
                                && sig.arms == csig.arms
                        );
                        if matched_close {
                            let (mut pair_a5_deps, open_uses_helper) = match parent_pending.pop() {
                                Some(PendingPair::Macro { hazard_idx, sig: osig, .. }) => {
                                    let mut deps = osig.a5_deps;
                                    deps.merge(&csig.a5_deps);
                                    if let Some(hidx) = hazard_idx {
                                        if deps.is_none() {
                                            hazards[hidx].cancelled_after = Some(mention_hi);
                                        } else {
                                            hazards[hidx].cancelled_after_a5 =
                                                Some((mention_hi, Box::new(deps.clone())));
                                        }
                                    }
                                    (deps, osig.uses_helper)
                                }
                                _ => (csig.a5_deps.clone(), false),
                            };
                            pair_a5_deps.merge(&csig.a5_deps);
                            let needs_a5 = !pair_a5_deps.is_none();
                            let uses_helper = open_uses_helper || csig.uses_helper;
                            let mut a = PlacementAssumptions::R1_PAIRED_CHAINS;
                            if uses_helper {
                                a.insert(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO);
                            }
                            assumptions.push((mention_hi, a));
                            all_assumptions.insert(a);
                            if needs_a5 && !all_live {
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::OpenByTest,
                                    any_uncertified_skipped_include,
                                );
                                if !any_uncertified_skipped_include
                                    && let Some(frame) =
                                        cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                {
                                    frame.arm_a5_deps.merge(&pair_a5_deps);
                                }
                            }
                            let boundary_ok = at_boundary && csig.boundary_preserving;
                            let mention_a6 = (!is_unstable_a6 && !mention_a6_deps.is_none())
                                .then(|| Box::new(mention_a6_deps.clone()));
                            mentions.push(MentionRecord {
                                lo: span.lo,
                                hi: mention_hi,
                                unstable: !boundary_ok,
                                witness: if boundary_ok && !needs_a5 { None } else { witness },
                                matched_paired_closer: boundary_ok && !needs_a5,
                                matched_paired_closer_a5: (boundary_ok && needs_a5)
                                    .then(|| Box::new(pair_a5_deps)),
                                guaranteed_boundary: false,
                                a6_deps: mention_a6,
                                numeric_fallback_waiver: None,
                            });
                            at_boundary = boundary_ok;
                            if all_live {
                                live_at_boundary = boundary_ok;
                                if boundary_ok {
                                    live_boundary_a6_deps = A6Deps::None;
                                }
                            }
                            i = next_i;
                            continue;
                        }
                    }
                    // Check opener (`C_BEGIN`): push onto pending pair stack and record
                    // a hazard active strictly between `C_BEGIN` and `C_END`.
                    if let Some(osig) = paired_macro_openers.get(&sym)
                        && all_defs_precede_use(
                            sm,
                            index,
                            prefix_order,
                            &osig.def_sites,
                            raw.base,
                            span.lo,
                        )
                    {
                        let w = witness.or_else(|| {
                            cond_stack
                                .iter()
                                .rev()
                                .find(|f| !f.is_guard)
                                .map(|f| (f.chain, f.cur_arm))
                        });
                        let opener_a6 = (!is_unstable_a6 && !mention_a6_deps.is_none())
                            .then(|| mention_a6_deps.clone());
                        let hazard_idx = if all_live {
                            let hidx = hazards.len();
                            hazards.push(
                                Hazard::new(span.lo, w, HazardCause::RuleB1)
                                    .with_a6(opener_a6.clone()),
                            );
                            Some(hidx)
                        } else {
                            None
                        };
                        current_pending_pairs(&mut cond_stack, &mut top_pending_pairs).push(
                            PendingPair::Macro {
                                hazard_idx,
                                witness: w,
                                sig: osig.clone(),
                                between_brace_depth: 0,
                                between_brace_min: 0,
                                between_tainted: false,
                            },
                        );
                        mentions.push(MentionRecord {
                            lo: span.lo,
                            hi: mention_hi,
                            unstable: true,
                            witness: w,
                            matched_paired_closer: false,
                            matched_paired_closer_a5: None,
                            guaranteed_boundary: false,
                            a6_deps: opener_a6.map(Box::new),
                            numeric_fallback_waiver: None,
                        });
                        // Opener expands either to `{` (boundary) or empty (preserves `at_boundary`).
                        i = next_i;
                        continue;
                    }
                }

                // Rule 1 function-like call-site check for unstable user macros
                // and open macros invoked with arguments: every argument slice
                // must be balanced with no scope keywords or Hot mentions.
                if (!entry.is_platform()
                    && entry.user_def
                    && is_unstable
                    && entry.any_func_like
                    && (num_groups == 0 || arg_stopped || arg_scope_kw_or_bracket))
                    || (entry.is_effective_open()
                        && num_groups > 0
                        && (arg_stopped || arg_scope_kw_or_bracket))
                {
                    is_hot = true;
                    is_hot_a5 = true;
                    if hot_cause.is_none() {
                        hot_cause = Some(HazardCause::Other);
                    }
                }

                if is_hot
                    && entry.has_scope_keyword
                    && !table.pragma_pushed_or_popped.contains(&sym)
                    && compiler_call::specifier_mention(
                        interner,
                        table,
                        entry,
                        events,
                        i,
                        at_boundary,
                    )
                {
                    is_hot = false;
                    is_hot_a5 = false;
                    mention_a5_deps = A5Deps::None;
                    hot_cause = None;
                }

                let is_hot_a5_before_skipped_inc = is_hot_a5;

                // Combine A5+A6 closure proofs for guarded skipped-alias
                // macros (WP-5317) across the mention head and argument groups.
                let mut mention_via_a6_ok =
                    !is_hot_a5_before_skipped_inc && arg_via_a6_ok && !arg_stopped;
                let mut mention_used_guarded_alias = arg_used_guarded_alias;
                let mut mention_via_a6_a5 = arg_via_a6_a5;
                let mut mention_via_a6_a6 = arg_via_a6_a6;
                if mention_via_a6_ok && entry.hot && !entry.hot_a5 {
                    if matches!(entry.a5_deps, A5Deps::Unknown(_, _)) {
                        if num_groups == 0
                            && let Some((closed_a5, guard_a6)) = guarded_alias_proofs.get(&sym)
                        {
                            mention_used_guarded_alias = true;
                            mention_via_a6_a5.merge(closed_a5);
                            mention_via_a6_a6.merge(guard_a6);
                        } else {
                            mention_via_a6_ok = false;
                        }
                    } else {
                        mention_via_a6_a5.merge(&entry.a5_deps);
                    }
                }

                // If an uncertified skipped `#include` exists in the unit, fail
                // closed on unstable user macros rather than assuming all
                // definitions were observed.
                let mut a6_needs_skipped_incs = false;
                if any_uncertified_skipped_include
                    && !entry.is_platform()
                    && entry.user_def
                    && is_unstable
                {
                    is_hot = true;
                    is_hot_a5 = true;
                    a6_needs_skipped_incs = true;
                    if hot_cause.is_none() {
                        hot_cause = Some(HazardCause::SkippedInclude);
                    }
                }
                if !is_unstable_a6 && a6_needs_skipped_incs {
                    mention_a6_deps.merge(all_non_live_skipped_includes);
                }
                if mention_used_guarded_alias && mention_via_a6_ok && a6_needs_skipped_incs {
                    mention_via_a6_a6.merge(all_non_live_skipped_includes);
                }
                let mention_a5_and_a6: Option<(A5Deps, A6Deps)> = (mention_used_guarded_alias
                    && mention_via_a6_ok
                    && matches!(&mention_via_a6_a5, A5Deps::Known(..))
                    && matches!(&mention_via_a6_a6, A6Deps::Known(known) if !known.is_empty()))
                .then_some((mention_via_a6_a5, mention_via_a6_a6));

                // Record Rule 1 (`R2_HEAD_NEUTRAL_MACRO`) and Rule 2
                // (`A3_FEATURE_TEST_OPERAND`) assumptions when a non-platform
                // unstable user macro is certified non-Hot at this mention.
                if !is_hot && !entry.is_platform() && entry.user_def && is_unstable {
                    let mut a = PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO;
                    if entry.uses_ft_exempted {
                        a.insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                    }
                    assumptions.push((span.lo, a));
                    all_assumptions.insert(a);
                } else if !is_hot && entry.uses_ft_exempted {
                    assumptions.push((span.lo, PlacementAssumptions::A3_FEATURE_TEST_OPERAND));
                    all_assumptions.insert(PlacementAssumptions::A3_FEATURE_TEST_OPERAND);
                }
                if !entry.observed_ft_a6.is_none() {
                    observed_ft_a6.push((span.lo, entry.observed_ft_a6.clone()));
                    all_observed_ft_a6.merge(&entry.observed_ft_a6);
                }

                // Locally-Fixed or closed-bracket, non-hot, Rule-B-clean user
                // macro invocation whose expansion is guaranteed to end at a
                // complete declaration boundary (`;` or complete namespace/
                // linkage/function-definition `}`) in every configuration `C'`,
                // with clean non-macro arguments (WP-5275, WP-5334).
                let arg_boundary_clean = !arg_hot
                    && !arg_stopped
                    && !arg_scope_kw_or_bracket
                    && !arg_macro_mention
                    && !arg_boundary_hazard;
                // An object-like macro directly followed by a `(` group in
                // running text may end in a function-like macro name that
                // rescan invokes with that group, so it never establishes or
                // preserves a declaration boundary.
                let obj_followed_by_paren = !entry.any_func_like && num_groups != 0;
                let func_bad_call = entry.any_func_like && (!arg_boundary_clean || num_groups != 1);
                let boundary_call_shape_ok = !obj_followed_by_paren && !func_bad_call;
                let guaranteed_boundary = !is_hot
                    && boundary_call_shape_ok
                    && entry.user_def
                    && !entry.unstable_local
                    && !entry.paste_star
                    && !entry.breaks_b()
                    && matches!(entry.guaranteed_boundary_effect, BoundaryEffect::EndsAtBoundary);

                let mention_a6_opt = (is_unstable && !is_unstable_a6 && !mention_a6_deps.is_none())
                    .then(|| Box::new(mention_a6_deps.clone()));

                let numeric_fallback_waiver = if is_unstable
                    && num_groups == 0
                    && !arg_hot
                    && !arg_unstable
                    && !arg_stopped
                    && !entry.hot_a5
                    && !entry.any_func_like
                    && !entry.unclosable_paste
                    && !table.all_unstable
                    && !table.pragma_pushed_or_popped.contains(&sym)
                    && numeric_fallback_candidates.contains(&sym)
                {
                    Some(Box::new((interner.as_str(sym).to_owned(), mention_a5_deps.clone())))
                } else {
                    None
                };

                mentions.push(MentionRecord {
                    lo: span.lo,
                    hi: mention_hi,
                    unstable: is_unstable,
                    witness,
                    matched_paired_closer: false,
                    matched_paired_closer_a5: None,
                    guaranteed_boundary,
                    a6_deps: mention_a6_opt,
                    numeric_fallback_waiver,
                });

                // X5: try the same mention (including all argument groups)
                // on the observed table only after the ordinary checks fail.
                let projected = if all_live && is_hot && is_hot_a5 && !arg_stopped && is_unstable_a6
                {
                    let site = observed::Use {
                        sm,
                        pp,
                        arms: cond_arm_map,
                        index,
                        prefix: prefix_order,
                        syms: interner,
                        table,
                        base: raw.base,
                        at: span.lo,
                    };
                    site.prove(events, i, next_i, &cond_stack, va_opt_sym).and_then(
                        |(a5, mut arms)| {
                            if any_uncertified_skipped_include {
                                if all_non_live_skipped_includes.is_none() {
                                    return None;
                                }
                                arms.merge(all_non_live_skipped_includes);
                            }
                            arms.into_waiver().map(|deps| (a5, deps))
                        },
                    )
                } else {
                    None
                };

                // R1: check `Hot` mention inside any non-guard conditional arm.
                let cause = hot_cause.unwrap_or(HazardCause::Other);
                if is_hot
                    && let Some(frame) = cond_stack.last_mut()
                    && !frame.is_guard
                {
                    if all_live
                        && !is_unstable
                        && num_groups == 0
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        for p in &mut frame.pending_pairs {
                            p.add_braces(d, m);
                        }
                        if d != 0 || m < 0 {
                            for eq in &mut frame.pending_equal_deltas {
                                eq.tainted = true;
                            }
                        }
                        frame.brace_min = frame.brace_min.min(frame.brace_depth + m);
                        frame.brace_depth += d;
                        frame.used_live_fixed_macro = true;
                    } else {
                        for p in &mut frame.pending_pairs {
                            p.taint();
                        }
                        if is_hot_a5 || any_uncertified_skipped_include || !numeric_arms.is_none() {
                            for eq in &mut frame.pending_equal_deltas {
                                eq.tainted = true;
                            }
                        }
                        frame
                            .arm_non_inert_witness
                            .get_or_insert(((frame.chain, frame.cur_arm), cause));
                        if is_hot_a5 || any_uncertified_skipped_include || !numeric_arms.is_none() {
                            frame
                                .arm_non_inert_a5_witness
                                .get_or_insert(((frame.chain, frame.cur_arm), cause));
                        } else {
                            frame.arm_a5_deps.merge(&mention_a5_deps);
                        }
                        if all_live {
                            if !numeric_arms.is_none() && !is_hot_a5 {
                                frame.arm_live_a5_deps.merge(&mention_a5_deps);
                                frame.arm_a6_deps.merge(&numeric_arms);
                            } else if !is_unstable_a6 && !mention_a6_deps.is_none() {
                                frame.arm_a6_deps.merge(&mention_a6_deps);
                                if entry.live_user_def && entry.live_breaks_b {
                                    frame.arm_live_brace_delta = true;
                                }
                            } else if let Some((closed_a5, guard_a6)) = &mention_a5_and_a6 {
                                frame.arm_live_a5_deps.merge(closed_a5);
                                frame.arm_a6_deps.merge(guard_a6);
                            } else if let Some((a5, arms)) = &projected {
                                frame.arm_a6_deps.merge(arms);
                                frame.arm_live_a5_deps.merge(a5);
                            } else if !is_hot_a5 {
                                frame.arm_live_a5_deps.merge(&mention_a5_deps);
                            } else {
                                frame.arm_live_hard_hazard = true;
                            }
                        }
                    }
                } else if all_live {
                    if !is_unstable
                        && num_groups == 0
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                            p.add_braces(d, m);
                        }
                        if d != 0 || m < 0 {
                            for eq in current_pending_equal_deltas(
                                &mut cond_stack,
                                &mut top_pending_equal_deltas,
                            ) {
                                eq.tainted = true;
                            }
                        }
                        top_brace_min = top_brace_min.min(top_brace_depth + m);
                        top_brace_depth += d;
                    } else if is_hot {
                        for p in current_pending_pairs(&mut cond_stack, &mut top_pending_pairs) {
                            p.taint();
                        }
                        if is_hot_a5 || any_uncertified_skipped_include || !numeric_arms.is_none() {
                            for eq in current_pending_equal_deltas(
                                &mut cond_stack,
                                &mut top_pending_equal_deltas,
                            ) {
                                eq.tainted = true;
                            }
                            if (is_unstable_a6 || mention_a6_deps.is_none())
                                && mention_a5_and_a6.is_none()
                            {
                                has_opaque_top_hot = true;
                            }
                        }
                    }
                }

                // R2: shared-text `Hot && Unstable` mention (live text).
                if all_live && is_hot && is_unstable {
                    let w = witness.or_else(|| {
                        cond_stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm))
                    });
                    let a5_ok = !is_hot_a5 && !any_uncertified_skipped_include;
                    let a5_via_a6_ok = !is_hot_a5
                        && any_uncertified_skipped_include
                        && !all_non_live_skipped_includes.is_none();
                    let a6_ok = !is_unstable_a6 && mention_a6_deps.is_admissible();
                    let h = if !numeric_arms.is_none() && !is_hot_a5 {
                        Hazard::a5_and_a6_waivable(span.lo, w, cause, mention_a5_deps, numeric_arms)
                    } else if a5_ok {
                        Hazard::a5_waivable(span.lo, w, cause, mention_a5_deps)
                            .with_a6(a6_ok.then_some(mention_a6_deps.clone()))
                            .with_a5_and_a6(mention_a5_and_a6.clone())
                    } else if a6_ok {
                        Hazard::a6_waivable(span.lo, w, cause, mention_a6_deps.clone())
                    } else if let Some((closed_a5, guard_a6)) = mention_a5_and_a6 {
                        Hazard::a5_and_a6_waivable(span.lo, w, cause, closed_a5, guard_a6)
                    } else if let Some((a5, arms)) = projected {
                        if a5.is_none() {
                            Hazard::a6_waivable(span.lo, w, cause, arms)
                        } else {
                            Hazard::a5_and_a6_waivable(span.lo, w, cause, a5, arms)
                        }
                    } else if a5_via_a6_ok {
                        Hazard::a5_and_a6_waivable(
                            span.lo,
                            w,
                            cause,
                            mention_a5_deps,
                            all_non_live_skipped_includes.clone(),
                        )
                    } else {
                        Hazard::new(span.lo, w, cause)
                    };
                    hazards.push(h);
                }

                // Update declaration-boundary state.
                if !is_unstable && !entry.paste_star {
                    let eff = if obj_followed_by_paren
                        || (func_bad_call
                            && matches!(
                                entry.boundary_effect,
                                BoundaryEffect::EndsAtBoundary | BoundaryEffect::PreservesBoundary
                            )) {
                        BoundaryEffect::NonBoundary
                    } else {
                        entry.boundary_effect
                    };
                    match eff {
                        BoundaryEffect::Transparent | BoundaryEffect::PreservesBoundary => {}
                        BoundaryEffect::EndsAtBoundary => {
                            at_boundary = true;
                            if all_live {
                                live_at_boundary = true;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        }
                        BoundaryEffect::NonBoundary => {
                            at_boundary = false;
                            if all_live {
                                live_at_boundary = false;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        }
                    }
                } else if static_paste_closed
                    && boundary_call_shape_ok
                    && entry
                        .first_canon
                        .as_ref()
                        .is_some_and(|c| table.canon_ends_at_boundary(interner, c, true))
                {
                    at_boundary = true;
                    if all_live {
                        live_at_boundary = true;
                        live_boundary_a6_deps = A6Deps::None;
                    }
                } else {
                    at_boundary = guaranteed_boundary;
                    if all_live {
                        if guaranteed_boundary {
                            live_at_boundary = true;
                            live_boundary_a6_deps = A6Deps::None;
                        } else if !is_unstable_a6
                            && !mention_a6_deps.is_none()
                            && entry.live_user_def
                            && let Some(lcanon) = &entry.live_first_canon
                        {
                            if lcanon.tokens.is_empty() && !obj_followed_by_paren {
                                if live_at_boundary {
                                    live_boundary_a6_deps.merge(&mention_a6_deps);
                                }
                            } else if !lcanon.tokens.is_empty()
                                && boundary_call_shape_ok
                                && table.canon_ends_at_boundary(interner, lcanon, false)
                            {
                                live_at_boundary = true;
                                live_boundary_a6_deps = mention_a6_deps;
                            } else {
                                live_at_boundary = false;
                                live_boundary_a6_deps = A6Deps::None;
                            }
                        } else {
                            live_at_boundary = false;
                            live_boundary_a6_deps = A6Deps::None;
                        }
                    }
                }

                i = next_i;
            }
        }
    }

    if !top_pending_pairs.is_empty() || !top_pending_equal_deltas.is_empty() {
        has_opaque_top_hot = true;
    }

    // Unterminated conditional chains are non-inert at their opener.
    let mut unterminated: Vec<Hazard> = Vec::new();
    for frame in cond_stack {
        let h = Hazard::new(frame.chain_lo, Some((frame.chain, frame.cur_arm)), HazardCause::Other);
        hazards.push(h.clone());
        unterminated.push(h);
    }

    hazards.sort_unstable_by_key(|h| h.at);
    unterminated.sort_unstable_by_key(|h| h.at);
    macro_ops.sort_by_key(|op| op.hash);
    assumptions.sort_by_key(|&(loc, _)| loc);
    observed_ft_a6.sort_by_key(|(loc, _)| *loc);

    InstanceScan {
        row_mismatch: false,
        hazards,
        unterminated,
        dirs,
        cond_rows,
        cond_boundary,
        cond_boundary_a6,
        closed_chains,
        mentions,
        entered_children,
        entered_sys_children,
        skipped_guard_children,
        ends_at_boundary: at_boundary,
        live_ends_at_boundary: live_at_boundary,
        live_boundary_a6_deps,
        top_brace_depth,
        top_brace_min,
        has_opaque_top_hot,
        sound_guard_opener,
        shield_at,
        a6_sound_guard,
        dead_ifndef_guard: raw.dead_ifndef_guard,
        macro_ops,
        all_macro_ops,
        has_opaque_macro_effect,
        assumptions,
        all_assumptions,
        observed_ft_a6,
        all_observed_ft_a6,
    }
}

/// Evaluates every `##` chain in a single-definition, otherwise-Fixed,
/// Rule-B-clean user macro against the mention's raw argument tokens (matching
/// `[cpp.concat]`, where `##` operands are unexpanded). Returns `true` iff
/// every chain yields a single valid identifier or `pp-number` token (lexed
/// with `kiln_lex::Lexer`) that is neither Open nor Hot / Unstable / `paste*` /
/// function-like / special preprocessing operator.
#[allow(clippy::too_many_arguments)]
fn eval_static_paste_mention(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    canon: &CanonDef,
    events: &[ScanEvent],
    lparen_i: usize,
    num_groups: u32,
) -> bool {
    let args: Vec<&[ScanEvent]> = if canon.func_like {
        if num_groups != 1 {
            return false;
        }
        let Some(pieces) = split_mention_group_raw_args(events, lparen_i) else {
            return false;
        };
        if canon.params.is_empty() {
            if pieces.len() != 1 || !pieces[0].is_empty() {
                return false;
            }
            Vec::new()
        } else {
            if pieces.len() != canon.params.len() {
                return false;
            }
            pieces
        }
    } else {
        if num_groups != 0 {
            return false;
        }
        Vec::new()
    };

    let toks = &canon.tokens;
    let mut saw_paste = false;
    let mut k = 0usize;
    while k < toks.len() {
        if matches!(toks[k], CanonTok::Punct(Punct::HashHash)) {
            // Leading `##` is ill-formed.
            return false;
        }
        if k + 1 < toks.len() && matches!(toks[k + 1], CanonTok::Punct(Punct::HashHash)) {
            saw_paste = true;
            let mut buf = String::new();
            let mut idx = k;
            loop {
                if !append_paste_operand(sm, interner, opts, canon, &args, &toks[idx], &mut buf) {
                    return false;
                }
                if idx + 1 < toks.len() && matches!(toks[idx + 1], CanonTok::Punct(Punct::HashHash))
                {
                    if idx + 2 >= toks.len() {
                        // Trailing `##` is ill-formed.
                        return false;
                    }
                    idx += 2;
                } else {
                    break;
                }
            }
            if !pasted_result_is_closed(
                interner,
                opts,
                table,
                pragma_op_sym,
                va_opt_sym,
                defined_sym,
                &buf,
            ) {
                return false;
            }
            k = idx + 1;
        } else {
            k += 1;
        }
    }
    saw_paste
}

/// Splits a balanced `(...)` group starting at `lparen_i` into its raw
/// top-level comma-separated argument slices.
fn split_mention_group_raw_args(
    events: &[ScanEvent],
    lparen_i: usize,
) -> Option<Vec<&[ScanEvent]>> {
    if !matches!(events.get(lparen_i), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        return None;
    }
    let mut pieces = Vec::new();
    let mut piece_start = lparen_i + 1;
    let mut depth = 1u32;
    let mut j = lparen_i + 1;
    while j < events.len() {
        match &events[j] {
            ScanEvent::Punct { punct: Punct::LParen, .. } => depth += 1,
            ScanEvent::Punct { punct: Punct::RParen, .. } => {
                depth -= 1;
                if depth == 0 {
                    pieces.push(&events[piece_start..j]);
                    return Some(pieces);
                }
            }
            ScanEvent::Punct { punct: Punct::Comma, .. } if depth == 1 => {
                pieces.push(&events[piece_start..j]);
                piece_start = j + 1;
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn append_paste_operand(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    canon: &CanonDef,
    args: &[&[ScanEvent]],
    tok: &CanonTok,
    buf: &mut String,
) -> bool {
    match tok {
        CanonTok::Ident(sym) => {
            if let Some(pidx) = canon.params.iter().position(|&p| p == *sym) {
                // Fail closed on empty `##` operands and multi-token/non-ident/non-pp-number
                // operands (no placemarker pasting).
                match args[pidx] {
                    [ScanEvent::Ident { sym: asym, .. }] => {
                        buf.push_str(interner.as_str(*asym));
                        true
                    }
                    [ScanEvent::PpNumber(span)] => {
                        let Some(raw) = sm.span_text(*span) else {
                            return false;
                        };
                        if raw.contains('\\') {
                            return false;
                        }
                        buf.push_str(&kiln_lex::clean(raw, TokKind::PpNumber, opts.trigraphs));
                        true
                    }
                    _ => false,
                }
            } else {
                buf.push_str(interner.as_str(*sym));
                true
            }
        }
        CanonTok::PpNumber(s) => {
            buf.push_str(s);
            true
        }
        CanonTok::Punct(_) | CanonTok::Other(_) => false,
    }
}

/// Scope-relevant C++ keywords that must never be certified when formed by `##`.
fn is_scope_keyword(s: &str) -> bool {
    matches!(s, "namespace" | "extern" | "inline" | "using" | "export" | "module" | "import")
}

/// Type / template declaration-head keywords disallowed inside equal-delta
/// conditional arms (WP-5275).
fn is_type_head_keyword(s: &str) -> bool {
    matches!(s, "class" | "struct" | "union" | "enum" | "template")
}

/// Any declaration-context head keyword (scope, linkage, export, module, or
/// type/template head) forbidden inside equal-delta conditional arms (WP-5275).
fn is_non_block_head_keyword(s: &str) -> bool {
    matches!(
        s,
        "namespace"
            | "extern"
            | "export"
            | "class"
            | "struct"
            | "union"
            | "enum"
            | "module"
            | "import"
            | "template"
    )
}

/// Skips a balanced `(...)` group in canonical tokens starting at `toks[lparen]`,
/// returning the index just past the matching `)`.
fn skip_balanced_canon_parens(toks: &[CanonTok], lparen: usize) -> Option<usize> {
    if !matches!(toks.get(lparen), Some(CanonTok::Punct(Punct::LParen))) {
        return None;
    }
    let mut depth = 1u32;
    let mut j = lparen + 1;
    while j < toks.len() && depth > 0 {
        match toks[j] {
            CanonTok::Punct(Punct::LParen) => depth += 1,
            CanonTok::Punct(Punct::RParen) => depth -= 1,
            _ => {}
        }
        j += 1;
    }
    (depth == 0).then_some(j)
}

/// Type-definition keywords whose `{ ... }` requires a trailing `;` (WP-5334).
fn is_type_def_keyword(s: &str) -> bool {
    matches!(s, "class" | "struct" | "union" | "enum")
}

/// Declaration-specifier qualifiers and storage/function specifiers that never
/// act as a function declarator name (WP-5334).
fn is_decl_spec_qualifier(s: &str) -> bool {
    matches!(
        s,
        "const"
            | "volatile"
            | "inline"
            | "static"
            | "extern"
            | "constexpr"
            | "consteval"
            | "constinit"
            | "virtual"
            | "explicit"
            | "friend"
            | "mutable"
            | "thread_local"
            | "register"
            | "typename"
            | "restrict"
            | "__restrict"
            | "__restrict__"
            | "__inline"
            | "__inline__"
            | "__extension__"
    )
}

/// Builtin type keywords that set a type specifier without acting as a function
/// declarator name (preventing `int (n) {}` / `const int (n) {}`, WP-5334).
fn is_builtin_type_keyword(s: &str) -> bool {
    matches!(
        s,
        "auto"
            | "void"
            | "bool"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "wchar_t"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "__int128"
            | "__float128"
            | "_Bool"
            | "_Complex"
            | "_Imaginary"
    )
}

/// Parenthesized type-specifier keywords (`decltype(...)`, `typeof(...)`) whose
/// balanced `(...)` is a type specifier, never a function parameter list (WP-5334).
fn is_paren_type_spec_keyword(s: &str) -> bool {
    matches!(s, "decltype" | "__decltype" | "typeof" | "__typeof" | "__typeof__" | "typeof_unqual")
}

/// Declaration-head keywords that cannot safely appear inside arguments
/// substituted into a complete-declaration head (WP-5334).
fn is_decl_head_hazard_keyword(s: &str) -> bool {
    is_paren_type_spec_keyword(s)
        || matches!(
            s,
            "sizeof"
                | "alignof"
                | "_Alignof"
                | "alignas"
                | "_Alignas"
                | "asm"
                | "__asm__"
                | "__asm"
                | "__VA_OPT__"
                | "static_assert"
                | "_Static_assert"
                | "__attribute__"
                | "__attribute"
                | "__declspec"
        )
}

/// Trailing function-head qualifiers permitted between `)` and `{` (WP-5334).
fn is_fn_trailing_keyword(s: &str) -> bool {
    matches!(s, "const" | "volatile" | "override" | "final" | "mutable")
}

/// Returns `Some(brace_count)` iff `canon` is an object-like empty definition
/// (`Some(0)`) or one or more pure `[inline] namespace [ident (:: [inline] ident)*] {`
/// openers (no declarations, attributes, closing braces, `extern`, or `##`).
fn is_pure_ns_opener_or_empty(interner: &Interner, canon: &CanonDef) -> Option<usize> {
    if canon.func_like || canon.variadic {
        return None;
    }
    let toks = &canon.tokens;
    if toks.is_empty() {
        return Some(0);
    }
    let mut braces = 0usize;
    let mut i = 0;
    while i < toks.len() {
        if let Some(CanonTok::Ident(s)) = toks.get(i)
            && interner.as_str(*s) == "inline"
        {
            i += 1;
        }
        let Some(CanonTok::Ident(ns)) = toks.get(i) else {
            return None;
        };
        if interner.as_str(*ns) != "namespace" {
            return None;
        }
        i += 1;
        if let Some(CanonTok::Ident(name)) = toks.get(i) {
            if is_scope_keyword(interner.as_str(*name)) {
                return None;
            }
            i += 1;
            while matches!(toks.get(i), Some(CanonTok::Punct(Punct::ColonColon))) {
                i += 1;
                if let Some(CanonTok::Ident(s)) = toks.get(i)
                    && interner.as_str(*s) == "inline"
                {
                    i += 1;
                }
                let Some(CanonTok::Ident(seg)) = toks.get(i) else {
                    return None;
                };
                if is_scope_keyword(interner.as_str(*seg)) {
                    return None;
                }
                i += 1;
            }
        }
        if !matches!(toks.get(i), Some(CanonTok::Punct(Punct::LBrace))) {
            return None;
        }
        braces += 1;
        i += 1;
    }
    Some(braces)
}

/// Returns `Some(brace_count)` iff `canon` is an object-like empty definition
/// (`Some(0)`) or pure `}+`.
fn is_pure_rbraces_or_empty(canon: &CanonDef) -> Option<usize> {
    if canon.func_like || canon.variadic {
        return None;
    }
    if canon.tokens.iter().all(|t| matches!(t, CanonTok::Punct(Punct::RBrace))) {
        Some(canon.tokens.len())
    } else {
        None
    }
}

/// These two ASCII subsets have identical tokenization in every supported
/// lexical mode. Leave digit separators, signs, Unicode and extensions to
/// the unit's lexer. This is the common path for both strings of identifiers
/// and pp-numbers with a literal suffix.
fn lex_paste(interner: &Interner, opts: LexOptions, buf: &str) -> Option<TokKind> {
    let first = *buf.as_bytes().first()?;
    if (first == b'_' || first.is_ascii_alphabetic())
        && buf.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
    {
        return Some(TokKind::Identifier(interner.intern(buf)));
    }
    if (first.is_ascii_digit()
        || (first == b'.' && buf.as_bytes().get(1).is_some_and(u8::is_ascii_digit)))
        && buf.bytes().all(|b| matches!(b, b'_' | b'.') || b.is_ascii_alphanumeric())
    {
        return Some(TokKind::PpNumber);
    }
    lex_paste_fallback(interner, opts, buf.to_owned())
}

fn lex_paste_fallback(interner: &Interner, opts: LexOptions, buf: String) -> Option<TokKind> {
    if buf.is_empty() {
        return None;
    }
    let scratch_sm = SourceManager::new();
    let Ok(fid) = scratch_sm.add_virtual("<paste>", buf) else {
        return None;
    };
    let len = scratch_sm.file_len(fid).unwrap_or(0);
    let mut lx =
        Lexer::new_in_range(&scratch_sm, interner, fid, 0..len, scratch_sm.loc(fid, 0), opts);
    let t1 = lx.next();
    let t2 = lx.next();
    if t2.kind != TokKind::Eof || !lx.diagnostics().is_empty() {
        return None;
    }
    Some(t1.kind)
}

fn pasted_result_is_closed(
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    buf: &str,
) -> bool {
    let Some(kind) = lex_paste(interner, opts, buf) else { return false };
    match kind {
        TokKind::PpNumber => true,
        TokKind::Identifier(psym) => {
            let p_str = interner.as_str(psym);
            if psym == pragma_op_sym
                || psym == va_opt_sym
                || psym == defined_sym
                || is_scope_keyword(p_str)
                || is_type_head_keyword(p_str)
                || is_fixed_builtin_macro(p_str)
            {
                return false;
            }
            // Reject ANY identifier known to the unit's macro table (live or
            // skipped `#define`/`#undef`, platform, `-D`/`-U`, tested in `#if`,
            // or targeted by `push_macro`/`pop_macro`).
            !table.entries.contains_key(&psym) && !table.possibly_derived(p_str)
        }
        _ => false,
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn finish_arm_check(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cond_arm_map: &CondArmMap,
    outer_live: bool,
    outer_non_live: Option<CondWitness>,
    frame: &mut CondFrame,
    at_boundary: bool,
    live_at_boundary: bool,
    live_boundary_a6_deps: &A6Deps,
) -> (bool, Option<A6Deps>) {
    let arm_actually_live = outer_live && frame.arm_is_live;
    if frame.is_guard {
        if arm_actually_live {
            frame.live_arm_end_boundary = Some((live_at_boundary, live_boundary_a6_deps.clone()));
        }
        frame.pending_pairs.clear();
        frame.pending_equal_deltas.clear();
        let b_a6 = if !at_boundary && arm_actually_live && live_at_boundary {
            Some(live_boundary_a6_deps.clone())
        } else {
            None
        };
        return (at_boundary, b_a6);
    }
    if let Some(first_unpaired) = frame.pending_pairs.first() {
        let w = match first_unpaired {
            PendingPair::Chain { witness, .. } => *witness,
            PendingPair::Macro { witness, .. } => witness.unwrap_or((frame.chain, frame.cur_arm)),
        };
        frame.arm_non_inert_witness.get_or_insert((w, HazardCause::RuleB1));
        frame.arm_non_inert_a5_witness.get_or_insert((w, HazardCause::RuleB1));
        if arm_actually_live {
            if frame.pending_pairs.iter().all(|p| matches!(p, PendingPair::Chain { .. })) {
                if frame
                    .pending_pairs
                    .iter()
                    .any(|p| matches!(p, PendingPair::Chain { live_brace_delta: true, .. }))
                {
                    frame.arm_live_brace_delta = true;
                }
            } else {
                frame.arm_live_hard_hazard = true;
            }
        }
        frame.pending_pairs.clear();
    }
    if !frame.pending_equal_deltas.is_empty() {
        let w = (frame.chain, frame.cur_arm);
        frame.arm_non_inert_witness.get_or_insert((w, HazardCause::RuleB1));
        frame.arm_non_inert_a5_witness.get_or_insert((w, HazardCause::RuleB1));
        if arm_actually_live {
            frame.arm_live_hard_hazard = true;
        }
        frame.pending_equal_deltas.clear();
    }
    if !frame.arm_is_live && frame.arm_impossible_unresolvable && !frame.arm_has_lex_error {
        // Under A1 + A3', an arm that unconditionally executes an unresolvable
        // literal `#include` can never be live in any well-formed `C'`.
        frame.chain_arms.push(ChainArmSummary {
            cond: frame.cur_cond.take(),
            brace_depth: 0,
            brace_min: 0,
            has_non_brace_hazard: true,
            has_non_block_head_keyword: true,
            is_impossible: true,
            arm_boundary: true,
        });
        // This arm inherits its entry. If the live entry was clean
        // only under a known A6 proof, the same proof is required on
        // the inherited edge. Never waive the impossible arm itself
        // or use an arm's own final tokens to repair a dirty entry.
        let entry_proof = (outer_live
            && !frame.entry_boundary
            && frame.entry_live_boundary
            && matches!(&frame.entry_live_boundary_a6_deps, A6Deps::Known(set) if !set.is_empty()))
        .then(|| frame.entry_live_boundary_a6_deps.clone());
        if let Some(deps) = &entry_proof {
            frame.chain_boundary_a6_deps.merge(deps);
        }
        return (frame.entry_boundary, entry_proof);
    }
    let has_non_brace_hazard = frame.arm_non_inert_witness.is_some()
        || frame.arm_has_lex_error
        || frame.used_live_fixed_macro
        || frame.arm_paren_or_bracket_bad
        || frame.paren_depth != 0
        || frame.bracket_depth != 0;
    frame.chain_arms.push(ChainArmSummary {
        cond: frame.cur_cond.take(),
        brace_depth: frame.brace_depth,
        brace_min: frame.brace_min,
        has_non_brace_hazard,
        has_non_block_head_keyword: frame.arm_has_non_block_head_kw,
        is_impossible: false,
        arm_boundary: at_boundary,
    });
    if let Some(w) = frame.arm_non_inert_witness {
        frame.non_inert_witness.get_or_insert(w);
    }
    if let Some(w) = frame.arm_non_inert_a5_witness {
        frame.non_inert_a5_witness.get_or_insert(w);
    }
    frame.chain_a5_deps.merge(&frame.arm_a5_deps);
    let mut brace_changed = false;
    if frame.brace_depth != 0 || frame.brace_min < 0 {
        let w = ((frame.chain, frame.cur_arm), HazardCause::RuleB1);
        frame.non_inert_witness.get_or_insert(w);
        frame.non_inert_a5_witness.get_or_insert(w);
        brace_changed = true;
    }
    if frame.used_live_fixed_macro {
        let same_scope = pp
            .group(sm, frame.cur_arm)
            .is_some_and(|g| index.lexical_opening_at(g.lo) == index.lexical_opening_at(g.hi));
        if !same_scope {
            let w = ((frame.chain, frame.cur_arm), HazardCause::RuleB1);
            frame.non_inert_witness.get_or_insert(w);
            frame.non_inert_a5_witness.get_or_insert(w);
            brace_changed = true;
        }
    }

    let arm_boundary_a6 = if arm_actually_live {
        if brace_changed {
            frame.arm_live_brace_delta = true;
        }
        frame.chain_live_hard_hazard |= frame.arm_live_hard_hazard;
        frame.chain_live_needs_all_non_live |= frame.arm_live_brace_delta;
        frame.chain_a6_deps.merge(&frame.arm_a6_deps);
        frame.chain_live_a5_deps.merge(&frame.arm_live_a5_deps);
        frame.live_arm_end_boundary = Some((live_at_boundary, live_boundary_a6_deps.clone()));
        if !at_boundary && live_at_boundary { Some(live_boundary_a6_deps.clone()) } else { None }
    } else {
        let arm_non_inert = frame.arm_non_inert_witness.is_some()
            || brace_changed
            || frame.arm_has_lex_error
            || !frame.arm_a6_deps.is_none();
        let mut this_arm_deps = A6Deps::None;
        if outer_live {
            this_arm_deps.insert_lookup(cond_arm_map.arm_target(
                sm,
                pp,
                frame.chain,
                frame.cur_arm,
            ));
            this_arm_deps.merge(&frame.arm_a6_deps);
        } else {
            if let Some((wchain, warm)) = outer_non_live {
                this_arm_deps.insert_lookup(cond_arm_map.arm_target(sm, pp, wchain, warm));
            } else {
                this_arm_deps = A6Deps::Unknown;
            }
            this_arm_deps.merge(&frame.arm_a6_deps);
        }
        if arm_non_inert {
            if outer_live {
                frame.chain_a6_deps.merge(&this_arm_deps);
            } else {
                frame.chain_a6_deps.merge(&frame.arm_a6_deps);
            }
        }
        if at_boundary {
            None
        } else {
            frame.chain_boundary_a6_deps.merge(&this_arm_deps);
            Some(this_arm_deps)
        }
    };
    (at_boundary, arm_boundary_a6)
}

fn mark_innermost_non_guard_non_inert(
    cond_stack: &mut [CondFrame],
    cause: HazardCause,
    also_a5: bool,
) {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        let w = ((frame.chain, frame.cur_arm), cause);
        frame.arm_non_inert_witness.get_or_insert(w);
        if also_a5 {
            frame.arm_non_inert_a5_witness.get_or_insert(w);
        }
    }
}

fn mark_innermost_live_hard(cond_stack: &mut [CondFrame]) {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        frame.arm_live_hard_hazard = true;
    }
}

#[allow(clippy::struct_excessive_bools)]
struct GroupScanResult {
    end_i: usize,
    end_hi: Option<Loc>,
    hot_cause: Option<HazardCause>,
    hot_a5_cause: Option<HazardCause>,
    a5_deps: A5Deps,
    a5_via_a6_ok: bool,
    used_guarded_alias: bool,
    a5_via_a6_a5: A5Deps,
    a5_via_a6_a6: A6Deps,
    has_unstable: bool,
    has_unstable_a6: bool,
    a6_deps: A6Deps,
    unstable_witness: Option<CondWitness>,
    literal_only: bool,
    piece_pp_mask: u64,
    all_pieces_end_pp_number: bool,
    has_scope_keyword: bool,
    has_non_block_head_kw: bool,
    has_macro_mention: bool,
    has_boundary_arg_hazard: bool,
    bracket_unbalanced: bool,
    stopped_early: bool,
}

/// Scans one balanced `(...)` group starting at `lparen_i`.
///
/// Group extent is delimited by parentheses alone (matching C/C++ preprocessor
/// argument scanning), while Rule B's single bracket stack checks B1–B3 and
/// Rule P checks `paste*` references throughout the entire group (including
/// inside shielded groups). Never consumes a directive or conditional event.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn scan_macro_group(
    events: &[ScanEvent],
    lparen_i: usize,
    interner: &Interner,
    table: &NameTable,
    va_opt_sym: Symbol,
    scratch: bool,
    guarded_alias_proofs: Option<&FxHashMap<Symbol, (A5Deps, A6Deps)>>,
    inst_base: Option<Loc>,
    any_unread_skipped_include: bool,
    mut numeric_arms: Option<&mut A6Deps>,
) -> GroupScanResult {
    // A stable outer call does not make its nested invocations stable.
    // Suppress the credit through the matching ')' of the outermost
    // unproved invocation, including all groups nested within it.
    let mut blocked_depth = None;
    let mut paren_depth = 1u32;
    let mut stack: Vec<BracketFrame> = vec![BracketFrame::Paren { counted: true }];
    let mut bracket_depths: Vec<usize> = Vec::new();
    let mut hot_cause: Option<HazardCause> = None;
    let mut hot_a5_cause: Option<HazardCause> = None;
    let mut a5_deps = A5Deps::None;
    let mut a5_via_a6_ok = true;
    let mut used_guarded_alias = false;
    let mut a5_via_a6_a5 = A5Deps::None;
    let mut a5_via_a6_a6 = A6Deps::None;
    let mut has_unstable = false;
    let mut has_unstable_a6 = false;
    let mut a6_deps = A6Deps::None;
    let mut unstable_witness: Option<CondWitness> = None;
    let mut literal_only = true;
    let mut piece_idx = 0usize;
    let mut cur_piece_last_pp = false;
    let mut piece_pp_mask = 0u64;
    let mut all_pieces_end_pp_number = true;
    let mut has_scope_keyword = false;
    let mut has_non_block_head_kw = false;
    let mut has_macro_mention = false;
    let mut has_boundary_arg_hazard = false;
    let mut bracket_unbalanced = false;

    let mut at_piece_start = true;
    let mut prev_was_def_or_open = false;
    let mut prev_was_rparen = false;

    let mut set_hot = |c: HazardCause, also_a5: bool| {
        if hot_cause.is_none() {
            hot_cause = Some(c);
        }
        if also_a5 && hot_a5_cause.is_none() {
            hot_a5_cause = Some(c);
        }
    };

    let mut j = lparen_i + 1;
    while j < events.len() {
        // `__VA_OPT__(` must nest on its own; its parens are not a group for
        // exposed/bare/counted, while still counting toward raw paren extent.
        if let [ScanEvent::Ident { sym, .. }, ScanEvent::Punct { punct: Punct::LParen, .. }, ..] =
            &events[j..]
            && *sym == va_opt_sym
        {
            paren_depth += 1;
            stack.push(BracketFrame::VaOpt);
            literal_only = false;
            cur_piece_last_pp = false;
            prev_was_def_or_open = false;
            prev_was_rparen = false;
            j += 2;
            continue;
        }

        match &events[j] {
            ScanEvent::Cond { .. }
            | ScanEvent::Include { .. }
            | ScanEvent::MacroOp { .. }
            | ScanEvent::InertDir { .. }
            | ScanEvent::NonInertDir { .. } => {
                // Stop BEFORE the directive so Pass 2 never drops it.
                set_hot(HazardCause::Other, true);
                return GroupScanResult {
                    end_i: j,
                    end_hi: None,
                    hot_cause,
                    hot_a5_cause,
                    a5_deps,
                    a5_via_a6_ok: false,
                    used_guarded_alias: false,
                    a5_via_a6_a5: A5Deps::None,
                    a5_via_a6_a6: A6Deps::None,
                    has_unstable: true,
                    has_unstable_a6: true,
                    a6_deps,
                    unstable_witness,
                    literal_only: false,
                    piece_pp_mask: 0,
                    all_pieces_end_pp_number: false,
                    has_scope_keyword,
                    has_non_block_head_kw,
                    has_macro_mention,
                    has_boundary_arg_hazard: true,
                    bracket_unbalanced: true,
                    stopped_early: true,
                };
            }
            ScanEvent::LexError { .. } => {
                set_hot(HazardCause::Other, true);
                has_unstable = true;
                has_unstable_a6 = true;
                has_boundary_arg_hazard = true;
                literal_only = false;
                cur_piece_last_pp = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
                at_piece_start = false;
            }
            &ScanEvent::Punct { punct, hi, .. } => match punct {
                Punct::LParen => {
                    paren_depth += 1;
                    has_boundary_arg_hazard = true;
                    literal_only = false;
                    cur_piece_last_pp = false;
                    let counted = prev_was_def_or_open
                        || prev_was_rparen
                        || (in_counted_group(&stack) && !is_bare(&stack) && at_piece_start);
                    stack.push(BracketFrame::Paren { counted });
                    at_piece_start = counted;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::RParen => {
                    if bracket_depths.last().is_some_and(|&d| d == stack.len()) {
                        bracket_unbalanced = true;
                    }
                    paren_depth -= 1;
                    if blocked_depth == Some(paren_depth) {
                        blocked_depth = None;
                    }
                    let closed_va_opt = match stack.pop() {
                        Some(BracketFrame::VaOpt) => true,
                        Some(BracketFrame::Paren { .. }) => false,
                        Some(BracketFrame::Brace) => {
                            set_hot(HazardCause::RuleB1, true);
                            while matches!(stack.last(), Some(BracketFrame::Brace)) {
                                stack.pop();
                            }
                            matches!(stack.pop(), Some(BracketFrame::VaOpt))
                        }
                        None => {
                            set_hot(HazardCause::RuleB1, true);
                            false
                        }
                    };
                    if paren_depth == 0 {
                        if cur_piece_last_pp {
                            if piece_idx < 64 {
                                piece_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            all_pieces_end_pp_number = false;
                        }
                        if !stack.is_empty() {
                            set_hot(HazardCause::RuleB1, true);
                        }
                        if !bracket_depths.is_empty() {
                            bracket_unbalanced = true;
                        }
                        return GroupScanResult {
                            end_i: j + 1,
                            end_hi: Some(hi),
                            hot_cause,
                            hot_a5_cause,
                            a5_deps,
                            a5_via_a6_ok: a5_via_a6_ok && hot_a5_cause.is_none(),
                            used_guarded_alias,
                            a5_via_a6_a5,
                            a5_via_a6_a6,
                            has_unstable,
                            has_unstable_a6,
                            a6_deps,
                            unstable_witness,
                            literal_only,
                            piece_pp_mask,
                            all_pieces_end_pp_number,
                            has_scope_keyword,
                            has_non_block_head_kw,
                            has_macro_mention,
                            has_boundary_arg_hazard,
                            bracket_unbalanced,
                            stopped_early: false,
                        };
                    }
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = !closed_va_opt;
                }
                Punct::LBrace => {
                    has_boundary_arg_hazard = true;
                    literal_only = false;
                    cur_piece_last_pp = false;
                    stack.push(BracketFrame::Brace);
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::RBrace => {
                    has_boundary_arg_hazard = true;
                    if bracket_depths.last().is_some_and(|&d| d == stack.len()) {
                        bracket_unbalanced = true;
                    }
                    literal_only = false;
                    cur_piece_last_pp = false;
                    if stack.last() == Some(&BracketFrame::Brace) {
                        stack.pop();
                    } else {
                        set_hot(HazardCause::RuleB1, true);
                    }
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::LSquare => {
                    has_boundary_arg_hazard = true;
                    bracket_depths.push(stack.len());
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::RSquare => {
                    has_boundary_arg_hazard = true;
                    if bracket_depths.pop() != Some(stack.len()) {
                        bracket_unbalanced = true;
                    }
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::Equal | Punct::Semi => {
                    has_boundary_arg_hazard = true;
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::Comma => {
                    if paren_depth == 1 {
                        if cur_piece_last_pp {
                            if piece_idx < 64 {
                                piece_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            all_pieces_end_pp_number = false;
                        }
                        piece_idx += 1;
                        cur_piece_last_pp = false;
                        if !bracket_depths.is_empty() {
                            bracket_unbalanced = true;
                        }
                    }
                    if in_counted_group(&stack) && is_bare(&stack) {
                        set_hot(HazardCause::RuleB2, true);
                    }
                    at_piece_start = in_counted_group(&stack) && !is_bare(&stack);
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::Plus | Punct::Minus => {
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                _ => {
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
            },
            &ScanEvent::Ident { span, sym } => {
                literal_only = false;
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_rparen = false;
                let sym_str = interner.as_str(sym);
                if is_scope_keyword(sym_str) {
                    has_scope_keyword = true;
                    has_boundary_arg_hazard = true;
                }
                if is_non_block_head_keyword(sym_str) {
                    has_non_block_head_kw = true;
                    has_boundary_arg_hazard = true;
                }
                if is_decl_head_hazard_keyword(sym_str) {
                    has_boundary_arg_hazard = true;
                }
                if is_fixed_builtin_macro(sym_str) || is_context_sensitive_builtin(sym_str) {
                    has_macro_mention = true;
                }
                if let Some(ae) = table.entries.get(&sym)
                    && !ae.is_provably_undef_at(inst_base, span.lo, any_unread_skipped_include)
                {
                    if ae.has_def() || ae.cmdline || ae.tested {
                        has_macro_mention = true;
                    }
                    if ae.has_scope_keyword {
                        has_scope_keyword = true;
                    }
                    if ae.has_scope_keyword || ae.has_type_head_keyword {
                        has_non_block_head_kw = true;
                    }
                    // Only the written, bare argument gets this credit. Keep
                    // scanning the rest of the group for independent hazards.
                    let followed_by_group = matches!(
                        events.get(j + 1),
                        Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                    );
                    if followed_by_group && !ae.stable_numeric_wrapper() {
                        blocked_depth.get_or_insert(paren_depth);
                    }
                    let numeric = numeric_arms
                        .as_deref_mut()
                        .filter(|_| !followed_by_group && blocked_depth.is_none())
                        .and_then(|arms| Some((arms, table.numeric_mentions.get(&sym)?)));
                    let credited = numeric.is_some();
                    if let Some((arms, (proof, _))) = numeric {
                        arms.merge(proof);
                        set_hot(ae.hot_cause.unwrap_or(HazardCause::Other), false);
                        a5_deps.merge(&A5Deps::single(sym_str));
                    } else if ae.hot {
                        set_hot(ae.hot_cause.unwrap_or(HazardCause::Other), ae.hot_a5);
                        if !ae.hot_a5 {
                            a5_deps.merge(&ae.a5_deps);
                            if matches!(ae.a5_deps, A5Deps::Unknown(_, _)) {
                                let followed_by_lparen = matches!(
                                    events.get(j + 1),
                                    Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                                );
                                if !followed_by_lparen
                                    && let Some((closed_a5, guard_a6)) =
                                        guarded_alias_proofs.and_then(|m| m.get(&sym))
                                {
                                    used_guarded_alias = true;
                                    a5_via_a6_a5.merge(closed_a5);
                                    a5_via_a6_a6.merge(guard_a6);
                                } else {
                                    a5_via_a6_ok = false;
                                }
                            } else {
                                a5_via_a6_a5.merge(&ae.a5_deps);
                            }
                        }
                    }
                    if ae.unstable {
                        has_unstable = true;
                        if unstable_witness.is_none() {
                            unstable_witness = ae.unstable_witness;
                        }
                    }
                    if ae.unstable_a6 || table.all_unstable {
                        has_unstable_a6 = true;
                    } else if ae.unstable {
                        a6_deps.merge(&ae.a6_deps);
                    }
                    if in_counted_group(&stack) && ae.cc {
                        set_hot(HazardCause::RuleB3, true);
                    }
                    // Rule P on `paste*` references inside a mention's group
                    // (including inside shielded groups).
                    if ae.a7_closed
                        && table.a7.as_ref().is_some_and(|a| !a.use_site(scratch, span.lo))
                    {
                        set_hot(HazardCause::UserPaste, true);
                        has_unstable = true;
                        has_unstable_a6 = true;
                    }
                    if !credited
                        && ae.paste_star
                        && !ae.a7_closed
                        && (ae.unclosable_paste
                            || !is_closed_mention_paste_ref(
                                events,
                                j + 1,
                                ae.any_func_like,
                                ae.paste_lhs_params,
                                ae.paste_lhs_all,
                            ))
                    {
                        set_hot(
                            if ae.is_platform() {
                                HazardCause::PlatformPaste
                            } else {
                                HazardCause::UserPaste
                            },
                            true,
                        );
                    }
                    prev_was_def_or_open = ae.has_def() || ae.is_open();
                } else {
                    prev_was_def_or_open = false;
                }
            }
            ScanEvent::PpNumber(_) => {
                cur_piece_last_pp = paren_depth == 1;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
            ScanEvent::CharLit | ScanEvent::StringTok { .. } => {
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
            ScanEvent::OtherTok => {
                literal_only = false;
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
        }
        j += 1;
    }

    // Unclosed group at EOF: both Hot and Unstable.
    set_hot(HazardCause::RuleB1, true);
    GroupScanResult {
        end_i: j,
        end_hi: None,
        hot_cause,
        hot_a5_cause,
        a5_deps,
        a5_via_a6_ok: false,
        used_guarded_alias: false,
        a5_via_a6_a5: A5Deps::None,
        a5_via_a6_a6: A6Deps::None,
        has_unstable: true,
        has_unstable_a6: true,
        a6_deps,
        unstable_witness,
        literal_only: false,
        piece_pp_mask: 0,
        all_pieces_end_pp_number: false,
        has_scope_keyword,
        has_non_block_head_kw,
        has_macro_mention,
        has_boundary_arg_hazard: true,
        bracket_unbalanced: true,
        stopped_early: true,
    }
}

/// Checks whether a `paste*` identifier at `events[idx - 1]` inside a mention
/// group is a closed Rule-P reference (literal-only paren groups with every
/// LHS-of-`##` argument ending in a `pp-number`, or bare with `!any_func_like`).
fn is_closed_mention_paste_ref(
    events: &[ScanEvent],
    mut idx: usize,
    any_func_like: bool,
    paste_lhs_params: u64,
    paste_lhs_all: bool,
) -> bool {
    if !matches!(events.get(idx), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        return !any_func_like;
    }
    let need_lhs = paste_lhs_all || paste_lhs_params != 0;
    let mut num_groups = 0u32;
    let mut first_pp_mask = 0u64;
    let mut first_all_pp = true;
    while matches!(events.get(idx), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        num_groups += 1;
        if need_lhs && num_groups > 1 {
            return false;
        }
        idx += 1;
        let mut depth = 1u32;
        let mut piece_idx = 0usize;
        let mut cur_last_pp = false;
        while idx < events.len() && depth > 0 {
            match &events[idx] {
                ScanEvent::Punct { punct: Punct::RParen, .. } => {
                    depth -= 1;
                    if depth == 0 && num_groups == 1 {
                        if cur_last_pp {
                            if piece_idx < 64 {
                                first_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            first_all_pp = false;
                        }
                    }
                }
                ScanEvent::Punct { punct: Punct::Comma, .. } => {
                    if num_groups == 1 {
                        if cur_last_pp {
                            if piece_idx < 64 {
                                first_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            first_all_pp = false;
                        }
                    }
                    piece_idx += 1;
                    cur_last_pp = false;
                }
                ScanEvent::PpNumber(_) => cur_last_pp = true,
                ScanEvent::Punct { punct: Punct::Plus | Punct::Minus, .. }
                | ScanEvent::CharLit
                | ScanEvent::StringTok { .. } => cur_last_pp = false,
                _ => return false,
            }
            idx += 1;
        }
        if depth != 0 {
            return false;
        }
    }
    if paste_lhs_all {
        first_all_pp
    } else if paste_lhs_params != 0 {
        (first_pp_mask & paste_lhs_params) == paste_lhs_params
    } else {
        true
    }
}

/// Fails closed on any live macro expansion (non-empty or empty) in a user
/// instance whose macro name has no read definition in `NameTable`, except
/// fixed compiler dynamic builtins and `_Pragma`.
fn add_unclosed_live_expansion_hazards(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    tu_system_instances: &FxHashSet<Loc>,
    instances: &mut FxHashMap<Loc, InstanceScan>,
    headers: &include_operand::HeaderNames<'_>,
) {
    let mut dirty_bases: FxHashSet<Loc> = FxHashSet::default();

    for entry in sm.expansion_entries(0) {
        let ExpansionKind::Macro { name } = entry.info.kind else {
            continue;
        };
        let exp_lo = after_leading_splices(sm, sm.expansion_loc(entry.info.base), opts);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let sp_lo = sm.spelling_loc(name.lo);
        let sp_hi = sm.spelling_loc(name.hi);
        let name_known = sm
            .same_entry_distance(sp_lo, sp_hi)
            .and_then(|_| sm.span_text(Span::new(sp_lo, sp_hi)))
            .is_some_and(|raw| {
                let cleaned_owned;
                let s = if raw.contains('\\') || (opts.trigraphs && raw.contains("??")) {
                    cleaned_owned = kiln_lex::clean(raw, TokKind::Other('a'), opts.trigraphs);
                    cleaned_owned.as_str()
                } else {
                    raw
                };
                if is_fixed_builtin_macro(s) {
                    return true;
                }
                let sym = interner.intern(s);
                table.entries.get(&sym).is_some_and(NameEntry::has_def)
            });
        if !name_known && !headers.is_join(sm, entry.info.base, name.lo) {
            let exp_hi = opening_edge(sm, entry.info.base, true).max(exp_lo);
            inst.hazards.push(Hazard::new(exp_lo, None, HazardCause::Other));
            inst.mentions.push(MentionRecord {
                lo: exp_lo,
                hi: exp_hi,
                unstable: true,
                witness: None,
                matched_paired_closer: false,
                matched_paired_closer_a5: None,
                guaranteed_boundary: false,
                a6_deps: None,
                numeric_fallback_waiver: None,
            });
            dirty_bases.insert(inst_base);
        }
    }

    for raw in sm.empty_macro_invocations() {
        let exp_lo = after_leading_splices(sm, sm.expansion_loc(raw.lo), opts);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let name_known = sm.offset_of(exp_lo).and_then(|(f, off)| {
            let len = sm.file_len(f)?;
            let mut lx = Lexer::new_in_range(sm, interner, f, off..len, inst_base, opts);
            match lx.next().kind {
                TokKind::Identifier(sym) => {
                    let s = interner.as_str(sym);
                    Some(
                        is_fixed_builtin_macro(s)
                            || table.entries.get(&sym).is_some_and(NameEntry::has_def),
                    )
                }
                _ => Some(false),
            }
        });
        if name_known != Some(true) {
            let exp_hi = opening_edge(sm, raw.hi, true).max(exp_lo);
            inst.hazards.push(Hazard::new(exp_lo, None, HazardCause::Other));
            inst.mentions.push(MentionRecord {
                lo: exp_lo,
                hi: exp_hi,
                unstable: true,
                witness: None,
                matched_paired_closer: false,
                matched_paired_closer_a5: None,
                guaranteed_boundary: false,
                a6_deps: None,
                numeric_fallback_waiver: None,
            });
            dirty_bases.insert(inst_base);
        }
    }

    for base in dirty_bases {
        if let Some(inst) = instances.get_mut(&base) {
            inst.hazards.sort_unstable_by_key(|h| h.at);
            inst.mentions.sort_unstable_by_key(|m| m.lo);
        }
    }
}

/// Non-scope C++ and compiler keywords that are not treated as bare macro alias
/// targets unless explicitly defined in the unit's macro definitions.
fn is_non_alias_cpp_keyword(s: &str) -> bool {
    matches!(
        s,
        "void"
            | "bool"
            | "char"
            | "char8_t"
            | "char16_t"
            | "char32_t"
            | "wchar_t"
            | "short"
            | "int"
            | "long"
            | "signed"
            | "unsigned"
            | "float"
            | "double"
            | "auto"
            | "const"
            | "volatile"
            | "mutable"
            | "static"
            | "thread_local"
            | "register"
            | "constexpr"
            | "consteval"
            | "constinit"
            | "virtual"
            | "explicit"
            | "friend"
            | "typedef"
            | "typename"
            | "noexcept"
            | "override"
            | "final"
            | "true"
            | "false"
            | "nullptr"
            | "this"
            | "sizeof"
            | "alignof"
            | "alignas"
            | "decltype"
            | "typeid"
            | "static_assert"
            | "static_cast"
            | "dynamic_cast"
            | "const_cast"
            | "reinterpret_cast"
            | "new"
            | "delete"
            | "return"
            | "if"
            | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "break"
            | "continue"
            | "goto"
            | "try"
            | "catch"
            | "throw"
            | "operator"
            | "public"
            | "private"
            | "protected"
            | "class"
            | "struct"
            | "union"
            | "enum"
            | "template"
            | "concept"
            | "requires"
            | "co_await"
            | "co_return"
            | "co_yield"
            | "__attribute__"
            | "__extension__"
            | "__typeof__"
            | "__typeof"
            | "__alignof__"
            | "__restrict"
            | "__restrict__"
            | "__const"
            | "__volatile__"
            | "__asm__"
            | "__asm"
            | "__null"
            | "__builtin_expect"
    )
}

/// Returns true iff `canon` is a macro alias definition (`#define A B`,
/// `#define A (B)`, or `#define A(...) B(...)` where `B` is a non-keyword,
/// non-parameter, non-self identifier) whose expansion target cannot be closed
/// locally for A5 name tracking (WP-5278).
fn is_alias_def(interner: &Interner, name: Symbol, canon: &CanonDef) -> bool {
    let mut slice = canon.tokens.as_slice();
    // Strip balanced outer parentheses `( ... )` that wrap the entire body.
    while slice.len() >= 2
        && matches!(slice.first(), Some(CanonTok::Punct(Punct::LParen)))
        && matches!(slice.last(), Some(CanonTok::Punct(Punct::RParen)))
    {
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, tok) in slice.iter().enumerate() {
            match tok {
                CanonTok::Punct(Punct::LParen) => depth += 1,
                CanonTok::Punct(Punct::RParen) => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < slice.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            slice = &slice[1..slice.len() - 1];
        } else {
            break;
        }
    }
    let Some(CanonTok::Ident(target)) = slice.first() else {
        return false;
    };
    if *target == name || canon.params.contains(target) {
        return false;
    }
    let s = interner.as_str(*target);
    if is_scope_keyword(s) || is_non_alias_cpp_keyword(s) || is_fixed_builtin_macro(s) {
        return false;
    }
    if slice.len() == 1 {
        return true;
    }
    if !matches!(slice.get(1), Some(CanonTok::Punct(Punct::LParen)))
        || !matches!(slice.last(), Some(CanonTok::Punct(Punct::RParen)))
    {
        return false;
    }
    let mut depth = 0i32;
    for (idx, tok) in slice[1..].iter().enumerate() {
        match tok {
            CanonTok::Punct(Punct::LParen) => depth += 1,
            CanonTok::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return idx + 2 == slice.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn classify_a5_call_alias(interner: &Interner, def: &CanonDef, is_alias: bool) -> A5CallAlias {
    if !is_alias {
        return A5CallAlias::Ordinary;
    }
    if !def.func_like && compiler_call::canon_body(interner, &def.tokens) {
        return A5CallAlias::Terminal;
    }
    match def.tokens.as_slice() {
        [CanonTok::Ident(target)] if def.func_like && !def.variadic => {
            A5CallAlias::Forward(*target)
        }
        _ => A5CallAlias::Unclosed,
    }
}

/// Checks whether a `MacroDef`'s body token slice is a bare macro alias
/// (`OTHER`, `(OTHER)`, or `OTHER(...)`) without mutating `syms`, returning
/// the referenced target name when it is.
fn token_body_bare_alias_target<'a>(
    syms: &'a Interner,
    name: &str,
    params: &[Symbol],
    body: &[Token],
) -> Option<&'a str> {
    let mut slice = body;
    while slice.len() >= 2
        && slice.first().is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
        && slice.last().is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen))
    {
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, tok) in slice.iter().enumerate() {
            match tok.kind {
                TokKind::Punct(Punct::LParen) => depth += 1,
                TokKind::Punct(Punct::RParen) => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < slice.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            slice = &slice[1..slice.len() - 1];
        } else {
            break;
        }
    }
    let Some(TokKind::Identifier(target)) = slice.first().map(|t| t.kind) else {
        return None;
    };
    if params.contains(&target) {
        return None;
    }
    let s = syms.as_str(target);
    if s == name || is_scope_keyword(s) || is_non_alias_cpp_keyword(s) || is_fixed_builtin_macro(s)
    {
        return None;
    }
    if slice.len() == 1 {
        return Some(s);
    }
    if !slice.get(1).is_some_and(|t| t.kind == TokKind::Punct(Punct::LParen))
        || !slice.last().is_some_and(|t| t.kind == TokKind::Punct(Punct::RParen))
    {
        return None;
    }
    let mut depth = 0i32;
    for (idx, tok) in slice[1..].iter().enumerate() {
        match tok.kind {
            TokKind::Punct(Punct::LParen) => depth += 1,
            TokKind::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return (idx + 2 == slice.len()).then_some(s);
                }
            }
            _ => {}
        }
    }
    None
}

fn def_provenance(
    sm: &SourceManager,
    d: &kiln_pp::Definition,
    reason: NonNeutralMacroReason,
) -> NonNeutralMacroProvenance {
    let loc = if d.hash.is_valid() { d.hash } else { d.def.span().lo };
    let lc = loc.is_valid().then(|| sm.line_col(loc)).flatten();
    let line = lc.map_or(0, |l| l.line);
    let file = match d.source {
        DefSource::CommandLine => "<command line>".to_owned(),
        DefSource::Predefined | DefSource::Builtin => "<built-in>".to_owned(),
        DefSource::File | DefSource::ForcedInclude | DefSource::Restored => {
            lc.map_or_else(|| "<unknown>".to_owned(), |l| sm.file_name(l.file).to_owned())
        }
    };
    NonNeutralMacroProvenance { file, line, loc, reason }
}

/// Recognizes only a helper whose sole parameter occurs once, as the left
/// operand of a literal-suffix paste ([cpp.concat], [lex.ppnumber]).
fn is_literal_suffix_helper(def: &kiln_pp::MacroDef, syms: &Interner) -> bool {
    let [param] = def.params() else { return false };
    if def.is_builtin() || !def.is_function_like() || def.is_variadic() {
        return false;
    }
    let mut body = def.body().map(|t| t.kind);
    let (Some(left), Some(paste), Some(right), None) =
        (body.next(), body.next(), body.next(), body.next())
    else {
        return false;
    };
    is_literal_suffix_paste(*param, [left, paste, right], syms)
}

fn is_literal_suffix_paste(param: Symbol, body: [TokKind; 3], syms: &Interner) -> bool {
    let [TokKind::Identifier(left), TokKind::Punct(Punct::HashHash), TokKind::Identifier(suffix)] =
        body
    else {
        return false;
    };
    left == param && suffix != param && is_integer_suffix(syms.as_str(suffix))
}

fn is_integer_suffix(suffix: &str) -> bool {
    matches!(
        suffix,
        "u" | "U"
            | "l"
            | "L"
            | "ll"
            | "LL"
            | "ul"
            | "uL"
            | "Ul"
            | "UL"
            | "lu"
            | "lU"
            | "Lu"
            | "LU"
            | "ull"
            | "uLL"
            | "Ull"
            | "ULL"
            | "llu"
            | "llU"
            | "LLu"
            | "LLU"
    )
}

/// Reads only an exact physical definition of the suffix helper from a
/// skipped directive. The scratch lexer leaves the AST's symbols alone.
fn is_skipped_literal_suffix_helper(
    sm: &SourceManager,
    opts: LexOptions,
    row: &SkippedMacro,
    syms: &Interner,
) -> bool {
    if !row.is_define()
        || !row.function_like
        || sm.is_macro_loc(row.hash)
        || sm.is_macro_loc(row.end)
    {
        return false;
    }
    let (Some((base, _)), Some(len), Some((file, lo)), Some((end_file, hi))) = (
        sm.entry_bounds(row.hash),
        sm.same_entry_distance(row.hash, row.end),
        sm.offset_of(row.hash),
        sm.offset_of(row.end),
    ) else {
        return false;
    };
    let text = sm.text(file);
    if file != end_file
        || hi.checked_sub(lo) != Some(len)
        || !text.is_char_boundary(lo as usize)
        || !text.is_char_boundary(hi as usize)
    {
        return false;
    }
    let mut lexer = Lexer::new_in_range(sm, syms, file, lo..hi, base, opts);
    lexer.set_in_directive(true);
    lexer.set_keep_comments(false);
    let [hash, directive, name, open, param, close, left, paste, right, eod] =
        [(); 10].map(|()| lexer.next());
    let (TokKind::Identifier(directive), TokKind::Identifier(name_id), TokKind::Identifier(param)) =
        (directive.kind, name.kind, param.kind)
    else {
        return false;
    };
    hash.kind == TokKind::Punct(Punct::Hash)
        && hash.span.lo == row.hash
        && syms.as_str(directive) == "define"
        && row.name() == Some(syms.as_str(name_id))
        && name.span == row.name_span
        && open.kind == TokKind::Punct(Punct::LParen)
        && !open.has(TokFlags::LEADING_SPACE)
        && close.kind == TokKind::Punct(Punct::RParen)
        && is_literal_suffix_paste(param, [left.kind, paste.kind, right.kind], syms)
        && eod.kind == TokKind::Eod
        && lexer.offset() == hi
        && lexer.diagnostics().is_empty()
}

/// Inspects a single live `Definition` for Part (2) per-command neutrality
/// without mutating `syms` (WP-5278 / WP-5282).
///
/// Returns `(Option<NonNeutralMacroReason>, Option<UnknownNeutralityReason>, Vec<&str>)`:
/// `NonNeutral` always takes precedence over `Unknown`, and the third element
/// lists all distinct known macro names referenced in the replacement list for
/// transitive closure.
fn analyze_pp_def_neutrality<'a>(
    index: &NeutralityIndex<'a>,
    name: &str,
    d: &kiln_pp::Definition,
    close_paste: impl FnOnce() -> bool,
) -> (Option<NonNeutralMacroReason>, Option<UnknownNeutralityReason>, Vec<&'a str>) {
    if d.def.is_builtin() {
        return if is_fixed_builtin_macro(name) {
            (None, None, Vec::new())
        } else {
            (None, Some(UnknownNeutralityReason::OpaqueDefinition), Vec::new())
        };
    }
    let body: Vec<Token> = d.def.body().collect();
    let params = d.def.params();
    let variadic_param = if d.def.is_variadic() { params.last().copied() } else { None };

    analyze_replacement(index, index.syms, name, params, variadic_param, &body, close_paste)
}

/// Share the structural checks between live bodies and exact relexes. A skipped
/// body uses a private interner, so its identifiers never escape this check.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn analyze_replacement<'a>(
    index: &NeutralityIndex<'_>,
    syms: &'a Interner,
    name: &str,
    params: &[Symbol],
    variadic_param: Option<Symbol>,
    body: &[Token],
    close_paste: impl FnOnce() -> bool,
) -> (Option<NonNeutralMacroReason>, Option<UnknownNeutralityReason>, Vec<&'a str>) {
    let sm = index.sm;
    let opts = index.opts;
    let all_macro_names = &index.all_macro_names;
    let literal_suffix_helpers = &index.literal_suffix_helpers;
    let mut stack: Vec<BracketFrame> = Vec::new();
    let mut bracket_depths: Vec<usize> = Vec::new();
    let mut paren_only_depth = 0u32;
    let mut paren_unbalanced = false;
    let mut bracket_unbalanced = false;
    let mut breaks_b1 = false;
    let mut breaks_b2 = false;
    let mut has_scope_keyword = false;
    let mut spelled_defined = false;
    let mut has_non_inert_pragma = false;
    let mut has_paste = false;
    let mut referenced_macros: Vec<&'a str> = Vec::new();

    let mut k = 0usize;
    while k < body.len() {
        // Allowlisted diagnostic `_Pragma("...")` produces zero C++ tokens.
        if let [t0, t1, t2, t3, ..] = &body[k..]
            && let TokKind::Identifier(id) = t0.kind
            && !params.contains(&id)
            && syms.as_str(id) == "_Pragma"
            && t1.kind == TokKind::Punct(Punct::LParen)
            && matches!(t2.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_))
            && t3.kind == TokKind::Punct(Punct::RParen)
            && decode_simple_string_literal(sm, *t2, opts)
                .is_some_and(|decoded| is_known_diagnostic_u_pragma_decoded(&decoded))
        {
            k += 4;
            continue;
        }
        // `__VA_OPT__(` nests on its own.
        if let [t0, t1, ..] = &body[k..]
            && let TokKind::Identifier(id) = t0.kind
            && syms.as_str(id) == "__VA_OPT__"
            && t1.kind == TokKind::Punct(Punct::LParen)
        {
            stack.push(BracketFrame::VaOpt);
            paren_only_depth += 1;
            k += 2;
            continue;
        }
        match body[k].kind {
            TokKind::Punct(Punct::LBrace) => stack.push(BracketFrame::Brace),
            TokKind::Punct(Punct::RBrace) => {
                if bracket_depths.last().is_some_and(|&depth| depth == stack.len()) {
                    bracket_unbalanced = true;
                }
                if stack.pop() != Some(BracketFrame::Brace) {
                    breaks_b1 = true;
                }
            }
            TokKind::Punct(Punct::LParen) => {
                stack.push(BracketFrame::Paren { counted: true });
                paren_only_depth += 1;
            }
            TokKind::Punct(Punct::RParen) => {
                if bracket_depths.last().is_some_and(|&depth| depth == stack.len()) {
                    bracket_unbalanced = true;
                }
                if paren_only_depth == 0 {
                    paren_unbalanced = true;
                } else {
                    paren_only_depth -= 1;
                }
                match stack.pop() {
                    Some(BracketFrame::Paren { .. } | BracketFrame::VaOpt) => {}
                    _ => breaks_b1 = true,
                }
            }
            TokKind::Punct(Punct::LSquare) => bracket_depths.push(stack.len()),
            TokKind::Punct(Punct::RSquare) => {
                if bracket_depths.pop() != Some(stack.len()) {
                    bracket_unbalanced = true;
                }
            }
            TokKind::Punct(Punct::Comma) => {
                if in_counted_group(&stack) && is_bare(&stack) {
                    breaks_b2 = true;
                }
            }
            TokKind::Punct(Punct::HashHash) => {
                has_paste = true;
            }
            TokKind::Identifier(id) => {
                if variadic_param == Some(id) {
                    if in_counted_group(&stack) && is_bare(&stack) {
                        breaks_b2 = true;
                    }
                } else if !params.contains(&id) {
                    let s = syms.as_str(id);
                    if s == "defined" {
                        spelled_defined = true;
                    }
                    if s == "_Pragma" {
                        has_non_inert_pragma = true;
                    }
                    if is_scope_keyword(s) {
                        has_scope_keyword = true;
                    }
                    // The argument adjacent to ## is used as written. A
                    // single pp-number stays a pp-number after suffix
                    // pasting and its result cannot be rescanned as a name.
                    if let [_, open, arg, close, ..] = &body[k..]
                        && open.kind == TokKind::Punct(Punct::LParen)
                        && arg.kind == TokKind::PpNumber
                        && close.kind == TokKind::Punct(Punct::RParen)
                        && literal_suffix_helpers.contains(s)
                    {
                        k += 4;
                        continue;
                    }
                    if s != name
                        && !matches!(s, "__VA_OPT__" | "__VA_ARGS__")
                        && !is_fixed_builtin_macro(s)
                        && all_macro_names.contains(s)
                        && !referenced_macros.contains(&s)
                    {
                        referenced_macros.push(s);
                    }
                }
            }
            _ => {}
        }
        k += 1;
    }

    if !stack.is_empty() {
        breaks_b1 = true;
    }
    if paren_only_depth != 0 {
        paren_unbalanced = true;
    }
    if !bracket_depths.is_empty() {
        bracket_unbalanced = true;
    }

    let non_neutral = if has_scope_keyword {
        Some(NonNeutralMacroReason::ScopeKeyword)
    } else if breaks_b1 || breaks_b2 {
        Some(NonNeutralMacroReason::UnbalancedBracesOrRuleB)
    } else if spelled_defined {
        Some(NonNeutralMacroReason::SpelledDefined)
    } else if paren_unbalanced {
        Some(NonNeutralMacroReason::UnbalancedParens)
    } else if bracket_unbalanced {
        Some(NonNeutralMacroReason::UnbalancedBrackets)
    } else if has_non_inert_pragma {
        Some(NonNeutralMacroReason::NonInertPragma)
    } else {
        None
    };

    if non_neutral.is_some() {
        return (non_neutral, None, Vec::new());
    }

    let unresolved_bare_alias = token_body_bare_alias_target(syms, name, params, body)
        .is_some_and(|target| !all_macro_names.contains(target));
    // Closing the paste does not discharge an independent unresolved
    // alias, even when both occur in one definition.
    let unknown = if has_paste && !close_paste() {
        Some(UnknownNeutralityReason::TokenPaste)
    } else if unresolved_bare_alias {
        Some(UnknownNeutralityReason::MacroAlias)
    } else {
        None
    };

    (None, unknown, referenced_macros)
}

/// Transitive per-command macro head-neutrality index (spec/ast.md §4.3.1).
///
/// Closes macro references in replacement lists through per-name verdicts with
/// cycle detection:
/// - Any referenced macro that evaluates to `NonNeutral(prov)` makes the
///   referring macro `NonNeutral(prov)` (precedence over `Unknown`).
/// - Unproved token pastes remain `Unknown(TokenPaste)` through references.
///   Cycles, unresolved bare aliases and other unresolved references use
///   `Unknown(MacroAlias)` or retain the local `Unknown` reason.
/// - If every referenced macro closes to `HeadNeutral` and the body itself is
///   balanced and head-neutral, the referring macro closes to `HeadNeutral`.
struct NeutralityIndex<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    syms: &'a Interner,
    opts: LexOptions,
    defs_by_name: FxHashMap<&'a str, Vec<&'a kiln_pp::Definition>>,
    pp: &'a PpRecord,
    skipped_defines: FxHashMap<&'a str, Vec<&'a SkippedMacro>>,
    push_pop_names: FxHashSet<&'a str>,
    skipped_pragmas_fallback: OnceCell<SkippedPragmaState>,
    all_macro_names: FxHashSet<&'a str>,
    literal_suffix_helpers: FxHashSet<&'a str>,
    enumerator_locs: OnceCell<FxHashMap<Symbol, Vec<Loc>>>,
    enum_alias_untested: OnceCell<enum_alias::UntestedCache>,
    memo: FxHashMap<&'a str, ExternalMacroNeutrality>,
    a7: Option<(&'a a7::Index, &'a super::A7PasteProductPolicy)>,
    assumed_products: Option<BTreeSet<String>>,
}

impl<'a> NeutralityIndex<'a> {
    fn new(ast: &'a Ast, sm: &'a SourceManager, pp: &'a PpRecord) -> Self {
        let syms = ast.symbols();
        let opts =
            ast.placement_lex_options.unwrap_or_else(|| LexOptions::new(kiln_lex::Std::Cxx20));
        let mut defs_by_name: FxHashMap<&'a str, Vec<&'a kiln_pp::Definition>> =
            FxHashMap::default();
        let mut all_macro_names: FxHashSet<&'a str> = FxHashSet::default();
        for d in pp.defs() {
            let dname = syms.as_str(d.def.name());
            all_macro_names.insert(dname);
            defs_by_name.entry(dname).or_default().push(d);
        }
        let mut literal_suffix_helpers: FxHashSet<&str> = defs_by_name
            .iter()
            .filter_map(|(&name, defs)| {
                defs.iter().all(|d| is_literal_suffix_helper(&d.def, syms)).then_some(name)
            })
            .collect();
        let mut skipped_defines: FxHashMap<&str, Vec<&SkippedMacro>> = FxHashMap::default();
        let mut scratch_syms = None;
        for row in pp.skipped_macros() {
            if row.is_define()
                && let Some(name) = row.name()
            {
                all_macro_names.insert(name);
                skipped_defines.entry(name).or_default().push(row);
                if literal_suffix_helpers.contains(name)
                    && !is_skipped_literal_suffix_helper(
                        sm,
                        opts,
                        row,
                        scratch_syms.get_or_insert_with(Interner::new),
                    )
                {
                    literal_suffix_helpers.remove(name);
                }
            }
        }
        let mut push_pop_names: FxHashSet<&'a str> = FxHashSet::default();
        for ev in pp.stack_events() {
            let ename = syms.as_str(ev.name);
            all_macro_names.insert(ename);
            push_pop_names.insert(ename);
            literal_suffix_helpers.remove(ename);
        }
        Self {
            ast,
            sm,
            syms,
            opts,
            defs_by_name,
            pp,
            skipped_defines,
            push_pop_names,
            skipped_pragmas_fallback: OnceCell::new(),
            all_macro_names,
            literal_suffix_helpers,
            enumerator_locs: OnceCell::new(),
            enum_alias_untested: OnceCell::new(),
            memo: FxHashMap::default(),
            a7: None,
            assumed_products: None,
        }
    }

    pub(super) fn skipped_pragmas(&self) -> &SkippedPragmaState {
        let key = PragmaOpsCacheKey::of(self.sm, self.syms, self.pp, self.opts);
        if let Some(facts) = record_facts(self.pp) {
            let entry = facts.skipped_pragmas.get_or_init(|| CachedSkippedPragmas {
                key,
                state: pragma_ops::collect(
                    self.sm,
                    self.syms,
                    self.pp,
                    self.opts,
                    &self.all_macro_names,
                ),
            });
            if entry.key == key {
                return &entry.state;
            }
        }
        self.skipped_pragmas_fallback.get_or_init(|| {
            pragma_ops::collect(self.sm, self.syms, self.pp, self.opts, &self.all_macro_names)
        })
    }

    pub(super) fn has_live_push_pop(&self, name: &str) -> bool {
        self.push_pop_names.contains(name)
    }

    pub(super) fn has_push_pop(&self, name: &str) -> bool {
        self.push_pop_names.contains(name) || self.skipped_pragmas().has_any_for(name)
    }

    fn eval_local_root(&mut self, name: &'a str) -> ExternalMacroNeutrality {
        if let Some(cached) = self.memo.get(name) {
            return cached.clone();
        }
        let mut visiting: FxHashSet<&'a str> = FxHashSet::default();
        let mut cycle_unknown: FxHashSet<&'a str> = FxHashSet::default();
        let (verdict, _hit_cycle) = self.eval_local_rec(name, &mut visiting, &mut cycle_unknown);
        self.memo.insert(name, verdict.clone());
        verdict
    }

    #[allow(clippy::too_many_lines)]
    fn eval_local_rec(
        &mut self,
        name: &'a str,
        visiting: &mut FxHashSet<&'a str>,
        cycle_unknown: &mut FxHashSet<&'a str>,
    ) -> (ExternalMacroNeutrality, bool) {
        if let Some(cached) = self.memo.get(name) {
            return (cached.clone(), false);
        }
        if visiting.contains(name) || cycle_unknown.contains(name) {
            return (ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias), true);
        }
        visiting.insert(name);

        let mut any_func = false;
        let mut any_obj = false;
        let mut mixed_prov: Option<NonNeutralMacroProvenance> = None;
        let mut first_unknown: Option<UnknownNeutralityReason> = None;
        let mut referenced: Vec<&'a str> = Vec::new();
        let mut direct_non_neutral: Option<NonNeutralMacroProvenance> = None;

        if let Some(defs) = self.defs_by_name.get(name) {
            for &d in defs {
                if !d.def.is_builtin() {
                    if d.def.is_function_like() {
                        if deprecated_annotation::live_candidate(self.syms, &d.def) {
                            first_unknown.get_or_insert(UnknownNeutralityReason::MacroAlias);
                        }
                        if any_obj && mixed_prov.is_none() {
                            mixed_prov = Some(def_provenance(
                                self.sm,
                                d,
                                NonNeutralMacroReason::MixedObjectAndFunctionLike,
                            ));
                        }
                        any_func = true;
                    } else {
                        if any_func && mixed_prov.is_none() {
                            mixed_prov = Some(def_provenance(
                                self.sm,
                                d,
                                NonNeutralMacroReason::MixedObjectAndFunctionLike,
                            ));
                        }
                        any_obj = true;
                    }
                }
                let a7 = self.a7;
                let mut admitted = None;
                let (nn, mut unk, refs) = analyze_pp_def_neutrality(self, name, d, || {
                    let Some((proofs, policy)) = a7 else { return false };
                    let Some(names) = proofs.admit_command(name, policy) else { return false };
                    admitted = Some(names.iter().cloned().collect::<Vec<_>>());
                    true
                });
                if let Some(names) = admitted {
                    self.assumed_products.get_or_insert_with(BTreeSet::new).extend(names);
                }
                if nn.is_none()
                    && unk == Some(UnknownNeutralityReason::MacroAlias)
                    && enum_alias::prove_def(self, name, d)
                {
                    unk = None;
                }
                if let Some(reason) = nn {
                    direct_non_neutral = Some(def_provenance(self.sm, d, reason));
                    break;
                }
                if let Some(u) = unk
                    && (first_unknown.is_none()
                        || (u == UnknownNeutralityReason::TokenPaste
                            && first_unknown == Some(UnknownNeutralityReason::MacroAlias)))
                {
                    first_unknown = Some(u);
                }
                for r in refs {
                    if !referenced.contains(&r) {
                        referenced.push(r);
                    }
                }
            }
        }

        if let Some(prov) = direct_non_neutral.or(mixed_prov) {
            visiting.remove(name);
            let v = ExternalMacroNeutrality::NonNeutral(prov);
            self.memo.insert(name, v.clone());
            return (v, false);
        }

        // Close referenced macros transitively; `NonNeutral` always takes
        // precedence over `Unknown`.
        let mut ref_unknown = None;
        let mut hit_cycle = false;
        for ref_name in referenced {
            let (ref_verdict, ref_cycle) = self.eval_local_rec(ref_name, visiting, cycle_unknown);
            if ref_cycle {
                hit_cycle = true;
            }
            match ref_verdict {
                ExternalMacroNeutrality::NonNeutral(prov) => {
                    visiting.remove(name);
                    let v = ExternalMacroNeutrality::NonNeutral(prov);
                    self.memo.insert(name, v.clone());
                    return (v, false);
                }
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste) => {
                    ref_unknown = Some(UnknownNeutralityReason::TokenPaste);
                }
                ExternalMacroNeutrality::Unknown(_) => {
                    ref_unknown.get_or_insert(UnknownNeutralityReason::MacroAlias);
                }
                ExternalMacroNeutrality::HeadNeutral => {}
            }
        }

        visiting.remove(name);

        let unknown = match (first_unknown, ref_unknown) {
            (
                Some(UnknownNeutralityReason::MacroAlias),
                Some(UnknownNeutralityReason::TokenPaste),
            ) => ref_unknown,
            _ => first_unknown.or(ref_unknown),
        };
        let verdict = if let Some(u) = unknown {
            ExternalMacroNeutrality::Unknown(u)
        } else if let Some(rows) = self.skipped_defines.get(name)
            && !skipped_definition::prove(self, name, rows)
        {
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
        } else if self.has_push_pop(name) {
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro)
        } else {
            ExternalMacroNeutrality::HeadNeutral
        };

        if hit_cycle {
            cycle_unknown.insert(name);
        } else {
            self.memo.insert(name, verdict.clone());
        }
        (verdict, hit_cycle)
    }
}

fn collect_entered_files(pp: &PpRecord) -> FxHashSet<FileId> {
    let mut entered_files: FxHashSet<FileId> = FxHashSet::default();
    if let Some(main) = pp.main_file() {
        entered_files.insert(main);
    }
    for &pf in pp.prefix_main_files() {
        entered_files.insert(pf);
    }
    for inc in pp.incs() {
        if let (Some(f), IncOutcome::Entered { .. }) = (inc.file, inc.outcome) {
            entered_files.insert(f);
        }
    }
    entered_files
}

fn live_unentered(inc: &kiln_pp::Inclusion, entered_files: &FxHashSet<FileId>) -> bool {
    if inc.kind == IncKind::Embed {
        return false;
    }
    match inc.outcome {
        IncOutcome::Entered { .. } | IncOutcome::Embedded => false,
        IncOutcome::SkippedOnce | IncOutcome::SkippedGuard { .. } => {
            !inc.file.is_some_and(|f| entered_files.contains(&f))
        }
        IncOutcome::NotFound
        | IncOutcome::DepthLimit
        | IncOutcome::AfterDepthLimit
        | IncOutcome::Malformed
        | IncOutcome::Imported => true,
    }
}

fn has_live_never_entered_header(pp: &PpRecord, entered_files: &FxHashSet<FileId>) -> bool {
    pp.incs().iter().any(|inc| live_unentered(inc, entered_files))
}

fn skipped_unentered(inc: &kiln_pp::SkippedInclusion, entered_files: &FxHashSet<FileId>) -> bool {
    inc.kind != IncKind::Embed
        && !(inc.operand_kind == SkippedIncOperandKind::HeaderName
            && matches!(inc.resolution, SkippedIncResolution::Found(f) if entered_files.contains(&f)))
}

fn short_range_tokens(
    sm: &SourceManager,
    syms: &Interner,
    opts: LexOptions,
    lo: Loc,
    hi: Loc,
    directive: bool,
) -> Option<Vec<Token>> {
    let (file, start) = sm.offset_of(lo)?;
    let (end_file, end) = sm.offset_of(hi)?;
    let (base, _) = sm.entry_bounds(lo)?;
    if end_file != file
        || Some(end.checked_sub(start)?) != sm.same_entry_distance(lo, hi)
        || sm.is_macro_loc(lo)
        || sm.is_macro_loc(hi)
        || sm.text(file).get(start as usize..end as usize).is_none()
    {
        return None;
    }
    let mut lexer = Lexer::new_in_range(sm, syms, file, start..end, base, opts);
    lexer.set_in_directive(directive);
    lexer.set_keep_comments(false);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next();
        if token.is_eof() || token.kind == TokKind::Eod {
            return (lexer.offset() == end && lexer.diagnostics().is_empty()).then_some(tokens);
        }
        // Fail closed on long operands and unrelated skipped text.
        if tokens.len() == 32 {
            return None;
        }
        tokens.push(token);
    }
}

/// Controls whether `check_skipped_inclusions_for_neutrality` may exempt
/// unentered angled `PlatformSystem` skipped includes (WP-5380).
#[derive(Clone, Copy)]
pub(super) enum A2NeutralityMode<'a> {
    /// Never exempt skipped includes.
    None,
    /// Exempt `PlatformSystem` angled skipped includes iff `root` passes
    /// [`macro_is_non_system`] (A2'(i) or A2'(iii)), merging any observed
    /// conditional feature-test wrapper guard arms into the returned A6 deps.
    NonSystem(&'a str),
    /// Exempt `PlatformSystem` angled skipped includes under A2'(i) or A2'(ii)
    /// for an audited `<stdint.h>` integer-limit macro already verified by
    /// `numeric_fallback::is_audited_platform_stdint_macro`.
    AuditedStdint,
    /// Exempt `PlatformSystem` angled `Found` skipped includes only when their
    /// full transitive include closure in `SkippedHeaderCache` is proved inert
    /// for every macro name in `watched` (no A2' assumption).
    StdintClosure(&'a [&'a str]),
}

/// Returns `Some(extra_a6)` iff `root` is eligible for the A2' platform-system
/// skipped include exemption (`spec/ast.md` §4.3.1), reusing the observed
/// `ConfigScopeIndex::open_names` classification (named by `-D`/`-U`, or in `E`
/// across all live and skipped read definitions, with observed conditional
/// `#ifndef`-guarded feature-test/0 wrappers charging their guard arms in
/// `extra_a6`):
/// - **A2'(i) (live user macro):** `root` has at least one live definition, and
///   `root` plus every macro transitively referenced in its live replacement
///   lists has only non-system file definitions, no system-header skipped
///   definitions or `#undef`s, and no open undefined body identifier; OR
/// - **A2'(iii) (absent non-open name):** `root` has no live definition, no
///   skipped definition or `#undef`, no live `#undef`, no macro-stack event,
///   and is not open in `ConfigScopeIndex::open_names`.
fn macro_is_non_system(
    ast: &Ast,
    sm: &SourceManager,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    root: &str,
) -> Option<A6Deps> {
    let cs_cell: OnceCell<Option<&ConfigScopeIndex>> = OnceCell::new();
    let get_cs = || {
        *cs_cell.get_or_init(|| {
            let pindex = ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
                super::source_instances(sm, pp)
            })?;
            Some(a7::any_observed_or_build(ast, sm, pp, pindex))
        })
    };

    let root_has_live_def = index.defs_by_name.get(root).is_some_and(|defs| !defs.is_empty());
    if !root_has_live_def {
        // `eval_local_root` has already returned `Unknown(PushPopMacro)` or
        // `Unknown(SkippedDefine)` for any live stack event or skipped
        // `#define` on an undefined root. Still reject skipped `#undef`, live
        // `#undef`, and any name open in `ConfigScopeIndex::open_names`.
        if pp.skipped_macros().iter().any(|row| row.name() == Some(root))
            || pp.undefs().iter().any(|u| index.syms.as_str(u.name) == root)
        {
            return None;
        }
        let cs = get_cs()?;
        let open = cs.open_names.as_ref()?;
        if open.contains(root) {
            return None;
        }
        let extra = cs.observed_ft_wrapper_arms.get(root).cloned().unwrap_or(A6Deps::None);
        return Some(extra);
    }

    let mut extra = A6Deps::None;
    let mut stack: Vec<&str> = vec![root];
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    while let Some(name) = stack.pop() {
        if !seen.insert(name) {
            continue;
        }
        if let Some(defs) = index.defs_by_name.get(name) {
            for d in defs {
                if d.source != DefSource::File
                    || d.def.is_builtin()
                    || sm.is_in_system_header(d.hash)
                {
                    return None;
                }
                for tok in d.def.body() {
                    if let TokKind::Identifier(id) = tok.kind
                        && !d.def.params().contains(&id)
                    {
                        let callee = index.syms.as_str(id);
                        if index.all_macro_names.contains(callee) {
                            stack.push(callee);
                        } else {
                            let cs = get_cs()?;
                            let open = cs.open_names.as_ref()?;
                            if open.contains(callee) {
                                return None;
                            }
                            if let Some(ft_a6) = cs.observed_ft_wrapper_arms.get(callee) {
                                extra.merge(ft_a6);
                            }
                        }
                    }
                }
            }
        }
        if let Some(rows) = index.skipped_defines.get(name)
            && rows.iter().any(|row| sm.is_in_system_header(row.hash))
        {
            return None;
        }
        if pp
            .undefs()
            .iter()
            .any(|u| index.syms.as_str(u.name) == name && sm.is_in_system_header(u.hash))
        {
            return None;
        }
    }
    Some(extra)
}

/// Returns `true` iff `sinc` is a resolved angled `#include <...>`
/// (`SkippedIncResolution::Found(_)`) whose `SkippedIncludeLookup` classifies
/// the target as `SkippedLookupResult::PlatformSystem`.
///
/// Always resolves through `SkippedIncludeLookup::resolve_skipped` — never
/// short-circuits on `sm.is_in_system_header(sinc.hash)` — so a `-I` user
/// directory shadowing `<cfg.h>` inside a `-isystem` header is never dropped.
fn skipped_include_is_a2_platform(
    sm: &SourceManager,
    pp: &PpRecord,
    sinc: &kiln_pp::SkippedInclusion,
) -> bool {
    if sinc.kind != IncKind::Include
        || sinc.operand_kind != SkippedIncOperandKind::HeaderName
        || !matches!(sinc.resolution, SkippedIncResolution::Found(_))
    {
        return false;
    }
    let Some(inner) = sinc.written.strip_prefix('<').and_then(|s| s.strip_suffix('>')) else {
        return false;
    };
    let Some(lookup) = pp.skipped_include_lookup() else {
        return false;
    };
    let includer = sm.offset_of(sinc.hash).map(|(fid, _)| sm.include_search_name(fid));
    matches!(
        lookup.resolve_skipped(sm, inner, true, includer),
        SkippedLookupResult::PlatformSystem { .. }
    )
}

type PendingSkippedChild = (usize, String, bool);

/// Per-file entry in [`NoopFileTable`] recording when an already-entered file
/// becomes a provable no-op on re-inclusion.
#[derive(Default)]
struct NoopFileEntry {
    /// Earliest valid `#pragma once` location in this file (by `tu_cmp`).
    once_loc: Option<Loc>,
    /// Earliest confirmed file-wide include guard `(live_def_hash, guard_name)`
    /// whose guard macro is untainted in the live TU.
    guard: Option<(Loc, String)>,
}

/// Per-TU table of already-entered files whose re-inclusion at a skipped
/// `#include` site `sinc_hash` is provably a no-op:
/// - `Some(None)` when the file executed an unconditional (or guard-only)
///   `#pragma once` strictly before `sinc_hash`; OR
/// - `Some(Some(guard_name))` when the file has a confirmed single-arm include
///   guard (`cond.is_guard()`) whose guard macro `guard_name` has its sole live
///   `DefSource::File` `#define` directly under that guard strictly before
///   `sinc_hash`, with no live `#undef`, `-U`, `push_macro`/`pop_macro`, or
///   skipped `#define`/`#undef` touching `guard_name`.
///
/// Built once lazily per `PlacementIndex`; `epoch(sm, sinc_hash)` partitions
/// all threshold locations in `tu_cmp` order so any two sites with the same
/// epoch observe the exact same `lookup` result for every `FileId`.
struct NoopFileTable {
    by_file: FxHashMap<FileId, NoopFileEntry>,
    sorted_thresholds: Vec<Loc>,
}

enum NoopReason<'a> {
    PragmaOnce,
    Guard(&'a str),
}

impl NoopFileTable {
    fn build(sm: &SourceManager, pp: &PpRecord, index: &NeutralityIndex<'_>) -> Self {
        let mut by_file: FxHashMap<FileId, NoopFileEntry> = FxHashMap::default();
        for &once_loc in pp.onces() {
            let Some((fid, _)) = sm.offset_of(once_loc) else {
                continue;
            };
            if !pp.cond_at(sm, once_loc).is_none_or(|c| pp.cond(c).is_guard()) {
                continue;
            }
            let slot = &mut by_file.entry(fid).or_default().once_loc;
            if slot.is_none_or(|prev| {
                kiln_ast::decl_order::tu_cmp(sm, once_loc, prev) == std::cmp::Ordering::Less
            }) {
                *slot = Some(once_loc);
            }
        }
        let mut tainted: FxHashSet<&str> = FxHashSet::default();
        for u in pp.undefs() {
            tainted.insert(index.syms.as_str(u.name));
        }
        for s in pp.stack_events() {
            tainted.insert(index.syms.as_str(s.name));
        }
        for r in pp.skipped_macros() {
            if let Some(name) = r.name() {
                tainted.insert(name);
            }
        }
        for (idx, cond) in pp.conds().iter().enumerate() {
            // `cond.is_guard()` (set by the preprocessor's multiple-include
            // optimizer) guarantees a single-arm file-wide guard closing at EOF.
            if !cond.is_guard() || cond.outcome() != CondOutcome::Taken {
                continue;
            }
            let Some((fid, _)) = sm.offset_of(cond.hash) else {
                continue;
            };
            let Some(guard_name) = taken_ifndef_guard_name(sm, index.opts, cond) else {
                continue;
            };
            let cix = CondIx::from_index(idx);
            let Some([live_def]) = index.defs_by_name.get(guard_name.as_str()).map(Vec::as_slice)
            else {
                continue;
            };
            // `pp.cond_at(sm, live_def.hash) == Some(cix)` guarantees `live_def` is
            // a `DefSource::File` `#define` inside `fid` directly under `cix`.
            if pp.cond_at(sm, live_def.hash) != Some(cix) || tainted.contains(guard_name.as_str()) {
                continue;
            }
            let slot = &mut by_file.entry(fid).or_default().guard;
            if slot.as_ref().is_none_or(|(prev, _)| {
                kiln_ast::decl_order::tu_cmp(sm, live_def.hash, *prev) == std::cmp::Ordering::Less
            }) {
                *slot = Some((live_def.hash, guard_name));
            }
        }
        let mut sorted_thresholds = Vec::with_capacity(by_file.len());
        for entry in by_file.values() {
            if let Some(loc) = entry.once_loc {
                sorted_thresholds.push(loc);
            }
            if let Some((loc, _)) = &entry.guard {
                sorted_thresholds.push(*loc);
            }
        }
        sorted_thresholds.sort_by(|&a, &b| kiln_ast::decl_order::tu_cmp(sm, a, b));
        Self { by_file, sorted_thresholds }
    }

    fn epoch(&self, sm: &SourceManager, sinc_hash: Loc) -> usize {
        self.sorted_thresholds.partition_point(|&loc| {
            kiln_ast::decl_order::tu_cmp(sm, loc, sinc_hash) == std::cmp::Ordering::Less
        })
    }

    fn lookup(&self, sm: &SourceManager, fid: FileId, sinc_hash: Loc) -> Option<NoopReason<'_>> {
        let entry = self.by_file.get(&fid)?;
        if entry.once_loc.is_some_and(|loc| {
            kiln_ast::decl_order::tu_cmp(sm, loc, sinc_hash) == std::cmp::Ordering::Less
        }) {
            return Some(NoopReason::PragmaOnce);
        }
        if let Some((loc, ref name)) = entry.guard
            && kiln_ast::decl_order::tu_cmp(sm, loc, sinc_hash) == std::cmp::Ordering::Less
        {
            return Some(NoopReason::Guard(name.as_str()));
        }
        None
    }
}

/// Site-independent summary of a single header lexed via
/// [`SkippedHeaderCache::lex_single_file`] for `StdintClosure` proofs.
struct ClosureFileSummary {
    search_name: String,
    bytes: usize,
    tokens: usize,
    locally_bad: bool,
    /// `name -> (has_define, has_undef)` observed anywhere in this file.
    macro_ops: FxHashMap<String, (bool, bool)>,
    pragma_pushed_or_popped: FxHashSet<String>,
    pending_children: Vec<(String, bool)>,
}

/// Lazy readable-header load state for a resolved [`CachedEdge::Target`].
#[derive(Clone)]
enum EdgeLoadState {
    Unloaded,
    Loaded(SkippedTargetKey),
    Failed,
}

/// Cached resolution of one literal `#include` directive inside a closure file.
enum CachedEdge {
    /// Unresolvable (`NotFound` or `Opaque`) — always fails closed.
    Bad,
    /// Resolved target: `sm_file` allows skipping as an already-entered no-op
    /// without reading disk; `loaded` caches the readable summary key once
    /// traversed (`Failed` means `resolve_skipped_readable` could not read it
    /// and fails closed whenever traversed).
    Target { sm_file: Option<FileId>, loaded: EdgeLoadState },
}

/// Lazy per-unit cache backing `StdintClosure` transitive-closure proofs
/// (stored on `PlacementIndex` via [`a7::stdint_closure`]).
///
/// Separates site-independent per-file lexing ([`ClosureFileSummary`]) from
/// site-dependent already-entered no-op checks ([`NoopFileTable`]) and memoizes
/// verdicts by `(root_fid, watched_names, noop_epoch)`.
struct StdintClosureCache {
    noop: NoopFileTable,
    roots: FxHashMap<FileId, Option<SkippedTargetKey>>,
    summaries: FxHashMap<SkippedTargetKey, ClosureFileSummary>,
    resolved_edges: FxHashMap<(String, String, bool), CachedEdge>,
    verdicts: FxHashMap<(FileId, Vec<String>, usize), bool>,
}

impl StdintClosureCache {
    fn new(sm: &SourceManager, pp: &PpRecord, index: &NeutralityIndex<'_>) -> Self {
        Self {
            noop: NoopFileTable::build(sm, pp, index),
            roots: FxHashMap::default(),
            summaries: FxHashMap::default(),
            resolved_edges: FxHashMap::default(),
            verdicts: FxHashMap::default(),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn load_summary(&mut self, opts: LexOptions, hdr: &ResolvedSkippedHeader) -> SkippedTargetKey {
        let key = hdr.key.clone();
        if self.summaries.contains_key(&key) {
            return key;
        }
        let interner = Interner::new();
        let pragma_op_sym = interner.intern("_Pragma");
        let ms_pragma_sym = interner.intern("__pragma");
        let mut cache = SkippedHeaderCache::new();
        let mut table = NameTable::new();
        let mut deferred = Pass1Deferred::default();
        let empty_guards = FxHashMap::default();
        let Some((raw, pending_children)) = cache.lex_single_file(
            &interner,
            opts,
            hdr,
            None,
            None,
            Loc::INVALID,
            &empty_guards,
            &mut table,
            &mut deferred,
        ) else {
            self.summaries.insert(
                key.clone(),
                ClosureFileSummary {
                    search_name: hdr.search_name.clone(),
                    bytes: hdr.text.len(),
                    tokens: cache.tokens_lexed,
                    locally_bad: true,
                    macro_ops: FxHashMap::default(),
                    pragma_pushed_or_popped: FxHashSet::default(),
                    pending_children: Vec::new(),
                },
            );
            return key;
        };

        // Defensive fail-closed invariant: `cache.any_budget_exceeded` tracks
        // `raw.budget_exceeded` for this single-file lex; checking both ensures
        // any future budget failure path rejects the summary.
        let mut locally_bad = cache.any_budget_exceeded
            || raw.budget_exceeded
            || raw.has_lex_error
            || table.all_unstable
            || raw.child_edges.len() != pending_children.len()
            || table
                .entries
                .values()
                .any(|e| e.has_non_inert_pragma || e.body_refs.contains(&ms_pragma_sym));

        if !locally_bad {
            for (idx, ev) in raw.events.iter().enumerate() {
                match *ev {
                    ScanEvent::NonInertDir { .. } => {
                        locally_bad = true;
                        break;
                    }
                    ScanEvent::Ident { sym, .. } if sym == ms_pragma_sym => {
                        locally_bad = true;
                        break;
                    }
                    ScanEvent::Ident { sym, .. } if sym == pragma_op_sym => {
                        let plain_lit = matches!(
                            raw.events.get(idx + 1..idx + 4),
                            Some([
                                ScanEvent::Punct { punct: Punct::LParen, .. },
                                ScanEvent::StringTok { .. },
                                ScanEvent::Punct { punct: Punct::RParen, .. },
                            ])
                        );
                        if !plain_lit {
                            locally_bad = true;
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut macro_ops: FxHashMap<String, (bool, bool)> = FxHashMap::default();
        for &(sym, is_def) in &raw.macro_ops {
            let entry = macro_ops.entry(interner.as_str(sym).to_owned()).or_insert((false, false));
            if is_def {
                entry.0 = true;
            } else {
                entry.1 = true;
            }
        }
        let pragma_pushed_or_popped: FxHashSet<String> = table
            .pragma_pushed_or_popped
            .into_iter()
            .map(|sym| interner.as_str(sym).to_owned())
            .collect();
        let pending_children: Vec<(String, bool)> =
            pending_children.into_iter().map(|(_, cname, cangled)| (cname, cangled)).collect();

        self.summaries.insert(
            key.clone(),
            ClosureFileSummary {
                search_name: hdr.search_name.clone(),
                bytes: hdr.text.len(),
                tokens: cache.tokens_lexed,
                locally_bad,
                macro_ops,
                pragma_pushed_or_popped,
                pending_children,
            },
        );
        key
    }

    fn resolve_root(
        &mut self,
        sm: &SourceManager,
        lookup: &dyn SkippedIncludeLookup,
        opts: LexOptions,
        fid: FileId,
    ) -> Option<SkippedTargetKey> {
        if let Some(cached) = self.roots.get(&fid) {
            return cached.clone();
        }
        let path = sm.include_search_name(fid);
        let resolved = match lookup.resolve_skipped_readable(sm, path, path.starts_with('/'), None)
        {
            // Defensive fail-closed invariant: `resolve_skipped_readable` on a
            // loaded `FileId`'s search name normally maps back to `Some(fid)`;
            // verifying `hdr.sm_file == Some(fid)` guards against path aliasing
            // or shadowing in custom lookup implementations.
            SkippedLookupResult::Found(hdr) if hdr.sm_file == Some(fid) => {
                Some(self.load_summary(opts, &hdr))
            }
            _ => None,
        };
        self.roots.insert(fid, resolved.clone());
        resolved
    }

    /// Proves without relying on A2' that a resolved skipped `Found(fid)`
    /// header's full transitive include closure (recursing through both user
    /// and `PlatformSystem` children, skipping only already-entered children
    /// whose re-inclusion at `sinc_hash` is provably a no-op) cannot define,
    /// `#undef`, or `push_macro`/`pop_macro` any macro in `watched_names`, nor
    /// `#undef` / push-pop any relied-upon include guard.
    #[allow(clippy::too_many_lines)]
    fn is_inert_for(
        &mut self,
        sm: &SourceManager,
        lookup: &dyn SkippedIncludeLookup,
        opts: LexOptions,
        sinc_hash: Loc,
        fid: FileId,
        watched_names: &[&str],
    ) -> bool {
        let noop_epoch = self.noop.epoch(sm, sinc_hash);
        let mut watched_key: Vec<String> = watched_names.iter().map(|s| (*s).to_owned()).collect();
        if watched_key.len() > 1 {
            watched_key.sort();
            watched_key.dedup();
        }
        let verdict_key = (fid, watched_key, noop_epoch);
        if let Some(&cached) = self.verdicts.get(&verdict_key) {
            return cached;
        }
        let verdict = self.eval_closure(sm, lookup, opts, sinc_hash, fid, watched_names);
        self.verdicts.insert(verdict_key, verdict);
        verdict
    }

    #[allow(clippy::too_many_lines)]
    fn eval_closure(
        &mut self,
        sm: &SourceManager,
        lookup: &dyn SkippedIncludeLookup,
        opts: LexOptions,
        sinc_hash: Loc,
        fid: FileId,
        watched_names: &[&str],
    ) -> bool {
        let Some(root_key) = self.resolve_root(sm, lookup, opts, fid) else {
            return false;
        };
        let mut stack: Vec<(SkippedTargetKey, usize)> = vec![(root_key, 0)];
        let mut visited: FxHashSet<SkippedTargetKey> = FxHashSet::default();
        let mut visited_order: Vec<SkippedTargetKey> = Vec::new();
        let mut relied_guards: FxHashSet<String> = FxHashSet::default();
        let mut files_visited: usize = 0;
        let mut bytes_visited: usize = 0;
        let mut tokens_visited: usize = 0;

        while let Some((key, depth)) = stack.pop() {
            if !visited.insert(key.clone()) {
                continue;
            }
            // Cost-bounding fail-closed limits: exceeding the closure depth,
            // file, byte, or token cap conservatively refuses the closure
            // exemption and keeps the `SkippedInclude` receipt.
            if depth >= MAX_SKIPPED_DEPTH || files_visited >= MAX_SKIPPED_FILES {
                return false;
            }
            let Some(summary) = self.summaries.get(&key) else {
                return false;
            };
            if summary.locally_bad
                || bytes_visited.saturating_add(summary.bytes) > MAX_SKIPPED_BYTES
                || tokens_visited.saturating_add(summary.tokens) > MAX_SKIPPED_TOKENS
            {
                return false;
            }
            if watched_names.iter().any(|&w| {
                summary.macro_ops.contains_key(w) || summary.pragma_pushed_or_popped.contains(w)
            }) {
                return false;
            }
            files_visited += 1;
            bytes_visited += summary.bytes;
            tokens_visited += summary.tokens;
            let includer = summary.search_name.clone();
            let children = summary.pending_children.clone();
            visited_order.push(key);

            for (cname, cangled) in children {
                // Angled `#include <...>` lookup ignores the includer directory
                // ([cpp.include]/2), so share its cached edge across all files.
                let edge_key = (
                    if cangled { String::new() } else { includer.clone() },
                    cname.clone(),
                    cangled,
                );
                let inc_arg = if cangled { None } else { Some(includer.as_str()) };
                if !self.resolved_edges.contains_key(&edge_key) {
                    let edge = match lookup.resolve_skipped(sm, &cname, cangled, inc_arg) {
                        SkippedLookupResult::NotFound | SkippedLookupResult::Opaque => {
                            CachedEdge::Bad
                        }
                        SkippedLookupResult::PlatformSystem { sm_file } => {
                            CachedEdge::Target { sm_file, loaded: EdgeLoadState::Unloaded }
                        }
                        SkippedLookupResult::Found(chdr) => {
                            if chdr
                                .sm_file
                                .is_some_and(|cfid| self.noop.lookup(sm, cfid, sinc_hash).is_some())
                            {
                                CachedEdge::Target {
                                    sm_file: chdr.sm_file,
                                    loaded: EdgeLoadState::Unloaded,
                                }
                            } else {
                                let ckey = self.load_summary(opts, &chdr);
                                CachedEdge::Target {
                                    sm_file: chdr.sm_file,
                                    loaded: EdgeLoadState::Loaded(ckey),
                                }
                            }
                        }
                    };
                    self.resolved_edges.insert(edge_key.clone(), edge);
                }

                let (sm_file, loaded) = match self.resolved_edges.get(&edge_key) {
                    Some(CachedEdge::Target { sm_file, loaded }) => (*sm_file, loaded.clone()),
                    _ => return false,
                };
                if let Some(cfid) = sm_file
                    && let Some(reason) = self.noop.lookup(sm, cfid, sinc_hash)
                {
                    if let NoopReason::Guard(guard_name) = reason {
                        relied_guards.insert(guard_name.to_owned());
                    }
                    continue;
                }
                let child_key = match loaded {
                    EdgeLoadState::Loaded(ckey) => ckey,
                    EdgeLoadState::Failed => return false,
                    EdgeLoadState::Unloaded => {
                        if let SkippedLookupResult::Found(chdr) =
                            lookup.resolve_skipped_readable(sm, &cname, cangled, inc_arg)
                        {
                            let ckey = self.load_summary(opts, &chdr);
                            self.resolved_edges.insert(
                                edge_key,
                                CachedEdge::Target {
                                    sm_file: chdr.sm_file,
                                    loaded: EdgeLoadState::Loaded(ckey.clone()),
                                },
                            );
                            ckey
                        } else {
                            self.resolved_edges.insert(
                                edge_key,
                                CachedEdge::Target { sm_file, loaded: EdgeLoadState::Failed },
                            );
                            return false;
                        }
                    }
                };
                stack.push((child_key, depth + 1));
            }
        }

        if !relied_guards.is_empty() {
            for key in &visited_order {
                let Some(summary) = self.summaries.get(key) else {
                    return false;
                };
                if relied_guards.iter().any(|g| {
                    summary.macro_ops.get(g).is_some_and(|&(_, has_undef)| has_undef)
                        || summary.pragma_pushed_or_popped.contains(g)
                }) {
                    return false;
                }
            }
        }
        true
    }
}

enum ClosureCacheGuard<'a> {
    Cached(std::sync::MutexGuard<'a, StdintClosureCache>),
    Local(StdintClosureCache),
}

impl std::ops::Deref for ClosureCacheGuard<'_> {
    type Target = StdintClosureCache;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Cached(g) => g,
            Self::Local(c) => c,
        }
    }
}

impl std::ops::DerefMut for ClosureCacheGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Cached(g) => g,
            Self::Local(c) => c,
        }
    }
}

/// Checks the alternatives of live computed includes as well as
/// never-entered skipped `#include` directives in
/// `pp.skipped_inclusions()` (skipped conditional arms and false
/// `#if __has_include(...)` groups).
///
/// - When `options.a6_observed_configurations` is `false`, returns `Err(())`
///   if any skipped inclusion's target was not entered elsewhere in this
///   command (preserving `Unknown(NeverEnteredHeader)` with A6 OFF).
/// - When `options.a6_observed_configurations` is `true`, returns
///   `Ok((deps, assumptions))` listing every waived
///   `WaivedArmTarget::SkippedInclude` site (or `A6Deps::Unknown` if any
///   waived site lacks stable provenance), or `Err(())` if any candidate
///   skipped `#include` site was actually live in another inclusion instance
///   of this command (fail closed). When `a2_root` is `Some(root)` and `root`
///   is eligible under A2' (`macro_is_non_system`), a skipped angled
///   platform-system include is exempted under A2' and explicitly records
///   `PlacementAssumptions::A2_PLATFORM` in `assumptions`.
#[allow(clippy::too_many_lines)]
fn check_skipped_inclusions_for_neutrality<'a>(
    arms: impl FnOnce() -> &'a CondArmMap,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    entered_files: &FxHashSet<FileId>,
    options: &PlacementOptions,
    a2_mode: A2NeutralityMode<'_>,
) -> Result<(A6Deps, PlacementAssumptions), ()> {
    let sm = index.sm;
    let mut unentered: Vec<&kiln_pp::SkippedInclusion> = Vec::new();
    let mut assumptions = PlacementAssumptions::NONE;
    let mut extra_a6 = A6Deps::None;
    let allow_a2: OnceCell<Option<A6Deps>> = OnceCell::new();
    let mut closure_cache: Option<ClosureCacheGuard<'_>> = None;
    for sinc in pp.skipped_inclusions() {
        if skipped_unentered(sinc, entered_files) {
            if !options.a6_observed_configurations {
                return Err(());
            }
            match a2_mode {
                A2NeutralityMode::None => {}
                A2NeutralityMode::AuditedStdint => {
                    if skipped_include_is_a2_platform(sm, pp, sinc) {
                        assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                        continue;
                    }
                }
                A2NeutralityMode::StdintClosure(watched) => {
                    if skipped_include_is_a2_platform(sm, pp, sinc)
                        && let SkippedIncResolution::Found(fid) = sinc.resolution
                        && let Some(lookup) = pp.skipped_include_lookup()
                    {
                        let cache = closure_cache.get_or_insert_with(|| {
                            if let Some(pindex) =
                                index.ast.placement_index(sm, std::ptr::from_ref(pp).addr(), || {
                                    super::source_instances(sm, pp)
                                })
                            {
                                ClosureCacheGuard::Cached(
                                    a7::stdint_closure(sm, pp, index, pindex)
                                        .lock()
                                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                                )
                            } else {
                                ClosureCacheGuard::Local(StdintClosureCache::new(sm, pp, index))
                            }
                        });
                        if cache.is_inert_for(
                            sm,
                            lookup.as_ref(),
                            index.opts,
                            sinc.hash,
                            fid,
                            watched,
                        ) {
                            continue;
                        }
                    }
                }
                A2NeutralityMode::NonSystem(root) => {
                    if skipped_include_is_a2_platform(sm, pp, sinc)
                        && let Some(ft_a6) = allow_a2
                            .get_or_init(|| macro_is_non_system(index.ast, sm, index, pp, root))
                    {
                        assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                        extra_a6.merge(ft_a6);
                        continue;
                    }
                }
            }
            unentered.push(sinc);
        }
    }
    // A skipped directive can be live in another instance of the same
    // file. Reject that conflict before indexing every conditional in the
    // unit. The full lookup below also handles distinct IDs for one path.
    if !unentered.is_empty() {
        let sites: FxHashSet<_> = unentered
            .iter()
            .filter(|inc| inc.hash.is_file())
            .filter_map(|inc| sm.offset_of(inc.hash))
            .collect();
        if pp
            .incs()
            .iter()
            .filter_map(|inc| live_include_site(sm, inc))
            .any(|site| sites.contains(&site))
        {
            return Err(());
        }
    }
    let map = std::cell::LazyCell::new(arms);
    let mut deps = include_operand::check(index, pp, || *map, options.a6_observed_configurations)?;
    deps.merge(&extra_a6);
    if unentered.is_empty() {
        return Ok((deps, assumptions));
    }

    let cond_arm_map = *map;
    for sinc in unentered {
        deps.insert_lookup(skipped_inclusion_lookup(sm, pp, cond_arm_map, sinc.hash));
    }

    if deps.has_conflict() {
        Err(())
    } else if deps.is_none() {
        Ok((A6Deps::Unknown, assumptions))
    } else {
        Ok((deps, assumptions))
    }
}

/// One exclusion rule for a missing header and for a possible change
/// to the declaration boundary at an otherwise read header.
fn skipped_inclusion_lookup(
    sm: &SourceManager,
    pp: &PpRecord,
    arms: &CondArmMap,
    hash: Loc,
) -> ArmTargetLookup {
    let Some((base, _)) = sm.entry_bounds(hash) else {
        return ArmTargetLookup::Unidentifiable;
    };
    let stack: Vec<_> = condition_stack(sm, pp, base, hash).collect();
    let Some(arm) = stack.into_iter().rev().find(|&c| pp.cond(c).outcome() != CondOutcome::Taken)
    else {
        return ArmTargetLookup::Unidentifiable;
    };
    let chain = pp.cond(arm).opener().unwrap_or(arm);
    arms.skipped_include_target(sm, chain, arm, hash)
}

fn cond_rows_by_instance(sm: &SourceManager, pp: &PpRecord) -> FxHashMap<Loc, Vec<CondIx>> {
    let mut rows: FxHashMap<Loc, Vec<CondIx>> = FxHashMap::default();
    for (i, row) in pp.conds().iter().enumerate() {
        if let Some((base, _)) = sm.entry_bounds(row.hash) {
            rows.entry(base).or_default().push(CondIx::from_index(i));
        }
    }
    rows
}

fn macro_neutrality_record_complete(pp: &PpRecord) -> bool {
    !pp.gaps().contains(RecordFlags::TRUNCATED)
        && !pp.gaps().contains(RecordFlags::LOC_SPACE_EXHAUSTED)
        && !pp.gaps().contains(RecordFlags::IMPORTED)
        && !pp.gaps().contains(RecordFlags::RESTORED)
        && pp.images().is_empty()
        && !pp.incs().iter().any(|inc| inc.outcome == IncOutcome::Imported)
}

/// Per-command external-macro head-neutrality query with default options
/// (A6 OFF; spec/ast.md §4.3.1, WP-5278 / WP-5282).
pub(crate) fn external_macro_neutrality(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    name: &str,
) -> ExternalMacroNeutrality {
    external_macro_neutrality_with_options(ast, sm, pp, name, &PlacementOptions::off()).verdict
}

enum MaybeCachedArms<'a> {
    Cached(&'a CondArmMap),
    Owned(Box<CondArmMap>),
}

impl<'a> MaybeCachedArms<'a> {
    fn for_unit(ast: &'a Ast, sm: &SourceManager, pp: &PpRecord) -> Self {
        if let Some(pindex) = ast
            .placement_index(sm, std::ptr::from_ref(pp).addr(), || super::source_instances(sm, pp))
        {
            Self::Cached(a7::cond_arms(sm, pp, pindex))
        } else {
            Self::Owned(Box::new(CondArmMap::build(sm, pp, &cond_rows_by_instance(sm, pp))))
        }
    }

    fn as_ref(&self) -> &CondArmMap {
        match self {
            Self::Cached(m) => m,
            Self::Owned(m) => m,
        }
    }
}

/// Per-command external-macro head-neutrality query accepting caller opt-in
/// [`PlacementOptions`] and returning [`ExternalMacroNeutralityEvidence`]
/// (spec/ast.md §4.3.1, WP-5282).
#[allow(clippy::too_many_lines)]
pub(crate) fn external_macro_neutrality_with_options(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    name: &str,
    options: &PlacementOptions,
) -> ExternalMacroNeutralityEvidence {
    let plain = |verdict| ExternalMacroNeutralityEvidence {
        unknown_provenance: provenance::neutrality(ast, sm, Some(pp), name, options, &verdict),
        verdict,
        assumptions: PlacementAssumptions::NONE,
        assumed_observed_arms: AssumedObservedArms::None,
        assumed_paste_products: AssumedPasteProducts::None,
    };
    if pp.scope() != PpRecordScope::Full {
        return plain(ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord));
    }
    // The same command supplies both the fallback and skipped-include
    // receipts. Index its arms only after the cheap checks succeed, reusing
    // the per-unit `PlacementIndex` cache when available.
    let arms = std::cell::LazyCell::new(|| MaybeCachedArms::for_unit(ast, sm, pp));
    let mut index = NeutralityIndex::new(ast, sm, pp);
    index.a7 = a7::enabled(ast, sm, pp, options).map(|proofs| (proofs, &options.a7));
    let mut fallback = None;
    let mut external = A5Deps::None;
    if let Some(&interned) = index.all_macro_names.get(name) {
        match index.eval_local_root(interned) {
            ExternalMacroNeutrality::NonNeutral(prov) => {
                return plain(ExternalMacroNeutrality::NonNeutral(prov));
            }
            ExternalMacroNeutrality::Unknown(reason) => {
                let no_credit = !options.a6_observed_configurations;
                if !matches!(
                    reason,
                    UnknownNeutralityReason::SkippedDefine
                        | UnknownNeutralityReason::MacroAlias
                        | UnknownNeutralityReason::PushPopMacro
                ) || !macro_neutrality_record_complete(pp)
                    || no_credit && !deprecated_annotation::direct_candidate(&index, name)
                {
                    return plain(ExternalMacroNeutrality::Unknown(reason));
                }
                let mut visibility = || {
                    export_annotation::prove(
                        ast,
                        &index,
                        pp,
                        arms.as_ref(),
                        name,
                        None,
                        &mut external,
                    )
                };
                let proof = match reason {
                    _ if no_credit => None,
                    UnknownNeutralityReason::SkippedDefine => {
                        if let Some((deps, extra_assumptions)) =
                            numeric_fallback::prove(&index, pp, || arms.as_ref(), name)
                        {
                            let mut assumptions = PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS;
                            assumptions.insert(extra_assumptions);
                            return ExternalMacroNeutralityEvidence {
                                unknown_provenance: Vec::new(),
                                verdict: ExternalMacroNeutrality::HeadNeutral,
                                assumptions,
                                assumed_observed_arms: deps.to_public(),
                                assumed_paste_products: AssumedPasteProducts::None,
                            };
                        }
                        visibility().or_else(|| observed::neutrality(ast, &index, name, options))
                    }
                    UnknownNeutralityReason::MacroAlias => {
                        compiler_call::prove(&index, pp, arms.as_ref(), name)
                            .or_else(visibility)
                            .or_else(|| {
                                body_builtin_call::prove(ast, &index, pp, arms.as_ref(), name, None)
                            })
                    }
                    UnknownNeutralityReason::PushPopMacro => {
                        if index.has_live_push_pop(name) {
                            None
                        } else {
                            export_annotation::prove(
                                ast,
                                &index,
                                pp,
                                arms.as_ref(),
                                name,
                                None,
                                &mut external,
                            )
                            .or_else(|| {
                                let mut deps = A6Deps::None;
                                index.skipped_pragmas().receipt_for(
                                    &index,
                                    pp,
                                    arms.as_ref(),
                                    name,
                                    &mut deps,
                                )?;
                                matches!(deps, A6Deps::Known(_)).then_some(deps)
                            })
                        }
                    }
                    _ => unreachable!("checked fallback reason"),
                };
                let Some(deps) = proof.or_else(|| {
                    deprecated_annotation::prove(
                        ast,
                        &index,
                        pp,
                        arms.as_ref(),
                        name,
                        None,
                        &mut external,
                    )
                }) else {
                    return plain(ExternalMacroNeutrality::Unknown(reason));
                };
                if no_credit && !deps.is_none()
                    || !external.is_none()
                        && (!matches!(options.a5, A5ExternalMacroPolicy::Allowlist(_))
                            || !a5_policy_admits(options, &external))
                {
                    return plain(ExternalMacroNeutrality::Unknown(reason));
                }
                fallback = Some((reason, deps));
            }
            ExternalMacroNeutrality::HeadNeutral => {}
        }
    }
    if !macro_neutrality_record_complete(pp) {
        return plain(ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord));
    }
    let entered_files = collect_entered_files(pp);
    if has_live_never_entered_header(pp, &entered_files) {
        return plain(ExternalMacroNeutrality::Unknown(
            UnknownNeutralityReason::NeverEnteredHeader,
        ));
    }
    match check_skipped_inclusions_for_neutrality(
        || arms.as_ref(),
        &index,
        pp,
        &entered_files,
        options,
        A2NeutralityMode::NonSystem(name),
    ) {
        Err(()) => {
            plain(ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader))
        }
        Ok((mut deps, inc_assumptions)) => {
            if let Some((reason, fallback_deps)) = fallback {
                deps.merge(&fallback_deps);
                if matches!(deps, A6Deps::Unknown | A6Deps::Conflict) {
                    return plain(ExternalMacroNeutrality::Unknown(reason));
                }
            }
            let mut result = neutral_evidence(&external, &deps, inc_assumptions);
            if let Some(names) = index.assumed_products {
                result.assumptions.insert(PlacementAssumptions::A7_PASTE_PRODUCTS);
                if !names.is_empty() {
                    result.assumed_paste_products = AssumedPasteProducts::Known(names);
                }
            }
            result
        }
    }
}

fn neutral_evidence(
    external: &A5Deps,
    deps: &A6Deps,
    extra_assumptions: PlacementAssumptions,
) -> ExternalMacroNeutralityEvidence {
    let mut assumptions = extra_assumptions;
    if !external.is_none() {
        assumptions.insert(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL);
    }
    if !deps.is_none() {
        assumptions.insert(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
    }
    ExternalMacroNeutralityEvidence {
        unknown_provenance: Vec::new(),
        verdict: ExternalMacroNeutrality::HeadNeutral,
        assumptions,
        assumed_observed_arms: deps.to_public(),
        assumed_paste_products: AssumedPasteProducts::None,
    }
}

/// Returns every macro name observed in this compile command that is proven
/// [`ExternalMacroNeutrality::NonNeutral`], mapped to its first
/// [`NonNeutralMacroProvenance`] (spec/ast.md §4.3.1, WP-5278 / WP-5282).
pub(crate) fn non_neutral_external_macros(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
) -> BTreeMap<String, NonNeutralMacroProvenance> {
    let mut out = BTreeMap::new();
    if pp.scope() != PpRecordScope::Full {
        return out;
    }
    let mut index = NeutralityIndex::new(ast, sm, pp);
    let names: Vec<&str> = index.defs_by_name.keys().copied().collect();
    for name in names {
        if let ExternalMacroNeutrality::NonNeutral(prov) = index.eval_local_root(name) {
            out.insert(name.to_owned(), prov);
        }
    }
    out
}

/// Fixed compiler dynamic builtin macros (`kiln_pp::builtin`) and `_Pragma`
/// that never expand to braces or scope heads.
fn is_fixed_builtin_macro(name: &str) -> bool {
    matches!(
        name,
        "_Pragma"
            | "__LINE__"
            | "__FILE__"
            | "__DATE__"
            | "__TIME__"
            | "__COUNTER__"
            | "__FLT_EVAL_METHOD__"
            | "__has_cpp_attribute"
            | "__has_c_attribute"
            | "__BASE_FILE__"
            | "__INCLUDE_LEVEL__"
            | "__TIMESTAMP__"
            | "__FILE_NAME__"
            | "__has_feature"
            | "__has_extension"
            | "__has_builtin"
            | "__has_constexpr_builtin"
            | "__has_attribute"
            | "__has_declspec_attribute"
            | "__has_embed"
            | "__has_include"
            | "__has_include_next"
            | "__has_warning"
            | "__is_identifier"
            | "__is_target_arch"
            | "__is_target_vendor"
            | "__is_target_os"
            | "__is_target_environment"
            | "__is_target_variant_os"
            | "__is_target_variant_environment"
            | "__building_module"
    )
}

#[cfg(test)]
mod brace_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::Std;
    use kiln_pp::{PpOptions, PpRecordScope, Preprocessor};

    #[test]
    fn wp5319_reduced_directive_requires_both_arm_and_site_evidence() {
        // A real skipped directive in a real closed arm, isolated from
        // the separate chain hazard and the macro's other arm witnesses.
        // Corrupt one input at a time: normal preprocessing can make
        // both locations unidentifiable together or refuse earlier.
        let src = "#ifdef ALT\n#define DECL 1\n#endif\n";
        let sm = SourceManager::new();
        let syms = Interner::new();
        let main = sm.add_virtual("directive.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Structure;
        let mut pp = Preprocessor::new(&sm, &engine, &syms, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();
        let mut arms = CondArmMap::build(&sm, &rec, &cond_rows_by_instance(&sm, &rec));
        let arm = CondIx::from_index(0);
        let hash = sm.loc(main, u32::try_from(src.find("#define").unwrap()).unwrap());
        let name = syms.intern("DECL");
        let credit = |arms: &CondArmMap, location| {
            let mut table = NameTable::new();
            table.reduced_directive(&sm, location, name, true, Some((arm, arm)));
            table.entries[&name].definition_credit(
                &sm,
                &rec,
                arms,
                "DECL",
                observed::LiveDefinition::CheckArms,
            )
        };
        assert!(matches!(credit(&arms, hash), A6Deps::Known(s) if s.len() == 2));
        // M1c: the arm alone must not form a complete receipt.
        assert_eq!(credit(&arms, Loc::INVALID), A6Deps::Unknown);
        // M2: even when no other witness records this lookup, keep
        // Unknown and the stronger same-command veto.
        let mut missing = arms.clone();
        missing.arm_index.remove(&arm);
        assert_eq!(credit(&missing, hash), A6Deps::Unknown);
        arms.live_arm_sites.insert((main, 0));
        assert_eq!(credit(&arms, hash), A6Deps::Conflict);
        assert_eq!(credit(&arms, Loc::INVALID).into_waiver(), None);
    }

    /// WP-5362, spec/ast.md §4.3.1. A closed builtin call can contribute
    /// only selector arms. Adding a later open name must preserve those arms.
    #[test]
    fn wp5362_empty_external_set_retains_selector_arms() {
        let target = WaivedArmTarget::ConditionalArm {
            file: "unit.cpp".to_owned(),
            chain_id: 2,
            arm_index: 1,
            byte_range: (34, 65),
            condition_text: "#elif defined(TEST_UNREACHABLE)".to_owned(),
        };
        let arms = A6Deps::Known([target].into());
        let mut merged = A5Deps::None;
        merged.merge(&A5Deps::Known(BTreeSet::new(), Some(Box::new(arms.clone()))));
        merged.merge(&A5Deps::single("TEST_UNREACHABLE"));
        let mut ev = Step7Evidence::default();
        ev.record_a5(
            &merged,
            &PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
        );
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Known(["TEST_UNREACHABLE".to_owned()].into())
        );
        assert_eq!(ev.assumed_observed_arms, arms.to_public());
    }

    /// WP-5354. A summary without a resolved name falls back to its opener.
    #[test]
    fn wp5354_opener_names_when_the_dependency_is_opaque() {
        use crate::placement::{MacroCommandOrigin, MacroUnknownCause, MacroUnknownProvenance};
        let sm = SourceManager::new();
        let ast =
            Ast::new(std::sync::Arc::new(Interner::new()), kiln_ast::types::TypeContext::default());
        let main =
            sm.add_virtual("test.cpp", "#if defined(FLAG) || OTHER\n#endif\n".to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &engine, ast.symbols(), opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();
        let mut hazard = PlacementHazard::gap_or_boundary(
            PlacementReason::UnknownText,
            site_of_directive_line(&sm, sm.loc(main, 0)),
        );
        hazard.a5_unknown_provenance.push(MacroUnknownProvenance {
            origin_tu: MacroCommandOrigin {
                main_file: Some("test.cpp".into()),
                working_directory: None,
                command_tag: None,
            },
            cause: MacroUnknownCause::Placement(ExternalMacroUnknown::IncompleteOrOpaque),
            names: BTreeSet::new(),
            directives: Vec::new(),
        });
        provenance::complete_report(&ast, &sm, &rec, std::slice::from_mut(&mut hazard));
        assert_eq!(
            hazard.a5_unknown_provenance[0].names,
            ["FLAG".to_owned(), "OTHER".to_owned()].into()
        );
    }

    /// WP-5354. Include summaries preserve every unresolved name even
    /// when an unrelated known child supplies the summary's first site.
    #[test]
    fn wp5354_summary_keeps_distinct_unknown_names() {
        let mut summary = A5Deps::single("nodiscard");
        let reason = ExternalMacroUnknown::UndefRedefChain;
        for name in ["INT64_MIN", "INT64_MAX", "INT64_MIN"] {
            summary.merge(&A5Deps::Unknown(reason, vec![name.to_owned()]));
        }
        assert_eq!(summary.unknown_macro(), Some("INT64_MIN"));
        assert_eq!(
            summary,
            A5Deps::Unknown(reason, vec!["INT64_MIN".to_owned(), "INT64_MAX".to_owned()])
        );
    }

    /// WP-5295, spec/ast.md §4.3.1. Report the route used for each hazard.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn combined_macro_discovery_omits_only_redundant_arms() {
        let at = Loc::from_raw(40);
        let options =
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
        let arm = |chain_id, byte_range| WaivedArmTarget::ConditionalArm {
            file: "unit.cpp".to_owned(),
            chain_id,
            arm_index: 1,
            byte_range,
            condition_text: "#else".to_owned(),
        };
        let unnecessary_arms = A6Deps::Known([arm(0, (11, 16))].into());
        let needed_arms = A6Deps::Known([arm(1, (31, 36))].into());
        let only_a6 = Hazard::a6_waivable(
            Loc::from_raw(36),
            None,
            HazardCause::OpenByTest,
            needed_arms.clone(),
        );
        // Standalone `Known` A5 wins and omits redundant A6 arms, while an
        // independent A6-only hazard still contributes `needed_arms`.
        let known_deps = A5Deps::single("visibility");
        let either_known = Hazard::a5_waivable(
            Loc::from_raw(16),
            None,
            HazardCause::OpenByTest,
            known_deps.clone(),
        )
        .with_a6(Some(unnecessary_arms.clone()));
        let mut ev = Step7Evidence::default();
        assert!(InstanceScan::try_waive_hazard(&either_known, at, &[], &options, &mut ev));
        assert_eq!(ev.assumed_external_macros, known_deps.to_public());
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        assert!(InstanceScan::try_waive_hazard(&only_a6, at, &[], &options, &mut ev));
        assert_eq!(ev.assumed_external_macros, known_deps.to_public());
        assert_eq!(ev.assumed_observed_arms, needed_arms.to_public());
        assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
        assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));

        // WP-5392: Standalone `Unknown` A5 yields to an exact non-empty pure A6
        // waiver under A6 ON (avoiding `Unknown` collapse), while an incomplete
        // or conflicting A6 receipt leaves `Unknown` A5 in place and still lets
        // an independent A6-only hazard contribute `needed_arms`.
        let unknown_deps = A5Deps::Unknown(ExternalMacroUnknown::MacroAlias, Vec::new());
        let either_unk_exact = Hazard::a5_waivable(
            Loc::from_raw(16),
            None,
            HazardCause::OpenByTest,
            unknown_deps.clone(),
        )
        .with_a6(Some(unnecessary_arms.clone()));
        let mut ev_exact = Step7Evidence::default();
        assert!(InstanceScan::try_waive_hazard(
            &either_unk_exact,
            at,
            &[],
            &options,
            &mut ev_exact
        ));
        assert_eq!(ev_exact.assumed_external_macros, AssumedExternalMacros::None);
        assert_eq!(ev_exact.assumed_observed_arms, unnecessary_arms.to_public());
        assert!(!ev_exact.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
        assert!(ev_exact.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));

        let mut either_unk_inexact = Hazard::a5_waivable(
            Loc::from_raw(16),
            None,
            HazardCause::OpenByTest,
            unknown_deps.clone(),
        );
        either_unk_inexact.waived_by_a6 = Some(Box::new(A6Deps::Unknown));
        let mut ev_inexact = Step7Evidence::default();
        assert!(InstanceScan::try_waive_hazard(
            &either_unk_inexact,
            at,
            &[],
            &options,
            &mut ev_inexact
        ));
        assert_eq!(ev_inexact.assumed_external_macros, AssumedExternalMacros::Unknown);
        assert_eq!(ev_inexact.assumed_observed_arms, AssumedObservedArms::None);
        assert!(InstanceScan::try_waive_hazard(&only_a6, at, &[], &options, &mut ev_inexact));
        assert_eq!(ev_inexact.assumed_external_macros, AssumedExternalMacros::Unknown);
        assert_eq!(ev_inexact.assumed_observed_arms, needed_arms.to_public());
        assert!(ev_inexact.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
        assert!(ev_inexact.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));

        // WP-5317: when the A5-only route is Unknown, both discovery and
        // allowlist replay select a complete combined A5+A6 route under A6 ON,
        // while A6 OFF and A5 OFF still refuse allowlist replay.
        let guarded_name = A5Deps::single("PATH_MAX");
        let guarded_hazard = Hazard::a5_waivable(
            Loc::from_raw(36),
            None,
            HazardCause::OpenByTest,
            A5Deps::Unknown(ExternalMacroUnknown::MacroAlias, vec!["PATH_MAX".to_owned()]),
        )
        .with_a5_and_a6(Some((guarded_name.clone(), needed_arms.clone())));
        let guarded_replay =
            PlacementOptions::with_a5_allowlist(["PATH_MAX"]).with_a6_observed_configurations(true);
        for policy in [&options, &guarded_replay] {
            let mut evidence = Step7Evidence::default();
            assert!(InstanceScan::try_waive_hazard(
                &guarded_hazard,
                at,
                &[],
                policy,
                &mut evidence
            ));
            assert_eq!(evidence.assumed_external_macros, guarded_name.to_public());
            assert_eq!(evidence.assumed_observed_arms, needed_arms.to_public());
            assert!(evidence.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(
                evidence.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
            );
        }
        let mut a6_off_evidence = Step7Evidence::default();
        assert!(!InstanceScan::try_waive_hazard(
            &guarded_hazard,
            at,
            &[],
            &PlacementOptions::with_a5_allowlist(["PATH_MAX"]),
            &mut a6_off_evidence,
        ));
        let mut a5_off_evidence = Step7Evidence::default();
        assert!(!InstanceScan::try_waive_hazard(
            &guarded_hazard,
            at,
            &[],
            &PlacementOptions::with_a6(),
            &mut a5_off_evidence,
        ));
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn conditional_row_mismatch_refuses_instance() {
        let src = "#ifdef ALT\nvoid a();\n#endif\nvoid b();\n";
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("mismatch.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Structure;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let base = sm.loc(main, 0);
        let lex_opts = LexOptions::new(Std::Cxx20);
        let all_conds: Vec<CondIx> = (0..rec.conds().len()).map(CondIx::from_index).collect();
        assert_eq!(all_conds.len(), 2);

        // Matching rows succeed.
        let mut t_ok = NameTable::new();
        let mut d_ok = Pass1Deferred::default();
        let raw_ok = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            None,
            &all_conds,
            &mut t_ok,
            &mut d_ok,
        );
        assert!(!raw_ok.row_mismatch);

        // Truncated expected rows (missing `#endif`) -> row mismatch!
        let mut t_short = NameTable::new();
        let mut d_short = Pass1Deferred::default();
        let raw_short = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            None,
            &all_conds[..1],
            &mut t_short,
            &mut d_short,
        );
        assert!(raw_short.row_mismatch);

        // Swapped row order (wrong kind/hash) -> row mismatch!
        let mut t_swap = NameTable::new();
        let mut d_swap = Pass1Deferred::default();
        let raw_swap = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            &[],
            None,
            &[all_conds[1], all_conds[0]],
            &mut t_swap,
            &mut d_swap,
        );
        assert!(raw_swap.row_mismatch);

        // Refused instance rejects every offset, including offset 0.
        let mut instances = FxHashMap::default();
        instances.insert(
            base,
            InstanceScan {
                row_mismatch: true,
                hazards: Vec::new(),
                unterminated: Vec::new(),
                dirs: Vec::new(),
                cond_rows: Vec::new(),
                cond_boundary: FxHashMap::default(),
                cond_boundary_a6: FxHashMap::default(),
                closed_chains: Vec::new(),
                mentions: Vec::new(),
                entered_children: Vec::new(),
                entered_sys_children: Vec::new(),
                skipped_guard_children: Vec::new(),
                ends_at_boundary: false,
                live_ends_at_boundary: false,
                live_boundary_a6_deps: A6Deps::None,
                top_brace_depth: 0,
                top_brace_min: 0,
                has_opaque_top_hot: false,
                sound_guard_opener: None,
                shield_at: None,
                a6_sound_guard: None,
                dead_ifndef_guard: None,
                macro_ops: Vec::new(),
                all_macro_ops: FxHashSet::default(),
                has_opaque_macro_effect: false,
                assumptions: Vec::new(),
                all_assumptions: PlacementAssumptions::NONE,
                observed_ft_a6: Vec::new(),
                all_observed_ft_a6: A6Deps::None,
            },
        );
        let cs = ConfigScopeIndex {
            macro_sites: provenance::Index::default(),
            skipped_sources: None,
            a7: a7::Index::default(),
            definition_credits: FxHashMap::default(),
            open_names: None,
            observed_ft_wrapper_arms: FxHashMap::default(),
            has_bmi_image: false,
            any_unread_skipped_include: false,
            defined_in_macro: DefinedInMacro::Absent,
            cond_arm_map: CondArmMap::default(),
            instances,
            tu_system_instances: FxHashSet::default(),
            system_includes_user: FxHashSet::default(),
            prefix_bases: FxHashSet::default(),
            prefix_order: Vec::new(),
            inc_sites: Vec::new(),
            open_operands: FxHashMap::default(),
            known_entered_bases: FxHashSet::default(),
            file_ends_at_boundary: FxHashMap::default(),
            file_live_ends_at_boundary: FxHashMap::default(),
            file_live_boundary_a6_deps: FxHashMap::default(),
            file_assumptions: FxHashMap::default(),
            file_observed_ft_a6: FxHashMap::default(),
            file_live_shielded_instances: FxHashMap::default(),
            rule_e_skipped_assumptions: Vec::new(),
            rule_e_a5_skipped_sites: Vec::new(),
            all_unstable: false,
            pragma_pushed_or_popped: FxHashSet::default(),
            pure_split_openers: FxHashMap::default(),
            pure_split_closers: FxHashMap::default(),
            numeric_fallback_candidates: FxHashSet::default(),
            numeric_fallback_unread_inc_a6: A6Deps::None,
            numeric_fallback_proofs: OnceLock::new(),
            hosted_stdint_a6_deps: A6Deps::None,
            conditional_members: FxHashMap::default(),
        };
        let default_opts = PlacementOptions::off();
        assert!(matches!(
            check_instance_before(&cs, base, base, &default_opts, None),
            Err((PlacementReason::UnknownText, HazardCause::Other))
        ));
        assert!(matches!(
            check_instance_before(
                &cs,
                base,
                base.with_offset(src.len() as u32),
                &default_opts,
                None,
            ),
            Err((PlacementReason::UnknownText, HazardCause::Other))
        ));
    }

    #[test]
    fn first_hazard_in_preserves_earliest_witness_before_unterminated() {
        let sm = SourceManager::new();
        let f = sm.add_virtual("order.cpp", " ".repeat(64)).unwrap();
        let base = sm.loc(f, 0);
        let early_at = base.with_offset(10);
        let unterm_at = base.with_offset(30);
        let query_at = base.with_offset(50);

        let early_w = (CondIx::from_index(0), CondIx::from_index(0));
        let unterm_w = (CondIx::from_index(2), CondIx::from_index(2));
        let early = Hazard::new(early_at, Some(early_w), HazardCause::RuleB1);
        let unterm = Hazard::new(unterm_at, Some(unterm_w), HazardCause::Other);

        let scan = InstanceScan {
            row_mismatch: false,
            hazards: vec![early, unterm.clone()],
            unterminated: vec![unterm],
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            cond_boundary_a6: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: true,
            live_ends_at_boundary: true,
            live_boundary_a6_deps: A6Deps::None,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            a6_sound_guard: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            all_macro_ops: FxHashSet::default(),
            has_opaque_macro_effect: false,
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
            observed_ft_a6: Vec::new(),
            all_observed_ft_a6: A6Deps::None,
        };

        // At TU scope (`lo == base`), the earlier ordinary hazard wins over a
        // later unterminated conditional (preserving `placement_admissible`'s
        // witness order).
        let got_tu = scan.first_hazard_in(base, query_at).unwrap();
        assert_eq!(got_tu.at, early_at);
        assert_eq!(got_tu.witness, Some(early_w));

        // When `lo` skips past `early_at`, the unterminated conditional is
        // still reported even if `lo > unterm_at`.
        let got_after_early = scan.first_hazard_in(base.with_offset(20), query_at).unwrap();
        assert_eq!(got_after_early.at, unterm_at);
        assert_eq!(got_after_early.witness, Some(unterm_w));

        let got_after_unterm = scan.first_hazard_in(base.with_offset(40), query_at).unwrap();
        assert_eq!(got_after_unterm.at, unterm_at);
        assert_eq!(got_after_unterm.witness, Some(unterm_w));

        // Before `early_at`, no hazard applies.
        assert!(scan.first_hazard_in(base, early_at).is_none());
    }

    #[test]
    fn a5_deps_merge_preserves_arm_receipts_with_empty_names() {
        let arm = WaivedArmTarget::ConditionalArm {
            file: "unit.cpp".to_owned(),
            chain_id: 0,
            arm_index: 1,
            byte_range: (10, 20),
            condition_text: "#else".to_owned(),
        };
        let with_arm = A5Deps::Known(BTreeSet::new(), Some(Box::new(A6Deps::Known([arm].into()))));
        let mut merged = A5Deps::None;
        merged.merge(&with_arm);
        assert_eq!(merged, with_arm);

        let empty_without_arm = A5Deps::Known(BTreeSet::new(), None);
        let mut merged_empty = A5Deps::None;
        merged_empty.merge(&empty_without_arm);
        assert_eq!(merged_empty, A5Deps::None);
    }

    #[test]
    fn wp5334_trailing_ident_after_declarator_name_taints() {
        let interner = Interner::new();
        let table = NameTable::new();
        let sym_int = interner.intern("int");
        let sym_n = interner.intern("n");
        let sym_a = interner.intern("A");
        let tokens = vec![
            CanonTok::Ident(sym_int),
            CanonTok::Ident(sym_n),
            CanonTok::Ident(sym_a),
            CanonTok::Punct(Punct::LParen),
            CanonTok::PpNumber("8".to_owned()),
            CanonTok::Punct(Punct::RParen),
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::RBrace),
        ];

        // Plain non-parameter identifier `A` after declarator name `n` must
        // taint so `(8)` cannot open `InParams`.
        let def_plain = CanonDef {
            func_like: true,
            variadic: false,
            params: vec![sym_n],
            tokens: tokens.clone(),
        };
        assert_eq!(
            table.classify_tokens_boundary_effect(&interner, &def_plain, false, false, &mut |_| {
                None
            },),
            BoundaryEffect::NonBoundary
        );

        // Macro parameter `A` after declarator name `n` must also taint so
        // `(8)` cannot open `InParams`.
        let def_param =
            CanonDef { func_like: true, variadic: false, params: vec![sym_n, sym_a], tokens };
        assert_eq!(
            table.classify_tokens_boundary_effect(&interner, &def_param, false, false, &mut |_| {
                None
            },),
            BoundaryEffect::NonBoundary
        );
    }

    #[test]
    fn wp5334_misnested_parens_and_braces_in_body_fail_closed() {
        let interner = Interner::new();
        let table = NameTable::new();
        let sym_int = interner.intern("int");
        let sym_f = interner.intern("f");
        let head = vec![
            CanonTok::Ident(sym_int),
            CanonTok::Ident(sym_f),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Punct(Punct::RParen),
        ];

        // `)` closing across an inner `{`: `int f() { ( { ) } }`
        let mut rparen_across_lbrace = head.clone();
        rparen_across_lbrace.extend([
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::RParen),
            CanonTok::Punct(Punct::RBrace),
            CanonTok::Punct(Punct::RBrace),
        ]);
        let def_rparen = CanonDef {
            func_like: false,
            variadic: false,
            params: Vec::new(),
            tokens: rparen_across_lbrace,
        };
        assert_eq!(
            table.classify_tokens_boundary_effect(&interner, &def_rparen, true, false, &mut |_| {
                None
            }),
            BoundaryEffect::NonBoundary
        );

        // `}` closing across an open `(`: `int f() { { ( } { ) } }`
        let mut rbrace_across_lparen = head.clone();
        rbrace_across_lparen.extend([
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Punct(Punct::RBrace),
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::RParen),
            CanonTok::Punct(Punct::RBrace),
            CanonTok::Punct(Punct::RBrace),
        ]);
        let def_rbrace = CanonDef {
            func_like: false,
            variadic: false,
            params: Vec::new(),
            tokens: rbrace_across_lparen,
        };
        assert_eq!(
            table.classify_tokens_boundary_effect(&interner, &def_rbrace, true, false, &mut |_| {
                None
            }),
            BoundaryEffect::NonBoundary
        );

        // Properly nested `(` and `{` inside `{ ... }`: `int f() { ( { } ) }`
        let mut well_nested = head;
        well_nested.extend([
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::LParen),
            CanonTok::Punct(Punct::LBrace),
            CanonTok::Punct(Punct::RBrace),
            CanonTok::Punct(Punct::RParen),
            CanonTok::Punct(Punct::RBrace),
        ]);
        let def_ok =
            CanonDef { func_like: false, variadic: false, params: Vec::new(), tokens: well_nested };
        assert_eq!(
            table.classify_tokens_boundary_effect(&interner, &def_ok, true, false, &mut |_| None),
            BoundaryEffect::EndsAtBoundary
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn r4_h3_numeric_fallback_boundary_and_dep_guards() {
        let src = "int a = 0;\nint b = 0;\n";
        let sm = SourceManager::new();
        let interner = std::sync::Arc::new(Interner::new());
        let main = sm.add_virtual("nf_guard.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let mut ast =
            Ast::new(std::sync::Arc::clone(&interner), kiln_ast::types::TypeContext::default());
        ast.placement_lex_options = Some(LexOptions::new(Std::Cxx20));
        let index = ast
            .placement_index(&sm, std::ptr::from_ref(&rec).addr(), || {
                crate::placement::source_instances(&sm, &rec)
            })
            .unwrap();

        let base = sm.loc(main, 0);
        let m_lo = base.with_offset(4);
        let m_hi = base.with_offset(9);
        let arm = WaivedArmTarget::ConditionalArm {
            file: "nf_guard.cpp".to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 5),
            condition_text: "#if !defined(LIMIT)".to_owned(),
        };
        let discover_a6 =
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

        let make_cs = |a5_deps: A5Deps, a6_deps: Option<A6Deps>| {
            let mention = MentionRecord {
                lo: m_lo,
                hi: m_hi,
                unstable: true,
                witness: None,
                matched_paired_closer: false,
                matched_paired_closer_a5: None,
                guaranteed_boundary: false,
                a6_deps: None,
                numeric_fallback_waiver: Some(Box::new(("LIMIT".to_owned(), a5_deps))),
            };
            let scan = InstanceScan {
                row_mismatch: false,
                hazards: Vec::new(),
                unterminated: Vec::new(),
                dirs: Vec::new(),
                cond_rows: Vec::new(),
                cond_boundary: FxHashMap::default(),
                cond_boundary_a6: FxHashMap::default(),
                closed_chains: Vec::new(),
                mentions: vec![mention],
                entered_children: Vec::new(),
                entered_sys_children: Vec::new(),
                skipped_guard_children: Vec::new(),
                ends_at_boundary: true,
                live_ends_at_boundary: true,
                live_boundary_a6_deps: A6Deps::None,
                top_brace_depth: 0,
                top_brace_min: 0,
                has_opaque_top_hot: false,
                sound_guard_opener: None,
                shield_at: None,
                a6_sound_guard: None,
                dead_ifndef_guard: None,
                macro_ops: Vec::new(),
                all_macro_ops: FxHashSet::default(),
                has_opaque_macro_effect: false,
                assumptions: Vec::new(),
                all_assumptions: PlacementAssumptions::NONE,
                observed_ft_a6: Vec::new(),
                all_observed_ft_a6: A6Deps::None,
            };
            let mut instances = FxHashMap::default();
            instances.insert(base, scan);
            let mut candidates = FxHashSet::default();
            candidates.insert("LIMIT".to_owned());
            let proofs = OnceLock::new();
            if let Some(deps) = a6_deps {
                let mut map = FxHashMap::default();
                map.insert("LIMIT".to_owned(), deps);
                let _ = proofs.set(map);
            }
            ConfigScopeIndex {
                a7: a7::Index::default(),
                definition_credits: FxHashMap::default(),
                open_names: None,
                observed_ft_wrapper_arms: FxHashMap::default(),
                macro_sites: provenance::Index::default(),
                skipped_sources: None,
                has_bmi_image: false,
                any_unread_skipped_include: false,
                defined_in_macro: DefinedInMacro::Absent,
                cond_arm_map: CondArmMap::default(),
                instances,
                tu_system_instances: FxHashSet::default(),
                system_includes_user: FxHashSet::default(),
                prefix_bases: FxHashSet::default(),
                prefix_order: Vec::new(),
                inc_sites: Vec::new(),
                open_operands: FxHashMap::default(),
                known_entered_bases: FxHashSet::default(),
                file_ends_at_boundary: FxHashMap::default(),
                file_live_ends_at_boundary: FxHashMap::default(),
                file_live_boundary_a6_deps: FxHashMap::default(),
                file_assumptions: FxHashMap::default(),
                file_observed_ft_a6: FxHashMap::default(),
                file_live_shielded_instances: FxHashMap::default(),
                rule_e_skipped_assumptions: Vec::new(),
                rule_e_a5_skipped_sites: Vec::new(),
                all_unstable: false,
                pragma_pushed_or_popped: FxHashSet::default(),
                pure_split_openers: FxHashMap::default(),
                pure_split_closers: FxHashMap::default(),
                numeric_fallback_candidates: candidates,
                numeric_fallback_unread_inc_a6: A6Deps::None,
                numeric_fallback_proofs: proofs,
                hosted_stdint_a6_deps: A6Deps::None,
                conditional_members: FxHashMap::default(),
            }
        };

        // Strictly inside gap (`m.lo >= g_lo`): certifies with exact A5 + A6.
        let cs_ok = make_cs(A5Deps::single("LIMIT"), Some(A6Deps::Known([arm.clone()].into())));
        let ev = check_gap_r4(
            &ast,
            &sm,
            &rec,
            index,
            &cs_ok,
            base,
            m_lo,
            base.with_offset(12),
            &[],
            &discover_a6,
            None,
            None,
        )
        .expect("strictly inside gap must certify");
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Known(["LIMIT".to_owned()].into())
        );
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known([arm.clone()].into()));

        // Mention supplying the previous sibling's final token (`m.lo < g_lo && m.hi == g_lo`)
        // must be refused even when proved.
        assert!(
            check_gap_r4(
                &ast,
                &sm,
                &rec,
                index,
                &cs_ok,
                base,
                m_hi,
                m_hi,
                &[],
                &discover_a6,
                None,
                None,
            )
            .is_err(),
            "previous-sibling boundary mention (`m.lo < g_lo`) must refuse"
        );

        // Non-`Known` A5 deps (`None` or `Unknown`) must be refused even under DiscoverAll + A6.
        for bad_a5 in
            [A5Deps::None, A5Deps::Unknown(ExternalMacroUnknown::IncompleteOrOpaque, Vec::new())]
        {
            let cs_bad = make_cs(bad_a5, Some(A6Deps::Known([arm.clone()].into())));
            assert!(
                check_gap_r4(
                    &ast,
                    &sm,
                    &rec,
                    index,
                    &cs_bad,
                    base,
                    m_lo,
                    base.with_offset(12),
                    &[],
                    &discover_a6,
                    None,
                    None,
                )
                .is_err(),
                "non-Known A5 deps must refuse"
            );
        }

        // Inadmissible A6 deps (`None` or `Conflict`) must be refused.
        for bad_a6 in [A6Deps::None, A6Deps::Conflict] {
            let cs_bad = make_cs(A5Deps::single("LIMIT"), Some(bad_a6));
            assert!(
                check_gap_r4(
                    &ast,
                    &sm,
                    &rec,
                    index,
                    &cs_bad,
                    base,
                    m_lo,
                    base.with_offset(12),
                    &[],
                    &discover_a6,
                    None,
                    None,
                )
                .is_err(),
                "inadmissible A6 deps must refuse"
            );
        }

        // Lazy proof initialization: A6 OFF never initializes `numeric_fallback_proofs`.
        let cs_lazy = make_cs(A5Deps::single("LIMIT"), None);
        assert!(cs_lazy.numeric_fallback_proofs.get().is_none());
        assert!(
            check_gap_r4(
                &ast,
                &sm,
                &rec,
                index,
                &cs_lazy,
                base,
                m_lo,
                base.with_offset(12),
                &[],
                &PlacementOptions::off(),
                None,
                None,
            )
            .is_err()
        );
        assert!(cs_lazy.numeric_fallback_proofs.get().is_none());
    }

    #[test]
    fn numeric_fallback_candidates_filter_excludes_hot_a5_and_paste() {
        let cases = [
            (
                "hot_a5.cpp",
                "#define LIMIT 1ULL\n#if !defined(LIMIT)\n#define LIMIT 1ULL\n#endif\n#if 0\n#define LIMIT namespace evil {\n#endif\nint x = 0;\n",
            ),
            (
                "paste.cpp",
                "#define P(x) x ## ULL\n#define LIMIT 1ULL\n#if !defined(LIMIT)\n#define LIMIT 1ULL\n#endif\n#if 0\n#define LIMIT P(1)\n#endif\nint x = 0;\n",
            ),
        ];
        for (fname, src) in cases {
            let sm = SourceManager::new();
            let interner = std::sync::Arc::new(Interner::new());
            let main = sm.add_virtual(fname, src.to_owned()).unwrap();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut opts = PpOptions::new(Std::Cxx20);
            opts.pp_record = true;
            opts.pp_record_scope = PpRecordScope::Full;
            let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
            pp.enter_main_file(main);
            while !pp.next().is_eof() {}
            let rec = pp.take_record().unwrap();

            let mut ast =
                Ast::new(std::sync::Arc::clone(&interner), kiln_ast::types::TypeContext::default());
            ast.placement_lex_options = Some(LexOptions::new(Std::Cxx20));
            let index = ast
                .placement_index(&sm, std::ptr::from_ref(&rec).addr(), || {
                    crate::placement::source_instances(&sm, &rec)
                })
                .unwrap();
            let cs = ConfigScopeIndex::build(&ast, &sm, &rec, index, false, false);
            assert!(
                !cs.numeric_fallback_candidates.contains("LIMIT"),
                "{fname}: candidate filter must exclude hot_a5/unclosable_paste macros"
            );
            assert!(
                cs.numeric_fallback_proofs.get().is_none(),
                "{fname}: NeutralityIndex must stay lazy"
            );
        }
    }

    /// WP-5325, spec/ast.md §4.3.1: an `Unknown` standalone A5 waiver yields to
    /// an admissible exact `A5(Known) + non-empty A6(Known)` pair route when A6
    /// is enabled, in both `try_waive_hazard` and `evaluate_instance_hazard`
    /// (including `a6_receipt` when both `waived_by_a6` and `waived_by_a5_and_a6`
    /// exist), and keeps `Unknown` whenever A6 is off or no exact pair is
    /// admissible.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5325_unknown_a5_waiver_precedence_unit() {
        let src = "int a;\nint b;\n";
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("precedence.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        pp_opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();
        let base = sm.loc(main, 0);
        let h_loc = base.with_offset(4);
        let until_loc = base.with_offset(6);
        let query_at = base.with_offset(10);

        let cs = ConfigScopeIndex {
            a7: a7::Index::default(),
            definition_credits: FxHashMap::default(),
            open_names: None,
            observed_ft_wrapper_arms: FxHashMap::default(),
            macro_sites: provenance::Index::default(),
            skipped_sources: None,
            has_bmi_image: false,
            any_unread_skipped_include: false,
            defined_in_macro: DefinedInMacro::Absent,
            cond_arm_map: CondArmMap::default(),
            instances: FxHashMap::default(),
            tu_system_instances: FxHashSet::default(),
            system_includes_user: FxHashSet::default(),
            prefix_bases: FxHashSet::default(),
            prefix_order: Vec::new(),
            inc_sites: Vec::new(),
            open_operands: FxHashMap::default(),
            known_entered_bases: FxHashSet::default(),
            file_ends_at_boundary: FxHashMap::default(),
            file_live_ends_at_boundary: FxHashMap::default(),
            file_live_boundary_a6_deps: FxHashMap::default(),
            file_assumptions: FxHashMap::default(),
            file_observed_ft_a6: FxHashMap::default(),
            file_live_shielded_instances: FxHashMap::default(),
            rule_e_skipped_assumptions: Vec::new(),
            rule_e_a5_skipped_sites: Vec::new(),
            all_unstable: false,
            pragma_pushed_or_popped: FxHashSet::default(),
            pure_split_openers: FxHashMap::default(),
            pure_split_closers: FxHashMap::default(),
            numeric_fallback_candidates: FxHashSet::default(),
            numeric_fallback_unread_inc_a6: A6Deps::None,
            numeric_fallback_proofs: OnceLock::new(),
            hosted_stdint_a6_deps: A6Deps::None,
            conditional_members: FxHashMap::default(),
        };

        let pair_arm = WaivedArmTarget::ConditionalArm {
            file: "precedence.cpp".to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 6),
            condition_text: "#ifdef _AIX".to_owned(),
        };
        let other_arm = WaivedArmTarget::ConditionalArm {
            file: "precedence.cpp".to_owned(),
            chain_id: 1,
            arm_index: 0,
            byte_range: (7, 13),
            condition_text: "#ifdef ALT".to_owned(),
        };
        let good_a6 = A6Deps::Known([pair_arm].into());
        let other_a6 = A6Deps::Known([other_arm].into());
        let known_limit = A5Deps::single("LIMIT_MAX");
        let unknown_a5 =
            A5Deps::Unknown(ExternalMacroUnknown::UndefRedefChain, vec!["LIMIT_MAX".to_owned()]);

        let discover_a6 =
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
        let discover_no_a6 = PlacementOptions::with_a5_discover_all();
        let allow_limit_a6 = PlacementOptions::with_a5_allowlist(["LIMIT_MAX"])
            .with_a6_observed_configurations(true);
        let allow_other_a6 =
            PlacementOptions::with_a5_allowlist(["OTHER"]).with_a6_observed_configurations(true);

        let check_both = |h: &Hazard,
                          opts: &PlacementOptions|
         -> (bool, Step7Evidence, PlacementHazard) {
            let mut ev_walk = Step7Evidence::default();
            let waived_walk = InstanceScan::try_waive_hazard(h, query_at, &[], opts, &mut ev_walk);
            let mut ev_diag = Step7Evidence::default();
            let diag = evaluate_instance_hazard(
                &sm,
                &rec,
                &cs,
                h,
                false,
                Some(query_at),
                &[],
                opts,
                &mut ev_diag,
            )
            .expect("hazard is active at query_at");
            assert_eq!(waived_walk, !diag.waived_by.is_empty(), "walk vs diag waived parity");
            assert_eq!(ev_walk.assumptions, ev_diag.assumptions);
            assert_eq!(ev_walk.assumed_external_macros, ev_diag.assumed_external_macros);
            assert_eq!(ev_walk.assumed_observed_arms, ev_diag.assumed_observed_arms);
            (waived_walk, ev_walk, diag)
        };

        // 1. Standalone `waived_by_a5 = Unknown` + exact admissible pair:
        //    defers under DiscoverAll+A6 and Allowlist+A6; keeps Unknown under A6 OFF;
        //    refuses when allowlist omits the macro.
        let h_direct =
            Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone())
                .with_a5_and_a6(Some((known_limit.clone(), good_a6.clone())));
        for opts in [&discover_a6, &allow_limit_a6] {
            let (waived, ev, diag) = check_both(&h_direct, opts);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, known_limit.to_public());
            assert_eq!(ev.assumed_observed_arms, good_a6.to_public());
            assert_eq!(diag.a5_macros, known_limit.to_public());
            assert_eq!(diag.a5_unknown_reason, None);
            assert_eq!(diag.a6_receipt, good_a6.to_public());
            assert!(diag.waived_by.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        {
            let (waived, ev, diag) = check_both(&h_direct, &discover_no_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::Unknown);
            assert_eq!(diag.a5_unknown_reason, Some(ExternalMacroUnknown::UndefRedefChain));
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        {
            let (waived, ev, _) = check_both(&h_direct, &allow_other_a6);
            assert!(!waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        }

        // 2. Both `waived_by_a6` (distinct arm) AND `waived_by_a5_and_a6` exist on
        //    the same hazard: when the combined A5+A6 pair waives it under
        //    DiscoverAll+A6, `diag.a6_receipt` reports the winning pair's A6 arms
        //    rather than the separate `waived_by_a6` field.
        let h_both_a6_fields =
            Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone())
                .with_a6(Some(other_a6))
                .with_a5_and_a6(Some((known_limit.clone(), good_a6.clone())));
        {
            let (waived, ev, diag) = check_both(&h_both_a6_fields, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, known_limit.to_public());
            assert_eq!(ev.assumed_observed_arms, good_a6.to_public());
            assert_eq!(diag.a5_macros, known_limit.to_public());
            assert_eq!(diag.a6_receipt, good_a6.to_public());
            assert!(diag.waived_by.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }

        // 3. Paired-chain `cancelled_after_a5 = Unknown` + exact admissible pair:
        //    defers under DiscoverAll+A6; keeps Unknown + R1_PAIRED_CHAINS under A6 OFF.
        let mut h_cancel = Hazard::new(h_loc, None, HazardCause::OpenByTest)
            .with_a5_and_a6(Some((known_limit.clone(), good_a6.clone())));
        h_cancel.cancelled_after_a5 = Some((until_loc, Box::new(unknown_a5.clone())));
        {
            let (waived, ev, diag) = check_both(&h_cancel, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, known_limit.to_public());
            assert_eq!(ev.assumed_observed_arms, good_a6.to_public());
            assert_eq!(diag.a5_macros, known_limit.to_public());
            assert!(!diag.waived_by.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
        }
        {
            let (waived, ev, diag) = check_both(&h_cancel, &discover_no_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert!(diag.waived_by.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
        }

        // 4. Pair itself has `Unknown` A5 -> does NOT defer; keeps standalone Unknown with no A6.
        let h_pair_unk =
            Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone())
                .with_a5_and_a6(Some((unknown_a5.clone(), good_a6.clone())));
        {
            let (waived, ev, diag) = check_both(&h_pair_unk, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::Unknown);
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }

        // 5. Pair has inadmissible/incomplete A6 (`Unknown` or `Conflict`) -> keeps Unknown.
        for bad_a6 in [A6Deps::Unknown, A6Deps::Conflict] {
            let mut h_bad_a6 =
                Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone());
            h_bad_a6.waived_by_a5_and_a6 = Some(Box::new((known_limit.clone(), bad_a6)));
            let (waived, ev, diag) = check_both(&h_bad_a6, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::Unknown);
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }

        // 6. Standalone `Unknown` A5 + standalone `waived_by_a6` (no A5+A6 pair; WP-5392):
        //    - Under DiscoverAll+A6 with exact non-empty Known A6: yields to pure A6
        //      (zero A5 assumptions, no Unknown collapse).
        //    - Under A6 OFF: keeps standalone Unknown with no A6.
        //    - Under DiscoverAll+A6 with incomplete/empty/conflicting A6: keeps Unknown.
        let h_a6_only =
            Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone())
                .with_a6(Some(good_a6.clone()));
        {
            let (waived, ev, diag) = check_both(&h_a6_only, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
            assert_eq!(ev.assumed_observed_arms, good_a6.to_public());
            assert_eq!(diag.rule, PlacementHazardRule::A5ExternalMacro);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::None);
            assert_eq!(diag.a5_unknown_reason, None);
            assert_eq!(diag.a6_receipt, good_a6.to_public());
            assert!(!diag.waived_by.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        {
            let (waived, ev, diag) = check_both(&h_a6_only, &allow_other_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
            assert_eq!(ev.assumed_observed_arms, good_a6.to_public());
            assert_eq!(diag.rule, PlacementHazardRule::A5ExternalMacro);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::None);
            assert_eq!(diag.a5_unknown_reason, None);
            assert_eq!(diag.a6_receipt, good_a6.to_public());
            assert!(!diag.waived_by.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        {
            let (waived, ev, diag) = check_both(&h_a6_only, &discover_no_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::Unknown);
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        for bad_a6 in [A6Deps::Unknown, A6Deps::Conflict, A6Deps::Known(BTreeSet::new())] {
            let mut h_bad_pure_a6 =
                Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, unknown_a5.clone());
            h_bad_pure_a6.waived_by_a6 = Some(Box::new(bad_a6));
            let (waived, ev, diag) = check_both(&h_bad_pure_a6, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, AssumedExternalMacros::Unknown);
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }

        // 7. Standalone `Known` A5 + exact pair -> keeps standalone Known A5 without adding A6.
        let direct_known = A5Deps::single("DIRECT");
        let h_known_direct =
            Hazard::a5_waivable(h_loc, None, HazardCause::OpenByTest, direct_known.clone())
                .with_a5_and_a6(Some((known_limit, good_a6)));
        {
            let (waived, ev, diag) = check_both(&h_known_direct, &discover_a6);
            assert!(waived);
            assert_eq!(ev.assumed_external_macros, direct_known.to_public());
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(diag.a5_macros, direct_known.to_public());
            assert!(!diag.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
    }

    /// WP-5325: `summarize_uncancelled_hazards` routes an `A5 = Unknown` hazard
    /// into the `a5_unknown_or_both` bucket only when its combined A5+A6 pair
    /// carries `A5Deps::Known(_)` and a non-empty `A6Deps::Known(arms)`.
    /// Inexact pairs (`A5Deps::Unknown`, `A6Deps::Unknown`, or empty `A6Deps::Known`)
    /// stay in the standalone `a5_only` bucket and do not taint an exact sibling.
    #[test]
    fn wp5325_summarize_uncancelled_hazards_inexact_pair_unit() {
        let sm = SourceManager::new();
        let f = sm.add_virtual("summary_pair.cpp", " ".repeat(64)).unwrap();
        let base = sm.loc(f, 0);
        let loc_exact = base.with_offset(10);
        let loc_inexact = base.with_offset(30);

        let pair_arm = WaivedArmTarget::ConditionalArm {
            file: "summary_pair.cpp".to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 6),
            condition_text: "#ifdef _AIX".to_owned(),
        };
        let exact_a5 = A5Deps::single("INT64_MAX");
        let exact_a6 = A6Deps::Known([pair_arm].into());
        let other_a5 = A5Deps::single("OTHER");
        let unk_exact =
            A5Deps::Unknown(ExternalMacroUnknown::UndefRedefChain, vec!["INT64_MAX".to_owned()]);
        let unk_other =
            A5Deps::Unknown(ExternalMacroUnknown::UndefRedefChain, vec!["OTHER".to_owned()]);

        let make_scan = |hazards: Vec<Hazard>| InstanceScan {
            row_mismatch: false,
            hazards,
            unterminated: Vec::new(),
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            cond_boundary_a6: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: true,
            live_ends_at_boundary: true,
            live_boundary_a6_deps: A6Deps::None,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            a6_sound_guard: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            all_macro_ops: FxHashSet::default(),
            has_opaque_macro_effect: false,
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
            observed_ft_a6: Vec::new(),
            all_observed_ft_a6: A6Deps::None,
        };

        let inexact_pairs = [
            ("pair_unknown_a5", (unk_other.clone(), exact_a6.clone())),
            ("pair_unknown_a6", (other_a5.clone(), A6Deps::Unknown)),
            ("pair_empty_a6_arms", (other_a5, A6Deps::Known(BTreeSet::new()))),
        ];

        for (label, inexact_pair) in inexact_pairs {
            let h_exact =
                Hazard::a5_waivable(loc_exact, None, HazardCause::OpenByTest, unk_exact.clone())
                    .with_a5_and_a6(Some((exact_a5.clone(), exact_a6.clone())));
            let mut h_inexact =
                Hazard::a5_waivable(loc_inexact, None, HazardCause::OpenByTest, unk_other.clone());
            h_inexact.waived_by_a5_and_a6 = Some(Box::new(inexact_pair));

            let out = make_scan(vec![h_exact, h_inexact]).summarize_uncancelled_hazards(false);
            assert_eq!(out.len(), 2, "{label}: exact and inexact hazards must stay separate");

            assert_eq!(out[0].0, loc_exact, "{label}: exact bucket location");
            assert_eq!(out[0].1.waived_by_a5.as_deref(), Some(&unk_exact), "{label}: exact a5_unk");
            assert_eq!(
                out[0].1.waived_by_a5_and_a6.as_deref(),
                Some(&(exact_a5.clone(), exact_a6.clone())),
                "{label}: exact pair must stay untainted"
            );

            assert_eq!(out[1].0, loc_inexact, "{label}: standalone a5_only bucket location");
            assert_eq!(
                out[1].1.waived_by_a5.as_deref(),
                Some(&unk_other),
                "{label}: inexact hazard stays standalone A5 = Unknown"
            );
            assert!(
                out[1].1.waived_by_a5_and_a6.is_none(),
                "{label}: inexact pair must not be retained on standalone a5_only bucket"
            );
        }
    }

    /// WP-5392: `summarize_uncancelled_hazards` keeps `either` child-header
    /// hazards split across `Known` A5, `Unknown` A5 + exact non-empty `Known`
    /// A6, and `Unknown` A5 + inexact A6 (`Unknown` / empty `Known`) so that
    /// `Unknown` A5 neither taints a sibling `Known` A5 hazard nor lets an
    /// inexact A6 sibling taint an exact pure-A6 sibling.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5392_summarize_uncancelled_hazards_either_buckets_unit() {
        let sm = SourceManager::new();
        let f = sm.add_virtual("summary_either.cpp", " ".repeat(64)).unwrap();
        let base = sm.loc(f, 0);
        let loc_known = base.with_offset(5);
        let loc_unk_exact = base.with_offset(15);
        let loc_unk_inexact = base.with_offset(25);

        let arm_a = WaivedArmTarget::ConditionalArm {
            file: "summary_either.cpp".to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 6),
            condition_text: "#ifdef ALT_A".to_owned(),
        };
        let arm_b = WaivedArmTarget::ConditionalArm {
            file: "summary_either.cpp".to_owned(),
            chain_id: 1,
            arm_index: 0,
            byte_range: (8, 14),
            condition_text: "#ifdef ALT_B".to_owned(),
        };
        let a5_known = A5Deps::single("KEEP_ME");
        let a5_unk_1 =
            A5Deps::Unknown(ExternalMacroUnknown::UndefRedefChain, vec!["FENCE".to_owned()]);
        let a5_unk_2 = A5Deps::Unknown(ExternalMacroUnknown::MacroAlias, vec!["ALIAS".to_owned()]);
        let a6_a = A6Deps::Known([arm_a].into());
        let a6_b = A6Deps::Known([arm_b].into());

        let make_scan = |hazards: Vec<Hazard>| InstanceScan {
            row_mismatch: false,
            hazards,
            unterminated: Vec::new(),
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            cond_boundary_a6: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: true,
            live_ends_at_boundary: true,
            live_boundary_a6_deps: A6Deps::None,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            a6_sound_guard: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            all_macro_ops: FxHashSet::default(),
            has_opaque_macro_effect: false,
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
            observed_ft_a6: Vec::new(),
            all_observed_ft_a6: A6Deps::None,
        };

        // 1. Known A5 + exact A6 coexisting with Unknown A5 + exact A6:
        //    under DiscoverAll+A6, Known A5 stays Known({"KEEP_ME"}) and Unknown
        //    yields to pure A6 (`arm_b`) instead of collapsing to Unknown.
        let h_known =
            Hazard::a5_waivable(loc_known, None, HazardCause::OpenByTest, a5_known.clone())
                .with_a6(Some(a6_a.clone()));
        let h_unk_exact =
            Hazard::a5_waivable(loc_unk_exact, None, HazardCause::OpenByTest, a5_unk_1.clone())
                .with_a6(Some(a6_b.clone()));
        let out = make_scan(vec![h_known, h_unk_exact]).summarize_uncancelled_hazards(false);
        assert_eq!(out.len(), 2, "Known and Unknown+exact-A6 must stay in distinct buckets");

        let discover_a6 =
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
        let query_loc = base.with_offset(60);
        let mut ev = Step7Evidence::default();
        for (_, h) in &out {
            assert!(InstanceScan::try_waive_hazard(h, query_loc, &[], &discover_a6, &mut ev));
        }
        assert_eq!(ev.assumed_external_macros, a5_known.to_public());
        assert_eq!(ev.assumed_observed_arms, a6_b.to_public());

        // 2. Unknown A5 + exact A6 coexisting with Unknown A5 + inexact A6
        //    (A6Deps::Unknown or empty Known): must stay split into 2 buckets
        //    so the inexact sibling does not taint the exact sibling and still
        //    collapses aggregate A5 to Unknown under DiscoverAll+A6.
        for (label, inexact_a6) in
            [("unknown_a6", A6Deps::Unknown), ("empty_a6", A6Deps::Known(BTreeSet::new()))]
        {
            let h_exact =
                Hazard::a5_waivable(loc_unk_exact, None, HazardCause::OpenByTest, a5_unk_1.clone())
                    .with_a6(Some(a6_b.clone()));
            let mut h_inexact = Hazard::a5_waivable(
                loc_unk_inexact,
                None,
                HazardCause::OpenByTest,
                a5_unk_2.clone(),
            );
            h_inexact.waived_by_a6 = Some(Box::new(inexact_a6));

            let out2 = make_scan(vec![h_exact, h_inexact]).summarize_uncancelled_hazards(false);
            assert_eq!(
                out2.len(),
                2,
                "{label}: exact and inexact pure-A6 buckets must stay separate"
            );
            assert_eq!(out2[0].1.waived_by_a6.as_deref(), Some(&a6_b), "{label}: exact intact");
            assert!(
                !out2[1].1.waived_by_a6.as_deref().is_some_and(A6Deps::is_exact_known),
                "{label}: inexact stays non-exact"
            );

            let mut ev2 = Step7Evidence::default();
            for (_, h) in &out2 {
                assert!(InstanceScan::try_waive_hazard(h, query_loc, &[], &discover_a6, &mut ev2));
            }
            assert_eq!(
                ev2.assumed_external_macros,
                AssumedExternalMacros::Unknown,
                "{label}: inexact A6 must not hide Unknown A5"
            );
            assert_eq!(
                ev2.assumed_observed_arms,
                a6_b.to_public(),
                "{label}: exact sibling still contributes its A6 arm"
            );
        }

        // 3. Known A5 + exact A6 coexisting with Unknown A5 + inexact admissible
        //    A6 (`A6Deps::Unknown` and empty `A6Deps::Known({})`): must stay in
        //    two separate buckets so the Known-A5 bucket preserves `KEEP_ME`
        //    while the Unknown-A5/inexact bucket keeps its own refusing witness
        //    under A6-OFF `Allowlist(["KEEP_ME"])`.
        let w_known = (CondIx::from_index(1), CondIx::from_index(1));
        let w_inexact = (CondIx::from_index(2), CondIx::from_index(2));
        let allow_keep_no_a6 = PlacementOptions::with_a5_allowlist(["KEEP_ME"]);
        for (label, inexact_a6) in [
            ("known_vs_unknown_a6", A6Deps::Unknown),
            ("known_vs_empty_a6", A6Deps::Known(BTreeSet::new())),
        ] {
            let h_known = Hazard::a5_waivable(
                loc_known,
                Some(w_known),
                HazardCause::OpenByTest,
                a5_known.clone(),
            )
            .with_a6(Some(a6_a.clone()));
            let mut h_inexact = Hazard::a5_waivable(
                loc_unk_inexact,
                Some(w_inexact),
                HazardCause::OpenByTest,
                a5_unk_2.clone(),
            );
            h_inexact.waived_by_a6 = Some(Box::new(inexact_a6));

            let out3 = make_scan(vec![h_known, h_inexact]).summarize_uncancelled_hazards(false);
            assert_eq!(
                out3.len(),
                2,
                "{label}: Known A5 and Unknown+inexact-A6 must stay in distinct buckets"
            );
            assert_eq!(
                out3[0].1.waived_by_a5.as_deref(),
                Some(&a5_known),
                "{label}: Known bucket must preserve KEEP_ME"
            );
            assert_eq!(
                out3[0].1.waived_by_a6.as_deref(),
                Some(&a6_a),
                "{label}: Known bucket must preserve its exact A6 arm"
            );
            assert_eq!(
                out3[1].1.waived_by_a5.as_deref(),
                Some(&a5_unk_2),
                "{label}: inexact bucket must preserve Unknown A5"
            );
            assert_eq!(
                out3[1].1.waived_by_a6.as_deref(),
                Some(&A6Deps::Unknown),
                "{label}: inexact bucket must preserve non-exact A6Deps::Unknown"
            );
            assert_eq!(
                out3[1].1.witness,
                Some(w_inexact),
                "{label}: inexact bucket must carry its own refusing witness chain"
            );

            let mut ev3 = Step7Evidence::default();
            assert!(
                InstanceScan::try_waive_hazard(
                    &out3[0].1,
                    query_loc,
                    &[],
                    &allow_keep_no_a6,
                    &mut ev3,
                ),
                "{label}: A6-OFF Allowlist([KEEP_ME]) must waive the Known bucket"
            );
            assert!(
                !InstanceScan::try_waive_hazard(
                    &out3[1].1,
                    query_loc,
                    &[],
                    &allow_keep_no_a6,
                    &mut ev3,
                ),
                "{label}: A6-OFF Allowlist([KEEP_ME]) must refuse on the Unknown/inexact bucket"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5386_record_paired_def_site_guards() {
        let interner = Interner::new();
        let h1 = interner.intern("HELPER_A");
        let h2 = interner.intern("HELPER_B");
        let t1 = interner.intern("TRAIL_A");
        let t2 = interner.intern("TRAIL_B");
        let base = Loc::from_raw(100);
        let hash = Loc::from_raw(120);
        let sm = SourceManager::new();
        let f1 = sm.add_virtual("a.h", String::new()).unwrap();
        let f2 = sm.add_virtual("b.h", String::new()).unwrap();
        let phys = (f1, 42u32);
        let cond_path: CondArmPath = vec![(CondIx::from_index(0), CondIx::from_index(0))];

        let seed = || {
            let mut non_pure = false;
            let mut defs = Vec::new();
            NameTable::record_paired_def_site(
                Some((1, vec![h1], vec![t1])),
                Some((base, hash, cond_path.clone())),
                Some(phys),
                false,
                false,
                &mut non_pure,
                &mut defs,
            );
            assert!(!non_pure && defs.len() == 1);
            (non_pure, defs)
        };

        // Exact skipped-header rescan of the live site deduplicates cleanly.
        {
            let (mut non_pure, mut defs) = seed();
            NameTable::record_paired_def_site(
                Some((1, vec![h1], vec![t1])),
                None,
                Some(phys),
                false,
                false,
                &mut non_pure,
                &mut defs,
            );
            assert!(!non_pure && defs.len() == 1, "exact physical rescan must keep live site");
        }

        // Every guard rejects fail-closed (sets `non_pure` and clears `defs`).
        let cases = [
            ("cmdline", Some((1, vec![h1], vec![t1])), Some(phys), true, false, false),
            ("in_prefix", Some((1, vec![h1], vec![t1])), Some(phys), false, true, false),
            ("already_non_pure", Some((1, vec![h1], vec![t1])), Some(phys), false, false, true),
            ("missing_phys", Some((1, vec![h1], vec![t1])), None, false, false, false),
            ("different_file", Some((1, vec![h1], vec![t1])), Some((f2, 42)), false, false, false),
            (
                "different_offset",
                Some((1, vec![h1], vec![t1])),
                Some((f1, 43)),
                false,
                false,
                false,
            ),
            (
                "different_brace_count",
                Some((2, vec![h1], vec![t1])),
                Some(phys),
                false,
                false,
                false,
            ),
            ("different_helpers", Some((1, vec![h2], vec![t1])), Some(phys), false, false, false),
            (
                "different_trailing_helpers",
                Some((1, vec![h1], vec![t2])),
                Some(phys),
                false,
                false,
                false,
            ),
        ];
        for (label, info, rescan_phys, cmdline, in_prefix, start_non_pure) in cases {
            let (mut non_pure, mut defs) = seed();
            if start_non_pure {
                non_pure = true;
            }
            NameTable::record_paired_def_site(
                info,
                None,
                rescan_phys,
                cmdline,
                in_prefix,
                &mut non_pure,
                &mut defs,
            );
            assert!(non_pure && defs.is_empty(), "{label}: must clear table fail-closed");
        }

        // Non-pure skipped body (`info = None`) also clears fail-closed.
        {
            let (mut non_pure, mut defs) = seed();
            NameTable::record_paired_def_site(
                None,
                None,
                Some(phys),
                false,
                false,
                &mut non_pure,
                &mut defs,
            );
            assert!(non_pure && defs.is_empty(), "non-pure skipped body must clear");
        }
    }

    #[test]
    fn wp5386_record_split_def_site_guards() {
        let base = Loc::from_raw(100);
        let hash = Loc::from_raw(120);
        let sm = SourceManager::new();
        let f1 = sm.add_virtual("s1.h", String::new()).unwrap();
        let f2 = sm.add_virtual("s2.h", String::new()).unwrap();
        let phys = (f1, 84u32);
        let cond_path: CondArmPath = vec![(CondIx::from_index(0), CondIx::from_index(0))];

        let seed = || {
            let mut non_pure = false;
            let mut defs = Vec::new();
            NameTable::record_split_def_site(
                Some(1),
                Some((base, hash, cond_path.clone())),
                Some(phys),
                false,
                false,
                &mut non_pure,
                &mut defs,
            );
            assert!(!non_pure && defs.len() == 1 && !defs[0].had_skipped_rescan);
            (non_pure, defs)
        };

        // Exact skipped-header rescan deduplicates and marks `had_skipped_rescan`.
        {
            let (mut non_pure, mut defs) = seed();
            NameTable::record_split_def_site(
                Some(1),
                None,
                Some(phys),
                false,
                false,
                &mut non_pure,
                &mut defs,
            );
            assert!(
                !non_pure && defs.len() == 1 && defs[0].had_skipped_rescan,
                "exact physical rescan must keep live site and record rescan"
            );
        }

        // Every guard rejects fail-closed.
        let cases = [
            ("cmdline", Some(1), Some(phys), true, false, false),
            ("in_prefix", Some(1), Some(phys), false, true, false),
            ("already_non_pure", Some(1), Some(phys), false, false, true),
            ("missing_phys", Some(1), None, false, false, false),
            ("different_file", Some(1), Some((f2, 84)), false, false, false),
            ("different_offset", Some(1), Some((f1, 85)), false, false, false),
            ("different_brace_count", Some(2), Some(phys), false, false, false),
            ("non_pure_body", None, Some(phys), false, false, false),
        ];
        for (label, braces, rescan_phys, cmdline, in_prefix, start_non_pure) in cases {
            let (mut non_pure, mut defs) = seed();
            if start_non_pure {
                non_pure = true;
            }
            NameTable::record_split_def_site(
                braces,
                None,
                rescan_phys,
                cmdline,
                in_prefix,
                &mut non_pure,
                &mut defs,
            );
            assert!(non_pure && defs.is_empty(), "{label}: must clear table fail-closed");
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5391_compute_a6_sound_guard_guards() {
        type GuardMutator = fn(&mut NameTable, &mut FxHashSet<CondIx>, Symbol);
        let src = "#if 1\n#ifndef GUARD_A\n#define GUARD_A\n#endif\n#endif\n#if 0\n#endif\n";
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("guard_unit.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        pp_opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let conds_by_base = cond_rows_by_instance(&sm, &rec);
        let cond_arm_map = CondArmMap::build(&sm, &rec, &conds_by_base);
        let base = sm.loc(main, 0);
        let conds = &conds_by_base[&base];
        // conds: [0]=#if 1, [1]=#ifndef GUARD_A (Taken), [2]=#endif, [3]=#endif, [4]=#if 0 (NotTaken), [5]=#endif
        let outer_chain = conds[0];
        let guard_opener = conds[1];
        let not_taken_opener = conds[4];
        assert_eq!(rec.cond(guard_opener).outcome(), CondOutcome::Taken);
        assert_eq!(rec.cond(not_taken_opener).outcome(), CondOutcome::NotTaken);

        let gsym = interner.intern("GUARD_A");
        let define_hash = sm.loc(main, u32::try_from(src.find("#define").unwrap()).unwrap());

        let clean_env = || {
            let mut table = NameTable::new();
            let e = table.entries.entry(gsym).or_default();
            e.user_def = true;
            let mut confirmed = FxHashSet::default();
            confirmed.insert(guard_opener);
            confirmed.insert(not_taken_opener);
            (table, confirmed)
        };

        // Positive baseline succeeds with admissible enclosing arm deps.
        {
            let (table, confirmed) = clean_env();
            let got = compute_a6_sound_guard(
                &sm,
                &rec,
                &table,
                &confirmed,
                &cond_arm_map,
                Some((guard_opener, gsym)),
                Some(define_hash),
                &[outer_chain],
            );
            let guard = got.expect("clean conditional guard must qualify");
            assert_eq!(guard.opener, guard_opener);
            assert_eq!(guard.define_hash, define_hash);
            assert!(guard.deps.is_admissible());
        }

        // Single-guard refusals: each flag independently returns None.
        let single_refusals: [(&str, GuardMutator); 12] = [
            ("unconfirmed", |_, c, _| c.clear()),
            ("all_unstable", |t, _, _| t.all_unstable = true),
            ("pragma_pushed", |t, _, s| {
                t.pragma_pushed_or_popped.insert(s);
            }),
            ("not_user_def", |t, _, s| t.entries.get_mut(&s).unwrap().user_def = false),
            ("multiple_def_sites", |t, _, s| {
                t.entries.get_mut(&s).unwrap().multiple_def_sites = true;
            }),
            ("has_undef", |t, _, s| t.entries.get_mut(&s).unwrap().has_undef = true),
            ("cmdline", |t, _, s| t.entries.get_mut(&s).unwrap().cmdline = true),
            ("tested", |t, _, s| t.entries.get_mut(&s).unwrap().tested = true),
            ("defined_in_prefix", |t, _, s| {
                t.entries.get_mut(&s).unwrap().defined_in_prefix = true;
            }),
            ("platform_def", |t, _, s| t.entries.get_mut(&s).unwrap().platform_def = true),
            ("live_unstable_evidence", |t, _, s| {
                t.entries.get_mut(&s).unwrap().live_unstable_evidence = true;
            }),
            ("a6_macro_arm_unknown", |t, _, s| {
                t.entries.get_mut(&s).unwrap().a6_macro_arm_unknown = true;
            }),
        ];
        for (label, mutate) in single_refusals {
            let (mut table, mut confirmed) = clean_env();
            mutate(&mut table, &mut confirmed, gsym);
            assert!(
                compute_a6_sound_guard(
                    &sm,
                    &rec,
                    &table,
                    &confirmed,
                    &cond_arm_map,
                    Some((guard_opener, gsym)),
                    Some(define_hash),
                    &[outer_chain],
                )
                .is_none(),
                "{label}: must refuse"
            );
        }

        // NotTaken opener refuses.
        {
            let (table, confirmed) = clean_env();
            assert!(
                compute_a6_sound_guard(
                    &sm,
                    &rec,
                    &table,
                    &confirmed,
                    &cond_arm_map,
                    Some((not_taken_opener, gsym)),
                    Some(define_hash),
                    &[outer_chain],
                )
                .is_none(),
                "NotTaken opener must refuse"
            );
        }

        // Empty enclosing chains (A6Deps::None) refuses via into_waiver().
        {
            let (table, confirmed) = clean_env();
            assert!(
                compute_a6_sound_guard(
                    &sm,
                    &rec,
                    &table,
                    &confirmed,
                    &cond_arm_map,
                    Some((guard_opener, gsym)),
                    Some(define_hash),
                    &[],
                )
                .is_none(),
                "empty enclosing chains must refuse"
            );
        }

        // Conflicting enclosing chain (A6Deps::Conflict) refuses via into_waiver().
        {
            let (table, confirmed) = clean_env();
            let mut conflict_map = cond_arm_map.clone();
            if let Some(list) = conflict_map.chain_arms.get_mut(&outer_chain) {
                list.endif = None;
            }
            assert!(
                compute_a6_sound_guard(
                    &sm,
                    &rec,
                    &table,
                    &confirmed,
                    &conflict_map,
                    Some((guard_opener, gsym)),
                    Some(define_hash),
                    &[outer_chain],
                )
                .is_none(),
                "conflicting enclosing chain must refuse"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5391_rule_e_a6_sound_guard_deps_charging() {
        let src = "#ifndef PARENT_G\n#define PARENT_G\nint x;\n#endif\n";
        let sm = SourceManager::new();
        let interner = std::sync::Arc::new(Interner::new());
        let main = sm.add_virtual("rule_e_charge.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        pp_opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let mut ast =
            Ast::new(std::sync::Arc::clone(&interner), kiln_ast::types::TypeContext::default());
        ast.placement_lex_options = Some(LexOptions::new(Std::Cxx20));
        let index = ast
            .placement_index(&sm, std::ptr::from_ref(&rec).addr(), || {
                crate::placement::source_instances(&sm, &rec)
            })
            .unwrap();

        let base = sm.loc(main, 0);
        let conds_by_base = cond_rows_by_instance(&sm, &rec);
        let cond_arm_map = CondArmMap::build(&sm, &rec, &conds_by_base);
        let opener = conds_by_base[&base][0];
        let def_hash = sm.loc(main, u32::try_from(src.find("#define").unwrap()).unwrap());
        let int_loc = sm.loc(main, u32::try_from(src.find("int x").unwrap()).unwrap());

        let distinct_arm = WaivedArmTarget::ConditionalArm {
            file: "synthetic_enclosing.cpp".to_owned(),
            chain_id: 7,
            arm_index: 1,
            byte_range: (10, 16),
            condition_text: "implicit #else".to_owned(),
        };
        let mut arm_set = BTreeSet::new();
        arm_set.insert(distinct_arm.clone());
        let distinct_deps = A6Deps::Known(arm_set);

        let build_cs = |a6_guard: Option<A6SoundGuard>| {
            let mut instances = FxHashMap::default();
            instances.insert(
                base,
                InstanceScan {
                    row_mismatch: false,
                    hazards: Vec::new(),
                    unterminated: Vec::new(),
                    dirs: Vec::new(),
                    cond_rows: Vec::new(),
                    cond_boundary: FxHashMap::default(),
                    cond_boundary_a6: FxHashMap::default(),
                    closed_chains: Vec::new(),
                    mentions: Vec::new(),
                    entered_children: Vec::new(),
                    entered_sys_children: Vec::new(),
                    skipped_guard_children: Vec::new(),
                    ends_at_boundary: true,
                    live_ends_at_boundary: true,
                    live_boundary_a6_deps: A6Deps::None,
                    top_brace_depth: 0,
                    top_brace_min: 0,
                    has_opaque_top_hot: false,
                    sound_guard_opener: None,
                    shield_at: None,
                    a6_sound_guard: a6_guard,
                    dead_ifndef_guard: None,
                    macro_ops: Vec::new(),
                    all_macro_ops: FxHashSet::default(),
                    has_opaque_macro_effect: false,
                    assumptions: Vec::new(),
                    all_assumptions: PlacementAssumptions::NONE,
                    observed_ft_a6: Vec::new(),
                    all_observed_ft_a6: A6Deps::None,
                },
            );
            ConfigScopeIndex {
                a7: a7::Index::default(),
                hosted_stdint_a6_deps: A6Deps::None,
                definition_credits: FxHashMap::default(),
                macro_sites: provenance::Index::default(),
                skipped_sources: None,
                has_bmi_image: false,
                defined_in_macro: DefinedInMacro::Absent,
                all_unstable: false,
                pragma_pushed_or_popped: FxHashSet::default(),
                tu_system_instances: FxHashSet::default(),
                system_includes_user: FxHashSet::default(),
                prefix_bases: FxHashSet::default(),
                prefix_order: Vec::new(),
                instances,
                file_ends_at_boundary: FxHashMap::default(),
                file_live_ends_at_boundary: FxHashMap::default(),
                file_live_boundary_a6_deps: FxHashMap::default(),
                file_assumptions: FxHashMap::default(),
                file_observed_ft_a6: FxHashMap::default(),
                file_live_shielded_instances: FxHashMap::default(),
                known_entered_bases: FxHashSet::default(),
                inc_sites: vec![IncSite {
                    parent_base: base,
                    hash: int_loc,
                    entered_base: None,
                    kind: SiteKind::Known(main),
                    skipped_in_non_live_a6: None,
                }],
                open_operands: FxHashMap::default(),
                open_names: None,
                observed_ft_wrapper_arms: FxHashMap::default(),
                rule_e_skipped_assumptions: Vec::new(),
                rule_e_a5_skipped_sites: Vec::new(),
                pure_split_openers: FxHashMap::default(),
                pure_split_closers: FxHashMap::default(),
                cond_arm_map: cond_arm_map.clone(),
                any_unread_skipped_include: false,
                numeric_fallback_candidates: FxHashSet::default(),
                numeric_fallback_unread_inc_a6: A6Deps::None,
                numeric_fallback_proofs: OnceLock::new(),
                conditional_members: FxHashMap::default(),
            }
        };

        // 1. `path_entry_a6_waiver` merges `parent_a6_guard.deps` and refuses Conflict.
        {
            let cs = build_cs(Some(A6SoundGuard {
                opener,
                define_hash: def_hash,
                deps: distinct_deps.clone(),
            }));
            let child_step = PathStep {
                base: base.with_offset(1),
                file: main,
                entry: Some((base, int_loc, false)),
            };
            let root_step = PathStep { base, file: main, entry: None };
            let got = path_entry_a6_waiver(&sm, &rec, &cs, &[child_step, root_step], 0)
                .expect("parent a6_sound_guard must yield its deps");
            assert_eq!(got, distinct_deps);

            let cs_conflict = build_cs(Some(A6SoundGuard {
                opener,
                define_hash: def_hash,
                deps: A6Deps::Conflict,
            }));
            let child_step2 = PathStep {
                base: base.with_offset(1),
                file: main,
                entry: Some((base, int_loc, false)),
            };
            let root_step2 = PathStep { base, file: main, entry: None };
            assert!(
                path_entry_a6_waiver(&sm, &rec, &cs_conflict, &[child_step2, root_step2], 0)
                    .is_none(),
                "parent a6_sound_guard Conflict must fail closed"
            );
        }

        // 2. `check_rule_e_on_includer_path` charges `guard_a6_deps` into BOTH
        //    `evidence` and `HazardSink` when A6 is ON, and refuses when A6 is OFF.
        {
            let cs = build_cs(Some(A6SoundGuard {
                opener,
                define_hash: def_hash,
                deps: distinct_deps.clone(),
            }));
            let opts_off = PlacementOptions::off();
            assert!(
                check_rule_e_on_includer_path(&sm, &rec, index, &cs, base, &opts_off, None)
                    .is_err(),
                "A6 OFF must not use a6_sound_guard"
            );

            let opts_on = PlacementOptions::off().with_a6_observed_configurations(true);
            let ev = check_rule_e_on_includer_path(&sm, &rec, index, &cs, base, &opts_on, None)
                .expect("A6 ON must admit via a6_sound_guard");
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            assert_eq!(ev.assumed_observed_arms, distinct_deps.to_public());

            let mut sink = HazardSink::new(&sm, &rec);
            let _ = check_rule_e_on_includer_path(
                &sm,
                &rec,
                index,
                &cs,
                base,
                &opts_on,
                Some(&mut sink),
            )
            .expect("sink path must admit via a6_sound_guard");
            assert!(sink.first_refusal.is_none());
            assert_eq!(sink.hazards.len(), 1);
            assert_eq!(sink.hazards[0].a6_receipt, distinct_deps.to_public());

            // E3 order check: a live site strictly BEFORE `a6_sound_guard.define_hash`
            // must stay refused even with A6 enabled.
            let mut cs_before =
                build_cs(Some(A6SoundGuard { opener, define_hash: def_hash, deps: distinct_deps }));
            cs_before.inc_sites[0].hash = base;
            assert!(
                check_rule_e_on_includer_path(&sm, &rec, index, &cs_before, base, &opts_on, None)
                    .is_err(),
                "live site before a6_sound_guard shield must fail E3"
            );
        }
    }

    /// WP-5397: `pragma_ops::collect` is lazy and cached on `PpRecord`, and
    /// `CondArmMap::build` is cached on `PpRecord` across neutrality queries.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5397_neutrality_lazy_and_cached_work_counts() {
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::Std;
        use kiln_pp::{PpOptions, Preprocessor};

        let src = r#"#define UINT32_MAX (4294967295U)
#define UINT64_C(c) c ## UL
#define UINT64_MAX (UINT64_C(18446744073709551615))
#define PLAIN_CONST 42
#define PUSHED_M 1
#if !defined(UINT32_MAX)
#define UINT32_MAX 0xffffffffU
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#if 0
#pragma push_macro("PUSHED_M")
#endif
int sentinel = UINT32_MAX;
"#;
        let sm = SourceManager::new();
        let main = sm.add_virtual("unit.cpp", src.to_owned()).unwrap();
        let interner = std::sync::Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        pp_opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().expect("full pp record");
        let mut ast =
            Ast::new(std::sync::Arc::clone(&interner), kiln_ast::types::TypeContext::default());
        ast.placement_lex_options = Some(LexOptions::new(Std::Cxx20));

        // Reset thread-local counters before probing.
        let _ = pragma_ops::take_collect_calls();
        let _ = take_cond_arm_map_build_calls();

        // 1. A6 OFF on UINT32_MAX: short-circuits on SkippedDefine with zero
        //    `pragma_ops::collect` and zero `CondArmMap::build`.
        let a6_off = PlacementOptions::off();
        for _ in 0..3 {
            let ev = external_macro_neutrality_with_options(&ast, &sm, &rec, "UINT32_MAX", &a6_off);
            assert_eq!(
                ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
        }
        assert_eq!(pragma_ops::take_collect_calls(), 0, "A6 OFF UINT32_MAX must stay lazy");
        assert_eq!(take_cond_arm_map_build_calls(), 0, "A6 OFF UINT32_MAX must not build arms");

        // 2. A6 ON on plain literal UINT32_MAX (5x): `pragma_ops::collect` stays
        //    lazy (0 calls); `CondArmMap::build` runs exactly once on Call 1.
        let a6_on = PlacementOptions::with_a6();
        let mut u32_first = None;
        for _ in 0..5 {
            let ev = external_macro_neutrality_with_options(&ast, &sm, &rec, "UINT32_MAX", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            if let Some(ref prev) = u32_first {
                assert_eq!(prev, &ev);
            } else {
                u32_first = Some(ev);
            }
        }
        assert_eq!(
            pragma_ops::take_collect_calls(),
            0,
            "plain literal UINT32_MAX must not trigger pragma_ops::collect"
        );
        assert_eq!(
            take_cond_arm_map_build_calls(),
            1,
            "CondArmMap::build must run once across 5 UINT32_MAX calls"
        );

        // 3. A6 ON on helper-backed UINT64_MAX (5x): `pragma_ops::collect` runs
        //    exactly once (for UINT64_C check), then hits cache on Calls 2-5;
        //    `CondArmMap::build` is reused (0 additional builds).
        let mut u64_first = None;
        for _ in 0..5 {
            let ev = external_macro_neutrality_with_options(&ast, &sm, &rec, "UINT64_MAX", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            if let Some(ref prev) = u64_first {
                assert_eq!(prev, &ev);
            } else {
                u64_first = Some(ev);
            }
        }
        assert_eq!(
            pragma_ops::take_collect_calls(),
            1,
            "pragma_ops::collect must run once across 5 UINT64_MAX calls"
        );
        assert_eq!(take_cond_arm_map_build_calls(), 0, "UINT64_MAX must reuse cached CondArmMap");

        // 4. Subsequent queries for direct neutral macro, skipped push_macro
        //    macro, and `non_neutral_external_macros` all hit the caches.
        for _ in 0..5 {
            let ev = external_macro_neutrality_with_options(&ast, &sm, &rec, "PLAIN_CONST", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
        }
        for _ in 0..3 {
            let ev = external_macro_neutrality_with_options(&ast, &sm, &rec, "PUSHED_M", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        }
        let non_neutral = non_neutral_external_macros(&ast, &sm, &rec);
        assert!(non_neutral.is_empty());
        assert_eq!(
            pragma_ops::take_collect_calls(),
            0,
            "follow-up neutrality queries must reuse cached SkippedPragmaState"
        );
        assert_eq!(
            take_cond_arm_map_build_calls(),
            0,
            "follow-up neutrality queries must reuse cached CondArmMap"
        );
    }

    /// WP-5397: mismatching any key component (`opts`, `sm_id`, `sm_files`,
    /// `sm_expansions`, `syms_id`) bypasses the `RecordFacts` cache and
    /// recomputes exact results.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn wp5397_cache_key_mismatch_bypasses_and_recomputes() {
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::Std;
        use kiln_pp::{PpOptions, Preprocessor};

        // Trigraph line splice turns `#pragma push_??/\nmacro("M")` into
        // `#pragma push_macro("M")` only when `LexOptions::trigraphs` is true.
        let src = "#define M 1\n#if 0\n#pragma push_??/\nmacro(\"M\")\n#endif\nint x = M;\n";
        let sm = SourceManager::new();
        let main = sm.add_virtual("tri.cpp", src.to_owned()).unwrap();
        let interner = std::sync::Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut pp_opts = PpOptions::new(Std::Cxx20);
        pp_opts.pp_record = true;
        pp_opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts.clone());
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().expect("full pp record");

        let mut ast =
            Ast::new(std::sync::Arc::clone(&interner), kiln_ast::types::TypeContext::default());
        let mut opts_no_tri = LexOptions::new(Std::Cxx20);
        opts_no_tri.trigraphs = false;
        let mut opts_tri = opts_no_tri;
        opts_tri.trigraphs = true;
        ast.placement_lex_options = Some(opts_no_tri);

        let _ = pragma_ops::take_collect_calls();
        let _ = take_cond_arm_map_build_calls();

        // Prime both caches (`skipped_pragmas` + `cond_arms`) with `opts_no_tri`.
        let ev_no_tri =
            external_macro_neutrality_with_options(&ast, &sm, &rec, "M", &PlacementOptions::off());
        assert_eq!(ev_no_tri.verdict, ExternalMacroNeutrality::HeadNeutral);
        assert_eq!(pragma_ops::take_collect_calls(), 1);
        let _ = LazyCondArmMap::new(&sm, &rec).get();
        assert_eq!(take_cond_arm_map_build_calls(), 1);
        // Same key hits both caches.
        let _ = LazyCondArmMap::new(&sm, &rec).get();
        assert_eq!(take_cond_arm_map_build_calls(), 0);
        let ev_hit =
            external_macro_neutrality_with_options(&ast, &sm, &rec, "M", &PlacementOptions::off());
        assert_eq!(ev_hit.verdict, ExternalMacroNeutrality::HeadNeutral);
        assert_eq!(pragma_ops::take_collect_calls(), 0);

        // 1. `opts` mismatch (trigraphs toggled) must bypass cache AND change verdict.
        ast.placement_lex_options = Some(opts_tri);
        let ev_tri =
            external_macro_neutrality_with_options(&ast, &sm, &rec, "M", &PlacementOptions::off());
        assert_eq!(
            ev_tri.verdict,
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro)
        );
        assert_eq!(pragma_ops::take_collect_calls(), 1, "opts mismatch must recompute pragma_ops");
        ast.placement_lex_options = Some(opts_no_tri);

        // 2. `sm_id` mismatch (distinct SourceManager with matching file_count/expansion_count).
        let sm_other = SourceManager::new();
        let main_other = sm_other.add_virtual("tri.cpp", src.to_owned()).unwrap();
        let engine_other = DiagEngine::new(&sm_other, &DiagOptions::default(), MemorySink::new());
        let mut pp_other = Preprocessor::new(&sm_other, &engine_other, &interner, pp_opts.clone());
        pp_other.enter_main_file(main_other);
        while !pp_other.next().is_eof() {}
        assert_ne!(sm_other.instance_id(), sm.instance_id());
        assert_eq!(sm_other.file_count(), sm.file_count());
        assert_eq!(sm_other.expansion_count(), sm.expansion_count());
        let _ = LazyCondArmMap::new(&sm_other, &rec).get();
        assert_eq!(take_cond_arm_map_build_calls(), 1, "sm_id mismatch must recompute CondArmMap");
        let idx_other_sm = NeutralityIndex::new(&ast, &sm_other, &rec);
        let _ = idx_other_sm.skipped_pragmas();
        assert_eq!(pragma_ops::take_collect_calls(), 1, "sm_id mismatch must recompute pragma_ops");

        // 3. `syms_id` mismatch (distinct Interner with identical symbols in identical order).
        let interner2 = std::sync::Arc::new(Interner::new());
        for i in 0..u32::try_from(interner.len()).unwrap() {
            let sym = Symbol::from_index(i);
            let sym2 = interner2.intern(interner.as_str(sym));
            assert_eq!(sym2, sym);
        }
        assert_ne!(interner2.instance_id(), interner.instance_id());
        let mut ast2 = Ast::new(interner2, kiln_ast::types::TypeContext::default());
        ast2.placement_lex_options = Some(opts_no_tri);
        let idx_other_syms = NeutralityIndex::new(&ast2, &sm, &rec);
        let _ = idx_other_syms.skipped_pragmas();
        assert_eq!(
            pragma_ops::take_collect_calls(),
            1,
            "syms_id mismatch must recompute pragma_ops"
        );

        // 4. `sm_files` mismatch (adding a file to the same SourceManager).
        let _ = sm.add_virtual("extra.h", "int e;\n".to_owned()).unwrap();
        let _ = LazyCondArmMap::new(&sm, &rec).get();
        assert_eq!(
            take_cond_arm_map_build_calls(),
            1,
            "sm_files mismatch must recompute CondArmMap"
        );
        let idx_extra_file = NeutralityIndex::new(&ast, &sm, &rec);
        let _ = idx_extra_file.skipped_pragmas();
        assert_eq!(
            pragma_ops::take_collect_calls(),
            1,
            "sm_files mismatch must recompute pragma_ops"
        );

        // 5. `sm_expansions` mismatch (adding an expansion to the same SourceManager).
        let sm_exp = SourceManager::new();
        let f_exp = sm_exp.add_virtual("exp.cpp", "#define K 1\n#if 0\n#endif\n".into()).unwrap();
        let engine_exp = DiagEngine::new(&sm_exp, &DiagOptions::default(), MemorySink::new());
        let mut pp_exp = Preprocessor::new(&sm_exp, &engine_exp, &interner, pp_opts);
        pp_exp.enter_main_file(f_exp);
        while !pp_exp.next().is_eof() {}
        let rec_exp = pp_exp.take_record().expect("full pp record");
        let _ = pragma_ops::take_collect_calls();
        let _ = take_cond_arm_map_build_calls();
        let _ = LazyCondArmMap::new(&sm_exp, &rec_exp).get();
        let _ = NeutralityIndex::new(&ast, &sm_exp, &rec_exp).skipped_pragmas();
        assert_eq!(take_cond_arm_map_build_calls(), 1);
        assert_eq!(pragma_ops::take_collect_calls(), 1);
        let loc0 = sm_exp.loc(f_exp, 0);
        sm_exp
            .add_expansion(loc0, 1, Span::new(loc0, loc0.with_offset(1)), ExpansionKind::MacroArg)
            .unwrap();
        let _ = LazyCondArmMap::new(&sm_exp, &rec_exp).get();
        assert_eq!(
            take_cond_arm_map_build_calls(),
            1,
            "sm_expansions mismatch must recompute CondArmMap"
        );
        let _ = NeutralityIndex::new(&ast, &sm_exp, &rec_exp).skipped_pragmas();
        assert_eq!(
            pragma_ops::take_collect_calls(),
            1,
            "sm_expansions mismatch must recompute pragma_ops"
        );
    }
}
